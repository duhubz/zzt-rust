//! Player movement, shooting, torch activation, debug commands, and player clones.

use crate::debug::DebugInput;
use crate::oop::StatId;

use super::state::{
    PlayerHelpFile, PlayerKeyRequest, PlayerMove, TORCH_DURATION, TickInput, TouchOutcome,
    WindowOrigin,
};
use super::{E_BOARD_EDGE, E_BULLET, E_EMPTY, E_PLAYER, Engine, element_def, is_walkable};

impl Engine {
    /// Moves the player by one tile if the target is reachable.
    pub fn move_player(&mut self, delta_x: i16, delta_y: i16) -> PlayerMove {
        self.state.move_cancelled = false;
        // `ElementPlayerTick`'s color/glyph and health-zero checks run before
        // movement (`SRC/ELEMENTS.PAS:1322-1350`). When the play loop already
        // ran Stage A via `begin_stat_zero_stage_a`, live state was already
        // processed; keep the fallback snapshots only for standalone
        // `move_player` + `tick` callers.
        if !self.state.stat_zero_stage_a_done {
            if self.state.pre_cycle_energizer_ticks.is_none() {
                self.state.pre_cycle_energizer_ticks = Some(self.state.info.energizer_ticks);
            }
            if self.state.pre_cycle_health.is_none() {
                self.state.pre_cycle_health = Some(self.state.info.health);
            }
        }
        if delta_x == 0 && delta_y == 0 {
            return PlayerMove::Blocked;
        }
        if delta_x.abs() > 1 || delta_y.abs() > 1 || (delta_x != 0 && delta_y != 0) {
            return PlayerMove::Blocked;
        }
        // `ElementPlayerTick` zeroes the delta at zero health
        // (`SRC/ELEMENTS.PAS:1340-1343`), whereas the paused branch has no
        // health check so a zero-health `.SAV` restore can unpause via a
        // walkable move (`SRC/GAME.PAS:1539-1567`).
        if self.state.info.health <= 0 && !self.state.paused {
            return PlayerMove::Blocked;
        }

        let Some(player_stat) = self.state.board.stats.first() else {
            return PlayerMove::Blocked;
        };
        let (x, y) = (player_stat.x as i16, player_stat.y as i16);

        let target_x = x + delta_x;
        let target_y = y + delta_y;
        if self.state.tile_index(target_x, target_y).is_none() {
            return self.cross_board(x, y, delta_x, delta_y, 0);
        }

        if self.state.tile(target_x, target_y).map(|tile| tile.element) == Some(E_BOARD_EDGE) {
            let result = self.cross_board(x, y, delta_x, delta_y, 0);
            return if result == PlayerMove::OutOfBounds {
                PlayerMove::Blocked
            } else {
                result
            };
        }

        self.push_before_touch(target_x, target_y, delta_x, delta_y);

        self.state.reentered = false;
        let touch = self
            .state
            .touch_tile(target_x, target_y, delta_x, delta_y, 0);
        self.state.move_cancelled = touch.delta_x == 0 && touch.delta_y == 0;
        if let Some(passage) = touch.passage {
            return self.teleport_passage(passage);
        }
        self.apply_touch_effects(touch);
        // `TextWindowSelect` calls `InputUpdate` in its loop
        // (`SRC/TXTWIND.PAS:287-290`), so the movement delta is cleared when a
        // scroll/object touch opens a text window. `ElementPlayerTick` then
        // sees `InputDeltaX/Y = 0` and does not step onto the scroll
        // (`SRC/ELEMENTS.PAS:1387-1404`). DIV-161.
        if self.state.text_window.is_some() {
            self.state.cancel_tick_delta();
            if self.state.window_origin.is_none() {
                if self.state.paused {
                    self.state.window_origin = Some(WindowOrigin::PausedScrollTouch);
                } else {
                    self.state.window_origin = Some(WindowOrigin::StatZeroScrollTouch);
                    self.state.touch_window_pending = true;
                }
            }
            return PlayerMove::Blocked;
        }
        if self.state.reentered {
            self.sync_moved_objects();
            // `DamageStat(0)` teleported the player to the board start and set
            // `GamePaused` (`SRC/GAME.PAS:1192`). The same `ElementPlayerTick`
            // movement branch then tries the original delta from the start
            // position (`SRC/ELEMENTS.PAS:1391-1404`); it does not unpause. The
            // paused flow handles the next input and sets `IsSave` on a
            // successful unpause (`SRC/GAME.PAS:1544-1567`).
            if delta_x != 0 || delta_y != 0 {
                let (start_x, start_y) = self.player_position();
                let next_x = start_x + delta_x;
                let next_y = start_y + delta_y;
                if self.state.tile_index(next_x, next_y).is_some()
                    && self
                        .state
                        .tile(next_x, next_y)
                        .is_some_and(|tile| is_walkable(tile.element))
                {
                    self.state.move_stat(0, next_x, next_y);
                    self.sync_moved_objects();
                    return PlayerMove::Moved;
                }
            }
            return PlayerMove::Blocked;
        }
        if touch.delta_x == 0 && touch.delta_y == 0 {
            return PlayerMove::Moved;
        }

        if !self.state.is_walkable(target_x, target_y) {
            return PlayerMove::Blocked;
        }

        // `BoardPassageTeleport` leaves the destination passage tile in place
        // (`SRC/GAME.PAS:1341-1346`), so stat 0 is not on an `E_PLAYER` tile.
        // The paused unpause branch then moves the stat and writes `E_PLAYER`
        // into the new tile without touching `Under` (`SRC/GAME.PAS:1548-1556`).
        if self.state.tile(x, y).map(|tile| tile.element) == Some(E_PLAYER) {
            self.state.move_stat(0, target_x, target_y);
        } else {
            self.state.raw_move_player(target_x, target_y);
        }
        self.sync_moved_objects();
        PlayerMove::Moved
    }

