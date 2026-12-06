//! Pushing, transporters, torch/energizer effects, damage, shooting, and tile touch.

use crate::oop::StatId;
use crate::world::{BOARD_HEIGHT, BOARD_WIDTH, Tile};

use super::state::EngineState;
use super::state::{
    NewStat, PassageTransition, SOUND_ENERGIZER_TOUCH, SOUND_PLAYER_DEATH, TORCH_DIST_SQR,
    TORCH_DX, TORCH_DY, TouchOutcome,
};
use super::{
    CellAppearance, E_AMMO, E_BOARD_EDGE, E_BOMB, E_BOULDER, E_BREAKABLE, E_BULLET, E_DOOR,
    E_EMPTY, E_ENERGIZER, E_FAKE, E_FOREST, E_GEM, E_INVISIBLE, E_KEY, E_NORMAL, E_OBJECT,
    E_PASSAGE, E_PLAYER, E_SCROLL, E_SLIDER_EW, E_SLIDER_NS, E_SLIME, E_STAR, E_TORCH,
    E_TRANSPORTER, E_WATER, ScreenEvent, element_def, is_damaging, is_destructible, is_pushable,
    is_walkable, score_value,
};

impl EngineState {
    /// Whether a player touch should push the tile at `(x, y)`
    /// (`ElementPushableTouch`, `SRC/ELEMENTS.PAS:1843-1857`). Sliders are
    /// always push targets; the push itself is a no-op on the wrong axis
    /// (`SRC/ELEMENTS.PAS:899-900`). An inactive bomb uses `ElementBombTouch`
    /// instead.
    pub(super) fn player_push_target(&self, x: i16, y: i16) -> bool {
        match self.tile_element(x, y) {
            E_BOULDER => true,
            E_SLIDER_NS | E_SLIDER_EW => true,
            E_BOMB => self
                .stat_at(x, y)
                .is_some_and(|stat_id| self.board.stats[stat_id].p1 != 0),
            _ => false,
        }
    }

    /// Pushes a player-touch pushable tile and queues the reference push cue.
    /// Returns whether the tile was a push target. A zero delta is a no-op in
    /// [`Self::push`] (the reference `ElementPushablePush` would recurse on the
    /// same tile forever).
    pub(super) fn push_player_touch(&mut self, x: i16, y: i16, delta_x: i16, delta_y: i16) -> bool {
        if !self.player_push_target(x, y) {
            return false;
        }
        // A zero delta is a no-op safety guard (the reference
        // `ElementPushablePush` would recurse forever); do not queue a cue for a
        // push that never happens.
        if delta_x == 0 && delta_y == 0 {
            return true;
        }
        let pushed = self.tile(x, y).map(|tile| tile.element);
        self.push(x, y, delta_x, delta_y);
        if matches!(pushed, Some(E_BOULDER | E_SLIDER_NS | E_SLIDER_EW)) {
            self.queue_sound(2, &[21, 1]);
        }
        true
    }

    /// Mirrors `ElementPushablePush`: recurse through pushable tiles, push into
    /// transporters, break destructible targets, then move the tile.
    pub(super) fn push(&mut self, x: i16, y: i16, delta_x: i16, delta_y: i16) {
        // A zero delta would make the reference `ElementPushablePush` recurse on
        // the same tile forever; skip it as a safety guard. This applies to every
        // `EngineState::push` caller, not only the duplicator player-front path.
        if delta_x == 0 && delta_y == 0 {
            return;
        }
        let Some(tile) = self.tile(x, y) else {
            return;
        };
        if !is_pushable(tile.element, delta_x, delta_y) {
            return;
        }

        let target_x = x + delta_x;
        let target_y = y + delta_y;
        let Some(target) = self.tile(target_x, target_y) else {
            return;
        };

        if target.element == E_TRANSPORTER {
            self.transporter_move(x, y, delta_x, delta_y);
        } else if target.element != E_EMPTY {
            self.push(target_x, target_y, delta_x, delta_y);
        }

        let Some(target) = self.tile(target_x, target_y) else {
            return;
        };
        if !is_walkable(target.element)
            && is_destructible(target.element)
            && target.element != E_PLAYER
        {
            self.damage_tile(target_x, target_y);
        }

        let Some(target) = self.tile(target_x, target_y) else {
            return;
        };
        if is_walkable(target.element) {
            self.element_move(x, y, target_x, target_y);
        }
    }

