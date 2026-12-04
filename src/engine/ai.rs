//! Element AI tick implementations (`SRC/ELEMENTS.PAS`).

use crate::oop::{Object, StatId};
use crate::world::Tile;

use super::elements;
use super::state::{EngineState, MAX_STAT, NewStat, TouchOutcome};
use super::{
    E_BLINK_RAY_EW, E_BLINK_RAY_NS, E_BOARD_EDGE, E_BREAKABLE, E_BULLET, E_CENTIPEDE_HEAD,
    E_CENTIPEDE_SEGMENT, E_EMPTY, E_OBJECT, E_PLAYER, E_PUSHER, E_RICOCHET, E_SCROLL, E_SLIME,
    E_STAR, E_WATER, element_def, is_destructible, is_walkable, score_value,
};

impl EngineState {
    pub(super) fn signum(value: i16) -> i16 {
        match value {
            0 => 0,
            value if value > 0 => 1,
            _ => -1,
        }
    }

    pub(super) fn difference(a: i16, b: i16) -> i16 {
        (a - b).abs()
    }

    pub(super) fn calc_direction_rnd(&mut self) -> (i16, i16) {
        let delta_x = self.rng.next(3) - 1;
        let delta_y = if delta_x == 0 {
            self.rng.next(2) * 2 - 1
        } else {
            0
        };
        (delta_x, delta_y)
    }

    pub(super) fn calc_direction_seek(&mut self, x: i16, y: i16) -> (i16, i16) {
        let (player_x, player_y) = self.player_position();
        let mut delta_x = 0;
        let mut delta_y = 0;

        if self.rng.next(2) < 1 || player_y == y {
            delta_x = Self::signum(player_x - x);
        }
        if delta_x == 0 {
            delta_y = Self::signum(player_y - y);
        }
        if self.info.energizer_ticks > 0 {
            delta_x = -delta_x;
            delta_y = -delta_y;
        }
        (delta_x, delta_y)
    }

    pub(super) fn tick_lion(&mut self, stat_id: StatId) {
        let (x, y) = self.stat_position(stat_id).unwrap_or((0, 0));
        let p1 = self.board.stats[stat_id].p1 as i16;
        let (delta_x, delta_y) = if p1 < self.rng.next(10) {
            self.calc_direction_rnd()
        } else {
            self.calc_direction_seek(x, y)
        };

        let target_x = x + delta_x;
        let target_y = y + delta_y;
        let target = self.tile_element(target_x, target_y);
        if is_walkable(target) {
            self.move_stat(stat_id, target_x, target_y);
        } else if target == E_PLAYER {
            self.board_attack(stat_id, target_x, target_y);
        }
    }

    pub(super) fn tick_tiger(&mut self, stat_id: StatId) {
        let (x, y) = self.stat_position(stat_id).unwrap_or((0, 0));
        let (player_x, player_y) = self.player_position();
        let p2 = self.board.stats[stat_id].p2;
        let element = if p2 >= 0x80 { E_STAR } else { E_BULLET };

        if (self.rng.next(10) * 3) <= (p2 as i16 % 0x80) {
            let mut shot = false;
            if Self::difference(x, player_x) <= 2 {
                shot = self.board_shoot(element, x, y, 0, Self::signum(player_y - y), 1);
            }
            if !shot && Self::difference(y, player_y) <= 2 {
                self.board_shoot(element, x, y, Self::signum(player_x - x), 0, 1);
            }
        }

        self.tick_lion(stat_id);
    }

    pub(super) fn tick_ruffian(&mut self, stat_id: StatId) {
        let (x, y) = self.stat_position(stat_id).unwrap_or((0, 0));
        let (player_x, player_y) = self.player_position();
        let p1 = self.board.stats[stat_id].p1 as i16;
        let p2 = self.board.stats[stat_id].p2 as i16;
        let mut step_x = self.board.stats[stat_id].step_x;
        let mut step_y = self.board.stats[stat_id].step_y;

        if step_x == 0 && step_y == 0 {
            if (p2 + 8) <= self.rng.next(17) {
                if p1 >= self.rng.next(9) {
                    (step_x, step_y) = self.calc_direction_seek(x, y);
                } else {
                    (step_x, step_y) = self.calc_direction_rnd();
                }
            }
            self.board.stats[stat_id].step_x = step_x;
            self.board.stats[stat_id].step_y = step_y;
        } else {
            if ((y == player_y) || (x == player_x)) && self.rng.next(9) <= p1 {
                (step_x, step_y) = self.calc_direction_seek(x, y);
            }

            let target_x = x + step_x;
            let target_y = y + step_y;
            let target = self.tile_element(target_x, target_y);
            if target == E_PLAYER {
                // `ElementRuffianTick` leaves the `with Board.Stats[statId]`
                // block without writing `StepX`/`StepY` after `BoardAttack`
                // (`SRC/ELEMENTS.PAS:146-159`). `DamageStat` removes the
                // attacker, so the shifted stat's step must survive.
                self.board_attack(stat_id, target_x, target_y);
                return;
            } else if is_walkable(target) {
                self.move_stat(stat_id, target_x, target_y);
                if (p2 + 8) <= self.rng.next(17) {
                    step_x = 0;
                    step_y = 0;
                }
            } else {
                step_x = 0;
                step_y = 0;
            }
            self.board.stats[stat_id].step_x = step_x;
            self.board.stats[stat_id].step_y = step_y;
        }
    }

