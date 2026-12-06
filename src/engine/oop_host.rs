//! ZZT-OOP host bridge, object/scroll execution, and text-window continuations.

use std::collections::HashMap;

use crate::cp437::{decode_raw, encode_cp437};
use crate::oop::{
    Interpreter, Item, Object, OopError, OopHost, RunOutcome, ShotKind, StatId, Tile as OopTile,
};
use crate::world::{BOARD_HEIGHT, BOARD_WIDTH, Board, Stat};

use super::Engine;
use super::state::{EngineError, EngineState};
use super::{
    E_BULLET, E_OBJECT, E_SCROLL, E_STAR, TEXT_WINDOW_LINE_CHARS, TextWindow, color_for_tile_match,
};

pub(super) struct EngineHost<'a> {
    pub(super) state: &'a mut EngineState,
}

impl OopHost for EngineHost<'_> {
    fn board_size(&self) -> (i16, i16) {
        (BOARD_WIDTH as i16, BOARD_HEIGHT as i16)
    }
    fn player_position(&self) -> (i16, i16) {
        self.state.player_position()
    }

    fn energized(&self) -> bool {
        self.state.info.energizer_ticks > 0
    }

    fn random(&mut self, max: i16) -> i16 {
        self.state.rng.next(max)
    }

    fn is_walkable(&self, x: i16, y: i16) -> bool {
        self.state.is_walkable(x, y)
    }

    fn push(&mut self, x: i16, y: i16, delta_x: i16, delta_y: i16) {
        self.state.push(x, y, delta_x, delta_y);
    }

    fn tile_at(&self, x: i16, y: i16) -> OopTile {
        self.state
            .tile(x, y)
            .map(|tile| OopTile::new(tile.element, tile.color))
            .unwrap_or_default()
    }

    fn tile_matches(&self, found: OopTile, target: OopTile) -> bool {
        // `FindTileOnBoard` compares `GetColorForTileMatch` (`SRC/OOP.PAS:387-405`).
        found.element == target.element
            && (target.color == 0
                || color_for_tile_match(found.element, found.color) == target.color)
    }

    fn shoot(
        &mut self,
        _stat: StatId,
        x: i16,
        y: i16,
        delta_x: i16,
        delta_y: i16,
        kind: ShotKind,
    ) -> bool {
        let element = match kind {
            ShotKind::Bullet => E_BULLET,
            ShotKind::Star => E_STAR,
        };
        let fired = self.state.board_shoot(element, x, y, delta_x, delta_y, 1);
        if fired && matches!(kind, ShotKind::Bullet) {
            // OOP #SHOOT (SRC/OOP.PAS:645-649).
            self.state.queue_sound(2, &[48, 1, 38, 1]);
        }
        fired
    }

    fn place_tile(&mut self, x: i16, y: i16, tile: OopTile) {
        self.state.place_tile(x, y, tile);
    }

    fn change_tiles(&mut self, from: OopTile, to: OopTile) {
        self.state.change_tiles(from, to);
    }

    fn give(&mut self, item: Item, amount: i16) -> bool {
        self.state.give(item, amount)
    }

    fn take(&mut self, item: Item, amount: i16) -> bool {
        self.state.take(item, amount)
    }

    fn update_sidebar(&mut self) {
        // `GameUpdateSidebar` rewrites the health row from live state and
        // clamps a negative health to zero (`SRC/GAME.PAS:1091-1134`,
        // `1105-1106`), so a zero/invalid `#GIVE`/`#TAKE` after `#ENDGAME`
        // replaces the stale pre-death value (`SRC/OOP.PAS:691`).
        self.state.clamp_health();
        // `#GIVE`/`#TAKE` calls `GameUpdateSidebar` (`SRC/OOP.PAS:691`).
        self.state.record_sidebar();
    }

    fn play(&mut self, sound: &str) {
        self.state.queue_play(sound);
    }

    fn show_text(&mut self, stat: StatId, title: Option<&str>, lines: &[String]) {
        let element = self
            .state
            .board
            .stats
            .get(stat)
            .and_then(|s| self.state.tile(s.x as i16, s.y as i16))
            .map(|tile| tile.element);
        let default_title =
            if self.state.scroll_text_source == Some(stat) || element == Some(E_SCROLL) {
                "Scroll"
            } else {
                "Interaction"
            };
        // The interpreter keeps raw OOP bytes; `TextWindowDrawLine` draws them
        // as CP437 (`SRC/OOP.PAS:831-841`, `SRC/TXTWIND.PAS:147-199`). An `@`
        // line that is present but empty becomes the literal `Interaction`
        // (`SRC/OOP.PAS:834-839`); only a program without an `@` line keeps the
        // caller's default.
        let title = match title.map(decode_raw) {
            Some(title) if !title.is_empty() => title,
            Some(_) => "Interaction".to_string(),
            None => default_title.to_string(),
        };
        let lines: Vec<String> = lines.iter().map(|line| decode_raw(line)).collect();
        self.state.text_window = Some(TextWindow::new(title, &lines, stat));
    }

    fn defer_stat_replacement(&mut self, stat: StatId, tile: OopTile) {
        self.state.pending_replacement = Some((stat, tile));
    }

    fn text_window_open(&self) -> bool {
        self.state.text_window.is_some()
    }

    fn defer_object_step(&mut self, stat: StatId) {
        self.state.pending_object_step = Some(stat);
    }

    fn message(&mut self, text: &str) {
        // A single OOP text line becomes `DisplayMessage(200, line)`
        // (`SRC/OOP.PAS:851`). The reference appends it to a `TTextWindowLine`
        // (`string[50]`) first, so a one-line message is cut to 50 bytes
        // (`SRC/TXTWIND.PAS:35`, `SRC/OOP.PAS:820-851`). Keep raw CP437
        // bytes verbatim so bytes like `0xFF` round-trip losslessly.
        let raw: Vec<u8> = text
            .chars()
            .take(TEXT_WINDOW_LINE_CHARS)
            .map(|ch| {
                let code = ch as u32;
                if code <= 0xFF {
                    code as u8
                } else {
                    encode_cp437(&ch.to_string())
                        .into_iter()
                        .next()
                        .unwrap_or(b'?')
                }
            })
            .collect();
        self.state.display_message_raw(200, &raw);
    }

    fn oop_error(&mut self, message: &str) {
        // `OopError` displays `ERR: <message>` and queues priority 5
        // `#80#10` (`SRC/OOP.PAS:40-47`). Preserve raw CP437 bytes.
        let mut raw = b"ERR: ".to_vec();
        for ch in message.chars() {
            let code = ch as u32;
            if code <= 0xFF {
                raw.push(code as u8);
            } else {
                raw.extend(encode_cp437(&ch.to_string()));
            }
        }
        self.state.display_message_raw(200, &raw);
        self.state.queue_sound(5, &[80, 10]);
    }

    fn end_game(&mut self) {
        self.state.end_game();
    }

    fn set_flag(&mut self, flag: &str) {
        self.state.set_flag(flag);
    }

    fn clear_flag(&mut self, flag: &str) {
        self.state.clear_flag(flag);
    }

    fn flag_set(&self, flag: &str) -> bool {
        self.state.flag_set(flag)
    }

    fn object_moved(&mut self, stat: StatId, x: i16, y: i16) {
        self.state.object_moved(stat, x, y);
    }

    fn object_char_changed(&mut self, stat: StatId, ch: u8) {
        // `#CHAR` sets `P1` and redraws the stat's cell (`SRC/OOP.PAS:781-786`).
        if let Some(board_stat) = self.state.board.stats.get_mut(stat) {
            board_stat.p1 = ch;
        }
        if let Some((x, y)) = self.state.stat_position(stat) {
            self.state.draw_board_tile(x, y);
        }
    }

    fn object_replaced(&mut self, stat: StatId, tile: OopTile) {
        self.state.object_replaced(stat, tile);
    }

    fn object_removed(&mut self, stat: StatId) {
        self.state.object_removed(stat);
    }

    fn take_stat_shifts(&mut self) -> Vec<StatId> {
        std::mem::take(&mut self.state.stat_shifts)
    }

    fn stat_count(&self) -> usize {
        self.state.board.stats.len()
    }

    fn stat_object(&self, stat_id: StatId) -> Option<Object> {
        let stat = self.state.board.stats.get(stat_id)?;
        Some(object_from_stat(stat_id, stat))
    }

    fn stat_shared_from(&self, stat_id: StatId) -> Option<usize> {
        self.state
            .board
            .stats
            .get(stat_id)
            .and_then(|stat| stat.shared_from.map(usize::from))
    }
}

