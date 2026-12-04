// Reference-cited tests for the ruffian REAL GAP groups in
// `docs/spec/mutation-triage.md`. Expectations come from `ElementRuffianTick`
// (`reference/reconstruction-of-zzt/SRC/ELEMENTS.PAS:131-163`), with
// `CalcDirectionSeek` (`SRC/GAME.PAS:1284-1299`), `CalcDirectionRnd`
// (`SRC/GAME.PAS:1274-1282`), and `Signum` (`SRC/GAME.PAS:1073-1081`). The
// reference `Random(n)` returns `0..n-1`; the seed fixes the Turbo Pascal LCG
// sequence, so each comment names the draws that drive the expected branch.

use zzt_port::engine::{E_BOULDER, E_PLAYER, E_RUFFIAN, E_SOLID, Engine, Rng};

mod common;
use common::{add_stat, board_with_player, set_tile, stat, world_info};

fn ruffian_engine(seed: u32, x: u8, y: u8, step_x: i16, step_y: i16, p1: u8, p2: u8) -> Engine {
    let mut board = board_with_player(1, 1);
    let mut ruffian = stat(x, y, 1, p1, p2);
    ruffian.step_x = step_x;
    ruffian.step_y = step_y;
    add_stat(&mut board, x, y, E_RUFFIAN, ruffian);
    let mut engine = Engine::from_board(board, world_info());
    engine.state_mut().rng = Rng::new(seed);
    engine
}

fn ruffian_position(engine: &Engine) -> (u8, u8) {
    (engine.board().stats[1].x, engine.board().stats[1].y)
}

fn ruffian_step(engine: &Engine) -> (i16, i16) {
    (
        engine.board().stats[1].step_x,
        engine.board().stats[1].step_y,
    )
}

// Reference: a ruffian with `(StepX = 0) and (StepY = 0)` rolls a new direction
// when `(P2 + 8) <= Random(17)` (SRC/ELEMENTS.PAS:134-139); the idle branch sets
// the step but does not move the stat in the same tick. With `P2 = 0`, seed 15
// draws `Random(17) = 8` (turn), `Random(9) = 4`, and `P1 = 0` fails the
// intelligence roll, so `CalcDirectionRnd` draws `Random(3) = 2` and yields
// `deltaX = 1` (SRC/GAME.PAS:1276). The ruffian stays at (5, 5) with step (1, 0).
#[test]
fn ruffian_stopped_rolls_a_direction() {
    let mut engine = ruffian_engine(15, 5, 5, 0, 0, 0, 0);

    engine.tick_stat(1).unwrap();

    assert_eq!(ruffian_position(&engine), (5, 5));
    assert_eq!(ruffian_step(&engine), (1, 0));
}

// Reference: a ruffian already stepping takes the else branch and moves to
// `X + StepX, Y + StepY` when the target is walkable (SRC/ELEMENTS.PAS:146-154).
// It is unaligned with the player at (1, 1), so the seek gate at :142 does not
// fire; seed 15's post-move `Random(17) = 8` stops it after moving down.
#[test]
fn ruffian_vertically_stepping_moves_instead_of_rolling() {
    let mut engine = ruffian_engine(15, 5, 5, 0, 1, 0, 0);

    engine.tick_stat(1).unwrap();

    assert_eq!(ruffian_position(&engine), (5, 6));
    assert_eq!(ruffian_step(&engine), (0, 0));
}

// Reference: the idle turn gate is `(P2 + 8) <= Random(17)`
// (SRC/ELEMENTS.PAS:135), so equality turns. With `P2 = 1`, seed 17 draws
// `Random(17) = 9`; `P1 = 0` fails the intelligence roll and
// `CalcDirectionRnd` draws `Random(3) = 2`, setting step (1, 0) without moving.
#[test]
fn ruffian_idle_turn_at_the_threshold() {
    let mut engine = ruffian_engine(17, 5, 5, 0, 0, 0, 1);

    engine.tick_stat(1).unwrap();

    assert_eq!(ruffian_position(&engine), (5, 5));
    assert_eq!(ruffian_step(&engine), (1, 0));
}

