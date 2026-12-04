// Reference-cited tests for the centipede head REAL GAP groups in
// `docs/spec/mutation-triage.md`. Expectations come from
// `reference/reconstruction-of-zzt/SRC/ELEMENTS.PAS:198-305`,
// `ElementCentipedeSegmentTick` at `:307-317`, `CalcDirectionRnd` at
// `SRC/GAME.PAS:1274-1282`, and `Signum` at `SRC/GAME.PAS:1073-1081`. The RNG
// seed is set explicitly so the draw-dependent branches are deterministic.

use zzt_port::engine::{
    E_CENTIPEDE_HEAD, E_CENTIPEDE_SEGMENT, E_EMPTY, E_PLAYER, E_SOLID, Engine, Rng,
};
use zzt_port::world::Board;

mod common;
use common::{add_stat, board_with_player, set_tile, stat};

fn add_head(board: &mut Board, x: u8, y: u8, step_x: i16, step_y: i16, p1: u8, p2: u8) {
    let mut head = stat(x, y, 2, p1, p2);
    head.step_x = step_x;
    head.step_y = step_y;
    add_stat(board, x, y, E_CENTIPEDE_HEAD, head);
}

fn add_segment(board: &mut Board, x: u8, y: u8, follower: i16, leader: i16) {
    let mut segment = stat(x, y, 3, 0, 0);
    segment.follower = follower;
    segment.leader = leader;
    add_stat(board, x, y, E_CENTIPEDE_SEGMENT, segment);
}

// Reference: `ElementCentipedeHeadTick` seeks vertically when the head shares
// the player's column and `Random(10) < P1` (SRC/ELEMENTS.PAS:205-207).
#[test]
fn centipede_head_seeks_down_the_player_column() {
    let mut board = board_with_player(10, 5);
    add_head(&mut board, 10, 1, 1, 0, 10, 0);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 10);
    assert_eq!(engine.object(1).unwrap().y, 2);
    assert_eq!(engine.tile(10, 2).unwrap().element, E_CENTIPEDE_HEAD);
    assert_eq!(engine.tile(10, 1).unwrap().element, E_EMPTY);
}

// Reference: `ElementCentipedeHeadTick` seeks horizontally when the head
// shares the player's row and `Random(10) < P1` (SRC/ELEMENTS.PAS:208-210).
#[test]
fn centipede_head_seeks_across_the_player_row() {
    let mut board = board_with_player(10, 5);
    add_head(&mut board, 5, 5, 0, 1, 10, 0);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 6);
    assert_eq!(engine.object(1).unwrap().y, 5);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_CENTIPEDE_HEAD);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
}

// Reference: the alignment gates require the matching row or column; an
// off-axis head keeps its existing horizontal step (SRC/ELEMENTS.PAS:205-213).
#[test]
fn centipede_head_does_not_seek_when_off_axis_horizontally() {
    let mut board = board_with_player(10, 5);
    add_head(&mut board, 5, 1, 1, 0, 10, 0);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 6);
    assert_eq!(engine.object(1).unwrap().y, 1);
}

// Reference: the alignment gates require the matching row or column; an
// off-axis head keeps its existing vertical step (SRC/ELEMENTS.PAS:205-213).
#[test]
fn centipede_head_does_not_seek_when_off_axis_vertically() {
    let mut board = board_with_player(10, 5);
    add_head(&mut board, 5, 1, 0, 1, 10, 0);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 5);
    assert_eq!(engine.object(1).unwrap().y, 2);
}

// Reference: a stopped head rolls a random direction even when the scaled
// draw fails the P2 gate (`(StepX = 0) and (StepY = 0)`, SRC/ELEMENTS.PAS:211).
#[test]
fn centipede_head_random_turns_when_stopped() {
    let mut board = board_with_player(10, 5);
    add_head(&mut board, 5, 5, 0, 0, 0, 0);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(3);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 6);
    assert_eq!(engine.object(1).unwrap().y, 5);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_CENTIPEDE_HEAD);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
}

// Reference: `(Random(10) * 4) < P2` is strict; a draw of zero with `P2 = 0`
// does not turn a stepping head (SRC/ELEMENTS.PAS:211).
#[test]
fn centipede_head_random_turn_threshold_is_strict() {
    let mut board = board_with_player(10, 5);
    add_head(&mut board, 5, 5, 1, 0, 0, 0);
    let mut engine = Engine::from_board(board, common::world_info());
    // First two draws are 4 and 0: the y-alignment gate consumes 4, then the
    // random-turn gate sees 0.
    engine.state_mut().rng = Rng::new(141);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 6);
    assert_eq!(engine.object(1).unwrap().y, 5);
}