impl Engine {
    /// Runs `ElementScrollTouch`: execute the scroll's program as ZZT-OOP and
    /// remove the scroll stat.
    pub(super) fn run_scroll(&mut self, stat_id: StatId) {
        // ElementScrollTouch (SRC/ELEMENTS.PAS:1033).
        let position = self.state.stat_position(stat_id);
        // `ElementScrollTouch` passes `'Scroll'` as the `OopExecute` name; keep
        // it for the window title even if the program changes its own tile.
        self.state.scroll_text_source = Some(stat_id);
        self.state.queue_play_at(2, "c-c+d-d+e-e+f-f+g-g");
        // `ElementScrollTouch` sets `DataPos := 0` before `OopExecute`
        // (`SRC/ELEMENTS.PAS:1035-1036`), so a scroll always starts at its
        // first line even when a saved game stored a later position.
        if let Some(object) = self.objects.get_mut(stat_id) {
            object.position = 0;
        }
        if let Some(stat) = self.state.board.stats.get_mut(stat_id) {
            stat.data_pos = 0;
        }
        let objects = std::mem::take(&mut self.objects);
        let mut interpreter = Interpreter::with_objects(
            EngineHost {
                state: &mut self.state,
            },
            objects,
        );
        let result = interpreter.execute(stat_id);
        let last_change_tile = interpreter.last_change_tile();
        let moved_stats = std::mem::take(&mut interpreter.host_mut().state.moved_stats);
        for (moved_stat, x, y) in moved_stats {
            if let Some(object) = interpreter.object_mut(moved_stat) {
                object.x = x;
                object.y = y;
            }
        }
        self.objects = interpreter.objects().to_vec();
        drop(interpreter);
        self.apply_stat_shifts();
        // `ElementScrollTouch` removes `GetStatIdAt(x, y)` after `OopExecute`
        // (`SRC/ELEMENTS.PAS:1035-1039`), so a scroll that `#CHANGE`s its own
        // tile removes the stat it just created instead of leaving it behind.
        // If nothing is left at the original position the reference calls
        // `RemoveStat(-1)`, which is undefined; the port leaves the moved scroll
        // in place as the safety fallback (DIV-024). A blocking text window
        // keeps the scroll alive through the link continuation, so defer the
        // removal until the window closes.
        if self.state.text_window.is_some() {
            self.state.pending_scroll_removal = position;
            self.state.pending_last_change_tile = last_change_tile;
        } else {
            if let Some(target) = position
                .and_then(|(x, y)| self.state.stat_at(x, y))
                .filter(|&id| id != 0)
            {
                self.state.remove_stat_tile(target);
                self.apply_stat_shifts();
            }
            self.state.scroll_text_source = None;
        }
        self.sync_moved_objects();
        if let Err(error) = result {
            self.state
                .display_message(200, &format!("ERR: {}", error.reference_message()));
            self.apply_stat_shifts();
            // OopError sound (SRC/OOP.PAS:44).
            self.state.queue_sound(5, &[80, 10]);
        }
    }

