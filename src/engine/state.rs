//! Core engine state, RNG, screen recording, and board/stat mutation helpers.

#[cfg(not(target_arch = "wasm32"))]
use std::time::{SystemTime, UNIX_EPOCH};

use crate::cp437::{decode_cp437, encode_cp437};
use crate::oop::{Item, Object, OopError, StatId, Tile as OopTile};
use crate::sound::{SoundPattern, SoundRequest};
use crate::world::{
    BOARD_HEIGHT, BOARD_WIDTH, Board, PascalString, Stat, Tile, WorldError, WorldInfo,
};

use super::{
    COLOR_SPECIAL_MIN, CellAppearance, E_BOARD_EDGE, E_EMPTY, E_MESSAGE_TIMER, E_PLAYER, E_STAR,
    SCREEN_HEIGHT, SCREEN_WIDTH, SIDEBAR_WIDTH, ScreenEvent, TextWindow, board_cell,
    color_for_tile_match, element_cycle, element_def, game_update_sidebar_cells,
    is_placeable_on_top, is_visible_in_dark, is_walkable, oop_place_tile_color,
};

pub(super) const MAX_STAT: usize = 150;
pub const TORCH_DURATION: i16 = 200;
pub(super) const TORCH_DX: i16 = 8;
pub(super) const TORCH_DY: i16 = 5;
pub(super) const TORCH_DIST_SQR: i16 = 50;

/// The DOS wall clock's hundredths per minute (`sec * 100 + hSec`, with `sec`
/// in `0..=59`). `SoundHasTimeElapsed` computes the elapsed difference modulo
/// this value (`SRC/SOUNDS.PAS:168-173`).
pub(super) const BOARD_CLOCK_HSECS: i32 = 6000;

/// `ElementEnergizerTouch` pattern (`SRC/ELEMENTS.PAS:704-710`).
pub(super) const SOUND_ENERGIZER_TOUCH: &[u8] = &[
    32, 3, 35, 3, 36, 3, 37, 3, 53, 3, 37, 3, 35, 3, 32, 3, 48, 3, 35, 3, 36, 3, 37, 3, 53, 3, 37,
    3, 35, 3, 32, 3, 48, 3, 35, 3, 36, 3, 37, 3, 53, 3, 37, 3, 35, 3, 32, 3, 48, 3, 35, 3, 36, 3,
    37, 3, 53, 3, 37, 3, 35, 3, 32, 3, 48, 3, 35, 3, 36, 3, 37, 3, 53, 3, 37, 3, 35, 3, 32, 3, 48,
    3, 35, 3, 36, 3, 37, 3, 53, 3, 37, 3, 35, 3, 32, 3, 48, 3, 35, 3, 36, 3, 37, 3, 53, 3, 37, 3,
    35, 3, 32, 3,
];

/// `DamageStat` death pattern (`SRC/GAME.PAS:1196`).
pub(super) const SOUND_PLAYER_DEATH: &[u8] = &[
    32, 3, 35, 3, 39, 3, 48, 3, 39, 3, 42, 3, 50, 3, 55, 3, 53, 3, 56, 3, 64, 3, 69, 3, 16, 10,
];

/// `BoardPassageTeleport` pattern (`SRC/GAME.PAS:1349`).
pub(super) const SOUND_BOARD_CHANGE: &[u8] = &[
    48, 1, 52, 1, 55, 1, 49, 1, 53, 1, 56, 1, 50, 1, 54, 1, 57, 1, 51, 1, 55, 1, 58, 1, 52, 1, 56,
    1, 64, 1,
];

/// `ElementPlayerTick` time-limit warning (`SRC/ELEMENTS.PAS:1486`).
pub(super) const SOUND_TIME_LIMIT_WARNING: &[u8] =
    &[64, 6, 69, 6, 64, 6, 53, 6, 64, 6, 69, 6, 64, 10];

/// Errors produced while constructing or ticking the engine.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("current board index {index} is out of range for {count} boards")]
    BoardOutOfRange { index: i16, count: usize },
    #[error("stat {stat} is out of range")]
    StatOutOfRange { stat: usize },
    #[error(transparent)]
    Oop(#[from] OopError),
    #[error("saved game I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    World(#[from] WorldError),
}

/// Result of a player movement request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerMove {
    /// The move was accepted. The player may have walked, been teleported, or
    /// had the input delta consumed by a board-edge/passage/transporter touch.
    Moved,
    /// The target tile is blocked by a wall or other obstacle.
    Blocked,
    /// The target tile is outside the 60x25 board.
    OutOfBounds,
}

/// Random source matching Turbo Pascal 5.5's `Random` (`ZZT.EXE` 3.2).
///
/// Turbo Pascal 5.5's `RandSeed` is a 32-bit LCG
/// (`RandSeed := RandSeed * 134775813 + 1`) and `Random(Range)` returns
/// `(RandSeed >> 16) mod Range` (16-bit unsigned `DIV BX` remainder, verified
/// directly from `ZZT.EXE` 3.2 `1BE1:1150` and live `DUNGEONS.ZZT` traces;
/// matches `src/audio.rs::tp_random`). The reference calls `Random(...)` in
/// `SRC/ELEMENTS.PAS`, `SRC/GAME.PAS`, and `SRC/OOP.PAS`, so the sequence must
/// match `ZZT.EXE` 3.2 for a given seed.
///
/// The reference `Randomize`s the seed from the DOS timer once at startup
/// (`SRC/ZZT.PAS:146`). The binary uses [`Rng::from_clock`] for normal play;
/// tests and traces force a seed with [`Engine::seed_rng`] so they stay
/// reproducible (DIV-104, ADR 0052 amendment).
#[derive(Debug, Clone)]
pub struct Rng {
    state: u32,
}

impl Rng {
    pub fn new(seed: u32) -> Self {
        Self { state: seed }
    }

    /// Seeds the generator from the system clock, the portable stand-in for the
    /// reference `Randomize` (`SRC/ZZT.PAS:146`). The high and low halves of the
    /// nanosecond timestamp are mixed so a short-lived process still gets a
    /// varying seed.
    pub fn from_clock() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos() as u64)
                .unwrap_or(0);
            Self::new(((nanos >> 32) ^ nanos) as u32)
        }
        #[cfg(target_arch = "wasm32")]
        {
            // `SystemTime::now()` panics on `wasm32-unknown-unknown`. Browser
            // callers seed via `Engine::seed_rng` from JS entropy on startup.
            Self::new(0x5A5A_5401)
        }
    }

    /// The live 32-bit `RandSeed` value. Recorded in trace/debug output so a
    /// reported run can be reproduced with `--seed` (DIV-104).
    pub fn seed(&self) -> u32 {
        self.state
    }

    pub fn next(&mut self, max: i16) -> i16 {
        // The reference only passes positive ranges; a non-positive range is
        // a port-only safety guard and does not advance the sequence.
        if max <= 0 {
            return 0;
        }
        self.state = self.state.wrapping_mul(134_775_813).wrapping_add(1);
        (((self.state >> 16) as u16) % (max as u16)) as i16
    }
}

impl Default for Rng {
    fn default() -> Self {
        Self::new(0x5EED_1234)
    }
}

/// `DisplayMessage` converts ticks to message-timer cycles with
/// `P2 := ticks div (TickTimeDuration + 1)` (`SRC/GAME.PAS:1157`).
pub(super) fn message_timer_p2(ticks: i16, tick_time_duration: i16) -> u8 {
    let ticks = ticks.max(0);
    let divisor = tick_time_duration.max(0) + 1;
    (ticks / divisor) as u8
}

/// `ElementMonitorTick` exit keys (`SRC/ELEMENTS.PAS:1497-1501`). The TUI
/// shares this reference set through [`Engine::set_monitor_input`] instead of
/// duplicating it.
pub(crate) fn monitor_exit_key(key: u8) -> bool {
    matches!(
        key,
        27 | b'A' | b'E' | b'H' | b'N' | b'P' | b'Q' | b'R' | b'S' | b'W' | b'|'
    )
}

/// Terminal-neutral input for one reference tick cycle (`InputDeltaX/Y`,
/// `InputShiftPressed`, `InputKeyPressed`, and `PlayerDirX/Y`,
/// `SRC/ELEMENTS.PAS:1315-1496`). The TUI builds it from a key event; the
/// engine never imports terminal types. It is one-shot: `tick_with_board_time`
/// consumes it before the stat loop.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TickInput {
    /// Reference `InputDeltaX/Y`; zero means no movement this cycle.
    pub delta_x: i16,
    pub delta_y: i16,
    /// Whether the shot branch runs (`InputShiftPressed` or Space).
    pub shoot: bool,
    /// Reference `PlayerDirX/Y`, the last movement/shoot direction.
    pub direction_x: i16,
    pub direction_y: i16,
    /// The uppercased CP437 key byte (`InputKeyPressed`), when one was pressed.
    pub key: Option<u8>,
}

/// A reference `ElementPlayerTick` key action requested by a stat-backed
/// `E_PLAYER` clone (`SRC/ELEMENTS.PAS:1407-1456`). The engine cannot block on
/// a modal, so it queues the request for the play loop, the same one-shot model
/// as `monitor_exit_requested` (ADR 0036).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerKeyRequest {
    /// `#27`/`Q`: `GamePromptEndPlay` (`SRC/ELEMENTS.PAS:1431-1433`).
    EndPlay,
    /// `S`: `GameWorldSave` (`1434-1436`).
    Save,
    /// `P`: `GamePaused := true` while healthy (`1437-1440`).
    Pause,
    /// `B`: toggle `SoundEnabled` and clear the queue (`1441-1446`).
    ToggleSound,
    /// `H`/`F`: `TextWindowDisplayFile` (`1447-1452`).
    Help(PlayerHelpFile),
    /// `?`: `GameDebugPrompt` (`1453-1456`).
    DebugPrompt,
}

/// The `GAME.HLP`/`ORDER.HLP` choice of a [`PlayerKeyRequest::Help`]
/// (`SRC/ELEMENTS.PAS:1447-1452`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerHelpFile {
    Game,
    Order,
}

/// The reference `InputKeyPressed` after one player stat runs the key `case`
/// (`SRC/ELEMENTS.PAS:1407-1456`): `B` rewrites it to Space (`1441-1446`), `?`
/// clears it (`1453-1456`), and the modal branches consume it
/// (`GamePromptEndPlay` sets `#0`, `1302-1313`; a help/save window returns with
/// its close key). The port treats every modal as one-shot, so the shared key is
/// cleared for the remaining stats in the cycle.
pub(crate) fn reference_key_after_player_case(key: u8) -> Option<u8> {
    match key {
        b'B' => Some(b' '),
        b'?' | b'S' | b'H' | b'F' | 27 | b'Q' => None,
        other => Some(other),
    }
}