// Reference: `(P2 + 8) <= Random(17)` is false when the draw is below the
// threshold, so the idle ruffian keeps step (0, 0) (SRC/ELEMENTS.PAS:135). With
// `P2 = 0`, seed 10 draws `Random(17) = 5`.
#[test]
fn ruffian_idle_does_not_turn_below_the_threshold() {
    let mut engine = ruffian_engine(10, 5, 5, 0, 0, 0, 0);

    engine.tick_stat(1).unwrap();

    assert_eq!(ruffian_position(&engine), (5, 5));
    assert_eq!(ruffian_step(&engine), (0, 0));
}

// Reference: the idle intelligence roll is `if P1 >= Random(9)` then seek else
// random (SRC/ELEMENTS.PAS:136-139). With `P1 = 8`, seed 29 draws
// `Random(17) = 15` (turn) and `Random(9) = 0`, so the seek branch runs; the
// ruffian is at (5, 5) and the player at (1, 1), and `Random(2) = 1` leaves
// `deltaX = 0`, so `Signum(1 - 5) = -1` sets step (0, -1).
#[test]
fn ruffian_intelligence_roll_selects_seek() {
    let mut engine = ruffian_engine(29, 5, 5, 0, 0, 8, 0);

    engine.tick_stat(1).unwrap();

    assert_eq!(ruffian_position(&engine), (5, 5));
    assert_eq!(ruffian_step(&engine), (0, -1));
}

// Reference: a stepping ruffian re-seeks only when it shares the player's row
// or column and the random gate passes (SRC/ELEMENTS.PAS:142). The ruffian at
// (5, 5) is unaligned with the player at (1, 1), so it keeps step (1, 0) and
// moves right to (6, 5); seed 1's post-move `Random(17) = 0` keeps the step.
#[test]
fn ruffian_unaligned_stepper_keeps_its_step() {
    let mut engine = ruffian_engine(1, 5, 5, 1, 0, 8, 0);

    engine.tick_stat(1).unwrap();

    assert_eq!(ruffian_position(&engine), (6, 5));
    assert_eq!(ruffian_step(&engine), (1, 0));
}

// Reference: the alignment term is `(Y = Board.Stats[0].Y) or
// (X = Board.Stats[0].X)` (SRC/ELEMENTS.PAS:142). The ruffian shares the
// player's column, so the seek runs; with `Random(9) = 0` the gate passes, and
// `CalcDirectionSeek` turns step (0, 1) into (0, -1) (SRC/GAME.PAS:1289-1293),
// moving the ruffian up to (5, 4). The post-move `Random(17) = 3` is below the
// `P2 + 8` threshold, so the step survives (SRC/ELEMENTS.PAS:151-154).
#[test]
fn ruffian_aligned_stepper_seeks_on_the_shared_column() {
    let mut board = board_with_player(5, 1);
    let mut ruffian = stat(5, 5, 1, 8, 0);
    ruffian.step_y = 1;
    add_stat(&mut board, 5, 5, E_RUFFIAN, ruffian);
    let mut engine = Engine::from_board(board, world_info());
    engine.state_mut().rng = Rng::new(1);

    engine.tick_stat(1).unwrap();

    assert_eq!(ruffian_position(&engine), (5, 4));
    assert_eq!(ruffian_step(&engine), (0, -1));
}

// Reference: the forward tile is `Board.Tiles[X + StepX][Y + StepY]`
// (SRC/ELEMENTS.PAS:146). A wall one row below the ruffian blocks it, so the
// else branch clears the step (SRC/ELEMENTS.PAS:155-158). Probing the tile
// above instead would move the ruffian up into empty space.
#[test]
fn ruffian_forward_probe_uses_the_step_row() {
    let mut board = board_with_player(1, 1);
    let mut ruffian = stat(5, 5, 1, 0, 0);
    ruffian.step_x = 0;
    ruffian.step_y = 1;
    add_stat(&mut board, 5, 5, E_RUFFIAN, ruffian);
    set_tile(&mut board, 5, 6, E_SOLID, 0x0F);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(ruffian_position(&engine), (5, 5));
    assert_eq!(ruffian_step(&engine), (0, 0));
}