    /// Mirrors `ElementTransporterMove`.
    pub(super) fn transporter_move(&mut self, x: i16, y: i16, delta_x: i16, delta_y: i16) {
        let target_x = x + delta_x;
        let target_y = y + delta_y;
        let Some(transporter) = self.tile(target_x, target_y) else {
            return;
        };
        if transporter.element != E_TRANSPORTER {
            return;
        }
        let Some(stat_id) = self.stat_at(target_x, target_y) else {
            return;
        };
        if self.board.stats[stat_id].step_x != delta_x
            || self.board.stats[stat_id].step_y != delta_y
        {
            return;
        }

        let mut ix = target_x;
        let mut iy = target_y;
        let mut new_x = -1;
        let mut new_y = -1;
        let mut finish = false;
        let mut valid = true;

        while !finish {
            ix += delta_x;
            iy += delta_y;
            let Some(tile) = self.tile(ix, iy) else {
                break;
            };
            if tile.element == E_BOARD_EDGE {
                finish = true;
            } else if valid {
                valid = false;
                if !is_walkable(tile.element) {
                    self.push(ix, iy, delta_x, delta_y);
                }
                let Some(tile) = self.tile(ix, iy) else {
                    break;
                };
                if is_walkable(tile.element) {
                    finish = true;
                    new_x = ix;
                    new_y = iy;
                } else {
                    new_x = -1;
                }
            }
            if let Some(tile) = self.tile(ix, iy)
                && tile.element == E_TRANSPORTER
                && let Some(stat_id) = self.stat_at(ix, iy)
                && self.board.stats[stat_id].step_x == -delta_x
                && self.board.stats[stat_id].step_y == -delta_y
            {
                valid = true;
            }
        }

        if new_x != -1 {
            // `ElementTransporterMove` holds `with Board.Stats[transporterStat]`
            // across the search loop (`SRC/ELEMENTS.PAS:604, 639`): if a
            // search push destroyed a lower-index stat, `X - deltaX, Y - deltaY`
            // reads from the shifted stat at `stat_id`.
            let (move_x, move_y) = self.board.stats.get(stat_id).map_or((x, y), |stat| {
                (stat.x as i16 - delta_x, stat.y as i16 - delta_y)
            });
            self.element_move(move_x, move_y, new_x, new_y);
            // ElementTransporterMove (SRC/ELEMENTS.PAS:640).
            self.queue_sound(3, &[48, 1, 66, 1, 52, 1, 70, 1, 56, 1, 74, 1, 64, 1, 82, 1]);
        }
    }

    pub(super) fn element_move(&mut self, old_x: i16, old_y: i16, new_x: i16, new_y: i16) {
        if let Some(stat_id) = self.stat_at(old_x, old_y) {
            self.move_stat(stat_id, new_x, new_y);
            return;
        }
        let (Some((old_row, old_column)), Some((new_row, new_column))) =
            (self.tile_index(old_x, old_y), self.tile_index(new_x, new_y))
        else {
            return;
        };
        self.board.tiles[new_row][new_column] = self.board.tiles[old_row][old_column];
        self.board.tiles[old_row][old_column].element = E_EMPTY;
        // `ElementMove` draws the new cell and then the old cell
        // (`SRC/ELEMENTS.PAS:887-890`).
        self.draw_board_tile(new_x, new_y);
        self.draw_board_tile(old_x, old_y);
    }

    /// Mirrors the `TorchTicks` countdown in `ElementPlayerTick`
    /// (SRC/ELEMENTS.PAS:1459-1468) for the ticking stat at `(x, y)`. At expiry
    /// the reference calls `DrawPlayerSurroundings(X, Y, 0)`
    /// (`SRC/ELEMENTS.PAS:1461-1464`), so the rectangle is centred on the stat
    /// that expired the torch: stat 0's rectangle covers the lit ellipse around
    /// stat 0, while a clone's rectangle may leave stale lit cells around stat 0
    /// (DIV-174, ADR 0061).
    pub(super) fn tick_torch_at(&mut self, x: i16, y: i16) {
        if self.info.torch_ticks > 0 {
            self.info.torch_ticks -= 1;
            if self.info.torch_ticks <= 0 {
                // ElementPlayerTick torch expiry (SRC/ELEMENTS.PAS:1461-1464).
                self.draw_player_surroundings(x, y, 0);
                self.queue_sound(3, &[48, 1, 32, 1, 16, 1]);
            }
            if self.info.torch_ticks % 40 == 0 {
                // `ElementPlayerTick` refreshes the sidebar at each 40-tick
                // boundary (`SRC/ELEMENTS.PAS:1466-1467`), including expiry, so
                // a stale `#ENDGAME` health is replaced by the live value.
                self.clamp_health();
                self.record_sidebar();
            }
        }
    }

    /// `GameUpdateSidebar` clamps a negative health to zero
    /// (`SRC/GAME.PAS:1105-1106`). The reference mutates `World.Info.Health`, so
    /// OOP `#IF HEALTH` and later `#GIVE HEALTH` see zero rather than the raw
    /// overkill result.
    pub(super) fn clamp_health(&mut self) {
        if self.info.health < 0 {
            self.info.health = 0;
        }
    }