    /// Runs `ElementObjectTouch`: send `TOUCH` to the touched object. The
    /// object executes the label on its next tick.
    pub(super) fn send_object_touch(&mut self, stat_id: StatId) {
        let objects = std::mem::take(&mut self.objects);
        let mut interpreter = Interpreter::with_objects(
            EngineHost {
                state: &mut self.state,
            },
            objects,
        );
        interpreter.send(-(stat_id as isize), "TOUCH", false);
        self.objects = interpreter.objects().to_vec();
        drop(interpreter);
        self.apply_stat_shifts();
        self.sync_stats();
    }

    /// Runs `ElementObjectTouch` for a statless object tile: the reference
    /// reads `GetStatIdAt = -1` and calls `OopSend(-(-1), 'TOUCH', false)`,
    /// i.e. `OopSend(+1, ...)`, which ignores `#LOCK` (`SRC/ELEMENTS.PAS:954-961`,
    /// `SRC/OOP.PAS:492-502`). Real worlds use this for "remote touch" wiring.
    /// Sending to stat 1 only when it exists keeps a one-stat board safe.
    pub(super) fn send_statless_object_touch(&mut self) {
        // `interpreter.send` also rejects an out-of-range stat; this keeps a
        // one-stat board from building the pass at all.
        if self.objects.len() <= 1 {
            return;
        }
        let objects = std::mem::take(&mut self.objects);
        let mut interpreter = Interpreter::with_objects(
            EngineHost {
                state: &mut self.state,
            },
            objects,
        );
        // A positive id leaves `respectSelfLock := false` (`SRC/OOP.PAS:497-502`).
        interpreter.send(1, "TOUCH", false);
        self.objects = interpreter.objects().to_vec();
        drop(interpreter);
        self.apply_stat_shifts();
        self.sync_stats();
    }

    pub(super) fn send_world_label(&mut self, label: &str) {
        let objects = std::mem::take(&mut self.objects);
        let mut interpreter = Interpreter::with_objects(
            EngineHost {
                state: &mut self.state,
            },
            objects,
        );
        interpreter.send(0, label, false);
        self.objects = interpreter.objects().to_vec();
        drop(interpreter);
        self.apply_stat_shifts();
        self.sync_stats();
    }

