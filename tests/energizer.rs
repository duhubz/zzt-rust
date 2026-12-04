// Reference-cited tests for the energizer countdown boundary in
// `docs/spec/mutation-triage.md`. Expectations come from `ElementPlayerTick`
// (`SRC/ELEMENTS.PAS:1470-1478`): the countdown decrements only while
// `EnergizerTicks > 0`, so a zero countdown stays zero.

use std::fs;
use std::path::PathBuf;

use zzt_port::engine::Engine;
use zzt_port::world::parse_world;

mod common;
use common::{board_with_player, world_info};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "zzt-port-energizer-it-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

// Reference: `ElementPlayerTick` decrements `EnergizerTicks` only inside
// `if World.Info.EnergizerTicks > 0` (`SRC/ELEMENTS.PAS:1470-1471`). At zero the
// reference leaves the field at zero; the `> -> >=` mutant decrements it to
// -1, which the reference never produces.
#[test]
fn energizer_countdown_stays_zero_at_the_boundary() {
    let mut engine = Engine::from_board(board_with_player(1, 1), world_info());
    engine.state_mut().info.energizer_ticks = 0;

    engine.tick().expect("energizer boundary tick");
    assert_eq!(
        engine.info().energizer_ticks,
        0,
        "the reference does not decrement a zero energizer countdown"
    );

    engine.tick().expect("second energizer boundary tick");
    assert_eq!(
        engine.info().energizer_ticks,
        0,
        "the countdown must remain zero across later cycles"
    );
}

// Reference: `EnergizerTicks` is part of `World.Info`, which `WorldSave`
// serializes verbatim (`SRC/GAME.PAS:763-801`). A save taken after the boundary
// tick must therefore record zero; the `> -> >=` mutant records -1.
#[test]
fn zero_energizer_countdown_saves_unchanged() {
    let dir = temp_dir("save-zero");
    let mut engine = Engine::from_board(board_with_player(1, 1), world_info());
    engine.state_mut().info.energizer_ticks = 0;

    engine.tick().expect("energizer boundary tick");

    let path = dir.join("BOUNDARY.SAV");
    engine.save_game(&path).expect("save game");
    let bytes = fs::read(&path).expect("read saved game");
    let saved = parse_world(&bytes).expect("saved game parses");

    assert_eq!(
        saved.info.energizer_ticks, 0,
        "the reference save keeps a zero energizer countdown"
    );

    let _ = fs::remove_dir_all(&dir);
}