// Reference: the scaled draw is `Random(10) * 4`, not `Random(10) + 4`; a
// draw of zero with `P2 = 2` turns the head (SRC/ELEMENTS.PAS:211).
#[test]
fn centipede_head_random_turn_scales_the_draw() {
    let mut board = board_with_player(10, 5);
    add_head(&mut board, 5, 5, 1, 0, 0, 2);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(141);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 4);
    assert_eq!(engine.object(1).unwrap().y, 5);
}

// Reference: `(Random(10) * 4) < P2`; a draw of one with `P2 = 4` is not a
// turn, while integer division would collapse it to zero (SRC/ELEMENTS.PAS:211).
#[test]
fn centipede_head_random_turn_does_not_divide_the_draw() {
    let mut board = board_with_player(10, 5);
    add_head(&mut board, 5, 5, 1, 0, 0, 4);
    let mut engine = Engine::from_board(board, common::world_info());
    // First two draws are 1 and 1; the random-turn gate sees 1.
    engine.state_mut().rng = Rng::new(5);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 6);
    assert_eq!(engine.object(1).unwrap().y, 5);
}

// Reference: a blocked horizontal head rotates perpendicular with
// `((Random(2) * 2) - 1) * StepY` / `... * StepX`
// (SRC/ELEMENTS.PAS:218-228). Seed 2 gives the first two `Random(2)` draws as
// 1 and 1, so the head turns down.
#[test]
fn centipede_head_blocked_turn_uses_the_scaled_random() {
    let mut board = board_with_player(1, 1);
    add_head(&mut board, 5, 5, 1, 0, 0, 0);
    set_tile(&mut board, 6, 5, E_SOLID, 0x0F);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(2);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 5);
    assert_eq!(engine.object(1).unwrap().y, 6);
    assert_eq!(engine.tile(5, 6).unwrap().element, E_CENTIPEDE_HEAD);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
}

// Reference: a blocked vertical head rotates to the horizontal axis using the
// same scaled draw; `StepX = 0` must not divide (SRC/ELEMENTS.PAS:220-228).
#[test]
fn centipede_head_blocked_vertical_turn_uses_the_scaled_random() {
    let mut board = board_with_player(1, 1);
    add_head(&mut board, 5, 5, 0, 1, 0, 0);
    set_tile(&mut board, 5, 6, E_SOLID, 0x0F);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(2);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 6);
    assert_eq!(engine.object(1).unwrap().y, 5);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_CENTIPEDE_HEAD);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
}

// Reference: when the forward and the first perpendicular tile are blocked,
// the head reverses onto the opposite perpendicular tile
// (SRC/ELEMENTS.PAS:226-229). Seed 2 rotates the step to `+1`, so the reverse
// target is `(5, 4)`.
#[test]
fn centipede_head_reverses_onto_the_opposite_perpendicular() {
    let mut board = board_with_player(1, 1);
    add_head(&mut board, 5, 5, 1, 0, 0, 0);
    set_tile(&mut board, 6, 5, E_SOLID, 0x0F);
    set_tile(&mut board, 5, 6, E_SOLID, 0x0F);
    set_tile(&mut board, 4, 5, E_SOLID, 0x0F);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(2);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 5);
    assert_eq!(engine.object(1).unwrap().y, 4);
    assert_eq!(engine.tile(5, 4).unwrap().element, E_CENTIPEDE_HEAD);
}

// Reference: a vertical head reverses onto the opposite perpendicular tile
// (`(4, 5)` for a seed-2 rotation) (SRC/ELEMENTS.PAS:226-229).
#[test]
fn centipede_head_vertical_reverse_uses_the_opposite_perpendicular() {
    let mut board = board_with_player(1, 1);
    add_head(&mut board, 5, 5, 0, 1, 0, 0);
    set_tile(&mut board, 5, 6, E_SOLID, 0x0F);
    set_tile(&mut board, 6, 5, E_SOLID, 0x0F);
    set_tile(&mut board, 5, 4, E_SOLID, 0x0F);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(2);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 4);
    assert_eq!(engine.object(1).unwrap().y, 5);
    assert_eq!(engine.tile(4, 5).unwrap().element, E_CENTIPEDE_HEAD);
}

