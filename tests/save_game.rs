//! Integration coverage for runtime-state save (`.SAV`).
//!
//! Reference: `BoardClose` + `WorldSave` (`GAME.PAS:152-213`, `763-801`),
//! `GameWorldSave` with `.SAV` (`GAME.PAS:815-827`), and the `R` restore entry
//! `GameWorldLoad('.SAV')` -> `WorldLoad`/`BoardOpen` -> `BoardChange` ->
//! `GamePlayLoop(true)`, which does not call `BoardEnter` (`GAME.PAS:1659-1665`,
//! `270-276`, `1416-1509`; ADR 0063).

use std::fs;
use std::path::PathBuf;

use zzt_port::editor::Editor;
use zzt_port::engine::{E_OBJECT, E_PLAYER, Engine, PlayerMove};
use zzt_port::world::parse_world;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "zzt-port-save-game-it-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn demo_world() -> zzt_port::world::World {
    let data = fs::read("tests/fixtures/DEMO.ZZT").expect("read DEMO.ZZT");
    parse_world(&data).expect("parse DEMO.ZZT")
}

#[test]
fn saved_game_round_trips_runtime_state() {
    let dir = temp_dir("roundtrip");
    let world = demo_world();
    let mut engine = Engine::new(&world).expect("engine from DEMO");

    let start = engine.player_position();
    let mut position = start;
    for delta in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        if engine.move_player(delta.0, delta.1) == PlayerMove::Moved {
            position = engine.player_position();
            break;
        }
    }
    assert_ne!(position, start, "DEMO board 0 needs a walkable neighbor");
    // A timed board keeps the board clock observable after the round trip.
    engine.state_mut().board.info.time_limit_sec = 30;

    {
        let info = &mut engine.state_mut().info;
        info.health = 42;
        info.score = 1234;
        info.ammo = 7;
        info.gems = 3;
        info.keys[2] = true;
        info.torches = 2;
        info.torch_ticks = 150;
        info.energizer_ticks = 25;
        info.board_time_sec = 9;
        info.board_time_hsec = 950;
        info.flags[0].assign("PICKED");
    }

    let path = dir.join("SAVED.SAV");
    engine.save_game(&path).expect("save game");

    let bytes = fs::read(&path).expect("read saved game");
    // WorldInfo starts at file offset 4; IsSave is WorldInfo offset 260
    // (`docs/spec/world-format.md`).
    assert_eq!(bytes[4 + 260], 1, "saved game sets IsSave");

    let saved = parse_world(&bytes).expect("saved game parses");
    assert!(saved.info.is_save);
    assert_eq!(saved.info.current_board, engine.info().current_board);
    assert_eq!(saved.info.score, 1234);
    assert_eq!(saved.info.board_time_sec, 9);
    assert_eq!(saved.info.board_time_hsec, 950);
    assert_eq!(saved.boards.len(), world.boards.len());
    assert_eq!(saved.trailing, world.trailing);

    // BoardClose only rewrites the live board; other boards stay as loaded.
    let current = engine.info().current_board as usize;
    for (index, (saved_board, original)) in saved.boards.iter().zip(world.boards.iter()).enumerate()
    {
        if index == current {
            continue;
        }
        assert_eq!(saved_board.name, original.name, "board {index} name");
        assert_eq!(saved_board.tiles, original.tiles, "board {index} tiles");
        assert_eq!(saved_board.info, original.info, "board {index} info");
        assert_eq!(saved_board.stats, original.stats, "board {index} stats");
        assert_eq!(
            saved_board.trailing, original.trailing,
            "board {index} trailing"
        );
    }

    let mut loaded = Engine::load_game(&path).expect("load saved game");
    assert_eq!(loaded.player_position(), position);
    assert_eq!(
        loaded.tile(position.0, position.1).map(|tile| tile.element),
        Some(E_PLAYER)
    );
    assert_eq!(loaded.board().tiles, engine.board().tiles);

    let info = loaded.info();
    assert_eq!(info.health, 42);
    assert_eq!(info.score, 1234);
    assert_eq!(info.ammo, 7);
    assert_eq!(info.gems, 3);
    assert!(info.keys[2]);
    assert_eq!(info.torches, 2);
    assert_eq!(info.torch_ticks, 150);
    assert_eq!(info.energizer_ticks, 25);
    assert_eq!(info.flags[0].as_bytes(), b"PICKED");
    assert_eq!(info.current_board, engine.info().current_board);

    // Restore (`GameWorldLoad('.SAV')` -> `BoardChange` -> `GamePlayLoop(true)`)
    // does not call `BoardEnter` (`SRC/GAME.PAS:1659-1665`, `270-276`,
    // `1307-1319`), so the saved start position and board clock are preserved.
    let saved_board = &saved.boards[engine.info().current_board as usize];
    assert_eq!(
        loaded.board().info.start_player_x,
        saved_board.info.start_player_x
    );
    assert_eq!(
        loaded.board().info.start_player_y,
        saved_board.info.start_player_y
    );
    assert_eq!(info.board_time_sec, 9);

    // `BoardTimeHsec` is the DOS wall-clock timestamp of the last board-clock
    // fire (`SRC/GAMEVARS.PAS:121-122`, `SRC/SOUNDS.PAS:168-178`). The `.SAV`
    // keeps the same two-byte integer, and restore does not reset it, so the
    // timestamp survives and the runtime clock resumes from its phase (DIV-093,
    // ADR 0055).
    assert_eq!(info.board_time_hsec, 950);
    loaded.advance_board_time(99);
    assert_eq!(loaded.info().board_time_sec, 9);
    assert_eq!(loaded.info().board_time_hsec, 950);
    loaded.advance_board_time(1);
    assert_eq!(loaded.info().board_time_sec, 10);
    assert_eq!(loaded.info().board_time_hsec, 1050);

    assert_eq!(loaded.objects().len(), engine.objects().len());
    for (loaded_object, saved_object) in loaded.objects().iter().zip(engine.objects()) {
        assert_eq!(loaded_object.x, saved_object.x);
        assert_eq!(loaded_object.y, saved_object.y);
        assert_eq!(loaded_object.alive, saved_object.alive);
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn saved_game_restores_runtime_object_program_state() {
    let dir = temp_dir("oop-state");
    let mut world = demo_world();
    // DEMO's current board has no object stats; board 5 contains one.
    let current = 5usize;
    world.info.current_board = current as i16;
    let board = &mut world.boards[current];
    let stat_id = (1..board.stats.len())
        .find(|&index| {
            let stat = &board.stats[index];
            let (x, y) = (stat.x as usize, stat.y as usize);
            x >= 1 && y >= 1 && board.tiles[y - 1][x - 1].element == E_OBJECT
        })
        .expect("DEMO's current board has an object");
    board.stats[stat_id].data =
        b"@Saver\r:TOUCH\r#ZAP TOUCH\r#END\r:TOUCH\r#SET LATE\r#END\r".to_vec();
    board.stats[stat_id].data_pos = 0;
    board.stats[stat_id].shared_from = None;

    let mut engine = Engine::new(&world).expect("engine from DEMO");
    engine.tick_stat(stat_id).expect("tick object");
    let expected = engine
        .object(stat_id)
        .expect("runtime object")
        .program
        .clone();
    assert!(
        expected.windows(7).any(|window| window == b"\r'TOUCH"),
        "#ZAP must mark the first TOUCH label"
    );

    let path = dir.join("OOP.SAV");
    engine.save_game(&path).expect("save game");

    let bytes = fs::read(&path).expect("read saved game");
    let saved = parse_world(&bytes).expect("saved game parses");
    let saved_stat = &saved.boards[current].stats[stat_id];
    assert_eq!(saved_stat.data, expected);
    assert_eq!(
        saved_stat.data_pos,
        i16::try_from(engine.object(stat_id).unwrap().position).unwrap()
    );

    let loaded = Engine::load_game(&path).expect("load saved game");
    let loaded_object = loaded.object(stat_id).expect("object reloads");
    assert_eq!(loaded_object.program, expected);
    assert_eq!(
        loaded_object.position,
        engine.object(stat_id).unwrap().position
    );
    assert_eq!(
        loaded_object
            .labels
            .iter()
            .filter(|label| label.name == "TOUCH")
            .count(),
        1,
        "the zapped TOUCH label loads as a comment"
    );
    assert!(loaded_object.labels.iter().all(|label| label.enabled));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn saved_games_are_refused_by_the_editor() {
    let dir = temp_dir("editor");
    let world = demo_world();
    let engine = Engine::new(&world).expect("engine from DEMO");
    let path = dir.join("SAVED.SAV");
    engine.save_game(&path).expect("save game");

    // Reference: EDITOR.PAS:621-624 refuses saved games.
    let editor = Editor::open(&path).expect("editor opens");
    assert_eq!(editor.notice.as_deref(), Some("can not edit a saved game"));

    let _ = fs::remove_dir_all(&dir);
}