    pub(super) fn process_pending_sends(&mut self) {
        let sends = std::mem::take(&mut self.state.pending_sends);
        if sends.is_empty() {
            return;
        }
        let objects = std::mem::take(&mut self.objects);
        let mut interpreter = Interpreter::with_objects(
            EngineHost {
                state: &mut self.state,
            },
            objects,
        );
        for (stat_id, label) in sends {
            interpreter.send(-(stat_id as isize), &label, false);
        }
        self.objects = interpreter.objects().to_vec();
        drop(interpreter);
        self.apply_stat_shifts();
        self.sync_stats();
    }

    pub(super) fn sync_moved_objects(&mut self) {
        let moved_stats = std::mem::take(&mut self.state.moved_stats);
        for (stat_id, x, y) in moved_stats {
            if let Some(object) = self.objects.get_mut(stat_id) {
                object.x = x;
                object.y = y;
            }
        }
    }

    /// Removes the runtime objects for stats that `RemoveStat` shifted out and
    /// renumbers the survivors, keeping `objects[stat_id]` aligned with the
    /// compact `board.stats` array. New stats (for example a message timer or a
    /// cycling `#BECOME` replacement) are appended by `reconcile_objects`.
    /// Returns a copy of the runtime objects with pending `stat_shifts` applied
    /// and appended stats materialized. Used by the read-only `snapshot` path so
    /// a save taken while a shift is queued cannot write a removed stat's
    /// program into the shifted stat's record.
    pub(super) fn aligned_objects(&self) -> Vec<Object> {
        let mut objects = self.objects.clone();
        for removed in &self.state.stat_shifts {
            if *removed < objects.len() {
                objects.remove(*removed);
            }
        }
        for (index, object) in objects.iter_mut().enumerate() {
            object.id = index;
        }
        while objects.len() < self.state.board.stats.len() {
            let stat_id = objects.len();
            let stat = self.state.board.stats[stat_id].clone();
            let group = stat
                .shared_from
                .and_then(|target| objects.get(target as usize))
                .map(|object| object.program_group)
                .unwrap_or_else(Object::fresh_group);
            let mut object = object_from_stat(stat_id, &stat);
            object.program_group = group;
            objects.push(object);
        }
        objects
    }

    pub(super) fn apply_stat_shifts(&mut self) {
        let shifts = std::mem::take(&mut self.state.stat_shifts);
        for stat_id in shifts {
            if stat_id < self.objects.len() {
                self.objects.remove(stat_id);
            }
        }
        for (index, object) in self.objects.iter_mut().enumerate() {
            object.id = index;
        }
        self.reconcile_objects();
        debug_assert_eq!(self.objects.len(), self.state.board.stats.len());
    }

    /// The current OOP text window, if one is open.
    pub fn text_window(&self) -> Option<&TextWindow> {
        self.state.text_window.as_ref()
    }

    pub fn text_window_mut(&mut self) -> Option<&mut TextWindow> {
        self.state.text_window.as_mut()
    }

    pub fn text_window_move(&mut self, delta: isize) {
        if let Some(window) = self.state.text_window.as_mut() {
            window.move_selection(delta);
        }
    }

    pub fn text_window_page(&mut self, delta: isize, page_lines: usize) {
        if let Some(window) = self.state.text_window.as_mut() {
            window.page(delta, page_lines);
        }
    }

    /// Replaces the open text window with a loaded `!-file` resource
    /// (`TextWindowOpenFile`, `SRC/TXTWIND.PAS:518-598`).
    pub fn text_window_set_file(&mut self, lines: Vec<String>, loaded_filename: String) {
        if let Some(window) = self.state.text_window.as_mut() {
            window.set_file_lines(lines, loaded_filename);
        }
    }

    /// Closes the current text window (`TextWindowDrawClose` + `TextWindowFree`)
    /// and applies any pending window-blocked actions (B1/B2/B3).
    pub fn close_text_window(&mut self) {
        self.state.text_window = None;
        self.finalize_pending_window_actions();
    }

    /// Applies the actions the reference defers until `TextWindowSelect`
    /// returns: a pending `replaceStat`, the scroll removal, and the object
    /// step (`SRC/OOP.PAS:843-860`, `SRC/ELEMENTS.PAS:936-945`,
    /// `1035-1039`). A new window opened by a link continuation keeps them
    /// pending.
    pub(super) fn finalize_pending_window_actions(&mut self) {
        if self.state.text_window.is_some() {
            return;
        }
        self.apply_pending_window_actions();
    }

    /// Differential-harness hook: completes the window-blocked OOP actions while
    /// leaving the window open. The oracle's instrumented `TextWindowSelect`
    /// returns immediately and keeps the window active
    /// (`extras/differential/build/src/TXTWIND.PAS:295-309`), so the oracle's
    /// checkpoint sees the scroll removal/step before the window closes. The TUI
    /// never calls this; it uses the reference's blocking model (B1/B2/B3).
    pub fn complete_blocked_oop_pass(&mut self) {
        self.apply_pending_window_actions();
    }