/// Why a cycle's stat loop stopped (`SRC/GAME.PAS:1570-1591`).
pub(super) enum CycleStop {
    /// Every stat ticked and the cycle can finish.
    Complete,
    /// A text window opened; the remaining stats resume after it closes.
    TextWindow,
    /// A re-enter/passage pause or monitor exit stopped the cycle.
    Aborted,
}

/// The reference `Message*NotShown` process globals (`SRC/GAMEVARS.PAS:163-172`).
/// `ResetMessageNotShownFlags` runs only in `WorldCreate`
/// (`SRC/GAME.PAS:331-335`, `SRC/ELEMENTS.PAS:1503-1516`), so a menu world or
/// saved-game load carries the session values instead of resetting them.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MessageFlags {
    pub ammo: bool,
    pub gem: bool,
    pub torch: bool,
    pub forest: bool,
    pub fake: bool,
    pub energizer: bool,
    pub no_shooting: bool,
    pub out_of_ammo: bool,
    pub out_of_torches: bool,
    pub room_not_dark: bool,
    pub hint_torch: bool,
}

/// Mutable game state that backs the ZZT-OOP host interface.
/// Origin of an open OOP/scroll text window so closing it resumes the exact
/// reference site (`SRC/TXTWIND.PAS:287-291, 362`, `SRC/ELEMENTS.PAS:1387-1405`,
/// `SRC/GAME.PAS:1539-1567`, ADR 0068).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowOrigin {
    /// Opened by stat 0's `TouchProc` in Stage B (`SRC/ELEMENTS.PAS:1391-1392`).
    StatZeroScrollTouch,
    /// Opened by the paused branch's `TouchProc` (`SRC/GAME.PAS:1540-1541`).
    PausedScrollTouch,
    /// Opened by a stat `>= 1` object or player clone (`SRC/OOP.PAS:843`).
    ObjectOrClone { stat_id: StatId },
    /// Opened by a board-0 monitor-mode object (`GameTitleLoop`).
    Monitor,
    /// Opened by an entry-tile scroll during `ElementBoardEdgeTouch`
    /// (`SRC/ELEMENTS.PAS:1240-1255`).
    BoardEdgeScroll {
        old_board: usize,
        entry_x: i16,
        entry_y: i16,
        delta_x: i16,
        delta_y: i16,
        source_stat: StatId,
        from_paused: bool,
    },
}