// Reference: when both perpendicular tiles are blocked, the head falls back to
// the tile behind its original step (SRC/ELEMENTS.PAS:231-235).
#[test]
fn centipede_head_falls_back_to_the_behind_tile() {
    let mut board = board_with_player(1, 1);
    add_head(&mut board, 5, 5, 1, 0, 0, 0);
    set_tile(&mut board, 6, 5, E_SOLID, 0x0F);
    set_tile(&mut board, 5, 6, E_SOLID, 0x0F);
    set_tile(&mut board, 5, 4, E_SOLID, 0x0F);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(2);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 4);
    assert_eq!(engine.object(1).unwrap().y, 5);
    assert_eq!(engine.tile(4, 5).unwrap().element, E_CENTIPEDE_HEAD);
}

// Reference: the behind-tile fallback uses both coordinates
// (`X - ix`, `Y - iy`, SRC/ELEMENTS.PAS:231-235). A vertical head makes the
// `Y - iy` term observable.
#[test]
fn centipede_head_vertical_falls_back_to_the_behind_tile() {
    let mut board = board_with_player(1, 1);
    add_head(&mut board, 5, 5, 0, 1, 0, 0);
    set_tile(&mut board, 5, 6, E_SOLID, 0x0F);
    set_tile(&mut board, 6, 5, E_SOLID, 0x0F);
    set_tile(&mut board, 4, 5, E_SOLID, 0x0F);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(2);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 5);
    assert_eq!(engine.object(1).unwrap().y, 4);
    assert_eq!(engine.tile(5, 4).unwrap().element, E_CENTIPEDE_HEAD);
}

// Reference: the column-alignment gate is `Random(10) < P1`, so a draw of zero
// with `P1 = 0` does not seek (SRC/ELEMENTS.PAS:205).
#[test]
fn centipede_head_column_alignment_threshold_is_strict() {
    let mut board = board_with_player(10, 5);
    add_head(&mut board, 10, 1, 1, 0, 0, 0);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 11);
    assert_eq!(engine.object(1).unwrap().y, 1);
}

// Reference: the row-alignment gate is `Random(10) < P1`, so a draw of zero
// with `P1 = 0` does not seek (SRC/ELEMENTS.PAS:208).
#[test]
fn centipede_head_row_alignment_threshold_is_strict() {
    let mut board = board_with_player(10, 5);
    add_head(&mut board, 5, 5, 0, 1, 0, 0);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 5);
    assert_eq!(engine.object(1).unwrap().y, 6);
}

// Reference: the vertical seek uses `Signum(Board.Stats[0].Y - Y)`, not a
// division (`SRC/ELEMENTS.PAS:206`). With `Y = 10` and player `Y = 5`,
// `5 / 10` truncates to zero and loses the step.
#[test]
fn centipede_head_seek_uses_subtraction_not_division() {
    let mut board = board_with_player(10, 5);
    add_head(&mut board, 10, 10, 1, 0, 10, 0);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 10);
    assert_eq!(engine.object(1).unwrap().y, 9);
}

// Reference: the horizontal seek uses `Signum(Board.Stats[0].X - X)`
// (SRC/ELEMENTS.PAS:209).
#[test]
fn centipede_head_horizontal_seek_uses_subtraction_not_division() {
    let mut board = board_with_player(5, 5);
    add_head(&mut board, 10, 5, 0, 1, 10, 0);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 9);
    assert_eq!(engine.object(1).unwrap().y, 5);
}

// Reference: the horizontal seek uses subtraction, not addition; with the
// player to the left, the head moves left (SRC/ELEMENTS.PAS:209).
#[test]
fn centipede_head_horizontal_seek_uses_subtraction_not_addition() {
    let mut board = board_with_player(5, 5);
    add_head(&mut board, 10, 5, 0, 1, 10, 0);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(2);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 9);
    assert_eq!(engine.object(1).unwrap().y, 5);
}