    /// Post-touch walkability step (`SRC/ELEMENTS.PAS:1396-1400`,
    /// `SRC/GAME.PAS:1544-1560`): checks `Walkable` ONLY (without
    /// re-running `TouchProc`) and moves stat 0 if walkable. Used when a
    /// Shift+dir key closes a scroll-touch text window.
    pub(crate) fn post_touch_walk_player(&mut self, delta_x: i16, delta_y: i16) -> bool {
        if delta_x == 0 && delta_y == 0 {
            return false;
        }
        let Some(player_stat) = self.state.board.stats.first() else {
            return false;
        };
        let (x, y) = (player_stat.x as i16, player_stat.y as i16);
        let target_x = x + delta_x;
        let target_y = y + delta_y;
        if !self.state.is_walkable(target_x, target_y) {
            return false;
        }
        if self.state.tile(x, y).map(|tile| tile.element) == Some(E_PLAYER) {
            self.state.move_stat(0, target_x, target_y);
        } else {
            self.state.raw_move_player(target_x, target_y);
        }
        self.sync_moved_objects();
        true
    }

    pub(crate) fn take_window_origin(&mut self) -> Option<WindowOrigin> {
        self.state.window_origin.take()
    }

    pub(crate) fn set_window_close_delta(&mut self, delta_x: i16, delta_y: i16) {
        self.state.window_close_delta = Some((delta_x, delta_y));
    }

    pub(crate) fn take_window_close_delta(&mut self) -> Option<(i16, i16)> {
        self.state.window_close_delta.take()
    }

    /// Fires the player's bullet in the given direction, mirroring
    /// `ElementPlayerTick` and `BoardShoot`.
    pub fn shoot_player(&mut self, delta_x: i16, delta_y: i16) -> bool {
        let fired = self.shoot_from(0, delta_x, delta_y);
        if fired {
            // A successful shot clears `InputDeltaX/Y`
            // (`SRC/ELEMENTS.PAS:1381-1382`), including stat 0.
            self.state.cancel_tick_delta();
        }
        fired
    }