/// Parked mid-cycle state when a blocking modal (`S`/`?`/`H`/`F`/`Q`/`Esc`)
/// opens inside `ElementPlayerTick` Stage C (`SRC/ELEMENTS.PAS:1431-1456`,
/// ADR 0068). Stage D and stats `1..` resume when the modal returns to
/// play, or are abandoned if the modal exits play (`Q -> Y`).
#[derive(Debug, Clone, Copy)]
pub(super) struct ModalResume {
    pub(super) player_ticks: bool,
    pub(super) tick: i16,
    pub(super) input: TickInput,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PendingBoardEdgeEntry {
    pub(super) old_board: i16,
    pub(super) entry_x: i16,
    pub(super) entry_y: i16,
}

#[derive(Debug, Clone)]
pub struct EngineState {
    pub board: Board,
    /// The reference `Board.Stats[-1]` record for this session. It survives
    /// `BoardChange` because DOS never reinitializes `Board.Tiles[61]` after
    /// `BoardCreate` (`SRC/GAMEVARS.PAS:130-136`). See [`DummyStat`].
    pub(super) dummy_stat: DummyStat,
    pub info: WorldInfo,
    pub tick: i16,
    /// The reference's DOS wall clock in hundredths (`sec * 100 + hSec`,
    /// `0..=5999`) that `SoundHasTimeElapsed(World.Info.BoardTimeHsec, 100)`
    /// compares against (`SRC/ELEMENTS.PAS:1481-1483`,
    /// `SRC/SOUNDS.PAS:156-182`). The port derives it from the play-time
    /// hundredths supplied by the TUI, so paused/modal/menu time is excluded
    /// (DIV-092). It is runtime-only and not part of `.SAV`; it starts from the
    /// saved `BoardTimeHsec` timestamp so the first-second phase is kept
    /// (DIV-093, ADR 0055).
    pub(super) board_clock_hsec: i32,
    pub rng: Rng,
    pub messages: Vec<String>,
    pub text_window: Option<TextWindow>,
    pub sounds: Vec<SoundRequest>,
    /// Reference `TickTimeDuration` in hundredths (`SRC/GAME.PAS:1511`). The
    /// message timer divides its requested ticks by `TickTimeDuration + 1`
    /// (`SRC/GAME.PAS:1157`). Speed mapping is deferred to Milestone 32, so this
    /// keeps the reference default (`TickSpeed = 4`, `SRC/ZZT.PAS:166`).
    pub tick_time_duration: i16,
    pub(super) message_ammo_not_shown: bool,
    pub(super) message_gem_not_shown: bool,
    pub(super) message_torch_not_shown: bool,
    pub(super) message_forest_not_shown: bool,
    pub(super) message_fake_not_shown: bool,
    pub(super) message_energizer_not_shown: bool,
    pub(super) message_no_shooting_not_shown: bool,
    pub(super) message_out_of_ammo_not_shown: bool,
    pub(super) message_out_of_torches_not_shown: bool,
    pub(super) message_room_not_dark_not_shown: bool,
    pub(super) message_hint_torch_not_shown: bool,
    pub(super) moved_stats: Vec<(StatId, i16, i16)>,
    /// Stats removed since the runtime objects were last synced. Each entry is
    /// the index at removal time; the engine removes the matching runtime
    /// object in the same order, mirroring `RemoveStat`'s immediate shift
    /// (`SRC/GAME.PAS:965-967`). The interpreter drains this during an OOP pass
    /// so `Board.Stats[statId]` resolves to the shifted stat.
    pub(super) stat_shifts: Vec<StatId>,
    /// Reference `CurrentStatTicked` (`SRC/GAME.PAS:1516`, `1587`): the stat
    /// index currently being ticked. `RemoveStat` and `BoardAttack` decrement
    /// it when they remove a stat at or before the cursor.
    pub(super) current_stat_ticked: StatId,
    pub(super) pending_sends: Vec<(StatId, String)>,
    pub(super) reentered: bool,
    /// Whether `BoardPassageTeleport` set `GamePaused := true`
    /// (`SRC/GAME.PAS:1348`). The TUI consumes this one-shot signal after the
    /// move, like `reentered`.
    pub(super) passage_paused: bool,
    /// Whether the last player touch zeroed the input delta, as
    /// `ElementBoardEdgeTouch`/`ElementTransporterTouch`/`ElementPassageTouch`
    /// do (`SRC/ELEMENTS.PAS:1251-1252`, `649-650`, `1090-1095`). The TUI uses
    /// this to suppress the movement blip, which the reference skips when the
    /// touch consumes the move.
    pub(super) move_cancelled: bool,
    /// Whether a stat-0 touch opened a text window before the cycle tick. The
    /// reference blocks inside `ElementPlayerTick`, then finishes the same
    /// tick after the window closes (`SRC/ELEMENTS.PAS:1391-1493`).
    pub(super) touch_window_pending: bool,
    /// The stat currently executing as a scroll. `ElementScrollTouch` passes
    /// `'Scroll'` as the `OopExecute` name (`SRC/ELEMENTS.PAS:1036`), so the
    /// window title stays "Scroll" even if the program changes its own tile
    /// (`SRC/OOP.PAS:831-841`; scroll title quirk).
    pub(super) scroll_text_source: Option<StatId>,
    /// One-shot input for the next stat loop (`InputDeltaX/Y`,
    /// `InputShiftPressed`, `InputKeyPressed`, `PlayerDirX/Y`).
    pub(crate) tick_input: TickInput,
    /// Whether a stat-backed `E_MONITOR` tick requested `GamePlayExitRequested`
    /// (`SRC/ELEMENTS.PAS:1497-1501`). The TUI consumes this one-shot signal
    /// after the tick and returns to the title/monitor menu.
    pub(super) monitor_exit_requested: bool,
    /// One-shot key actions requested by a stat-backed `E_PLAYER` clone's
    /// `ElementPlayerTick` key `case` (`SRC/ELEMENTS.PAS:1407-1456`). The play
    /// loop drains them after the cycle, like `monitor_exit_requested`.
    pub(super) player_key_requests: Vec<PlayerKeyRequest>,
    /// Reference `ElementDefs[E_PLAYER].Character` (`SRC/ELEMENTS.PAS:1322-1336`).
    /// It is a process-global initialized once by `InitElementDefs` to `#2`
    /// (`SRC/ELEMENTS.PAS:1578`). The reference toggles it once for every
    /// `E_PLAYER` stat tick, so N player stats flip it N times per cycle.
    /// `WorldLoad` does not reinitialize it (`SRC/GAME.PAS:691-761`), so it is
    /// carried across world/saved-game loads; only `WorldCreate`/editor exit
    /// (`InitElementsGame`, `SRC/GAME.PAS:331`, `SRC/EDITOR.PAS:935`) reset it
    /// to `#2`. A fresh engine starts at `#2`, and the TUI carries the value
    /// across menu loads in `apply_loaded_engine`.
    pub player_character: u8,
    /// Reference `PlayerDirX/Y` (`SRC/GAMEVARS.PAS:151`), the process-global
    /// last movement/shoot direction. Every player stat writes it in its
    /// shoot/movement branch (`SRC/ELEMENTS.PAS:1353-1354`, `1388-1389`).
    /// `InitEditorStatSettings` resets it to `(0, 0)` on `WorldCreate`
    /// (`SRC/ELEMENTS.PAS:1966-1970`); `WorldLoad` does not, so a menu
    /// world/saved-game load carries it like the other process globals. A fresh
    /// engine starts at `(0, 0)`.
    pub(crate) player_dir_x: i16,
    pub(crate) player_dir_y: i16,
    /// Direct `Sound(110)` movement-blip requests from stat-backed `E_PLAYER`
    /// clones (`SRC/ELEMENTS.PAS:1393-1403`). The reference plays the direct
    /// tone only while `SoundEnabled and not SoundIsPlaying`; the engine records
    /// a request only when no queued sound was staged earlier in the cycle
    /// (`SoundIsPlaying`), and the TUI applies the remaining `SoundEnabled` and
    /// live-audio-idle gate.
    pub(super) movement_blips: u32,
    /// `EnergizerTicks` at the start of the cycle, before this cycle's movement
    /// touch and before the end-of-tick countdown. The reference's color/glyph
    /// branch runs before both, so it observes this value (`SRC/ELEMENTS.PAS:1322-1338`).
    pub(super) pre_cycle_energizer_ticks: Option<i16>,
    /// `World.Info.Health` at the start of the cycle, before this cycle's
    /// movement touch. `ElementPlayerTick` checks health before the movement
    /// (`SRC/ELEMENTS.PAS:1340-1349`), so a move that kills the player still
    /// lets that tick's torch/energizer/time cues and later-stat sounds play;
    /// only the next stat-0 tick sets `SoundBlockQueueing` (DIV-036).
    pub(super) pre_cycle_health: Option<i16>,
    /// Whether `ElementPlayerTick` Stage A (`SRC/ELEMENTS.PAS:1322-1350`) has
    /// already run for the current cycle (ADR 0068).
    pub(super) stat_zero_stage_a_done: bool,
    /// Elapsed board-clock hundredths accumulated across gated stat-0 cycles
    /// (`Cycle > 1`) so board time is never dropped on skipped cycles
    /// (`SRC/ELEMENTS.PAS:1481-1483`).
    pub(super) pending_board_time_hsecs: u32,
    /// Whether `GamePaused` (`SRC/GAME.PAS:1519`) is active. Owned by `Engine`
    /// so stat 0 (via `P`, passage, or reenter) and later stats stop
    /// immediately before the next stat (ADR 0068).
    pub(super) paused: bool,
    /// Parked mid-cycle state when a modal opens inside Stage C.
    pub(super) modal_resume: Option<ModalResume>,
    /// Where the currently open OOP/scroll text window originated.
    pub(super) window_origin: Option<WindowOrigin>,
    /// Shift+direction delta from the key that closed the active text window
    /// (`SRC/TXTWIND.PAS:287-291, 362`).
    pub(super) window_close_delta: Option<(i16, i16)>,
    /// Reference `SoundBlockQueueing` (`SRC/SOUNDS.PAS:36`), set by the
    /// `ElementPlayerTick` health-zero branch (`SRC/ELEMENTS.PAS:1349`) and
    /// reset when `GamePlayLoop` exits (`SRC/GAME.PAS:1607`). Requests queued
    /// while it is set are dropped at their call site, matching
    /// `SoundQueue`'s guard (`SRC/SOUNDS.PAS:62`); playback already in the
    /// output continues.
    pub(super) sound_block_queueing: bool,
    /// `P2` used by the last `ElementMessageTimerTick` message-line write. The
    /// reference writes the line before decrementing `P2`
    /// (`SRC/ELEMENTS.PAS:67-68`), and `DisplayMessage` does not draw the line
    /// until the timer ticks (`SRC/GAME.PAS:1149-1160`), so this is `None`
    /// until the first timer tick.
    pub(super) message_line_p2: Option<u8>,
    /// Reference `Board.Tiles[0][0]` (`SRC/GAMEVARS.PAS:144`, `SRC/GAME.PAS:291-298`).
    /// `BoardCreate` initializes it to `TileBoardEdge`, while `BoardOpen` only
    /// decodes `Tiles[1..60][1..25]` (`SRC/GAME.PAS:216-245`) and never resets
    /// it. `DisplayMessage` (`AddStat(0, 0, E_MESSAGE_TIMER, ...)`) stores its
    /// previous value in the timer stat's `Under` and sets it to
    /// `E_MESSAGE_TIMER`; `RemoveStat` on a `(0, 0)` stat restores `Under` back
    /// into it (`SRC/GAME.PAS:907, 916-920, 945`), and `GamePlayLoop` dispatches
    /// `(0, 0)` stats through `ElementDefs[Board.Tiles[0][0].Element].TickProc`
    /// (`SRC/GAME.PAS:1573`).
    pub(super) tile_0_0: Tile,
    /// Resume point when a text window opened during the stat loop: the next
    /// stat index and the cycle's input. The reference's `TextWindowSelect`
    /// blocks inside the tick proc (`SRC/TXTWIND.PAS:273`, `SRC/OOP.PAS:843`),
    /// so the remaining stats do not tick until the window closes
    /// (`SRC/GAME.PAS:1570-1577`). The port completes the same cycle after
    /// `close_text_window` instead of ticking the remaining stats up front.
    pub(super) cycle_resume: Option<(StatId, TickInput)>,
    /// A pending `replaceStat` deferred until the blocking text window closes
    /// (`SRC/OOP.PAS:545-552`, `843-860`). A successful self-link resets
    /// it at `StartParsing`; closing the window applies it.
    pub(super) pending_replacement: Option<(StatId, OopTile)>,
    /// The stat whose `ElementObjectTick` step must run once after the whole
    /// `OopExecute` (including a link continuation) returns
    /// (`SRC/ELEMENTS.PAS:936-945`).
    pub(super) pending_object_step: Option<StatId>,
    /// The original position of a scroll whose removal is deferred until its
    /// blocking window and any link continuation finish
    /// (`SRC/ELEMENTS.PAS:1035-1039`).
    pub(super) pending_scroll_removal: Option<(i16, i16)>,
    /// Deferred `ElementBoardEdgeTouch` post-touch entry frames waiting for a
    /// blocking entry-tile scroll window to close (`SRC/ELEMENTS.PAS:1239-1256`).
    /// Stored LIFO so recursive interior-edge chains unwind in Pascal
    /// call-stack order.
    pub(super) pending_board_edge_entries: Vec<PendingBoardEdgeEntry>,
    /// Carries the `OopExecute` `argTile2` local across a blocking text window
    /// into its hyperlink `goto StartParsing` continuation (`SRC/OOP.PAS:539`,
    /// `847-849`).
    pub(super) pending_last_change_tile: OopTile,
    /// The reference process-global `SoundEnabled` (`SRC/SOUNDS.PAS:348`). The
    /// TUI mirrors its `GameFlow` flag here so `GameUpdateSidebar` snapshots can
    /// record the `Be quiet`/`Be noisy` row at the reference call site
    /// (`SRC/GAME.PAS:1137-1140`, ADR 0062).
    pub sound_enabled: bool,
    /// The reference process-global `DebugEnabled` (`SRC/ZZT.PAS:167`). It
    /// starts false and is refreshed only by `GameDebugPrompt`
    /// (`SRC/GAME.PAS:1380`). `GameUpdateSidebar` records the `m<MemAvail>`
    /// row only while this is set (`1142-1145`).
    pub debug_enabled: bool,
    /// The reference `GameStateElement = E_PLAYER` guard on
    /// `GameUpdateSidebar` (`SRC/GAME.PAS:1096`). `GameTitleLoop` sets
    /// `E_MONITOR` before the monitor tick (`1622`) and restores `E_PLAYER`
    /// only when play starts (`1679`), so monitor/title counter changes must
    /// not rewrite the play sidebar. Sidebar prompt and clear-line writes are
    /// unaffected; the reference performs those in monitor mode too.
    pub(crate) sidebar_active: bool,
    /// Recorded base-screen cell writes since the last drain. Each event stores
    /// the cell appearance at draw/write time, so a later mutation that records
    /// no write cannot change it (`SRC/GAME.PAS:366-399`, `1091-1161`; ADR 0061,
    /// ADR 0062). Runtime-only: it is never saved.
    pub(super) screen_events: Vec<ScreenEvent>,
}

/// Result of touching a tile, including any delta override or board change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TouchOutcome {
    pub(super) delta_x: i16,
    pub(super) delta_y: i16,
    pub(super) passage: Option<PassageTransition>,
    pub(super) scroll: Option<StatId>,
    pub(super) object_touch: Option<StatId>,
    /// `ElementObjectTouch` on a statless `E_OBJECT` tile: `GetStatIdAt`
    /// returns `-1`, so the reference runs `OopSend(-(-1), 'TOUCH', false)`,
    /// i.e. `OopSend(+1, ...)`, which ignores `#LOCK` (`SRC/ELEMENTS.PAS:954-961`,
    /// `SRC/OOP.PAS:492-502`).
    pub(super) statless_object_touch: bool,
    pub(super) energize: bool,
    /// The touched tile is the reference `E_BOARD_EDGE` (including an
    /// out-of-grid duplicator front). The caller runs `ElementBoardEdgeTouch`
    /// (`SRC/ELEMENTS.PAS:1214-1258`).
    pub(super) board_edge: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PassageTransition {
    pub(super) board_id: i16,
    pub(super) color: u8,
}

/// The reference `Board.Stats[-1]` record, read by the draw and touch procs of
/// a tile that has no stat at its coordinates.
///
/// In DOS `Board.Stats[-1]` is not uninitialized memory: `TBoard` lays `Stats`
/// directly after `Tiles[0..61][0..26]` and `StatCount`, so `Stats[-1]`
/// aliases the last 33-byte window of that array (`SRC/GAMEVARS.PAS:80-92,
/// 130-136`). `BoardCreate` fills the outer border with `TileBoardEdge =
/// (Element:1, Color:0)` (`SRC/GAME.PAS:291-298`), which makes the aliased
/// record deterministic:
///
/// ```text
/// StepX  = Tiles[61][12..13] = $0100 + $00  = 256
/// StepY  = Tiles[61][13..14] = $0100 + $00  = 256
/// Cycle  = Tiles[61][14..15] = $0100 + $00  = 256
/// P1     = Tiles[61][15].Color             = 0
/// P2     = Tiles[61][16].Element           = 1
/// P3     = Tiles[61][16].Color             = 0
/// ```
///
/// `P1` is the object glyph and the bomb activation counter; a statless
/// `E_BOMB` touch writes `P1 := 9`. `P3` is the statless passage's destination
/// board. DOS never reinitializes `Tiles[61]` after `BoardCreate`, so the record
/// persists across `BoardChange`; the engine mirrors that by keeping this field
/// on `EngineState`. Values a real world can observe are the ones modeled here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct DummyStat {
    pub(super) p1: u8,
    pub(super) p3: u8,
    pub(super) step_x: i16,
    pub(super) step_y: i16,
}