// Reference: with a zero step the head becomes `E_CENTIPEDE_SEGMENT`, sets
// `Leader := -1`, and walks its `Follower` chain while `Follower > 0`,
// swapping `Follower` and `Leader` at each stat. The last stat gets
// `Follower := Leader` and an `E_CENTIPEDE_HEAD` tile at its position
// (SRC/ELEMENTS.PAS:244-254).
#[test]
fn centipede_head_collapse_swaps_the_follower_chain() {
    let mut board = board_with_player(1, 1);
    add_head(&mut board, 5, 5, 1, 0, 0, 0);
    // A valid chain: head follower 2, segment 2 follower 3, segment 3 tail.
    // `Leader` points toward the stat ahead of each follower.
    board.stats[1].follower = 2;
    add_segment(&mut board, 3, 5, 3, 1);
    add_segment(&mut board, 2, 5, -1, 2);
    // Block the forward, both perpendicular, and behind tiles so the head
    // stops with `StepX = StepY = 0` (SRC/ELEMENTS.PAS:215-241).
    set_tile(&mut board, 6, 5, E_SOLID, 0x0F);
    set_tile(&mut board, 5, 4, E_SOLID, 0x0F);
    set_tile(&mut board, 5, 6, E_SOLID, 0x0F);
    set_tile(&mut board, 4, 5, E_SOLID, 0x0F);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(2);

    engine.tick_stat(1).unwrap();

    // The old head position becomes a segment; the tail becomes the new head.
    assert_eq!(engine.tile(5, 5).unwrap().element, E_CENTIPEDE_SEGMENT);
    assert_eq!(engine.tile(3, 5).unwrap().element, E_CENTIPEDE_SEGMENT);
    assert_eq!(engine.tile(2, 5).unwrap().element, E_CENTIPEDE_HEAD);

    // The swap loop visits stat 1 then stat 2 and stops at the tail (stat 3):
    // stat 1: follower := old leader (-1), leader := 2
    // stat 2: follower := old leader (1), leader := 3
    // stat 3: follower := leader (2), leader unchanged
    let stats = &engine.board().stats;
    assert_eq!(stats[1].follower, -1);
    assert_eq!(stats[1].leader, 2);
    assert_eq!(stats[2].follower, 1);
    assert_eq!(stats[2].leader, 3);
    assert_eq!(stats[3].follower, 2);
    assert_eq!(stats[3].leader, 2);
}

// Reference: the swap loop runs only while `Follower > 0`, so a lone head with
// no follower still rewrites `Follower := Leader` and keeps its
// `E_CENTIPEDE_HEAD` tile at the collapsed position (SRC/ELEMENTS.PAS:247-254).
#[test]
fn centipede_head_collapse_keeps_a_lone_head_tile() {
    let mut board = board_with_player(1, 1);
    add_head(&mut board, 5, 5, 1, 0, 0, 0);
    set_tile(&mut board, 6, 5, E_SOLID, 0x0F);
    set_tile(&mut board, 5, 4, E_SOLID, 0x0F);
    set_tile(&mut board, 5, 6, E_SOLID, 0x0F);
    set_tile(&mut board, 4, 5, E_SOLID, 0x0F);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(2);

    engine.tick_stat(1).unwrap();

    // The head tile is replaced with a segment and then restored to a head by
    // the final assignment at the same stat.
    assert_eq!(engine.tile(5, 5).unwrap().element, E_CENTIPEDE_HEAD);
    let stat = &engine.board().stats[1];
    assert_eq!(stat.leader, -1);
    assert_eq!(stat.follower, -1);
}

// Reference: when the head steps onto the player and `Follower <> -1`, the
// follower's tile becomes `E_CENTIPEDE_HEAD` and inherits the head's step
// before `BoardAttack` removes the head (SRC/ELEMENTS.PAS:255-262).
#[test]
fn centipede_head_collision_promotes_a_follower() {
    let mut board = board_with_player(5, 5);
    // The fixture sets a message-timer tile at the player position; replace it
    // so the head's forward tile is `E_PLAYER` (SRC/ELEMENTS.PAS:255).
    set_tile(&mut board, 5, 5, E_PLAYER, 0x1F);
    add_head(&mut board, 4, 5, 1, 0, 0, 0);
    // The follower is the stat behind the head in the chain.
    add_segment(&mut board, 3, 5, -1, 1);
    board.stats[1].follower = 2;
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(3, 5).unwrap().element, E_CENTIPEDE_HEAD);
    // `BoardAttack` removes stat 1, shifting the follower from index 2 to 1.
    assert_eq!(engine.board().stats[1].step_x, 1);
    assert_eq!(engine.board().stats[1].step_y, 0);
    // The head still attacks the player after the promotion
    // (SRC/ELEMENTS.PAS:262).
    assert_eq!(engine.info().health, 90);
}