    /// Mirrors the `EnergizerTicks` countdown in `ElementPlayerTick`
    /// (SRC/ELEMENTS.PAS:1470): decrement each tick and restore the player's
    /// default color when it expires. Stat 0's tile is the real player.
    pub(super) fn tick_energizer(&mut self) {
        let (x, y) = self.player_position();
        self.tick_energizer_at(x, y);
    }

    /// The `ElementPlayerTick` energizer countdown for the stat that ticked
    /// (`SRC/ELEMENTS.PAS:1470-1479`). Expiry resets the ticking stat's own
    /// tile color (`Board.Tiles[X][Y]`, `1476-1477`), so a stat-backed player
    /// clone restores its own tile rather than stat 0's.
    pub(super) fn tick_energizer_at(&mut self, x: i16, y: i16) {
        if self.info.energizer_ticks > 0 {
            self.info.energizer_ticks -= 1;
            if self.info.energizer_ticks == 10 {
                // ElementPlayerTick energizer warning (SRC/ELEMENTS.PAS:1473-1474).
                self.queue_sound(9, &[32, 3, 26, 3, 23, 3, 22, 3, 21, 3, 19, 3, 16, 3]);
            }
            if self.info.energizer_ticks <= 0
                && let Some((row, column)) = self.tile_index(x, y)
            {
                self.board.tiles[row][column].color = element_def(E_PLAYER).color;
                // `ElementPlayerTick` draws the ticking stat's cell on energizer
                // expiry without checking `Element = E_PLAYER`
                // (`SRC/ELEMENTS.PAS:1475-1478`).
                self.draw_board_tile(x, y);
            }
        }
    }

    /// Applies the `ElementPlayerTick` energized color and global glyph
    /// branches to stat 0's tile (`SRC/ELEMENTS.PAS:1322-1338`). The reference
    /// toggles `ElementDefs[E_PLAYER].Character` once per player stat tick and
    /// uses it for every player tile; `player_character` mirrors that global.
    pub(super) fn update_player_color(&mut self) {
        let energized_ticks = self
            .pre_cycle_energizer_ticks
            .take()
            .unwrap_or(self.info.energizer_ticks);
        let (x, y) = self.player_position();
        let Some((row, column)) = self.tile_index(x, y) else {
            return;
        };
        if self.board.tiles[row][column].element != E_PLAYER {
            return;
        }
        if energized_ticks > 0 {
            self.player_character = if self.player_character == 2 { 1 } else { 2 };
            self.board.tiles[row][column].color = if self.tick.rem_euclid(2) != 0 {
                0x0F
            } else {
                (((self.tick.rem_euclid(7)) + 1) * 16 + 0x0F) as u8
            };
            // `ElementPlayerTick` draws the stat's cell in both energized
            // branches (`SRC/ELEMENTS.PAS:1322-1338`).
            self.draw_board_tile(x, y);
        } else if self.board.tiles[row][column].color != element_def(E_PLAYER).color
            || self.player_character != 2
        {
            // The reference only redraws when the color or glyph changed
            // (`SRC/ELEMENTS.PAS:1334-1338`).
            self.player_character = 2;
            self.board.tiles[row][column].color = element_def(E_PLAYER).color;
            self.draw_board_tile(x, y);
        }
    }

    /// Mirrors `DamageStat(0)` for player contact damage, including
    /// `ReenterWhenZapped`.
    pub(super) fn damage_player(&mut self) {
        if self.info.health <= 0 {
            return;
        }
        self.info.health -= 10;
        // `DamageStat(0)` calls `GameUpdateSidebar` immediately after the
        // subtraction (`SRC/GAME.PAS:1169-1172`), which clamps negative health
        // to zero (`SRC/GAME.PAS:1105-1106`) and refreshes the sidebar value.
        self.clamp_health();
        self.record_sidebar();
        self.display_message(100, "Ouch!");

        let (x, y) = self.player_position();
        if let Some((row, column)) = self.tile_index(x, y) {
            self.board.tiles[row][column].color = 0x7F;
        }
        if self.info.health > 0 {
            self.info.board_time_sec = 0;
            if self.board.info.reenter_when_zapped {
                // DamageStat re-enter cue (SRC/GAME.PAS:1180).
                self.queue_sound(4, &[32, 1, 35, 1, 39, 1, 48, 1, 16, 1]);
                if let Some((row, column)) = self.tile_index(x, y) {
                    self.board.tiles[row][column].element = E_EMPTY;
                }
                // `DamageStat` draws the vacated player cell and both
                // surroundings rectangles before the teleport pause
                // (`SRC/GAME.PAS:1183-1190`).
                self.draw_board_tile(x, y);
                let start_x = self.board.info.start_player_x as i16;
                let start_y = self.board.info.start_player_y as i16;
                // `DamageStat(0)` moves `Board.Stats[0].X/Y` to
                // `StartPlayerX/Y` without writing `E_PLAYER` into the start
                // tile (`SRC/GAME.PAS:1182-1192`).
                if self.tile_index(start_x, start_y).is_some() {
                    if let Some(player) = self.board.stats.first_mut() {
                        player.x = start_x as u8;
                        player.y = start_y as u8;
                    }
                    self.moved_stats.push((0, start_x, start_y));
                    self.reentered = true;
                }
                self.draw_player_surroundings(x, y, 0);
                self.draw_player_surroundings(start_x, start_y, 0);
            }
            // DamageStat non-lethal cue (SRC/GAME.PAS:1194).
            self.queue_sound(4, &[16, 1, 32, 1, 19, 1, 35, 1]);
        } else {
            // DamageStat death cue (SRC/GAME.PAS:1196).
            self.queue_sound(5, SOUND_PLAYER_DEATH);
        }
    }