impl Default for DummyStat {
    fn default() -> Self {
        // `BoardCreate` border values (`SRC/GAME.PAS:291-298`).
        Self {
            p1: 0,
            p3: 0,
            step_x: 256,
            step_y: 256,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct NewStat {
    pub(super) element: u8,
    pub(super) color: u8,
    pub(super) cycle: i16,
    pub(super) p1: u8,
    pub(super) p2: u8,
    pub(super) p3: u8,
    pub(super) step_x: i16,
    pub(super) step_y: i16,
}

impl TouchOutcome {
    pub(super) fn unchanged(delta_x: i16, delta_y: i16) -> Self {
        Self {
            delta_x,
            delta_y,
            passage: None,
            scroll: None,
            object_touch: None,
            statless_object_touch: false,
            energize: false,
            board_edge: false,
        }
    }
}

impl EngineState {
    pub fn new(board: Board, info: WorldInfo) -> Self {
        // `BoardTimeHsec` is the DOS timestamp of the last elapsed check that
        // fired (`sec * 100 + hSec`), so the runtime clock resumes from it. A
        // value outside `0..=5999` can only come from a corrupt save; clamp it
        // instead of wrapping (port-only safety guard).
        let board_clock_hsec = i32::from(
            info.board_time_hsec
                .clamp(0, (BOARD_CLOCK_HSECS - 1) as i16),
        );
        Self {
            board,
            dummy_stat: DummyStat::default(),
            info,
            tick: 0,
            board_clock_hsec,
            rng: Rng::default(),
            messages: Vec::new(),
            text_window: None,
            sounds: Vec::new(),
            tick_time_duration: 8,
            message_ammo_not_shown: true,
            message_gem_not_shown: true,
            message_torch_not_shown: true,
            message_forest_not_shown: true,
            message_fake_not_shown: true,
            message_energizer_not_shown: true,
            message_no_shooting_not_shown: true,
            message_out_of_ammo_not_shown: true,
            message_out_of_torches_not_shown: true,
            message_room_not_dark_not_shown: true,
            message_hint_torch_not_shown: true,
            moved_stats: Vec::new(),
            stat_shifts: Vec::new(),
            current_stat_ticked: 0,
            pending_sends: Vec::new(),
            reentered: false,
            passage_paused: false,
            move_cancelled: false,
            touch_window_pending: false,
            scroll_text_source: None,
            tick_input: TickInput::default(),
            monitor_exit_requested: false,
            player_key_requests: Vec::new(),
            player_character: 2,
            player_dir_x: 0,
            player_dir_y: 0,
            movement_blips: 0,
            pre_cycle_energizer_ticks: None,
            pre_cycle_health: None,
            stat_zero_stage_a_done: false,
            pending_board_time_hsecs: 0,
            paused: false,
            modal_resume: None,
            window_origin: None,
            window_close_delta: None,
            sound_block_queueing: false,
            message_line_p2: None,
            tile_0_0: Tile {
                element: E_BOARD_EDGE,
                color: 0,
            },
            cycle_resume: None,
            pending_replacement: None,
            pending_object_step: None,
            pending_scroll_removal: None,
            pending_board_edge_entries: Vec::new(),
            pending_last_change_tile: OopTile::default(),
            sound_enabled: true,
            debug_enabled: false,
            sidebar_active: true,
            screen_events: Vec::new(),
        }
    }

    /// Whether the last player touch consumed the input delta.
    pub(crate) fn move_cancelled_by_touch(&self) -> bool {
        self.move_cancelled
    }

    /// Takes the one-shot "a touch opened a text window before this cycle's
    /// tick" flag (`SRC/ELEMENTS.PAS:1391-1404`).
    pub(crate) fn take_touch_window_pending(&mut self) -> bool {
        std::mem::take(&mut self.touch_window_pending)
    }

    /// Returns the reference `Message*NotShown` session flags
    /// (`SRC/GAMEVARS.PAS:163-172`).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn message_flags(&self) -> MessageFlags {
        MessageFlags {
            ammo: self.message_ammo_not_shown,
            gem: self.message_gem_not_shown,
            torch: self.message_torch_not_shown,
            forest: self.message_forest_not_shown,
            fake: self.message_fake_not_shown,
            energizer: self.message_energizer_not_shown,
            no_shooting: self.message_no_shooting_not_shown,
            out_of_ammo: self.message_out_of_ammo_not_shown,
            out_of_torches: self.message_out_of_torches_not_shown,
            room_not_dark: self.message_room_not_dark_not_shown,
            hint_torch: self.message_hint_torch_not_shown,
        }
    }

    /// Restores the reference `Message*NotShown` session flags, which persist
    /// across `WorldLoad` (`SRC/GAME.PAS:331-335`).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn set_message_flags(&mut self, flags: MessageFlags) {
        self.message_ammo_not_shown = flags.ammo;
        self.message_gem_not_shown = flags.gem;
        self.message_torch_not_shown = flags.torch;
        self.message_forest_not_shown = flags.forest;
        self.message_fake_not_shown = flags.fake;
        self.message_energizer_not_shown = flags.energizer;
        self.message_no_shooting_not_shown = flags.no_shooting;
        self.message_out_of_ammo_not_shown = flags.out_of_ammo;
        self.message_out_of_torches_not_shown = flags.out_of_torches;
        self.message_room_not_dark_not_shown = flags.room_not_dark;
        self.message_hint_torch_not_shown = flags.hint_torch;
    }

    /// Returns the live `Board.Tiles[0][0]` border cell (`SRC/GAME.PAS:291-298`,
    /// `907`, `945`), which persists across `BoardOpen`/`WorldLoad`.
    pub fn tile_0_0(&self) -> Tile {
        self.tile_0_0
    }

    /// Restores `Board.Tiles[0][0]` carried across `WorldLoad` (`SRC/GAME.PAS:691-761`).
    pub fn set_tile_0_0(&mut self, tile: Tile) {
        self.tile_0_0 = tile;
    }

    /// Returns and clears the one-shot `ReenterWhenZapped` pause signal.
    pub(crate) fn take_reentered(&mut self) -> bool {
        std::mem::take(&mut self.reentered)
    }

    /// Returns and clears the one-shot `BoardPassageTeleport` pause signal
    /// (`SRC/GAME.PAS:1348`).
    pub(crate) fn take_passage_paused(&mut self) -> bool {
        std::mem::take(&mut self.passage_paused)
    }

    /// Returns and clears the one-shot stat-backed monitor exit signal
    /// (`SRC/ELEMENTS.PAS:1497-1501`).
    pub fn take_monitor_exit_requested(&mut self) -> bool {
        std::mem::take(&mut self.monitor_exit_requested)
    }

    /// Drains the one-shot key actions requested by stat-backed `E_PLAYER`
    /// clones during the last cycle (`SRC/ELEMENTS.PAS:1407-1456`).
    pub fn take_player_key_requests(&mut self) -> Vec<PlayerKeyRequest> {
        std::mem::take(&mut self.player_key_requests)
    }

    /// Stores the input for the next stat loop. `tick_with_board_time` consumes
    /// it, so it cannot replay on a later cycle.
    pub fn set_tick_input(&mut self, input: TickInput) {
        self.tick_input = input;
        // The TUI passes the reference `PlayerDirX/Y` snapshot with the cycle
        // input. Seed the shared direction here so a later clone sees the same
        // value the reference global holds at cycle start
        // (`SRC/GAMEVARS.PAS:151`). A clone can still write it back mid-cycle
        // (`SRC/ELEMENTS.PAS:1353-1354`, `1388-1389`).
        self.player_dir_x = input.direction_x;
        self.player_dir_y = input.direction_y;
    }

    /// The reference `PlayerDirX/Y` global, or `None` when it is `(0, 0)`.
    pub(crate) fn player_dir(&self) -> Option<(i16, i16)> {
        if self.player_dir_x == 0 && self.player_dir_y == 0 {
            None
        } else {
            Some((self.player_dir_x, self.player_dir_y))
        }
    }

    /// Restores the process-global `PlayerDirX/Y` carried across a `WorldLoad`
    /// (`SRC/GAMEVARS.PAS:151`, `SRC/ELEMENTS.PAS:1966-1970`).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn set_player_dir(&mut self, x: i16, y: i16) {
        self.player_dir_x = x;
        self.player_dir_y = y;
    }

    /// Records a direct `Sound(110)` movement blip (`SRC/ELEMENTS.PAS:1393-1403`).
    /// `Sound(110)` runs only while `not SoundIsPlaying`, so a queued request
    /// staged earlier in the cycle suppresses it (`SRC/SOUNDS.PAS:60-79`).
    /// `SoundBlockQueueing` does not gate the direct tone.
    pub(super) fn request_movement_blip(&mut self) {
        if self.sounds.is_empty() {
            self.movement_blips = self.movement_blips.saturating_add(1);
        }
    }

    /// Returns and clears the movement-blip requests recorded by the last cycle.
    pub(crate) fn take_movement_blips(&mut self) -> u32 {
        std::mem::take(&mut self.movement_blips)
    }

    /// `CurrentTick := Random(100)` at `GamePlayLoop` entry and on unpause
    /// (`SRC/GAME.PAS:1515`, `1564`). The first completed cycle increments it,
    /// so the first stat cycle sees `Random(100) + 1` (wrapping above 420).
    pub(crate) fn randomize_tick(&mut self) {
        self.tick = self.rng.next(100);
    }

    /// Discards a pending tick input (for example while ticks are frozen).
    pub fn clear_tick_input(&mut self) {
        self.tick_input = TickInput::default();
        self.pre_cycle_energizer_ticks = None;
        self.pre_cycle_health = None;
        self.stat_zero_stage_a_done = false;
        self.pending_board_time_hsecs = 0;
        self.paused = false;
        self.modal_resume = None;
        self.window_origin = None;
        self.window_close_delta = None;
        self.current_stat_ticked = self.board.stats.len();
    }

    /// Zeroes the pending movement delta while keeping the key/direction, as a
    /// touch proc does to the reference's global `InputDeltaX/Y`
    /// (`SRC/ELEMENTS.PAS:649-650`, `1090-1095`, `1251-1252`).
    pub fn cancel_tick_delta(&mut self) {
        self.tick_input.delta_x = 0;
        self.tick_input.delta_y = 0;
    }

    /// The reference's global `ElementDefs[E_PLAYER].Character`.
    pub fn player_character(&self) -> u8 {
        self.player_character
    }

    /// Free stat slots, the port's portable substitute for Turbo Pascal's
    /// `MemAvail` in the debug sidebar row (`SRC/GAME.PAS:1142-1144`).
    pub(crate) fn free_stat_slots(&self) -> usize {
        (MAX_STAT + 1).saturating_sub(self.board.stats.len())
    }

    pub fn tile(&self, x: i16, y: i16) -> Option<Tile> {
        let (row, column) = self.tile_index(x, y)?;
        Some(self.board.tiles[row][column])
    }

    pub fn player_position(&self) -> (i16, i16) {
        self.board
            .stats
            .first()
            .map(|stat| (stat.x as i16, stat.y as i16))
            .unwrap_or((1, 1))
    }