// Reference: the promotion gate is `Follower <> -1`, not `Follower <> 1`
// (SRC/ELEMENTS.PAS:256). A follower with stat id 1 must still be promoted
// when the head sits at a later index.
#[test]
fn centipede_head_collision_promotes_follower_one() {
    let mut board = board_with_player(5, 5);
    // The fixture sets a message-timer tile at the player position; replace it
    // so the head's forward tile is `E_PLAYER` (SRC/ELEMENTS.PAS:255).
    set_tile(&mut board, 5, 5, E_PLAYER, 0x1F);
    // Stat 1 is the follower segment; stat 2 is the head that attacks.
    add_segment(&mut board, 3, 5, -1, 2);
    add_head(&mut board, 4, 5, 1, 0, 0, 0);
    board.stats[2].follower = 1;
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);

    engine.tick_stat(2).unwrap();

    assert_eq!(engine.tile(3, 5).unwrap().element, E_CENTIPEDE_HEAD);
    assert_eq!(engine.board().stats[1].step_x, 1);
    assert_eq!(engine.board().stats[1].step_y, 0);
    assert_eq!(engine.info().health, 90);
}

// Reference: the swap loop requires `Follower > 0`; a crafted `Follower = 0`
// stops it, so the head stays at its own position and stat 0 (the player) is
// never touched (SRC/ELEMENTS.PAS:247-254).
#[test]
fn centipede_head_collapse_ignores_a_zero_follower() {
    let mut board = board_with_player(1, 1);
    // The fixture sets a message-timer tile at the player position; replace it
    // so the player tile is observable.
    set_tile(&mut board, 1, 1, E_PLAYER, 0x1F);
    add_head(&mut board, 5, 5, 1, 0, 0, 0);
    board.stats[1].follower = 0;
    set_tile(&mut board, 6, 5, E_SOLID, 0x0F);
    set_tile(&mut board, 5, 4, E_SOLID, 0x0F);
    set_tile(&mut board, 5, 6, E_SOLID, 0x0F);
    set_tile(&mut board, 4, 5, E_SOLID, 0x0F);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(2);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(5, 5).unwrap().element, E_CENTIPEDE_HEAD);
    assert_eq!(engine.tile(1, 1).unwrap().element, E_PLAYER);
    let stat = &engine.board().stats[1];
    assert_eq!(stat.leader, -1);
    assert_eq!(stat.follower, -1);
}

// Reference: after `MoveStat`, a head with no follower discovers a leaderless
// `E_CENTIPEDE_SEGMENT` at `(tx - ix, ty - iy)`, the tile behind its old
// position, attaches it with `Leader`, `P1`, `P2`, and the step delta
// `tx - Follower.X` / `ty - Follower.Y`, then moves it onto the old head tile
// (SRC/ELEMENTS.PAS:270-302). A horizontal head moving right from `(5, 5)`
// probes `(4, 5)` first.
#[test]
fn centipede_head_discovers_the_segment_behind_it() {
    let mut board = board_with_player(1, 1);
    add_head(&mut board, 5, 5, 1, 0, 0, 0);
    add_segment(&mut board, 4, 5, -1, -1);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);
    let engine = tick_stat_bounded(engine, 1);

    assert_eq!(engine.tile(6, 5).unwrap().element, E_CENTIPEDE_HEAD);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_CENTIPEDE_SEGMENT);
    assert_eq!(engine.tile(4, 5).unwrap().element, E_EMPTY);
    let stats = &engine.board().stats;
    assert_eq!(stats[1].follower, 2);
    assert_eq!(stats[2].leader, 1);
    assert_eq!((stats[2].x, stats[2].y), (5, 5));
    assert_eq!((stats[2].step_x, stats[2].step_y), (1, 0));
}

// Reference: the second discovery probe is `(tx - iy, ty - ix)`
// (SRC/ELEMENTS.PAS:281-284). For a horizontal head moving right from
// `(5, 5)` that is `(5, 4)`, the tile above the old position.
#[test]
fn centipede_head_discovers_the_segment_above_it() {
    let mut board = board_with_player(1, 1);
    add_head(&mut board, 5, 5, 1, 0, 0, 0);
    add_segment(&mut board, 5, 4, -1, -1);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);
    let engine = tick_stat_bounded(engine, 1);

    assert_eq!(engine.tile(6, 5).unwrap().element, E_CENTIPEDE_HEAD);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_CENTIPEDE_SEGMENT);
    assert_eq!(engine.tile(5, 4).unwrap().element, E_EMPTY);
    let stats = &engine.board().stats;
    assert_eq!(stats[1].follower, 2);
    assert_eq!(stats[2].leader, 1);
    assert_eq!((stats[2].x, stats[2].y), (5, 5));
    assert_eq!((stats[2].step_x, stats[2].step_y), (0, 1));
}

