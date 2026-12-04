//! Board transitions, monitor mode, board-edge/passage travel, and save/load snapshots.

use std::fs;
use std::path::Path;

use crate::oop::StatId;
use crate::world::{
    BOARD_HEIGHT, BOARD_WIDTH, Board, Tile, World, parse_world_with_progress, serialize_world,
};

use super::oop_host::{detach_invalid_shared_stats, load_objects, sync_runtime_programs};
use super::state::{
    BOARD_CLOCK_HSECS, EngineError, PassageTransition, PendingBoardEdgeEntry, PlayerMove,
    SOUND_BOARD_CHANGE, SOUND_TIME_LIMIT_WARNING, WindowOrigin,
};
use super::{E_EMPTY, E_MONITOR, E_PASSAGE, E_PLAYER, Engine, element_def, is_walkable};

impl Engine {
    /// Builds a world snapshot for a saved game. Mirrors `BoardClose` +
    /// `WorldSave` (`SRC/GAME.PAS:152-213`, `763-801`): the current board is
    /// replaced with the live runtime board, pending stat shifts are applied to
    /// a copy of the runtime objects, and the save flag is set as a port
    /// guarantee. The reference sets `WorldInfo.IsSave` on the first successful
    /// unpause (`GAME.PAS:1566`), not in `WorldSave`. Other boards keep their
    /// last serialized runtime state (the loaded board if never visited). An
    /// out-of-range current board is clamped to 0 so the snapshot stays
    /// loadable.
    pub fn snapshot(&self) -> World {
        self.world_snapshot(true, true)
    }