    /// Mirrors the `BoardDrawTile` visibility predicate (SRC/GAME.PAS:371-376):
    /// a tile is visible when the board is lit, the element is always visible
    /// in darkness, or a burning torch covers the tile with its light ellipse.
    pub fn tile_visible(&self, x: i16, y: i16) -> bool {
        let Some(tile) = self.tile(x, y) else {
            return false;
        };
        if !self.board.info.is_dark || is_visible_in_dark(tile.element) {
            return true;
        }
        if self.info.torch_ticks <= 0 {
            return false;
        }
        let (player_x, player_y) = self.player_position();
        let delta_x = i32::from(player_x - x);
        let delta_y = i32::from(player_y - y);
        delta_x * delta_x + delta_y * delta_y * 2 < i32::from(TORCH_DIST_SQR)
    }

    /// Records one `BoardDrawTile` call at `(x, y)` (1-based board
    /// coordinates) as a screen-coordinate event. The appearance is captured
    /// now, at the reference draw site, so a later tile mutation that records no
    /// draw cannot change it (`SRC/GAME.PAS:366-399`, ADR 0061). Out-of-board
    /// coordinates are ignored, like the reference's border handling.
    pub fn record_draw(&mut self, x: i16, y: i16) {
        if let Some(appearance) = board_cell(self, x, y)
            && let Some(event) = ScreenEvent::from_board(x, y, appearance)
        {
            self.screen_events.push(event);
        }
    }

    /// Records one base-screen write at a 0-based screen coordinate
    /// (`SRC/GAME.PAS:1091-1161`; ADR 0062). A coordinate outside the 80x25
    /// screen has no cell to record and is ignored.
    pub fn record_screen(&mut self, event: ScreenEvent) {
        if let Some(event) = ScreenEvent::cell(event.x, event.y, event.appearance) {
            self.screen_events.push(event);
        }
    }

    /// Records the cells `GameUpdateSidebar` writes at screen columns 60..80
    /// (`SRC/GAME.PAS:1091-1147`, ADR 0062). Unlike the `GameDrawSidebar`
    /// rebuild, this writes only the value/gauge/key/sound/debug cells, so
    /// cells the reference leaves alone keep their previous appearance; a
    /// shorter value's trailing cell stays stale.
    pub(crate) fn record_sidebar(&mut self) {
        // `GameUpdateSidebar` is a no-op unless `GameStateElement = E_PLAYER`
        // (`SRC/GAME.PAS:1096`); the monitor screen sets `E_MONITOR` (`1622`),
        // so title/monitor counter ticks leave the monitor sidebar untouched.
        if !self.sidebar_active {
            return;
        }
        // A `GameUpdateSidebar` call writes live health, clamped to zero
        // (`SRC/GAME.PAS:1091-1106`). The stale pre-death cell comes from
        // *not* recording a write after `#ENDGAME`, not from this helper.
        self.clamp_health();
        for (column, row, appearance) in game_update_sidebar_cells(self, self.sound_enabled) {
            if let Some(event) =
                ScreenEvent::cell((BOARD_WIDTH + column) as u8, row as u8, appearance)
            {
                self.screen_events.push(event);
            }
        }
    }

    /// Records `ElementMessageTimerTick`'s row-25 line
    /// (`SRC/ELEMENTS.PAS:67`): `' '+Message+' '` at
    /// `(60-Length(Message)) div 2` with `9 + (P2 mod 7)`.
    pub(crate) fn record_message_line(&mut self, p2: u8) {
        let message = self.board.info.message.as_bytes();
        let start = BOARD_WIDTH.saturating_sub(message.len()) / 2;
        let attribute = 9 + (p2 % 7);
        let mut glyphs = Vec::with_capacity(message.len() + 2);
        glyphs.push(b' ');
        glyphs.extend_from_slice(message);
        glyphs.push(b' ');
        for (offset, glyph) in glyphs.into_iter().enumerate() {
            let x = start + offset;
            if x >= SCREEN_WIDTH {
                continue;
            }
            if let Some(event) = ScreenEvent::cell(
                x as u8,
                (SCREEN_HEIGHT - 1) as u8,
                CellAppearance {
                    glyph,
                    attribute,
                    text: false,
                    text_white: false,
                },
            ) {
                self.screen_events.push(event);
            }
        }
    }

    /// Records the reference `SidebarClearLine(row)` write
    /// (`SRC/GAME.PAS:112-115`): the `$11` border plus 19 blanks.
    pub(crate) fn record_sidebar_clear_line(&mut self, row: u8) {
        self.record_sidebar_cells(row, 0, 179, 0x11, 1);
        for column in 1..SIDEBAR_WIDTH {
            self.record_sidebar_cells(row, column as u8, b' ', 0x11, 1);
        }
    }

    /// Records a `VideoWriteText` run inside the sidebar (`SRC/GAME.PAS:611-644`,
    /// `1354-1409`, `1503-1506`). `column` is the sidebar-local column.
    pub(crate) fn record_sidebar_text(&mut self, row: u8, column: u8, text: &[u8], attribute: u8) {
        for (offset, glyph) in text.iter().enumerate() {
            let x = BOARD_WIDTH + usize::from(column) + offset;
            if x >= SCREEN_WIDTH {
                continue;
            }
            if let Some(event) = ScreenEvent::cell(
                x as u8,
                row,
                CellAppearance {
                    glyph: *glyph,
                    attribute,
                    text: false,
                    text_white: false,
                },
            ) {
                self.screen_events.push(event);
            }
        }
    }

    pub(super) fn record_sidebar_cells(
        &mut self,
        row: u8,
        column: u8,
        glyph: u8,
        attribute: u8,
        count: u8,
    ) {
        for offset in 0..count {
            let x = BOARD_WIDTH + usize::from(column) + usize::from(offset);
            if x >= SCREEN_WIDTH {
                continue;
            }
            if let Some(event) = ScreenEvent::cell(
                x as u8,
                row,
                CellAppearance {
                    glyph,
                    attribute,
                    text: false,
                    text_white: false,
                },
            ) {
                self.screen_events.push(event);
            }
        }
    }

    /// Records `TransitionDrawToFill` (`SRC/GAME.PAS:358-364`): every cell of
    /// the 60x25 board is written with `character` in `attribute`.
    ///
    /// `TransitionTable` is a shuffled list of every board cell
    /// (`SRC/GAME.PAS:125-145`), so the write order does not change the
    /// resulting screen; recording row-major is equivalent. The fill is
    /// immediately followed by `TransitionDrawToBoard` at every call site, so
    /// the board draws overwrite it in the same entry point.
    pub(crate) fn record_transition_fill(&mut self, character: u8, attribute: u8) {
        let appearance = CellAppearance {
            glyph: character,
            attribute,
            text: false,
            text_white: false,
        };
        for y in 0..BOARD_HEIGHT as u8 {
            for x in 0..BOARD_WIDTH as u8 {
                if let Some(event) = ScreenEvent::cell(x, y, appearance) {
                    self.screen_events.push(event);
                }
            }
        }
    }

    /// The screen writes recorded since the last drain, in reference order.
    pub fn screen_events(&self) -> &[ScreenEvent] {
        &self.screen_events
    }

    /// Drains the recorded screen writes. The TUI applies them to
    /// `ScreenBuffer` after each engine entry point that can record writes
    /// (ADR 0061, ADR 0062).
    pub fn take_screen_events(&mut self) -> Vec<ScreenEvent> {
        std::mem::take(&mut self.screen_events)
    }

    /// Clears the screen-write log when the buffer is rebuilt from live state.
    pub fn clear_screen_events(&mut self) {
        self.screen_events.clear();
    }

    pub fn flag_set(&self, flag: &str) -> bool {
        self.flag_position(flag).is_some()
    }

    pub fn set_flag(&mut self, flag: &str) {
        if self.flag_set(flag) {
            return;
        }
        let slot = self
            .info
            .flags
            .iter()
            .position(PascalString::is_empty)
            .unwrap_or(self.info.flags.len() - 1);
        // A Turbo Pascal string assignment keeps the slot's fixed-width padding
        // bytes beyond the new length (`SRC/OOP.PAS:314-324`).
        self.info.flags[slot].assign(flag);
    }

    pub fn clear_flag(&mut self, flag: &str) {
        if let Some(slot) = self.flag_position(flag) {
            // `WorldClearFlag` also assigns a Turbo Pascal string, preserving
            // the slot's old padding (`SRC/OOP.PAS:326-332`).
            self.info.flags[slot].assign("");
        }
    }

    /// Queues a raw reference tone/duration pattern (`SoundQueue`,
    /// `SRC/SOUNDS.PAS:60-79`). Requests are dropped while
    /// `SoundBlockQueueing` is set (`SRC/SOUNDS.PAS:62`), which the stat-0
    /// health-zero branch sets before later stats run (`SRC/ELEMENTS.PAS:1349`).
    pub(super) fn queue_sound(&mut self, priority: i32, bytes: &[u8]) {
        if self.sound_block_queueing {
            return;
        }
        self.sounds.push(SoundRequest::from_bytes(priority, bytes));
    }

    /// Queues ZZT-OOP `#PLAY` text with priority `-1`
    /// (`SRC/OOP.PAS:773-775`). The reference only queues a pattern when the
    /// parsed text is non-empty.
    pub(super) fn queue_play(&mut self, text: &str) {
        if self.sound_block_queueing {
            return;
        }
        let pattern = SoundPattern::parse(text);
        if pattern.is_empty() {
            return;
        }
        self.sounds.push(SoundRequest {
            priority: -1,
            pattern,
        });
    }

    /// Queues parsed music text with an explicit reference priority.
    pub(super) fn queue_play_at(&mut self, priority: i32, text: &str) {
        if self.sound_block_queueing {
            return;
        }
        self.sounds.push(SoundRequest::from_text(priority, text));
    }

    /// Mirrors `WorldGetFlagPosition` (`SRC/OOP.PAS:303-332`): scan all slots
    /// and keep the last match, which is the slot `WorldClearFlag` clears.
    pub(super) fn flag_position(&self, flag: &str) -> Option<usize> {
        self.info
            .flags
            .iter()
            .rposition(|stored| stored.as_bytes() == flag.as_bytes())
    }

    pub(super) fn tile_index(&self, x: i16, y: i16) -> Option<(usize, usize)> {
        if x < 1 || x > BOARD_WIDTH as i16 || y < 1 || y > BOARD_HEIGHT as i16 {
            return None;
        }
        Some(((y - 1) as usize, (x - 1) as usize))
    }

