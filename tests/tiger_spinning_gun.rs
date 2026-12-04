// Reference-cited tests for the tiger/spinning-gun shot-gate arithmetic REAL
// GAPs in `docs/spec/mutation-triage.md`. Expectations come from
// `reference/reconstruction-of-zzt/SRC`.

use zzt_port::engine::{E_SPINNING_GUN, E_TIGER, Engine, Rng};

mod common;
use common::{add_stat, board_with_player, stat, world_info};

/// Places the player two columns left of the shooter on the same row, so the
/// vertical shot probe fails and the horizontal fallback fires
/// (`SRC/ELEMENTS.PAS:114-122`, `:428-438`). `Random` is the shared Turbo Pascal
/// LCG seeded by `Randomize` (`SRC/ZZT.PAS:146`).
fn shooter_engine(element: u8, cycle: i16, p1: u8, p2: u8, seed: u32) -> Engine {
    let mut board = board_with_player(3, 5);
    add_stat(&mut board, 5, 5, element, stat(5, 5, cycle, p1, p2));
    let mut engine = Engine::from_board(board, world_info());
    engine.state_mut().rng = Rng::new(seed);
    engine
}

/// Places the player in the shooter's column four rows up, so the vertical
/// (first) shot probe is within `Difference(X, ...) <= 2` while the horizontal
/// fallback's row distance is above two (`SRC/ELEMENTS.PAS:114`, `:121`,
/// `:428`, `:435`).
fn column_shooter_engine(element: u8, cycle: i16, p1: u8, p2: u8, seed: u32) -> Engine {
    let mut board = board_with_player(5, 1);
    add_stat(&mut board, 5, 5, element, stat(5, 5, cycle, p1, p2));
    let mut engine = Engine::from_board(board, world_info());
    engine.state_mut().rng = Rng::new(seed);
    engine
}

/// Places the player one column right and two rows up, so the vertical (first)
/// shot succeeds and the horizontal fallback is also within two rows
/// (`SRC/ELEMENTS.PAS:114-122`, `:428-438`).
fn diagonal_shooter_engine(element: u8, cycle: i16, p1: u8, p2: u8, seed: u32) -> Engine {
    let mut board = board_with_player(6, 3);
    add_stat(&mut board, 5, 5, element, stat(5, 5, cycle, p1, p2));
    let mut engine = Engine::from_board(board, world_info());
    engine.state_mut().rng = Rng::new(seed);
    engine
}

/// Counts enemy projectiles by their `P1` shot-source tag
/// (`SHOT_SOURCE_ENEMY`, `SRC/ELEMENTS.PAS:115`, `:429`). A fired shot adds a
/// stat at the target tile (`SRC/GAME.PAS:1248-1265`).
fn enemy_shot_count(engine: &Engine) -> usize {
    engine
        .board()
        .stats
        .iter()
        .filter(|stat| stat.p1 == 1)
        .count()
}

// Reference: `ElementTigerTick` fires when `(Random(10) * 3) <= (P2 mod $80)`
// (`SRC/ELEMENTS.PAS:113`). Seed 10 draws `Random(10) = 3`, so `3 * 3 = 9` is
// above `P2 mod $80 = 8` and the reference fires nothing. The `* -> +` mutant
// tests `3 + 3 = 6`, the `* -> /` mutant tests `3 / 3 = 1`, and the `% -> +`
// mutant tests `9 <= 8 + $80`; all three fire a bullet.
#[test]
fn tiger_shot_gate_multiplies_the_draw_by_three() {
    let mut engine = shooter_engine(E_TIGER, 2, 0, 8, 10);

    engine.tick_stat(1).unwrap();

    assert_eq!(enemy_shot_count(&engine), 0);
}

// Reference: the tiger threshold is `P2 mod $80` (`SRC/ELEMENTS.PAS:113`), so
// `P2 = $80` yields a threshold of zero. Seed 10 draws `Random(10) = 3`, and
// `3 * 3 = 9` is above zero, so the reference fires nothing. The `% -> +`
// mutant computes `$80 + $80 = $100` and fires a star.
#[test]
fn tiger_shot_gate_uses_the_low_seven_bits_of_p2() {
    let mut engine = shooter_engine(E_TIGER, 2, 0, 0x80, 10);

    engine.tick_stat(1).unwrap();

    assert_eq!(enemy_shot_count(&engine), 0);
}

// Positive control for the fixture: seed 0 draws `Random(10) = 0`, so
// `(0 * 3) <= 8` holds (`SRC/ELEMENTS.PAS:113`) and the horizontal fallback
// fires a bullet at the empty tile between the tiger and the player
// (`:114-122`, `SRC/GAME.PAS:1248-1265`).
#[test]
fn tiger_fires_when_the_scaled_draw_fits_the_threshold() {
    let mut engine = shooter_engine(E_TIGER, 2, 0, 8, 0);

    engine.tick_stat(1).unwrap();

    assert_eq!(enemy_shot_count(&engine), 1);
}