// Reference: the third discovery probe is `(tx + iy, ty + ix)`
// (SRC/ELEMENTS.PAS:285-288). For a horizontal head moving right from
// `(5, 5)` that is `(5, 6)`, the tile below the old position.
#[test]
fn centipede_head_discovers_the_segment_below_it() {
    let mut board = board_with_player(1, 1);
    add_head(&mut board, 5, 5, 1, 0, 0, 0);
    add_segment(&mut board, 5, 6, -1, -1);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);
    let engine = tick_stat_bounded(engine, 1);

    assert_eq!(engine.tile(6, 5).unwrap().element, E_CENTIPEDE_HEAD);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_CENTIPEDE_SEGMENT);
    assert_eq!(engine.tile(5, 6).unwrap().element, E_EMPTY);
    let stats = &engine.board().stats;
    assert_eq!(stats[1].follower, 2);
    assert_eq!(stats[2].leader, 1);
    assert_eq!((stats[2].x, stats[2].y), (5, 5));
    assert_eq!((stats[2].step_x, stats[2].step_y), (0, -1));
}

// Reference: the first probe uses both deltas as subtractions,
// `(tx - ix, ty - iy)` (SRC/ELEMENTS.PAS:277-280). For a vertical head moving
// down from `(5, 5)` that is `(5, 4)`; `ty + iy` would probe the head's new
// tile at `(5, 6)`.
#[test]
fn centipede_head_discovers_the_segment_behind_a_vertical_head() {
    let mut board = board_with_player(1, 1);
    add_head(&mut board, 5, 5, 0, 1, 0, 0);
    add_segment(&mut board, 5, 4, -1, -1);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);
    let engine = tick_stat_bounded(engine, 1);

    assert_eq!(engine.tile(5, 6).unwrap().element, E_CENTIPEDE_HEAD);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_CENTIPEDE_SEGMENT);
    assert_eq!(engine.tile(5, 4).unwrap().element, E_EMPTY);
    let stats = &engine.board().stats;
    assert_eq!(stats[1].follower, 2);
    assert_eq!(stats[2].leader, 1);
    assert_eq!((stats[2].x, stats[2].y), (5, 5));
    assert_eq!((stats[2].step_x, stats[2].step_y), (0, 1));
}

// Reference: the second probe is `(tx - iy, ty - ix)`
// (SRC/ELEMENTS.PAS:281-284). For a vertical head moving down from `(5, 5)`
// that is `(4, 5)`; `tx + iy` would probe `(6, 5)`.
#[test]
fn centipede_head_discovers_the_segment_left_of_a_vertical_head() {
    let mut board = board_with_player(1, 1);
    add_head(&mut board, 5, 5, 0, 1, 0, 0);
    add_segment(&mut board, 4, 5, -1, -1);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);
    let engine = tick_stat_bounded(engine, 1);

    assert_eq!(engine.tile(5, 6).unwrap().element, E_CENTIPEDE_HEAD);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_CENTIPEDE_SEGMENT);
    assert_eq!(engine.tile(4, 5).unwrap().element, E_EMPTY);
    let stats = &engine.board().stats;
    assert_eq!(stats[1].follower, 2);
    assert_eq!(stats[2].leader, 1);
    assert_eq!((stats[2].x, stats[2].y), (5, 5));
    assert_eq!((stats[2].step_x, stats[2].step_y), (1, 0));
}

// Reference: the third probe is `(tx + iy, ty + ix)`
// (SRC/ELEMENTS.PAS:285-288). For a vertical head moving down from `(5, 5)`
// that is `(6, 5)`; `tx - iy` would probe `(4, 5)` and `tx * iy` would probe
// `(5, 5)`.
#[test]
fn centipede_head_discovers_the_segment_right_of_a_vertical_head() {
    let mut board = board_with_player(1, 1);
    add_head(&mut board, 5, 5, 0, 1, 0, 0);
    add_segment(&mut board, 6, 5, -1, -1);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);
    let engine = tick_stat_bounded(engine, 1);

    assert_eq!(engine.tile(5, 6).unwrap().element, E_CENTIPEDE_HEAD);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_CENTIPEDE_SEGMENT);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_EMPTY);
    let stats = &engine.board().stats;
    assert_eq!(stats[1].follower, 2);
    assert_eq!(stats[2].leader, 1);
    assert_eq!((stats[2].x, stats[2].y), (5, 5));
    assert_eq!((stats[2].step_x, stats[2].step_y), (-1, 0));
}