    pub(super) fn tick_bear(&mut self, stat_id: StatId) {
        let (x, y) = self.stat_position(stat_id).unwrap_or((0, 0));
        let (player_x, player_y) = self.player_position();
        let p1 = self.board.stats[stat_id].p1 as i16;
        let mut delta_x = 0;
        let mut delta_y = 0;
        let mut movement = false;

        if x != player_x && Self::difference(y, player_y) <= (8 - p1) {
            delta_x = Self::signum(player_x - x);
            delta_y = 0;
            movement = true;
        }

        if !movement {
            if Self::difference(x, player_x) <= (8 - p1) {
                delta_y = Self::signum(player_y - y);
                delta_x = 0;
            } else {
                delta_x = 0;
                delta_y = 0;
            }
        }

        let target_x = x + delta_x;
        let target_y = y + delta_y;
        let target = self.tile_element(target_x, target_y);
        if is_walkable(target) {
            self.move_stat(stat_id, target_x, target_y);
        } else if target == E_PLAYER || target == E_BREAKABLE {
            self.board_attack(stat_id, target_x, target_y);
        }
    }

    pub(super) fn segment_follower(&self, x: i16, y: i16) -> Option<usize> {
        if self.tile_element(x, y) != E_CENTIPEDE_SEGMENT {
            return None;
        }
        self.stat_at(x, y)
            .filter(|stat_id| self.board.stats[*stat_id].leader < 0)
    }

    pub(super) fn tick_centipede_head(&mut self, stat_id: StatId) {
        let (x, y) = self.stat_position(stat_id).unwrap_or((0, 0));
        let (player_x, player_y) = self.player_position();
        let p1 = self.board.stats[stat_id].p1 as i16;
        let p2 = self.board.stats[stat_id].p2 as i16;
        let mut step_x = self.board.stats[stat_id].step_x;
        let mut step_y = self.board.stats[stat_id].step_y;

        if x == player_x && self.rng.next(10) < p1 {
            step_y = Self::signum(player_y - y);
            step_x = 0;
        } else if y == player_y && self.rng.next(10) < p1 {
            step_x = Self::signum(player_x - x);
            step_y = 0;
        } else if (self.rng.next(10) * 4 < p2) || (step_x == 0 && step_y == 0) {
            (step_x, step_y) = self.calc_direction_rnd();
        }

        let target_x = x + step_x;
        let target_y = y + step_y;
        let target = self.tile_element(target_x, target_y);
        if !is_walkable(target) && target != E_PLAYER {
            let ix = step_x;
            let iy = step_y;
            let tmp = ((self.rng.next(2) * 2) - 1) * step_y;
            step_y = ((self.rng.next(2) * 2) - 1) * step_x;
            step_x = tmp;

            let target = self.tile_element(x + step_x, y + step_y);
            if !is_walkable(target) && target != E_PLAYER {
                step_x = -step_x;
                step_y = -step_y;
                let target = self.tile_element(x + step_x, y + step_y);
                if !is_walkable(target) && target != E_PLAYER {
                    let behind = self.tile_element(x - ix, y - iy);
                    if is_walkable(behind) || behind == E_PLAYER {
                        step_x = -ix;
                        step_y = -iy;
                    } else {
                        step_x = 0;
                        step_y = 0;
                    }
                }
            }
        }

        let target_x = x + step_x;
        let target_y = y + step_y;
        let target = self.tile_element(target_x, target_y);

        self.board.stats[stat_id].step_x = step_x;
        self.board.stats[stat_id].step_y = step_y;

        if step_x == 0 && step_y == 0 {
            self.set_tile_element(x, y, E_CENTIPEDE_SEGMENT);
            self.board.stats[stat_id].leader = -1;
            let mut current = stat_id as i16;
            while current > 0
                && self
                    .board
                    .stats
                    .get(current as usize)
                    .is_some_and(|stat| stat.follower > 0)
            {
                let next = self.board.stats[current as usize].follower;
                self.board.stats[current as usize].follower =
                    self.board.stats[current as usize].leader;
                self.board.stats[current as usize].leader = next;
                current = next;
            }
            if let Some(stat) = self.board.stats.get_mut(current as usize) {
                stat.follower = stat.leader;
                let (hx, hy) = (stat.x as i16, stat.y as i16);
                self.set_tile_element(hx, hy, E_CENTIPEDE_HEAD);
            }
        } else if target == E_PLAYER {
            let follower = self.board.stats[stat_id].follower;
            if follower != -1 && follower >= 0 {
                let follower = follower as usize;
                if let Some((fx, fy)) = self.stat_position(follower) {
                    self.set_tile_element(fx, fy, E_CENTIPEDE_HEAD);
                    self.board.stats[follower].step_x = step_x;
                    self.board.stats[follower].step_y = step_y;
                    // The new head segment is drawn
                    // (`SRC/ELEMENTS.PAS:255-260`).
                    self.draw_board_tile(fx, fy);
                }
            }
            self.board_attack(stat_id, target_x, target_y);
        } else {
            self.move_stat(stat_id, target_x, target_y);
            let mut current = stat_id as i16;
            loop {
                if current < 0 {
                    break;
                }
                let current_index = current as usize;
                let Some(stat) = self.board.stats.get(current_index) else {
                    break;
                };
                let cx = stat.x as i16;
                let cy = stat.y as i16;
                let sx = stat.step_x;
                let sy = stat.step_y;
                let tx = cx - sx;
                let ty = cy - sy;
                let ix = sx;
                let iy = sy;

                if stat.follower < 0 {
                    let follower = self
                        .segment_follower(tx - ix, ty - iy)
                        .or_else(|| self.segment_follower(tx - iy, ty - ix))
                        .or_else(|| self.segment_follower(tx + iy, ty + ix));
                    if let Some(follower) = follower {
                        self.board.stats[current_index].follower = follower as i16;
                    }
                }

                let follower = self.board.stats[current_index].follower;
                if follower > 0 && (follower as usize) < self.board.stats.len() {
                    let follower_index = follower as usize;
                    self.board.stats[follower_index].leader = current;
                    self.board.stats[follower_index].p1 = p1 as u8;
                    self.board.stats[follower_index].p2 = p2 as u8;
                    let fx = self.board.stats[follower_index].x as i16;
                    let fy = self.board.stats[follower_index].y as i16;
                    self.board.stats[follower_index].step_x = tx - fx;
                    self.board.stats[follower_index].step_y = ty - fy;
                    self.move_stat(follower_index, tx, ty);
                }
                current = follower;
            }
        }
    }