    /// Fires a bullet from `stat_id`'s position, sharing the `ElementPlayerTick`
    /// shot branch (`SRC/ELEMENTS.PAS:1351-1379`). Stat-backed `E_PLAYER`
    /// clones shoot from their own `X`/`Y`; stat 0 uses `shoot_player`.
    pub(super) fn shoot_from(&mut self, stat_id: StatId, delta_x: i16, delta_y: i16) -> bool {
        if delta_x == 0 && delta_y == 0 {
            return false;
        }
        // The reference shoot branch (`SRC/ELEMENTS.PAS:1351-1385`) has no
        // health guard: the health-zero branch clears `InputShiftPressed` and
        // the deltas but does not return, so a Space key still takes this
        // branch with the stored `PlayerDirX/Y`.

        if self.state.board.info.max_shots == 0 {
            if self.state.message_no_shooting_not_shown {
                self.state.message_no_shooting_not_shown = false;
                self.state
                    .display_message(200, "Can't shoot in this place!");
                self.apply_stat_shifts();
            }
            return false;
        }

        if self.state.info.ammo == 0 {
            if self.state.message_out_of_ammo_not_shown {
                self.state.message_out_of_ammo_not_shown = false;
                self.state.display_message(200, "You don't have any ammo!");
                self.apply_stat_shifts();
            }
            return false;
        }

        let bullet_count = self
            .state
            .board
            .stats
            .iter()
            .filter(|stat| {
                self.state.tile_element(stat.x as i16, stat.y as i16) == E_BULLET && stat.p1 == 0
            })
            .count();
        if bullet_count >= self.state.board.info.max_shots as usize {
            return false;
        }

        let (x, y) = self
            .state
            .stat_position(stat_id)
            .unwrap_or_else(|| self.player_position());
        if self.state.board_shoot(E_BULLET, x, y, delta_x, delta_y, 0) {
            self.state.info.ammo -= 1;
            // `ElementPlayerTick` refreshes the sidebar after the ammo cost
            // (`SRC/ELEMENTS.PAS:1375-1377`).
            self.state.record_sidebar();
            // ElementPlayerTick shot cue (SRC/ELEMENTS.PAS:1379).
            self.state.queue_sound(2, &[64, 1, 48, 1, 32, 1]);
            self.apply_stat_shifts();
            self.sync_moved_objects();
            true
        } else {
            false
        }
    }

    /// Uses a torch, mirroring the `T` branch of `ElementPlayerTick`
    /// (`SRC/ELEMENTS.PAS:1407-1430`). The reference `T` branch has no health
    /// guard, so a dead player stat can still light one. Returns whether a torch
    /// was lit.
    pub fn use_torch(&mut self) -> bool {
        let (x, y) = self.state.player_position();
        self.use_torch_at(x, y)
    }

    /// The `T` branch at the ticking stat's position. The reference calls
    /// `DrawPlayerSurroundings(X, Y, 0)` after setting `TorchTicks`
    /// (`SRC/ELEMENTS.PAS:1409-1415`), so a clone lights only its own rectangle.
    pub(super) fn use_torch_at(&mut self, x: i16, y: i16) -> bool {
        if self.state.info.torch_ticks > 0 {
            return false;
        }

        if self.state.info.torches > 0 {
            if self.state.board.info.is_dark {
                self.state.info.torches -= 1;
                self.state.info.torch_ticks = TORCH_DURATION;
                // `DrawPlayerSurroundings` records the lit rectangle at the
                // ticking stat's position (`SRC/ELEMENTS.PAS:1415`).
                self.state.draw_player_surroundings(x, y, 0);
                // The `T` branch refreshes the sidebar after spending a torch
                // (`SRC/ELEMENTS.PAS:1409-1416`).
                self.state.record_sidebar();
                true
            } else {
                if self.state.message_room_not_dark_not_shown {
                    self.state.message_room_not_dark_not_shown = false;
                    self.state
                        .display_message(200, "Don't need torch - room is not dark!");
                    self.apply_stat_shifts();
                }
                false
            }
        } else {
            if self.state.message_out_of_torches_not_shown {
                self.state.message_out_of_torches_not_shown = false;
                self.state
                    .display_message(200, "You don't have any torches!");
                self.apply_stat_shifts();
            }
            false
        }
    }