// Reference: the discovery branch runs only `if Follower < 0`
// (SRC/ELEMENTS.PAS:276). An already attached head must keep its follower and
// not adopt a leaderless segment sitting on a probe tile.
#[test]
fn centipede_head_does_not_discover_for_an_attached_follower() {
    let mut board = board_with_player(1, 1);
    add_head(&mut board, 5, 5, 1, 0, 0, 0);
    add_segment(&mut board, 4, 5, -1, 1);
    board.stats[1].follower = 2;
    // A leaderless segment on the second probe would be adopted by the `>`
    // mutant, which enters discovery for every follower.
    add_segment(&mut board, 5, 4, -1, -1);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(6, 5).unwrap().element, E_CENTIPEDE_HEAD);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_CENTIPEDE_SEGMENT);
    let stats = &engine.board().stats;
    assert_eq!(stats[1].follower, 2);
    assert_eq!((stats[2].x, stats[2].y), (5, 5));
    assert_eq!(stats[2].leader, 1);
    // The unused segment is never attached or moved.
    assert_eq!((stats[3].x, stats[3].y), (5, 4));
    assert_eq!(stats[3].leader, -1);
}

// Reference: `Follower = 0` is not `< 0`, so the discovery branch is skipped
// and the leaderless segment behind the head is not adopted
// (SRC/ELEMENTS.PAS:276). The chain then reaches stat 0, which has no follower
// and no discoverable segment at its own tile (SRC/ELEMENTS.PAS:270-302).
#[test]
fn centipede_head_does_not_discover_for_a_zero_follower() {
    let mut board = board_with_player(1, 1);
    // The fixture sets a message-timer tile at the player position; replace it
    // so the player tile is observable.
    set_tile(&mut board, 1, 1, E_PLAYER, 0x1F);
    add_head(&mut board, 5, 5, 1, 0, 0, 0);
    board.stats[1].follower = 0;
    add_segment(&mut board, 4, 5, -1, -1);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(6, 5).unwrap().element, E_CENTIPEDE_HEAD);
    let stats = &engine.board().stats;
    assert_eq!(stats[1].follower, 0);
    assert_eq!((stats[2].x, stats[2].y), (4, 5));
    assert_eq!(stats[2].leader, -1);
    assert_eq!(engine.tile(4, 5).unwrap().element, E_CENTIPEDE_SEGMENT);
    assert_eq!(engine.tile(1, 1).unwrap().element, E_PLAYER);
}

// Reference: the walk is `repeat ... until statId = -1`
// (SRC/ELEMENTS.PAS:270-302), so a `Follower = 0` continues into stat 0 (the
// player) and attaches that stat's follower. A head that stops at 0 would
// leave stat 2 untouched.
#[test]
fn centipede_head_walks_past_a_zero_follower_to_stat_zero() {
    let mut board = board_with_player(2, 1);
    board.stats[0].step_x = 1;
    board.stats[0].step_y = 0;
    board.stats[0].follower = 2;
    add_head(&mut board, 5, 5, 1, 0, 0, 0);
    board.stats[1].follower = 0;
    add_segment(&mut board, 10, 10, -1, -1);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(6, 5).unwrap().element, E_CENTIPEDE_HEAD);
    let stats = &engine.board().stats;
    assert_eq!(stats[1].follower, 0);
    // Stat 0 moves stat 2 to `(player.x - step_x, player.y - step_y)`.
    assert_eq!(stats[2].leader, 0);
    assert_eq!((stats[2].x, stats[2].y), (1, 1));
    assert_eq!(engine.tile(1, 1).unwrap().element, E_CENTIPEDE_SEGMENT);
}

/// Runs one stat tick on a worker thread and fails if it does not finish.
/// The reference `repeat ... until statId = -1` chain walk
/// (SRC/ELEMENTS.PAS:270-302) always terminates for a linear follower chain;
/// a mutant that re-links or stalls the chain can spin forever, which the
/// bounded wait turns into a test failure.
fn tick_stat_bounded(mut engine: Engine, stat_id: usize) -> Engine {
    let (sender, receiver) = std::sync::mpsc::channel();
    let _worker = std::thread::spawn(move || {
        let result = engine.tick_stat(stat_id);
        let _ = sender.send((result.is_ok(), engine));
    });
    match receiver.recv_timeout(std::time::Duration::from_secs(5)) {
        Ok((ok, engine)) => {
            assert!(ok, "tick_stat returned an error");
            engine
        }
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            // A hung tick cannot be joined, and a leaked spinning thread would
            // keep the test process alive past the mutation-run timeout. Exit
            // the process with a failure so the hang is recorded as caught.
            eprintln!("tick_stat did not terminate");
            std::process::exit(1);
        }
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            panic!("tick_stat panicked on the worker thread");
        }
    }
}

