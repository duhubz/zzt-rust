//! Engine runtime state and ZZT-OOP host integration.
//!
//! The engine owns the current board and player state and runs object ticks
//! against it. Movement and element ticks follow `ELEMENTS.PAS` and `GAME.PAS`
//! in `reference/reconstruction-of-zzt/SRC/`; world effects are routed through
//! the [`crate::oop::OopHost`] implementation.

mod ai;
mod combat;
mod elements;
mod oop_host;
mod player;
mod screen;
mod state;
mod text_window;
mod travel;

pub use elements::*;
pub use screen::*;
pub use state::{
    EngineError, EngineState, PlayerHelpFile, PlayerKeyRequest, PlayerMove, Rng, TORCH_DURATION,
    TickInput, WindowOrigin,
};
pub use text_window::*;

#[cfg(test)]
use oop_host::EngineHost;
use oop_host::load_objects;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use state::MessageFlags;
use state::{CycleStop, ModalResume};
#[cfg(test)]
use state::{
    MAX_STAT, NewStat, SOUND_BOARD_CHANGE, SOUND_PLAYER_DEATH, SOUND_TIME_LIMIT_WARNING,
    message_timer_p2,
};
pub(crate) use state::{monitor_exit_key, reference_key_after_player_case};

use crate::cp437::decode_cp437;
use crate::oop::{Object, RunOutcome, StatId};
use crate::sound::SoundRequest;
use crate::world::{Board, Tile, World, WorldError, WorldInfo};

/// The game engine: board/player state plus the object programs on the board.
#[derive(Debug, Clone)]
pub struct Engine {
    pub state: EngineState,
    pub objects: Vec<Object>,
    boards: Vec<Board>,
    /// Trailing bytes after the final board from the loaded world.
    world_trailing: Vec<u8>,
    /// Raw board records for boards that failed to decode, index-aligned with
    /// `boards` (`SRC/GAME.PAS:743-752`).
    board_raw: Vec<Option<Vec<u8>>>,
    /// Per-board decode errors, index-aligned with `boards`.
    board_errors: Vec<Option<WorldError>>,
    /// Whether the title/monitor screen is showing board 0 with stat 0 replaced
    /// by `E_MONITOR` (`GAME.PAS:1500-1502`).
    monitor_mode: bool,
}

impl Engine {
    pub fn new(world: &World) -> Result<Self, EngineError> {
        Self::from_world(world, true)
    }

    /// Builds an engine opened directly on `board_id` without touching the
    /// world's stored default board (ADR 0070). Avoids running `BoardEnter` or
    /// consuming one-shot hints on an unvisited default board, and succeeds
    /// even if the stored `current_board` was out of range or corrupt.
    pub fn new_on_board(world: &World, board_id: i16) -> Result<Self, EngineError> {
        let mut adjusted = world.clone();
        adjusted.info.current_board = board_id;
        Self::from_world(&adjusted, true)
    }

    /// Builds an engine for a menu world load without the initial dark-room
    /// hint. `BoardEnter`/`begin_play` show it later when play starts
    /// (`SRC/GAME.PAS:1307-1319`, `1644`; ADR 0063).
    pub fn new_without_initial_hint(world: &World) -> Result<Self, EngineError> {
        Self::from_world(world, false)
    }