    /// Returns the live world for the editor handoff. Unlike [`Engine::snapshot`]
    /// this preserves the live `IsSave` flag (the editor's entry gate reads it)
    /// and leaves the monitor stat-0 tile in place, matching `EditorLoop`'s view
    /// of the process `World` (`SRC/EDITOR.PAS:621-643`).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn to_world(&self) -> World {
        self.world_snapshot(false, false)
    }

    pub(super) fn world_snapshot(&self, restore_monitor_tile: bool, mark_saved: bool) -> World {
        let mut boards = self.boards.clone();
        let current = usize::try_from(self.state.info.current_board)
            .ok()
            .filter(|&index| index < boards.len())
            .unwrap_or(0);
        if let Some(slot) = boards.get_mut(current) {
            let mut live = self.state.board.clone();
            sync_runtime_programs(&mut live, &self.aligned_objects());
            if restore_monitor_tile && self.monitor_mode {
                // The menu replaces stat 0 with `E_MONITOR` in memory only
                // (`GAME.PAS:1500-1502`); snapshots keep the player tile.
                set_stat_zero_tile(&mut live, E_PLAYER, element_def(E_PLAYER).color);
            }
            *slot = live;
        }
        for board in &mut boards {
            detach_invalid_shared_stats(board);
        }
        let mut info = self.state.info.clone();
        info.current_board = current as i16;
        if mark_saved {
            info.is_save = true;
        }
        World {
            info,
            boards,
            trailing: self.world_trailing.clone(),
            raw_boards: self.board_raw.clone(),
            board_errors: self.board_errors.clone(),
        }
    }

    /// Writes the live game to `path` as a reference-compatible `.SAV` world
    /// (`GameWorldSave` with `.SAV`, `SRC/GAME.PAS:815-827`).
    pub fn save_game(&self, path: &Path) -> Result<(), EngineError> {
        let bytes = serialize_world(&self.snapshot())?;
        crate::fsutil::write_atomic(path, &bytes)?;
        Ok(())
    }

    /// Loads a saved game into the reference restore state, mirroring
    /// `GameWorldLoad('.SAV')` (`SRC/GAME.PAS:829-871`), `WorldLoad`/`BoardOpen`
    /// (`691-761`), `BoardChange` (`270-276`), and the `GamePlayLoop(true)`
    /// entry (`1416-1509`). Unlike `begin_play`, the restore path does **not**
    /// call `BoardEnter` (`1307-1319`), so the saved `BoardTimeSec` and
    /// `StartPlayerX/Y` are preserved, the dark-room hint is not shown, and
    /// `BoardChange` resets stat 0's tile (ADR 0063).
    pub fn load_game(path: &Path) -> Result<Self, EngineError> {
        Self::load_game_with_progress(path, |_| {})
    }

    /// Loads a saved game while reporting each board read to `on_board`.
    pub fn load_game_with_progress(
        path: &Path,
        on_board: impl FnMut(usize),
    ) -> Result<Self, EngineError> {
        let data = fs::read(path)?;
        let world = parse_world_with_progress(&data, on_board)?;
        Self::restore_from_world(&world)
    }

    /// Loads a saved game opened directly on `board_id` (`--board <n>`,
    /// ADR 0070) without touching the saved default board first.
    pub fn load_game_on_board_with_progress(
        path: &Path,
        board_id: i16,
        on_board: impl FnMut(usize),
    ) -> Result<Self, EngineError> {
        let data = fs::read(path)?;
        let mut world = parse_world_with_progress(&data, on_board)?;
        world.info.current_board = board_id;
        Self::restore_from_world(&world)
    }

    /// Mirrors the reference `R` restore entry. `GameWorldLoad` fills the board
    /// with `$44` after `WorldLoad` (`SRC/GAME.PAS:867`); `BoardChange` reopens
    /// the current board (`270-276`); `GamePlayLoop(true)` refreshes the
    /// sidebar and runs `TransitionDrawBoardChange` (`1416-1509`).
    pub(crate) fn restore_from_world(world: &World) -> Result<Self, EngineError> {
        // `Engine::new` shows the initial dark-room hint; the restore path does
        // not call `BoardEnter`, so build without it.
        let mut engine = Self::from_world(world, false)?;
        let current = engine.state.info.current_board;
        engine.record_world_load_fill();
        // `from_world` validated `current`, so `BoardChange` cannot fail here.
        let _ = engine.change_board(current);
        // `GamePlayLoop(true)` entry: the `GameUpdateSidebar` cells are recorded
        // as the sidebar refresh (the TUI rebuild draws the full `GameDrawSidebar`
        // layout), and `CurrentTick := Random(100)` starts the tick phase
        // (`SRC/GAME.PAS:1420-1426`, `1486`, `1515`).
        engine.state.sound_block_queueing = false;
        engine.state.pre_cycle_health = None;
        engine.state.stat_zero_stage_a_done = false;
        engine.state.pending_board_time_hsecs = 0;
        engine.state.paused = false;
        engine.state.modal_resume = None;
        engine.state.window_origin = None;
        engine.state.window_close_delta = None;
        engine.state.current_stat_ticked = engine.state.board.stats.len();
        engine.state.sidebar_active = true;
        engine.state.randomize_tick();
        engine.state.clamp_health();
        engine.state.record_sidebar();
        // `TransitionDrawBoardChange` (`1301-1305`): `$05` fill + border/board
        // draw, advancing stars once; the TUI rebuild supersedes the events.
        engine.state.draw_board_change();
        Ok(engine)
    }

    /// Runs the reference `BoardEnter` setup (`SRC/GAME.PAS:1307-1319`): the
    /// board start position becomes the current player position, the board time
    /// resets, and the dark-room hint is shown once. The first
    /// `GamePlayLoop(true)` then calls `TransitionDrawBoardChange`, whose
    /// `TransitionDrawToBoard` draw advances star colors (`SRC/GAME.PAS:1508-1509`,
    /// `416-425`).
    pub fn begin_play(&mut self) {
        // `GamePlayLoop` starts every entry with `CurrentTick := Random(100)`
        // (`SRC/GAME.PAS:1515`), so a title-board phase cannot leak into play
        // (DIV-104).
        self.state.randomize_tick();
        // `SoundBlockQueueing` is reset when the previous `GamePlayLoop` exited
        // (`SRC/GAME.PAS:1607`); a fresh play entry starts unblocked.
        self.state.sound_block_queueing = false;
        self.state.pre_cycle_health = None;
        self.state.stat_zero_stage_a_done = false;
        self.state.pending_board_time_hsecs = 0;
        self.state.paused = false;
        self.state.modal_resume = None;
        self.state.window_origin = None;
        self.state.window_close_delta = None;
        self.state.current_stat_ticked = self.state.board.stats.len();
        // `GameTitleLoop` sets `GameStateElement := E_PLAYER` before the play
        // loop (`SRC/GAME.PAS:1679`), so `GameUpdateSidebar` runs again.
        self.state.sidebar_active = true;
        self.board_enter();
        self.state.draw_board_change();
    }

    /// Advances the board clock from elapsed hundredths of a second, mirroring
    /// `SoundHasTimeElapsed(World.Info.BoardTimeHsec, 100)`
    /// (`SRC/ELEMENTS.PAS:1481-1483`, `SRC/SOUNDS.PAS:156-182`).
    ///
    /// `BoardTimeHsec` is the DOS wall-clock timestamp of the last elapsed check
    /// that fired (`sec * 100 + hSec`, `0..=5999`), not a sub-second remainder:
    /// the reference computes `hSecsDiff := Word((hSecsTotal - counter) + 6000)
    /// mod 6000`, fires when it reaches the duration, and stores the current
    /// timestamp back into the counter (`SRC/SOUNDS.PAS:168-178`). So a long
    /// stall advances `BoardTimeSec` by at most one and drops the excess, and a
    /// reference-written save keeps its timestamp phase.
    ///
    /// The `.SAV` field stays the same two-byte integer
    /// (`SRC/GAMEVARS.PAS:121-122`); only its value semantics match DOS now
    /// (DIV-093, ADR 0055). The fire is a no-op when the board has no time limit
    /// or the player is dead, the same guard as the reference time block, but
    /// the runtime wall-clock stand-in still advances: the DOS clock keeps
    /// running while paused, in a modal, on the title/menu screen, or dead, and
    /// only the guarded block checks it (`SRC/ELEMENTS.PAS:1481-1483`,
    /// `SRC/SOUNDS.PAS:156-182`). The first live check after a frozen interval
    /// or a revival therefore sees the whole gap, fires once, stores the current
    /// timestamp, and drops the excess (`SRC/GAME.PAS:1192`, DIV-092).
    pub fn advance_board_time(&mut self, hsecs: u32) {
        // The steady-state `GetTime` path wraps at one minute
        // (`sec * 100 + hSec`, `SRC/SOUNDS.PAS:168-170`). The startup
        // `TimerTicks * 6` path uses a 16-bit `TimerTicks: word` and a raw
        // `Word` difference (`SOUNDS.PAS:48`, `171-173`), so it wraps at 16
        // bits, not at one minute; the port models only the `GetTime` path.
        let now = (i64::from(self.state.board_clock_hsec) + i64::from(hsecs))
            .rem_euclid(i64::from(BOARD_CLOCK_HSECS)) as i32;
        self.state.board_clock_hsec = now;

        if self.state.board.info.time_limit_sec <= 0 || self.state.info.health <= 0 {
            return;
        }

        // `SoundHasTimeElapsed` treats `counter` as a timestamp, so any
        // `0..=5999` value from a reference-written save is valid. A corrupt
        // value is clamped instead of wrapping (port-only safety guard).
        let counter = i32::from(
            self.state
                .info
                .board_time_hsec
                .clamp(0, (BOARD_CLOCK_HSECS - 1) as i16),
        );
        if (i64::from(now) - i64::from(counter)).rem_euclid(i64::from(BOARD_CLOCK_HSECS)) < 100 {
            return;
        }

        self.state.info.board_time_hsec = now as i16;
        self.state.info.board_time_sec = self.state.info.board_time_sec.saturating_add(1);

        let time_limit = self.state.board.info.time_limit_sec;
        if time_limit - 10 == self.state.info.board_time_sec {
            self.state.display_message(200, "Running out of time!");
            self.state.queue_sound(3, SOUND_TIME_LIMIT_WARNING);
        } else if self.state.info.board_time_sec > time_limit {
            // `DamageStat(0)` queues the non-lethal or death cue and resets the
            // board time after non-lethal damage (`SRC/GAME.PAS:1176-1196`).
            self.state.damage_player();
        }
        // `ElementPlayerTick` refreshes the sidebar after the time block
        // (`SRC/ELEMENTS.PAS:1492`).
        self.state.record_sidebar();
        self.apply_stat_shifts();
    }

    /// Shows the title/monitor screen: switches to board 0 and replaces stat 0's
    /// tile with `E_MONITOR` (`GAME.PAS:1620`, `1500-1502`).
    pub fn enter_monitor(&mut self) -> bool {
        if self.monitor_mode {
            return true;
        }
        // `GamePlayLoop` exits through `SoundClearQueue` and resets
        // `SoundBlockQueueing` before the title loop resumes
        // (`SRC/GAME.PAS:1594`, `1607`).
        self.state.sounds.clear();
        self.state.sound_block_queueing = false;
        self.state.pre_cycle_health = None;
        self.state.stat_zero_stage_a_done = false;
        self.state.pending_board_time_hsecs = 0;
        self.state.paused = false;
        self.state.modal_resume = None;
        self.state.window_origin = None;
        self.state.window_close_delta = None;
        self.state.current_stat_ticked = self.state.board.stats.len();
        if !self.change_board(0) {
            return false;
        }
        set_stat_zero_tile(
            &mut self.state.board,
            E_MONITOR,
            element_def(E_MONITOR).color,
        );
        // `GameStateChange` clears the message timer for the monitor
        // (`SRC/GAME.PAS:1504`).
        self.state.display_message(0, "");
        self.apply_stat_shifts();
        // `GamePlayLoop` writes `Pick a command:` at `(62, 5)` after the message
        // clear (`SRC/GAME.PAS:1503-1506`).
        self.state
            .record_sidebar_text(5, 2, b"Pick a command:", 0x1B);
        // `GamePlayLoop` starts every entry with `CurrentTick := Random(100)`
        // (`SRC/GAME.PAS:1515`); the monitor tick phase is randomized like DOS
        // (DIV-104).
        self.state.randomize_tick();
        // `GameTitleLoop` passes `boardChanged` to `GamePlayLoop`, which runs
        // `TransitionDrawBoardChange` (`SRC/GAME.PAS:1508-1509`); the draw procs
        // advance loaded stars (DIV-162).
        self.state.draw_board_change();
        // `GameTitleLoop` sets `GameStateElement := E_MONITOR` before the
        // monitor tick (`SRC/GAME.PAS:1622`), making `GameUpdateSidebar` a
        // no-op while the title screen runs.
        self.state.sidebar_active = false;
        self.monitor_mode = true;
        true
    }

    /// Re-enters the monitor screen after a title modal, mirroring the
    /// `GamePlayLoop` entry: reassert the monitor tile under stat 0, clear the
    /// message line, and restart the deterministic tick phase
    /// (`SRC/GAME.PAS:1500-1506`, `1515-1516`). The board itself is not
    /// reloaded; `GameTitleLoop` only reloads board 0 on its outer
    /// `BoardChange(0)` loop (`SRC/GAME.PAS:1620`).
    pub(crate) fn refresh_monitor(&mut self) {
        if !self.monitor_mode {
            return;
        }
        set_stat_zero_tile(
            &mut self.state.board,
            E_MONITOR,
            element_def(E_MONITOR).color,
        );
        self.clear_message();
        // Each `GamePlayLoop` entry writes `Pick a command:` at `(62, 5)`
        // (`SRC/GAME.PAS:1503-1506`).
        self.state
            .record_sidebar_text(5, 2, b"Pick a command:", 0x1B);
        // Each `GamePlayLoop` entry runs `CurrentTick := Random(100)`
        // (`SRC/GAME.PAS:1515`), including the return from a title modal.
        self.state.randomize_tick();
    }

    /// Runs the reference `GamePlayLoop` exit for the monitor screen
    /// (`SRC/GAME.PAS:1594-1607`): `SoundClearQueue` drops the queued title cue,
    /// `SidebarClearLine(5)` is recorded as a base-screen write, stat 0's
    /// `E_PLAYER` tile is restored, and `SoundBlockQueueing` is reset. The TUI
    /// calls this before `GameTitleLoop` handles the command key
    /// (`1628-1676`), so a modal's own cue is queued after the clear. Monitor
    /// mode stays set so the TUI can reassert the monitor tile on return.
    pub(crate) fn suspend_monitor(&mut self) {
        if self.monitor_mode {
            // `SoundClearQueue` (`SRC/GAME.PAS:1594`) and
            // `SoundBlockQueueing := false` (`1607`).
            self.state.sounds.clear();
            self.state.sound_block_queueing = false;
            // `Board.Tiles[Board.Stats[0]] := E_PLAYER` (`1604-1605`).
            set_stat_zero_tile(&mut self.state.board, E_PLAYER, element_def(E_PLAYER).color);
            // `SidebarClearLine(5)` at the monitor loop exit (`1600-1601`).
            self.state.record_sidebar_clear_line(5);
        }
    }

    /// Leaves the monitor screen: restores stat 0's player tile and switches to
    /// `board_id` (`GAME.PAS:1604-1605`, `1643`).
    /// `BoardChange(ReturnBoardId)` after the title `P` reload
    /// (`SRC/GAME.PAS:1636-1643`). `WorldLoad` already opened the current board
    /// (`752`); `BoardChange` writes `E_PLAYER` with the player color under
    /// stat 0, then closes and reopens the board (`270-276`). A stored stat-0
    /// tile that is not a plain player tile is replaced before play.
    pub fn board_change_to_current(&mut self) -> bool {
        let current = self.state.info.current_board;
        self.change_board(current)
    }

    pub fn leave_monitor(&mut self, board_id: i16) -> bool {
        if self.monitor_mode {
            set_stat_zero_tile(&mut self.state.board, E_PLAYER, element_def(E_PLAYER).color);
            self.monitor_mode = false;
        }
        // `GameTitleLoop` restores `GameStateElement := E_PLAYER` for the play
        // entry (`SRC/GAME.PAS:1679`).
        self.state.sidebar_active = true;
        self.change_board(board_id)
    }

    /// Switches to `board_id` and runs the reference `BoardEnter` +
    /// `TransitionDrawBoardChange` setup (ADR 0070). Unlike [`Self::leave_monitor`],
    /// this returns an explicit error when `board_id` is out of range or corrupt.
    pub fn select_board(&mut self, board_id: i16) -> Result<(), EngineError> {
        if board_id < 0 || board_id as usize >= self.boards.len() {
            return Err(EngineError::BoardOutOfRange {
                index: board_id,
                count: self.boards.len(),
            });
        }
        if let Some(error) = self
            .board_errors
            .get(board_id as usize)
            .and_then(Option::as_ref)
        {
            return Err(EngineError::World(error.clone()));
        }
        if self.monitor_mode {
            set_stat_zero_tile(&mut self.state.board, E_PLAYER, element_def(E_PLAYER).color);
            self.monitor_mode = false;
        }
        self.change_board(board_id);
        self.begin_play();
        Ok(())
    }

    /// Returns whether the title/monitor screen is active.
    pub fn is_monitor_mode(&self) -> bool {
        self.monitor_mode
    }

    /// Handles `ElementBoardEdgeTouch` when the player steps past the 60x25
    /// board. `base_x`/`base_y` are stat 0's position, which the reference uses
    /// for the cross-axis entry coordinate (`SRC/ELEMENTS.PAS:1211-1218`); a
    /// stat-backed player clone passes the same stat-0 position.
    pub(super) fn cross_board(
        &mut self,
        base_x: i16,
        base_y: i16,
        delta_x: i16,
        delta_y: i16,
        source_stat: StatId,
    ) -> PlayerMove {
        // Guard cyclic interior `E_BOARD_EDGE` recursion with `boards.len() + 1`
        // hops so cyclic boards terminate safely (`SRC/ELEMENTS.PAS:1240-1241`,
        // `DIV-246`).
        let max_hops = self.boards.len().saturating_add(1);
        self.cross_board_recursive(base_x, base_y, delta_x, delta_y, source_stat, max_hops)
    }

    pub(super) fn cross_board_recursive(
        &mut self,
        base_x: i16,
        base_y: i16,
        delta_x: i16,
        delta_y: i16,
        source_stat: StatId,
        remaining_hops: usize,
    ) -> PlayerMove {
        // `ElementBoardEdgeTouch` checks deltaY first, then deltaX, and its
        // else branch defaults to neighbor 3 with `entryX := 1`
        // (`SRC/ELEMENTS.PAS:1222-1234`). The default also covers a zero player
        // delta from a duplicator player-front touch (DIV-146).
        let neighbor_id = if delta_y == -1 {
            0
        } else if delta_y == 1 {
            1
        } else if delta_x == -1 {
            2
        } else {
            3
        };

        let neighbor = self.state.board.info.neighbor_boards[neighbor_id];
        if neighbor == 0 {
            return PlayerMove::OutOfBounds;
        }

        // A deltaY branch leaves `entryX` at stat 0's X; otherwise the
        // reference sets it to `BOARD_WIDTH` for left or `1` for right/zero.
        let entry_x = if delta_y == -1 || delta_y == 1 {
            base_x
        } else if delta_x == -1 {
            BOARD_WIDTH as i16
        } else {
            1
        };
        let entry_y = if delta_y == -1 {
            BOARD_HEIGHT as i16
        } else if delta_y == 1 {
            1
        } else {
            base_y
        };

        let old_board = self.state.info.current_board;
        if !self.change_board(neighbor as i16) {
            return PlayerMove::Blocked;
        }

        // `ElementBoardEdgeTouch` calls the entry tile's `TouchProc`; a pushable
        // entry tile is pushed before the touch (`SRC/ELEMENTS.PAS:1240-1242`,
        // `1118-1122`).
        self.push_before_touch(entry_x, entry_y, delta_x, delta_y);
        let touch = self
            .state
            .touch_tile(entry_x, entry_y, delta_x, delta_y, source_stat);
        self.state.move_cancelled = touch.delta_x == 0 && touch.delta_y == 0;
        if let Some(passage) = touch.passage {
            let result = self.teleport_passage(passage);
            if result != PlayerMove::Moved {
                return result;
            }
            // `ElementBoardEdgeTouch` touches the entry tile first, then checks
            // `Board.Tiles[entryX][entryY]` on the resulting board
            // (`SRC/ELEMENTS.PAS:1239-1256`). For a passage the touch has
            // already switched to the passage destination, so this is the
            // destination board's edge coordinate; when it is blocked the
            // reference changes back to the original board.
            return self.finish_board_edge_entry(old_board, entry_x, entry_y, true);
        }
        if touch.board_edge && remaining_hops > 0 {
            // Recursive interior `E_BOARD_EDGE` chain (`SRC/ELEMENTS.PAS:1240-1241`):
            // the inner call reads the neighbor board's `Stats[0].X/Y`.
            let (cur_x, cur_y) = self.state.player_position();
            let _ = self.cross_board_recursive(
                cur_x,
                cur_y,
                delta_x,
                delta_y,
                source_stat,
                remaining_hops - 1,
            );
            if self.state.text_window.is_some() {
                // Inner hop parked on a blocking entry scroll; record this outer
                // frame so unwinding runs in Pascal call-stack order.
                self.state
                    .pending_board_edge_entries
                    .push(PendingBoardEdgeEntry {
                        old_board,
                        entry_x,
                        entry_y,
                    });
                return PlayerMove::Blocked;
            }
            return self.finish_board_edge_entry(old_board, entry_x, entry_y, false);
        }
        self.apply_touch_effects(touch);

        // If an entry-tile scroll opened a blocking text window, keep the
        // neighbor board active so links and deferred scroll removal run on the
        // neighbor board, then complete the walkability check/entry or revert
        // when the window closes (`SRC/ELEMENTS.PAS:1021-1040`, `1239-1256`).
        if self.state.text_window.is_some() {
            self.state.cancel_tick_delta();
            if self.state.window_origin.is_none() {
                self.state.window_origin = Some(WindowOrigin::BoardEdgeScroll {
                    old_board: old_board as usize,
                    entry_x,
                    entry_y,
                    delta_x,
                    delta_y,
                    source_stat,
                    from_paused: self.state.paused,
                });
                if !self.state.paused {
                    self.state.touch_window_pending = true;
                }
            }
            self.state
                .pending_board_edge_entries
                .push(PendingBoardEdgeEntry {
                    old_board,
                    entry_x,
                    entry_y,
                });
            return PlayerMove::Blocked;
        }

        self.finish_board_edge_entry(old_board, entry_x, entry_y, false)
    }

    pub(super) fn finish_board_edge_entry(
        &mut self,
        old_board: i16,
        entry_x: i16,
        entry_y: i16,
        from_passage: bool,
    ) -> PlayerMove {
        let entry = self.state.tile(entry_x, entry_y);
        let can_enter = entry
            .map(|tile| tile.element == E_PLAYER || is_walkable(tile.element))
            .unwrap_or(false);

        if can_enter {
            if entry.map(|tile| tile.element) != Some(E_PLAYER) {
                self.state.move_stat(0, entry_x, entry_y);
                self.sync_moved_objects();
            }
            // `ElementBoardEdgeTouch` zeroes the input delta after a successful
            // transition (`SRC/ELEMENTS.PAS:1251-1252`), so the reference skips
            // the movement blip even when the entry tile queued no sound.
            self.state.move_cancelled = true;
            // `ElementBoardEdgeTouch` calls `TransitionDrawBoardChange` before
            // `BoardEnter` (`SRC/ELEMENTS.PAS:1250-1253`).
            self.state.draw_board_change();
            self.board_enter();
            PlayerMove::Moved
        } else {
            self.change_board(old_board);
            if from_passage {
                // The passage touch zeroed the delta; reverting does not unpause
                // (`BoardPassageTeleport` already set `GamePaused`).
                PlayerMove::Moved
            } else {
                PlayerMove::Blocked
            }
        }
    }

    /// Handles `BoardPassageTeleport`: switch boards and land on the last
    /// passage tile with the same color.
    pub(super) fn teleport_passage(&mut self, passage: PassageTransition) -> PlayerMove {
        if !self.change_board(passage.board_id) {
            return PlayerMove::Blocked;
        }
        if self.state.board.stats.is_empty() {
            return PlayerMove::Blocked;
        }

        let mut destination = None;
        for x in 1..=BOARD_WIDTH as i16 {
            for y in 1..=BOARD_HEIGHT as i16 {
                if let Some(tile) = self.state.tile(x, y)
                    && tile.element == E_PASSAGE
                    && tile.color == passage.color
                {
                    destination = Some((x, y));
                }
            }
        }

        // `BoardPassageTeleport` clears the tile at the loaded board's stat 0
        // position (element and color), then moves stat 0 to the matching
        // passage without changing that tile or stat 0's `Under`
        // (`SRC/GAME.PAS:1341-1346`). The passage tile stays until the next
        // paused unpause move writes `E_PLAYER` there (`1548-1556`).
        let (old_x, old_y) = self.state.player_position();
        if let Some((row, column)) = self.state.tile_index(old_x, old_y) {
            self.state.board.tiles[row][column] = Tile {
                element: E_EMPTY,
                color: 0,
            };
        }

        if let Some((new_x, new_y)) = destination {
            self.state.board.stats[0].x = new_x as u8;
            self.state.board.stats[0].y = new_y as u8;
            if let Some(object) = self.objects.get_mut(0) {
                object.x = new_x;
                object.y = new_y;
            }
        }

        // BoardPassageTeleport cue (SRC/GAME.PAS:1349).
        self.state.queue_sound(4, SOUND_BOARD_CHANGE);
        // `BoardPassageTeleport` calls `TransitionDrawBoardChange` before
        // `BoardEnter` (`SRC/GAME.PAS:1350-1351`).
        self.state.draw_board_change();
        self.board_enter();
        // `BoardPassageTeleport` sets `GamePaused := true` (`SRC/GAME.PAS:1348`);
        // the TUI consumes this one-shot signal after the move.
        self.state.passage_paused = true;
        PlayerMove::Moved
    }

    pub(super) fn board_enter(&mut self) {
        let (x, y) = self.state.player_position();
        self.state.board.info.start_player_x = x as u8;
        self.state.board.info.start_player_y = y as u8;
        self.state.info.board_time_sec = 0;
        // `BoardEnter` calls `GameUpdateSidebar` (`SRC/GAME.PAS:1318`), which
        // rewrites the health row from live state and clamps negative health to
        // zero. The recorded write replaces a stale `#ENDGAME` value.
        self.state.clamp_health();
        // `BoardEnter` shows the dark-room hint before `GameUpdateSidebar`
        // (`SRC/GAME.PAS:1312-1318`), so the snapshot sees the message-timer
        // stat that the hint adds.
        self.show_dark_entry_hint();
        // `BoardEnter` refreshes the sidebar (`SRC/GAME.PAS:1318`).
        self.state.record_sidebar();
    }

    /// Mirrors the `BoardEnter` dark-room hint (`GAME.PAS:1312-1315`). The hint
    /// is shown once per game; the initial board uses this without resetting
    /// the saved start position.
    pub(super) fn show_dark_entry_hint(&mut self) {
        if self.state.board.info.is_dark && self.state.message_hint_torch_not_shown {
            self.state.message_hint_torch_not_shown = false;
            self.state
                .display_message(200, "Room is dark - you need to light a torch!");
            self.apply_stat_shifts();
        }
    }

    /// Mirrors `BoardChange`/`BoardOpen`: save the current board and load another.
    pub(super) fn change_board(&mut self, board_id: i16) -> bool {
        // Flush any stat removals queued by the current touch before the board
        // is serialized and the runtime objects are replaced.
        self.apply_stat_shifts();
        let current = self.state.info.current_board;
        let target = if board_id < 0 || board_id as usize >= self.boards.len() {
            current
        } else {
            board_id
        };

        self.sync_stats();
        sync_runtime_programs(&mut self.state.board, &self.objects);
        self.state.moved_stats.clear();
        self.state.stat_shifts.clear();
        if let Some(slot) = self.boards.get_mut(current as usize) {
            // `BoardChange` restores the player tile before `BoardClose`
            // (`GAME.PAS:270-276`), so a damaged/energized player color does not
            // persist in the saved board.
            let mut saved = self.state.board.clone();
            set_stat_zero_tile(&mut saved, E_PLAYER, element_def(E_PLAYER).color);
            *slot = saved;
        }

        let Some(board) = self.boards.get(target as usize).cloned() else {
            return false;
        };
        if self
            .board_errors
            .get(target as usize)
            .and_then(Option::as_ref)
            .is_some()
        {
            // `BoardOpen` would read the corrupt record; the port refuses
            // safely instead of crashing. The board's raw bytes stay in
            // `board_raw` for a later save.
            return false;
        }

        self.state.board = board;
        self.state.info.current_board = target;
        self.state.message_line_p2 = None;
        self.objects = load_objects(&self.state.board);
        true
    }
}

/// Replaces the tile under stat 0 with `element`/`color`, guarding against an
/// out-of-range stat position. Used by the monitor screen (`GAME.PAS:1500-1502`).
pub(super) fn set_stat_zero_tile(board: &mut Board, element: u8, color: u8) {
    let Some(stat) = board.stats.first() else {
        return;
    };
    if stat.x == 0 || stat.y == 0 {
        return;
    }
    let row = (stat.y - 1) as usize;
    let column = (stat.x - 1) as usize;
    if row < BOARD_HEIGHT && column < BOARD_WIDTH {
        board.tiles[row][column] = Tile { element, color };
    }
}