    pub(super) fn tick_centipede_segment(&mut self, stat_id: StatId) {
        let leader = self.board.stats[stat_id].leader;
        if leader < 0 {
            if leader < -1 {
                let (x, y) = self.stat_position(stat_id).unwrap_or((0, 0));
                self.set_tile_element(x, y, E_CENTIPEDE_HEAD);
            } else {
                self.board.stats[stat_id].leader = leader - 1;
            }
        }
    }

    pub(super) fn tick_slime(&mut self, stat_id: StatId) {
        let (x, y) = self.stat_position(stat_id).unwrap_or((0, 0));
        let p1 = self.board.stats[stat_id].p1;
        let p2 = self.board.stats[stat_id].p2;
        let color = self.tile(x, y).map(|tile| tile.color).unwrap_or(0);

        if p1 < p2 {
            self.board.stats[stat_id].p1 = p1.saturating_add(1);
            return;
        }

        self.board.stats[stat_id].p1 = 0;
        let mut changed = 0;
        for (dx, dy) in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
            let nx = x + dx;
            let ny = y + dy;
            if is_walkable(self.tile_element(nx, ny)) {
                if changed == 0 {
                    self.move_stat(stat_id, nx, ny);
                    self.set_tile(
                        x,
                        y,
                        Tile {
                            element: E_BREAKABLE,
                            color,
                        },
                    );
                    // `ElementSlimeTick` draws the vacated breakable cell
                    // (`SRC/ELEMENTS.PAS:744-747`).
                    self.draw_board_tile(x, y);
                } else {
                    match self.add_stat(
                        nx,
                        ny,
                        NewStat {
                            element: E_SLIME,
                            color,
                            cycle: 3,
                            p1: 0,
                            p2,
                            p3: 0,
                            step_x: 0,
                            step_y: 0,
                        },
                    ) {
                        Some(new_stat) => self.board.stats[new_stat].p2 = p2,
                        // `ElementSlimeTick` writes `Board.Stats[Board.StatCount].P2`
                        // even when `AddStat` refused at the cap
                        // (`SRC/ELEMENTS.PAS:749-752`). `StatCount` is the last
                        // valid index (`MAX_STAT`), so the full-table write
                        // overwrites the last stat's `P2`.
                        None => {
                            if let Some(last) = self.board.stats.get_mut(MAX_STAT) {
                                last.p2 = p2;
                            }
                        }
                    }
                }
                changed += 1;
            }
        }