    /// Mirrors `RemoveStat`: restore the stat's `Under` tile, adjust links,
    /// shift later stats down, and queue the runtime-object removal
    /// (`SRC/GAME.PAS:927-969`). `pub(crate)` so renderer tests can pin the
    /// compact `GetStatIdAt` lookup without going through gameplay effects.
    pub(crate) fn remove_stat_tile(&mut self, stat_id: StatId) {
        self.remove_stat(stat_id);
    }

    /// Mirrors `BoardDamageTile`.
    pub(super) fn damage_tile(&mut self, x: i16, y: i16) {
        if let Some(stat_id) = self.stat_at(x, y) {
            self.damage_stat(stat_id);
        } else {
            self.clear_tile(x, y);
            // `BoardDamageTile` draws the cleared cell (`SRC/GAME.PAS:1219-1220`).
            self.draw_board_tile(x, y);
        }
    }

    /// Mirrors `DamageStat`.
    pub(super) fn damage_stat(&mut self, attacker_stat_id: StatId) {
        if attacker_stat_id == 0 {
            self.damage_player();
            return;
        }
        // The non-player branch queues a cue based on the damaged stat's tile
        // element before `RemoveStat` (`SRC/GAME.PAS:1199-1206`).
        let element = self
            .stat_position(attacker_stat_id)
            .map(|(x, y)| self.tile_element(x, y))
            .unwrap_or_default();
        self.queue_stat_damage_sound(element);
        self.remove_stat_tile(attacker_stat_id);
    }

    /// Queues the `DamageStat` non-player cue (`SRC/GAME.PAS:1199-1206`).
    pub(super) fn queue_stat_damage_sound(&mut self, element: u8) {
        match element {
            E_BULLET => self.queue_sound(3, &[32, 1]),
            E_OBJECT => {}
            _ => self.queue_sound(3, &[64, 1, 16, 1, 80, 1, 48, 1]),
        }
    }

    /// Mirrors `BoardAttack` (`SRC/GAME.PAS:1224-1244`). `DamageStat` may
    /// remove the attacker and shift later stats, so the post-damage
    /// `Board.Stats[attackerStatId]` read names the shifted stat; when the
    /// attacker was the last stat, the reference keeps reading its stale
    /// record, which still holds the old `X`/`Y`.
    pub(super) fn board_attack(&mut self, attacker_stat_id: StatId, x: i16, y: i16) {
        let attacker_position = self.stat_position(attacker_stat_id);
        if attacker_stat_id == 0 && self.info.energizer_ticks > 0 {
            let element = self.tile(x, y).map(|tile| tile.element).unwrap_or_default();
            self.info.score = self.info.score.wrapping_add(score_value(element));
            // `BoardAttack` refreshes the sidebar after the energizer score
            // (`SRC/GAME.PAS:1226-1228`).
            self.record_sidebar();
        } else {
            self.damage_stat(attacker_stat_id);
        }

        // `BoardAttack` decrements the cursor after `DamageStat` when the
        // attacker is at or before the stat being ticked
        // (`SRC/GAME.PAS:1233-1234`).
        if attacker_stat_id > 0 && attacker_stat_id <= self.current_stat_ticked {
            self.current_stat_ticked -= 1;
        }

        let target = self.tile(x, y).map(|tile| tile.element).unwrap_or_default();
        if target == E_PLAYER && self.info.energizer_ticks > 0 {
            let attacker_pos = self
                .stat_position(attacker_stat_id)
                .or(attacker_position)
                .unwrap_or((x, y));
            let element = self
                .tile(attacker_pos.0, attacker_pos.1)
                .map(|tile| tile.element)
                .unwrap_or_default();
            self.info.score = self.info.score.wrapping_add(score_value(element));
            // `BoardAttack` refreshes the sidebar after the energizer score
            // (`SRC/GAME.PAS:1236-1239`).
            self.record_sidebar();
        } else {
            self.damage_tile(x, y);
            // BoardAttack damage cue (SRC/GAME.PAS:1241-1242).
            self.queue_sound(2, &[16, 1]);
        }
    }