    /// Builds the title-only startup engine (`SRC/GAME.PAS:737-752`, ADR 0065):
    /// board 0 is opened, `CurrentBoard` is forced to 0 even when the stored
    /// value is out of range, and `IsSave` is set so the first `P` reloads the
    /// full world. Only board 0's raw/error sidecar is used.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn new_title_only(world: &World) -> Result<Self, EngineError> {
        if world.boards.is_empty() {
            return Err(EngineError::BoardOutOfRange { index: 0, count: 0 });
        }
        if let Some(error) = world.board_error(0) {
            return Err(EngineError::World(error.clone()));
        }
        let mut info = world.info.clone();
        info.current_board = 0;
        info.is_save = true;
        let mut engine = Self::from_board_internal(world.boards[0].clone(), info, false);
        engine.boards = world.boards.clone();
        engine.world_trailing = world.trailing.clone();
        engine.board_raw = world.raw_boards.clone();
        engine.board_errors = world.board_errors.clone();
        Ok(engine)
    }

    fn from_world(world: &World, show_initial_hint: bool) -> Result<Self, EngineError> {
        let index = world.info.current_board;
        if index < 0 || index as usize >= world.boards.len() {
            return Err(EngineError::BoardOutOfRange {
                index,
                count: world.boards.len(),
            });
        }
        if let Some(error) = world.board_error(index as usize) {
            return Err(EngineError::World(error.clone()));
        }
        let mut engine = Self::from_board_internal(
            world.boards[index as usize].clone(),
            world.info.clone(),
            show_initial_hint,
        );
        engine.boards = world.boards.clone();
        engine.world_trailing = world.trailing.clone();
        engine.board_raw = world.raw_boards.clone();
        engine.board_errors = world.board_errors.clone();
        Ok(engine)
    }

    pub fn from_board(board: Board, info: WorldInfo) -> Self {
        Self::from_board_internal(board, info, true)
    }

    fn from_board_internal(board: Board, info: WorldInfo, show_initial_hint: bool) -> Self {
        let boards = vec![board.clone()];
        let objects = load_objects(&board);
        let state = EngineState::new(board, info);
        let mut engine = Self {
            state,
            objects,
            boards,
            world_trailing: Vec::new(),
            board_raw: Vec::new(),
            board_errors: Vec::new(),
            monitor_mode: false,
        };
        if show_initial_hint {
            engine.show_dark_entry_hint();
        }
        engine
    }

    pub fn state(&self) -> &EngineState {
        &self.state
    }

    pub fn state_mut(&mut self) -> &mut EngineState {
        &mut self.state
    }

    /// Stores the input for the next stat loop. `tick_with_board_time` consumes
    /// it, so it cannot replay on a later cycle.
    pub fn set_tick_input(&mut self, input: TickInput) {
        self.state.set_tick_input(input);
    }

    /// Takes the one-shot "a stat-0 touch opened a text window before this
    /// cycle's tick" flag (`SRC/ELEMENTS.PAS:1391-1404`).
    pub(crate) fn take_touch_window_pending(&mut self) -> bool {
        self.state.take_touch_window_pending()
    }

    /// Stores the one-shot `InputKeyPressed` for the next monitor stat cycle
    /// (`SRC/ELEMENTS.PAS:1497-1501`). Unlike [`Engine::set_tick_input`], it
    /// does not seed the shared `PlayerDirX/Y`: the monitor tile is not a
    /// player stat and `GamePlayLoop` runs no stat-0 movement on the title
    /// screen (`SRC/GAME.PAS:1570-1577`, `1500-1502`).
    pub(crate) fn set_monitor_input(&mut self, key: Option<u8>) {
        self.state.tick_input = TickInput {
            key,
            ..TickInput::default()
        };
    }

    /// Discards a pending tick input (for example while ticks are frozen).
    pub fn clear_tick_input(&mut self) {
        self.state.clear_tick_input();
    }

    /// Sets `RandSeed` explicitly, the test/trace hook for reproducible runs
    /// (`--seed` in the binary). The reference `Randomize`s it from the DOS
    /// timer at startup (`SRC/ZZT.PAS:146`, DIV-104).
    pub fn seed_rng(&mut self, seed: u32) {
        self.state.rng = Rng::new(seed);
    }

    /// The live `RandSeed` value, recorded in debug/trace output (DIV-104).
    pub fn rng_seed(&self) -> u32 {
        self.state.rng.seed()
    }

    /// Runs `CurrentTick := Random(100)` (`SRC/GAME.PAS:1515`, `1564`). The TUI
    /// uses it for direct-play launches, which bypass `begin_play`.
    pub fn randomize_tick(&mut self) {
        self.state.randomize_tick();
    }

    /// Applies the reference unpause block (`SRC/GAME.PAS:1562-1567`): clear
    /// `GamePaused`, randomize `CurrentTick`, skip the current stat cycle, and
    /// mark the world as a saved game. The TUI calls it when a paused move
    /// succeeds.
    pub fn unpause(&mut self) {
        self.state.paused = false;
        self.state.reentered = false;
        self.state.passage_paused = false;
        self.state.current_stat_ticked = self.state.board.stats.len();
        self.state.randomize_tick();
        self.clear_tick_input();
        self.state.info.is_save = true;
    }

    /// Whether `GamePaused` is currently set (ADR 0068).
    pub fn is_paused(&self) -> bool {
        self.state.paused
    }

    /// Sets `GamePaused` without altering `CurrentStatTicked` (used when `P`
    /// pauses mid-cycle so stat 0 finishes Stage D and stops before stat 1).
    pub fn set_paused(&mut self, paused: bool) {
        self.state.paused = paused;
    }

    /// Enters `GamePaused` at a cycle boundary (`CurrentStatTicked :=
    /// Board.StatCount + 1`, `SRC/GAME.PAS:1516`, `1678-1682`, DIV-218).
    /// Used on play start and `.SAV` restore.
    pub fn begin_paused(&mut self) {
        self.state.paused = true;
        self.state.current_stat_ticked = self.state.board.stats.len();
    }

    /// Whether the paused cycle-boundary `InputUpdate` is due
    /// (`GamePaused and CurrentStatTicked > Board.StatCount`,
    /// `SRC/GAME.PAS:1580-1590`, DIV-218).
    pub(crate) fn paused_cycle_boundary_due(&self) -> bool {
        self.state.paused && self.state.current_stat_ticked >= self.state.board.stats.len()
    }

    /// Parks the active play cycle at `ElementPlayerTick` Stage C while a
    /// blocking modal (`S`/`?`/`H`/`F`/`Q`/`Esc`) is open, before Stage D and
    /// stats `1..` run (`SRC/ELEMENTS.PAS:1431-1456`, ADR 0068).
    pub(crate) fn park_for_modal(&mut self, player_ticks: bool) {
        let input = std::mem::take(&mut self.state.tick_input);
        self.state.stat_zero_stage_a_done = false;
        self.state.modal_resume = Some(ModalResume {
            player_ticks,
            tick: self.state.tick,
            input,
        });
    }

    /// Whether a play cycle is parked waiting for a Stage C modal to close.
    pub(crate) fn has_modal_resume(&self) -> bool {
        self.state.modal_resume.is_some()
    }

    /// Abandons a parked Stage C modal cycle when the modal exits play
    /// (`Q -> Y`, dead `Q`/`Esc`) so Stage D and stats `1..` never
    /// execute.
    pub(crate) fn abort_modal_resume(&mut self) {
        self.state.modal_resume = None;
        self.state.stat_zero_stage_a_done = false;
    }

    /// Resumes a parked Stage C modal cycle after the modal returns to play:
    /// runs Stage D (torch, energizer, board time), sets `CurrentStatTicked :=
    /// 1`, stops if paused, and ticks remaining stats `1..`.
    pub(crate) fn resume_after_modal(
        &mut self,
        hsecs: u32,
    ) -> Result<Vec<RunOutcome>, EngineError> {
        let Some(mut resume) = self.state.modal_resume.take() else {
            return Ok(Vec::new());
        };
        self.state.pending_board_time_hsecs =
            self.state.pending_board_time_hsecs.saturating_add(hsecs);
        if resume.player_ticks {
            let (player_x, player_y) = self.state.player_position();
            self.state.tick_torch_at(player_x, player_y);
            self.state.tick_energizer();
            let total_hsecs = std::mem::take(&mut self.state.pending_board_time_hsecs);
            if total_hsecs > 0 {
                self.advance_board_time(total_hsecs);
                self.apply_stat_shifts();
            }
        }
        self.state.current_stat_ticked = 1;
        if self.state.paused || self.state.reentered || self.state.passage_paused {
            self.state.paused = true;
            return Ok(Vec::new());
        }
        self.run_cycle(1, resume.tick, &mut resume.input)
    }

    /// Zeroes the pending movement delta while keeping the key/direction, as a
    /// touch proc does to the reference's global `InputDeltaX/Y`.
    pub fn cancel_tick_delta(&mut self) {
        self.state.cancel_tick_delta();
    }

    /// The reference's global `ElementDefs[E_PLAYER].Character`.
    pub fn player_character(&self) -> u8 {
        self.state.player_character()
    }

    /// Restores the process-global `ElementDefs[E_PLAYER].Character` carried
    /// across a `WorldLoad` (`SRC/ELEMENTS.PAS:1578`, `1322-1336`).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn set_player_character(&mut self, character: u8) {
        self.state.player_character = character;
    }

    /// The reference `PlayerDirX/Y` global (`SRC/GAMEVARS.PAS:151`), or `None`
    /// when it is `(0, 0)`.
    pub fn player_dir(&self) -> Option<(i16, i16)> {
        self.state.player_dir()
    }

    /// Restores the process-global `PlayerDirX/Y` carried across a `WorldLoad`
    /// (`SRC/GAMEVARS.PAS:151`, `SRC/ELEMENTS.PAS:1966-1970`).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn set_player_dir(&mut self, x: i16, y: i16) {
        self.state.set_player_dir(x, y);
    }

    /// Drains the direct `Sound(110)` movement-blip requests recorded by
    /// stat-backed `E_PLAYER` clones during the last cycle
    /// (`SRC/ELEMENTS.PAS:1393-1403`). The play loop applies the remaining
    /// `SoundEnabled`/audio-idle gate.
    pub fn take_movement_blips(&mut self) -> u32 {
        self.state.take_movement_blips()
    }

    /// Drains the base-screen writes recorded since the last drain
    /// (`SRC/GAME.PAS:366-399`, `1091-1161`; ADR 0061, ADR 0062). The TUI
    /// applies them to `ScreenBuffer` after each engine entry point that can
    /// record writes.
    pub fn take_screen_events(&mut self) -> Vec<ScreenEvent> {
        self.state.take_screen_events()
    }

    /// Returns and clears the one-shot stat-backed monitor exit signal
    /// (`SRC/ELEMENTS.PAS:1497-1501`).
    pub fn take_monitor_exit_requested(&mut self) -> bool {
        self.state.take_monitor_exit_requested()
    }

    /// Drains the one-shot key actions requested by stat-backed `E_PLAYER`
    /// clones during the last cycle (`SRC/ELEMENTS.PAS:1407-1456`).
    pub fn take_player_key_requests(&mut self) -> Vec<PlayerKeyRequest> {
        self.state.take_player_key_requests()
    }

    /// Returns and clears the one-shot `ReenterWhenZapped` pause signal.
    /// Public for the differential trace replay, which mirrors the TUI loop.
    #[doc(hidden)]
    pub fn take_reentered(&mut self) -> bool {
        self.state.take_reentered()
    }

    /// Returns and clears the one-shot passage-teleport pause signal.
    /// Public for the differential trace replay, which mirrors the TUI loop.
    #[doc(hidden)]
    pub fn take_passage_paused(&mut self) -> bool {
        self.state.take_passage_paused()
    }

    pub fn board(&self) -> &Board {
        &self.state.board
    }

    pub(crate) fn board_count(&self) -> usize {
        self.boards.len()
    }

    pub fn info(&self) -> &WorldInfo {
        &self.state.info
    }

    pub fn objects(&self) -> &[Object] {
        &self.objects
    }

    pub fn object(&self, stat_id: StatId) -> Option<&Object> {
        self.objects.get(stat_id)
    }

    pub fn object_mut(&mut self, stat_id: StatId) -> Option<&mut Object> {
        self.objects.get_mut(stat_id)
    }

    pub fn tile(&self, x: i16, y: i16) -> Option<Tile> {
        self.state.tile(x, y)
    }

    /// Returns whether `BoardDrawTile` would draw the tile at `(x, y)` in the
    /// current dark-room/torch state (SRC/GAME.PAS:371-376).
    pub fn tile_visible(&self, x: i16, y: i16) -> bool {
        self.state.tile_visible(x, y)
    }

    pub fn player_position(&self) -> (i16, i16) {
        self.state.player_position()
    }

    /// Returns whether the play loop has ended: the player's health reached
    /// zero (`SRC/ELEMENTS.PAS:1340-1346`). `#ENDGAME` sets health to zero
    /// (`SRC/OOP.PAS:695`), so a later `#GIVE HEALTH` revives the game.
    pub fn is_game_over(&self) -> bool {
        self.state.info.health <= 0
    }

    /// Records `TransitionDrawToFill(#219, $44)` from `GameWorldLoad`
    /// (`SRC/GAME.PAS:867`), which runs after a successful `WorldLoad`. The
    /// following board draw in the same entry point supersedes the fill.
    pub(crate) fn record_world_load_fill(&mut self) {
        self.state.record_transition_fill(219, 0x44);
    }

    /// Records the editable `SidebarPromptSlider(true, 66, 21, 'Game speed:;FS',
    /// TickSpeed)` screen (`SRC/GAME.PAS:458-499`): rows 21-23 are cleared, the
    /// prompt is written at column 66 in `$1F`, the `F....:....S` scale at
    /// column 66 row 23 in `$1E`, and the `#31` marker at column 67 + speed row
    /// 22 in the reference editing `$9F`. The monitor loop exit keeps row 5
    /// clear while this modal is open (DIV-158).
    pub(crate) fn record_speed_slider(&mut self, speed: u8) {
        for row in 21..=23 {
            self.state.record_sidebar_clear_line(row);
        }
        self.state.record_sidebar_text(21, 6, b"Game speed:", 0x1F);
        self.state.record_sidebar_text(23, 6, b"F....:....S", 0x1E);
        self.state
            .record_sidebar_text(22, 7 + speed.min(8), &[31], 0x9F);
    }

    /// Records `SidebarPromptYesNo`'s open clears of rows 3-5
    /// (`SRC/GAME.PAS:611-629`, clears at `613-615`). The prompt itself is a TUI
    /// overlay; the reference clears the base-screen rows before drawing it.
    pub(crate) fn open_sidebar_yes_no_prompt(&mut self) {
        for row in 3..=5 {
            self.state.record_sidebar_clear_line(row);
        }
    }

    /// Records `SidebarPromptString`'s open clears of rows 3-5
    /// (`SRC/GAME.PAS:631-644`, clears at `633-635`).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn open_sidebar_string_prompt(&mut self) {
        for row in 3..=5 {
            self.state.record_sidebar_clear_line(row);
        }
    }

    /// Records `GameDebugPrompt`'s open clears of rows 4-5
    /// (`SRC/GAME.PAS:1354-1409`, clears at `1361-1362`).
    pub(crate) fn open_sidebar_debug_prompt(&mut self) {
        for row in 4..=5 {
            self.state.record_sidebar_clear_line(row);
        }
    }

    /// Records `SidebarPromptYesNo`'s post-key `SidebarClearLine(5)`
    /// (`SRC/GAME.PAS:611-629`, clear at `627`). The prompt itself is a TUI
    /// overlay; only the base-screen clear is recorded (ADR 0062).
    pub(crate) fn close_sidebar_yes_no_prompt(&mut self) {
        self.state.record_sidebar_clear_line(5);
    }

    /// Records `SidebarPromptString`'s post-key row 3/4/5 clears
    /// (`SRC/GAME.PAS:631-644`, clears at `641-643`).
    pub(crate) fn close_sidebar_string_prompt(&mut self) {
        for row in 3..=5 {
            self.state.record_sidebar_clear_line(row);
        }
    }

    /// Mirrors the reference process-global `SoundEnabled` into the engine so
    /// `GameUpdateSidebar` snapshots record the correct sound row
    /// (`SRC/SOUNDS.PAS:348`, `SRC/GAME.PAS:1137-1140`).
    pub(crate) fn set_sound_enabled(&mut self, enabled: bool) {
        self.state.sound_enabled = enabled;
    }

    /// Sets `TickTimeDuration` from the reference speed slider:
    /// `TickTimeDuration := TickSpeed * 2` hundredths (`SRC/GAME.PAS:1511`).
    /// `TickSpeed` is stored as `0..=8` (`SRC/ZZT.PAS:166`); speed `0` means no
    /// wait. The message timer uses this value (`SRC/GAME.PAS:1157`).
    pub fn set_tick_speed(&mut self, speed: u8) {
        self.state.tick_time_duration = i16::from(speed.min(8)) * 2;
    }

    /// Number of additional stats the board can append before `add_stat` hits
    /// the reference `MAX_STAT` cap (`SRC/GAMEVARS.PAS:30`, `SRC/GAME.PAS:898-900`).
    /// `board.stats` includes the player at index 0, so the cap is
    /// `MAX_STAT + 1` entries and `add_stat` succeeds while
    /// `stats.len() <= MAX_STAT`. The port uses this as the debug sidebar's
    /// portable substitute for the reference's Turbo Pascal `MemAvail` heap
    /// readout (`SRC/GAME.PAS:1142-1144`).
    pub fn free_stat_slots(&self) -> usize {
        self.state.free_stat_slots()
    }

    pub fn flag_set(&self, flag: &str) -> bool {
        self.state.flag_set(flag)
    }

    pub fn set_flag(&mut self, flag: &str) {
        self.state.set_flag(flag);
    }

    pub fn clear_flag(&mut self, flag: &str) {
        self.state.clear_flag(flag);
    }

    pub fn messages(&self) -> &[String] {
        &self.state.messages
    }

    /// Clears the bottom-row message overlay and its `(0, 0)` timer.
    ///
    /// `GamePlayLoop` calls `DisplayMessage(0, '')` on every monitor entry,
    /// including each return from a title modal (`SRC/GAME.PAS:1503-1506`,
    /// `1628-1676`).
    /// `GamePromptEndPlay` also calls `BoardDrawBorder` when health is zero
    /// (`SRC/ELEMENTS.PAS:1302-1306`), and `BoardDrawBorder` redraws the board's
    /// bottom border row (`SRC/GAME.PAS:401-414`), which overwrites the
    /// game-over message written at screen row 24 (`SRC/ELEMENTS.PAS:67`).
    pub(crate) fn clear_message(&mut self) {
        self.state.display_message(0, "");
        // `DisplayMessage` removes the timer with `RemoveStat`, which queues the
        // runtime-object shift (`SRC/GAME.PAS:1151-1157`, `927-969`).
        self.apply_stat_shifts();
    }

    /// The current engine message and its reference color attribute
    /// (`9 + (P2 mod 7)`, `SRC/ELEMENTS.PAS:67`).
    pub fn message_state(&self) -> Option<(String, u8)> {
        self.state.stat_at(0, 0)?;
        // The stored bytes are CP437; decode at the draw boundary.
        let message = decode_cp437(self.state.board.info.message.as_bytes());
        if message.is_empty() {
            return None;
        }
        // `ElementMessageTimerTick` writes the line with the pre-decrement `P2`
        // (`SRC/ELEMENTS.PAS:67-68`). `DisplayMessage` does not draw the line
        // until the timer ticks (`SRC/GAME.PAS:1149-1160`), so `None` means the
        // line is not on screen yet.
        let p2 = self.state.message_line_p2?;
        Some((message.to_string(), 9 + (p2 % 7)))
    }

    /// Whether an `E_MESSAGE_TIMER` stat exists at `(0, 0)`. The reference
    /// suppresses the game-over message while one is active
    /// (`SRC/ELEMENTS.PAS:1345`).
    pub fn has_message_timer(&self) -> bool {
        self.state.stat_at(0, 0).is_some()
    }

    pub fn sounds(&self) -> &[SoundRequest] {
        &self.state.sounds
    }

    /// Runs one element tick for a stat.
    ///
    /// This is a lower-level helper for tests and callers that tick individual
    /// stats. It reads a copy of the stored [`TickInput`] without consuming it,
    /// so input mutations made by the tick (shot-delta clearing, touch delta
    /// cancellation) are not persisted across calls. Use
    /// [`Engine::tick_with_board_time`] for the one-shot cycle API that shares
    /// the input across all stats in a cycle.
    pub fn tick_stat(&mut self, stat_id: StatId) -> Result<Option<RunOutcome>, EngineError> {
        if stat_id == 0 {
            // Stat 0 is driven by `Engine::move_player` and the TUI; the loop
            // starts at 1 so the player is never double-ticked (ADR 0036).
            return Ok(None);
        }
        let mut input = self.state.tick_input;
        self.tick_stat_with_input(stat_id, &mut input)
    }

    /// The reference stat-loop gate (`SRC/GAME.PAS:1570-1573`): a stat ticks
    /// when `Cycle <> 0` and `CurrentTick mod Cycle = StatId mod Cycle`. Stat 0
    /// is `StatId = 0`, so it ticks when `CurrentTick mod Cycle = 0`. A negative
    /// Cycle is handled with the stat loop; the port's existing loop
    /// only gates positive cycles.
    fn player_cycle_ticks(&self, tick: i16) -> bool {
        let Some(stat) = self.state.board.stats.first() else {
            return false;
        };
        let cycle = stat.cycle;
        cycle != 0 && tick.rem_euclid(cycle) == 0
    }

    /// Whether stat 0 runs `ElementPlayerTick` on the current/next play cycle.
    /// When [`begin_stat_zero_stage_a`] has already advanced `CurrentTick` for
    /// this cycle, consults the live tick; otherwise peeks `tick + 1`.
    pub fn player_ticks_next_cycle(&self) -> bool {
        if self.state.stat_zero_stage_a_done {
            return self.player_cycle_ticks(self.state.tick);
        }
        let mut tick = self.state.tick + 1;
        if tick > 420 {
            tick = 1;
        }
        self.player_cycle_ticks(tick)
    }

    /// Runs `ElementPlayerTick` Stage A (`SRC/ELEMENTS.PAS:1322-1350`) at the
    /// top of stat 0's tick before movement/touch/shoot/keys (ADR 0068).
    pub(crate) fn begin_stat_zero_stage_a(&mut self) -> bool {
        let mut tick = self.state.tick + 1;
        if tick > 420 {
            tick = 1;
        }
        self.state.tick = tick;
        self.state.pre_cycle_energizer_ticks = None;
        self.state.pre_cycle_health = None;
        let player_ticks = self.player_cycle_ticks(tick);
        if player_ticks {
            self.state.update_player_color();
            if self.state.info.health <= 0 {
                if self.state.stat_at(0, 0).is_none() {
                    self.state
                        .display_message(32000, " Game over  -  Press ESCAPE");
                    self.apply_stat_shifts();
                }
                self.state.tick_time_duration = 0;
                self.state.sound_block_queueing = true;
            }
        }
        self.state.stat_zero_stage_a_done = true;
        player_ticks
    }

    /// Whether `SoundBlockQueueing` (`SRC/SOUNDS.PAS:36`) is currently set.
    #[cfg(test)]
    pub(crate) fn sound_block_queueing(&self) -> bool {
        self.state.sound_block_queueing
    }

    fn tick_stat_with_input(
        &mut self,
        stat_id: StatId,
        input: &mut TickInput,
    ) -> Result<Option<RunOutcome>, EngineError> {
        if stat_id >= self.objects.len() {
            return Err(EngineError::StatOutOfRange { stat: stat_id });
        }
        if !self.objects[stat_id].alive {
            return Ok(None);
        }

        let Some(stat) = self.state.board.stats.get(stat_id) else {
            return Ok(None);
        };
        // The message timer lives at `(0, 0)`, outside the 60x25 tile grid; it
        // is advanced by `tick_with_board_time`, not the stat loop.
        if stat.x == 0 && stat.y == 0 {
            return Ok(None);
        }
        let Some(tile) = self.state.tile(stat.x as i16, stat.y as i16) else {
            return Ok(None);
        };

        let outcome = match tile.element {
            E_PLAYER => {
                self.tick_player_clone(stat_id, input);
                None
            }
            E_MONITOR => {
                // `ElementMonitorTick` sets `GamePlayExitRequested` for the
                // reference key set (`SRC/ELEMENTS.PAS:1497-1501`).
                if input.key.is_some_and(monitor_exit_key) {
                    self.state.monitor_exit_requested = true;
                }
                None
            }
            E_OBJECT => self.tick_object(stat_id)?,
            E_SCROLL => {
                self.state.tick_scroll(stat_id);
                None
            }
            E_TRANSPORTER => {
                // `ElementTransporterTick` only redraws the transporter
                // (`SRC/ELEMENTS.PAS:653-657`); the glyph comes from the live
                // stat in `dynamic_character`.
                if let Some((x, y)) = self.state.stat_position(stat_id) {
                    self.state.draw_board_tile(x, y);
                }
                None
            }
            E_BEAR => {
                self.state.tick_bear(stat_id);
                None
            }
            E_RUFFIAN => {
                self.state.tick_ruffian(stat_id);
                None
            }
            E_LION => {
                self.state.tick_lion(stat_id);
                None
            }
            E_TIGER => {
                self.state.tick_tiger(stat_id);
                None
            }
            E_CENTIPEDE_HEAD => {
                self.state.tick_centipede_head(stat_id);
                None
            }
            E_CENTIPEDE_SEGMENT => {
                self.state.tick_centipede_segment(stat_id);
                None
            }
            E_SLIME => {
                self.state.tick_slime(stat_id);
                None
            }
            E_SHARK => {
                self.state.tick_shark(stat_id);
                None
            }
            E_SPINNING_GUN => {
                self.state.tick_spinning_gun(stat_id);
                None
            }
            E_BULLET => {
                self.state.tick_bullet(stat_id);
                None
            }
            E_STAR => {
                self.state.tick_star(stat_id);
                None
            }
            E_CONVEYOR_CW => {
                self.state.tick_conveyor(stat_id, 1);
                None
            }
            E_CONVEYOR_CCW => {
                self.state.tick_conveyor(stat_id, -1);
                None
            }
            E_DUPLICATOR => {
                // `ElementDuplicatorTick` runs the touch branch only when
                // `P1 > 4`; otherwise it just advances the animation counter.
                let reset_p1 = self.state.board.stats[stat_id].p1 > 4;
                let touch = self.state.tick_duplicator(
                    stat_id,
                    &self.objects,
                    input.delta_x,
                    input.delta_y,
                );
                let had_touch = touch.is_some();
                if let Some(touch) = touch {
                    if touch.board_edge {
                        // `ElementDuplicatorTick` calls the front tile's
                        // `TouchProc`, so an `E_BOARD_EDGE` front runs
                        // `ElementBoardEdgeTouch` (`SRC/ELEMENTS.PAS:973-975`,
                        // `1214-1258`). It uses stat 0's position for the entry
                        // coordinate and the player's input delta for the
                        // neighbor direction; a zero delta defaults to neighbor
                        // 3. The delta is zeroed only on a successful
                        // transition, so a missing neighbor or blocked entry
                        // leaves it intact.
                        let (player_x, player_y) = self.state.player_position();
                        let result =
                            self.cross_board(player_x, player_y, input.delta_x, input.delta_y, 0);
                        // The reference's `with Board.Stats[statId] do` still
                        // targets the same index after `BoardChange`, so the
                        // duplicator resets `P1` and recomputes `Cycle` on the
                        // resulting board's stat (`ELEMENTS.PAS:1002`, `1006`).
                        if let Some(stat) = self.state.board.stats.get_mut(stat_id) {
                            let p2 = stat.p2;
                            let new_cycle = (9 - p2 as i16) * 3;
                            stat.p1 = 0;
                            stat.cycle = new_cycle;
                            if let Some(object) = self.objects.get_mut(stat_id) {
                                object.ch = 0;
                                object.cycle = new_cycle;
                            }
                        }
                        if result == PlayerMove::Moved {
                            input.delta_x = 0;
                            input.delta_y = 0;
                        }
                    } else {
                        // The reference `TouchProc` mutates the global input delta
                        // (`SRC/ELEMENTS.PAS:973-975`), so later stats see a
                        // transporter/passage-cancelled delta.
                        input.delta_x = touch.delta_x;
                        input.delta_y = touch.delta_y;
                        if let Some(passage) = touch.passage {
                            self.teleport_passage(passage);
                            input.delta_x = 0;
                            input.delta_y = 0;
                        } else {
                            self.apply_touch_effects(touch);
                        }
                    }
                }
                // `ElementDuplicatorTick` writes `P1`/`Cycle` and draws `(X, Y)`
                // inside `with Board.Stats[statId]` after the touch, so a touch
                // that removed an earlier stat targets the shifted stat
                // (`SRC/ELEMENTS.PAS:1002-1006`).
                if let Some(stat) = self.state.board.stats.get_mut(stat_id) {
                    let p2 = stat.p2;
                    let new_cycle = (9 - p2 as i16) * 3;
                    let (alias_x, alias_y) = (stat.x as i16, stat.y as i16);
                    if reset_p1 {
                        stat.p1 = 0;
                    }
                    stat.cycle = new_cycle;
                    // Keep the OOP mirror in sync so `sync_stats` at the end of
                    // `tick_stat_with_input` does not clobber the Koopo tail
                    // write when `Board.Stats[statId]` is an `E_OBJECT`
                    // (`SRC/ELEMENTS.PAS:1002-1006`, DIV-124).
                    if let Some(object) = self.objects.get_mut(stat_id) {
                        if reset_p1 {
                            object.ch = 0;
                        }
                        object.cycle = new_cycle;
                    }
                    if had_touch {
                        self.state.draw_board_tile(alias_x, alias_y);
                    }
                }
                None
            }
            E_PUSHER => {
                self.state.tick_pusher(stat_id);
                None
            }
            E_BOMB => {
                self.state.tick_bomb(stat_id);
                None
            }
            E_BLINK_WALL => {
                self.state.tick_blink_wall(stat_id);
                None
            }
            _ => None,
        };

        // The reference `RemoveStat` shifts the stat array before `OopSend`
        // (`SRC/ELEMENTS.PAS:380-385`, `SRC/GAME.PAS:927-969`), so apply queued
        // shifts before processing sends. A send can queue further shifts, so
        // apply them again afterward (the second call is a no-op when the queue
        // is empty).
        self.apply_stat_shifts();
        self.process_pending_sends();
        self.apply_stat_shifts();
        self.sync_moved_objects();
        self.sync_non_object_objects();
        self.sync_stats();
        Ok(outcome)
    }

    /// Advances the tick counter and ticks every stat whose cycle matches.
    pub fn tick(&mut self) -> Result<Vec<RunOutcome>, EngineError> {
        self.tick_with_board_time(0)
    }

    /// Whether a text window interrupted the current cycle and the remaining
    /// stats are waiting for it to close (`SRC/TXTWIND.PAS:273`,
    /// `SRC/OOP.PAS:843`, `SRC/GAME.PAS:1570-1591`). The next tick resumes that
    /// cycle instead of advancing the tick counter.
    pub fn cycle_resume_pending(&self) -> bool {
        self.state.cycle_resume.is_some()
    }

    /// Runs one cycle's stat loop from `start`. A text window stops the loop
    /// (`TextWindowSelect` blocks inside the tick proc, `SRC/TXTWIND.PAS:273`,
    /// `SRC/OOP.PAS:843`), so the remaining stats resume after the window
    /// closes. The re-enter/passage pause and monitor exit stop the cycle
    /// without resuming (`SRC/GAME.PAS:1519-1568`).
    fn run_stat_loop(
        &mut self,
        start: StatId,
        tick: i16,
        input: &mut TickInput,
        outcomes: &mut Vec<RunOutcome>,
    ) -> Result<CycleStop, EngineError> {
        // Materialize runtime objects for stats appended before the loop
        // (notably the `(0, 0)` message timer `DisplayMessage` appends), and
        // drain any removal queued by that call.
        self.apply_stat_shifts();
        let mut stat_id = start;
        self.state.current_stat_ticked = start.saturating_sub(1);

        while stat_id < self.objects.len() {
            if !self.objects[stat_id].alive {
                stat_id += 1;
                self.state.current_stat_ticked = stat_id;
                continue;
            }
            let cycle = self.objects[stat_id].cycle;
            let ticked = cycle != 0 && tick.rem_euclid(cycle) == (stat_id as i16).rem_euclid(cycle);
            if ticked {
                // `CurrentStatTicked` names the stat being ticked; `RemoveStat`
                // and `BoardAttack` adjust it before the loop advances
                // (`SRC/GAME.PAS:942-943`, `1233-1234`, `1570-1576`).
                self.state.current_stat_ticked = stat_id;
                // The `(0, 0)` message timer is an ordinary stat in the
                // reference loop (`SRC/GAME.PAS:1151-1160`, `1570-1573`);
                // `GamePlayLoop` dispatches `ElementDefs[Board.Tiles[X][Y].Element].TickProc`
                // (`SRC/GAME.PAS:1573`). For a `(0, 0)` stat outside the 60x25
                // grid, `ElementMessageTimerTick` runs only while
                // `Board.Tiles[0][0].Element == E_MESSAGE_TIMER`; when it is
                // `E_BOARD_EDGE`, `ElementDefaultTick` is a no-op.
                let is_origin_stat = self
                    .state
                    .board
                    .stats
                    .get(stat_id)
                    .is_some_and(|stat| stat.x == 0 && stat.y == 0);
                if is_origin_stat {
                    if self.state.tile_0_0().element == E_MESSAGE_TIMER {
                        self.state.tick_message_timer_stat(stat_id);
                        self.apply_stat_shifts();
                    }
                } else if let Some(outcome) = self.tick_stat_with_input(stat_id, input)? {
                    outcomes.push(outcome);
                }
            }
            if self.state.text_window.is_some() {
                if self.state.window_origin.is_none() {
                    self.state.window_origin = Some(if self.monitor_mode {
                        WindowOrigin::Monitor
                    } else {
                        WindowOrigin::ObjectOrClone { stat_id }
                    });
                }
                let next = self.state.current_stat_ticked + 1;
                // `TextWindowSelect` calls `InputUpdate` in its loop
                // (`SRC/TXTWIND.PAS:287-290`), clearing the movement delta and
                // key before the interrupted cycle resumes. The closing
                // key's delta is merged in when the cycle resumes.
                let mut stored = *input;
                stored.delta_x = 0;
                stored.delta_y = 0;
                stored.shoot = false;
                stored.key = None;
                self.state.cycle_resume = Some((next, stored));
                return Ok(CycleStop::TextWindow);
            }
            // Advance `CurrentStatTicked` after the stat completes
            // (`SRC/GAME.PAS:1575`): if `paused` became true during
            // this stat, stop immediately with `CurrentStatTicked` pointing at
            // the next stat (`>= stats.len()` iff this was the last stat).
            stat_id = if ticked {
                self.state.current_stat_ticked + 1
            } else {
                stat_id + 1
            };
            self.state.current_stat_ticked = stat_id;
            if self.state.reentered || self.state.passage_paused || self.state.paused {
                self.state.paused = true;
                return Ok(CycleStop::Aborted);
            }
            if self.state.monitor_exit_requested {
                return Ok(CycleStop::Aborted);
            }
        }
        self.state.current_stat_ticked = self.state.board.stats.len();
        Ok(CycleStop::Complete)
    }

    /// Advances the tick with the elapsed board-clock hundredths applied in the
    /// reference order: the player color/glyph branch first, then the torch and
    /// energizer countdowns, then the `ElementPlayerTick` time block, then the
    /// other stats (`SRC/ELEMENTS.PAS:1322-1338`, `1459-1493`). The TUI uses
    /// this so the time-limit warning and torch/energizer cues queue in the same
    /// order as the reference; `tick()` keeps the previous no-clock behaviour
    /// for tests.
    pub(crate) fn tick_with_board_time(
        &mut self,
        hsecs: u32,
    ) -> Result<Vec<RunOutcome>, EngineError> {
        // The input applies to exactly one cycle; a later tick must not replay
        // an old movement (`InputUpdate` runs once per reference cycle,
        // `SRC/GAME.PAS:1585`). A frozen TUI clears it before it can reach a
        // clone.
        let mut input = std::mem::take(&mut self.state.tick_input);

        // A text window interrupted the previous cycle. `TextWindowSelect`
        // blocks inside the tick proc (`SRC/TXTWIND.PAS:273`, `SRC/OOP.PAS:843`),
        // so the reference ticks the remaining stats in the same cycle after
        // the window closes and only then advances `CurrentTick`
        // (`SRC/GAME.PAS:1570-1591`). Resume that cycle without the cycle-start
        // work.
        if let Some((start, mut stored_input)) = self.state.cycle_resume.take() {
            // The window's closing `InputUpdate` supplies the resumed cycle's
            // delta/key (`SRC/TXTWIND.PAS:287-290`); the pre-window input was
            // cleared when the window opened (N2/N5). `PlayerDirX/Y` stays the
            // stored pre-window value unless the closing key sets a direction.
            stored_input.delta_x = input.delta_x;
            stored_input.delta_y = input.delta_y;
            stored_input.shoot = input.shoot;
            stored_input.key = input.key;
            if input.direction_x != 0 || input.direction_y != 0 {
                stored_input.direction_x = input.direction_x;
                stored_input.direction_y = input.direction_y;
            }
            if self.state.info.health <= 0 {
                stored_input.delta_x = 0;
                stored_input.delta_y = 0;
                stored_input.shoot = false;
            }
            let tick = self.state.tick;
            return self.run_cycle(start, tick, &mut stored_input);
        }

        // If `GamePaused` was already set on an earlier cycle (not a fresh
        // Stage A/B/C cycle completing stat 0), the paused branch skips the
        // stat loop and never advances `CurrentTick` (`SRC/GAME.PAS:1519-1568`).
        let stage_a_done = std::mem::take(&mut self.state.stat_zero_stage_a_done);
        if self.state.paused && !stage_a_done {
            self.state.pre_cycle_energizer_ticks = None;
            self.state.pre_cycle_health = None;
            return Ok(Vec::new());
        }

        // Accumulate elapsed wall-clock hundredths across gated stat-0 cycles
        // (`Cycle > 1`) so real-time board time is never dropped on skipped
        // cycles (`SRC/ELEMENTS.PAS:1481-1483`).
        self.state.pending_board_time_hsecs =
            self.state.pending_board_time_hsecs.saturating_add(hsecs);

        // `GamePlayLoop` ticks stat 0 only when `CurrentTick mod Cycle = 0`
        // (`SRC/GAME.PAS:1570-1573`). Stat 0 owns Stage A (`update_player_color`
        // + health-zero/sound-block) and Stage D (torch/energizer/time blocks).
        let tick = if stage_a_done {
            self.state.tick
        } else {
            let mut next_tick = self.state.tick + 1;
            if next_tick > 420 {
                next_tick = 1;
            }
            next_tick
        };
        let player_ticks = self.player_cycle_ticks(tick);
        if player_ticks && self.state.info.health <= 0 {
            // `ElementPlayerTick` clears the input in its health-zero branch
            // (`SRC/ELEMENTS.PAS:1340-1347`). A gated-out stat 0 does not run
            // that branch, so later player clones still see `InputUpdate`'s
            // delta.
            input.delta_x = 0;
            input.delta_y = 0;
            input.shoot = false;
        }
        self.state.tick = tick;
        if player_ticks {
            if !stage_a_done {
                // Standalone `tick()` callers did not run `begin_stat_zero_stage_a`
                // before movement; run Stage A here using any pre-move snapshots.
                if self.state.pre_cycle_energizer_ticks.is_none() {
                    self.state.pre_cycle_energizer_ticks = Some(self.state.info.energizer_ticks);
                }
                self.state.update_player_color();
                let cycle_health = self
                    .state
                    .pre_cycle_health
                    .take()
                    .unwrap_or(self.state.info.health);
                if cycle_health <= 0 {
                    if self.state.stat_at(0, 0).is_none() {
                        self.state
                            .display_message(32000, " Game over  -  Press ESCAPE");
                        self.apply_stat_shifts();
                    }
                    // `ElementPlayerTick` health-zero branch (`SRC/ELEMENTS.PAS:1340-1349`):
                    // `TickTimeDuration := 0` and `SoundBlockQueueing := true`
                    // only run when stat 0 started the tick at zero health.
                    self.state.tick_time_duration = 0;
                    self.state.sound_block_queueing = true;
                }
            }
            // Stage D (`SRC/ELEMENTS.PAS:1459-1493`): runs
            // even when `P`, passage, or reenter set `GamePaused` during stat 0.
            let (player_x, player_y) = self.state.player_position();
            self.state.tick_torch_at(player_x, player_y);
            self.state.tick_energizer();
            let total_hsecs = std::mem::take(&mut self.state.pending_board_time_hsecs);
            if total_hsecs > 0 {
                self.advance_board_time(total_hsecs);
                self.apply_stat_shifts();
            }
        } else {
            // A gated-out stat 0 leaves `pending_board_time_hsecs` intact for
            // the next matching cycle.
            self.state.pre_cycle_energizer_ticks = None;
            self.state.pre_cycle_health = None;
        }
        // `GamePlayLoop` increments `CurrentStatTicked` after stat 0
        // (`SRC/GAME.PAS:1575`) and checks `GamePaused` before stat 1
        // (`1519`).
        self.state.current_stat_ticked = 1;
        if self.state.paused || self.state.reentered || self.state.passage_paused {
            self.state.paused = true;
            return Ok(Vec::new());
        }
        self.run_cycle(1, tick, &mut input)
    }

    /// Runs one title/monitor stat cycle. `GameTitleLoop` calls `GamePlayLoop`
    /// with `GamePaused = false` and `GameStateElement = E_MONITOR`
    /// (`SRC/GAME.PAS:1619-1626`, `1500-1502`), so board-0 stats tick from
    /// stat 0 (`SRC/GAME.PAS:1570-1591`). Stat 0 is the monitor tile, so
    /// `ElementMonitorTick` sees the cycle's key and sets
    /// `GamePlayExitRequested` before `GameTitleLoop` handles it
    /// (`SRC/ELEMENTS.PAS:1497-1501`); the player-only work in
    /// `ElementPlayerTick` (torch, energizer, board time, game-over) does not
    /// run (`SRC/ELEMENTS.PAS:1459-1493`).
    pub(crate) fn tick_monitor(&mut self) -> Result<Vec<RunOutcome>, EngineError> {
        // `GamePlayLoop` calls `InputUpdate` at the cycle boundary and starts
        // the stat loop at 0 (`SRC/GAME.PAS:1580-1591`). The TUI stores the
        // key through `set_monitor_input`; a leftover play input is discarded.
        let mut input = std::mem::take(&mut self.state.tick_input);

        // A title stat opened a text window; resume the remaining stats in the
        // same cycle after it closes (`SRC/TXTWIND.PAS:362-366`,
        // `SRC/GAME.PAS:1570-1591`).
        if let Some((start, mut stored_input)) = self.state.cycle_resume.take() {
            let tick = self.state.tick;
            return self.run_cycle(start, tick, &mut stored_input);
        }

        self.state.tick += 1;
        if self.state.tick > 420 {
            self.state.tick = 1;
        }
        let tick = self.state.tick;
        self.run_cycle(0, tick, &mut input)
    }

    /// Advances `CurrentTick` (1..=420) and resets `CurrentStatTicked := 0`
    /// without running stats, used by the paused cycle boundary
    /// (`SRC/GAME.PAS:1580-1590`, DIV-218).
    pub(crate) fn advance_paused_cycle_tick(&mut self) {
        self.state.tick += 1;
        if self.state.tick > 420 {
            self.state.tick = 1;
        }
        self.state.current_stat_ticked = 0;
    }

    /// Runs the stat loop and finishes the cycle when it completes: the
    /// `(0, 0)` message timer ticks after the loop and queued stat shifts are
    /// applied (`SRC/GAME.PAS:1570-1591`).
    fn run_cycle(
        &mut self,
        start: StatId,
        tick: i16,
        input: &mut TickInput,
    ) -> Result<Vec<RunOutcome>, EngineError> {
        let mut outcomes = Vec::new();
        match self.run_stat_loop(start, tick, input, &mut outcomes)? {
            CycleStop::TextWindow | CycleStop::Aborted => {}
            CycleStop::Complete => {
                self.apply_stat_shifts();
            }
        }
        Ok(outcomes)
    }
}

#[cfg(test)]
mod tests;