    /// `GameDebugPrompt` (`SRC/GAME.PAS:1354-1409`) for the in-game `?` key
    /// (`SRC/ELEMENTS.PAS:1453-1456`). Returns a short command name when a
    /// cheat ran; flag changes apply even when the word is not a cheat,
    /// matching the reference.
    pub fn debug_command(&mut self, input: &str) -> Option<String> {
        let parsed = DebugInput::parse(input);
        if let Some(set) = parsed.flag_change {
            if set {
                self.state.set_flag(&parsed.word);
            } else {
                self.state.clear_flag(&parsed.word);
            }
        }
        // `DebugEnabled := WorldGetFlagPosition('DEBUG') >= 0` runs after the
        // flag change, even for an empty/cancelled prompt (`SRC/GAME.PAS:1380`).
        // The refresh timing matches the reference global; unlike it, this cache
        // is per-engine and is not shared with the editor.
        self.state.debug_enabled = self.state.flag_set("DEBUG");
        let command = match parsed.word.as_str() {
            "HEALTH" => {
                // `World.Info.Health := World.Info.Health + 50` in a 16-bit
                // `integer` wraps at 32767 (`SRC/GAME.PAS:1382-1395`); the
                // sidebar clamp then turns a wrapped value into 0
                // (`SRC/GAME.PAS:1105-1106`).
                self.state.info.health = self.state.info.health.wrapping_add(50);
                Some("HEALTH")
            }
            "AMMO" => {
                self.state.info.ammo = self.state.info.ammo.wrapping_add(5);
                Some("AMMO")
            }
            "KEYS" => {
                self.state.info.keys = [true; 7];
                Some("KEYS")
            }
            "TORCHES" => {
                self.state.info.torches = self.state.info.torches.wrapping_add(3);
                Some("TORCHES")
            }
            "TIME" => {
                self.state.info.board_time_sec = self.state.info.board_time_sec.wrapping_sub(30);
                Some("TIME")
            }
            "GEMS" => {
                self.state.info.gems = self.state.info.gems.wrapping_add(5);
                Some("GEMS")
            }
            "DARK" => {
                self.state.board.info.is_dark = parsed.toggle;
                // `GameDebugPrompt` redraws the board after the toggle
                // (`SRC/GAME.PAS:1394-1396`).
                self.state.draw_board_transition();
                Some("DARK")
            }
            "ZAP" => {
                self.debug_zap();
                Some("ZAP")
            }
            _ => None,
        };
        // `GameDebugPrompt` queues the completion cue (`SRC/GAME.PAS:1405`) and
        // then clears rows 4-5 and refreshes the sidebar (`SRC/GAME.PAS:1406-1408`).
        self.state.queue_sound(10, &[39, 4]);
        self.state.record_sidebar_clear_line(4);
        self.state.record_sidebar_clear_line(5);
        self.state.clamp_health();
        self.state.record_sidebar();
        command.map(|command| format!("Debug: {command}"))
    }

    /// `ZAP` damages and clears the four tiles around stat 0
    /// (`SRC/GAME.PAS:1397-1403`).
    pub(super) fn debug_zap(&mut self) {
        let (x, y) = self.player_position();
        for (tile_x, tile_y) in [(x, y - 1), (x, y + 1), (x - 1, y), (x + 1, y)] {
            if self.state.tile_index(tile_x, tile_y).is_none() {
                continue;
            }
            self.state.damage_tile(tile_x, tile_y);
            if let Some((row, column)) = self.state.tile_index(tile_x, tile_y) {
                self.state.board.tiles[row][column].element = E_EMPTY;
            }
            // `GameDebugPrompt` draws the zapped cell after clearing it
            // (`SRC/GAME.PAS:1397-1401`).
            self.state.draw_board_tile(tile_x, tile_y);
        }
        self.apply_stat_shifts();
    }