    /// Mirrors `BoardShoot`.
    pub(super) fn board_shoot(
        &mut self,
        element: u8,
        tx: i16,
        ty: i16,
        delta_x: i16,
        delta_y: i16,
        source: u8,
    ) -> bool {
        let ix = tx + delta_x;
        let iy = ty + delta_y;
        let Some(tile) = self.tile(ix, iy) else {
            return false;
        };

        if is_walkable(tile.element) || tile.element == E_WATER {
            let color = element_def(element).color;
            if self
                .add_stat(
                    ix,
                    iy,
                    NewStat {
                        element,
                        color,
                        cycle: 1,
                        p1: source,
                        p2: 100,
                        p3: 0,
                        step_x: delta_x,
                        step_y: delta_y,
                    },
                )
                .is_none()
                && let Some(last) = self.board.stats.last_mut()
            {
                // `BoardShoot` writes `P1`/`StepX`/`StepY`/`P2` into
                // `Board.Stats[Board.StatCount]` even when `AddStat` refused
                // at `MAX_STAT` (`SRC/GAME.PAS:900`, `1251-1257`).
                last.p1 = source;
                last.step_x = delta_x;
                last.step_y = delta_y;
                last.p2 = 100;
            }
            true
        } else if tile.element == E_BREAKABLE
            || (is_destructible(tile.element)
                && ((tile.element == E_PLAYER) == (source == 1))
                && self.info.energizer_ticks <= 0)
        {
            self.damage_tile(ix, iy);
            // BoardShoot hit cue (SRC/GAME.PAS:1266-1267).
            self.queue_sound(2, &[16, 1]);
            true
        } else {
            false
        }
    }