// Reference: the tiger's first shot fires only when
// `Difference(X, Board.Stats[0].X) <= 2` (`SRC/ELEMENTS.PAS:114`); the second
// axis is tried only when the first shot missed (`:120-122`). The player shares
// the tiger's column but is four rows away, so the reference fires the vertical
// shot. The `<= -> >` mutant rejects the aligned axis, and the row distance is
// above two, so it fires nothing.
#[test]
fn tiger_first_shot_requires_a_column_within_two() {
    let mut engine = column_shooter_engine(E_TIGER, 2, 0, 8, 0);

    engine.tick_stat(1).unwrap();

    assert_eq!(enemy_shot_count(&engine), 1);
}

// Reference: `ElementSpinningGunTick` fires when
// `Random(9) < (P2 mod $80)` (`SRC/ELEMENTS.PAS:426`). Seed 11 draws
// `Random(9) = 3`, exactly equal to `P2 mod $80 = 3`, which the strict `<`
// rejects. The `< -> <=` mutant accepts equality and fires a bullet.
#[test]
fn spinning_gun_shot_gate_is_strict_at_the_draw_boundary() {
    let mut engine = shooter_engine(E_SPINNING_GUN, 3, 9, 3, 11);

    engine.tick_stat(1).unwrap();

    assert_eq!(enemy_shot_count(&engine), 0);
}

// Reference: the spinning-gun threshold is `P2 mod $80`
// (`SRC/ELEMENTS.PAS:426`), so `P2 = $80` yields a threshold of zero. Seed 11
// draws `Random(9) = 3`, which the strict `<` rejects. The `% -> +` mutant
// computes `$80 + $80 = $100` and fires a star.
#[test]
fn spinning_gun_shot_gate_uses_the_low_seven_bits_of_p2() {
    let mut engine = shooter_engine(E_SPINNING_GUN, 3, 9, 0x80, 11);

    engine.tick_stat(1).unwrap();

    assert_eq!(enemy_shot_count(&engine), 0);
}

// Reference: the spinning gun's first shot fires only when
// `Difference(X, Board.Stats[0].X) <= 2` (`SRC/ELEMENTS.PAS:428`); the second
// axis is tried only when the first shot missed (`:434-436`). The player shares
// the gun's column but is four rows away, so the reference fires the vertical
// shot. The `<= -> >` mutant rejects the aligned axis, and the row distance is
// above two, so it fires nothing.
#[test]
fn spinning_gun_first_shot_requires_a_column_within_two() {
    let mut engine = column_shooter_engine(E_SPINNING_GUN, 3, 9, 3, 10);

    engine.tick_stat(1).unwrap();

    assert_eq!(enemy_shot_count(&engine), 1);
}

// Positive control for the fixture: seed 10 draws `Random(9) = 2`, so
// `2 < 3` holds (`SRC/ELEMENTS.PAS:426`), `Random(9) <= P1 = 9` holds
// (`:427`), and the horizontal fallback fires a bullet
// (`:428-438`, `SRC/GAME.PAS:1248-1265`).
#[test]
fn spinning_gun_fires_when_the_draw_is_below_the_threshold() {
    let mut engine = shooter_engine(E_SPINNING_GUN, 3, 9, 3, 10);

    engine.tick_stat(1).unwrap();

    assert_eq!(enemy_shot_count(&engine), 1);
}

// Reference: the tiger's second axis is tried only when the first shot missed
// (`if not shot`, `SRC/ELEMENTS.PAS:120`). Seed 0 draws `Random(10) = 0`, so
// `(0 * 3) <= 8` fires the vertical shot at (5, 4). The player is two rows up
// and one column right, so the horizontal fallback would also be within two
// rows. The reference fires exactly one bullet; the `&& -> ||` mutant fires the
// second shot in the same tick (`:121-122`).
#[test]
fn tiger_first_shot_suppresses_the_fallback() {
    let mut engine = diagonal_shooter_engine(E_TIGER, 2, 0, 8, 0);

    engine.tick_stat(1).unwrap();

    assert_eq!(enemy_shot_count(&engine), 1);
}

// Reference: the spinning gun's second axis is tried only when the first shot
// missed (`if not shot`, `SRC/ELEMENTS.PAS:434`). Seed 0 draws `Random(9) = 0`
// for both gates, so `0 < 8` (`:426`) and `0 <= P1 = 9` (`:427`) pass and the
// vertical shot at (5, 4) succeeds. The player is two rows up and one column
// right, so the horizontal fallback would also be within two rows. The
// reference fires exactly one bullet; the `&& -> ||` mutant fires the second
// shot in the same tick (`:435-436`).
#[test]
fn spinning_gun_first_shot_suppresses_the_fallback() {
    let mut engine = diagonal_shooter_engine(E_SPINNING_GUN, 3, 9, 8, 0);

    engine.tick_stat(1).unwrap();

    assert_eq!(enemy_shot_count(&engine), 1);
}