// Reference: after a successful move, `(P2 + 8) <= Random(17)` clears the step
// (SRC/ELEMENTS.PAS:150-154), so equality stops. With `P2 = 0`, seed 15 draws
// `Random(17) = 8` after the ruffian moves right to (6, 5).
#[test]
fn ruffian_post_move_rest_at_the_threshold() {
    let mut engine = ruffian_engine(15, 5, 5, 1, 0, 0, 0);

    engine.tick_stat(1).unwrap();

    assert_eq!(ruffian_position(&engine), (6, 5));
    assert_eq!(ruffian_step(&engine), (0, 0));
}

// Reference: the same `(P2 + 8) <= Random(17)` gate keeps the step when the
// draw is below the threshold (SRC/ELEMENTS.PAS:151). With `P2 = 0`, seed 10
// draws `Random(17) = 5` after the ruffian moves right to (6, 5).
#[test]
fn ruffian_post_move_keeps_stepping_below_the_threshold() {
    let mut engine = ruffian_engine(10, 5, 5, 1, 0, 0, 0);

    engine.tick_stat(1).unwrap();

    assert_eq!(ruffian_position(&engine), (6, 5));
    assert_eq!(ruffian_step(&engine), (1, 0));
}

// Round 0 audit A1. Reference: `ElementRuffianTick` calls `BoardAttack` in the
// `E_PLAYER` branch and then leaves the `with Board.Stats[statId]` block without
// assigning `StepX`/`StepY` (`SRC/ELEMENTS.PAS:146-159`). `BoardAttack` calls
// `DamageStat`, which removes the ruffian and shifts later stats
// (`SRC/GAME.PAS:1224-1234`, `927-969`). The port instead writes
// `stats[stat_id].step_x/y` unconditionally after the branch
// (`src/engine/mod.rs:2400-2401`), so a removed last-index ruffian panics.
// DOS keeps reading the stale record slot; the visible DOS behavior is that the
// ruffian is gone and no other stat is touched.
#[test]
fn energized_ruffian_attack_on_the_last_stat_does_not_panic() {
    let mut board = board_with_player(1, 1);
    // `board_with_player` writes the message-timer element on the player cell;
    // this fixture needs a real `E_PLAYER` tile for `BoardAttack`.
    set_tile(&mut board, 1, 1, E_PLAYER, 0x1F);
    let mut ruffian = stat(2, 1, 1, 0, 0);
    ruffian.step_x = -1;
    add_stat(&mut board, 2, 1, E_RUFFIAN, ruffian);

    let mut engine = Engine::from_board(board, world_info());
    engine.state_mut().info.energizer_ticks = 100;

    engine.tick().expect("ruffian tick");

    assert_eq!(engine.board().stats.len(), 1);
    assert_eq!(engine.tile(1, 1).unwrap().element, E_PLAYER);
}

// Round 0 audit A1, second consequence. The reference does not write
// `StepX`/`StepY` after `BoardAttack` (`SRC/ELEMENTS.PAS:146-159`), so the stat
// that shifts into the removed ruffian's slot keeps its own step. The port's
// unconditional write (`src/engine/mod.rs:2400-2401`) overwrites it. A
// cycle-0 sentinel stat is used so the only possible writer is the ruffian path.
#[test]
fn ruffian_attack_does_not_overwrite_the_shifted_stat_step() {
    let mut board = board_with_player(1, 1);
    set_tile(&mut board, 1, 1, E_PLAYER, 0x1F);
    let mut ruffian = stat(2, 1, 1, 0, 0);
    ruffian.step_x = -1;
    add_stat(&mut board, 2, 1, E_RUFFIAN, ruffian);
    let mut sentinel = stat(5, 5, 0, 0, 0);
    sentinel.step_x = 1;
    sentinel.step_y = 0;
    add_stat(&mut board, 5, 5, E_BOULDER, sentinel);

    let mut engine = Engine::from_board(board, world_info());
    engine.state_mut().info.energizer_ticks = 100;

    engine.tick().expect("ruffian tick");

    let shifted = &engine.board().stats[1];
    assert_eq!((shifted.step_x, shifted.step_y), (1, 0));
}