// Reference: the attachment block is `if Follower > 0`
// (SRC/ELEMENTS.PAS:292), so a crafted `Follower = 0` must not attach stat 0
// (the player), inherit the head's P1/P2, or move the player onto the head's
// old tile. The player is off the head's row; the column gate is entered but
// `P1 = 0` keeps it false, so the head keeps its step.
#[test]
fn centipede_head_does_not_attach_the_player_for_a_zero_follower() {
    let mut board = board_with_player(5, 10);
    // The fixture leaves a message-timer tile at the player position; replace
    // it so the player tile is observable.
    set_tile(&mut board, 5, 10, E_PLAYER, 0x1F);
    // A distinctive step pins that the attachment branch never touches stat 0.
    board.stats[0].step_x = 1;
    board.stats[0].step_y = 0;
    add_head(&mut board, 5, 5, 1, 0, 0, 0);
    board.stats[1].follower = 0;
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(6, 5).unwrap().element, E_CENTIPEDE_HEAD);
    assert_eq!(
        (engine.board().stats[0].x, engine.board().stats[0].y),
        (5, 10)
    );
    assert_eq!(engine.tile(5, 10).unwrap().element, E_PLAYER);
    let player = &engine.board().stats[0];
    assert_eq!(player.leader, -1);
    assert_eq!(player.follower, -1);
    assert_eq!((player.step_x, player.step_y), (1, 0));
    assert_eq!(engine.board().stats[1].follower, 0);
}

// Reference: after discovery, the follower gets `Leader := statId`,
// `P1 := P1`, `P2 := P2`, and the step deltas `tx - Follower.X` /
// `ty - Follower.Y` before `MoveStat(Follower, tx, ty)`
// (SRC/ELEMENTS.PAS:292-298). A segment above the head at `(5, 4)` yields
// `(0, 1)`: the sum would be `(10, 9)` and the quotient `(1, 1)`.
#[test]
fn centipede_head_attachment_uses_step_deltas() {
    let mut board = board_with_player(1, 1);
    add_head(&mut board, 5, 5, 1, 0, 4, 0);
    add_segment(&mut board, 5, 4, -1, -1);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);

    engine.tick_stat(1).unwrap();

    let stats = &engine.board().stats;
    assert_eq!(stats[1].follower, 2);
    assert_eq!(stats[2].leader, 1);
    assert_eq!(stats[2].p1, 4);
    assert_eq!(stats[2].p2, 0);
    assert_eq!((stats[2].x, stats[2].y), (5, 5));
    assert_eq!((stats[2].step_x, stats[2].step_y), (0, 1));
}

// Reference: the chain walk attaches each follower with the `tx`/`ty` of the
// stat ahead of it, moves it onto that tile, and advances `statId := Follower`
// until `statId = -1` (SRC/ELEMENTS.PAS:292-302). A three-stat chain must
// terminate and shift every segment one tile forward.
#[test]
fn centipede_head_chain_walk_terminates() {
    let mut board = board_with_player(1, 1);
    add_head(&mut board, 5, 5, 1, 0, 0, 0);
    board.stats[1].follower = 2;
    add_segment(&mut board, 4, 5, 3, 1);
    add_segment(&mut board, 3, 5, -1, 2);
    let mut engine = Engine::from_board(board, common::world_info());
    engine.state_mut().rng = Rng::new(1);
    let engine = tick_stat_bounded(engine, 1);

    assert_eq!(engine.tile(6, 5).unwrap().element, E_CENTIPEDE_HEAD);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_CENTIPEDE_SEGMENT);
    assert_eq!(engine.tile(4, 5).unwrap().element, E_CENTIPEDE_SEGMENT);
    assert_eq!(engine.tile(3, 5).unwrap().element, E_EMPTY);
    let stats = &engine.board().stats;
    assert_eq!(stats[1].follower, 2);
    assert_eq!(stats[2].leader, 1);
    assert_eq!((stats[2].x, stats[2].y), (5, 5));
    assert_eq!((stats[2].step_x, stats[2].step_y), (1, 0));
    assert_eq!(stats[3].leader, 2);
    assert_eq!((stats[3].x, stats[3].y), (4, 5));
    assert_eq!((stats[3].step_x, stats[3].step_y), (1, 0));
}