    /// The reference `DebugEnabled` global (`SRC/ZZT.PAS:167`). It starts
    /// false and is refreshed by `GameDebugPrompt` (`SRC/GAME.PAS:1380`); a
    /// world's `DEBUG` flag alone does not enable it. The title menu keeps the
    /// live game on `P` when this is true (`SRC/GAME.PAS:1636-1645`).
    pub fn debug_enabled(&self) -> bool {
        self.state.debug_enabled
    }

    /// Preserves the reference process-global `DebugEnabled` across a menu
    /// world/saved-game load (`SRC/ZZT.PAS:167`, `SRC/GAME.PAS:1380`).
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn set_debug_enabled(&mut self, enabled: bool) {
        self.state.debug_enabled = enabled;
    }

    /// Runs the `ElementPushableTouch` push before a player touch
    /// (`SRC/ELEMENTS.PAS:1118-1122`, `1843-1857`). An active bomb uses
    /// `ElementBombTouch` and does not queue a push cue.
    pub(super) fn push_before_touch(&mut self, x: i16, y: i16, delta_x: i16, delta_y: i16) {
        if self.state.push_player_touch(x, y, delta_x, delta_y) {
            self.sync_moved_objects();
        }
    }

    /// Applies the non-passage touch effects shared by stat 0 movement, clone
    /// ticks, and board-edge entry (`Element*Touch` procs). The caller handles
    /// passage/transporter/board-edge transitions and the actual step.
    pub(super) fn apply_touch_effects(&mut self, touch: TouchOutcome) {
        if let Some(scroll_stat) = touch.scroll {
            self.run_scroll(scroll_stat);
        }
        if let Some(object_stat) = touch.object_touch {
            self.send_object_touch(object_stat);
        }
        if touch.statless_object_touch {
            self.send_statless_object_touch();
        }
        if touch.energize {
            self.send_world_label("ALL:ENERGIZE");
        }
        self.apply_stat_shifts();
    }

    /// Runs `ElementPlayerTick` for a stat-backed `E_PLAYER` clone
    /// (`SRC/ELEMENTS.PAS:1315-1496`). The tile-local branches run first, then
    /// the key `case` (`1407-1456`), the shared end-of-tick
    /// `TorchTicks`/`EnergizerTicks` countdowns (`1459-1479`), and the
    /// time-limit block (`1481-1493`) run for every player stat. The reference
    /// does not return after the health-zero, shoot, or movement branches, so
    /// the wrapper runs the remaining blocks on every path. Stat 0 keeps its TUI
    /// path; see ADR 0036 and DIV-096.
    pub(super) fn tick_player_clone(&mut self, stat_id: StatId, input: &mut TickInput) {
        let Some((x, y)) = self.state.stat_position(stat_id) else {
            return;
        };
        if self.state.tile_element(x, y) != E_PLAYER {
            return;
        }

        self.tick_player_clone_body(stat_id, x, y, input);

        // Re-read `Board.Stats[stat_id].x/y` through the `with Board.Stats[statId]`
        // alias (`SRC/ELEMENTS.PAS:1318, 1391-1479`): if the clone's
        // movement touch removed a lower-index stat, key/torch/energizer use
        // the shifted stat's coordinates.
        let (alias_x, alias_y) = self.state.stat_position(stat_id).unwrap_or((x, y));

        // The key `case` runs after the movement branch and before the
        // end-of-tick countdowns for every player stat (`SRC/ELEMENTS.PAS:1407-1456`,
        // `1459-1479`).
        self.tick_player_key(alias_x, alias_y, input);

        // The reference runs the countdowns at the end of every
        // `ElementPlayerTick` call, so N player stats drain the shared counters
        // N times per cycle (`SRC/ELEMENTS.PAS:1459-1479`). The torch expiry
        // redraws the rectangle around the ticking stat's `X`/`Y`
        // (`1461-1464`), which is the clone's own rectangle here (DIV-174).
        self.state.tick_torch_at(alias_x, alias_y);
        self.state.tick_energizer_at(alias_x, alias_y);

        // The reference time block is the last block of every
        // `ElementPlayerTick` (`SRC/ELEMENTS.PAS:1481-1493`). Stat 0 consumed
        // this cycle's elapsed hundredths in `tick_with_board_time`; a later
        // player stat re-checks the same timestamp, so it advances the clock by
        // zero and fires at most once per hundredth (`SRC/SOUNDS.PAS:156-182`).
        self.advance_board_time(0);
    }