    /// Returns the stat at a position, mirroring `GetStatIdAt`
    /// (`SRC/GAME.PAS:971-984`). The stat array is compact, so no dead-slot
    /// skip is needed.
    pub(super) fn stat_at(&self, x: i16, y: i16) -> Option<usize> {
        self.board
            .stats
            .iter()
            .position(|stat| stat.x as i16 == x && stat.y as i16 == y)
    }

    /// Returns the stat at a position (`GetStatIdAt`). The renderer uses it for
    /// stat-backed draw procedures and object glyphs
    /// (`SRC/ELEMENTS.PAS:949-952`, `659-667`, `920-930`, `1124-1136`).
    pub(crate) fn live_stat_at(&self, x: i16, y: i16) -> Option<&Stat> {
        self.stat_at(x, y).map(|stat_id| &self.board.stats[stat_id])
    }

    pub(super) fn stat_position(&self, stat_id: StatId) -> Option<(i16, i16)> {
        self.board
            .stats
            .get(stat_id)
            .map(|stat| (stat.x as i16, stat.y as i16))
    }

    pub(super) fn move_stat(&mut self, stat_id: StatId, new_x: i16, new_y: i16) {
        let Some(stat) = self.board.stats.get(stat_id) else {
            return;
        };
        let old_x = stat.x as i16;
        let old_y = stat.y as i16;
        let (Some((old_row, old_column)), Some((new_row, new_column))) =
            (self.tile_index(old_x, old_y), self.tile_index(new_x, new_y))
        else {
            return;
        };

        let old_tile = self.board.tiles[old_row][old_column];
        let new_tile = self.board.tiles[new_row][new_column];
        let under = self.board.stats[stat_id].under;
        self.board.stats[stat_id].under = new_tile;

        let color = if old_tile.element == E_PLAYER {
            old_tile.color
        } else if new_tile.element == E_EMPTY {
            old_tile.color & 0x0F
        } else {
            (old_tile.color & 0x0F) + (new_tile.color & 0x70)
        };

        self.board.tiles[new_row][new_column] = Tile {
            element: old_tile.element,
            color,
        };
        self.board.tiles[old_row][old_column] = under;
        self.board.stats[stat_id].x = new_x as u8;
        self.board.stats[stat_id].y = new_y as u8;
        self.moved_stats.push((stat_id, new_x, new_y));

        // `MoveStat` draws the new tile and then the old tile
        // (`SRC/GAME.PAS:1034-1035`).
        self.draw_board_tile(new_x, new_y);
        self.draw_board_tile(old_x, old_y);

        // For stat 0 in a dark room with a burning torch, `MoveStat` also
        // redraws the torch-light boundary: a one-tile step draws only the
        // cells whose lit state changed, while any other move draws both
        // surroundings rectangles (`SRC/GAME.PAS:1037-1050`).
        if stat_id == 0 && self.board.info.is_dark && self.info.torch_ticks > 0 {
            if (old_x - new_x) * (old_x - new_x) + (old_y - new_y) * (old_y - new_y) == 1 {
                for ix in (new_x - TORCH_DX - 3)..=(new_x + TORCH_DX + 3) {
                    if !(1..=BOARD_WIDTH as i16).contains(&ix) {
                        continue;
                    }
                    for iy in (new_y - TORCH_DY - 3)..=(new_y + TORCH_DY + 3) {
                        if !(1..=BOARD_HEIGHT as i16).contains(&iy) {
                            continue;
                        }
                        let old_lit = (ix - old_x) * (ix - old_x) + (iy - old_y) * (iy - old_y) * 2
                            < TORCH_DIST_SQR;
                        let new_lit = (ix - new_x) * (ix - new_x) + (iy - new_y) * (iy - new_y) * 2
                            < TORCH_DIST_SQR;
                        if old_lit != new_lit {
                            self.draw_board_tile(ix, iy);
                        }
                    }
                }
            } else {
                self.draw_player_surroundings(old_x, old_y, 0);
                self.draw_player_surroundings(new_x, new_y, 0);
            }
        }
    }

    /// Mirrors the raw player move in the paused `GamePlayLoop` branch
    /// (`SRC/GAME.PAS:1548-1556`). It is used when stat 0 is not standing on
    /// an `E_PLAYER` tile, for example after `BoardPassageTeleport` left the
    /// destination passage tile. The new tile becomes `E_PLAYER`; the old tile
    /// and stat 0's `Under` are left untouched.
    pub(super) fn raw_move_player(&mut self, new_x: i16, new_y: i16) {
        if self.tile_index(new_x, new_y).is_none() || self.board.stats.is_empty() {
            return;
        }
        let old_x = self.board.stats[0].x as i16;
        let old_y = self.board.stats[0].y as i16;
        // The paused raw-move branch draws the old cell before moving stat 0
        // (`SRC/GAME.PAS:1551`).
        self.draw_board_tile(old_x, old_y);
        self.board.stats[0].x = new_x as u8;
        self.board.stats[0].y = new_y as u8;
        self.set_tile(
            new_x,
            new_y,
            Tile {
                element: E_PLAYER,
                color: element_def(E_PLAYER).color,
            },
        );
        // `BoardDrawTile` on the new cell, then both surroundings rectangles
        // (`SRC/GAME.PAS:1556-1558`).
        self.draw_board_tile(new_x, new_y);
        self.draw_player_surroundings(new_x, new_y, 0);
        self.draw_player_surroundings(old_x, old_y, 0);
        self.moved_stats.push((0, new_x, new_y));
    }

    pub(super) fn object_moved(&mut self, stat_id: StatId, x: i16, y: i16) {
        self.move_stat(stat_id, x, y);
    }

    /// Mirrors `RemoveStat` (`SRC/GAME.PAS:927-969`): restore `Under`, adjust
    /// `Follower`/`Leader`, keep shared data alive, shift later stats down,
    /// decrement `CurrentStatTicked`, and queue the runtime-object removal.
    ///
    /// The reference shifts the stat array immediately, so a later
    /// `GetStatIdAt`/`BoardDamageTile` sees the compact array. The runtime
    /// object is removed by [`Engine::apply_stat_shifts`] outside an OOP pass,
    /// or by the interpreter during a pass so `Board.Stats[statId]` resolves to
    /// the shifted stat.
    pub(super) fn remove_stat(&mut self, stat_id: StatId) -> bool {
        if stat_id == 0 || stat_id >= self.board.stats.len() {
            return false;
        }
        let (x, y, under) = {
            let stat = &self.board.stats[stat_id];
            (stat.x as i16, stat.y as i16, stat.under)
        };
        if x == 0 && y == 0 {
            // `RemoveStat` writes `Board.Tiles[0][0] := Under` and skips
            // `BoardDrawTile` when `Y <= 0` (`SRC/GAME.PAS:945-947`).
            self.tile_0_0 = under;
        } else if let Some((row, column)) = self.tile_index(x, y) {
            self.board.tiles[row][column] = under;
            // `RemoveStat` redraws the restored `Under` tile
            // (`SRC/GAME.PAS:945-947`).
            self.draw_board_tile(x, y);
        }

        // `RemoveStat` adjusts links for stats `1..StatCount` before shifting
        // (`SRC/GAME.PAS:949-963`); stat 0 (the player) is not modified.
        let removed = stat_id as i16;
        for stat in self.board.stats.iter_mut().skip(1) {
            if stat.follower >= removed {
                stat.follower = if stat.follower == removed {
                    -1
                } else {
                    stat.follower - 1
                };
            }
            if stat.leader >= removed {
                stat.leader = if stat.leader == removed {
                    -1
                } else {
                    stat.leader - 1
                };
            }
        }

        // The reference frees `Data` only when no other stat still points at it
        // (`SRC/GAME.PAS:933-941`). Runtime `program_group`s keep sharing; the
        // whole chain survives, so re-link the survivors in `BoardClose`'s
        // largest-earlier-sharer order (`SRC/GAME.PAS:192-198`).
        let group = crate::world::shared_data_group(&self.board.stats, stat_id);
        let mut in_group = vec![false; self.board.stats.len()];
        for &index in &group {
            in_group[index] = true;
        }
        for (index, stat) in self.board.stats.iter_mut().enumerate() {
            if in_group[index] {
                continue;
            }
            if let Some(target) = stat.shared_from
                && target as usize > stat_id
            {
                stat.shared_from = Some(target - 1);
            }
        }
        self.board.stats.remove(stat_id);
        crate::world::relink_shared_group(&mut self.board.stats, &group, stat_id);

        if stat_id < self.current_stat_ticked {
            self.current_stat_ticked -= 1;
        }
        self.adjust_queued_stat_indices(stat_id);
        self.stat_shifts.push(stat_id);
        true
    }

    /// Rewrites stat ids queued for later processing after a shift.
    pub(super) fn adjust_queued_stat_indices(&mut self, removed: StatId) {
        self.moved_stats.retain_mut(|(stat_id, _, _)| {
            if *stat_id == removed {
                return false;
            }
            if *stat_id > removed {
                *stat_id -= 1;
            }
            true
        });
        self.pending_sends.retain_mut(|(stat_id, _)| {
            if *stat_id == removed {
                return false;
            }
            if *stat_id > removed {
                *stat_id -= 1;
            }
            true
        });
        if let Some(window) = self.text_window.as_mut()
            && window.source_stat > removed
        {
            window.source_stat -= 1;
        }
        // A stat removed while a text window is open shifts the cycle resume
        // point (`SRC/GAME.PAS:942-943`, `1570-1591`). The resume index is
        // `CurrentStatTicked + 1`, and `RemoveStat` decrements
        // `CurrentStatTicked` only when `statId < CurrentStatTicked`, i.e.
        // `removed < next - 1`. Removing the ticking stat itself (a `#die` or
        // `#become` applied after its window) does not decrement, so the stat
        // that shifts into its slot is skipped for the rest of the cycle.
        if let Some((next, _)) = self.cycle_resume.as_mut()
            && removed + 1 < *next
        {
            *next -= 1;
        }
    }

    /// Mirrors `OopPlaceTile` after `DamageStat`: remove the executing stat
    /// (shifting the array), then place the replacement at the saved position
    /// (`SRC/OOP.PAS:855-860`). A cycling replacement is appended by `AddStat`;
    /// a cycle-less replacement just writes the tile.
    pub(super) fn object_replaced(&mut self, stat_id: StatId, tile: OopTile) {
        if stat_id == 0 || stat_id >= self.board.stats.len() {
            return;
        }
        let Some((x, y)) = self.stat_position(stat_id) else {
            return;
        };
        let element = self.tile_element(x, y);
        self.queue_stat_damage_sound(element);
        self.remove_stat(stat_id);
        self.place_tile(x, y, tile);
    }