    pub(super) fn apply_pending_window_actions(&mut self) {
        if let Some((stat_id, tile)) = self.state.pending_replacement.take() {
            if stat_id < self.state.board.stats.len() {
                if tile.element == 0 {
                    self.state.object_removed(stat_id);
                } else {
                    self.state.object_replaced(stat_id, tile);
                }
            }
            self.apply_stat_shifts();
            self.sync_stats();
        }
        if let Some((x, y)) = self.state.pending_scroll_removal.take() {
            if let Some(target) = self.state.stat_at(x, y).filter(|&id| id != 0) {
                self.state.remove_stat_tile(target);
                self.apply_stat_shifts();
            }
            self.state.scroll_text_source = None;
        }
        if let Some(stat_id) = self.state.pending_object_step.take() {
            self.apply_deferred_object_step(stat_id);
        }
        self.state.pending_last_change_tile = OopTile::default();
        self.sync_moved_objects();
        let pending_edges = std::mem::take(&mut self.state.pending_board_edge_entries);
        for edge in pending_edges {
            let _ = self.finish_board_edge_entry(edge.old_board, edge.entry_x, edge.entry_y, false);
        }
    }

    /// Applies a deferred `ElementObjectTick` step once the blocking window and
    /// any link continuation have finished (`SRC/ELEMENTS.PAS:936-945`).
    pub(super) fn apply_deferred_object_step(&mut self, stat_id: StatId) {
        let objects = std::mem::take(&mut self.objects);
        let mut interpreter = Interpreter::with_objects(
            EngineHost {
                state: &mut self.state,
            },
            objects,
        );
        apply_object_step(&mut interpreter, stat_id);
        let moved_stats = std::mem::take(&mut interpreter.host_mut().state.moved_stats);
        for (moved_stat, x, y) in moved_stats {
            if let Some(object) = interpreter.object_mut(moved_stat) {
                object.x = x;
                object.y = y;
            }
        }
        self.objects = interpreter.objects().to_vec();
        drop(interpreter);
        self.apply_stat_shifts();
        self.sync_moved_objects();
        self.sync_non_object_objects();
        self.sync_stats();
    }

    /// Sends a selected `!` hyperlink through `OopSend` to the window's source
    /// stat (`SRC/OOP.PAS:487-515`, `845-848`) and, when the source stat received
    /// the label, runs the `StartParsing` continuation in the same call
    /// (`SRC/OOP.PAS:847-849`). Returns whether the source stat received it.
    ///
    /// The continuation is one `OopExecute` pass starting at the position
    /// `OopSend` wrote. A pass that opens another text window stops there; the
    /// next hyperlink is a new user selection and therefore a new call, matching
    /// the reference's blocking `TextWindowSelect`. Within a pass the interpreter
    /// keeps its 32-instruction guard, which bounds `#SEND`/`#RESTART` loops.
    pub fn send_text_window_link(&mut self, label: &str) -> bool {
        let Some(window) = self.state.text_window.take() else {
            return false;
        };
        if label.is_empty() {
            self.finalize_pending_window_actions();
            return false;
        }
        let source_stat = window.source_stat;
        let objects = std::mem::take(&mut self.objects);
        let mut interpreter = Interpreter::with_objects(
            EngineHost {
                state: &mut self.state,
            },
            objects,
        );
        // Positive stat ID: a self send ignores its own lock, matching
        // `OopSend(statId, Hyperlink, false)` with `hyperlinkAsSelect`.
        let received = interpreter.send(source_stat as isize, label, false);
        self.objects = interpreter.objects().to_vec();
        drop(interpreter);
        self.apply_stat_shifts();
        self.sync_stats();

        if received {
            // A successful self-link does `goto StartParsing`, which resets
            // `replaceStat := false` (`SRC/OOP.PAS:545-552`, `847-849`), so a
            // pending `#DIE`/`#BECOME` is cancelled.
            if self
                .state
                .pending_replacement
                .as_ref()
                .is_some_and(|(stat, _)| *stat == source_stat)
            {
                self.state.pending_replacement = None;
            }
            // `OopSend` wrote the source stat's position; `goto StartParsing`
            // restarts the instruction loop there with fresh local text-window,
            // stop, and instruction-count state (`SRC/OOP.PAS:545-552`,
            // `847-849`).
            self.run_link_continuation(source_stat);
        }
        // If no new window opened, apply the pending replacement/scroll removal
        // and the single post-`OopExecute` step (B1/B2/B3).
        self.finalize_pending_window_actions();
        received
    }