    /// Runs the `ElementPlayerTick` key `case` for a stat-backed `E_PLAYER`
    /// clone (`SRC/ELEMENTS.PAS:1407-1456`). The reference runs it after the
    /// movement branch for every player stat. Flow-level actions become
    /// one-shot [`PlayerKeyRequest`]s because the engine cannot block on a
    /// modal; the shared key is rewritten exactly as the reference does so later
    /// player stats see the same value (`B`→Space, `?`→`#0`, modal branches→
    /// `#0`, `reference_key_after_player_case`).
    pub(super) fn tick_player_key(&mut self, x: i16, y: i16, input: &mut TickInput) {
        let Some(key) = input.key else {
            return;
        };
        match key {
            b'T' => {
                // `T` torch branch (`SRC/ELEMENTS.PAS:1407-1430`). It has no
                // health guard, so a dead player stat can still light one. The
                // rectangle is drawn at this ticking stat's position.
                self.use_torch_at(x, y);
            }
            27 | b'Q' => {
                // `GamePromptEndPlay` (`1431-1433`, `1302-1313`) clears the
                // key at the end, so a later player stat does not prompt again.
                self.state
                    .player_key_requests
                    .push(PlayerKeyRequest::EndPlay);
                input.key = None;
            }
            b'S' => {
                // `GameWorldSave` (`1434-1436`): the port opens its one-shot
                // save prompt after the cycle.
                self.state.player_key_requests.push(PlayerKeyRequest::Save);
                input.key = None;
            }
            b'P' => {
                // `GamePaused := true` only while healthy (`1437-1440`). The
                // key stays set; later player stats repeat the idempotent pause,
                // and `GamePlayLoop` stops before the next stat.
                if self.state.info.health > 0 {
                    self.state.paused = true;
                    self.state.player_key_requests.push(PlayerKeyRequest::Pause);
                }
            }
            b'B' => {
                // Toggle `SoundEnabled` and clear the queue inline
                // (`SRC/ELEMENTS.PAS:1441-1446`) so earlier cues queued
                // in the same cycle are dropped immediately.
                // `InputKeyPressed := ' '` (`1445`) makes the next player stat
                // in the cycle take the shoot branch.
                self.state.sound_enabled = !self.state.sound_enabled;
                self.state.sounds.clear();
                self.state
                    .player_key_requests
                    .push(PlayerKeyRequest::ToggleSound);
                input.key = Some(b' ');
            }
            b'H' => {
                self.state
                    .player_key_requests
                    .push(PlayerKeyRequest::Help(PlayerHelpFile::Game));
                input.key = None;
            }
            b'F' => {
                self.state
                    .player_key_requests
                    .push(PlayerKeyRequest::Help(PlayerHelpFile::Order));
                input.key = None;
            }
            b'?' => {
                // `GameDebugPrompt` then `InputKeyPressed := #0`
                // (`1453-1456`).
                self.state
                    .player_key_requests
                    .push(PlayerKeyRequest::DebugPrompt);
                input.key = None;
            }
            _ => {}
        }
    }