    /// Applies the reference touch effect for the tile at `(x, y)`.
    pub(super) fn touch_tile(
        &mut self,
        x: i16,
        y: i16,
        delta_x: i16,
        delta_y: i16,
        source_stat: StatId,
    ) -> TouchOutcome {
        let mut outcome = TouchOutcome::unchanged(delta_x, delta_y);
        let Some(tile) = self.tile(x, y) else {
            // The reference board includes its border (`Tiles[0..61][0..26]`),
            // so an out-of-grid coordinate is the `E_BOARD_EDGE` tile
            // (`SRC/GAMEVARS.PAS:132`, `SRC/ELEMENTS.PAS:1214-1258`).
            outcome.board_edge = true;
            return outcome;
        };

        match tile.element {
            E_AMMO => {
                self.info.ammo = self.info.ammo.wrapping_add(5);
                self.clear_tile(x, y);
                // `ElementAmmoTouch` refreshes the sidebar after the ammo gain
                // (`SRC/ELEMENTS.PAS:1060-1065`).
                self.record_sidebar();
                // ElementAmmoTouch (SRC/ELEMENTS.PAS:1066).
                self.queue_sound(2, &[48, 1, 49, 1, 50, 1]);
                if self.message_ammo_not_shown {
                    self.message_ammo_not_shown = false;
                    self.display_message(200, "Ammunition - 5 shots per container.");
                }
            }
            E_GEM => {
                self.info.gems = self.info.gems.wrapping_add(1);
                self.info.health = self.info.health.wrapping_add(1);
                self.info.score = self.info.score.wrapping_add(10);
                self.clear_tile(x, y);
                // `ElementGemTouch` refreshes the sidebar after the counters
                // (`SRC/ELEMENTS.PAS:1074-1081`).
                self.record_sidebar();
                // ElementGemTouch (SRC/ELEMENTS.PAS:1082).
                self.queue_sound(2, &[64, 1, 55, 1, 52, 1, 48, 1]);
                if self.message_gem_not_shown {
                    self.message_gem_not_shown = false;
                    self.display_message(200, "Gems give you Health!");
                }
            }
            E_TORCH => {
                self.info.torches = self.info.torches.wrapping_add(1);
                self.clear_tile(x, y);
                // `ElementTorchTouch` draws the cleared cell
                // (`SRC/ELEMENTS.PAS:1169-1171`).
                self.draw_board_tile(x, y);
                // `ElementTorchTouch` refreshes the sidebar after the gain
                // (`SRC/ELEMENTS.PAS:1166-1172`).
                self.record_sidebar();
                // ElementTorchTouch (SRC/ELEMENTS.PAS:1179).
                self.queue_sound(3, &[48, 1, 57, 1, 52, 2]);
                if self.message_torch_not_shown {
                    self.message_torch_not_shown = false;
                    self.display_message(200, "Torch - used for lighting in the underground.");
                }
            }
            E_KEY => {
                let key = (tile.color % 8) as usize;
                // `Keys` is `array[1..7]` immediately after `Gems: integer`
                // (`SRC/GAMEVARS.PAS:108-111`), so `Keys[0]` aliases the high
                // byte of `Gems`. Only `ColorNames[0]` is out of bounds, so the
                // gem mechanic itself is defined (DIV-114).
                let held = if key == 0 {
                    (self.info.gems as u16 & 0xFF00) != 0
                } else {
                    (1..=7).contains(&key) && self.info.keys[key - 1]
                };
                if held {
                    // ElementKeyTouch already-held cue (SRC/ELEMENTS.PAS:1050).
                    self.queue_sound(2, &[48, 2, 32, 2]);
                    self.display_message(
                        200,
                        &format!("You already have a {} key!", color_name(key)),
                    );
                } else {
                    if key == 0 {
                        // `Keys[0] := true` writes 1 into the high byte of
                        // `Gems` (`SRC/ELEMENTS.PAS:1052`).
                        self.info.gems = (self.info.gems & 0x00FF) | 0x0100;
                    } else {
                        self.info.keys[key - 1] = true;
                    }
                    self.clear_tile(x, y);
                    // `ElementKeyTouch` refreshes the sidebar after the key
                    // gain (`SRC/ELEMENTS.PAS:1051-1054`).
                    self.record_sidebar();
                    // ElementKeyTouch new-key cue (SRC/ELEMENTS.PAS:1056).
                    self.queue_sound(
                        2,
                        &[
                            64, 1, 68, 1, 71, 1, 64, 1, 68, 1, 71, 1, 64, 1, 68, 1, 71, 1, 80, 2,
                        ],
                    );
                    self.display_message(
                        200,
                        &format!("You now have the {} key.", color_name(key)),
                    );
                }
            }
            E_DOOR => {
                let key = ((tile.color / 16) % 8) as usize;
                // `Keys[0]` aliases the high byte of `Gems`
                // (`SRC/GAMEVARS.PAS:108-111`, `SRC/ELEMENTS.PAS:1101-1107`).
                let unlocked = if key == 0 {
                    (self.info.gems as u16 & 0xFF00) != 0
                } else {
                    (1..=7).contains(&key) && self.info.keys[key - 1]
                };
                if unlocked {
                    self.clear_tile(x, y);
                    if key == 0 {
                        // `Keys[0] := false` clears the high byte of `Gems`.
                        self.info.gems &= 0x00FF;
                    } else {
                        self.info.keys[key - 1] = false;
                    }
                    // `ElementDoorTouch` draws the opened door
                    // (`SRC/ELEMENTS.PAS:1104-1105`).
                    self.draw_board_tile(x, y);
                    // `ElementDoorTouch` refreshes the sidebar after clearing
                    // the key (`SRC/ELEMENTS.PAS:1107-1108`).
                    self.record_sidebar();
                    // ElementDoorTouch open cue (SRC/ELEMENTS.PAS:1111).
                    self.queue_sound(3, &[48, 1, 55, 1, 59, 1, 48, 1, 55, 1, 59, 1, 64, 4]);
                    self.display_message(
                        200,
                        &format!("The {} door is now open.", color_name(key)),
                    );
                } else {
                    // ElementDoorTouch locked cue (SRC/ELEMENTS.PAS:1114).
                    self.queue_sound(3, &[23, 1, 16, 1]);
                    self.display_message(200, &format!("The {} door is locked!", color_name(key)));
                }
            }
            E_ENERGIZER => {
                self.clear_tile(x, y);
                self.info.energizer_ticks = 75;
                // `ElementEnergizerTouch` draws the cleared cell
                // (`SRC/ELEMENTS.PAS:712-713`).
                self.draw_board_tile(x, y);
                // `ElementEnergizerTouch` refreshes the sidebar
                // (`SRC/ELEMENTS.PAS:715-716`).
                self.record_sidebar();
                // ElementEnergizerTouch (SRC/ELEMENTS.PAS:704-710).
                self.queue_sound(9, SOUND_ENERGIZER_TOUCH);
                if self.message_energizer_not_shown {
                    self.message_energizer_not_shown = false;
                    self.display_message(200, "Energizer - You are invincible");
                }
                outcome.energize = true;
            }
            E_BOMB => {
                // `ElementBombTouch` reads `Board.Stats[GetStatIdAt(x, y)]`
                // (`SRC/ELEMENTS.PAS:582-594`). A statless bomb reads
                // `Board.Stats[-1]` (`X = 0, Y = 1, P1 = Tiles[61][15].Color`):
                // when `P1 = 0` it sets `P1 := 9` and calls `BoardDrawTile(0, 1)`
                // (off-board, so `(x, y)` is not redrawn until a later draw
                // touches it); when `P1 <> 0` it calls `ElementPushablePush(0, 1)`
                // on `E_BOARD_EDGE`, so a statless bomb is never pushable.
                match self.stat_at(x, y) {
                    Some(stat_id) if self.board.stats[stat_id].p1 == 0 => {
                        self.board.stats[stat_id].p1 = 9;
                        // `ElementBombTouch` draws the activated bomb
                        // (`SRC/ELEMENTS.PAS:586-587`).
                        self.draw_board_tile(x, y);
                        // ElementBombTouch (SRC/ELEMENTS.PAS:589).
                        self.queue_sound(4, &[48, 1, 53, 1, 64, 1, 69, 1, 80, 1]);
                        self.display_message(200, "Bomb activated!");
                    }
                    None if self.dummy_stat.p1 == 0 => {
                        self.dummy_stat.p1 = 9;
                        // `ElementBombTouch` calls `BoardDrawTile(Board.Stats[-1].X,
                        // Board.Stats[-1].Y)` = `BoardDrawTile(0, 1)`
                        // (`SRC/ELEMENTS.PAS:587`). `Board.Tiles[0][1]` is
                        // `TileBoardEdge = (1, 0)` and `VideoWriteTextCO80` takes
                        // `byte` coordinates (`SRC/VIDEO.PAS:56-68`), so
                        // `VideoWriteText(byte(0 - 1), byte(1 - 1), ...)` =
                        // `VideoWriteText(255, 0, ...)` writes cell index
                        // `0 * 80 + 255 = 255`, i.e. 0-based screen `(15, 3)`.
                        let visible = !self.board.info.is_dark
                            || (self.info.torch_ticks > 0 && {
                                let (px, py) = self.player_position();
                                let dx = i32::from(px);
                                let dy = i32::from(py - 1);
                                dx * dx + dy * dy * 2 < i32::from(TORCH_DIST_SQR)
                            });
                        let appearance = if visible {
                            CellAppearance {
                                glyph: b' ',
                                attribute: 0x00,
                                text: false,
                                text_white: false,
                            }
                        } else {
                            CellAppearance {
                                glyph: 176,
                                attribute: 0x07,
                                text: false,
                                text_white: false,
                            }
                        };
                        self.record_screen(ScreenEvent {
                            x: 15,
                            y: 3,
                            appearance,
                        });
                        // ElementBombTouch (SRC/ELEMENTS.PAS:589).
                        self.queue_sound(4, &[48, 1, 53, 1, 64, 1, 69, 1, 80, 1]);
                        self.display_message(200, "Bomb activated!");
                    }
                    _ => {}
                }
            }
            E_SCROLL => {
                outcome.scroll = self.stat_at(x, y);
            }
            E_PASSAGE => {
                // `BoardPassageTeleport` calls
                // `BoardChange(Board.Stats[GetStatIdAt(x, y)].P3)`
                // (`SRC/GAME.PAS:1331`). A statless passage reads
                // `Board.Stats[-1].P3 = 0`, i.e. board 0.
                let board_id = match self.stat_at(x, y) {
                    Some(stat_id) => self.board.stats[stat_id].p3 as i16,
                    None => self.dummy_stat.p3 as i16,
                };
                outcome.delta_x = 0;
                outcome.delta_y = 0;
                outcome.passage = Some(PassageTransition {
                    board_id,
                    color: tile.color,
                });
            }
            E_TRANSPORTER => {
                self.transporter_move(x - delta_x, y - delta_y, delta_x, delta_y);
                outcome.delta_x = 0;
                outcome.delta_y = 0;
            }
            E_OBJECT => match self.stat_at(x, y) {
                Some(stat_id) => outcome.object_touch = Some(stat_id),
                // `ElementObjectTouch` reads `GetStatIdAt = -1` and calls
                // `OopSend(-(-1), 'TOUCH', false)`, i.e. `OopSend(+1, ...)`,
                // which ignores `#LOCK` (`SRC/ELEMENTS.PAS:954-961`).
                None => outcome.statless_object_touch = true,
            },
            E_SLIME => {
                let color = tile.color;
                if let Some(stat_id) = self.stat_at(x, y) {
                    self.damage_stat(stat_id);
                }
                self.set_tile(
                    x,
                    y,
                    Tile {
                        element: E_BREAKABLE,
                        color,
                    },
                );
                // `ElementSlimeTouch` draws the breakable tile
                // (`SRC/ELEMENTS.PAS:774-776`).
                self.draw_board_tile(x, y);
                // ElementSlimeTouch (SRC/ELEMENTS.PAS:777).
                self.queue_sound(2, &[32, 1, 35, 1]);
            }
            E_WATER => {
                // ElementWaterTouch (SRC/ELEMENTS.PAS:1262).
                self.queue_sound(3, &[64, 1, 80, 1]);
                self.display_message(100, "Your way is blocked by water.");
            }
            E_FOREST => {
                self.clear_tile(x, y);
                // `ElementForestTouch` draws the cleared cell
                // (`SRC/ELEMENTS.PAS:1195-1196`).
                self.draw_board_tile(x, y);
                // ElementForestTouch (SRC/ELEMENTS.PAS:1198).
                self.queue_sound(3, &[57, 1]);
                if self.message_forest_not_shown {
                    self.message_forest_not_shown = false;
                    self.display_message(200, "A path is cleared through the forest.");
                }
            }
            E_FAKE => {
                if self.message_fake_not_shown {
                    self.message_fake_not_shown = false;
                    self.display_message(150, "A fake wall - secret passage!");
                }
            }
            E_INVISIBLE => {
                self.set_tile_element(x, y, E_NORMAL);
                // `ElementInvisibleTouch` draws the revealed normal wall
                // (`SRC/ELEMENTS.PAS:1184-1186`).
                self.draw_board_tile(x, y);
                // ElementInvisibleTouch (SRC/ELEMENTS.PAS:1188).
                self.queue_sound(3, &[18, 1, 16, 1]);
                self.display_message(100, "You are blocked by an invisible wall.");
            }
            element if is_damaging(element) => {
                // `ElementDamagingTouch` passes the touching stat to
                // `BoardAttack` (`SRC/ELEMENTS.PAS:80-83`). `ElementPlayerTick`
                // passes 0 for every `E_PLAYER` tick, so player clones damage
                // stat 0 rather than themselves (`SRC/ELEMENTS.PAS:1391-1392`).
                self.board_attack(source_stat, x, y);
            }
            E_BOARD_EDGE => {
                // `ElementBoardEdgeTouch` is a touch proc like the others
                // (`SRC/ELEMENTS.PAS:1214-1258`); movement handles it before
                // this point, but a duplicator player-front touch reaches it
                // here (DIV-146).
                outcome.board_edge = true;
            }
            _ => {}
        }

        outcome
    }