    pub(super) fn object_removed(&mut self, stat_id: StatId) {
        if stat_id == 0 || stat_id >= self.board.stats.len() {
            return;
        }
        let Some((x, y)) = self.stat_position(stat_id) else {
            return;
        };
        let element = self.tile_element(x, y);
        self.queue_stat_damage_sound(element);
        self.remove_stat(stat_id);
        // `#DIE`/`#BECOME EMPTY` run `DamageStat` then `OopPlaceTile` with
        // `E_EMPTY`, which places the element default `$70`
        // (`SRC/OOP.PAS:429-435`, `787-791`, `857-860`).
        self.place_tile(x, y, OopTile::new(E_EMPTY, 0x0F));
    }

    /// Mirrors `OopPlaceTile` (`SRC/OOP.PAS:407-440`): skip the player tile,
    /// recolor a same-element tile, otherwise run `BoardDamageTile` and either
    /// `AddStat` a cycling element or write the element/color directly.
    pub(super) fn place_tile(&mut self, x: i16, y: i16, tile: OopTile) {
        let Some((row, column)) = self.tile_index(x, y) else {
            return;
        };
        let target = self.board.tiles[row][column];
        if target.element == E_PLAYER {
            return;
        }
        let color = oop_place_tile_color(tile.element, tile.color, target.color);
        if target.element == tile.element {
            self.board.tiles[row][column].color = color;
            // `OopPlaceTile` draws the recolored cell (`SRC/OOP.PAS:426-438`).
            self.draw_board_tile(x, y);
            return;
        }
        self.damage_tile(x, y);
        let cycle = element_cycle(tile.element);
        if cycle >= 0 {
            self.add_stat(
                x,
                y,
                NewStat {
                    element: tile.element,
                    color,
                    cycle,
                    p1: 0,
                    p2: 0,
                    p3: 0,
                    step_x: 0,
                    step_y: 0,
                },
            );
        } else {
            self.board.tiles[row][column] = Tile {
                element: tile.element,
                color,
            };
        }
        // `OopPlaceTile` draws the placed cell after `BoardDamageTile`/`AddStat`
        // (`SRC/OOP.PAS:438`).
        self.draw_board_tile(x, y);
    }

    pub(super) fn change_tiles(&mut self, from: OopTile, mut to: OopTile) {
        // `#CHANGE` normalizes a zero target color to the element default when
        // that default is below `COLOR_SPECIAL_MIN` (`SRC/OOP.PAS:757-771`).
        if to.color == 0 {
            let def_color = element_def(to.element).color;
            if def_color < COLOR_SPECIAL_MIN {
                to.color = def_color;
            }
        }
        // `FindTileOnBoard` scans row-major from `(1, 1)`
        // (`SRC/OOP.PAS:387-405`); each match is passed through `OopPlaceTile`.
        let mut targets = Vec::new();
        for y in 1..=BOARD_HEIGHT {
            for x in 1..=BOARD_WIDTH {
                let tile = self.board.tiles[y - 1][x - 1];
                if tile.element == from.element
                    && (from.color == 0
                        || color_for_tile_match(tile.element, tile.color) == from.color)
                {
                    targets.push((x as i16, y as i16));
                }
            }
        }
        for (x, y) in targets {
            self.place_tile(x, y, to);
        }
    }

    pub(super) fn give(&mut self, item: Item, amount: i16) -> bool {
        if amount <= 0 {
            // Defensive API guard: the interpreter only calls `give` with a
            // positive value, and an invalid item never reaches it. The
            // reference still reaches `GameUpdateSidebar` for a zero value; only
            // a failed counter change jumps past it (`SRC/OOP.PAS:677-691`).
            self.clamp_health();
            return true;
        }
        // `#GIVE` applies the result only when 16-bit signed `counter + amount >= 0`
        // (`SRC/OOP.PAS:655-690`). Overflow past `32767` wraps negative and fails.
        let value = self.counter(item);
        let result = value.wrapping_add(amount);
        if result < 0 {
            return false;
        }
        self.set_counter(item, result);
        // The reference calls `GameUpdateSidebar` after `#GIVE`/`#TAKE`
        // (`SRC/OOP.PAS:691`), which rewrites the health row from live state.
        true
    }

    pub(super) fn take(&mut self, item: Item, amount: i16) -> bool {
        if amount <= 0 {
            // Defensive API guard, as with `give`; a zero value still reaches
            // `GameUpdateSidebar`, while a failed counter change
            // (`goto ReadCommand`) does not (`SRC/OOP.PAS:677-691`).
            self.clamp_health();
            return true;
        }
        // `#TAKE` evaluates 16-bit signed `counter + (-amount) >= 0` with
        // Turbo Pascal's default wrapping `integer` arithmetic (`SRC/OOP.PAS:680-687`),
        // so underflow past `-32768` wraps back to positive and succeeds.
        let value = self.counter(item);
        let result = value.wrapping_sub(amount);
        if result < 0 {
            return false;
        }
        self.set_counter(item, result);
        true
    }

    pub(super) fn counter(&self, item: Item) -> i16 {
        match item {
            Item::Health => self.info.health,
            Item::Ammo => self.info.ammo,
            Item::Gems => self.info.gems,
            Item::Torches => self.info.torches,
            Item::Score => self.info.score,
            Item::Time => self.info.board_time_sec,
        }
    }

    pub(super) fn set_counter(&mut self, item: Item, value: i16) {
        match item {
            Item::Health => self.info.health = value,
            Item::Ammo => self.info.ammo = value,
            Item::Gems => self.info.gems = value,
            Item::Torches => self.info.torches = value,
            Item::Score => self.info.score = value,
            Item::Time => self.info.board_time_sec = value,
        }
    }

    pub(super) fn end_game(&mut self) {
        // `#ENDGAME` only zeroes health (`SRC/OOP.PAS:695`); it does not call
        // `GameUpdateSidebar`, so the sidebar screen buffer keeps the pre-death
        // health (`SRC/GAME.PAS:1091-1134`). A later `#GIVE HEALTH` can revive
        // the game and updates the sidebar through the OOP counter command.
        self.info.health = 0;
    }

    /// `DisplayMessage` (`SRC/GAME.PAS:1151-1160`): remove the `(0, 0)`
    /// message-timer stat, append a fresh one with `P2` from the requested
    /// ticks, and write `Board.Info.Message`. An empty message only removes the
    /// timer.
    pub(super) fn display_message(&mut self, ticks: i16, message: &str) {
        // `Board.Info.Message` is a DOS `string` of CP437 bytes; decode it only
        // when drawing (`DisplayMessage`, `SRC/GAME.PAS:1151-1160`).
        let raw_message = encode_cp437(message);
        self.display_message_raw(ticks, &raw_message);
    }

    /// Byte-preserving `DisplayMessage` (`SRC/GAME.PAS:1151-1160`): stores
    /// raw CP437 bytes directly into `Board.Info.Message`
    /// without a lossy Unicode round-trip (preserving `0xFF` and raw high
    /// bytes verbatim in `.SAV` files).
    pub(super) fn display_message_raw(&mut self, ticks: i16, raw_message: &[u8]) {
        if let Some(stat_id) = self.stat_at(0, 0) {
            self.remove_stat(stat_id);
            // `DisplayMessage` redraws the board border after removing the
            // existing message timer (`SRC/GAME.PAS:1151-1154`).
            self.record_board_border();
        }

        if raw_message.is_empty() {
            // `DisplayMessage(0, '')` only removes the `(0, 0)` timer and
            // redraws the border; it does not overwrite `Board.Info.Message`
            // (`SRC/GAME.PAS:1151-1160`).
            self.message_line_p2 = None;
            return;
        }
        // `DisplayMessage` calls `AddStat`, which refuses when `StatCount` is at
        // `MAX_STAT`, and then unconditionally writes `Board.Stats[Board.StatCount].P2`
        // (`SRC/GAME.PAS:900`, `1157-1158`).
        let timer_p2 = message_timer_p2(ticks, self.tick_time_duration);
        if self.board.stats.len() <= MAX_STAT {
            // `AddStat(0, 0, E_MESSAGE_TIMER, 0, 1, StatTemplateDefault)` reads
            // `Under := Board.Tiles[0][0]` and writes `E_MESSAGE_TIMER` into
            // `Board.Tiles[0][0]` (`SRC/GAME.PAS:907, 916-920, 1157`). Because
            // `BoardOpen` never resets `Board.Tiles[0][0]`, an active message
            // timer carried across a board or world load causes the next timer's
            // `Under` to capture `E_MESSAGE_TIMER` (`[2, 0]`).
            let under = self.tile_0_0;
            let color = if is_placeable_on_top(under.element) {
                under.color & 0x70
            } else {
                0
            };
            self.tile_0_0 = Tile {
                element: E_MESSAGE_TIMER,
                color,
            };
            self.board.stats.push(Stat {
                x: 0,
                y: 0,
                step_x: 0,
                step_y: 0,
                cycle: 1,
                p1: 0,
                p2: timer_p2,
                p3: 0,
                follower: -1,
                leader: -1,
                under,
                data_pointer: [0; 4],
                data_pos: 0,
                data: Vec::new(),
                shared_from: None,
                unk1: [0; 4],
                unk2: [0; 4],
            });
            // `DisplayMessage` itself does not draw the message line; wait for
            // the first timer tick. A fresh timer must still tick this cycle if
            // the loop reaches it (`SRC/GAME.PAS:1157`, `1570-1573`).
            self.message_line_p2 = None;
        } else if let Some(last) = self.board.stats.last_mut() {
            last.p2 = timer_p2;
        }
        self.board.info.message.assign_bytes(raw_message);
        self.messages.push(decode_cp437(raw_message));
    }

    /// `ElementMessageTimerTick` (`SRC/ELEMENTS.PAS:62-78`): count `P2` down and
    /// remove the timer and `Board.Info.Message` on expiry.
    #[cfg(test)]
    pub(super) fn tick_message_timer(&mut self) {
        if let Some(stat_id) = self.stat_at(0, 0) {
            self.tick_message_timer_stat(stat_id);
        }
    }