        if changed == 0 {
            self.remove_stat_tile(stat_id);
            self.set_tile(
                x,
                y,
                Tile {
                    element: E_BREAKABLE,
                    color,
                },
            );
            // `ElementSlimeTick` draws the blocked slime's breakable tile
            // (`SRC/ELEMENTS.PAS:758-762`).
            self.draw_board_tile(x, y);
        }
    }

    pub(super) fn tick_shark(&mut self, stat_id: StatId) {
        let (x, y) = self.stat_position(stat_id).unwrap_or((0, 0));
        let p1 = self.board.stats[stat_id].p1 as i16;
        let (delta_x, delta_y) = if p1 < self.rng.next(10) {
            self.calc_direction_rnd()
        } else {
            self.calc_direction_seek(x, y)
        };

        let target_x = x + delta_x;
        let target_y = y + delta_y;
        let target = self.tile_element(target_x, target_y);
        if target == E_WATER {
            self.move_stat(stat_id, target_x, target_y);
        } else if target == E_PLAYER {
            self.board_attack(stat_id, target_x, target_y);
        }
    }

    pub(super) fn tick_spinning_gun(&mut self, stat_id: StatId) {
        let (x, y) = self.stat_position(stat_id).unwrap_or((0, 0));
        // `ElementSpinningGunTick` draws the gun before shooting
        // (`SRC/ELEMENTS.PAS:420`).
        self.draw_board_tile(x, y);
        let (player_x, player_y) = self.player_position();
        let p1 = self.board.stats[stat_id].p1 as i16;
        let p2 = self.board.stats[stat_id].p2;
        let element = if p2 >= 0x80 { E_STAR } else { E_BULLET };

        if self.rng.next(9) < (p2 as i16 % 0x80) {
            if self.rng.next(9) <= p1 {
                let mut shot = false;
                if Self::difference(x, player_x) <= 2 {
                    shot = self.board_shoot(element, x, y, 0, Self::signum(player_y - y), 1);
                }
                if !shot && Self::difference(y, player_y) <= 2 {
                    self.board_shoot(element, x, y, Self::signum(player_x - x), 0, 1);
                }
            } else {
                let (delta_x, delta_y) = self.calc_direction_rnd();
                self.board_shoot(element, x, y, delta_x, delta_y, 1);
            }
        }
    }

    pub(super) fn tick_bullet(&mut self, stat_id: StatId) {
        let mut first_try = true;
        loop {
            let (x, y) = self.stat_position(stat_id).unwrap_or((0, 0));
            let step_x = self.board.stats[stat_id].step_x;
            let step_y = self.board.stats[stat_id].step_y;
            let ix = x + step_x;
            let iy = y + step_y;
            let Some(target) = self.tile(ix, iy) else {
                self.remove_stat_tile(stat_id);
                // `ElementBulletTick` decrements the cursor after the
                // `RemoveStat` (`SRC/ELEMENTS.PAS:380-381`); the out-of-grid
                // branch is the port's border-array safety fallback for the
                // same reference removal path (DIV-101).
                self.current_stat_ticked = self.current_stat_ticked.saturating_sub(1);
                return;
            };
            let element = target.element;

            if is_walkable(element) || element == E_WATER {
                self.move_stat(stat_id, ix, iy);
                return;
            }

            if element == E_RICOCHET && first_try {
                self.board.stats[stat_id].step_x = -step_x;
                self.board.stats[stat_id].step_y = -step_y;
                // ElementBulletTick ricochet (SRC/ELEMENTS.PAS:343).
                self.queue_sound(1, &[249, 1]);
                first_try = false;
                continue;
            }

            let p1 = self.board.stats[stat_id].p1;
            if element == E_BREAKABLE
                || (is_destructible(element) && ((element == E_PLAYER) || p1 == 0))
            {
                let value = score_value(element);
                if value != 0 {
                    self.info.score = self.info.score.wrapping_add(value);
                    // `ElementBulletTick` refreshes the sidebar after the score
                    // (`SRC/ELEMENTS.PAS:352-354`).
                    self.record_sidebar();
                }
                self.board_attack(stat_id, ix, iy);
                return;
            }

            if self.tile_element(x + step_y, y + step_x) == E_RICOCHET && first_try {
                // `ix := StepX; StepX := -StepY; StepY := -ix`
                // (`SRC/ELEMENTS.PAS:360-368`).
                self.board.stats[stat_id].step_x = -step_y;
                self.board.stats[stat_id].step_y = -step_x;
                // ElementBulletTick ricochet (SRC/ELEMENTS.PAS:364).
                self.queue_sound(1, &[249, 1]);
                first_try = false;
                continue;
            }

            if self.tile_element(x - step_y, y - step_x) == E_RICOCHET && first_try {
                // `ix := StepX; StepX := StepY; StepY := ix`
                // (`SRC/ELEMENTS.PAS:370-378`).
                self.board.stats[stat_id].step_x = step_y;
                self.board.stats[stat_id].step_y = step_x;
                // ElementBulletTick ricochet (SRC/ELEMENTS.PAS:374).
                self.queue_sound(1, &[249, 1]);
                first_try = false;
                continue;
            }

            self.remove_stat_tile(stat_id);
            // `RemoveStat` only decrements when `statId < CurrentStatTicked`
            // (`SRC/GAME.PAS:942-943`); the bullet tick decrements again
            // explicitly so the shifted stat ticks in the same cycle
            // (`SRC/ELEMENTS.PAS:380-381`).
            self.current_stat_ticked = self.current_stat_ticked.saturating_sub(1);
            if (element == E_OBJECT || element == E_SCROLL)
                && let Some(other) = self.stat_at(ix, iy)
            {
                self.pending_sends.push((other, "SHOT".to_string()));
            }
            return;
        }
    }

    pub(super) fn tick_star(&mut self, stat_id: StatId) {
        // `P2` is a byte; `P2 := P2 - 1` wraps `0` to `255`
        // (`SRC/ELEMENTS.PAS:677-682`), so a star with `P2=0` survives.
        let p2 = self.board.stats[stat_id].p2.wrapping_sub(1);
        self.board.stats[stat_id].p2 = p2;
        if p2 == 0 {
            self.remove_stat_tile(stat_id);
            return;
        }

        let (x, y) = self.stat_position(stat_id).unwrap_or((0, 0));
        if !p2.is_multiple_of(2) {
            // `ElementStarTick` draws the star on the odd-`P2` branch
            // (`SRC/ELEMENTS.PAS:697`); `draw_board_tile` advances the color
            // only when visible (`SRC/GAME.PAS:371-376`).
            self.draw_board_tile(x, y);
            return;
        }

        let (step_x, step_y) = self.calc_direction_seek(x, y);
        self.board.stats[stat_id].step_x = step_x;
        self.board.stats[stat_id].step_y = step_y;
        let pre_target_x = x + step_x;
        let pre_target_y = y + step_y;
        let target = self.tile_element(pre_target_x, pre_target_y);

        if target == E_PLAYER || target == E_BREAKABLE {
            self.board_attack(stat_id, pre_target_x, pre_target_y);
        } else {
            if !is_walkable(target) {
                self.push(pre_target_x, pre_target_y, step_x, step_y);
            }
            // `ElementStarTick` binds `with Board.Tiles[X + StepX][Y + StepY]`
            // BEFORE `ElementPushablePush` (`SRC/ELEMENTS.PAS:685-695`):
            // the walkability test reads the pre-push cell `(pre_target_x,
            // pre_target_y)`, while `MoveStat(statId, X + StepX, Y + StepY)`
            // re-reads `X + StepX`/`Y + StepY` from the shifted `Board.Stats[statId]`
            // alias. When pushing a boulder into a lower-index creature shifts
            // the boulder into `stat_id`, `pre_target` is now `E_EMPTY` (walkable)
            // and `MoveStat(stat_id, boulder_x, boulder_y)` overwrites the
            // boulder tile with its old `Under` (`E_EMPTY`), leaving a ghost stat.
            let pre_target = self.tile_element(pre_target_x, pre_target_y);
            let (alias_x, alias_y, alias_step_x, alias_step_y) = self
                .board
                .stats
                .get(stat_id)
                .map_or((x, y, step_x, step_y), |stat| {
                    (stat.x as i16, stat.y as i16, stat.step_x, stat.step_y)
                });
            let move_x = alias_x + alias_step_x;
            let move_y = alias_y + alias_step_y;
            if is_walkable(pre_target) || pre_target == E_WATER {
                // `MoveStat` calls `BoardDrawTile` on the new and old tiles
                // (`SRC/GAME.PAS:1034-1035`), which advances the star's color
                // when visible (`SRC/ELEMENTS.PAS:669-675`, `692-694`).
                self.move_stat(stat_id, move_x, move_y);
            }
        }
    }

    pub(super) fn tick_conveyor(&mut self, stat_id: StatId, direction: i16) {
        const DIAGONAL_X: [i16; 8] = [-1, 0, 1, 1, 1, 0, -1, -1];
        const DIAGONAL_Y: [i16; 8] = [1, 1, 1, 0, -1, -1, -1, 0];

        let (x, y) = self.stat_position(stat_id).unwrap_or((0, 0));
        // `ElementConveyorCWTick`/`CCWTick` draw the conveyor before moving it
        // (`SRC/ELEMENTS.PAS:524`, `541`).
        self.draw_board_tile(x, y);
        let (i_min, i_max) = if direction == 1 { (0, 8) } else { (7, -1) };

        let mut tiles = [Tile::default(); 8];
        let mut can_move = true;
        let mut i = i_min;
        loop {
            let tile = self
                .tile(x + DIAGONAL_X[i as usize], y + DIAGONAL_Y[i as usize])
                .unwrap_or(Tile {
                    element: E_BOARD_EDGE,
                    color: 0,
                });
            tiles[i as usize] = tile;
            if tile.element == E_EMPTY {
                can_move = true;
            } else if !element_def(tile.element).pushable {
                // `ElementConveyorTick` uses `ElementDefs[Element].Pushable`
                // directly (`SRC/ELEMENTS.PAS:472`), so sliders block it.
                can_move = false;
            }
            i += direction;
            if i == i_max {
                break;
            }
        }

        i = i_min;
        loop {
            let tile = tiles[i as usize];
            if can_move {
                if element_def(tile.element).pushable {
                    let source_x = x + DIAGONAL_X[i as usize];
                    let source_y = y + DIAGONAL_Y[i as usize];
                    let previous = (i - direction + 8) % 8;
                    let target_x = x + DIAGONAL_X[previous as usize];
                    let target_y = y + DIAGONAL_Y[previous as usize];

                    if elements::element_cycle(tile.element) > -1 {
                        let saved = self.tile(source_x, source_y);
                        // `ElementConveyorTick` writes the first-pass snapshot
                        // back to the source before `MoveStat`, so a source cell
                        // an earlier ring slot already overwrote still moves the
                        // tile seen on the first pass (`SRC/ELEMENTS.PAS:485-491`,
                        // A3).
                        self.set_tile(source_x, source_y, tile);
                        // `ElementConveyorTick` clears only the target element,
                        // so the target's original color becomes `Under`
                        // (`SRC/ELEMENTS.PAS:485-491`).
                        let target_color = self
                            .tile(target_x, target_y)
                            .map(|target| target.color)
                            .unwrap_or(0);
                        self.set_tile(
                            target_x,
                            target_y,
                            Tile {
                                element: E_EMPTY,
                                color: target_color,
                            },
                        );
                        if let Some(source_stat) = self.stat_at(source_x, source_y) {
                            self.move_stat(source_stat, target_x, target_y);
                        }
                        if let Some(saved) = saved {
                            self.set_tile(source_x, source_y, saved);
                        }
                    } else {
                        self.set_tile(target_x, target_y, tile);
                        // `ElementConveyorTick` draws the moved non-cycling tile
                        // (`SRC/ELEMENTS.PAS:493-494`).
                        self.draw_board_tile(target_x, target_y);
                    }

                    let next = (i + direction + 8) % 8;
                    if !element_def(tiles[next as usize].element).pushable
                        && let Some((row, column)) = self.tile_index(source_x, source_y)
                    {
                        self.board.tiles[row][column].element = E_EMPTY;
                        // The vacated source cell is drawn when the next tile is
                        // not pushable (`SRC/ELEMENTS.PAS:496-498`).
                        self.draw_board_tile(source_x, source_y);
                    }
                } else {
                    can_move = false;
                }
            } else if tile.element == E_EMPTY {
                can_move = true;
            } else if !element_def(tile.element).pushable {
                can_move = false;
            }
            i += direction;
            if i == i_max {
                break;
            }
        }
    }

    pub(super) fn tick_duplicator(
        &mut self,
        stat_id: StatId,
        objects: &[Object],
        delta_x: i16,
        delta_y: i16,
    ) -> Option<TouchOutcome> {
        let (x, y) = self.stat_position(stat_id).unwrap_or((0, 0));
        let p1 = self.board.stats[stat_id].p1;
        let step_x = self.board.stats[stat_id].step_x;
        let step_y = self.board.stats[stat_id].step_y;

        if p1 <= 4 {
            self.board.stats[stat_id].p1 = p1 + 1;
            // `ElementDuplicatorTick` draws the duplicator while its P1
            // animation advances (`SRC/ELEMENTS.PAS:968-970`).
            self.draw_board_tile(x, y);
        } else {
            self.board.stats[stat_id].p1 = 0;
            let back_x = x - step_x;
            let back_y = y - step_y;
            let front_x = x + step_x;
            let front_y = y + step_y;

            if self.tile_element(back_x, back_y) == E_PLAYER {
                // `ElementDuplicatorTick` calls the front tile's `TouchProc`
                // with the player's `InputDeltaX/Y` and source stat 0
                // (`SRC/ELEMENTS.PAS:973-975`). A pushable front tile runs
                // `ElementPushableTouch` first, matching stat 0 movement
                // (`SRC/ELEMENTS.PAS:1118-1122`).
                self.push_player_touch(front_x, front_y, delta_x, delta_y);
                let touch = self.touch_tile(front_x, front_y, delta_x, delta_y, 0);
                // Post-touch `P1 := 0; BoardDrawTile(X, Y)` runs in the caller
                // after `apply_touch_effects`/`cross_board`/`teleport_passage`
                // through the shifted `with Board.Stats[statId]` alias
                // (`SRC/ELEMENTS.PAS:1002-1003`).
                return Some(touch);
            } else {
                if self.tile_element(back_x, back_y) != E_EMPTY {
                    self.push(back_x, back_y, -step_x, -step_y);
                }

                // The back push can remove a lower stat and shift the array, so
                // re-read the alias's coordinates/step before the copy
                // (`SRC/ELEMENTS.PAS:977-995`; duplicator back-push).
                let (alias_x, alias_y, alias_step_x, alias_step_y) = self
                    .board
                    .stats
                    .get(stat_id)
                    .map_or((x, y, step_x, step_y), |stat| {
                        (stat.x as i16, stat.y as i16, stat.step_x, stat.step_y)
                    });
                let back_x = alias_x - alias_step_x;
                let back_y = alias_y - alias_step_y;
                let front_x = alias_x + alias_step_x;
                let front_y = alias_y + alias_step_y;

                if self.tile_element(back_x, back_y) == E_EMPTY {
                    if let Some(source_stat) = self.stat_at(front_x, front_y) {
                        if source_stat > 0 {
                            self.duplicate_stat(
                                source_stat,
                                back_x,
                                back_y,
                                objects.get(source_stat),
                            );
                        }
                    } else if let Some(front) = self
                        .tile(front_x, front_y)
                        .or_else(|| Self::border_tile(front_x, front_y))
                    {
                        self.set_tile(back_x, back_y, front);
                    }
                    // `ElementDuplicatorTick` draws the duplicated cell
                    // (`SRC/ELEMENTS.PAS:988`, `993`).
                    self.draw_board_tile(back_x, back_y);
                    // ElementDuplicatorTick success (SRC/ELEMENTS.PAS:996).
                    self.queue_sound(3, &[48, 2, 50, 2, 52, 2, 53, 2, 55, 2]);
                } else {
                    // ElementDuplicatorTick blocked (SRC/ELEMENTS.PAS:998).
                    self.queue_sound(3, &[24, 1, 22, 1]);
                }
                // The reference redraws the duplicator through the alias
                // (`SRC/ELEMENTS.PAS:1003`).
                self.draw_board_tile(alias_x, alias_y);
                return None;
            }
        }

        None
    }

    pub(super) fn tick_pusher(&mut self, stat_id: StatId) {
        let (start_x, start_y) = self.stat_position(stat_id).unwrap_or((0, 0));
        let step_x = self.board.stats[stat_id].step_x;
        let step_y = self.board.stats[stat_id].step_y;
        let target_x = start_x + step_x;
        let target_y = start_y + step_y;

        if !is_walkable(self.tile_element(target_x, target_y)) {
            self.push(target_x, target_y, step_x, step_y);
        }

        let Some(stat_id) = self.stat_at(start_x, start_y) else {
            return;
        };
        let x = self.board.stats[stat_id].x as i16;
        let y = self.board.stats[stat_id].y as i16;
        let target_x = x + step_x;
        let target_y = y + step_y;
        if is_walkable(self.tile_element(target_x, target_y)) {
            self.move_stat(stat_id, target_x, target_y);
            // ElementPusherTick (SRC/ELEMENTS.PAS:1155).
            self.queue_sound(2, &[21, 1]);
            let behind_x = x - step_x;
            let behind_y = y - step_y;
            if self.tile_element(behind_x, behind_y) == E_PUSHER
                && let Some(other) = self.stat_at(behind_x, behind_y)
                && self.board.stats[other].step_x == step_x
                && self.board.stats[other].step_y == step_y
            {
                self.tick_pusher(other);
            }
        }
    }

    pub(super) fn tick_bomb(&mut self, stat_id: StatId) {
        let p1 = self.board.stats[stat_id].p1;
        if p1 == 0 {
            return;
        }
        let p1 = p1 - 1;
        self.board.stats[stat_id].p1 = p1;

        // `ElementBombTick` draws the bomb after decrementing P1
        // (`SRC/ELEMENTS.PAS:560-562`).
        let (x, y) = self.stat_position(stat_id).unwrap_or((0, 0));
        self.draw_board_tile(x, y);

        if p1 == 1 {
            // ElementBombTick fuse (SRC/ELEMENTS.PAS:565).
            self.queue_sound(1, &[96, 1, 80, 1, 64, 1, 48, 1, 32, 1, 16, 1]);
            self.draw_player_surroundings(x, y, 1);
        } else if p1 == 0 {
            self.remove_stat_tile(stat_id);
            self.draw_player_surroundings(x, y, 2);
        } else if (p1 & 1) == 0 {
            // ElementBombTick countdown (SRC/ELEMENTS.PAS:574).
            self.queue_sound(1, &[248, 1]);
        } else {
            // ElementBombTick countdown (SRC/ELEMENTS.PAS:576).
            self.queue_sound(1, &[245, 1]);
        }
    }

    pub(super) fn tick_blink_wall(&mut self, stat_id: StatId) {
        // `ElementBlinkWallTick` runs inside `with Board.Stats[statId]`
        // (`SRC/ELEMENTS.PAS:809-875`). The alias names the same record slot;
        // after a ray damage removes a lower stat, the array shifts and the
        // alias reads the shifted record's fields. When the wall is last,
        // the slot past `StatCount` keeps the old record, so the alias keeps
        // the wall's last values.
        let (mut alias_x, mut alias_y) = self.stat_position(stat_id).unwrap_or((0, 0));
        let mut alias_step_x = self.board.stats[stat_id].step_x;
        let mut alias_step_y = self.board.stats[stat_id].step_y;
        let alias_p1 = self.board.stats[stat_id].p1;
        let mut alias_p2 = self.board.stats[stat_id].p2;
        let mut alias_p3 = self.board.stats[stat_id].p3;
        let mut wall_color = self
            .tile(alias_x, alias_y)
            .map(|tile| tile.color)
            .unwrap_or(0);

        if alias_p3 == 0 {
            alias_p3 = alias_p1.wrapping_add(1);
            self.board.stats[stat_id].p3 = alias_p3;
        }

        if alias_p3 == 1 {
            let mut ix = alias_x + alias_step_x;
            let mut iy = alias_y + alias_step_y;
            let ray = if alias_step_x != 0 {
                E_BLINK_RAY_EW
            } else {
                E_BLINK_RAY_NS
            };

            while self.tile_element(ix, iy) == ray
                && self.tile(ix, iy).map(|tile| tile.color) == Some(wall_color)
            {
                self.set_tile_element(ix, iy, E_EMPTY);
                // The retracted ray cell is drawn (`SRC/ELEMENTS.PAS:824-825`).
                self.draw_board_tile(ix, iy);
                ix += alias_step_x;
                iy += alias_step_y;
                alias_p3 = alias_p2.wrapping_mul(2).wrapping_add(1);
                self.board.stats[stat_id].p3 = alias_p3;
            }

            if alias_x + alias_step_x == ix && alias_y + alias_step_y == iy {
                let mut hit_boundary = false;
                loop {
                    let element = self.tile_element(ix, iy);
                    if element != E_EMPTY && is_destructible(element) {
                        self.damage_tile(ix, iy);
                        // `RemoveStat` shifts the array; re-read the alias at
                        // `statId` (`SRC/ELEMENTS.PAS:834-835`, `851-854`).
                        if let Some(stat) = self.board.stats.get(stat_id) {
                            alias_x = stat.x as i16;
                            alias_y = stat.y as i16;
                            alias_step_x = stat.step_x;
                            alias_step_y = stat.step_y;
                            alias_p2 = stat.p2;
                        }
                        wall_color = self
                            .tile(alias_x, alias_y)
                            .map(|tile| tile.color)
                            .unwrap_or(wall_color);
                    }

                    if self.tile_element(ix, iy) == E_PLAYER
                        && let Some(player_stat) = self.stat_at(ix, iy)
                    {
                        if alias_step_x != 0 {
                            if self.tile_element(ix, iy - 1) == E_EMPTY {
                                self.move_stat(player_stat, ix, iy - 1);
                            } else if self.tile_element(ix, iy + 1) == E_EMPTY {
                                self.move_stat(player_stat, ix, iy + 1);
                            }
                        } else if self.tile_element(ix + 1, iy) == E_EMPTY {
                            self.move_stat(player_stat, ix + 1, iy);
                        } else if self.tile_element(ix - 1, iy) == E_EMPTY {
                            // Reference typo: the `ix - 1` check moves the player
                            // to `ix + 1` (`SRC/ELEMENTS.PAS:844-849`).
                            self.move_stat(player_stat, ix + 1, iy);
                        }

                        if self.tile_element(ix, iy) == E_PLAYER {
                            if player_stat == 0 {
                                // The real player: `while World.Info.Health > 0
                                // do DamageStat(0)` is bounded by health
                                // (`SRC/ELEMENTS.PAS:851-854`).
                                while self.info.health > 0 {
                                    self.damage_player();
                                }
                            } else {
                                // The reference loop tests the real player's
                                // health, so a clone hit removes the clone and
                                // then keeps damaging shifted stats (or hangs)
                                // (`SRC/ELEMENTS.PAS:837-855`; DIV-179). The
                                // safety fallback removes player clones at the
                                // cell, bounded by the stat count, and never
                                // touches the real player.
                                let mut guard = self.board.stats.len().saturating_add(1);
                                while guard > 0
                                    && self.tile_element(ix, iy) == E_PLAYER
                                    && let Some(id) = self.stat_at(ix, iy)
                                {
                                    if id == 0 {
                                        break;
                                    }
                                    self.damage_stat(id);
                                    guard -= 1;
                                }
                            }
                            hit_boundary = true;
                        }
                    }

                    if self.tile_element(ix, iy) == E_EMPTY {
                        self.set_tile(
                            ix,
                            iy,
                            Tile {
                                element: ray,
                                color: wall_color,
                            },
                        );
                        // The extended ray cell is drawn
                        // (`SRC/ELEMENTS.PAS:858-861`).
                        self.draw_board_tile(ix, iy);
                    } else {
                        hit_boundary = true;
                    }

                    ix += alias_step_x;
                    iy += alias_step_y;
                    if hit_boundary {
                        break;
                    }
                }
                alias_p3 = alias_p2.wrapping_mul(2).wrapping_add(1);
                // The final write goes to the alias slot. When the wall was the
                // last stat the slot is past `StatCount`; the reference writes
                // that stale record, which has no live effect (A7).
                if let Some(stat) = self.board.stats.get_mut(stat_id) {
                    stat.p3 = alias_p3;
                }
            }
        } else {
            alias_p3 = alias_p3.wrapping_sub(1);
            self.board.stats[stat_id].p3 = alias_p3;
        }
    }

    pub(super) fn tick_scroll(&mut self, stat_id: StatId) {
        let (x, y) = self.stat_position(stat_id).unwrap_or((0, 0));
        if let Some((row, column)) = self.tile_index(x, y) {
            let mut color = self.board.tiles[row][column].color.wrapping_add(1);
            if color > 0x0F {
                color = 0x09;
            }
            self.board.tiles[row][column].color = color;
            // `ElementScrollTick` draws the scroll after advancing its color
            // (`SRC/ELEMENTS.PAS:1013-1017`).
            self.draw_board_tile(x, y);
        }
    }
}