    pub(super) fn draw_player_surroundings(&mut self, x: i16, y: i16, phase: i16) {
        for ix in (x - TORCH_DX - 1)..=(x + TORCH_DX + 1) {
            if !(1..=BOARD_WIDTH as i16).contains(&ix) {
                continue;
            }
            for iy in (y - TORCH_DY - 1)..=(y + TORCH_DY + 1) {
                if !(1..=BOARD_HEIGHT as i16).contains(&iy) {
                    continue;
                }
                if phase > 0 && ((ix - x) * (ix - x) + (iy - y) * (iy - y) * 2) < TORCH_DIST_SQR {
                    if phase == 1 {
                        let element = self.tile_element(ix, iy);
                        // `DrawPlayerSurroundings` sends `BOMBED` to in-radius
                        // stats whose element has a `ParamTextName` (objects and
                        // scrolls) before damaging tiles
                        // (`SRC/ELEMENTS.PAS:1266-1300`).
                        if matches!(element, E_OBJECT | E_SCROLL)
                            && let Some(stat_id) = self.stat_at(ix, iy)
                            && stat_id > 0
                        {
                            self.pending_sends.push((stat_id, "BOMBED".to_string()));
                        }
                        if is_destructible(element) || element == E_STAR {
                            self.damage_tile(ix, iy);
                        }
                        let element = self.tile_element(ix, iy);
                        if element == E_EMPTY || element == E_BREAKABLE {
                            let color = 9 + self.rng.next(7) as u8;
                            self.set_tile(
                                ix,
                                iy,
                                Tile {
                                    element: E_BREAKABLE,
                                    color,
                                },
                            );
                            // The new breakable tile is drawn inside phase 1
                            // (`SRC/ELEMENTS.PAS:1288-1291`).
                            self.draw_board_tile(ix, iy);
                        }
                    } else if self.tile_element(ix, iy) == E_BREAKABLE {
                        self.set_tile_element(ix, iy, E_EMPTY);
                    }
                }
                // Every cell in the rectangle is drawn after the phase logic
                // (`SRC/ELEMENTS.PAS:1298`).
                self.draw_board_tile(ix, iy);
            }
        }
    }
}

fn color_name(key: usize) -> &'static str {
    match key {
        1 => "Blue",
        2 => "Green",
        3 => "Cyan",
        4 => "Red",
        5 => "Purple",
        6 => "Yellow",
        7 => "White",
        _ => "Unknown",
    }
}