    /// Runs the post-send `StartParsing` pass for the source stat.
    pub(super) fn run_link_continuation(&mut self, stat_id: StatId) {
        // `ElementScrollTouch` calls `OopExecute` and removes the scroll at its
        // original `(x, y)` without ever calling `ElementObjectTick`'s step
        // (`SRC/ELEMENTS.PAS:1021-1040`). Only an object's window runs
        // `apply_object_step`.
        let is_scroll = self.state.pending_scroll_removal.is_some();
        let carried_change_tile = self.state.pending_last_change_tile;
        let objects = std::mem::take(&mut self.objects);
        let mut interpreter = Interpreter::with_objects(
            EngineHost {
                state: &mut self.state,
            },
            objects,
        );
        interpreter.set_last_change_tile(carried_change_tile);
        let result = interpreter.execute(stat_id);
        let next_change_tile = interpreter.last_change_tile();
        if !is_scroll {
            // `ElementObjectTick` applies the step once after the whole
            // `OopExecute`, including a link continuation, returns
            // (`SRC/ELEMENTS.PAS:936-945`). If this continuation opens
            // another window, the step waits for that window too.
            if interpreter.host().state.text_window.is_some() {
                interpreter.host_mut().state.pending_object_step = Some(stat_id);
            } else {
                // The first pass may already have deferred this stat's step;
                // apply it once here and clear the deferral so finalization
                // does not apply it again.
                interpreter.host_mut().state.pending_object_step = None;
                apply_object_step(&mut interpreter, stat_id);
            }
        }
        let moved_stats = std::mem::take(&mut interpreter.host_mut().state.moved_stats);
        for (moved_stat, x, y) in moved_stats {
            if let Some(object) = interpreter.object_mut(moved_stat) {
                object.x = x;
                object.y = y;
            }
        }
        self.objects = interpreter.objects().to_vec();
        drop(interpreter);
        if self.state.text_window.is_some() {
            self.state.pending_last_change_tile = next_change_tile;
        }
        self.apply_stat_shifts();
        self.sync_moved_objects();
        self.sync_non_object_objects();
        self.sync_stats();
        if let Err(error) = result {
            self.state
                .display_message(200, &format!("ERR: {}", error.reference_message()));
            self.apply_stat_shifts();
            // OopError sound (SRC/OOP.PAS:44).
            self.state.queue_sound(5, &[80, 10]);
        }
    }

    pub(super) fn tick_object(
        &mut self,
        stat_id: StatId,
    ) -> Result<Option<RunOutcome>, EngineError> {
        let objects = std::mem::take(&mut self.objects);
        let mut interpreter = Interpreter::with_objects(
            EngineHost {
                state: &mut self.state,
            },
            objects,
        );
        let result = run_object_tick(&mut interpreter, stat_id);
        let last_change_tile = interpreter.last_change_tile();
        let moved_stats = std::mem::take(&mut interpreter.host_mut().state.moved_stats);
        for (moved_stat, x, y) in moved_stats {
            if let Some(object) = interpreter.object_mut(moved_stat) {
                object.x = x;
                object.y = y;
            }
        }
        self.objects = interpreter.objects().to_vec();
        drop(interpreter);
        if self.state.text_window.is_some() {
            self.state.pending_last_change_tile = last_change_tile;
        }
        self.apply_stat_shifts();
        self.sync_moved_objects();
        match result {
            Ok(outcome) => Ok(outcome),
            Err(error) => {
                self.state
                    .display_message(200, &format!("ERR: {}", error.reference_message()));
                self.apply_stat_shifts();
                // OopError sound (SRC/OOP.PAS:44).
                self.state.queue_sound(5, &[80, 10]);
                Ok(None)
            }
        }
    }

    pub(super) fn reconcile_objects(&mut self) {
        while self.objects.len() < self.state.board.stats.len() {
            let stat_id = self.objects.len();
            let stat = self.state.board.stats[stat_id].clone();
            let group = stat
                .shared_from
                .and_then(|target| self.objects.get(target as usize))
                .map(|object| object.program_group)
                .unwrap_or_else(Object::fresh_group);
            let mut object = object_from_stat(stat_id, &stat);
            object.program_group = group;
            self.objects.push(object);
        }
    }

