// Reference-cited tests for the direction-selection REAL GAP groups in
// `docs/spec/mutation-triage.md`. Expectations come from `CalcDirectionRnd`
// (`reference/reconstruction-of-zzt/SRC/GAME.PAS:1274-1282`),
// `CalcDirectionSeek` (`SRC/GAME.PAS:1284-1299`), and `Signum`
// (`SRC/GAME.PAS:1073-1081`). `ElementLionTick` (`SRC/ELEMENTS.PAS:85-100`)
// calls the random helper at `:91` when `P1 < Random(10)` and the seek helper
// at `:93` otherwise, then moves to `X + deltaX, Y + deltaY` (`:95-96`).

use zzt_port::engine::{E_LION, Engine, Rng};

mod common;
use common::{add_stat, board_with_player, stat, world_info};

// The seed fixes the Turbo Pascal `Random` sequence used by the reference
// (`Random` is the shared LCG, seeded by `Randomize` at `SRC/ZZT.PAS:146`).
// The draws named in each test are computed from that recurrence; the
// direction expectation itself comes from `SRC/GAME.PAS:1274-1299`.
fn lion_engine(seed: u32, p1: u8, energizer_ticks: i16) -> Engine {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 5, 5, E_LION, stat(5, 5, 2, p1, 0));
    let mut info = world_info();
    info.energizer_ticks = energizer_ticks;
    let mut engine = Engine::from_board(board, info);
    engine.state_mut().rng = Rng::new(seed);
    engine
}

fn lion_position(engine: &Engine) -> (u8, u8) {
    (engine.board().stats[1].x, engine.board().stats[1].y)
}

// Reference: `CalcDirectionRnd` sets `deltaX := Random(3) - 1`
// (SRC/GAME.PAS:1276) and only draws the vertical component when `deltaX = 0`
// (:1278-1281). With `P1 = 0`, `Random(10) = 2` selects the random helper
// (SRC/ELEMENTS.PAS:90-91); `Random(3) = 2` yields `(1, 0)`, so the lion at
// (5, 5) steps to (6, 5).
#[test]
fn lion_random_direction_steps_right() {
    let mut engine = lion_engine(7, 0, 0);

    engine.tick_stat(1).unwrap();

    assert_eq!(lion_position(&engine), (6, 5));
}

// Reference: `Random(3) = 0` yields `deltaX = -1` (SRC/GAME.PAS:1276), and the
// non-zero horizontal component leaves `deltaY = 0` (:1278-1281). The lion
// steps left to (4, 5).
#[test]
fn lion_random_direction_steps_left() {
    let mut engine = lion_engine(5, 0, 0);

    engine.tick_stat(1).unwrap();

    assert_eq!(lion_position(&engine), (4, 5));
}

// Reference: `Random(3) = 1` yields `deltaX = 0`, so the vertical component is
// drawn as `Random(2) * 2 - 1` (SRC/GAME.PAS:1276-1281). `Random(2) = 1`
// yields `deltaY = 1`; the lion steps down to (5, 6).
#[test]
fn lion_random_direction_steps_down() {
    let mut engine = lion_engine(9, 0, 0);

    engine.tick_stat(1).unwrap();

    assert_eq!(lion_position(&engine), (5, 6));
}

// Reference: the same vertical draw with `Random(2) = 0` yields `deltaY = -1`
// (SRC/GAME.PAS:1279); the lion steps up to (5, 4).
#[test]
fn lion_random_direction_steps_up() {
    let mut engine = lion_engine(4, 0, 0);

    engine.tick_stat(1).unwrap();

    assert_eq!(lion_position(&engine), (5, 4));
}

// Reference: `CalcDirectionSeek` seeks horizontally when
// `Random(2) < 1 or Board.Stats[0].Y = y` (SRC/GAME.PAS:1289). With
// `P1 = 10` the lion always seeks (`SRC/ELEMENTS.PAS:90-93`); the player is at
// (1, 1), the lion at (5, 5), and `Random(2) = 0` opens the horizontal branch.
// `Signum(1 - 5) = -1` (:1073-1081, :1290) moves the lion left to (4, 5); the
// non-zero `deltaX` skips the vertical branch (:1292-1293).
#[test]
fn lion_seek_steps_toward_the_player_on_a_zero_draw() {
    let mut engine = lion_engine(4, 10, 0);

    engine.tick_stat(1).unwrap();

    assert_eq!(lion_position(&engine), (4, 5));
}

// Reference: when the random gate fails and the player does not share the
// lion's row, `deltaX` stays zero and
// `deltaY := Signum(Board.Stats[0].Y - y)` (SRC/GAME.PAS:1289-1293). The lion
// is at (5, 5), the player at (1, 1), and `Random(2) = 1`; `Signum(1 - 5) = -1`
// steps it up to (5, 4).
#[test]
fn lion_seek_steps_vertically_when_the_random_gate_fails() {
    let mut engine = lion_engine(1, 10, 0);

    engine.tick_stat(1).unwrap();

    assert_eq!(lion_position(&engine), (5, 4));
}

// Reference: while `World.Info.EnergizerTicks > 0`, `CalcDirectionSeek`
// negates both deltas (SRC/GAME.PAS:1295-1298), so the seek becomes a flee.
// With `Random(2) = 0` the horizontal chase is `deltaX = -1`; the energizer
// inverts it to `+1`, moving the lion right to (6, 5).
#[test]
fn lion_seek_flees_right_while_energized() {
    let mut engine = lion_engine(4, 10, 1);

    engine.tick_stat(1).unwrap();

    assert_eq!(lion_position(&engine), (6, 5));
}

// Reference: with `Random(2) = 1` the seek is vertical (`deltaY = -1`), and
// `SRC/GAME.PAS:1295-1298` negates it to `+1` while energized. The lion flees
// down to (5, 6).
#[test]
fn lion_seek_flees_down_while_energized() {
    let mut engine = lion_engine(1, 10, 1);

    engine.tick_stat(1).unwrap();

    assert_eq!(lion_position(&engine), (5, 6));
}