    /// `ElementMessageTimerTick(statId)` (`SRC/ELEMENTS.PAS:62-78`).
    pub(super) fn tick_message_timer_stat(&mut self, stat_id: StatId) {
        let Some(stat) = self.board.stats.get(stat_id) else {
            return;
        };
        if stat.x != 0 {
            return;
        }
        let p2 = stat.p2;
        if p2 == 1 {
            // `ElementMessageTimerTick` writes the line, decrements to zero,
            // then `BoardDrawBorder` clears it (`SRC/ELEMENTS.PAS:67-73`).
            self.message_line_p2 = None;
            self.remove_stat(stat_id);
            // The timer removes itself while it is the stat being ticked, so
            // `RemoveStat` does not adjust the cursor; `ElementMessageTimerTick`
            // decrements it explicitly so the shifted stat still ticks in this
            // cycle (`SRC/ELEMENTS.PAS:70-71`).
            self.current_stat_ticked = self.current_stat_ticked.saturating_sub(1);
            // `ElementMessageTimerTick` redraws the border before clearing the
            // message (`SRC/ELEMENTS.PAS:69-74`). Phase 2 records the cells
            // without the star draw-proc side effect.
            self.record_board_border();
            self.board.info.message.assign("");
        } else {
            // The line uses the pre-decrement `P2` (`SRC/ELEMENTS.PAS:67-68`).
            // `P2` is a byte in the reference, so `0 - 1` wraps to 255
            // (`SRC/GAMEVARS.PAS`, `TStat.P2`); the game-over message can hit
            // that with a zero `TickTimeDuration`.
            self.message_line_p2 = Some(p2);
            // `ElementMessageTimerTick` writes the line before decrementing
            // (`SRC/ELEMENTS.PAS:67-68`).
            self.record_message_line(p2);
            self.board.stats[stat_id].p2 = p2.wrapping_sub(1);
        }
    }

    pub(super) fn is_walkable(&self, x: i16, y: i16) -> bool {
        self.tile(x, y)
            .map(|tile| is_walkable(tile.element))
            .unwrap_or(false)
    }

    pub(super) fn clear_tile(&mut self, x: i16, y: i16) {
        if let Some((row, column)) = self.tile_index(x, y) {
            self.board.tiles[row][column].element = E_EMPTY;
        }
    }

    pub(super) fn set_tile_element(&mut self, x: i16, y: i16, element: u8) {
        if let Some((row, column)) = self.tile_index(x, y) {
            self.board.tiles[row][column].element = element;
        }
    }

    pub(super) fn set_tile(&mut self, x: i16, y: i16, tile: Tile) {
        if let Some((row, column)) = self.tile_index(x, y) {
            self.board.tiles[row][column] = tile;
        }
    }

    /// Adds a stat-backed element to the board, mirroring `AddStat`.
    pub(super) fn add_stat(&mut self, x: i16, y: i16, spec: NewStat) -> Option<StatId> {
        if self.board.stats.len() > MAX_STAT {
            return None;
        }
        let under = self.tile(x, y)?;
        let stat_id = self.board.stats.len();
        let mut color = spec.color;
        // `AddStat` composes the color from the *under* tile's
        // `PlaceableOnTop` (`SRC/GAME.PAS:916-919`).
        if is_placeable_on_top(under.element) {
            color = (color & 0x0F) + (under.color & 0x70);
        }

        self.board.stats.push(Stat {
            x: x as u8,
            y: y as u8,
            step_x: spec.step_x,
            step_y: spec.step_y,
            cycle: spec.cycle,
            p1: spec.p1,
            p2: spec.p2,
            p3: spec.p3,
            follower: -1,
            leader: -1,
            under,
            data_pointer: [0; 4],
            data_pos: 0,
            data: Vec::new(),
            shared_from: None,
            unk1: [0; 4],
            unk2: [0; 4],
        });
        self.set_tile(
            x,
            y,
            Tile {
                element: spec.element,
                color,
            },
        );
        // `AddStat` draws the new tile (`SRC/GAME.PAS:922-923`); for a visible
        // star, `draw_board_tile` runs `ElementStarDraw` and advances its color
        // (`SRC/ELEMENTS.PAS:669-675`).
        self.draw_board_tile(x, y);
        Some(stat_id)
    }

    /// Copies a source stat into a new stat at `(x, y)`, mirroring `AddStat`
    /// with a live source `TStat` (used by duplicators). The reference passes
    /// `Board.Stats[sourceStatId]`, so the copy keeps the live program, cycle,
    /// and step rather than the serialized stat (`SRC/ELEMENTS.PAS:963-999`),
    /// but `AddStat` resets `DataPos := 0` (`SRC/GAME.PAS:908`). The effective
    /// cap is `MAX_STAT`: the duplicator's outer `MAX_STAT + 24` guard is
    /// followed by `AddStat`'s `StatCount < MAX_STAT` check
    /// (`SRC/ELEMENTS.PAS:983`, `SRC/GAME.PAS:900`).
    pub(super) fn duplicate_stat(
        &mut self,
        source_stat_id: StatId,
        x: i16,
        y: i16,
        template: Option<&Object>,
    ) -> Option<StatId> {
        if self.board.stats.len() > MAX_STAT {
            return None;
        }
        let under = self.tile(x, y)?;
        let source_tile = self
            .stat_position(source_stat_id)
            .and_then(|(sx, sy)| self.tile(sx, sy))?;
        let source = self.board.stats.get(source_stat_id)?.clone();
        let stat_id = self.board.stats.len();

        let mut stat = source;
        stat.x = x as u8;
        stat.y = y as u8;
        stat.under = under;
        stat.data_pos = 0;
        stat.data_pointer = [0; 4];
        stat.shared_from = None;
        if let Some(template) = template {
            stat.data = template.program.clone();
        }
        self.board.stats.push(stat);

        // `AddStat` composes the color from the target tile's `PlaceableOnTop`
        // (`SRC/GAME.PAS:916-919`).
        let mut color = source_tile.color;
        if is_placeable_on_top(under.element) {
            color = (color & 0x0F) + (under.color & 0x70);
        }
        self.set_tile(
            x,
            y,
            Tile {
                element: source_tile.element,
                color,
            },
        );
        // `AddStat` draws the copied cell (`SRC/GAME.PAS:922-923`); the
        // duplicator draws it again (`SRC/ELEMENTS.PAS:988`).
        self.draw_board_tile(x, y);
        Some(stat_id)
    }

    pub(super) fn tile_element(&self, x: i16, y: i16) -> u8 {
        self.tile(x, y)
            .map(|tile| tile.element)
            .unwrap_or(E_BOARD_EDGE)
    }

    /// Applies the draw-proc side effects of `TransitionDrawToBoard`
    /// (`SRC/GAME.PAS:416-425`): `BoardDrawBorder` draws the top/bottom rows and
    /// then the left/right columns, and the transition table draws every cell
    /// again. `ElementStarDraw` increments the star tile color on each visible
    /// draw (`SRC/ELEMENTS.PAS:669-675`), so an interior star advances once and
    /// a border star advances twice; hidden dark-room tiles are not drawn
    /// (`SRC/GAME.PAS:371-376`). The reference calls this from
    /// `TransitionDrawBoardChange` (`1304`), a debug `DARK` toggle (`1396`),
    /// and the board-edge/passage paths.
    pub(super) fn draw_board_transition(&mut self) {
        self.draw_board_border();
        for y in 1..=BOARD_HEIGHT as i16 {
            for x in 1..=BOARD_WIDTH as i16 {
                self.draw_board_tile(x, y);
            }
        }
    }

    /// `TransitionDrawBoardChange` (`SRC/GAME.PAS:1301-1305`): fill the board
    /// with `#219`/`$05`, then `TransitionDrawToBoard`. The reference calls it
    /// on the initial play draw (`1508-1509`), a passage teleport (`1350`), and
    /// a board-edge entry (`ELEMENTS.PAS:1250`).
    pub(super) fn draw_board_change(&mut self) {
        self.record_transition_fill(219, 0x05);
        self.draw_board_transition();
    }

    /// One `BoardDrawTile` call with its draw-proc side effect and draw-log
    /// entry (`SRC/GAME.PAS:366-399`). A visible star advances its color on the
    /// draw (`SRC/ELEMENTS.PAS:669-675`).
    pub(super) fn draw_board_tile(&mut self, x: i16, y: i16) {
        if self.tile_visible(x, y) && self.tile_element(x, y) == E_STAR {
            self.cycle_star_color(x, y);
        }
        self.record_draw(x, y);
    }

    /// `BoardDrawBorder` (`SRC/GAME.PAS:401-414`): the top/bottom rows, then the
    /// left/right columns.
    pub(super) fn draw_board_border(&mut self) {
        for x in 1..=BOARD_WIDTH as i16 {
            self.draw_board_tile(x, 1);
            self.draw_board_tile(x, BOARD_HEIGHT as i16);
        }
        for y in 1..=BOARD_HEIGHT as i16 {
            self.draw_board_tile(1, y);
            self.draw_board_tile(BOARD_WIDTH as i16, y);
        }
    }

    /// `BoardDrawBorder` (`SRC/GAME.PAS:401-414`): draws top/bottom rows then
    /// left/right columns via `BoardDrawTile`, advancing any visible border or
    /// corner star tiles (`SRC/ELEMENTS.PAS:669-675`; `DIV-111`).
    pub(super) fn record_board_border(&mut self) {
        self.draw_board_border();
    }

    /// `ElementStarDraw` increments the star tile color on every visible
    /// `BoardDrawTile` call and wraps `> $0F` to `$09`
    /// (`SRC/ELEMENTS.PAS:669-675`, `SRC/GAME.PAS:371-376`). The port's
    /// renderer is a pure read, so `draw_board_tile` runs this side effect at
    /// every reference `BoardDrawTile` site; pure TUI repaints never mutate
    /// board state.
    pub(super) fn cycle_star_color(&mut self, x: i16, y: i16) {
        if let Some((row, column)) = self.tile_index(x, y) {
            let tile = &mut self.board.tiles[row][column];
            tile.color = tile.color.wrapping_add(1);
            if tile.color > 15 {
                tile.color = 9;
            }
        }
    }

    /// The reference's tile array is padded with `TileBoardEdge`
    /// (`E_BOARD_EDGE`, color `$00`) at `x = 0`/`BOARD_WIDTH + 1` and
    /// `y = 0`/`BOARD_HEIGHT + 1` (`SRC/GAME.PAS:100-101`, `292-297`). The port
    /// stores only the 60x25 interior, so a duplicator front on that ring
    /// synthesizes the border tile (`SRC/ELEMENTS.PAS:990-994`).
    pub(super) fn border_tile(x: i16, y: i16) -> Option<Tile> {
        if x == 0 || x == BOARD_WIDTH as i16 + 1 || y == 0 || y == BOARD_HEIGHT as i16 + 1 {
            Some(Tile {
                element: E_BOARD_EDGE,
                color: 0,
            })
        } else {
            None
        }
    }
}