    pub(super) fn sync_non_object_objects(&mut self) {
        let stat_count = self.state.board.stats.len().min(self.objects.len());
        for stat_id in 0..stat_count {
            let stat = self.state.board.stats[stat_id].clone();
            let element = self
                .state
                .tile(stat.x as i16, stat.y as i16)
                .map(|tile| tile.element)
                .unwrap_or_default();
            if element == E_OBJECT {
                continue;
            }
            if let Some(object) = self.objects.get_mut(stat_id) {
                if object.oop_dirty {
                    // OOP execution mutated this non-object stat (e.g. a
                    // shifted Lion/Wardrobe stat running `#WALK`/`#CYCLE`/
                    // `#LOCK`); do not wipe its fields before
                    // `sync_stats` persists them!
                    continue;
                }
                object.x = stat.x as i16;
                object.y = stat.y as i16;
                object.step_x = stat.step_x;
                object.step_y = stat.step_y;
                object.cycle = stat.cycle;
                object.ch = stat.p1;
                object.p2 = stat.p2;
                object.locked = stat.p2 != 0;
                // A program-bearing stat's runtime position is authoritative:
                // `OopSend` writes the matched label position there
                // (`SRC/OOP.PAS:507-513`). Rewinding it from the saved
                // `DataPos` would discard a scroll SHOT send
                // (`SRC/ELEMENTS.PAS:382`).
                if stat.data.is_empty() {
                    object.position = stat.data_pos as isize;
                }
            }
        }
    }

    pub(super) fn sync_stats(&mut self) {
        let stat_count = self.state.board.stats.len().min(self.objects.len());
        for stat_id in 0..stat_count {
            let (stat_x, stat_y) = {
                let stat = &self.state.board.stats[stat_id];
                (stat.x as i16, stat.y as i16)
            };
            let element = self
                .state
                .tile(stat_x, stat_y)
                .map(|tile| tile.element)
                .unwrap_or_default();
            // `OopSend` and shifted-stat OOP execution can write fields on
            // non-object stats even when `stat.data` is empty (`SRC/OOP.PAS:507-513`,
            // `725-728`).
            let has_program = !self.state.board.stats[stat_id].data.is_empty();
            let oop_dirty = self.objects[stat_id].oop_dirty;
            if element != E_OBJECT && !has_program && !oop_dirty {
                continue;
            }
            let stat = &mut self.state.board.stats[stat_id];
            let object = &mut self.objects[stat_id];
            stat.x = u8::try_from(object.x).unwrap_or(0);
            stat.y = u8::try_from(object.y).unwrap_or(0);
            stat.step_x = object.step_x;
            stat.step_y = object.step_y;
            stat.cycle = object.cycle;
            stat.p1 = object.ch;
            // Preserve full raw `u8` `P2` (e.g. Star lifetime `100` or authored
            // object `P2 = 42`) instead of crushing to `0`/`1`.
            stat.p2 = if object.locked {
                if object.p2 != 0 { object.p2 } else { 1 }
            } else {
                0
            };
            object.p2 = stat.p2;
            stat.data_pos = i16::try_from(object.position).unwrap_or(-1);
            object.oop_dirty = false;
        }
    }
}

/// Copies live runtime program state into `board` before it is serialized.
///
/// ZZT keeps an object/scroll program in the stat's `Data` bytes and its
/// execution position in `DataPos`; `BoardClose` writes the whole stat record
/// plus those bytes (`SRC/GAME.PAS:152-213`). `#ZAP`, `#RESTORE`, `#BIND`, and
/// `#SEND` mutate that state in place (`SRC/OOP.PAS:489-513`, `517-800`).
///
/// `BoardClose` also records pointer sharing: the first stat in index order
/// writes the bytes, and every later stat whose `Data` pointer matches writes
/// a negative `DataLen` index (`SRC/GAME.PAS:192-208`). Its dedup loop scans
/// every earlier stat (`for iy := 1 to (ix - 1)`) without a `break`
/// (`SRC/GAME.PAS:192-198`), so the largest earlier sharer wins: three sharers
/// save as `[data, -1, -2]`, not `[data, -1, -1]`. The runtime `program_group`
/// reproduces that pointer identity.
///
/// The link is written only when `DataLen > 0` (`SRC/GAME.PAS:194-199`), so a
/// group member with empty data saves as `DataLen 0` and is never linked. That
/// happens when `#BIND ALL` targets an empty stat and the binder adopts the
/// empty data (`SRC/OOP.PAS:791-799`, `225-227`).
pub(super) fn sync_runtime_programs(board: &mut Board, objects: &[Object]) {
    let mut latest_sharer: HashMap<u64, usize> = HashMap::new();
    let mut ordered: Vec<&Object> = objects
        .iter()
        .filter(|object| object.alive && object.id < board.stats.len())
        .collect();
    ordered.sort_by_key(|object| object.id);
    for object in ordered {
        let data_pos = i16::try_from(object.position).unwrap_or(-1);
        let stat = &mut board.stats[object.id];
        stat.data = object.program.clone();
        stat.data_pos = data_pos;
        if object.program.is_empty() {
            // `BoardClose` skips the dedup scan for empty data, so the stat
            // keeps `DataLen 0` instead of a negative link.
            stat.shared_from = None;
            continue;
        }
        if object.id == 0 {
            // `BoardClose`'s dedup scan starts at stat 1 (`SRC/GAME.PAS:192-198`),
            // so stat 0 never becomes a shared-data target for later stats.
            // A later sharer becomes the first non-zero owner on both board
            // switch and snapshot (DIV-230).
            stat.shared_from = None;
            continue;
        }
        match latest_sharer.entry(object.program_group) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                stat.shared_from = None;
                entry.insert(object.id);
            }
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                stat.shared_from = Some(*entry.get() as u16);
                entry.insert(object.id);
            }
        }
    }
}

