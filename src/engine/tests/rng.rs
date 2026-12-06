use super::*;

// Reference: Turbo Pascal 5.5's `Random` (`ZZT.EXE` 3.2 `1BE1:1150`) is the
// 32-bit LCG `RandSeed := RandSeed * 134775813 + 1`, followed by
// `(RandSeed >> 16) mod Range` (the TP 5.5 `System` unit's `Random`; the
// reference calls it at `SRC/ELEMENTS.PAS:90`, `:220-221`,
// `SRC/GAME.PAS:1276-1289`, and `SRC/OOP.PAS:143-158`). The expected values
// were computed independently from that recurrence, not with `Rng`.
#[test]
fn sequence_matches_the_turbo_pascal_lcg() {
    let mut rng = Rng::new(12345);
    let ranges = [10, 3, 2, 17, 9, 7, 100, 1500];
    let expected = [4, 0, 1, 3, 2, 1, 33, 697];
    for (range, value) in ranges.into_iter().zip(expected) {
        assert_eq!(rng.next(range), value, "Random({range})");
    }
}

// Reference: `RandSeed` is a 32-bit value with no zero special case; a seed of
// 0 starts the sequence at `1`. The reference itself `Randomize`s the seed, so
// this pins the recurrence, not the startup seed (DIV-104).
#[test]
fn zero_seed_is_a_valid_turbo_pascal_seed() {
    let mut rng = Rng::new(0);
    let expected = [0, 6, 9, 6, 6];
    for value in expected {
        assert_eq!(rng.next(10), value);
    }
}

// The reference never calls `Random` with a non-positive range; the guard is a
// port-only safety choice and must not consume the sequence (DIV-104). TP's
// `Random(0)` would still advance the LCG, but that path is unreachable from
// the reference.
#[test]
fn non_positive_ranges_are_safe_and_do_not_advance() {
    let mut rng = Rng::new(12345);
    assert_eq!(rng.next(0), 0);
    assert_eq!(rng.next(-1), 0);
    assert_eq!(rng.next(10), 4);
}

// Reference: `Randomize` seeds `RandSeed` once at process startup
// (`SRC/ZZT.PAS:146`); the port's `--seed`/`Engine::seed_rng` hook forces it
// for tests and traces (DIV-104, ADR 0052 amendment). `CurrentTick :=
// Random(100)` then runs at `GamePlayLoop` entry (`SRC/GAME.PAS:1515`). The
// expected value is computed independently from the TP 5.5 LCG, not with `Rng`.
#[test]
fn seed_rng_sets_the_live_seed_and_the_tick_phase() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    engine.seed_rng(12345);
    assert_eq!(engine.rng_seed(), 12345);

    engine.randomize_tick();
    assert_eq!(engine.state().tick, 54, "first Random(100) for seed 12345");
    assert_ne!(engine.rng_seed(), 12345, "the generator advanced");
}

// Reference: the unpause block sets `CurrentTick := Random(100)`,
// `CurrentStatTicked := Board.StatCount + 1`, and `World.Info.IsSave := true`
// (`SRC/GAME.PAS:1562-1567`); the next completed cycle increments the counter
// (`1584-1586`). The expected values are computed independently from the TP 5.5
// LCG.
#[test]
fn unpause_randomizes_the_tick_and_sets_is_save() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    engine.seed_rng(12345);
    engine.begin_play();
    assert_eq!(engine.state().tick, 54, "first Random(100) for seed 12345");
    assert!(!engine.info().is_save);

    engine.set_tick_input(TickInput {
        delta_x: 1,
        ..TickInput::default()
    });
    engine.unpause();
    assert_eq!(engine.state().tick, 63, "second Random(100) for seed 12345");
    assert!(engine.info().is_save);
    assert_eq!(
        engine.state().tick_input,
        TickInput::default(),
        "the unpausing input is not delivered to the next cycle"
    );

    engine.tick().expect("post-unpause cycle");
    assert_eq!(engine.state().tick, 64);
}
