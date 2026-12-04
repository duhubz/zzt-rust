//! Process-session handoff harness (ADR 0064).
//!
//! These tests drive the editor handoff without a terminal: the editor opens
//! the live `World`, edits it, and the session rebuilds the engine from that
//! in-memory world while carrying the reference process globals.

use std::fs;
use std::path::{Path, PathBuf};

use zzt_port::editor::{EditorError, board_create, world_create};
use zzt_port::engine::{E_EMPTY, Engine};
use zzt_port::session::SessionState;
use zzt_port::world::{Tile, serialize_world};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("zzt-port-session-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

// C1/R2-1: leaving the editor with "N" leaves the edited `World` in memory,
/// and `GameTitleLoop` plays the edited board (`SRC/EDITOR.PAS:925-937`,
/// `SRC/GAME.PAS:1650-1654`). The port used to re-read the disk file and play
/// the file's board.
#[test]
fn editor_quit_keeps_in_memory_edits_and_plays_the_edited_board() {
    let mut world = world_create();
    world.info.name.assign("Live");
    world.boards[0].name.assign("Title screen");
    world.boards.push(board_create());
    world.boards[1].name.assign("Second");
    let engine = Engine::new(&world).expect("build engine");
    let mut session = SessionState::new(engine);

    let edited = Tile {
        element: E_EMPTY,
        color: 0x0E,
    };
    let mut editor = session.open_editor(Some(Path::new("LIVE.ZZT")));
    editor.select_board(1).expect("switch boards");
    editor.world.boards[1].tiles[1][1] = edited;
    editor.was_modified = true;
    // Quitting with "N" does not save and does not discard the edit.
    session
        .resume_from_editor(&editor)
        .expect("resume edited world");

    assert_eq!(session.engine().info().current_board, 1);
    assert_eq!(session.engine().board().tiles[1][1], edited);
    assert_eq!(session.engine().board().name.as_bytes(), b"Second");
}

// C2/R2-5: the editor round trip carries `RandSeed`, speed, sound, debug, the
// save name, `PlayerDirX/Y`, the message flags, and the foreground counter;
// only `InitElementsGame` resets the player glyph (`SRC/EDITOR.PAS:935-937`).
#[test]
fn editor_round_trip_carries_process_globals() {
    let world = world_create();
    let mut engine = Engine::new(&world).expect("build engine");
    engine.seed_rng(12345);
    engine.set_tick_speed(6);
    engine.state_mut().player_character = 1;
    let mut session = SessionState::new(engine);
    session.set_sound_enabled(false);
    session.set_debug_enabled(true);
    session.set_player_dir(1, 0);
    session.set_saved_game_name("RUN2");

    let editor = session.open_editor(None);
    assert!(
        editor.debug_enabled,
        "the editor sees the live DebugEnabled"
    );
    session
        .resume_from_editor(&editor)
        .expect("resume edited world");

    assert_eq!(session.rng().seed(), 12345);
    assert_eq!(session.tick_speed(), 6);
    assert!(!session.sound_enabled());
    assert!(session.debug_enabled());
    assert_eq!(session.saved_game_name(), "RUN2");
    assert_eq!(session.player_dir(), Some((1, 0)));
    assert_eq!(
        session.player_character(),
        2,
        "InitElementsGame resets the glyph"
    );
    assert_eq!(session.engine().rng_seed(), 12345);
    assert_eq!(session.engine().player_dir(), Some((1, 0)));
    assert_eq!(session.engine().player_character(), 2);
    assert!(!session.engine().state().sound_enabled);
    assert!(session.engine().debug_enabled());
}

// T7-2: `SavedBoardFileName` is a process global (`SRC/ZZT.PAS:169`); it
// persists across editor entries instead of resetting to TEMP.
#[test]
fn saved_board_file_name_persists_across_editor_opens() {
    let engine = Engine::new(&world_create()).expect("build engine");
    let mut session = SessionState::new(engine);

    let mut editor = session.open_editor(None);
    editor.saved_board_file_name = "FOO".to_string();
    session
        .resume_from_editor(&editor)
        .expect("resume edited world");

    let next = session.open_editor(None);
    assert_eq!(next.saved_board_file_name, "FOO");
}

// DIV-069/O4-6: the editor `L` load keeps `DebugEnabled` and allows a `.SAV`
// or `SECRET` world when debug is on (`SRC/EDITOR.PAS:736-749`).
#[test]
fn editor_load_allows_a_saved_game_when_debug_is_enabled() {
    let dir = temp_dir("editor-load-debug");
    let saved_path = dir.join("RUN1.SAV");
    let mut saved = world_create();
    saved.info.is_save = true;
    fs::write(&saved_path, serialize_world(&saved).expect("serialize")).expect("write saved game");

    let engine = Engine::new(&world_create()).expect("build engine");
    let mut session = SessionState::new(engine);
    session.set_debug_enabled(true);
    let mut editor = session.open_editor(None);
    editor
        .load(&saved_path)
        .expect("debug allows the saved game");
    assert!(editor.world.info.is_save);

    session.set_debug_enabled(false);
    let mut editor = session.open_editor(None);
    assert!(matches!(
        editor.load(&saved_path),
        Err(EditorError::SavedGame)
    ));

    let _ = fs::remove_dir_all(dir);
}

// C4/R2-9: `SavedGameFileName` is a process global (`SRC/ZZT.PAS:168`) and is
// carried across editor handoffs rather than reset to SAVED.
#[test]
fn saved_game_name_survives_the_editor_handoff() {
    let engine = Engine::new(&world_create()).expect("build engine");
    let mut session = SessionState::new(engine);
    session.set_saved_game_name("RUN1");

    let editor = session.open_editor(None);
    session
        .resume_from_editor(&editor)
        .expect("resume edited world");

    assert_eq!(session.saved_game_name(), "RUN1");
}

// ADR 0064 amendment (2026-12-02, A10-8): a failed audio device probe persists
// in `SessionState` across TUI/editor handoffs so the device is probed at most
// once per process.
#[test]
fn audio_probe_failure_survives_the_editor_handoff() {
    let engine = Engine::new(&world_create()).expect("build engine");
    let mut session = SessionState::new(engine);
    assert!(!session.audio_probe_failed());

    session.set_audio_probe_failed(true);
    let editor = session.open_editor(None);
    session
        .resume_from_editor(&editor)
        .expect("resume edited world");

    assert!(session.audio_probe_failed());
}