    pub(super) fn tick_player_clone_body(
        &mut self,
        stat_id: StatId,
        x: i16,
        y: i16,
        input: &mut TickInput,
    ) {
        // Energizer color and the global glyph toggle (`SRC/ELEMENTS.PAS:1322-1338`).
        // The reference flips `ElementDefs[E_PLAYER].Character` once for every
        // player stat tick, so N clones flip it N times per cycle.
        if self.state.info.energizer_ticks > 0 {
            self.state.player_character = if self.state.player_character == 2 {
                1
            } else {
                2
            };
            let tick = self.state.tick;
            let color = if tick.rem_euclid(2) != 0 {
                0x0F
            } else {
                (((tick.rem_euclid(7)) + 1) * 16 + 0x0F) as u8
            };
            if let Some((row, column)) = self.state.tile_index(x, y) {
                self.state.board.tiles[row][column].color = color;
            }
            // `ElementPlayerTick` draws the ticking stat's cell in the
            // energized branch (`SRC/ELEMENTS.PAS:1322-1333`).
            self.state.draw_board_tile(x, y);
        } else if let Some((row, column)) = self.state.tile_index(x, y)
            && (self.state.board.tiles[row][column].color != element_def(E_PLAYER).color
                || self.state.player_character != 2)
        {
            self.state.player_character = 2;
            self.state.board.tiles[row][column].color = element_def(E_PLAYER).color;
            // The reference redraws only when the color or glyph changed
            // (`SRC/ELEMENTS.PAS:1334-1338`).
            self.state.draw_board_tile(x, y);
        }

        if self.state.info.health <= 0 {
            // `ElementPlayerTick` health-zero branch (`SRC/ELEMENTS.PAS:1340-1347`).
            input.delta_x = 0;
            input.delta_y = 0;
            input.shoot = false;
            if self.state.stat_at(0, 0).is_none() {
                self.state
                    .display_message(32000, " Game over  -  Press ESCAPE");
            }
            self.state.tick_time_duration = 0;
            // Every `E_PLAYER` stat runs `ElementPlayerTick`, so a clone that
            // ticks after a death sets the global before the remaining stats
            // (`SRC/ELEMENTS.PAS:1349`, `SRC/SOUNDS.PAS:62`, DIV-036).
            self.state.sound_block_queueing = true;
            // The reference does not return here: the same tick still runs the
            // shoot branch (a Space key uses the stored `PlayerDirX/Y`), the key
            // `case`, and the countdown/time blocks (`1340-1493`). The cleared
            // deltas skip the movement branch.
        }

        if input.shoot || input.key == Some(b' ') {
            // Shift+arrow updates `PlayerDirX/Y` before the shot; Space uses
            // the stored direction (`SRC/ELEMENTS.PAS:1351-1355`). The `B`
            // key rewrite sets `InputKeyPressed := ' '`, so a later player stat
            // in the cycle takes this branch. A successful shot clears
            // `InputDeltaX/Y` (`1381-1382`). `PlayerDirX/Y` is the shared
            // process global (`SRC/GAMEVARS.PAS:151`), so a clone writes it
            // back for the later player stats in the cycle.
            if input.delta_x != 0 || input.delta_y != 0 {
                input.direction_x = input.delta_x;
                input.direction_y = input.delta_y;
            }
            self.state.player_dir_x = input.direction_x;
            self.state.player_dir_y = input.direction_y;
            if (input.direction_x != 0 || input.direction_y != 0)
                && self.shoot_from(stat_id, input.direction_x, input.direction_y)
            {
                input.delta_x = 0;
                input.delta_y = 0;
            }
        } else if input.delta_x != 0 || input.delta_y != 0 {
            // The movement branch writes `PlayerDirX/Y` before the touch
            // (`SRC/ELEMENTS.PAS:1388-1389`), even when the move is blocked or
            // the touch cancels it.
            input.direction_x = input.delta_x;
            input.direction_y = input.delta_y;
            self.state.player_dir_x = input.delta_x;
            self.state.player_dir_y = input.delta_y;

            // Do not let a previous clone's cancellation flag leak into this step.
            self.state.move_cancelled = false;
            let target_x = x + input.delta_x;
            let target_y = y + input.delta_y;
            if self.state.tile_index(target_x, target_y).is_none() {
                // The reference board includes the border row/column
                // (`Tiles[0..61][0..26]`, `SRC/GAMEVARS.PAS:132`), so a clone at the
                // outer edge crosses like stat 0. Truly out-of-grid coordinates are
                // not reachable through the border.
                let (player_x, player_y) = self.state.player_position();
                // `ElementPlayerTick` passes source stat 0 for every `E_PLAYER`
                // tick, including clones (`SRC/ELEMENTS.PAS:1391-1392`).
                let _ = self.cross_board(player_x, player_y, input.delta_x, input.delta_y, 0);
                if self.state.move_cancelled_by_touch() {
                    input.delta_x = 0;
                    input.delta_y = 0;
                } else {
                    // The touch left the delta intact: `Sound(110)` plays
                    // before the walkability check (`1393-1403`).
                    self.state.request_movement_blip();
                }
                return;
            }

            if self.state.tile_element(target_x, target_y) == E_BOARD_EDGE {
                // `ElementBoardEdgeTouch` uses stat 0's position for the entry
                // coordinate, not the touching stat's (`SRC/ELEMENTS.PAS:1211-1218`).
                let (player_x, player_y) = self.state.player_position();
                let _ = self.cross_board(player_x, player_y, input.delta_x, input.delta_y, 0);
                if self.state.move_cancelled_by_touch() {
                    input.delta_x = 0;
                    input.delta_y = 0;
                } else {
                    self.state.request_movement_blip();
                }
                return;
            }

            self.push_before_touch(target_x, target_y, input.delta_x, input.delta_y);

            // `ElementPlayerTick` passes source stat 0 for every `E_PLAYER` tick
            // (`SRC/ELEMENTS.PAS:1391-1392`), so a clone touching a damaging
            // monster damages the real player.
            let touch = self
                .state
                .touch_tile(target_x, target_y, input.delta_x, input.delta_y, 0);
            if let Some(passage) = touch.passage {
                self.teleport_passage(passage);
                input.delta_x = 0;
                input.delta_y = 0;
                return;
            }
            self.apply_touch_effects(touch);
            // A damaging touch can re-enter stat 0; sync the teleport before the
            // clone's own black-hole step.
            self.sync_moved_objects();
            if touch.delta_x == 0 && touch.delta_y == 0 {
                input.delta_x = 0;
                input.delta_y = 0;
                return;
            }
            // The touch left the delta intact: `Sound(110)` plays before the
            // walkability check, so a blocked move still clicks
            // (`SRC/ELEMENTS.PAS:1393-1403`).
            self.state.request_movement_blip();
            // Re-read `Board.Stats[stat_id].x/y` through the `with Board.Stats[statId]`
            // alias (`SRC/ELEMENTS.PAS:1391-1404`) in case the touch
            // destroyed a lower-index stat and shifted the array.
            let (alias_x, alias_y) = self.state.stat_position(stat_id).unwrap_or((x, y));
            let post_target_x = alias_x + input.delta_x;
            let post_target_y = alias_y + input.delta_y;
            if !self.state.is_walkable(post_target_x, post_target_y) {
                return;
            }

            // The observable "black hole": `MoveStat(0, ...)` moves the real player
            // relative to the clone (`SRC/ELEMENTS.PAS:1390-1396`). The reference
            // still performs this step when a clone's touch re-enters stat 0; the
            // pause signal is consumed by the TUI after the tick.
            self.state.move_stat(0, post_target_x, post_target_y);
            self.sync_moved_objects();
        }
    }
}