/// Builds runtime objects for a loaded board, assigning `program_group`s from
/// the saved negative `DataLen` links.
pub(super) fn load_objects(board: &Board) -> Vec<Object> {
    let mut groups: Vec<u64> = Vec::with_capacity(board.stats.len());
    let mut objects = Vec::with_capacity(board.stats.len());
    for (stat_id, stat) in board.stats.iter().enumerate() {
        let group = match stat.shared_from {
            Some(target) => groups
                .get(target as usize)
                .copied()
                .unwrap_or_else(Object::fresh_group),
            None => Object::fresh_group(),
        };
        groups.push(group);
        let mut object = object_from_stat(stat_id, stat);
        object.program_group = group;
        objects.push(object);
    }
    objects
}

pub(super) fn object_from_stat(stat_id: StatId, stat: &Stat) -> Object {
    // Every stat carries its `Data` bytes so a later `#BIND` can share a
    // non-object stat's data too (`SRC/OOP.PAS:791-799`); named lookups read
    // any stat's `@` name like `OopIterateStat` (`SRC/OOP.PAS:242-256`).
    let mut object = Object::new(stat_id, stat.data.clone(), stat.x as i16, stat.y as i16);
    object.x = stat.x as i16;
    object.y = stat.y as i16;
    object.step_x = stat.step_x;
    object.step_y = stat.step_y;
    object.cycle = stat.cycle;
    object.ch = stat.p1;
    object.p2 = stat.p2;
    object.locked = stat.p2 != 0;
    object.oop_dirty = false;
    object.position = stat.data_pos as isize;
    object
}

/// Drops a shared-data link that `serialize_world` would reject. Runtime stat
/// removal clears data in place, so the live board may no longer match its
/// original sharing target; the saved file then stores independent data.
pub(super) fn detach_invalid_shared_stats(board: &mut Board) {
    for index in 0..board.stats.len() {
        let Some(target) = board.stats[index].shared_from else {
            continue;
        };
        let target_index = target as usize;
        let valid = target != 0
            && target_index < index
            && target_index < board.stats.len()
            && board.stats[index].data == board.stats[target_index].data;
        if !valid {
            board.stats[index].shared_from = None;
        }
    }
}

pub(super) fn run_object_tick<H: OopHost>(
    interpreter: &mut Interpreter<H>,
    stat_id: StatId,
) -> Result<Option<RunOutcome>, OopError> {
    let should_execute = interpreter
        .object(stat_id)
        .map(|object| object.alive && object.position >= 0)
        .unwrap_or(false);

    let result = if should_execute {
        interpreter.execute(stat_id).map(Some)
    } else {
        Ok(None)
    };

    // `ElementObjectTick` applies the step after `OopExecute` returns
    // (`SRC/ELEMENTS.PAS:936-945`), even when the pass reported an error.
    // When a text window is blocking, the step waits until the window and any
    // link continuation finish (B3/B4).
    if interpreter.host().text_window_open() {
        interpreter.host_mut().defer_object_step(stat_id);
    } else {
        apply_object_step(interpreter, stat_id);
    }

    result
}

/// Applies the `StepX`/`StepY` move after an `OopExecute` pass
/// (`ElementObjectTick`, `SRC/ELEMENTS.PAS:940-945`). The continuation path
/// uses this too so a label that changes the step moves in the same call.
pub(super) fn apply_object_step<H: OopHost>(interpreter: &mut Interpreter<H>, stat_id: StatId) {
    let step = interpreter
        .object(stat_id)
        .filter(|object| object.alive)
        .map(|object| (object.x, object.y, object.step_x, object.step_y));

    if let Some((x, y, delta_x, delta_y)) = step
        && (delta_x != 0 || delta_y != 0)
    {
        let target_x = x + delta_x;
        let target_y = y + delta_y;
        if interpreter.host().is_walkable(target_x, target_y) {
            if let Some(object) = interpreter.object_mut(stat_id) {
                object.x = target_x;
                object.y = target_y;
            }
            interpreter
                .host_mut()
                .object_moved(stat_id, target_x, target_y);
        } else {
            interpreter.send(-(stat_id as isize), "THUD", false);
        }
    }
}
