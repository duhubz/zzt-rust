use std::sync::{Arc, Mutex};

use super::game_flow::FlowAction;
use super::*;
use crate::audio::AudioSink;
use crate::editor::{board_create, world_create};
use crate::engine::{
    E_BEAR, E_BULLET, E_EMPTY, E_GEM, E_MONITOR, E_OBJECT, E_PASSAGE, E_PLAYER, E_SCROLL, E_SOLID,
    E_STAR, E_TRANSPORTER, TickInput, element_def,
};
use crate::sound::{Sequencer, SoundQueueOutput, SoundRequest};
use crate::tui::render::VideoMode;
use crate::world::{
    BOARD_HEIGHT, BOARD_WIDTH, Board, BoardInfo, PascalString, Stat, Tile, World, WorldInfo,
    parse_world, serialize_world,
};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, ModifierKeyCode};
use ratatui::backend::TestBackend;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn demo_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/DEMO.ZZT")
}

fn test_info() -> WorldInfo {
    WorldInfo {
        ammo: 0,
        gems: 0,
        keys: [false; 7],
        keys_raw: [0; 7],
        health: 100,
        current_board: 0,
        torches: 0,
        torch_ticks: 0,
        energizer_ticks: 0,
        unk1: 0,
        score: 0,
        name: PascalString::new("Test"),
        flags: std::array::from_fn(|_| PascalString::new("")),
        board_time_sec: 0,
        board_time_hsec: 0,
        is_save: false,
        is_save_raw: 0,
        padding: [0; 14],
    }
}

fn test_stat(x: u8, y: u8) -> Stat {
    Stat {
        x,
        y,
        step_x: 0,
        step_y: 0,
        cycle: 1,
        p1: 2,
        p2: 0,
        p3: 0,
        follower: 0,
        leader: 0,
        under: Tile::default(),
        data_pointer: [0; 4],
        data_pos: 0,
        data: Vec::new(),
        shared_from: None,
        unk1: [0; 4],
        unk2: [0; 4],
    }
}

fn test_board(name: &str) -> Board {
    let mut board = Board {
        name: PascalString::new(name),
        tiles: [[Tile::default(); BOARD_WIDTH]; BOARD_HEIGHT],
        info: BoardInfo {
            max_shots: 0,
            is_dark: false,
            is_dark_raw: 0,
            neighbor_boards: [0; 4],
            reenter_when_zapped: false,
            reenter_when_zapped_raw: 0,
            message: PascalString::new(""),
            start_player_x: 1,
            start_player_y: 1,
            time_limit_sec: 0,
            padding: [0; 16],
        },
        stats: vec![test_stat(1, 1)],
        trailing: Vec::new(),
    };
    board.tiles[0][0] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    board
}

// Reference: `P` reloads the `.ZZT` when `World.Info.IsSave` is set
// (`GAME.PAS:1636-1645`), so a game over does not start a dead engine.
#[test]
fn p_after_game_over_reloads_the_world_and_starts_paused() {
    let path = demo_path();
    let data = fs::read(&path).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let mut engine = Engine::new(&world).expect("build engine");
    let return_board = engine.info().current_board;
    let mut flow = GameFlow::new(Some(&path), "DEMO", 0);
    let mut menu = TitleMenu::new(Some(&path), "DEMO", return_board);
    let mut screen = Screen::Menu;
    let mut world_path = Some(path.clone());

    assert!(engine.enter_monitor());
    engine.state_mut().info.health = 0;
    engine.state_mut().info.is_save = true;

    let outcome = handle_menu_key(
        None,
        key(KeyCode::Char('p')),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut world_path,
    );
    assert_eq!(outcome, None);
    assert_eq!(screen, Screen::Play);
    assert!(!engine.is_game_over());
    assert!(!engine.is_monitor_mode());
    assert_eq!(engine.info().current_board, return_board);
    assert_eq!(flow.mode(), Mode::Paused);
}

// Reference: SRC/GAME.PAS:1636-1645 skips the `.ZZT` reload when the
// `DebugEnabled` global is set, so `P` keeps the live game. `DebugEnabled`
// is refreshed by `GameDebugPrompt` (`SRC/GAME.PAS:1380`), not by the flag.
#[test]
fn p_keeps_the_live_game_when_debug_enabled() {
    let path = demo_path();
    let data = fs::read(&path).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let mut engine = Engine::new(&world).expect("build engine");
    let return_board = engine.info().current_board;
    let mut flow = GameFlow::new(Some(&path), "DEMO", 0);
    let mut menu = TitleMenu::new(Some(&path), "DEMO", return_board);
    let mut screen = Screen::Menu;
    let mut world_path = Some(path.clone());

    engine.state_mut().info.health = 150;
    engine.state_mut().info.is_save = true;
    engine.debug_command("+DEBUG");
    assert!(engine.debug_enabled());
    assert!(engine.enter_monitor());

    let outcome = handle_menu_key(
        None,
        key(KeyCode::Char('p')),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut world_path,
    );
    assert_eq!(outcome, None);
    assert_eq!(screen, Screen::Play);
    assert_eq!(engine.info().health, 150);
    assert!(!engine.is_monitor_mode());
    assert_eq!(flow.mode(), Mode::Paused);
}

// Reference: `GAME.PAS:1636-1641` skips the `.ZZT` reload when
// `DebugEnabled` is set, even after a game over; `startPlay := true` keeps the
// live game. The port's `P` gate now matches the reference.
#[test]
fn p_after_game_over_with_debug_keeps_the_live_game() {
    let path = demo_path();
    let data = fs::read(&path).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let mut engine = Engine::new(&world).expect("build engine");
    let return_board = engine.info().current_board;
    let mut flow = GameFlow::new(Some(&path), "DEMO", 0);
    let mut menu = TitleMenu::new(Some(&path), "DEMO", return_board);
    let mut screen = Screen::Menu;
    let mut world_path = Some(path.clone());

    engine.state_mut().info.health = 0;
    engine.state_mut().info.is_save = true;
    engine.state_mut().info.score = 4242;
    engine.debug_command("+DEBUG");
    assert!(engine.debug_enabled());
    assert!(engine.enter_monitor());

    let outcome = handle_menu_key(
        None,
        key(KeyCode::Char('p')),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut world_path,
    );
    assert_eq!(outcome, None);
    assert_eq!(
        engine.info().score,
        4242,
        "DOS skips the reload when DebugEnabled is set"
    );
}

// Reference: `P` reloads `World.Info.Name + '.ZZT'` (`SRC/GAME.PAS:1636-1637`),
// not the opened path, so a copied world reloads the internal-name file.
#[test]
fn p_reloads_the_world_from_its_internal_name_not_the_opened_path() {
    let dir = std::env::temp_dir().join(format!("zzt_p_reload_name_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp dir");
    let copy_path = dir.join("COPY.ZZT");
    let original_path = dir.join("ORIGINAL.ZZT");

    let mut world = world_create();
    world.info.name.assign("ORIGINAL");
    world.info.score = 1;
    world.info.is_save = true;
    fs::write(&copy_path, serialize_world(&world).expect("serialize copy")).expect("write copy");
    world.info.score = 999;
    fs::write(
        &original_path,
        serialize_world(&world).expect("serialize original"),
    )
    .expect("write original");

    let mut engine = Engine::new(&world).expect("build engine");
    assert!(engine.enter_monitor());
    let mut flow = GameFlow::new(Some(&copy_path), "ORIGINAL", 0);
    let mut menu = TitleMenu::new(Some(&copy_path), "ORIGINAL", 0);
    let mut screen = Screen::Menu;
    let mut world_path = Some(copy_path.clone());

    let outcome = handle_menu_key(
        None,
        key(KeyCode::Char('p')),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut world_path,
    );
    assert_eq!(outcome, None);
    assert_eq!(engine.info().score, 999, "reload uses ORIGINAL.ZZT");
    assert_eq!(world_path, Some(original_path));

    let _ = fs::remove_dir_all(dir);
}

// DIV-205: the `IsSave`/`DebugEnabled` gate applies to a saved-game path too;
// `P` with debug on plays the live saved game instead of reloading `<Name>.ZZT`.
#[test]
fn p_on_a_saved_game_with_debug_keeps_the_live_game() {
    let path = PathBuf::from("RUN1.SAV");
    let mut engine = Engine::from_board(test_board("Saved"), test_info());
    engine.state_mut().info.health = 100;
    engine.state_mut().info.is_save = true;
    engine.state_mut().info.score = 4242;
    engine.debug_command("+DEBUG");
    assert!(engine.enter_monitor());
    let mut flow = GameFlow::new(Some(&path), "Saved", 0);
    let mut menu = TitleMenu::new(Some(&path), "Saved", 0);
    let mut screen = Screen::Menu;
    let mut world_path = Some(path.clone());

    let outcome = handle_menu_key(
        None,
        key(KeyCode::Char('p')),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut world_path,
    );
    assert_eq!(outcome, None);
    assert_eq!(engine.info().score, 4242);
    assert_eq!(screen, Screen::Play);
}

// The `E` outcome carries the menu's current world path after a `W`/`R` load,
// so `main` opens the editor on the live world instead of a stale path.
#[test]
fn editor_outcome_carries_the_current_menu_world_path() {
    let first = PathBuf::from("FIRST.ZZT");
    let second = PathBuf::from("SECOND.ZZT");
    let mut engine = Engine::from_board(test_board("Second"), test_info());
    let mut flow = GameFlow::new(Some(&second), "SECOND", 0);
    let mut menu = TitleMenu::new(Some(&first), "FIRST", 0);
    menu.set_world(Some(&second), "SECOND", 0);
    let mut screen = Screen::Menu;
    let mut world_path = Some(first);

    let outcome = handle_menu_key(
        None,
        key(KeyCode::Char('e')),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut world_path,
    );
    assert_eq!(
        outcome,
        Some(TuiOutcome::Edit {
            path: Some(second),
            video_mode: VideoMode::Color,
            sound_enabled: true,
        })
    );
}

// Reference: a world's `DEBUG` flag does not set `DebugEnabled`; only
// `GameDebugPrompt` does (`SRC/ZZT.PAS:167`, `SRC/GAME.PAS:1380`), so `P`
// still reloads the `.ZZT` when `IsSave` is set.
#[test]
fn a_world_debug_flag_alone_does_not_keep_the_live_game() {
    let path = demo_path();
    let data = fs::read(&path).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let mut engine = Engine::new(&world).expect("build engine");
    let original_health = engine.info().health;
    let return_board = engine.info().current_board;
    let mut flow = GameFlow::new(Some(&path), "DEMO", 0);
    let mut menu = TitleMenu::new(Some(&path), "DEMO", return_board);
    let mut screen = Screen::Menu;
    let mut world_path = Some(path.clone());

    engine.state_mut().info.health = 150;
    engine.state_mut().info.is_save = true;
    engine.set_flag("DEBUG");
    assert!(!engine.debug_enabled());
    assert!(engine.enter_monitor());

    let outcome = handle_menu_key(
        None,
        key(KeyCode::Char('p')),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut world_path,
    );
    assert_eq!(outcome, None);
    assert_eq!(screen, Screen::Play);
    assert_eq!(engine.info().health, original_health);
    assert!(!engine.debug_enabled());
    assert_eq!(flow.mode(), Mode::Paused);
}

// Reference: `DebugEnabled` is a process-global (`SRC/ZZT.PAS:167`,
// `SRC/GAME.PAS:1380`), so a menu world/saved-game load keeps it.
#[test]
fn loading_a_world_preserves_debug_enabled() {
    let path = demo_path();
    let data = fs::read(&path).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let mut engine = Engine::new(&world).expect("build engine");
    engine.debug_command("+DEBUG");
    assert!(engine.debug_enabled());

    let new_engine = Engine::new(&world).expect("build replacement engine");
    let mut menu = TitleMenu::new(Some(&path), "DEMO", 0);
    let mut world_path = Some(path.clone());
    apply_loaded_engine(
        new_engine,
        &path,
        &mut engine,
        &mut menu,
        &mut world_path,
        false,
        true,
    );
    assert!(engine.debug_enabled());
}

// Reference: `ResetMessageNotShownFlags` runs only in `WorldCreate`
// (`SRC/GAME.PAS:331-335`, `SRC/ELEMENTS.PAS:1503-1516`), so a menu
// world/saved-game load keeps the session flags (ADR 0063).
#[test]
fn loading_a_world_preserves_the_message_not_shown_flags() {
    let path = demo_path();
    let data = fs::read(&path).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let mut engine = Engine::new(&world).expect("build engine");
    let mut flags = engine.state().message_flags();
    flags.ammo = false;
    flags.hint_torch = false;
    engine.state_mut().set_message_flags(flags);

    let new_engine = Engine::new_without_initial_hint(&world).expect("build replacement engine");
    let mut menu = TitleMenu::new(Some(&path), "DEMO", 0);
    let mut world_path = Some(path.clone());
    apply_loaded_engine(
        new_engine,
        &path,
        &mut engine,
        &mut menu,
        &mut world_path,
        false,
        false,
    );
    assert_eq!(engine.state().message_flags(), flags);
}

// Reference: a menu `.ZZT` load does not call `BoardEnter`, so it must not show
// the dark-room hint; `P` shows it once through `BoardEnter` when the session
// flag is set, and `W` enters the monitor without it
// (`SRC/GAME.PAS:1620-1687`, `1307-1319`; ADR 0063).
#[test]
fn dark_world_loads_show_at_most_one_hint() {
    let mut board = test_board("Dark");
    board.info.is_dark = true;
    let world = World {
        info: test_info(),
        boards: vec![board],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let path = std::path::PathBuf::from("DARK.ZZT");

    // `P` with the session hint flag consumed: no hint, and no duplicate from
    // `Engine::new`'s initial hint.
    let mut old = Engine::new_without_initial_hint(&world).unwrap();
    let mut flags = old.state().message_flags();
    flags.hint_torch = false;
    old.state_mut().set_message_flags(flags);
    let new_engine = Engine::new_without_initial_hint(&world).unwrap();
    let mut menu = TitleMenu::new(Some(&path), "DARK", 0);
    let mut world_path = Some(path.clone());
    apply_loaded_engine(
        new_engine,
        &path,
        &mut old,
        &mut menu,
        &mut world_path,
        true,
        false,
    );
    assert!(old.board().info.message.is_empty());
    assert!(!old.has_message_timer());
    assert!(old.state().messages.is_empty());

    // `P` with the flag set: `BoardEnter` shows exactly one hint.
    let mut flags = old.state().message_flags();
    flags.hint_torch = true;
    old.state_mut().set_message_flags(flags);
    let new_engine = Engine::new_without_initial_hint(&world).unwrap();
    apply_loaded_engine(
        new_engine,
        &path,
        &mut old,
        &mut menu,
        &mut world_path,
        true,
        false,
    );
    assert_eq!(old.state().messages.len(), 1);
    assert!(old.has_message_timer());

    // `W` enters the monitor without a hint.
    let mut flags = old.state().message_flags();
    flags.hint_torch = true;
    old.state_mut().set_message_flags(flags);
    let new_engine = Engine::new_without_initial_hint(&world).unwrap();
    apply_loaded_engine(
        new_engine,
        &path,
        &mut old,
        &mut menu,
        &mut world_path,
        false,
        false,
    );
    assert!(old.board().info.message.is_empty());
    assert!(!old.has_message_timer());
}

// Reference: `ElementDefs[E_PLAYER].Character` is a process-global initialized
// once by `InitElementDefs` (`SRC/ELEMENTS.PAS:1578`) and toggled by every
// `ElementPlayerTick` (`SRC/ELEMENTS.PAS:1322-1336`). `WorldLoad` does not call
// `InitElementsGame` (`SRC/GAME.PAS:691-761`), so loading a second world
// carries the glyph instead of resetting it to `#2`.
#[test]
fn loading_a_second_world_preserves_the_player_glyph() {
    let demo = demo_path();
    let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ENTRY.ZZT");

    let mut engine = load_engine_with_progress(&demo, |_| {}).expect("load DEMO");
    // An energized player tick toggles the process-global to `#1`.
    engine.state_mut().info.energizer_ticks = 10;
    engine.tick().expect("energized player tick");
    assert_eq!(engine.player_character(), 1);

    let new_engine = load_engine_with_progress(&entry, |_| {}).expect("load ENTRY");
    assert_eq!(
        new_engine.player_character(),
        2,
        "a fresh engine starts at the InitElementDefs default"
    );

    let mut menu = TitleMenu::new(Some(&entry), "ENTRY", 0);
    let mut world_path = Some(entry.clone());
    apply_loaded_engine(
        new_engine,
        &entry,
        &mut engine,
        &mut menu,
        &mut world_path,
        false,
        true,
    );
    assert_eq!(engine.player_character(), 1);

    // The carried glyph is drawn on the first frame after the load; the first
    // player tick resets it (`SRC/ELEMENTS.PAS:1334-1338`).
    let (x, y) = engine.player_position();
    assert_eq!(
        render::tile_glyph(&engine, (x - 1) as u16, (y - 1) as u16),
        cp437_char(1)
    );
    engine.tick().expect("first tick after load");
    assert_eq!(engine.player_character(), 2);
}

// Reference: `PlayerDirX/Y` is a process-global reset only by
// `InitEditorStatSettings` on `WorldCreate` (`SRC/ELEMENTS.PAS:1966-1970`,
// `SRC/GAME.PAS:334`); `WorldLoad` does not reset it (`SRC/GAME.PAS:691-761`),
// so a menu world load carries the last direction.
#[test]
fn loading_a_second_world_preserves_the_player_direction() {
    let demo = demo_path();
    let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ENTRY.ZZT");

    let mut engine = load_engine_with_progress(&demo, |_| {}).expect("load DEMO");
    engine.set_player_dir(1, 0);
    assert_eq!(engine.player_dir(), Some((1, 0)));

    let new_engine = load_engine_with_progress(&entry, |_| {}).expect("load ENTRY");
    assert_eq!(
        new_engine.player_dir(),
        None,
        "a fresh engine starts at (0, 0)"
    );

    let mut menu = TitleMenu::new(Some(&entry), "ENTRY", 0);
    let mut world_path = Some(entry.clone());
    apply_loaded_engine(
        new_engine,
        &entry,
        &mut engine,
        &mut menu,
        &mut world_path,
        false,
        true,
    );
    assert_eq!(engine.player_dir(), Some((1, 0)));
}

// Reference: `WorldLoad` does not draw the RNG; `GamePlayLoop` entry runs
// `CurrentTick := Random(100)` once (`SRC/GAME.PAS:1515`). A menu `W` load now
// leaves the draw to `enter_monitor` (DIV-104).
#[test]
fn loading_a_world_consumes_one_tick_randomization_in_dos() {
    let demo = demo_path();
    let entry = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ENTRY.ZZT");
    let mut engine = load_engine_with_progress(&demo, |_| {}).expect("load DEMO");
    engine.seed_rng(12345);

    let new_engine = load_engine_with_progress(&entry, |_| {}).expect("load ENTRY");
    let mut menu = TitleMenu::new(Some(&entry), "ENTRY", 0);
    let mut world_path = Some(entry.clone());
    apply_loaded_engine(
        new_engine,
        &entry,
        &mut engine,
        &mut menu,
        &mut world_path,
        false,
        true,
    );
    assert!(engine.enter_monitor());

    // Seed 12345's first `Random(100)` is 54; the second is 63 (computed
    // independently from the TP 5.5 LCG, not with `Rng`).
    assert_eq!(
        engine.state().tick,
        54,
        "DOS draws once on the GamePlayLoop entry"
    );
}

// Reference: `.ZZT` and `.SAV` loads both go through `WorldLoad` and report
// each board read to `SidebarAnimateLoading` (`SRC/GAME.PAS:743-748`).
#[test]
fn load_engine_with_progress_reports_boards_for_zzt_and_sav() {
    let path = demo_path();
    let mut boards = Vec::new();
    load_engine_with_progress(&path, |index| boards.push(index)).unwrap();
    let expected = parse_world(&fs::read(&path).unwrap()).unwrap().boards.len();
    assert_eq!(boards.len(), expected);
    assert_eq!(boards, (0..expected).collect::<Vec<_>>());

    let dir = std::env::temp_dir().join(format!("zzt-port-load-tui-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let sav = dir.join("SAVED.SAV");
    fs::write(&sav, fs::read(&path).unwrap()).unwrap();
    let mut sav_boards = Vec::new();
    load_engine_with_progress(&sav, |index| sav_boards.push(index)).unwrap();
    assert_eq!(sav_boards, boards);
    let _ = fs::remove_dir_all(&dir);
}

// Reference: a successful paused move sets `World.Info.IsSave`
// (`GAME.PAS:1566`).
#[test]
fn a_successful_move_marks_the_world_as_a_save() {
    let path = demo_path();
    let data = fs::read(&path).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let mut engine = Engine::new(&world).expect("build engine");
    let mut flow = GameFlow::new(Some(&path), "DEMO", 0);
    let mut menu = TitleMenu::new(Some(&path), "DEMO", engine.info().current_board);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;
    flow.begin_paused();

    // The fixture's start tile has at least one walkable neighbor; try the
    // four cardinal keys until one moves the player.
    let mut moved = false;
    for code in [KeyCode::Right, KeyCode::Left, KeyCode::Down, KeyCode::Up] {
        let before = engine.player_position();
        handle_play_key(
            key(code),
            &mut engine,
            &mut flow,
            &mut menu,
            &mut screen,
            &mut ui,
            &mut last_direction,
        );
        if engine.player_position() != before {
            moved = true;
            break;
        }
    }
    assert!(moved, "expected a walkable direction on the fixture");
    assert!(engine.info().is_save);
    assert_eq!(flow.mode(), Mode::Playing);
}

// Reference: game over returns to the title loop (`GAME.PAS:1596-1602`,
// `1610-1686`); the port returns to the monitor screen.
#[test]
fn end_game_returns_to_the_monitor_and_clears_transient_state() {
    let path = demo_path();
    let data = fs::read(&path).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let mut engine = Engine::new(&world).expect("build engine");
    let mut flow = GameFlow::new(Some(&path), "DEMO", 0);
    let mut menu = TitleMenu::new(Some(&path), "DEMO", engine.info().current_board);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = Some((1, 0));

    engine.state_mut().info.health = 0;
    flow.note_game_over(0);
    ui.sound.enqueue(
        &crate::sound::SoundRequest::from_text(-1, "c"),
        &mut ui.audio,
    );

    handle_play_key(
        key(KeyCode::Esc),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );

    assert_eq!(screen, Screen::Menu);
    assert!(engine.is_monitor_mode());
    assert!(!ui.sound.is_playing());
    assert!(last_direction.is_none());
    assert_eq!(menu.mode(), MenuMode::Monitor);
}

// Reference: `B` toggles `SoundEnabled` and calls `GameUpdateSidebar`
// (`SRC/ELEMENTS.PAS:1441-1446`), which writes `Be noisy` at `(65,15)` with
// `$1F` (`SRC/GAME.PAS:1137-1140`).
#[test]
fn sound_toggle_records_the_sidebar_row() {
    let mut engine = Engine::from_board(test_board("Sound"), test_info());
    let mut flow = GameFlow::new(None, "Sound", 0);
    let mut last_direction = None;
    engine.state_mut().clear_screen_events();
    assert!(flow.sound_enabled());

    let action = apply_play_key(
        &mut engine,
        &mut flow,
        &mut last_direction,
        key(KeyCode::Char('B')),
    );
    assert_eq!(action, FlowAction::ToggleSound);
    assert!(!flow.sound_enabled());

    let mut screen = render::ScreenBuffer::new();
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
    let row: String = (5..14)
        .map(|column| {
            crate::cp437::cp437_char(
                screen
                    .cell((render::BOARD_WIDTH + column) as u16, 15)
                    .expect("sidebar cell")
                    .glyph,
            )
        })
        .collect();
    assert_eq!(row, " Be noisy");
}

// Reference: `B` toggles `SoundEnabled` and calls `SoundClearQueue`
// (`ELEMENTS.PAS:1441-1446`).
#[test]
fn sound_toggle_clears_the_engine_queue() {
    let path = demo_path();
    let data = fs::read(&path).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let mut engine = Engine::new(&world).expect("build engine");
    let mut flow = GameFlow::new(Some(&path), "DEMO", 0);
    let mut menu = TitleMenu::new(Some(&path), "DEMO", engine.info().current_board);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;

    engine
        .state_mut()
        .sounds
        .push(crate::sound::SoundRequest::from_bytes(2, &[48, 1]));
    ui.drain(&mut engine);
    assert!(ui.sound.is_playing());
    assert!(flow.sound_enabled());
    handle_play_key(
        key(KeyCode::Char('B')),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );
    assert!(!flow.sound_enabled());
    assert!(engine.state_mut().sounds.is_empty());
    assert!(!ui.sound.is_playing());
}

// Reference: `ElementPlayerTick` calls `Sound(110)` after the touch proc when
// `SoundEnabled and not SoundIsPlaying` (`SRC/ELEMENTS.PAS:1393-1403`). It
// fires for a walkable move and a blocked move, but not while music is playing,
// with sound disabled, in the paused branch, or for a touch that clears the
// delta.
#[test]
fn movement_blip_plays_when_idle_for_walkable_and_blocked_moves() {
    let mut engine = Engine::from_board(test_board("Blip"), test_info());
    let mut flow = GameFlow::new(None, "Blip", 0);
    let mut menu = TitleMenu::new(None, "Blip", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;
    let (audio, state) = recording_audio();
    ui.audio = audio;

    handle_play_key(
        key(KeyCode::Right),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );
    assert_eq!(engine.player_position(), (2, 1));
    assert_eq!(state.lock().expect("recording sink").blips, 1);

    // A blocked move still clicks: `Sound(110)` runs before the walkable check.
    let mut board = test_board("Wall");
    board.tiles[0][1] = Tile {
        element: E_SOLID,
        color: 0x0F,
    };
    let mut engine = Engine::from_board(board, test_info());
    handle_play_key(
        key(KeyCode::Right),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );
    assert_eq!(engine.player_position(), (1, 1));
    assert_eq!(state.lock().expect("recording sink").blips, 2);
}

#[test]
fn movement_blip_is_suppressed_while_sound_is_playing() {
    let mut engine = Engine::from_board(test_board("Blip"), test_info());
    let mut flow = GameFlow::new(None, "Blip", 0);
    let mut menu = TitleMenu::new(None, "Blip", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;
    let (audio, state) = recording_audio();
    ui.audio = audio;

    ui.sound.enqueue(
        &crate::sound::SoundRequest::from_bytes(2, &[48, 1]),
        &mut ui.audio,
    );
    assert!(ui.audio.is_playing());

    handle_play_key(
        key(KeyCode::Right),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );
    assert_eq!(state.lock().expect("recording sink").blips, 0);
}

#[test]
fn movement_blip_is_suppressed_when_sound_is_disabled() {
    let mut engine = Engine::from_board(test_board("Blip"), test_info());
    let mut flow = GameFlow::new(None, "Blip", 0);
    flow.set_sound_enabled(false);
    let mut menu = TitleMenu::new(None, "Blip", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;
    let (audio, state) = recording_audio();
    ui.audio = audio;

    handle_play_key(
        key(KeyCode::Right),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );
    assert_eq!(state.lock().expect("recording sink").blips, 0);
}

#[test]
fn movement_blip_is_suppressed_in_the_paused_branch() {
    let mut engine = Engine::from_board(test_board("Blip"), test_info());
    let mut flow = GameFlow::new(None, "Blip", 0);
    flow.begin_paused();
    let mut menu = TitleMenu::new(None, "Blip", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;
    let (audio, state) = recording_audio();
    ui.audio = audio;

    handle_play_key(
        key(KeyCode::Right),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );
    assert_eq!(flow.mode(), Mode::Playing);
    assert_eq!(engine.player_position(), (2, 1));
    assert_eq!(state.lock().expect("recording sink").blips, 0);
}

#[test]
fn movement_blip_is_suppressed_for_a_touch_cancelled_delta() {
    let mut board = test_board("Transporter");
    board.tiles[0][1] = Tile {
        element: E_TRANSPORTER,
        color: 0x0F,
    };
    board.stats.push(test_stat(2, 1));
    let mut engine = Engine::from_board(board, test_info());
    let mut flow = GameFlow::new(None, "Transporter", 0);
    let mut menu = TitleMenu::new(None, "Transporter", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;
    let (audio, state) = recording_audio();
    ui.audio = audio;

    handle_play_key(
        key(KeyCode::Right),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );
    assert_eq!(engine.player_position(), (1, 1));
    assert_eq!(state.lock().expect("recording sink").blips, 0);
}

// Reference: a stat-backed player clone's movement branch calls the direct
// `Sound(110)` blip after the touch (`SRC/ELEMENTS.PAS:1393-1403`). The play
// loop applies the same `SoundEnabled`/`SoundIsPlaying` gate as stat 0.
#[test]
fn clone_movement_blip_is_played_by_the_play_loop() {
    let mut board = test_board("Blip");
    board.stats.push(test_stat(10, 5));
    board.tiles[4][9] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    let mut engine = Engine::from_board(board, test_info());
    let flow = GameFlow::new(None, "Blip", 0);
    let mut ui = PlayUi::new();
    let (audio, state) = recording_audio();
    ui.audio = audio;

    engine.set_tick_input(TickInput {
        delta_x: 1,
        ..TickInput::default()
    });
    engine.tick_with_board_time(0).expect("tick");
    apply_clone_movement_blips(&mut engine, &flow, &mut ui);

    assert_eq!(state.lock().expect("recording sink").blips, 1);
}

// Reference: the direct blip is gated by `SoundEnabled and not SoundIsPlaying`
// (`SRC/ELEMENTS.PAS:1393-1403`). A clone request is dropped while sound is
// disabled.
#[test]
fn clone_movement_blip_respects_the_sound_enabled_gate() {
    let mut board = test_board("Blip");
    board.stats.push(test_stat(10, 5));
    board.tiles[4][9] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    let mut engine = Engine::from_board(board, test_info());
    let mut flow = GameFlow::new(None, "Blip", 0);
    flow.set_sound_enabled(false);
    let mut ui = PlayUi::new();
    let (audio, state) = recording_audio();
    ui.audio = audio;

    engine.set_tick_input(TickInput {
        delta_x: 1,
        ..TickInput::default()
    });
    engine.tick_with_board_time(0).expect("tick");
    apply_clone_movement_blips(&mut engine, &flow, &mut ui);

    assert_eq!(state.lock().expect("recording sink").blips, 0);
    assert_eq!(engine.take_movement_blips(), 0, "requests are drained");
}

#[test]
fn drain_sounds_queues_play_patterns() {
    let mut engine = Engine::new(
        &parse_world(&fs::read(demo_path()).expect("read fixture")).expect("parse fixture"),
    )
    .expect("build engine");
    let mut ui = PlayUi::new();

    engine
        .state_mut()
        .sounds
        .push(crate::sound::SoundRequest::from_text(-1, "cde"));
    ui.drain(&mut engine);

    assert!(engine.state_mut().sounds.is_empty());
    assert_eq!(
        ui.sound.program(),
        &[
            SoundStep {
                tone: 48,
                duration: 1,
            },
            SoundStep {
                tone: 50,
                duration: 1,
            },
            SoundStep {
                tone: 52,
                duration: 1,
            },
        ]
    );
    assert!(ui.audio.is_playing());
}

// Reference: `ElementPlayerTick` shoots when Shift is held with a
// direction and updates `PlayerDirX/Y` first (`SRC/ELEMENTS.PAS:1351-1355`).
#[test]
fn shift_arrow_shoots_and_updates_the_last_direction() {
    let mut board = test_board("Shoot");
    board.info.max_shots = 1;
    let mut info = test_info();
    info.ammo = 1;
    let mut engine = Engine::from_board(board, info);
    let mut flow = GameFlow::new(None, "Shoot", 0);
    let mut menu = TitleMenu::new(None, "Shoot", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;

    handle_play_key(
        KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );

    assert_eq!(last_direction, Some((1, 0)));
    assert_eq!(engine.info().ammo, 0);
}

// Reference: the title loop's `'|'` branch calls `GameDebugPrompt`
// (`GAME.PAS:1670-1671`); a `+DEBUG` flag refreshes `DebugEnabled`
// (`GAME.PAS:1380`).
#[test]
fn title_debug_prompt_applies_the_command_and_refreshes_debug_enabled() {
    let mut engine = Engine::from_board(test_board("Debug"), test_info());
    assert!(!engine.debug_enabled());
    let mut flow = GameFlow::new(None, "Debug", 0);
    let mut menu = TitleMenu::new(None, "Debug", 0);
    let mut screen = Screen::Menu;
    let mut world_path = None;

    handle_menu_key(
        None,
        key(KeyCode::Char('|')),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut world_path,
    );
    assert_eq!(menu.mode(), MenuMode::DebugPrompt);
    for character in "+DEBUG".chars() {
        handle_menu_key(
            None,
            key(KeyCode::Char(character)),
            &mut engine,
            &mut flow,
            &mut menu,
            &mut screen,
            &mut world_path,
        );
    }
    handle_menu_key(
        None,
        key(KeyCode::Enter),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut world_path,
    );

    assert_eq!(menu.mode(), MenuMode::Monitor);
    assert!(engine.debug_enabled());
    // `GameDebugPrompt` queues its completion cue after the command
    // (`SRC/GAME.PAS:1405`); the monitor re-entry must not discard it.
    assert_eq!(engine.state().sounds.len(), 1);
    assert_eq!(engine.state().sounds[0].priority, 10);
    assert_eq!(
        engine.state().sounds[0].pattern.steps(),
        &[SoundStep {
            tone: 39,
            duration: 4
        }]
    );

    // End-to-end monitor-loop check (`SRC/GAME.PAS:1405`, `1670-1671`):
    // closing title `|` back to the monitor must drain `#39#4` into audio
    // immediately after `rebuild_screen` instead of waiting for the next
    // 400 ms monitor tick.
    let mut ui = PlayUi::new();
    let (audio, _audio_log) = recording_audio();
    ui.audio = audio;
    ui.audio_opened = true;
    finish_title_modal_key(&mut engine, &flow, &menu, screen, &mut ui);
    assert!(engine.state().sounds.is_empty());
    assert_eq!(ui.sound.priority(), 10);
    assert_eq!(
        ui.sound.program(),
        &[SoundStep {
            tone: 39,
            duration: 4,
        }]
    );
}

// Esc cancels but still refreshes `DebugEnabled` from the world flag
// (`GAME.PAS:1380`).
#[test]
fn title_debug_prompt_escape_refreshes_debug_enabled() {
    let mut engine = Engine::from_board(test_board("Debug"), test_info());
    engine.state_mut().set_flag("DEBUG");
    let mut flow = GameFlow::new(None, "Debug", 0);
    let mut menu = TitleMenu::new(None, "Debug", 0);
    let mut screen = Screen::Menu;
    let mut world_path = None;

    handle_menu_key(
        None,
        key(KeyCode::Char('|')),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut world_path,
    );
    handle_menu_key(
        None,
        key(KeyCode::Esc),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut world_path,
    );

    assert_eq!(menu.mode(), MenuMode::Monitor);
    assert!(engine.debug_enabled());
}

// Reference: `SoundEnabled` is a program-lifetime global (`SOUNDS.PAS:348`),
// so starting another game must not reset the player's toggle.
#[test]
fn start_play_preserves_the_sound_toggle() {
    let path = demo_path();
    let data = fs::read(&path).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let mut engine = Engine::new(&world).expect("build engine");
    let mut flow = GameFlow::new(Some(&path), "DEMO", 0);
    let mut menu = TitleMenu::new(Some(&path), "DEMO", engine.info().current_board);
    let mut screen = Screen::Play;

    // Reference: `TickTimeDuration := TickSpeed * 2` hundredths
    // (`GAME.PAS:1511`); speed 8 maps to 16.
    menu.handle_key(key(KeyCode::Char('s')));
    menu.handle_key(key(KeyCode::Char('9')));
    menu.handle_key(key(KeyCode::Enter));

    assert_eq!(
        flow.handle_key(key(KeyCode::Char('B')), None),
        FlowAction::ToggleSound
    );
    assert!(!flow.sound_enabled());
    start_play(&mut engine, &mut flow, &menu, &mut screen, Some(&path));
    assert_eq!(screen, Screen::Play);
    assert_eq!(flow.mode(), Mode::Paused);
    assert!(!flow.sound_enabled());
    assert_eq!(engine.state().tick_time_duration, 16);
}

// Reference: `GamePromptEndPlay` calls `BoardDrawBorder` when health is zero
// (`SRC/ELEMENTS.PAS:1302-1306`); `BoardDrawBorder` redraws the board's bottom
// border row (`SRC/GAME.PAS:401-414`), clearing the game-over message that
// `ElementPlayerTick` wrote at screen row 24 (`SRC/ELEMENTS.PAS:67`,
// `1340-1347`). The message must be gone before the name-entry/high-score flow
// draws over the screen.
#[test]
fn game_over_escape_clears_the_message_row() {
    let data = fs::read(demo_path()).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let mut engine = Engine::new(&world).expect("build engine");
    engine.begin_play();
    engine.state_mut().info.health = 0;
    engine.tick().expect("game-over tick");
    assert!(engine.message_state().is_some());

    let mut flow = GameFlow::new(None, "DEMO", 0);
    flow.note_game_over(0);
    let mut last_direction = None;
    let action = apply_play_key(
        &mut engine,
        &mut flow,
        &mut last_direction,
        key(KeyCode::Esc),
    );
    assert_eq!(action, FlowAction::EndGame);
    assert!(engine.message_state().is_none());
}

// Reference: `SidebarPromptString` clears rows 3, 4, and 5 after the key
// (`SRC/GAME.PAS:631-644`, clears at `641-643`). The save prompt itself is a
// TUI overlay; only the post-close base-screen clears are recorded (ADR 0062).
#[test]
fn save_prompt_close_records_the_sidebar_row_clears() {
    let mut engine = Engine::from_board(test_board("Save"), test_info());
    let mut flow = GameFlow::new(None, "Save", 0);
    flow.open_save_prompt();
    let mut last_direction = None;
    engine.state_mut().clear_screen_events();

    let action = apply_play_key(
        &mut engine,
        &mut flow,
        &mut last_direction,
        key(KeyCode::Esc),
    );
    assert_eq!(action, FlowAction::None);
    assert_eq!(flow.mode(), Mode::Playing);

    let events = engine.state().screen_events();
    assert_eq!(events.len(), 3 * render::SIDEBAR_WIDTH);
    for (index, event) in events.iter().enumerate() {
        assert_eq!(event.y, 3 + (index / render::SIDEBAR_WIDTH) as u8);
        assert_eq!(
            usize::from(event.x),
            render::BOARD_WIDTH + index % render::SIDEBAR_WIDTH
        );
        assert_eq!(event.appearance.attribute, 0x11);
        let glyph = if index % render::SIDEBAR_WIDTH == 0 {
            179
        } else {
            b' '
        };
        assert_eq!(event.appearance.glyph, glyph);
    }
}

// Reference: `SidebarPromptString` clears rows 3-5 after the key before
// `GameWorldSave` writes (`SRC/GAME.PAS:641-643`, `820-826`). A failed write
// calls `DisplayIOError` and returns to play (`652-680`); the port's one-line
// presentation is DIV-228.
#[test]
fn save_prompt_enter_records_the_clears_before_a_failed_save() {
    let mut engine = Engine::from_board(test_board("Save"), test_info());
    let mut flow = GameFlow::new(None, "Save", 0);
    flow.open_save_prompt();
    let mut last_direction = None;
    engine.state_mut().clear_screen_events();

    let action = apply_play_key(
        &mut engine,
        &mut flow,
        &mut last_direction,
        key(KeyCode::Enter),
    );
    assert_eq!(action, FlowAction::Save);
    // Saving without a world path fails and opens `DisplayIOError`.
    assert_eq!(flow.mode(), Mode::IoError);
    assert_eq!(flow.save_error(), None);
    assert_eq!(
        engine.state().screen_events().len(),
        3 * render::SIDEBAR_WIDTH,
        "the reference clears the prompt rows before the save attempt"
    );
}

// Reference: `SidebarPromptYesNo` clears only row 5 after the key
// (`SRC/GAME.PAS:611-629`, clear at `627`). `GamePromptEndPlay` uses the prompt
// for `Q`/`Esc` (`SRC/ELEMENTS.PAS:1302-1313`).
#[test]
fn end_game_prompt_close_records_the_row_five_clear() {
    let mut engine = Engine::from_board(test_board("End"), test_info());
    let mut flow = GameFlow::new(None, "End", 0);
    flow.request_end_play();
    assert_eq!(flow.mode(), Mode::EndGamePrompt);
    let mut last_direction = None;
    engine.state_mut().clear_screen_events();

    let action = apply_play_key(
        &mut engine,
        &mut flow,
        &mut last_direction,
        key(KeyCode::Char('n')),
    );
    assert_eq!(action, FlowAction::None);
    assert_eq!(flow.mode(), Mode::Playing);

    let events = engine.state().screen_events();
    assert_eq!(events.len(), render::SIDEBAR_WIDTH);
    for (column, event) in events.iter().enumerate() {
        assert_eq!(event.y, 5);
        assert_eq!(usize::from(event.x), render::BOARD_WIDTH + column);
        assert_eq!(event.appearance.attribute, 0x11);
        let glyph = if column == 0 { 179 } else { b' ' };
        assert_eq!(event.appearance.glyph, glyph);
    }
}

// Reference: the title loop's quit command calls
// `SidebarPromptYesNo('Quit ZZT? ', true)` (`SRC/GAME.PAS:1674`), which clears
// row 5 after the key (`611-629`, `627`).
#[test]
fn menu_quit_prompt_close_records_the_row_five_clear() {
    let mut engine = Engine::from_board(test_board("Quit"), test_info());
    let mut flow = GameFlow::new(None, "Quit", 0);
    let mut menu = TitleMenu::new(None, "Quit", 0);
    let mut screen = Screen::Menu;
    let mut world_path = None;

    menu.handle_key(key(KeyCode::Char('q')));
    assert_eq!(menu.mode(), MenuMode::QuitPrompt);
    engine.state_mut().clear_screen_events();

    let outcome = handle_menu_key(
        None,
        key(KeyCode::Char('n')),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut world_path,
    );
    assert!(outcome.is_none());
    assert_eq!(menu.mode(), MenuMode::Monitor);

    let events = engine.state().screen_events();
    assert_eq!(events.len(), render::SIDEBAR_WIDTH);
    for (column, event) in events.iter().enumerate() {
        assert_eq!(event.y, 5);
        assert_eq!(usize::from(event.x), render::BOARD_WIDTH + column);
        assert_eq!(event.appearance.attribute, 0x11);
        let glyph = if column == 0 { 179 } else { b' ' };
        assert_eq!(event.appearance.glyph, glyph);
    }
}

// Reference: `SidebarPromptYesNo` clears rows 3-5 at open and row 5 after the
// key (`SRC/GAME.PAS:611-629`, clear at `627`); the next `GameUpdateSidebar`
// writes only its value cells (`1091-1147`), so row 5 stays cleared.
#[test]
fn end_game_prompt_close_then_the_next_sidebar_write_keeps_row_five_clear() {
    let mut engine = Engine::from_board(test_board("End"), test_info());
    let mut screen = render::ScreenBuffer::rebuild(&engine);
    engine.state_mut().clear_screen_events();
    let mut flow = GameFlow::new(None, "End", 0);
    flow.request_end_play();
    let mut last_direction = None;

    apply_play_key(
        &mut engine,
        &mut flow,
        &mut last_direction,
        key(KeyCode::Char('n')),
    );
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
    assert_eq!(
        buffer_sidebar_row(&screen, 5)
            .chars()
            .skip(1)
            .collect::<String>()
            .trim(),
        ""
    );

    engine.state_mut().record_sidebar();
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
    assert_eq!(
        buffer_sidebar_row(&screen, 5)
            .chars()
            .skip(1)
            .collect::<String>()
            .trim(),
        "",
        "the next sidebar write does not restore the prompt row"
    );
    assert!(buffer_sidebar_row(&screen, 7).contains("Health:100"));
}

// Reference: opening a sidebar prompt clears its rows before the overlay draws:
// `SidebarPromptYesNo` rows 3-5 (`SRC/GAME.PAS:611-629`, `613-615`),
// `SidebarPromptString` rows 3-5 (`631-644`, `633-635`), and `GameDebugPrompt`
// rows 4-5 (`1354-1409`, `1361-1362`).
#[test]
fn play_keys_record_the_prompt_open_clears() {
    for (key_code, rows) in [
        (KeyCode::Char('s'), 3..=5),
        (KeyCode::Esc, 3..=5),
        (KeyCode::Char('?'), 4..=5),
    ] {
        let mut engine = Engine::from_board(test_board("Open"), test_info());
        let mut flow = GameFlow::new(None, "Open", 0);
        let mut last_direction = None;
        engine.state_mut().clear_screen_events();

        apply_play_key(&mut engine, &mut flow, &mut last_direction, key(key_code));

        let events = engine.state().screen_events();
        let row_count = rows.clone().count();
        assert_eq!(
            events.len(),
            row_count * render::SIDEBAR_WIDTH,
            "key {key_code:?} records only the open clears"
        );
        for (row_offset, row) in rows.enumerate() {
            for (column, event) in events[row_offset * render::SIDEBAR_WIDTH..]
                [..render::SIDEBAR_WIDTH]
                .iter()
                .enumerate()
            {
                assert_eq!(event.y, row as u8);
                assert_eq!(usize::from(event.x), render::BOARD_WIDTH + column);
                assert_eq!(event.appearance.attribute, 0x11);
                let glyph = if column == 0 { 179 } else { b' ' };
                assert_eq!(event.appearance.glyph, glyph);
            }
        }
    }
}

// Reference: `SidebarPromptString` clears rows 3-5 after the key
// (`SRC/GAME.PAS:631-644`, clears at `641-643`); the next `GameUpdateSidebar`
// leaves those rows alone (`1091-1147`).
#[test]
fn save_prompt_close_then_the_next_sidebar_write_keeps_rows_three_to_five_clear() {
    let mut engine = Engine::from_board(test_board("Save"), test_info());
    let mut screen = render::ScreenBuffer::rebuild(&engine);
    engine.state_mut().clear_screen_events();
    let mut flow = GameFlow::new(None, "Save", 0);
    flow.open_save_prompt();
    let mut last_direction = None;

    apply_play_key(
        &mut engine,
        &mut flow,
        &mut last_direction,
        key(KeyCode::Esc),
    );
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
    for row in 3..=5 {
        assert_eq!(
            buffer_sidebar_row(&screen, row)
                .chars()
                .skip(1)
                .collect::<String>()
                .trim(),
            "",
            "row {row} is cleared by the prompt close"
        );
    }

    engine.state_mut().record_sidebar();
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
    for row in 3..=5 {
        assert_eq!(
            buffer_sidebar_row(&screen, row)
                .chars()
                .skip(1)
                .collect::<String>()
                .trim(),
            "",
            "the next sidebar write leaves row {row} cleared"
        );
    }
    assert!(buffer_sidebar_row(&screen, 7).contains("Health:100"));
}

// Reference: `GameDebugPrompt` clears rows 4-5 after the command and then
// calls `GameUpdateSidebar` (`SRC/GAME.PAS:1406-1408`). The clears precede the
// sidebar refresh, and a later sidebar write leaves row 5 cleared.
#[test]
fn debug_prompt_close_then_the_next_sidebar_write_refreshes_the_health_row() {
    let mut engine = Engine::from_board(test_board("Debug"), test_info());
    let mut screen = render::ScreenBuffer::rebuild(&engine);
    engine.state_mut().clear_screen_events();

    engine.debug_command("");
    let events = engine.state().screen_events();
    assert!(events.len() > 2 * render::SIDEBAR_WIDTH);
    // `SidebarClearLine(4)` then `SidebarClearLine(5)` precede the refresh
    // (`SRC/GAME.PAS:1406-1408`).
    for event in &events[..render::SIDEBAR_WIDTH] {
        assert_eq!(event.y, 4);
        assert_eq!(event.appearance.attribute, 0x11);
    }
    for event in &events[render::SIDEBAR_WIDTH..2 * render::SIDEBAR_WIDTH] {
        assert_eq!(event.y, 5);
        assert_eq!(event.appearance.attribute, 0x11);
    }
    assert!(
        events[2 * render::SIDEBAR_WIDTH..]
            .iter()
            .any(|event| event.y == 7
                && usize::from(event.x) == render::BOARD_WIDTH + 12
                && event.appearance.glyph == b'1'),
        "the health-row write follows the clears"
    );
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
    assert!(buffer_sidebar_row(&screen, 7).contains("Health:100"));
    assert_eq!(
        buffer_sidebar_row(&screen, 5)
            .chars()
            .skip(1)
            .collect::<String>()
            .trim(),
        ""
    );

    engine.state_mut().info.health = 50;
    engine.state_mut().record_sidebar();
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
    assert!(buffer_sidebar_row(&screen, 7).contains("Health:50 "));
    assert_eq!(
        buffer_sidebar_row(&screen, 5)
            .chars()
            .skip(1)
            .collect::<String>()
            .trim(),
        "",
        "the next sidebar write leaves row 5 cleared"
    );
}

// Reference: SRC/ELEMENTS.PAS:1349 sets `SoundBlockQueueing` only when stat 0
// actually ticks at zero health (Stage A, ADR 0068), never prematurely
// in `sync_play_state`. Once set, `Engine` drops new `SoundQueue` requests
// (`SRC/SOUNDS.PAS:62`) while the death cue finishes, until leaving play resets
// the block (`SRC/GAME.PAS:1594, 1607`).
#[test]
fn game_over_blocks_new_sounds_until_leaving_play() {
    let path = demo_path();
    let data = fs::read(&path).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let mut engine = Engine::new(&world).expect("build engine");
    let mut flow = GameFlow::new(Some(&path), "DEMO", 0);
    let mut ui = PlayUi::new();

    // Before stat 0 ticks at zero health, `sync_play_state` must NOT set
    // `SoundBlockQueueing` (so `#ENDGAME` + hyperlink `#GIVE HEALTH 50` +
    // `#PLAY` still plays sound).
    engine.state_mut().info.health = 0;
    engine
        .state_mut()
        .sounds
        .push(crate::sound::SoundRequest::from_bytes(5, &[32, 3]));
    sync_play_state(&mut engine, &mut flow, &mut ui);
    assert!(!engine.sound_block_queueing());
    assert!(!ui.sound.block_queueing());
    assert!(ui.sound.is_playing());
    assert_eq!(
        ui.sound.program(),
        &[SoundStep {
            tone: 32,
            duration: 3
        }]
    );

    // Once stat 0 runs Stage A at zero health, `Engine` sets
    // `SoundBlockQueueing := true` and drops later `queue_sound` requests while
    // keeping the death cue playing (`SRC/ELEMENTS.PAS:1349`, `SOUNDS.PAS:62`).
    assert!(engine.begin_stat_zero_stage_a());
    assert!(engine.sound_block_queueing());
    // `debug_command` queues a priority-10 `#39#4` cue via `queue_sound`,
    // which must be dropped while `SoundBlockQueueing` is set.
    engine.debug_command("HEALTH");
    ui.drain(&mut engine);
    assert_eq!(
        ui.sound.program(),
        &[SoundStep {
            tone: 32,
            duration: 3
        }]
    );

    // Leaving play clears the queue and resets `SoundBlockQueueing`.
    engine.enter_monitor();
    ui.clear();
    assert!(!engine.sound_block_queueing());
    assert!(!ui.sound.block_queueing());
}

// Reference: `#ENDGAME` sets `Health := 0` without running `ElementPlayerTick`,
// so an OOP window hyperlink that revives the player (`#GIVE HEALTH 50`) and
// calls `#PLAY` in the same cycle must NOT be blocked (`SRC/OOP.PAS:695-697`,
// `SRC/ELEMENTS.PAS:1349`).
#[test]
fn endgame_hyperlink_revival_plays_sound_without_premature_block() {
    let mut board = test_board("Revive");
    board.tiles[10][12] = Tile {
        element: crate::engine::E_OBJECT,
        color: 0x0F,
    };
    let mut obj = test_stat(13, 11);
    obj.cycle = 1;
    obj.data =
        b"@Healer\r#endgame\rYou fell!\r!revive;Revive!\r#end\r:revive\r#give health 50\r#play c\r#end\r"
            .to_vec();
    board.stats.push(obj);
    let mut engine = Engine::from_board(board, test_info());
    let mut flow = GameFlow::new(None, "Revive", 0);
    let mut ui = PlayUi::new();

    // Tick 1: stat 0 has health 100 (Stage A does not block), then object runs
    // `#endgame` and opens the blocking text window.
    engine.begin_stat_zero_stage_a();
    engine.tick_with_board_time(0).expect("tick 1");
    assert_eq!(engine.info().health, 0);
    assert!(engine.text_window().is_some());
    sync_play_state(&mut engine, &mut flow, &mut ui);
    assert!(!engine.sound_block_queueing());
    assert!(!ui.sound.block_queueing());

    // Selecting `!revive` revives the player and queues `#play c` cleanly.
    engine.send_text_window_link("revive");
    assert_eq!(engine.info().health, 50);
    assert!(!engine.state().sounds.is_empty());
    ui.drain(&mut engine);
    assert!(ui.sound.is_playing());
}

// Reference: `ElementPlayerTick` Stage A (`SRC/ELEMENTS.PAS:1322-1350`):
// 1. `update_player_color` runs BEFORE movement/touch so a monster bump keeps
//    `$7F` on the bump tick and resets to `$1F` on the next tick, and an
//    energized passage move flips `player_character`.
// 2. A fatal move keeps `tick_time_duration > 0` on the death tick.
// 3. On the first post-death tick, Stage A sets `sound_block_queueing = true`
//    BEFORE `Space`/`?HEALTH` runs.
#[test]
fn stat_zero_stage_a_runs_before_move_shoot_and_debug() {
    // 1 + 2: Monster bump with 20 health keeps `$7F` same tick; second bump
    // kills the player while keeping `tick_time_duration > 0` on death tick.
    let mut board = test_board("Bump");
    board.info.max_shots = 5;
    // Player is at (1, 1) -> tile [0][0]; place a lion at (2, 1) -> [0][1].
    board.tiles[0][1] = Tile {
        element: crate::engine::E_LION,
        color: 0x0C,
    };
    let mut lion = test_stat(2, 1);
    lion.cycle = 0; // frozen so only player touch damages
    board.stats.push(lion);
    let mut info = test_info();
    info.health = 20;
    info.ammo = 5;
    let mut engine = Engine::from_board(board, info);
    engine.set_tick_speed(4);

    // Tick 1: Stage A runs before move -> bump lion -> health 10, player steps
    // onto `(2, 1)` (`tiles[0][1]`) and color `$7F` survives this tick!
    engine.begin_stat_zero_stage_a();
    engine.move_player(1, 0);
    engine.tick_with_board_time(0).expect("tick 1");
    assert_eq!(engine.info().health, 10);
    let (px, py) = engine.player_position();
    assert_eq!(
        engine.board().tiles[(py - 1) as usize][(px - 1) as usize].color,
        0x7F
    );
    assert!(engine.state().tick_time_duration > 0);

    // Tick 2: Stage A resets `$7F -> $1F`, then lethal bump (another lion at
    // `(px, py + 1)`) drops health to 0; `tick_time_duration` stays > 0
    // on the death tick and `sound_block_queueing` stays false.
    engine.state_mut().board.tiles[py as usize][(px - 1) as usize] = Tile {
        element: crate::engine::E_LION,
        color: 0x0C,
    };
    let mut lion2 = test_stat(px as u8, (py + 1) as u8);
    lion2.cycle = 0;
    engine.state_mut().board.stats.push(lion2);
    engine.begin_stat_zero_stage_a();
    assert_eq!(
        engine.board().tiles[(py - 1) as usize][(px - 1) as usize].color,
        0x1F
    );
    engine.move_player(0, 1);
    engine.tick_with_board_time(0).expect("tick 2");
    assert_eq!(engine.info().health, 0);
    assert!(
        engine.state().tick_time_duration > 0,
        "fatal move must keep TickTimeDuration > 0 on the death tick (R12-L5)"
    );
    assert!(!engine.sound_block_queueing());

    // Tick 3 (first post-death tick): Stage A sets `tick_time_duration = 0` and
    // `sound_block_queueing = true` BEFORE `Space`/`?HEALTH`.
    engine.state_mut().sounds.clear();
    engine.begin_stat_zero_stage_a();
    assert_eq!(engine.state().tick_time_duration, 0);
    assert!(engine.sound_block_queueing());
    engine.shoot_player(1, 0);
    engine.debug_command("HEALTH");
    assert!(
        engine.state().sounds.is_empty(),
        "Space and ?HEALTH on first post-death tick must see sound_block_queueing == true (S10-7)"
    );
}

// Reference: `ElementPlayerTick` runs `update_player_color` before passage
// teleport (`SRC/ELEMENTS.PAS:1322-1338`, `1391-1392`), so an energized
// player stepping into a passage flips `player_character`.
#[test]
fn energized_passage_move_flips_player_character_before_teleport() {
    let mut world = crate::editor::world_create();
    world.info.energizer_ticks = 10;
    world.boards[0].tiles[9][9] = Tile {
        element: crate::engine::E_PLAYER,
        color: 0x1F,
    };
    world.boards[0].stats[0].x = 10;
    world.boards[0].stats[0].y = 10;
    world.boards[0].tiles[9][10] = Tile {
        element: crate::engine::E_PASSAGE,
        color: 0x1F,
    };
    let mut passage = test_stat(11, 10);
    passage.p3 = 0;
    world.boards[0].stats.push(passage);
    let mut engine = Engine::new(&world).expect("build engine");
    assert_eq!(engine.player_character(), 2);

    engine.begin_stat_zero_stage_a();
    engine.move_player(1, 0);
    assert_eq!(
        engine.player_character(),
        1,
        "energized passage step must flip player_character in Stage A (R12-M3)"
    );
}

// Reference: `ElementPlayerTick` time block (`SRC/ELEMENTS.PAS:1481-1483`):
// elapsed wall-clock hundredths during gated stat-0 cycles (`Cycle = 2`)
// must accumulate and fire on the next active stat-0 cycle instead of halving
// board-clock speed.
#[test]
fn cycle_two_player_accumulates_board_clock_across_gated_cycles() {
    let mut board = test_board("Timed");
    board.info.time_limit_sec = 30;
    board.stats[0].cycle = 2;
    let mut engine = Engine::from_board(board, test_info());

    // Tick 1 (odd): stat 0 is gated out; 60 hsecs must accumulate, not drop.
    engine.tick_with_board_time(60).expect("tick 1");
    assert_eq!(engine.info().board_time_sec, 0);

    // Tick 2 (even): stat 0 runs with 60 + 50 = 110 hsecs >= 100 -> 1 second!
    engine.tick_with_board_time(50).expect("tick 2");
    assert_eq!(engine.info().board_time_sec, 1);
}

fn timed_demo_engine() -> Engine {
    let data = fs::read(demo_path()).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let mut engine = Engine::new(&world).expect("build engine");
    engine.state_mut().board.info.time_limit_sec = 30;
    engine
}

// Reference: `SoundHasTimeElapsed` reads the DOS wall clock
// (`SRC/SOUNDS.PAS:156-182`), and the time-limit block runs only from
// `ElementPlayerTick` (`SRC/ELEMENTS.PAS:1481-1483`). Paused, modal, and menu
// time is still on the wall clock, so the first check after resume fires once,
// stores the current timestamp, and drops the excess (DIV-092, ADR 0056). The
// fake instants stand in for `GetTime`, so the test never sleeps.
#[test]
fn board_clock_counts_paused_modal_and_menu_time_as_one_board_second() {
    for (label, seconds) in [("paused", 2), ("modal", 5), ("menu", 3)] {
        let mut engine = timed_demo_engine();
        let base = Instant::now();
        let mut clock = BoardClock::new(base);

        let hsecs = clock.take_hsecs(base + Duration::from_secs(seconds));
        engine.advance_board_time(hsecs);

        assert_eq!(engine.info().board_time_sec, 1, "{label}");
        assert_eq!(
            engine.info().board_time_hsec,
            (seconds * 100) as i16,
            "{label}: the fire stores the current timestamp"
        );
    }
}

// Reference: the DOS wall clock keeps running while the player is dead, but the
// time-limit block is guarded by `Health > 0` (`SRC/ELEMENTS.PAS:1481-1482`), so
// the first check after revival sees the whole death interval, fires once, and
// drops the excess (DIV-092, ADR 0056).
#[test]
fn board_clock_keeps_death_time_for_one_board_second_after_revival() {
    let mut engine = timed_demo_engine();
    engine.state_mut().info.health = 0;
    let base = Instant::now();
    let mut clock = BoardClock::new(base);

    let hsecs = clock.take_hsecs(base + Duration::from_secs(4));
    engine.state_mut().info.health = 100;
    engine.advance_board_time(hsecs);

    assert_eq!(engine.info().board_time_sec, 1);
    assert_eq!(engine.info().board_time_hsec, 400);
}

// Reference: the DOS wall clock keeps running while the player is paused, in a
// modal, on the title/menu screen, or dead (`SRC/SOUNDS.PAS:156-182`); only the
// guarded time block in `ElementPlayerTick` checks it
// (`SRC/ELEMENTS.PAS:1481-1483`). The play loop now takes the elapsed
// hundredths on the next play cycle instead of discarding them, and the engine
// advances its runtime stand-in before the guard, so each frozen gap fires once
// and stores the current timestamp while death time survives until revival
// (`SRC/GAME.PAS:1192`, DIV-092, ADR 0056). The fake instants stand in for
// `GetTime`, so the test never sleeps.
#[test]
fn play_cycle_counts_frozen_time_and_keeps_death_time() {
    let mut engine = timed_demo_engine();
    let base = Instant::now();
    let mut clock = BoardClock::new(base);

    // A play cycle at the start; no whole hundredths have elapsed.
    engine.advance_board_time(clock.take_hsecs(base));
    assert_eq!(engine.info().board_time_sec, 0);

    // Paused for three seconds: the loop skips the play cycle and its clock
    // step, then the first cycle after unpause counts the gap once.
    let hsecs = clock.take_hsecs(base + Duration::from_secs(3));
    engine.advance_board_time(hsecs);
    assert_eq!(engine.info().board_time_sec, 1);
    assert_eq!(engine.info().board_time_hsec, 300);

    // A two-second modal (save/help/debug) counts the same way.
    let hsecs = clock.take_hsecs(base + Duration::from_secs(5));
    engine.advance_board_time(hsecs);
    assert_eq!(engine.info().board_time_sec, 2);
    assert_eq!(engine.info().board_time_hsec, 500);

    // A three-second title/menu gap counts when play starts again.
    let hsecs = clock.take_hsecs(base + Duration::from_secs(8));
    engine.advance_board_time(hsecs);
    assert_eq!(engine.info().board_time_sec, 3);
    assert_eq!(engine.info().board_time_hsec, 800);

    // Death: the play loop keeps ticking with `TickTimeDuration = 0`
    // (`SRC/ELEMENTS.PAS:1348`), so the runtime clock advances but the guarded
    // block does not fire.
    engine.state_mut().info.health = 0;
    for step in 1..=40u64 {
        let now = base + Duration::from_secs(8) + Duration::from_millis(100 * step);
        engine.advance_board_time(clock.take_hsecs(now));
    }
    assert_eq!(engine.info().board_time_sec, 3);
    assert_eq!(engine.info().board_time_hsec, 800);

    // Revival: the first live check sees the whole death interval, fires once,
    // and stores the current timestamp.
    engine.state_mut().info.health = 100;
    engine.advance_board_time(clock.take_hsecs(base + Duration::from_secs(12)));
    assert_eq!(engine.info().board_time_sec, 4);
    assert_eq!(engine.info().board_time_hsec, 1200);
}

// The port-only too-small terminal overlay discards elapsed time so a resize
// does not charge the board clock (ADR 0056).
#[test]
fn resize_overlay_discards_board_time() {
    let mut engine = timed_demo_engine();
    let base = Instant::now();
    let mut clock = BoardClock::new(base);

    clock.discard(base + Duration::from_secs(2));
    let hsecs = clock.take_hsecs(base + Duration::from_secs(2));
    engine.advance_board_time(hsecs);
    assert_eq!(engine.info().board_time_sec, 0);

    let hsecs = clock.take_hsecs(base + Duration::from_secs(4));
    engine.advance_board_time(hsecs);
    assert_eq!(engine.info().board_time_sec, 1);
}

// The play loop calls the clock once per tick, so sub-tick remainders must
// carry across calls instead of being truncated every tick. 110 default-speed
// ticks (55 ms each) supply 605 hundredths, alternating 5/6 per call. The
// reference fires when the timestamp difference reaches 100 and stores
// `hSecsTotal`, dropping the excess, so 6.05 s yields five board seconds (the
// fifth fire is at 522) and the sixth needs 622 (`SRC/SOUNDS.PAS:168-178`).
#[test]
fn board_clock_accumulates_sub_tick_remainders() {
    let mut engine = timed_demo_engine();
    let base = Instant::now();
    let mut clock = BoardClock::new(base);

    for tick in 1..=110u64 {
        let now = base + Duration::from_millis(55 * tick);
        let hsecs = clock.take_hsecs(now);
        engine.advance_board_time(hsecs);
    }
    assert_eq!(engine.info().board_time_sec, 5);
    assert_eq!(engine.info().board_time_hsec, 522);
}

// Reference: `ElementTransporterTouch` zeroes the input delta
// (`SRC/ELEMENTS.PAS:649-650`), so an invalid transporter does not move or
// set `IsSave`.
#[test]
fn invalid_transporter_does_not_move_or_save() {
    let mut board = test_board("Transport");
    board.tiles[0][1] = Tile {
        element: E_TRANSPORTER,
        color: 0x0F,
    };
    board.stats.push(test_stat(2, 1));
    let mut engine = Engine::from_board(board, test_info());
    let mut flow = GameFlow::new(None, "Transport", 0);
    let mut menu = TitleMenu::new(None, "Transport", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;

    handle_play_key(
        key(KeyCode::Right),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );

    assert_eq!(engine.player_position(), (1, 1));
    assert!(!engine.info().is_save);
    assert_eq!(flow.mode(), Mode::Playing);
}

// Reference: a paused move only unpauses when the target is walkable and
// the delta survives the touch (`SRC/GAME.PAS:1544-1567`). An invalid
// transporter consumes the delta, so the game stays paused.
#[test]
fn paused_invalid_transporter_stays_paused() {
    let mut board = test_board("Transport");
    board.tiles[0][1] = Tile {
        element: E_TRANSPORTER,
        color: 0x0F,
    };
    board.stats.push(test_stat(2, 1));
    let mut engine = Engine::from_board(board, test_info());
    let mut flow = GameFlow::new(None, "Transport", 0);
    let mut menu = TitleMenu::new(None, "Transport", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;
    flow.begin_paused();

    handle_play_key(
        key(KeyCode::Right),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );

    assert_eq!(flow.mode(), Mode::Paused);
    assert_eq!(engine.player_position(), (1, 1));
    assert!(!engine.info().is_save);
}

// Reference: `InputUpdate` drains the BIOS keyboard buffer on every
// `GamePlayLoop` iteration (`SRC/INPUT.PAS:193-235`), so the paused branch
// moves/unpauses on a movement key (`SRC/GAME.PAS:1544-1567`) without waiting
// for a fresh press. DIV-099 feeds a synthetic repeat for a held direction
// through the same `handle_play_key` path when the terminal exposes key state.
#[test]
fn held_direction_repeat_unpauses_the_paused_branch() {
    let mut engine = Engine::from_board(test_board("HeldPause"), test_info());
    let mut flow = GameFlow::new(None, "HeldPause", 0);
    let mut menu = TitleMenu::new(None, "HeldPause", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;
    flow.begin_paused();

    let mut held = HeldKeys::new(HeldKeyPolling::EventTypes);
    let t0 = Instant::now();
    held.note_at(&key(KeyCode::Right), t0);
    let repeat = held
        .repeat_event_at(t0 + held_keys::TYPEMATIC_INITIAL_DELAY)
        .expect("a held direction yields a repeat after the typematic delay");
    assert_eq!(repeat.kind, KeyEventKind::Repeat);

    handle_play_key(
        repeat,
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );

    assert_eq!(flow.mode(), Mode::Playing);
    assert_eq!(engine.player_position(), (2, 1));
    assert!(engine.info().is_save);
}

// Reference: `InputUpdate` sets `InputShiftPressed` from the live shift state
// whenever a movement delta exists (`SRC/INPUT.PAS:239-242`), so a held
// Shift+direction keeps shooting (`SRC/ELEMENTS.PAS:1351-1355`). The synthetic
// repeat must not silently become a walk.
#[test]
fn held_shift_repeat_shoots_instead_of_walking() {
    let mut board = test_board("HeldShoot");
    board.info.max_shots = 1;
    let mut info = test_info();
    info.ammo = 1;
    let mut engine = Engine::from_board(board, info);
    let mut flow = GameFlow::new(None, "HeldShoot", 0);
    let mut menu = TitleMenu::new(None, "HeldShoot", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;

    let mut held = HeldKeys::new(HeldKeyPolling::EventTypes);
    let t0 = Instant::now();
    held.note_at(
        &KeyEvent::new_with_kind(KeyCode::Right, KeyModifiers::SHIFT, KeyEventKind::Press),
        t0,
    );
    let repeat = held
        .repeat_event_at(t0 + held_keys::TYPEMATIC_INITIAL_DELAY)
        .expect("held shift+direction");

    handle_play_key(
        repeat,
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );

    assert_eq!(engine.info().ammo, 0);
    assert_eq!(engine.player_position(), (1, 1));
    assert_eq!(last_direction, Some((1, 0)));
}

// Reference: the paused branch consumes one key per `InputUpdate` iteration
// (`SRC/GAME.PAS:1534`, `1544-1567`), so a key already consumed this iteration
// wins and a buffered key is consumed before any synthetic repeat; text windows
// keep their own input path. This pins the DIV-099 paused-branch predicate.
#[test]
fn held_repeat_is_only_used_for_an_idle_paused_iteration() {
    assert!(held_repeat_allowed(Mode::Paused, false, false, true));
    assert!(!held_repeat_allowed(Mode::Paused, true, false, true));
    assert!(!held_repeat_allowed(Mode::Paused, false, true, true));
    assert!(!held_repeat_allowed(Mode::Paused, false, false, false));
    assert!(!held_repeat_allowed(Mode::Playing, false, false, true));
    assert!(!held_repeat_allowed(Mode::HelpWindow, false, false, true));
}

// Reference: the cycle-boundary `InputUpdate` consumes a real buffered key
// before anything else (`SRC/GAME.PAS:1589`), and the paused branch already
// consumed this iteration's key, so a held repeat must not move twice (DIV-099).
#[test]
fn cycle_key_prefers_a_buffered_key_and_skips_a_repeat_after_a_consumed_key() {
    let mut held = HeldKeys::new(HeldKeyPolling::EventTypes);
    let t0 = Instant::now();
    held.note_at(&key(KeyCode::Right), t0);
    let mut buffer = input::InputBuffer::default();
    let t1 = t0 + held_keys::TYPEMATIC_INITIAL_DELAY;

    // Empty buffer, nothing consumed: after the typematic delay, the held
    // direction supplies the key.
    assert_eq!(
        cycle_key_at(&mut buffer, &mut held, false, t1).map(|event| event.code),
        Some(KeyCode::Right)
    );

    // A buffered real key wins.
    let t2 = t1 + held_keys::TYPEMATIC_REPEAT_INTERVAL;
    buffer.push(key(KeyCode::Char(' ')));
    assert_eq!(
        cycle_key_at(&mut buffer, &mut held, false, t2).map(|event| event.code),
        Some(KeyCode::Char(' '))
    );

    // A key already consumed this iteration (the paused branch) suppresses the
    // repeat.
    assert_eq!(cycle_key_at(&mut buffer, &mut held, true, t2), None);
}

// Reference: releases clear the held key; a focus loss must not leave a
// direction stuck (DIV-099).
#[test]
fn terminal_events_update_held_state_and_filter_releases() {
    let mut held = HeldKeys::new(HeldKeyPolling::EventTypes);
    let t0 = Instant::now();
    assert_eq!(
        note_terminal_event(Event::Key(key(KeyCode::Up)), &mut held).map(|event| event.code),
        Some(KeyCode::Up)
    );
    let t1 = t0 + held_keys::TYPEMATIC_INITIAL_DELAY + Duration::from_secs(1);
    assert!(held.repeat_event_at(t1).is_some());
    assert_eq!(
        note_terminal_event(
            Event::Key(KeyEvent::new_with_kind(
                KeyCode::Up,
                KeyModifiers::NONE,
                KeyEventKind::Release
            )),
            &mut held
        ),
        None
    );
    assert_eq!(
        held.repeat_event_at(t1 + held_keys::TYPEMATIC_INITIAL_DELAY),
        None
    );

    held.note_at(&key(KeyCode::Down), t1);
    let t2 = t1 + held_keys::TYPEMATIC_INITIAL_DELAY;
    assert!(held.repeat_event_at(t2).is_some());
    assert_eq!(note_terminal_event(Event::FocusLost, &mut held), None);
    assert_eq!(
        held.repeat_event_at(t2 + held_keys::TYPEMATIC_INITIAL_DELAY),
        None
    );
}

// Reference `SRC/ELEMENTS.PAS:1348`, `SRC/GAME.PAS:1382-1383`,
// `SRC/INPUT.PAS:203-237` (DIV-099): after dying and reviving via `?` `+health`
// (`TickTimeDuration == 0`), the game loop runs uncapped, but player movement
// must NOT teleport across the board on a short tap or fire synthetic repeats
// on every uncapped iteration.
#[test]
fn revived_zero_tick_duration_tap_moves_one_tile_without_runaway_repeats() {
    let mut board = test_board("ReviveSpeed");
    board.stats[0].x = 5;
    board.stats[0].y = 5;
    let mut info = test_info();
    info.health = 0;
    let mut engine = Engine::from_board(board, info);
    let mut flow = GameFlow::new(None, "ReviveSpeed", 0);
    let mut menu = TitleMenu::new(None, "ReviveSpeed", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;

    // Dying sets `TickTimeDuration = 0`, and `?` -> `+health` revives while
    // leaving `TickTimeDuration = 0` (`SRC/ELEMENTS.PAS:1348`, `GAME.PAS:1382`).
    step_play_cycle_with_key(
        None,
        0,
        &mut PlayContext {
            engine: &mut engine,
            flow: &mut flow,
            menu: &mut menu,
            screen: &mut screen,
            ui: &mut ui,
        },
        &mut last_direction,
    )
    .unwrap();
    assert_eq!(engine.state().tick_time_duration, 0);
    engine.debug_command("+health");
    assert_eq!(engine.info().health, 50);
    assert_eq!(engine.state().tick_time_duration, 0);
    sync_play_state(&mut engine, &mut flow, &mut ui);
    assert_eq!(flow.mode(), Mode::Playing);

    // Simulate a 60 ms tap of Right across 60 uncapped 1 ms cycles.
    let mut held = HeldKeys::new(HeldKeyPolling::EventTypes);
    let mut buffer = input::InputBuffer::default();
    let t0 = Instant::now();
    let press = key(KeyCode::Right);
    held.note_at(&press, t0);
    buffer.push(press);

    for ms in 0..60 {
        let now = t0 + Duration::from_millis(ms);
        let cycle_input = cycle_key_at(&mut buffer, &mut held, false, now);
        step_play_cycle_with_key(
            cycle_input,
            0,
            &mut PlayContext {
                engine: &mut engine,
                flow: &mut flow,
                menu: &mut menu,
                screen: &mut screen,
                ui: &mut ui,
            },
            &mut last_direction,
        )
        .unwrap();
    }

    assert_eq!(
        engine.player_position(),
        (6, 5),
        "a 60 ms tap at TickTimeDuration == 0 must move exactly one tile"
    );
}

// Reference: `ElementBoardEdgeTouch` zeroes the input delta after a
// successful transition (`SRC/ELEMENTS.PAS:1251-1252`), so a plain-tile
// edge crossing does not set `IsSave`.
#[test]
fn board_edge_transition_does_not_save() {
    let mut board = test_board("Edge");
    board.stats[0].x = 60;
    board.stats[0].y = 12;
    board.tiles[0][0] = Tile::default();
    board.tiles[11][59] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    board.info.neighbor_boards[3] = 1;
    let world = World {
        info: test_info(),
        boards: vec![board, test_board("Neighbor")],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).expect("build engine");
    let mut flow = GameFlow::new(None, "Edge", 0);
    let mut menu = TitleMenu::new(None, "Edge", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;

    handle_play_key(
        key(KeyCode::Right),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );

    assert_eq!(engine.info().current_board, 1);
    assert_eq!(engine.player_position(), (1, 12));
    assert!(!engine.info().is_save);
}

// Reference: `ElementPassageTouch` also zeroes the input delta
// (`SRC/ELEMENTS.PAS:1090-1095`), so a passage teleport does not set
// `IsSave`.
#[test]
fn passage_touch_does_not_save() {
    let mut board = test_board("Passage");
    board.tiles[0][1] = Tile {
        element: E_PASSAGE,
        color: 0x0F,
    };
    let passage = test_stat(2, 1);
    board.stats.push(Stat { p3: 1, ..passage });
    let mut destination = test_board("Destination");
    destination.tiles[2][2] = Tile {
        element: E_PASSAGE,
        color: 0x0F,
    };
    let world = World {
        info: test_info(),
        boards: vec![board, destination],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).expect("build engine");
    let mut flow = GameFlow::new(None, "Passage", 0);
    let mut menu = TitleMenu::new(None, "Passage", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;

    handle_play_key(
        key(KeyCode::Right),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );

    assert_eq!(engine.info().current_board, 1);
    assert!(!engine.info().is_save);
    // Reference: `BoardPassageTeleport` sets `GamePaused := true`
    // (`SRC/GAME.PAS:1348`).
    assert_eq!(flow.mode(), Mode::Paused);

    // A subsequent successful move unpauses (`GAME.PAS:1544-1567`).
    handle_play_key(
        key(KeyCode::Right),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );
    assert_eq!(flow.mode(), Mode::Playing);
}

// Reference: `DamageStat(0)` sets `GamePaused := true` after a
// `ReenterWhenZapped` teleport (`SRC/GAME.PAS:1192`); the same-tick
// movement branch moves once from the start but does not unpause
// (`SRC/ELEMENTS.PAS:1391-1404`). The paused flow then unpauses and sets
// `IsSave` only after a fresh successful move (`SRC/GAME.PAS:1544-1567`).
#[test]
fn reenter_continues_the_move_and_stays_paused() {
    let mut board = test_board("Reenter");
    board.info.reenter_when_zapped = true;
    board.stats[0].x = 2;
    board.tiles[0][0] = Tile::default();
    board.tiles[0][1] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    board.tiles[0][2] = Tile {
        element: E_BEAR,
        color: 0x0E,
    };
    board.stats.push(test_stat(3, 1));
    let mut engine = Engine::from_board(board, test_info());
    let mut flow = GameFlow::new(None, "Reenter", 0);
    let mut menu = TitleMenu::new(None, "Reenter", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;

    handle_play_key(
        key(KeyCode::Right),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );

    assert_eq!(flow.mode(), Mode::Paused);
    assert_eq!(engine.player_position(), (2, 1));
    assert_eq!(engine.info().health, 90);
    assert!(!engine.info().is_save);

    // A fresh successful move from the paused state unpauses and sets
    // `IsSave`, matching the reference's paused branch.
    handle_play_key(
        key(KeyCode::Right),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );
    assert_eq!(flow.mode(), Mode::Playing);
    assert_eq!(engine.player_position(), (3, 1));
    assert!(engine.info().is_save);
}

// Reference: a move already in the paused branch performs its touch,
// re-enter, move, and unpause in the same iteration
// (`SRC/GAME.PAS:1539-1567`); it must not be paused again.
#[test]
fn paused_reenter_move_unpauses_and_sets_is_save() {
    let mut board = test_board("ReenterPaused");
    board.info.reenter_when_zapped = true;
    board.info.start_player_x = 1;
    board.info.start_player_y = 1;
    board.stats[0].x = 2;
    board.tiles[0][0] = Tile::default();
    board.tiles[0][1] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    board.tiles[0][2] = Tile {
        element: E_BEAR,
        color: 0x0E,
    };
    board.stats.push(test_stat(3, 1));
    let mut engine = Engine::from_board(board, test_info());
    let mut flow = GameFlow::new(None, "ReenterPaused", 0);
    flow.begin_paused();
    let mut menu = TitleMenu::new(None, "ReenterPaused", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;

    handle_play_key(
        key(KeyCode::Right),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );

    assert_eq!(flow.mode(), Mode::Playing);
    assert_eq!(engine.player_position(), (2, 1));
    assert_eq!(engine.info().health, 90);
    assert!(engine.info().is_save);
}

// Reference: `World.Info.IsSave` is set on the paused/unpause path
// (`SRC/GAME.PAS:1566`), not on every successful move. A normal move keeps
// the live game resumable from the title menu.
#[test]
fn a_normal_move_does_not_mark_the_world_as_a_save() {
    let mut board = test_board("Normal");
    board.tiles[0][1] = Tile::default();
    let mut engine = Engine::from_board(board, test_info());
    let mut flow = GameFlow::new(None, "Normal", 0);
    let mut menu = TitleMenu::new(None, "Normal", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;

    handle_play_key(
        key(KeyCode::Right),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );

    assert_eq!(flow.mode(), Mode::Playing);
    assert_eq!(engine.player_position(), (2, 1));
    assert!(!engine.info().is_save);
}

// Reference: a transporter/passage/edge touch zeroes the global input delta
// (`SRC/ELEMENTS.PAS:649-650`, `1090-1095`, `1251-1252`), so stat-backed
// player clones must not move in that cycle.
#[test]
fn cancelled_player_move_zeroes_the_clone_input() {
    let mut board = test_board("Cancel");
    let mut transporter = test_stat(2, 1);
    transporter.step_x = 1;
    transporter.step_y = 0;
    board.stats.push(transporter);
    board.tiles[0][1] = Tile {
        element: E_TRANSPORTER,
        color: 0x0F,
    };
    let clone_id = board.stats.len();
    board.stats.push(test_stat(5, 5));
    board.tiles[4][4] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };

    let mut engine = Engine::from_board(board, test_info());
    let mut flow = GameFlow::new(None, "Cancel", 0);
    let mut menu = TitleMenu::new(None, "Cancel", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;

    handle_play_key(
        key(KeyCode::Right),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );
    assert!(engine.state().move_cancelled_by_touch());
    // The transporter moved the player; the clone must still stay put.
    assert_eq!(engine.player_position(), (3, 1));

    engine.tick().expect("tick");
    assert_eq!(engine.state().board.stats[clone_id].x, 5);
    assert_eq!(engine.state().board.stats[clone_id].y, 5);
}

#[derive(Default)]
struct RecordingState {
    played: Option<(SoundStep, u32)>,
    paused: Option<bool>,
    cleared: bool,
    failed: bool,
    blips: u32,
}

struct RecordingSink {
    state: Arc<Mutex<RecordingState>>,
    sequencer: Sequencer,
}

impl SoundQueueOutput for RecordingSink {
    fn replace(&mut self, generation: u32, priority: i32, steps: &[SoundStep]) {
        self.sequencer.replace(generation, priority, steps);
    }

    fn append(&mut self, steps: &[SoundStep]) {
        self.sequencer.append(steps);
    }

    fn clear_program(&mut self) {
        self.sequencer.clear();
    }

    fn is_playing(&self) -> bool {
        self.sequencer.is_playing()
    }

    fn position_for(&self, generation: u32) -> usize {
        if self.sequencer.generation() == generation {
            self.sequencer.started()
        } else {
            0
        }
    }
}

impl AudioSink for RecordingSink {
    fn play(&mut self, step: SoundStep, tick_ms: u32) -> Result<(), AudioError> {
        self.state.lock().expect("recording sink").played = Some((step, tick_ms));
        Ok(())
    }

    fn play_blip(&mut self) -> Result<(), AudioError> {
        self.state.lock().expect("recording sink").blips += 1;
        Ok(())
    }

    fn set_paused(&mut self, paused: bool) {
        self.state.lock().expect("recording sink").paused = Some(paused);
    }

    fn clear(&mut self) {
        self.state.lock().expect("recording sink").cleared = true;
    }

    fn is_failed(&self) -> bool {
        self.state.lock().expect("recording sink").failed
    }
}

fn recording_audio() -> (PlayAudio, Arc<Mutex<RecordingState>>) {
    let state = Arc::new(Mutex::new(RecordingState::default()));
    let sink = RecordingSink {
        state: Arc::clone(&state),
        sequencer: Sequencer::default(),
    };
    let player = PitchPlayer::with_sink(Box::new(sink));
    (
        PlayAudio {
            player: Some(player),
            bell_only: false,
            bell: Sequencer::default(),
            bell_anchor: Instant::now(),
            bell_paused: false,
            enabled: true,
            current_generation: 0,
            current_priority: -1,
        },
        state,
    )
}

// DIV-033/DIV-037 (platform, ADR 0028 amendment): the DOS PC speaker is always
// present, so every initialization or playback failure is a port limit. Each
// failure switches the session to the main-thread bell sequencer; no device is
// retried, so a headless/SSH session stays silent on stderr after the first
// probe.
#[test]
fn every_audio_failure_uses_the_bell_fallback_without_a_player() {
    let failures = [
        AudioError::NoDevice,
        AudioError::UnsupportedFormat,
        AudioError::Device("probe failed".to_string()),
        AudioError::BuildStream("build failed".to_string()),
        AudioError::StartStream("start failed".to_string()),
        AudioError::Playback("playback failed".to_string()),
    ];
    for error in failures {
        let mut audio = PlayAudio::from_result(Err(error));
        assert!(audio.bell_only);
        assert!(audio.player.is_none());
        audio.replace(
            1,
            2,
            &[SoundStep {
                tone: 48,
                duration: 1,
            }],
        );
        assert!(audio.advance_bell(Instant::now() + PIT_TICK));
    }
}

// Reference: a missing audio device falls back to the terminal bell while
// keeping the game playable (ADR 0028). The fallback still advances on the
// independent PIT clock, so `#PLAY` tempo does not depend on game speed.
#[test]
fn missing_audio_device_falls_back_to_the_bell() {
    let mut audio = PlayAudio::from_result(Err(AudioError::NoDevice));
    assert!(audio.bell_only);
    assert!(audio.player.is_none());

    audio.replace(
        1,
        2,
        &[SoundStep {
            tone: 48,
            duration: 1,
        }],
    );
    let start = Instant::now();
    assert!(!audio.advance_bell(start));
    assert!(audio.advance_bell(start + PIT_TICK));
    assert!(!audio.advance_bell(start + PIT_TICK * 2));
    assert!(!audio.is_playing());
}

#[test]
fn audio_uses_the_player_when_available() {
    let (mut audio, _state) = recording_audio();
    audio.replace(
        1,
        2,
        &[SoundStep {
            tone: 48,
            duration: 2,
        }],
    );
    assert!(audio.is_playing());
    assert!(!audio.bell_only);
}

#[test]
fn blip_failure_switches_to_the_bell_permanently() {
    struct FailingSink;
    impl SoundQueueOutput for FailingSink {}
    impl AudioSink for FailingSink {
        fn play(&mut self, _step: SoundStep, _tick_ms: u32) -> Result<(), AudioError> {
            Err(AudioError::Playback("failed".to_string()))
        }
        fn play_blip(&mut self) -> Result<(), AudioError> {
            Err(AudioError::Playback("failed".to_string()))
        }
        fn set_paused(&mut self, _paused: bool) {}
        fn clear(&mut self) {}
        fn is_failed(&self) -> bool {
            false
        }
    }

    let mut audio = PlayAudio {
        player: Some(PitchPlayer::with_sink(Box::new(FailingSink))),
        bell_only: false,
        bell: Sequencer::default(),
        bell_anchor: Instant::now(),
        bell_paused: false,
        enabled: true,
        current_generation: 0,
        current_priority: -1,
    };
    audio.play_blip();
    assert!(audio.bell_only);
    assert!(audio.player.is_none());

    audio.replace(
        1,
        2,
        &[SoundStep {
            tone: 48,
            duration: 1,
        }],
    );
    assert!(audio.advance_bell(Instant::now() + PIT_TICK));
}

#[test]
fn stream_failure_switches_to_the_bell_permanently() {
    let (mut audio, state) = recording_audio();
    state.lock().expect("recording sink").failed = true;
    audio.replace(
        1,
        2,
        &[SoundStep {
            tone: 48,
            duration: 1,
        }],
    );
    assert!(audio.bell_only);
    assert!(audio.player.is_none());
}

#[test]
fn audio_pause_and_clear_are_forwarded_to_the_player() {
    let (mut audio, state) = recording_audio();
    audio.set_paused(true);
    assert_eq!(state.lock().expect("recording sink").paused, Some(true));
    audio.set_paused(false);
    assert_eq!(state.lock().expect("recording sink").paused, Some(false));
    audio.clear();
    assert!(state.lock().expect("recording sink").cleared);
}

#[test]
fn monitor_ticks_only_while_the_monitor_is_shown() {
    let path = demo_path();
    let data = fs::read(&path).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let mut engine = Engine::new(&world).expect("build engine");
    assert!(engine.enter_monitor());
    let mut menu = TitleMenu::new(Some(&path), "DEMO", engine.info().current_board);

    // `GameTitleLoop` ticks board 0 in monitor mode (`SRC/GAME.PAS:1619-1626`).
    assert!(monitor_ticks(Screen::Menu, &menu, &engine));

    // The speed slider is a blocking modal (`SRC/GAME.PAS:1655-1658`).
    menu.handle_key(key(KeyCode::Char('s')));
    assert_eq!(menu.mode(), MenuMode::Speed);
    assert!(!monitor_ticks(Screen::Menu, &menu, &engine));
    assert!(!monitor_ticks(Screen::Play, &menu, &engine));
}

// DIV-065: the startup phase ends after `JustStarted`/About closes so the
// caller loads the startup world (`SRC/GAME.PAS:1488-1497`). An absent About
// resource also ends the phase immediately.
#[test]
fn startup_phase_ends_after_about_closes() {
    assert!(!startup_phase_ready(false, MenuMode::Monitor));
    assert!(!startup_phase_ready(true, MenuMode::About));
    assert!(startup_phase_ready(true, MenuMode::Monitor));
    assert!(startup_phase_ready(true, MenuMode::Configure));
}

// Reference `SRC/ZZT.PAS:158, 164`, `SRC/GAME.PAS:1485-1509`: during
// `JustStarted` (`startup_phase`), closing `GameConfigure` and opening
// `About ZZT...` must keep the `VideoInstall(80, Blue)` solid-blue backdrop
// (not the yellow-bordered blank `WorldCreate` board) and leave sidebar row 5
// blank until `JustStarted` finishes.
#[test]
fn startup_phase_keeps_solid_blue_backdrop_after_configure_closes() {
    let mut engine = Engine::new(&crate::editor::world_create()).unwrap();
    let flow = GameFlow::new(None, "", 0);
    let menu = TitleMenu::new(None, "", 0);
    let mut ui = PlayUi::new();
    ui.startup_phase = true;

    ui.rebuild_screen(&mut engine, Screen::Menu, &menu, flow.sound_enabled());
    finish_title_modal_key(&mut engine, &flow, &menu, Screen::Menu, &mut ui);

    let corner = ui.screen.cell(0, 0).expect("top-left cell");
    assert_eq!(
        corner.glyph, b' ',
        "top-left must not draw the yellow border"
    );
    assert_eq!(corner.attribute, 0x17, "top-left must use blue ClrScr $17");
    let center = ui.screen.cell(29, 11).expect("center cell");
    assert_eq!(
        center.glyph, b' ',
        "center must not draw the WorldCreate player"
    );
    assert_eq!(center.attribute, 0x17);

    let row5: String = (render::BOARD_WIDTH as u16 + 1..render::SCREEN_WIDTH as u16)
        .map(|x| cp437::cp437_char(ui.screen.cell(x, 5).unwrap().glyph))
        .collect();
    assert!(
        row5.trim().is_empty(),
        "row 5 must stay blank before JustStarted ends, got {row5:?}"
    );
}

// Reference: `GameTitleLoop` sets `JustStarted` and `GamePlayLoop` shows About
// on its first entry (`SRC/GAME.PAS:1616`, `1488-1489`); `GameConfigure` runs
// before the title loop (`SRC/ZZT.PAS:154-155`), so an open configuration
// screen delays it. The flag is one-shot, so a dismissed About does not reopen.
#[test]
fn startup_about_is_one_shot_and_waits_for_the_configuration_screen() {
    let mut counter = TickTimeCounter::stale(Instant::now());
    let mut held = HeldKeys::new(HeldKeyPolling::KeyRepeat);
    let mut probe_failed = false;
    let mut options = LoopOptions {
        configure_before_play: false,
        startup_about: true,
        startup_phase: false,
        tick_counter: &mut counter,
        held_keys: &mut held,
        audio_probe_failed: &mut probe_failed,
    };
    assert!(!take_startup_about(
        &mut options,
        Screen::Menu,
        MenuMode::Configure
    ));
    assert!(options.startup_about);
    assert!(take_startup_about(
        &mut options,
        Screen::Menu,
        MenuMode::Monitor
    ));
    assert!(!options.startup_about);
    assert!(!take_startup_about(
        &mut options,
        Screen::Menu,
        MenuMode::Monitor
    ));

    let mut play_counter = TickTimeCounter::stale(Instant::now());
    let mut play_held = HeldKeys::new(HeldKeyPolling::KeyRepeat);
    let mut play_probe_failed = false;
    let mut play = LoopOptions {
        configure_before_play: false,
        startup_about: true,
        startup_phase: false,
        tick_counter: &mut play_counter,
        held_keys: &mut play_held,
        audio_probe_failed: &mut play_probe_failed,
    };
    assert!(!take_startup_about(
        &mut play,
        Screen::Play,
        MenuMode::Monitor
    ));
    assert!(play.startup_about);
}

// Reference: `ElementMonitorTick` exits `GamePlayLoop` for this key set
// (`SRC/ELEMENTS.PAS:1497-1501`); `N` has no title case but still exits.
#[test]
fn monitor_command_keys_match_the_reference_exit_set() {
    for code in [
        KeyCode::Esc,
        KeyCode::Char('A'),
        KeyCode::Char('e'),
        KeyCode::Char('H'),
        KeyCode::Char('n'),
        KeyCode::Char('P'),
        KeyCode::Char('q'),
        KeyCode::Char('R'),
        KeyCode::Char('s'),
        KeyCode::Char('W'),
        KeyCode::Char('|'),
    ] {
        assert!(is_monitor_command_key(key(code)), "{code:?}");
    }
    for code in [
        KeyCode::Char('B'),
        KeyCode::Char('c'),
        KeyCode::Char('x'),
        KeyCode::Up,
    ] {
        assert!(!is_monitor_command_key(key(code)), "{code:?}");
    }
}

// Reference: a command key exits `GamePlayLoop` and clears the cue
// (`SRC/GAME.PAS:1594`); a command that stays on the monitor re-enters and
// clears the message (`1504`); a modal close re-enters without clearing audio.
#[test]
fn monitor_transition_handles_modal_and_immediate_reentry() {
    // A non-command key stays in the loop.
    assert_eq!(
        monitor_transition(true, false, Screen::Menu, MenuMode::Monitor, true),
        MonitorTransition::None
    );
    // A command key that opens a modal leaves the loop.
    assert_eq!(
        monitor_transition(true, true, Screen::Menu, MenuMode::About, true),
        MonitorTransition::Leave
    );
    // A command key that stays on the monitor re-enters and clears the cue.
    assert_eq!(
        monitor_transition(true, true, Screen::Menu, MenuMode::Monitor, true),
        MonitorTransition::Reenter { clear_audio: true }
    );
    // A modal closing back to the monitor refreshes without clearing audio.
    assert_eq!(
        monitor_transition(false, false, Screen::Menu, MenuMode::Monitor, true),
        MonitorTransition::Reenter { clear_audio: false }
    );
    // A command key that starts play leaves the monitor even though
    // `leave_monitor` has already cleared `monitor_mode`.
    assert_eq!(
        monitor_transition(true, true, Screen::Play, MenuMode::Monitor, false),
        MonitorTransition::Leave
    );
    // A direct-play `--configure` transition is not in monitor mode.
    assert_eq!(
        monitor_transition(false, false, Screen::Menu, MenuMode::Monitor, false),
        MonitorTransition::None
    );
}

// Reference: `GamePlayLoop` calls `InputUpdate` at the cycle boundary and
// ticks stat 0, the `E_MONITOR` tile (`SRC/GAME.PAS:1580-1591`, `1500-1502`).
// `ElementMonitorTick` sets `GamePlayExitRequested` (`SRC/ELEMENTS.PAS:1497-1501`),
// the loop exits and restores the player tile (`SRC/GAME.PAS:1594-1605`), and
// only then does `GameTitleLoop` handle the key (`1628-1676`). The port must
// therefore feed the key to the monitor stat before it opens the modal.
#[test]
fn monitor_command_is_handled_after_the_monitor_stat_requests_exit() {
    let mut engine = Engine::from_board(test_board("Title"), test_info());
    assert!(engine.enter_monitor());
    engine.state_mut().tick = 0;
    let (x, y) = engine.player_position();
    let mut flow = GameFlow::new(None, "Title", 0);
    let mut menu = TitleMenu::new(None, "Title", 0);
    let mut screen = Screen::Menu;
    let mut world_path = None;
    let mut ui = PlayUi::new();

    // The cycle boundary: `InputUpdate` hands `W` to stat 0.
    engine.set_monitor_input(Some(b'W'));
    engine.tick_monitor().expect("monitor tick");
    assert!(engine.take_monitor_exit_requested());

    // `GameTitleLoop` handles the key after the monitor loop exits.
    let outcome = handle_monitor_command(
        None,
        key(KeyCode::Char('w')),
        PlayContext {
            engine: &mut engine,
            flow: &mut flow,
            menu: &mut menu,
            screen: &mut screen,
            ui: &mut ui,
        },
        &mut world_path,
    );
    assert_eq!(outcome, None);
    assert_eq!(menu.mode(), MenuMode::WorldPicker);
    assert_eq!(engine.tile(x, y).expect("stat-0 tile").element, E_PLAYER);
    assert!(engine.is_monitor_mode());
}

// Reference: `GamePlayLoop` clears sidebar row 5 at the monitor exit
// (`SRC/GAME.PAS:1600-1601`) before `GameTitleLoop` handles the modal key
// (`1628-1676`). The modal blocks the loop, so the base screen keeps the clear
// until the next `GamePlayLoop` entry writes `Pick a command:` again
// (`1503-1506`). The TUI must not rebuild the monitor sidebar while the modal
// is open (DIV-158, ADR 0062).
#[test]
fn monitor_modal_open_keeps_the_cleared_row_five_in_the_buffer() {
    let mut engine = Engine::from_board(test_board("Title"), test_info());
    assert!(engine.enter_monitor());
    engine.state_mut().tick = 0;
    let mut flow = GameFlow::new(None, "Title", 0);
    let mut menu = TitleMenu::new(None, "Title", 0);
    let mut screen = Screen::Menu;
    let mut world_path = None;
    let mut ui = PlayUi::new();
    ui.rebuild_screen(&mut engine, Screen::Menu, &menu, true);
    assert!(buffer_sidebar_row(&ui.screen, 5).contains("Pick a command:"));

    // `W` opens the world picker after the monitor loop exits.
    engine.set_monitor_input(Some(b'W'));
    engine.tick_monitor().expect("monitor tick");
    assert!(engine.take_monitor_exit_requested());
    let outcome = handle_monitor_command(
        None,
        key(KeyCode::Char('w')),
        PlayContext {
            engine: &mut engine,
            flow: &mut flow,
            menu: &mut menu,
            screen: &mut screen,
            ui: &mut ui,
        },
        &mut world_path,
    );
    assert_eq!(outcome, None);
    assert_eq!(menu.mode(), MenuMode::WorldPicker);
    assert_eq!(screen, Screen::Menu);
    assert!(
        !buffer_sidebar_row(&ui.screen, 5).contains("Pick a command:"),
        "the open modal keeps the monitor-exit row-5 clear"
    );
}

// Reference: `SidebarPromptSlider(true, 66, 21, 'Game speed:;FS', TickSpeed)`
// clears rows 21-23, writes the editable prompt at column 66 in `$1F`, the
// `F....:....S` scale in `$1E`, and the `$9F` marker at column 67 + speed on
// every speed-screen key (`SRC/GAME.PAS:458-499`). The speed modal blocks
// `GamePlayLoop`, so the buffer must receive those writes rather than a
// monitor-sidebar rebuild (DIV-158).
#[test]
fn speed_screen_updates_the_slider_marker_in_the_buffer() {
    let mut engine = Engine::from_board(test_board("Speed"), test_info());
    assert!(engine.enter_monitor());
    engine.state_mut().tick = 0;
    let mut flow = GameFlow::new(None, "Speed", 0);
    let mut menu = TitleMenu::new(None, "Speed", 0);
    let mut screen = Screen::Menu;
    let mut world_path = None;
    let mut ui = PlayUi::new();
    ui.rebuild_screen(&mut engine, Screen::Menu, &menu, true);
    engine.state_mut().clear_screen_events();

    // Open the speed screen from the monitor (`S`).
    engine.set_monitor_input(Some(b'S'));
    engine.tick_monitor().expect("monitor tick");
    assert!(engine.take_monitor_exit_requested());
    handle_monitor_command(
        None,
        key(KeyCode::Char('s')),
        PlayContext {
            engine: &mut engine,
            flow: &mut flow,
            menu: &mut menu,
            screen: &mut screen,
            ui: &mut ui,
        },
        &mut world_path,
    );
    assert_eq!(menu.mode(), MenuMode::Speed);
    let marker = |ui: &PlayUi| {
        buffer_sidebar_row(&ui.screen, 22)
            .chars()
            .position(|character| character == crate::cp437::cp437_char(31))
    };
    assert_eq!(marker(&ui), Some(7 + menu.speed() as usize));
    // The editable prompt replaces the monitor ` S ` on row 21.
    let row21 = buffer_sidebar_row(&ui.screen, 21);
    assert_eq!(row21.chars().nth(2), Some(' '));
    assert_eq!(
        row21.chars().skip(6).take(11).collect::<String>(),
        "Game speed:"
    );

    // A Right key moves the marker without a monitor re-entry.
    handle_menu_key(
        None,
        key(KeyCode::Right),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut world_path,
    );
    assert_eq!(menu.mode(), MenuMode::Speed);
    ui.drain(&mut engine);
    assert_eq!(marker(&ui), Some(7 + menu.speed() as usize));
}

// Reference: `GamePlayLoop` exits with `SoundClearQueue` (`SRC/GAME.PAS:1594`)
// before `GameTitleLoop` handles the command key (`1628-1676`). A title modal
// must therefore start with the old title cue gone; a cue queued by the modal
// itself (for example the `GameDebugPrompt` completion cue, `1405`) comes after
// the clear.
#[test]
fn monitor_exit_clears_the_title_cue_before_the_modal_key() {
    let mut engine = Engine::from_board(test_board("Title"), test_info());
    assert!(engine.enter_monitor());
    engine.state_mut().tick = 0;
    engine
        .state_mut()
        .sounds
        .push(SoundRequest::from_bytes(2, &[48, 2]));
    assert_eq!(engine.state().sounds.len(), 1);
    let (x, y) = engine.player_position();
    let mut flow = GameFlow::new(None, "Title", 0);
    let mut menu = TitleMenu::new(None, "Title", 0);
    let mut screen = Screen::Menu;
    let mut world_path = None;
    let mut ui = PlayUi::new();

    // The cycle boundary hands `W` to stat 0, which exits `GamePlayLoop`.
    engine.set_monitor_input(Some(b'W'));
    engine.tick_monitor().expect("monitor tick");
    assert!(engine.take_monitor_exit_requested());

    // `GameTitleLoop` handles `W` after the exit clear.
    let outcome = handle_monitor_command(
        None,
        key(KeyCode::Char('w')),
        PlayContext {
            engine: &mut engine,
            flow: &mut flow,
            menu: &mut menu,
            screen: &mut screen,
            ui: &mut ui,
        },
        &mut world_path,
    );
    assert_eq!(outcome, None);
    assert_eq!(menu.mode(), MenuMode::WorldPicker);
    assert!(
        engine.state().sounds.is_empty(),
        "the exit clear drops the staged title cue before the modal opens"
    );
    assert_eq!(engine.tile(x, y).expect("stat-0 tile").element, E_PLAYER);
    assert!(engine.is_monitor_mode());
}

// Reference: `GameTitleLoop` runs `GamePlayLoop` only on its inner loop
// (`SRC/GAME.PAS:1621-1626`); every modal branch (`1628-1676`) blocks, so the
// title board stops ticking while the modal owns the screen. On close the loop
// re-enters `GamePlayLoop`, which reasserts the monitor tile, clears the
// message, and runs `CurrentTick := Random(100)` (`1500-1506`, `1515`).
#[test]
fn title_modal_freezes_the_monitor_tick_until_the_loop_reenters() {
    let directory =
        std::env::temp_dir().join(format!("zzt-port-title-modal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("create temp dir");
    std::fs::write(directory.join("ABOUT.HLP"), b"About text\r\n").expect("write ABOUT");
    let world = directory.join("TITLE.ZZT");
    std::fs::write(&world, b"placeholder").expect("write world");

    let mut engine = Engine::from_board(test_board("Title"), test_info());
    engine.seed_rng(12345);
    assert!(engine.enter_monitor());
    engine.state_mut().tick = 0;
    let (x, y) = engine.player_position();
    let mut flow = GameFlow::new(None, "Title", 0);
    let mut menu = TitleMenu::new(Some(&world), "Title", 0);
    let mut screen = Screen::Menu;
    let mut world_path = Some(world);
    let mut ui = PlayUi::new();

    engine.set_monitor_input(Some(b'A'));
    engine.tick_monitor().expect("monitor tick");
    assert!(engine.take_monitor_exit_requested());
    assert_eq!(engine.state().tick, 1);

    // `A` opens About after the monitor loop exit.
    assert!(
        handle_monitor_command(
            None,
            key(KeyCode::Char('a')),
            PlayContext {
                engine: &mut engine,
                flow: &mut flow,
                menu: &mut menu,
                screen: &mut screen,
                ui: &mut ui
            },
            &mut world_path
        )
        .is_none()
    );
    assert_eq!(menu.mode(), MenuMode::About);
    // The modal blocks the title tick; the cycle phase does not advance.
    assert!(!monitor_ticks(Screen::Menu, &menu, &engine));
    assert!(ticks_frozen(
        Screen::Menu,
        &flow,
        false,
        monitor_ticks(Screen::Menu, &menu, &engine)
    ));
    assert_eq!(engine.state().tick, 1);
    assert_eq!(engine.tile(x, y).expect("stat-0 tile").element, E_PLAYER);

    // Closing About returns to `GameTitleLoop`, which re-enters `GamePlayLoop`.
    assert!(
        handle_menu_key(
            None,
            key(KeyCode::Esc),
            &mut engine,
            &mut flow,
            &mut menu,
            &mut screen,
            &mut world_path,
        )
        .is_none()
    );
    assert_eq!(menu.mode(), MenuMode::Monitor);
    assert_eq!(
        monitor_transition(
            false,
            false,
            Screen::Menu,
            menu.mode(),
            engine.is_monitor_mode()
        ),
        MonitorTransition::Reenter { clear_audio: false }
    );
    engine.refresh_monitor();
    assert_eq!(engine.tile(x, y).expect("stat-0 tile").element, E_MONITOR);
    assert!(monitor_ticks(Screen::Menu, &menu, &engine));
    // Seed 12345's second `Random(100)` is 63 (computed independently from the
    // TP 5.5 LCG, not with `Rng`), matching the play-entry randomization.
    assert_eq!(engine.state().tick, 63);
    let _ = std::fs::remove_dir_all(&directory);
}

// Reference: the sound timer runs on the 18.2 Hz PIT clock, independent of the
// game and title tick rates (`SRC/SOUNDS.PAS:184-216`). The bell fallback must
// keep that cadence when no device is available.
#[test]
fn bell_fallback_advances_on_the_pit_clock() {
    let mut audio = PlayAudio::from_result(Err(AudioError::NoDevice));
    audio.replace(
        1,
        2,
        &[SoundStep {
            tone: 48,
            duration: 2,
        }],
    );
    let start = Instant::now();
    assert!(!audio.advance_bell(start));
    assert!(audio.advance_bell(start + PIT_TICK));
    assert!(!audio.advance_bell(start + PIT_TICK * 2));
    assert!(!audio.advance_bell(start + PIT_TICK * 3));
    assert!(!audio.is_playing());
}

#[test]
fn bell_paused_resumes_at_the_next_pit_unit() {
    let mut audio = PlayAudio::from_result(Err(AudioError::NoDevice));
    audio.replace(
        1,
        2,
        &[SoundStep {
            tone: 48,
            duration: 2,
        }],
    );
    let start = Instant::now();
    audio.set_paused(true);
    // Five seconds of paused time must not fast-forward through the program.
    assert!(!audio.advance_bell(start + Duration::from_secs(5)));
    audio.set_paused(false);
    assert!(audio.advance_bell(start + Duration::from_secs(5) + PIT_TICK));
    assert!(!audio.advance_bell(start + Duration::from_secs(5) + PIT_TICK * 2));
    assert!(!audio.advance_bell(start + Duration::from_secs(5) + PIT_TICK * 3));
    assert!(!audio.is_playing());
}

#[test]
fn bell_fallback_respects_sound_enabled() {
    let mut audio = PlayAudio::from_result(Err(AudioError::NoDevice));
    audio.replace(
        1,
        2,
        &[SoundStep {
            tone: 48,
            duration: 1,
        }],
    );
    audio.set_enabled(false);
    assert!(!audio.advance_bell(Instant::now() + PIT_TICK));
    assert!(!audio.is_playing());
}

#[test]
fn monitor_cues_reach_the_audio_output() {
    let path = demo_path();
    let data = fs::read(&path).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let mut engine = Engine::new(&world).expect("build engine");
    let mut ui = PlayUi::new();
    let (audio, _state) = recording_audio();
    ui.audio = audio;
    ui.audio_opened = true;

    engine
        .state_mut()
        .sounds
        .push(crate::sound::SoundRequest::from_bytes(2, &[48, 1]));
    drain_monitor_cues(&mut ui, &mut engine, true);

    assert!(engine.state().sounds.is_empty());
    assert!(ui.audio.is_playing());
    assert_eq!(
        ui.sound.program(),
        &[SoundStep {
            tone: 48,
            duration: 1
        }]
    );
}

// Reference: muted monitor cues must neither play nor probe the audio device
// (`SRC/SOUNDS.PAS:192-195`, DIV-033).
#[test]
fn monitor_cues_respect_the_global_sound_toggle() {
    let path = demo_path();
    let data = fs::read(&path).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let mut engine = Engine::new(&world).expect("build engine");
    let mut ui = PlayUi::new();
    let (audio, _state) = recording_audio();
    ui.audio = audio;
    assert!(!ui.audio_opened);

    engine
        .state_mut()
        .sounds
        .push(crate::sound::SoundRequest::from_bytes(2, &[48, 1]));
    drain_monitor_cues(&mut ui, &mut engine, false);

    assert!(
        !ui.audio_opened,
        "muted monitor cues must not probe the audio device (A10-8)"
    );
    assert!(!ui.audio.enabled);
    assert!(engine.state().sounds.is_empty());
}

// Reference: a carried audio-probe failure skips re-probing and selects the
// bell fallback directly (ADR 0064 amendment, DIV-033).
#[test]
fn carried_audio_probe_failure_skips_reprobe() {
    let mut ui = PlayUi::with_audio_probe_failed(true);
    ui.ensure_audio();
    assert!(ui.audio_opened);
    assert!(ui.audio.bell_only);
    assert!(ui.audio.player.is_none());
    assert!(ui.audio_probe_failed());
}

// Reference: when pitched audio fails mid-song during `append`, the bell
// fallback must preserve `SoundQueue`'s active generation instead of leaving it
// at `0` so `position_for` keeps tracking progress.
#[test]
fn failed_program_append_syncs_bell_generation() {
    struct FailingAppendSink {
        failed: bool,
    }
    impl SoundQueueOutput for FailingAppendSink {
        fn replace(&mut self, _generation: u32, _priority: i32, _steps: &[SoundStep]) {}
        fn append(&mut self, _steps: &[SoundStep]) {
            self.failed = true;
        }
        fn is_playing(&self) -> bool {
            !self.failed
        }
        fn position_for(&self, _generation: u32) -> usize {
            0
        }
    }
    impl crate::audio::AudioSink for FailingAppendSink {
        fn play(&mut self, _step: SoundStep, _tick_ms: u32) -> Result<(), AudioError> {
            Ok(())
        }
        fn set_paused(&mut self, _paused: bool) {}
        fn clear(&mut self) {}
        fn is_failed(&self) -> bool {
            self.failed
        }
    }

    let mut audio = PlayAudio {
        player: Some(PitchPlayer::with_sink(Box::new(FailingAppendSink {
            failed: false,
        }))),
        bell_only: false,
        bell: Sequencer::default(),
        bell_anchor: Instant::now(),
        bell_paused: false,
        enabled: true,
        current_generation: 0,
        current_priority: -1,
    };

    audio.replace(
        7,
        -1,
        &[SoundStep {
            tone: 48,
            duration: 1,
        }],
    );
    audio.append(&[SoundStep {
        tone: 52,
        duration: 1,
    }]);

    assert!(audio.bell_only);
    assert_eq!(audio.bell.generation(), 7);
    assert!(audio.is_playing());
    assert_eq!(
        audio.bell.tick(),
        Some(SoundStep {
            tone: 52,
            duration: 1
        })
    );
    assert_eq!(audio.position_for(7), 1);
}

// A failed/full-ring program sink must replay the triggering request on the
// bell instead of losing it.
#[test]
fn failed_program_replace_falls_back_to_the_bell_with_the_request() {
    struct FailingProgramSink {
        failed: bool,
    }
    impl SoundQueueOutput for FailingProgramSink {
        fn replace(&mut self, _generation: u32, _priority: i32, _steps: &[SoundStep]) {
            self.failed = true;
        }
        fn is_playing(&self) -> bool {
            false
        }
        fn position_for(&self, _generation: u32) -> usize {
            0
        }
    }
    impl AudioSink for FailingProgramSink {
        fn play(&mut self, _step: SoundStep, _tick_ms: u32) -> Result<(), AudioError> {
            Ok(())
        }
        fn set_paused(&mut self, _paused: bool) {}
        fn clear(&mut self) {}
        fn is_failed(&self) -> bool {
            self.failed
        }
    }

    let mut audio = PlayAudio {
        player: Some(PitchPlayer::with_sink(Box::new(FailingProgramSink {
            failed: false,
        }))),
        bell_only: false,
        bell: Sequencer::default(),
        bell_anchor: Instant::now(),
        bell_paused: false,
        enabled: true,
        current_generation: 0,
        current_priority: -1,
    };
    audio.replace(
        1,
        2,
        &[SoundStep {
            tone: 48,
            duration: 1,
        }],
    );

    assert!(audio.bell_only);
    assert!(audio.player.is_none());
    let start = audio.bell_anchor;
    assert!(audio.advance_bell(start + PIT_TICK));
}

#[test]
fn cycle_blocks_tick_for_paused_and_modal_states() {
    assert!(!cycle_blocks_tick(Mode::Playing, false));
    assert!(!cycle_blocks_tick(Mode::GameOver, false));
    assert!(cycle_blocks_tick(Mode::Paused, false));
    assert!(cycle_blocks_tick(Mode::SavePrompt, false));
    assert!(cycle_blocks_tick(Mode::HelpWindow, false));
    assert!(cycle_blocks_tick(Mode::DebugPrompt, false));
    assert!(cycle_blocks_tick(Mode::EndGamePrompt, false));
    assert!(cycle_blocks_tick(Mode::Playing, true));
}

// Reference: `ElementPlayerTick` runs its color/glyph block, then the `P`
// branch sets `GamePaused`, then the end-of-tick torch/energizer/time blocks
// (`SRC/ELEMENTS.PAS:1322-1338`, `1437-1440`, `1459-1493`). `GamePaused` only
// takes effect on the next `GamePlayLoop` iteration
// Reference: `ElementPlayerTick` runs Stage A/B/C/D when `P` is pressed, then
// `GamePlayLoop` increments `CurrentStatTicked := 1`, sees `GamePaused = true`,
// and stops BEFORE stat 1 (`SRC/ELEMENTS.PAS:1437-1493`, `SRC/GAME.PAS:1519-1578`,
// ADR 0068). An adjacent lion stays frozen!
#[test]
fn pause_key_cycle_still_runs_the_stat_zero_top_work() {
    let mut info = test_info();
    info.torch_ticks = 41;
    info.energizer_ticks = 20;
    let mut board = test_board("PauseCycle");
    board.info.time_limit_sec = 100;
    // Place an adjacent lion at `(2, 1)` (`tiles[0][1]`) with `cycle = 1` and
    // `p1 = 8` (maximum intelligence) so it would attack if stat 1 ticked.
    board.tiles[0][1] = Tile {
        element: crate::engine::E_LION,
        color: 0x0C,
    };
    let mut lion = test_stat(2, 1);
    lion.cycle = 1;
    lion.p1 = 8;
    board.stats.push(lion);

    let mut engine = Engine::from_board(board, info);
    let mut flow = GameFlow::new(None, "PauseCycle", 0);
    let mut menu = TitleMenu::new(None, "PauseCycle", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;

    let character_before = engine.player_character();
    step_play_cycle_with_key(
        Some(key(KeyCode::Char('P'))),
        100,
        &mut PlayContext {
            engine: &mut engine,
            flow: &mut flow,
            menu: &mut menu,
            screen: &mut screen,
            ui: &mut ui,
        },
        &mut last_direction,
    )
    .expect("pause cycle tick");

    assert_eq!(flow.mode(), Mode::Paused);
    assert!(engine.is_paused());
    // Stat 0 Stage A + Stage D ran in the same cycle as `P`:
    assert_eq!(engine.info().torch_ticks, 40);
    assert_eq!(engine.info().energizer_ticks, 19);
    assert_eq!(engine.info().board_time_sec, 1);
    assert_eq!(engine.info().board_time_hsec, 100);
    assert_ne!(engine.player_character(), character_before);
    // Stat 1 (the adjacent lion) MUST NOT have ticked:
    assert_eq!(
        engine.info().health,
        100,
        "pressing P next to a lion must freeze stat 1 immediately (R12-H1)"
    );
    // And since stat 1 exists (`current_stat_ticked == 1 < 2`), the paused
    // cycle-boundary `InputUpdate` is NOT due.
    assert!(!engine.paused_cycle_boundary_due());
}

// Reference: `GamePlayLoop` enters with `CurrentStatTicked := Board.StatCount + 1`
// (`SRC/GAME.PAS:1516`). While paused, the cycle-boundary `InputUpdate` at
// `1580-1590` fires once when `TickTimeDuration` elapses, advancing
// `CurrentTick`, consuming one carried key, resetting `TickTimeCounter` (so the
// first 25-hundredth blink phase is lengthened by `TickTimeDuration`), and
// setting `CurrentStatTicked := 0` so it does not fire again while paused
// (DIV-218).
#[test]
fn paused_start_cycle_boundary_fires_once_and_shifts_blink_and_consumes_carried_key_in_dos() {
    let mut engine = Engine::from_board(test_board("PausedBoundary"), test_info());
    engine.set_tick_speed(4); // TickTimeDuration = 8 -> 2 PIT ticks
    engine.begin_paused();
    let initial_tick = engine.state().tick;

    let origin = Instant::now();
    let mut counter = TickTimeCounter::new(origin);
    let mut buffer = input::InputBuffer::default();
    buffer.push(key(KeyCode::Char('a')));
    buffer.push(key(KeyCode::Char('b')));
    // Paused branch's `InputUpdate` consumes 'a' and carries one key.
    assert_eq!(buffer.update(), Some(key(KeyCode::Char('a'))));
    assert!(!buffer.is_empty());

    assert!(engine.paused_cycle_boundary_due());
    // Before 2 PIT ticks: boundary has not elapsed yet.
    assert!(!run_paused_cycle_boundary(
        &mut counter,
        &mut engine,
        &mut buffer,
        origin + PIT_TICK,
    ));
    assert!(engine.paused_cycle_boundary_due());
    assert!(!buffer.is_empty());

    // At 2 PIT ticks (before the 5-PIT-tick pause blink): boundary fires once.
    let boundary_time = origin + PIT_TICK * 2;
    assert!(run_paused_cycle_boundary(
        &mut counter,
        &mut engine,
        &mut buffer,
        boundary_time,
    ));
    assert!(!engine.paused_cycle_boundary_due());
    assert!(
        buffer.is_empty(),
        "cycle-boundary InputUpdate consumed the carried key"
    );
    let expected_tick = if initial_tick >= 420 {
        1
    } else {
        initial_tick + 1
    };
    assert_eq!(engine.state().tick, expected_tick);

    // The 25-hundredth (5-PIT-tick) pause blink now waits 5 PIT ticks from the
    // boundary (7 PIT ticks from origin), not 5 from origin.
    assert!(!counter.is_due(PAUSE_BLINK_HUNDREDTHS, origin + PIT_TICK * 5));
    assert!(counter.is_due(PAUSE_BLINK_HUNDREDTHS, origin + PIT_TICK * 7));

    // Subsequent paused iterations never fire the boundary again.
    buffer.push(key(KeyCode::Char('c')));
    assert!(!run_paused_cycle_boundary(
        &mut counter,
        &mut engine,
        &mut buffer,
        origin + PIT_TICK * 10,
    ));
    assert!(!buffer.is_empty());
}

// Reference: `GamePlayLoop` (`SRC/GAME.PAS:1580-1590`) runs the paused
// cycle-boundary `InputUpdate` iff `CurrentStatTicked > Board.StatCount`:
// a mid-cycle monster zap on stat 1 (with stat 2 after it) does NOT trigger
// the boundary, whereas a zap by the LAST stat DOES trigger it once.
#[test]
fn paused_cycle_boundary_checks_exact_current_stat_ticked() {
    // 1. Mid-cycle monster zap (lion at stat 1, dummy object at stat 2).
    let mut board = test_board("MidZap");
    board.info.reenter_when_zapped = true;
    board.info.start_player_x = 10;
    board.info.start_player_y = 10;
    board.tiles[0][1] = Tile {
        element: crate::engine::E_LION,
        color: 0x0C,
    };
    let mut lion = test_stat(2, 1);
    lion.cycle = 1;
    lion.p1 = 8;
    board.stats.push(lion);
    let mut after = test_stat(5, 5);
    after.cycle = 1;
    board.tiles[4][4] = Tile {
        element: crate::engine::E_OBJECT,
        color: 0x0F,
    };
    board.stats.push(after);
    let mut engine = Engine::from_board(board, test_info());
    engine.seed_rng(1);
    for _ in 0..20 {
        engine.tick().expect("tick");
        if engine.is_paused() {
            break;
        }
    }
    assert!(engine.is_paused());
    // Lion was stat 1 (< stat 2), so `current_stat_ticked == 2 < 3` -> NOT due!
    assert!(
        !engine.paused_cycle_boundary_due(),
        "mid-cycle monster zap with a later stat must not fire paused cycle boundary (R13-L6)"
    );

    // 2. Last-stat pause (player clone at the final stat index pressing `P`,
    //    or stat 0 pressing `P` with no other stats): `current_stat_ticked ==
    //    stats.len()`, so the paused cycle-boundary `InputUpdate` IS due!
    let mut board2 = test_board("LastStatPause");
    board2.tiles[0][1] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    let mut clone = test_stat(2, 1);
    clone.cycle = 1;
    board2.stats.push(clone);
    let mut engine2 = Engine::from_board(board2, test_info());
    engine2.set_tick_input(crate::engine::TickInput {
        key: Some(b'P'),
        ..crate::engine::TickInput::default()
    });
    engine2.tick().expect("clone pause tick");
    assert!(engine2.is_paused());
    assert!(
        engine2.paused_cycle_boundary_due(),
        "pause on the last stat must arm paused cycle boundary (R13-L6)"
    );
}

#[test]
fn ticks_freeze_for_paused_modal_and_text_windows() {
    let flow = GameFlow::new(None, "Test", 0);
    assert!(!ticks_frozen(Screen::Play, &flow, false, false));

    // The menu's play flow may be stale; only the monitor screen ticks.
    let mut menu_flow = GameFlow::new(None, "Test", 0);
    menu_flow.begin_paused();
    assert!(!ticks_frozen(Screen::Menu, &menu_flow, false, true));
    assert!(ticks_frozen(Screen::Menu, &menu_flow, false, false));
    assert!(ticks_frozen(Screen::Play, &flow, true, false));

    let mut paused = GameFlow::new(None, "Test", 0);
    paused.begin_paused();
    assert!(ticks_frozen(Screen::Play, &paused, false, false));

    let mut save = GameFlow::new(None, "Test", 0);
    save.handle_key(key(KeyCode::Char('S')), None);
    assert_eq!(save.mode(), Mode::SavePrompt);
    assert!(ticks_frozen(Screen::Play, &save, false, false));

    let mut debug = GameFlow::new(None, "Test", 0);
    debug.handle_key(key(KeyCode::Char('?')), None);
    assert_eq!(debug.mode(), Mode::DebugPrompt);
    assert!(ticks_frozen(Screen::Play, &debug, false, false));

    // Game over still ticks (uncapped) so the death cue can finish.
    let mut over = GameFlow::new(None, "Test", 0);
    over.note_game_over(0);
    assert!(!ticks_frozen(Screen::Play, &over, false, false));
}

#[test]
fn leaving_play_clears_pitched_audio() {
    let mut ui = PlayUi::new();
    let (audio, state) = recording_audio();
    ui.audio = audio;
    ui.clear();
    assert!(state.lock().expect("recording sink").cleared);
}

// Reference: `B` calls `SoundClearQueue` (`ELEMENTS.PAS:1441-1446`); the
// pitched player must stop with the queue.
#[test]
fn sound_toggle_clears_pitched_audio() {
    let path = demo_path();
    let data = fs::read(&path).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let mut engine = Engine::new(&world).expect("build engine");
    let mut flow = GameFlow::new(Some(&path), "DEMO", 0);
    let mut menu = TitleMenu::new(Some(&path), "DEMO", engine.info().current_board);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;
    let (audio, state) = recording_audio();
    ui.audio = audio;

    handle_play_key(
        key(KeyCode::Char('B')),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );

    assert!(!flow.sound_enabled());
    assert!(state.lock().expect("recording sink").cleared);
}

// Reference: `SoundBlockQueueing` lets the death cue finish but drops later
// requests once stat 0 ticks at zero health (`SRC/ELEMENTS.PAS:1349`,
// `SRC/SOUNDS.PAS:62`); the pitched player keeps the cue and goes silent
// when leaving play (`SRC/GAME.PAS:1594, 1607`).
#[test]
fn game_over_keeps_the_death_cue_and_blocks_new_audio() {
    let path = demo_path();
    let data = fs::read(&path).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let mut engine = Engine::new(&world).expect("build engine");
    let mut flow = GameFlow::new(Some(&path), "DEMO", 0);
    let mut ui = PlayUi::new();

    engine.state_mut().info.health = 0;
    engine
        .state_mut()
        .sounds
        .push(crate::sound::SoundRequest::from_bytes(5, &[32, 3]));
    sync_play_state(&mut engine, &mut flow, &mut ui);
    assert!(engine.begin_stat_zero_stage_a());
    assert!(engine.sound_block_queueing());
    // Later sound requests are dropped by `Engine::queue_sound`.
    engine.debug_command("HEALTH");
    ui.drain(&mut engine);

    assert!(ui.sound.is_playing());
    assert!(ui.audio.is_playing());
    assert_eq!(
        ui.sound.program(),
        &[SoundStep {
            tone: 32,
            duration: 3
        }]
    );

    // Leaving play clears the program and resets the block.
    engine.enter_monitor();
    ui.clear();
    assert!(!ui.sound.is_playing());
    assert!(!ui.audio.is_playing());
    assert!(!engine.sound_block_queueing());
}

fn buffer_text(buffer: &ratatui::buffer::Buffer) -> String {
    buffer.content().iter().map(|cell| cell.symbol()).collect()
}

#[test]
fn terminal_fits_requires_the_reference_screen_size() {
    assert!(terminal_fits(MIN_TERMINAL_WIDTH, MIN_TERMINAL_HEIGHT));
    assert!(terminal_fits(100, 40));
    assert!(!terminal_fits(MIN_TERMINAL_WIDTH - 1, MIN_TERMINAL_HEIGHT));
    assert!(!terminal_fits(MIN_TERMINAL_WIDTH, MIN_TERMINAL_HEIGHT - 1));
}

#[test]
fn too_small_terminal_renders_the_overlay() {
    let path = demo_path();
    let data = fs::read(&path).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let engine = Engine::new(&world).expect("build engine");
    let flow = GameFlow::new(None, "DEMO", 0);
    let menu = TitleMenu::new(None, "DEMO", engine.info().current_board);
    let backend = TestBackend::new(72, 20);
    let mut terminal = Terminal::new(backend).expect("test terminal");

    terminal
        .draw(|frame| {
            draw(
                frame,
                &engine,
                &mut render::ScreenBuffer::rebuild(&engine),
                &flow,
                &menu,
                Screen::Play,
                DrawFlags {
                    blink_on: true,
                    pause_blink: None,
                    transition_fill: false,
                },
            )
        })
        .expect("draw");
    let text = buffer_text(terminal.backend().buffer());
    assert!(text.contains("Terminal too small"));
    assert!(text.contains("80x25"));
    assert!(text.contains("72x20"));
}

#[test]
fn full_size_terminal_renders_the_normal_ui() {
    let path = demo_path();
    let data = fs::read(&path).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let engine = Engine::new(&world).expect("build engine");
    let flow = GameFlow::new(None, "DEMO", 0);
    let menu = TitleMenu::new(None, "DEMO", engine.info().current_board);
    let backend = TestBackend::new(MIN_TERMINAL_WIDTH, MIN_TERMINAL_HEIGHT);
    let mut terminal = Terminal::new(backend).expect("test terminal");

    terminal
        .draw(|frame| {
            draw(
                frame,
                &engine,
                &mut render::ScreenBuffer::rebuild_monitor_with_sound(&engine, &menu, true),
                &flow,
                &menu,
                Screen::Menu,
                DrawFlags {
                    blink_on: true,
                    pause_blink: None,
                    transition_fill: false,
                },
            )
        })
        .expect("draw");
    let text = buffer_text(terminal.backend().buffer());
    assert!(!text.contains("Terminal too small"));
    assert!(text.contains("Pick a command:"));
}

#[test]
fn engine_message_is_centered_on_the_bottom_board_row() {
    let mut board = test_board("Message");
    board.info.message.assign("Hi");
    let mut timer = test_stat(0, 0);
    timer.p2 = 22;
    board.stats.push(timer);
    let mut engine = Engine::from_board(board, test_info());
    engine.state_mut().set_tile_0_0(Tile {
        element: crate::engine::E_MESSAGE_TIMER,
        color: 0,
    });
    // `DisplayMessage` does not draw the line until the timer ticks
    // (`SRC/GAME.PAS:1149-1160`); one tick sets the written `P2`.
    engine.tick().expect("tick");
    let flow = GameFlow::new(None, "Message", 0);
    let menu = TitleMenu::new(None, "Message", 0);
    let backend = TestBackend::new(MIN_TERMINAL_WIDTH, MIN_TERMINAL_HEIGHT);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| {
            draw(
                frame,
                &engine,
                &mut render::ScreenBuffer::rebuild(&engine),
                &flow,
                &menu,
                Screen::Play,
                DrawFlags {
                    blink_on: true,
                    pause_blink: None,
                    transition_fill: false,
                },
            )
        })
        .expect("draw");
    let buffer = terminal.backend().buffer();
    // Reference: `(60 - Length(Message)) div 2` then `' '+Message+' '`
    // (`SRC/ELEMENTS.PAS:67`): for `Hi`, the leading space is column 29 and
    // the first text column is 30 (0-based).
    assert_eq!(buffer.cell((29, 24)).expect("message cell").symbol(), " ");
    assert_eq!(buffer.cell((30, 24)).expect("message cell").symbol(), "H");
    assert_eq!(buffer.cell((31, 24)).expect("message cell").symbol(), "i");
}

fn sidebar_row(buffer: &ratatui::buffer::Buffer, y: u16) -> String {
    (60u16..80)
        .map(|x| {
            buffer
                .cell((x, y))
                .expect("sidebar cell")
                .symbol()
                .to_string()
        })
        .collect()
}

/// The 20-column sidebar row from a base-screen buffer.
fn buffer_sidebar_row(screen: &render::ScreenBuffer, y: usize) -> String {
    (0..render::SIDEBAR_WIDTH)
        .map(|column| {
            crate::cp437::cp437_char(
                screen
                    .cell((render::BOARD_WIDTH + column) as u16, y as u16)
                    .expect("sidebar cell")
                    .glyph,
            )
        })
        .collect()
}

/// Draws a play screen from an explicit base-screen buffer.
fn draw_play_buffer(
    engine: &Engine,
    screen: &mut render::ScreenBuffer,
    flow: &GameFlow,
    menu: &TitleMenu,
) -> Terminal<TestBackend> {
    let backend = TestBackend::new(MIN_TERMINAL_WIDTH, MIN_TERMINAL_HEIGHT);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| {
            draw(
                frame,
                engine,
                screen,
                flow,
                menu,
                Screen::Play,
                DrawFlags {
                    blink_on: true,
                    pause_blink: None,
                    transition_fill: false,
                },
            )
        })
        .expect("draw");
    terminal
}

// Reference: `#ENDGAME` zeroes `World.Info.Health` without calling
// `GameUpdateSidebar` (`SRC/OOP.PAS:695-697`), so the DOS sidebar keeps the
// pre-death value until the next sidebar write (`SRC/GAME.PAS:1091-1106`).
// The buffer generalizes DIV-160: the renderer draws the stored cell, not the
// live health.
#[test]
fn stale_sidebar_health_is_drawn_from_the_buffer() {
    let mut engine = Engine::from_board(test_board("Stale"), test_info());
    let mut screen = render::ScreenBuffer::rebuild(&engine);
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
    assert!(
        sidebar_row(
            draw_play_buffer(
                &engine,
                &mut screen,
                &GameFlow::new(None, "Stale", 0),
                &TitleMenu::new(None, "Stale", 0),
            )
            .backend()
            .buffer(),
            7
        )
        .contains("Health:100")
    );

    // `#ENDGAME` changes health only; no sidebar write is recorded.
    engine.state_mut().info.health = 0;
    let stale = draw_play_buffer(
        &engine,
        &mut screen,
        &GameFlow::new(None, "Stale", 0),
        &TitleMenu::new(None, "Stale", 0),
    );
    assert!(
        sidebar_row(stale.backend().buffer(), 7).contains("Health:100"),
        "the buffer keeps the stale pre-death health"
    );

    // The next `GameUpdateSidebar` snapshot writes the live zero.
    engine.state_mut().record_sidebar();
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
    let refreshed = draw_play_buffer(
        &engine,
        &mut screen,
        &GameFlow::new(None, "Stale", 0),
        &TitleMenu::new(None, "Stale", 0),
    );
    assert!(
        sidebar_row(refreshed.backend().buffer(), 7).contains("Health:0 "),
        "a later sidebar write replaces the stale value"
    );
}

// Reference: `GameUpdateSidebar` writes the torch gauge only when it runs
// (`SRC/GAME.PAS:1119-1128`); a `TorchTicks` change without a sidebar write
// leaves the previous gauge on screen. The buffer preserves it (ADR 0062).
#[test]
fn torch_gauge_is_drawn_from_the_buffer() {
    let mut engine = Engine::from_board(test_board("Torch"), test_info());
    let mut screen = render::ScreenBuffer::rebuild(&engine);
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
    // A zero count writes four spaces (`SRC/GAME.PAS:1119-1120`).
    assert_eq!(
        sidebar_row(
            draw_play_buffer(
                &engine,
                &mut screen,
                &GameFlow::new(None, "Torch", 0),
                &TitleMenu::new(None, "Torch", 0),
            )
            .backend()
            .buffer(),
            9
        )
        .chars()
        .skip(15)
        .take(4)
        .collect::<String>(),
        "    "
    );

    // The live count changes without a sidebar write; the buffer stays stale.
    engine.state_mut().info.torch_ticks = crate::engine::TORCH_DURATION;
    let stale = draw_play_buffer(
        &engine,
        &mut screen,
        &GameFlow::new(None, "Torch", 0),
        &TitleMenu::new(None, "Torch", 0),
    );
    assert_eq!(
        sidebar_row(stale.backend().buffer(), 9)
            .chars()
            .skip(15)
            .take(4)
            .collect::<String>(),
        "    "
    );

    // The next sidebar snapshot fills the gauge (`#177`).
    engine.state_mut().record_sidebar();
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
    let refreshed = draw_play_buffer(
        &engine,
        &mut screen,
        &GameFlow::new(None, "Torch", 0),
        &TitleMenu::new(None, "Torch", 0),
    );
    assert_eq!(
        sidebar_row(refreshed.backend().buffer(), 9)
            .chars()
            .skip(15)
            .take(4)
            .collect::<String>(),
        "▒▒▒▒"
    );
}

// Reference: `ElementMessageTimerTick` writes the message on screen row 24
// (`SRC/ELEMENTS.PAS:67`); `DisplayMessage(0, '')` removes the timer and
// `BoardDrawBorder` overwrites that row (`SRC/GAME.PAS:1151-1154`, DIV-159).
// The buffer applies the writes in order.
#[test]
fn message_row_clear_is_drawn_from_the_buffer() {
    let mut board = test_board("Message");
    board.info.message.assign("Hi");
    let mut timer = test_stat(0, 0);
    timer.p2 = 22;
    board.stats.push(timer);
    let mut engine = Engine::from_board(board, test_info());
    engine.state_mut().set_tile_0_0(Tile {
        element: crate::engine::E_MESSAGE_TIMER,
        color: 0,
    });
    engine.tick().expect("tick");
    engine.state_mut().clear_screen_events();
    let mut screen = render::ScreenBuffer::rebuild(&engine);
    let flow = GameFlow::new(None, "Message", 0);
    let menu = TitleMenu::new(None, "Message", 0);
    let with_message = draw_play_buffer(&engine, &mut screen, &flow, &menu);
    assert_eq!(
        with_message
            .backend()
            .buffer()
            .cell((30, 24))
            .expect("message cell")
            .symbol(),
        "H"
    );

    engine.clear_message();
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
    let cleared = draw_play_buffer(&engine, &mut screen, &flow, &menu);
    assert_ne!(
        cleared
            .backend()
            .buffer()
            .cell((30, 24))
            .expect("border cell")
            .symbol(),
        "H",
        "the border overwrites the message row"
    );
}

// Reference: the monitor loop exit calls `SidebarClearLine(5)`
// (`SRC/GAME.PAS:1600-1601`), so a title modal leaves row 5 blank instead of
// the entry `Pick a command:` (`1503-1506`, DIV-158). The clear is a recorded
// buffer write, not a renderer mode check.
#[test]
fn monitor_row_five_clear_is_in_the_buffer() {
    let mut engine = Engine::from_board(test_board("Menu"), test_info());
    assert!(engine.enter_monitor());
    let menu = TitleMenu::new(None, "Menu", 0);
    let mut screen = render::ScreenBuffer::rebuild_monitor_with_sound(&engine, &menu, true);
    assert_eq!(
        crate::cp437::cp437_char(screen.cell(62, 5).expect("row five cell").glyph),
        'P'
    );

    engine.suspend_monitor();
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
    let cell = screen.cell(62, 5).expect("row five cell");
    assert_eq!(cell.glyph, b' ');
    assert_eq!(cell.attribute, 0x11);
    let line = &render::sidebar_lines_from_screen(&screen, RenderOptions::default())[5];
    let text: String = line
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert!(
        !text.contains("Pick a command:"),
        "the renderer draws the cleared buffer row"
    );
}

// Reference: `GamePromptEndPlay` uses `SidebarPromptYesNo` on sidebar row 5
// (`SRC/ELEMENTS.PAS:1302-1313`, `SRC/GAME.PAS:611-629`).
#[test]
fn end_game_prompt_is_drawn_in_the_sidebar() {
    let engine = Engine::from_board(test_board("Prompt"), test_info());
    let mut flow = GameFlow::new(None, "Prompt", 0);
    let menu = TitleMenu::new(None, "Prompt", 0);
    flow.handle_key(key(KeyCode::Esc), None);
    assert_eq!(flow.mode(), Mode::EndGamePrompt);
    let backend = TestBackend::new(MIN_TERMINAL_WIDTH, MIN_TERMINAL_HEIGHT);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| {
            draw(
                frame,
                &engine,
                &mut render::ScreenBuffer::rebuild(&engine),
                &flow,
                &menu,
                Screen::Play,
                DrawFlags {
                    blink_on: true,
                    pause_blink: None,
                    transition_fill: false,
                },
            )
        })
        .expect("draw");
    let buffer = terminal.backend().buffer();
    let row = sidebar_row(buffer, 5);
    assert!(row.contains("End this game? _"), "row={row:?}");
    let board_text: String = (0u16..60)
        .flat_map(|x| {
            (0u16..25).map(move |y| {
                buffer
                    .cell((x, y))
                    .expect("board cell")
                    .symbol()
                    .to_string()
            })
        })
        .collect();
    assert!(
        !board_text.contains("End game"),
        "the old text-window title is still drawn"
    );
}

// Reference: `GameWorldSave` uses `SidebarPromptString('Save game:', '.SAV')`
// (`SRC/ELEMENTS.PAS:1435`, `SRC/GAME.PAS:631-644`).
#[test]
fn save_prompt_is_drawn_in_the_sidebar() {
    let engine = Engine::from_board(test_board("Prompt"), test_info());
    let mut flow = GameFlow::new(None, "Prompt", 0);
    let menu = TitleMenu::new(None, "Prompt", 0);
    flow.handle_key(key(KeyCode::Char('S')), None);
    assert_eq!(flow.mode(), Mode::SavePrompt);
    let backend = TestBackend::new(MIN_TERMINAL_WIDTH, MIN_TERMINAL_HEIGHT);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| {
            draw(
                frame,
                &engine,
                &mut render::ScreenBuffer::rebuild(&engine),
                &flow,
                &menu,
                Screen::Play,
                DrawFlags {
                    blink_on: true,
                    pause_blink: None,
                    transition_fill: false,
                },
            )
        })
        .expect("draw");
    let buffer = terminal.backend().buffer();
    assert!(sidebar_row(buffer, 3).contains("Save game:"));
    let input = sidebar_row(buffer, 5);
    assert!(input.contains("SAVED"), "input row={input:?}");
    assert!(input.contains(".SAV"), "input row={input:?}");
}

// Reference: `GameDebugPrompt` uses an eleven-column sidebar prompt
// (`SRC/GAME.PAS:1361-1364`).
#[test]
fn in_game_debug_prompt_is_drawn_in_the_sidebar() {
    let engine = Engine::from_board(test_board("Prompt"), test_info());
    let mut flow = GameFlow::new(None, "Prompt", 0);
    let menu = TitleMenu::new(None, "Prompt", 0);
    flow.handle_key(key(KeyCode::Char('?')), None);
    for character in "HEALTH".chars() {
        flow.handle_key(key(KeyCode::Char(character)), None);
    }
    assert_eq!(flow.mode(), Mode::DebugPrompt);
    let backend = TestBackend::new(MIN_TERMINAL_WIDTH, MIN_TERMINAL_HEIGHT);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| {
            draw(
                frame,
                &engine,
                &mut render::ScreenBuffer::rebuild(&engine),
                &flow,
                &menu,
                Screen::Play,
                DrawFlags {
                    blink_on: true,
                    pause_blink: None,
                    transition_fill: false,
                },
            )
        })
        .expect("draw");
    let buffer = terminal.backend().buffer();
    let row = sidebar_row(buffer, 5);
    assert!(row.contains("HEALTH"), "row={row:?}");
}

// Reference: `SidebarPromptYesNo` writes `$9E` for the quit underscore
// (`SRC/GAME.PAS:611-629`); ratatui has no blink, so the port toggles it.
#[test]
fn title_quit_prompt_blinks_the_underscore() {
    let mut menu = TitleMenu::new(None, "Prompt", 0);
    menu.handle_key(key(KeyCode::Char('q')));
    assert_eq!(menu.mode(), MenuMode::QuitPrompt);
    let options = RenderOptions::default();
    let (row, lines) = render::menu_prompt_lines(&menu, options, true).expect("prompt");
    assert_eq!(row, 5);
    let text: String = lines[0]
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert!(text.contains("Quit ZZT? _"), "text={text:?}");
    let (_, lines) = render::menu_prompt_lines(&menu, options, false).expect("prompt");
    let text: String = lines[0]
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert!(text.contains("Quit ZZT?  "), "text={text:?}");
    assert!(!text.contains("Quit ZZT? _"), "text={text:?}");
}

// Reference: the title `|` prompt calls `GameDebugPrompt`
// (`SRC/GAME.PAS:1670-1671`), which draws in the sidebar.
#[test]
fn title_debug_prompt_is_drawn_in_the_sidebar() {
    let mut menu = TitleMenu::new(None, "Prompt", 0);
    menu.handle_key(key(KeyCode::Char('|')));
    for character in "HEALTH".chars() {
        menu.handle_key(key(KeyCode::Char(character)));
    }
    assert_eq!(menu.mode(), MenuMode::DebugPrompt);
    let (row, lines) =
        render::menu_prompt_lines(&menu, RenderOptions::default(), true).expect("prompt");
    assert_eq!(row, 4);
    let text: String = lines[1]
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert!(text.contains("HEALTH"), "text={text:?}");
}

// Reference: Ctrl+S arrives as control byte #19, not the
// letter `S`, so `ElementPlayerTick` does nothing (`SRC/INPUT.PAS:217-234`).
#[test]
fn ctrl_s_does_not_open_the_save_prompt_in_dos() {
    let mut engine = Engine::from_board(test_board("Ctrl"), test_info());
    let mut flow = GameFlow::new(None, "Ctrl", 0);
    let mut last_direction = None;
    let action = apply_play_key(
        &mut engine,
        &mut flow,
        &mut last_direction,
        KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL),
    );
    assert_eq!(action, FlowAction::None);
    assert_eq!(
        flow.mode(),
        Mode::Playing,
        "DOS sees Ctrl+S as #19, not the letter S"
    );
}

// Reference: `GamePlayLoop` gates every stat on Cycle
// (`SRC/GAME.PAS:1570-1573`), so a Cycle 0 player never runs
// `ElementPlayerTick` and a move key does not move it.
#[test]
fn a_cycle_zero_player_ignores_a_move_key_in_dos() {
    let mut board = test_board("Cycle0");
    board.stats[0].cycle = 0;
    let mut engine = Engine::from_board(board, test_info());
    let mut flow = GameFlow::new(None, "Cycle0", 0);
    let mut last_direction = None;

    let action = apply_play_key(
        &mut engine,
        &mut flow,
        &mut last_direction,
        key(KeyCode::Right),
    );

    assert_eq!(action, FlowAction::None);
    assert_eq!(
        engine.player_position(),
        (1, 1),
        "a Cycle 0 player is never ticked"
    );
    assert_eq!(last_direction, None, "stat 0 never writes PlayerDirX/Y");
}

// Reference: stat 0's `T` branch runs only on its matching
// cycle (`SRC/GAME.PAS:1570-1573`, `SRC/ELEMENTS.PAS:1407-1430`).
#[test]
fn a_cycle_two_player_uses_a_torch_only_on_its_cycle_in_dos() {
    let mut board = test_board("Cycle2");
    board.stats[0].cycle = 2;
    board.info.is_dark = true;
    let mut engine = Engine::from_board(board, test_info());
    engine.state_mut().info.torches = 1;
    let mut flow = GameFlow::new(None, "Cycle2", 0);
    let mut last_direction = None;

    // The next tick (3) is not stat 0's cycle.
    engine.state_mut().tick = 2;
    let action = apply_play_key(
        &mut engine,
        &mut flow,
        &mut last_direction,
        key(KeyCode::Char('t')),
    );
    assert_eq!(action, FlowAction::None);
    assert_eq!(
        engine.info().torch_ticks,
        0,
        "T is part of ElementPlayerTick and only runs on a matching cycle"
    );

    // The next tick (2) is stat 0's cycle.
    engine.state_mut().tick = 1;
    let action = apply_play_key(
        &mut engine,
        &mut flow,
        &mut last_direction,
        key(KeyCode::Char('t')),
    );
    assert_eq!(action, FlowAction::Torch);
    assert!(engine.info().torch_ticks > 0);
}

// The title loop also matches `KeyCode`; Ctrl+S is `#19`,
// not the `S` speed command (`SRC/INPUT.PAS:217-234`).
#[test]
fn ctrl_s_does_not_open_the_title_speed_screen_in_dos() {
    let mut menu = TitleMenu::new(None, "Ctrl", 0);
    menu.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
    assert_eq!(menu.mode(), MenuMode::Monitor);
}

// `InputUpdate` samples the live Shift state when it
// consumes the key (`SRC/INPUT.PAS:239-242`), not when the event arrived, so a
// Shift+arrow tap that ends before the cycle walks instead of shooting.
#[test]
fn cycle_key_samples_live_shift_at_consumption() {
    let mut held = HeldKeys::new(HeldKeyPolling::EventTypes);
    let mut buffer = input::InputBuffer::default();
    let press = KeyEvent::new_with_kind(KeyCode::Right, KeyModifiers::SHIFT, KeyEventKind::Press);
    held.note(&press);
    buffer.push(press);
    held.note(&KeyEvent::new_with_kind(
        KeyCode::Modifier(ModifierKeyCode::LeftShift),
        KeyModifiers::NONE,
        KeyEventKind::Release,
    ));
    let consumed = cycle_key(&mut buffer, &mut held, false).expect("buffered key");
    assert!(
        !consumed.modifiers.contains(KeyModifiers::SHIFT),
        "the live Shift sample wins over the press-time modifier"
    );

    // A plain press consumed while Shift is held shoots.
    let mut buffer = input::InputBuffer::default();
    buffer.push(key(KeyCode::Right));
    held.note(&KeyEvent::new_with_kind(
        KeyCode::Modifier(ModifierKeyCode::LeftShift),
        KeyModifiers::NONE,
        KeyEventKind::Press,
    ));
    let consumed = cycle_key(&mut buffer, &mut held, false).expect("buffered key");
    assert!(consumed.modifiers.contains(KeyModifiers::SHIFT));
}

#[test]
fn ctrl_c_is_a_quit_key() {
    assert!(is_ctrl_c(&KeyEvent::new(
        KeyCode::Char('c'),
        KeyModifiers::CONTROL
    )));
    assert!(is_ctrl_c(&KeyEvent::new(
        KeyCode::Char('C'),
        KeyModifiers::CONTROL
    )));
    assert!(!is_ctrl_c(&KeyEvent::new(
        KeyCode::Char('c'),
        KeyModifiers::NONE
    )));
    assert!(!is_ctrl_c(&KeyEvent::new(
        KeyCode::Char('q'),
        KeyModifiers::CONTROL
    )));
}

fn play_terminal(menu: &TitleMenu) -> Terminal<TestBackend> {
    let engine = Engine::from_board(test_board("Config"), test_info());
    let flow = GameFlow::new(None, "Config", 0);
    let backend = TestBackend::new(MIN_TERMINAL_WIDTH, MIN_TERMINAL_HEIGHT);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| {
            draw(
                frame,
                &engine,
                &mut render::ScreenBuffer::rebuild(&engine),
                &flow,
                menu,
                Screen::Play,
                DrawFlags {
                    blink_on: true,
                    pause_blink: None,
                    transition_fill: false,
                },
            )
        })
        .expect("draw");
    terminal
}

// ADR 0030: color mode keeps the DOS/CGA palette on the board and sidebar.
#[test]
fn color_rendering_uses_the_dos_palette() {
    let menu = TitleMenu::new(None, "Config", 0);
    let terminal = play_terminal(&menu);
    let buffer = terminal.backend().buffer();

    let player = buffer.cell((0, 0)).expect("player cell");
    assert_eq!(player.style().fg, Some(render::dos_color(15)));
    assert_eq!(player.style().bg, Some(render::dos_color(1)));

    let border = buffer.cell((60, 0)).expect("sidebar border");
    // `SidebarClearLine` uses `$11`: blue on blue (`SRC/GAME.PAS:112-115`).
    assert_eq!(border.style().fg, Some(render::dos_color(1)));
    assert_eq!(border.style().bg, Some(render::dos_color(1)));
}

// ADR 0031: monochrome follows `VideoWriteTextBW80`
// (`SRC/VIDEO.PAS:174-186`) with DOS grayscale: white `255` and light gray
// `170`. The `$11` sidebar becomes light gray on black.
#[test]
fn monochrome_rendering_uses_the_reference_attribute_mapping() {
    let mut menu = TitleMenu::new(None, "Config", 0);
    menu.set_video_mode(VideoMode::Monochrome);
    let terminal = play_terminal(&menu);
    let buffer = terminal.backend().buffer();

    let player = buffer.cell((0, 0)).expect("player cell");
    assert_eq!(
        player.style().fg,
        Some(ratatui::style::Color::Rgb(255, 255, 255))
    );
    assert_eq!(
        player.style().bg,
        Some(ratatui::style::Color::Rgb(170, 170, 170))
    );

    let border = buffer.cell((60, 0)).expect("sidebar border");
    assert_eq!(
        border.style().fg,
        Some(ratatui::style::Color::Rgb(170, 170, 170))
    );
    assert_eq!(border.style().bg, Some(ratatui::style::Color::Rgb(0, 0, 0)));
}

// ADR 0030: monochrome covers the text-window frame, not just the content
// (`TXTWIND.PAS:119-120`). The title is checked in color mode below.
#[test]
fn monochrome_text_window_frame_uses_dos_styles() {
    let mut engine = Engine::from_board(test_board("Config"), test_info());
    engine.state_mut().text_window = Some(crate::engine::TextWindow::new(
        "Title",
        &["Line".to_string()],
        1,
    ));
    let flow = GameFlow::new(None, "Config", 0);
    let mut menu = TitleMenu::new(None, "Config", 0);
    menu.set_video_mode(VideoMode::Monochrome);
    let backend = TestBackend::new(MIN_TERMINAL_WIDTH, MIN_TERMINAL_HEIGHT);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| {
            draw(
                frame,
                &engine,
                &mut render::ScreenBuffer::rebuild(&engine),
                &flow,
                &menu,
                Screen::Play,
                DrawFlags {
                    blink_on: true,
                    pause_blink: None,
                    transition_fill: false,
                },
            )
        })
        .expect("draw");
    let buffer = terminal.backend().buffer();
    let border = buffer
        .cell((text_window::X, text_window::Y))
        .expect("border cell");
    assert_eq!(
        border.style().fg,
        Some(ratatui::style::Color::Rgb(255, 255, 255))
    );
    assert_eq!(border.style().bg, Some(ratatui::style::Color::Rgb(0, 0, 0)));
}

// Reference: the text-window frame is `$0F` and the title `$1E`
// (`TXTWIND.PAS:119-125`); color mode keeps those DOS colors.
#[test]
fn text_window_frame_and_title_keep_the_reference_colors() {
    let mut engine = Engine::from_board(test_board("Config"), test_info());
    engine.state_mut().text_window = Some(crate::engine::TextWindow::new(
        "Title",
        &["Line".to_string()],
        1,
    ));
    let flow = GameFlow::new(None, "Config", 0);
    let menu = TitleMenu::new(None, "Config", 0);
    let backend = TestBackend::new(MIN_TERMINAL_WIDTH, MIN_TERMINAL_HEIGHT);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| {
            draw(
                frame,
                &engine,
                &mut render::ScreenBuffer::rebuild(&engine),
                &flow,
                &menu,
                Screen::Play,
                DrawFlags {
                    blink_on: true,
                    pause_blink: None,
                    transition_fill: false,
                },
            )
        })
        .expect("draw");
    let buffer = terminal.backend().buffer();
    let border = buffer
        .cell((text_window::X, text_window::Y))
        .expect("border cell");
    assert_eq!(border.style().fg, Some(render::dos_color(15)));
    assert_eq!(border.style().bg, Some(render::dos_color(0)));
    // `TextWindowDrawTitle` centers the title on `Y + 1`
    // (`TXTWIND.PAS:102-106`).
    let title_x = text_window::X + (text_window::WIDTH - 5) / 2;
    let title = buffer
        .cell((title_x, text_window::Y + 1))
        .expect("title cell");
    assert_eq!(title.symbol(), "T");
    // `$1E` is yellow on blue (`TXTWIND.PAS:125`).
    assert_eq!(title.style().fg, Some(render::dos_color(14)));
    assert_eq!(title.style().bg, Some(render::dos_color(1)));
    // `TextWindowDrawLine` fills the inner row with `$1E` behind the text
    // (`TXTWIND.PAS:155-160`), so cells past the line keep the color.
    let trailing = buffer
        .cell((text_window::X + 10, text_window::Y + 7))
        .expect("content cell");
    assert_eq!(trailing.style().fg, Some(render::dos_color(14)));
    assert_eq!(trailing.style().bg, Some(render::dos_color(1)));
}

// Reference: `HighScoresAdd` draws the preview with `textWindow.LinePos :=
// listPos` and `TextWindowDraw`'s `$1C` arrows, then overlays
// `PopupPromptString` at `(3, 18)` with a `$4F` frame/question and `$4E` input
// row (`SRC/EDITOR.PAS:1054-1061`, `SRC/TXTWIND.PAS:147-157`, `201-210`,
// `SRC/GAME.PAS:1059-1067`).
#[test]
fn name_entry_renders_the_reference_preview_and_popup() {
    let engine = Engine::from_board(test_board("Config"), test_info());
    let mut flow = GameFlow::new(None, "ENTRY", 500);
    flow.note_game_over(500);
    flow.handle_key(key(KeyCode::Esc), None);
    assert_eq!(flow.mode(), Mode::NameEntry);
    let menu = TitleMenu::new(None, "ENTRY", 0);
    let backend = TestBackend::new(MIN_TERMINAL_WIDTH, MIN_TERMINAL_HEIGHT);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| {
            draw(
                frame,
                &engine,
                &mut render::ScreenBuffer::rebuild(&engine),
                &flow,
                &menu,
                Screen::Play,
                DrawFlags {
                    blink_on: true,
                    pause_blink: None,
                    transition_fill: false,
                },
            )
        })
        .expect("draw");
    let buffer = terminal.backend().buffer();
    let cell = |x: u16, y: u16| buffer.cell((x, y)).expect("cell");

    // `HighScoresAdd` titles the preview and centers it on `Y + 1`.
    assert_eq!(cell(18, 4).symbol(), "N");
    assert_eq!(cell(18, 4).style().fg, Some(render::dos_color(14)));

    // `listPos = 1` selects the header line, centered on content row 7 with
    // `$1C` arrows (`SRC/EDITOR.PAS:1055`, `SRC/TXTWIND.PAS:147-157`).
    assert_eq!(cell(7, 13).symbol(), "»");
    assert_eq!(cell(7, 13).style().fg, Some(render::dos_color(12)));
    assert_eq!(cell(7, 13).style().bg, Some(render::dos_color(1)));
    assert_eq!(cell(9, 13).symbol(), "S");
    assert_eq!(cell(9, 13).style().fg, Some(render::dos_color(14)));
    assert_eq!(cell(51, 13).symbol(), "«");

    // `PopupPromptString` frame and question use `$4F`.
    assert_eq!(cell(3, 18).symbol(), "╞");
    assert_eq!(cell(3, 18).style().fg, Some(render::dos_color(15)));
    assert_eq!(cell(3, 18).style().bg, Some(render::dos_color(4)));
    assert_eq!(cell(12, 19).symbol(), "C");
    assert_eq!(cell(12, 19).style().fg, Some(render::dos_color(15)));
    assert_eq!(cell(12, 19).style().bg, Some(render::dos_color(4)));

    // `PromptString(10, 22, $4F, $4E, 34, ...)`: cursor row `$4F`, input `$4E`.
    assert_eq!(cell(10, 21).symbol(), "▼");
    assert_eq!(cell(10, 21).style().fg, Some(render::dos_color(15)));
    assert_eq!(cell(10, 22).symbol(), " ");
    assert_eq!(cell(10, 22).style().fg, Some(render::dos_color(14)));
    assert_eq!(cell(10, 22).style().bg, Some(render::dos_color(4)));
    assert_eq!(cell(3, 23).symbol(), "╞");

    // The popup stops at column 51, leaving the text window's right and bottom
    // borders visible (`SRC/GAME.PAS:1069` redraws only the board).
    assert_eq!(cell(52, 18).symbol(), "│");
    assert_eq!(cell(52, 21).symbol(), "╧");
    assert_eq!(cell(53, 21).symbol(), "╡");
}

// Reference: a single OOP text line becomes `DisplayMessage(200, line)`
// (`SRC/OOP.PAS:851`), and `ElementMessageTimerTick` writes it on the board's
// bottom row (`SRC/ELEMENTS.PAS:67`). The title loop renders the same message
// line while the monitor is shown.
#[test]
fn menu_draws_the_title_message_on_the_bottom_row() {
    let mut board = test_board("Title");
    let mut object = test_stat(5, 5);
    object.data = b"@obj\rTitle line\r#end\r".to_vec();
    board.stats.push(object);
    board.tiles[4][4] = Tile {
        element: E_OBJECT,
        color: 0x0F,
    };
    let mut engine = Engine::from_board(board, test_info());
    assert!(engine.enter_monitor());
    engine.tick_monitor().expect("monitor tick");
    let (message, _) = engine.message_state().expect("title message");
    assert_eq!(message, "Title line");
    let flow = GameFlow::new(None, "Title", 0);
    let menu = TitleMenu::new(None, "Title", 0);
    let backend = TestBackend::new(MIN_TERMINAL_WIDTH, MIN_TERMINAL_HEIGHT);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| {
            draw(
                frame,
                &engine,
                &mut render::ScreenBuffer::rebuild_monitor_with_sound(&engine, &menu, true),
                &flow,
                &menu,
                Screen::Menu,
                DrawFlags {
                    blink_on: true,
                    pause_blink: None,
                    transition_fill: false,
                },
            )
        })
        .expect("draw");

    let buffer = terminal.backend().buffer();
    // `ElementMessageTimerTick` starts the leading space at
    // `(60 - Length(Message)) div 2` (`SRC/ELEMENTS.PAS:67`); "Title line" is
    // ten characters, so the reference starts the padded line at column 25.
    let row: String = (25..37)
        .map(|x| buffer.cell((x, 24)).expect("message cell").symbol())
        .collect();
    assert_eq!(row, " Title line ");
}

// Reference: a multi-line OOP text block opens `TextWindowSelect`
// (`SRC/OOP.PAS:831-845`); the title loop blocks in it like the menu's own
// modals. The menu renderer draws the engine window through the same reference
// frame as play (`TXTWIND.PAS:108-210`).
#[test]
fn menu_draws_a_title_stat_text_window() {
    let mut board = test_board("Title");
    let mut object = test_stat(5, 5);
    object.data = b"@CODE RED\rTHE COOKIE FACTORY\rSecond line\r#end\r".to_vec();
    board.stats.push(object);
    board.tiles[4][4] = Tile {
        element: E_OBJECT,
        color: 0x0F,
    };
    let mut engine = Engine::from_board(board, test_info());
    assert!(engine.enter_monitor());
    engine.tick_monitor().expect("monitor tick");
    let window = engine.text_window().expect("title text window");
    assert_eq!(window.title, "CODE RED");
    assert_eq!(window.lines, ["THE COOKIE FACTORY", "Second line"]);
    assert!(engine.cycle_resume_pending());
    let flow = GameFlow::new(None, "Title", 0);
    let menu = TitleMenu::new(None, "Title", 0);
    let backend = TestBackend::new(MIN_TERMINAL_WIDTH, MIN_TERMINAL_HEIGHT);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| {
            draw(
                frame,
                &engine,
                &mut render::ScreenBuffer::rebuild_monitor_with_sound(&engine, &menu, true),
                &flow,
                &menu,
                Screen::Menu,
                DrawFlags {
                    blink_on: true,
                    pause_blink: None,
                    transition_fill: false,
                },
            )
        })
        .expect("draw");

    let buffer = terminal.backend().buffer();
    let border = buffer
        .cell((text_window::X, text_window::Y))
        .expect("border cell");
    assert_eq!(border.style().fg, Some(render::dos_color(15)));
    assert_eq!(border.style().bg, Some(render::dos_color(0)));
    let title_x = text_window::X + (text_window::WIDTH - 8) / 2;
    let title = buffer
        .cell((title_x, text_window::Y + 1))
        .expect("title cell");
    assert_eq!(title.symbol(), "C");
    assert_eq!(title.style().fg, Some(render::dos_color(14)));
    assert_eq!(title.style().bg, Some(render::dos_color(1)));
}

// Reference: `TextWindowSelect` accepts on Enter, or on Shift+Left/Right
// because `InputUpdate` sets `InputShiftPressed` only for a horizontal movement
// key (`TXTWIND.PAS:291`, `362`; `INPUT.PAS:239-242`). Shift+letter is a no-op.
#[test]
fn text_window_shift_selects_the_link() {
    let mut board = test_board("Shift");
    let mut object = test_stat(5, 5);
    object.data = b"@obj\r:GO\r#set touched\r#end\r".to_vec();
    board.stats.push(object);
    board.tiles[4][4] = Tile {
        element: E_OBJECT,
        color: 0x0F,
    };
    let mut engine = Engine::from_board(board, test_info());
    engine.state_mut().text_window = Some(crate::engine::TextWindow::new(
        "Obj",
        &["!GO;go".to_string()],
        1,
    ));
    let flow = GameFlow::new(None, "Shift", 0);
    let mut ui = PlayUi::new();

    handle_text_window_key(
        KeyEvent::new(KeyCode::Left, KeyModifiers::SHIFT),
        &mut engine,
        &flow,
        &TitleMenu::new(None, "Test", 0),
        Screen::Play,
        &mut ui,
    );
    assert!(engine.text_window().is_none());
    // `read_word` uppercases the flag argument (`SRC/OOP.PAS:303-332`).
    assert!(engine.flag_set("TOUCHED"));
}

// Reference: Shift+letter does not set `InputShiftPressed` (`INPUT.PAS:239-242`),
// so it leaves the text window open; plain keypad `8`/`2` moves without
// closing (`TXTWIND.PAS:289-290`).
#[test]
fn text_window_shift_letter_is_a_no_op_and_plain_keypad_moves() {
    let mut engine = Engine::from_board(test_board("Shift"), test_info());
    let mut window =
        crate::engine::TextWindow::new("Obj", &["first".to_string(), "second".to_string()], 1);
    window.move_selection(1);
    engine.state_mut().text_window = Some(window);
    let flow = GameFlow::new(None, "Shift", 0);
    let mut ui = PlayUi::new();

    handle_text_window_key(
        KeyEvent::new(KeyCode::Char('x'), KeyModifiers::SHIFT),
        &mut engine,
        &flow,
        &TitleMenu::new(None, "Test", 0),
        Screen::Play,
        &mut ui,
    );
    assert!(engine.text_window().is_some());
    // `InputUpdate` maps keypad `8`/`2` to the same vertical delta as the
    // arrow keys (`INPUT.PAS:218-233`).
    handle_text_window_key(
        key(KeyCode::Char('2')),
        &mut engine,
        &flow,
        &TitleMenu::new(None, "Test", 0),
        Screen::Play,
        &mut ui,
    );
    assert_eq!(engine.text_window().expect("window").selected, 1);
    handle_text_window_key(
        key(KeyCode::Char('8')),
        &mut engine,
        &flow,
        &TitleMenu::new(None, "Test", 0),
        Screen::Play,
        &mut ui,
    );
    assert_eq!(engine.text_window().expect("window").selected, 0);
}

// Reference: `TextWindowSelect` applies the vertical delta
// and then exits on `InputShiftPressed` (`SRC/TXTWIND.PAS:288-290`, `362`);
// `InputUpdate` sets it for any Shift+movement key (`SRC/INPUT.PAS:237-242`).
#[test]
fn shift_up_in_a_text_window_moves_and_closes_in_dos() {
    let mut engine = Engine::from_board(test_board("Shift"), test_info());
    let mut window =
        crate::engine::TextWindow::new("Obj", &["first".to_string(), "second".to_string()], 1);
    window.move_selection(1);
    engine.state_mut().text_window = Some(window);
    let flow = GameFlow::new(None, "Shift", 0);
    let mut ui = PlayUi::new();

    handle_text_window_key(
        KeyEvent::new(KeyCode::Up, KeyModifiers::SHIFT),
        &mut engine,
        &flow,
        &TitleMenu::new(None, "Test", 0),
        Screen::Play,
        &mut ui,
    );
    assert!(
        engine.text_window().is_none(),
        "DOS moves the selection and exits on InputShiftPressed"
    );
}

// F2 & ADR 0068: `TextWindowDrawOpen`/`DrawClose` only
// `Delay` (`SRC/TXTWIND.PAS:108-145`), leaving keys in the single global
// `InputBuffer` (`SRC/INPUT.PAS:203-215`) across menu, play, and text windows.
#[test]
fn animation_keys_are_buffered_instead_of_dropped() {
    let mut buffer = input::InputBuffer::default();

    // `InputKeyBuffer` (`SRC/INPUT.PAS:210-215`) returns index 0 and carries
    // index `len - 2`: pushing `[w, Right, Up]` delivers `w`, then carries
    // `Right` across transitions without being dropped.
    buffer_animation_key(key(KeyCode::Char('w')), &mut buffer);
    buffer_animation_key(key(KeyCode::Right), &mut buffer);
    buffer_animation_key(key(KeyCode::Up), &mut buffer);
    assert_eq!(
        buffer.update().map(|event| event.code),
        Some(KeyCode::Char('w')),
        "first buffered key is delivered"
    );
    assert_eq!(
        buffer.update().map(|event| event.code),
        Some(KeyCode::Right),
        "carried key survives the transition"
    );
}

// Reference: `GamePaused` calls `InputUpdate` once per loop iteration
// (`SRC/GAME.PAS:1534`, `SRC/INPUT.PAS:203-215`): buffered keys in
// non-boundary pause must consume at most ONE key per iteration.
#[test]
fn paused_drain_consumes_at_most_one_buffered_key_per_iteration() {
    let mut engine = Engine::from_board(test_board("OneKey"), test_info());
    let mut flow = GameFlow::new(None, "OneKey", 0);
    let mut menu = TitleMenu::new(None, "OneKey", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;
    let held = HeldKeys::new(HeldKeyPolling::KeyRepeat);
    flow.begin_paused();
    engine.begin_paused();

    // `[Left, Right, Up]` delivers `Left` (blocked at x=1) on iteration 1 and
    // carries `Right` (`len - 2`) for iteration 2 (`SRC/INPUT.PAS:210-215`).
    let mut buffer = input::InputBuffer::default();
    buffer.push(key(KeyCode::Left));
    buffer.push(key(KeyCode::Right));
    buffer.push(key(KeyCode::Up));

    // Iteration 1 consumes ONLY `Left` (blocked -> stays paused at `(1, 1)`),
    // leaving `Right` buffered for iteration 2!
    let consumed1 = drain_one_paused_or_modal_key(
        &mut buffer,
        &held,
        &mut PlayContext {
            engine: &mut engine,
            flow: &mut flow,
            menu: &mut menu,
            screen: &mut screen,
            ui: &mut ui,
        },
        &mut last_direction,
        0,
    )
    .expect("iter 1");
    assert!(consumed1);
    assert_eq!(flow.mode(), Mode::Paused);
    assert_eq!(engine.player_position(), (1, 1));
    assert!(
        !buffer.is_empty(),
        "carried key must wait for next iteration (R13-M4)"
    );

    // Iteration 2 consumes `Right` (walkable -> unpauses and moves to `(2, 1)`).
    let consumed2 = drain_one_paused_or_modal_key(
        &mut buffer,
        &held,
        &mut PlayContext {
            engine: &mut engine,
            flow: &mut flow,
            menu: &mut menu,
            screen: &mut screen,
            ui: &mut ui,
        },
        &mut last_direction,
        0,
    )
    .expect("iter 2");
    assert!(consumed2);
    assert_eq!(flow.mode(), Mode::Playing);
    assert_eq!(engine.player_position(), (2, 1));
    assert!(buffer.is_empty());
}

// Reference: `GameWorldSave` passes `SavedGameFileName` as a `var` parameter
// (`SRC/GAME.PAS:815-826`), so a failed save still remembers the typed
// filename the next time `S` opens the prompt.
#[test]
fn failed_play_save_remembers_the_typed_filename() {
    let mut flow = GameFlow::new(None, "SaveFail", 0);
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('s')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::SavePrompt);
    for ch in "RUN9".chars() {
        assert_eq!(
            flow.handle_key(key(KeyCode::Char(ch)), None),
            FlowAction::None
        );
    }
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::Save);
    flow.note_save_result(Err("disk full".to_string()));
    assert_eq!(flow.mode(), Mode::IoError);
    assert_eq!(
        flow.saved_game_name(),
        "RUN9",
        "failed play save must still remember the typed filename (R13-L4)"
    );
}

// ADR 0030: the editor handoff carries the session video mode so the
// re-entered TUI does not silently revert to color.
#[test]
fn editor_handoff_carries_the_video_mode() {
    let mut engine = Engine::from_board(test_board("Config"), test_info());
    let mut flow = GameFlow::new(None, "Config", 0);
    let mut menu = TitleMenu::new(Some(Path::new("DEMO.ZZT")), "DEMO", 0);
    menu.set_video_mode(VideoMode::Monochrome);
    let mut screen = Screen::Menu;
    let mut world_path = Some(PathBuf::from("DEMO.ZZT"));
    let outcome = handle_menu_key(
        None,
        KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut world_path,
    );
    assert_eq!(
        outcome,
        Some(TuiOutcome::Edit {
            path: Some(PathBuf::from("DEMO.ZZT")),
            video_mode: VideoMode::Monochrome,
            sound_enabled: true,
        })
    );
}

// Reference: `SoundEnabled` is a process global (`SRC/SOUNDS.PAS:35`, `348`),
// so a `B` toggle in play carries into the editor `PauseOnError` gate
// (`SRC/GAME.PAS:646-650`, DIV-034).
#[test]
fn editor_handoff_carries_the_sound_enabled_toggle() {
    let mut engine = Engine::from_board(test_board("Config"), test_info());
    let mut flow = GameFlow::new(None, "Config", 0);
    flow.set_sound_enabled(false);
    let mut menu = TitleMenu::new(Some(Path::new("DEMO.ZZT")), "DEMO", 0);
    let mut screen = Screen::Menu;
    let mut world_path = Some(PathBuf::from("DEMO.ZZT"));
    let outcome = handle_menu_key(
        None,
        KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut world_path,
    );
    assert_eq!(
        outcome,
        Some(TuiOutcome::Edit {
            path: Some(PathBuf::from("DEMO.ZZT")),
            video_mode: VideoMode::Color,
            sound_enabled: false,
        })
    );
}

// Reference: `EditorLoop` checks the live
// `World.Info.IsSave` and the in-memory `SECRET` flag before editing; either one
// runs `WorldUnload; WorldCreate` (`SRC/EDITOR.PAS:621-624`). `IsSave` becomes
// true on the first unpause (`SRC/GAME.PAS:1566`). The session editor opens the
// live world, so the live gate is honored.
#[test]
fn edit_after_play_opens_a_blank_editor_not_the_disk_world() {
    let dir = std::env::temp_dir().join(format!("zzt_r22_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("LIVE.ZZT");

    let mut disk_world = world_create();
    disk_world.info.name = PascalString::new("Disk world");
    disk_world.boards[0].name = PascalString::new("Disk board");
    fs::write(&path, serialize_world(&disk_world).expect("serialize")).expect("write world");

    let mut engine = Engine::from_board(test_board("Live"), test_info());
    // `GAME.PAS:1566` sets the live flag on the first unpause.
    engine.state_mut().info.is_save = true;
    let mut flow = GameFlow::new(Some(&path), "LIVE", 0);
    let mut menu = TitleMenu::new(Some(&path), "LIVE", 0);
    let mut screen = Screen::Menu;
    let mut world_path = Some(path.clone());

    let outcome = handle_menu_key(
        None,
        key(KeyCode::Char('e')),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut world_path,
    );

    assert_eq!(
        outcome,
        Some(TuiOutcome::Edit {
            path: Some(path.clone()),
            video_mode: VideoMode::Color,
            sound_enabled: true,
        })
    );

    // The session opens the editor from the live world, not the disk path.
    let session = crate::session::SessionState::new(engine);
    let editor = session.open_editor(Some(&path));
    assert_eq!(
        editor.path, None,
        "DOS unloads and creates a blank world instead of editing the file"
    );
    assert_eq!(
        editor.world.boards[0].name.as_bytes(),
        b"Title screen".as_slice(),
        "WorldCreate names the blank board"
    );
    assert_eq!(editor.board_index, 1, "EditorAppendBoard adds board 1");

    let _ = fs::remove_dir_all(dir);
}

// Reference: the startup load is title-only
// (`WorldLoad(StartupWorldFileName, '.ZZT', true)`, `SRC/GAME.PAS:1493`); it
// sets `BoardCount := 0`, `CurrentBoard := 0`, and `IsSave := true`
// (`SRC/GAME.PAS:737-741`). The first `P` then reloads the full world from disk
// because `IsSave` is set (`SRC/GAME.PAS:1636-1638`), so title-board `#set` /
// `#give` effects do not carry into play. ADR 0065 implements the title-only
// startup load.
#[test]
fn startup_load_is_title_only_and_sets_is_save() {
    let dir = std::env::temp_dir().join(format!("zzt_s32_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("START.ZZT");

    let mut world = world_create();
    world.info.current_board = 1;
    let mut second = board_create();
    second.name = PascalString::new("Second");
    world.boards.push(second);
    fs::write(&path, serialize_world(&world).expect("serialize")).expect("write world");

    let engine = load_engine_title_only_with_progress(&path, |_| {}).expect("load world");

    assert_eq!(
        (
            engine.info().is_save,
            engine.info().current_board,
            engine.board().name.as_bytes(),
        ),
        (true, 0, b"Title screen".as_slice()),
        "the startup load is title-only and sets IsSave so the first P reloads"
    );

    let _ = fs::remove_dir_all(dir);
}

// Reference: the startup load is title-only and sets `IsSave`
// (`SRC/GAME.PAS:737-741`), so `P` reloads the world and `WorldLoad` opens the
// current board (`1636-1638`, `752`). `BoardChange(ReturnBoardId)` then writes
// `E_PLAYER` with `ElementDefs[E_PLAYER].Color` under stat 0 before
// `BoardClose`/`BoardOpen` (`270-276`, `1643`). RUNTIME-CONFIRMED with ZZT.EXE
// 3.2: a play board stored with element 2 under stat 0 saves `E_PLAYER` there,
// and the unpause `MoveStat` leaves the square empty.
#[test]
fn p_reload_resets_the_stat_zero_tile_to_a_player() {
    let dir = std::env::temp_dir().join(format!("zzt_pstart_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("PSTART.ZZT");

    let mut world = world_create();
    world.info.name = PascalString::new("PSTART");
    world.info.current_board = 1;
    let mut play = board_create();
    let (x, y) = (play.stats[0].x as usize, play.stats[0].y as usize);
    // Not a plain player tile: element 2 with a non-player color.
    play.tiles[y - 1][x - 1] = Tile {
        element: 2,
        color: 0x4F,
    };
    world.boards.push(play);
    fs::write(&path, serialize_world(&world).expect("serialize")).expect("write world");

    let mut engine = load_engine_title_only_with_progress(&path, |_| {}).expect("load world");
    assert!(engine.enter_monitor());
    let mut flow = GameFlow::new(Some(&path), "PSTART", 0);
    let mut menu = TitleMenu::new(Some(&path), "PSTART", 1);
    let mut screen = Screen::Menu;
    let mut world_path = Some(path.clone());

    let outcome = handle_menu_key(
        None,
        key(KeyCode::Char('p')),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut world_path,
    );
    assert_eq!(outcome, None);
    assert_eq!(screen, Screen::Play);
    assert_eq!(engine.info().current_board, 1);
    assert_eq!(
        engine.board().tiles[y - 1][x - 1],
        Tile {
            element: E_PLAYER,
            color: element_def(E_PLAYER).color,
        },
        "BoardChange writes the player tile under stat 0 before play"
    );

    let _ = fs::remove_dir_all(dir);
}

// ADR 0030: `--configure` starts on the configuration screen; a
// direct-play launch then resumes play without entering the monitor.
#[test]
fn configure_first_starts_on_the_configuration_screen() {
    assert_eq!(initial_screen(false, true), Screen::Menu);
    assert_eq!(initial_screen(true, true), Screen::Menu);
    assert_eq!(initial_screen(false, false), Screen::Play);
    assert!(configure_then_play(false, true));
    assert!(!configure_then_play(true, true));
    assert!(!configure_then_play(false, false));

    assert!(!start_play_after_configuration(true, MenuMode::Configure));
    assert!(start_play_after_configuration(true, MenuMode::Monitor));
    assert!(!start_play_after_configuration(true, MenuMode::QuitPrompt));
    assert!(!start_play_after_configuration(false, MenuMode::Monitor));
}

// ADR 0030: the configuration screen clears the full 80x25 text screen and
// shows the reference banner before the monitor menu.
#[test]
fn configure_screen_renders_over_the_full_terminal() {
    let path = demo_path();
    let data = fs::read(&path).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let engine = Engine::new(&world).expect("build engine");
    let flow = GameFlow::new(None, "DEMO", 0);
    let mut menu = TitleMenu::new(None, "DEMO", engine.info().current_board);
    menu.open_configure();
    let backend = TestBackend::new(MIN_TERMINAL_WIDTH, MIN_TERMINAL_HEIGHT);
    let mut terminal = Terminal::new(backend).expect("test terminal");

    terminal
        .draw(|frame| {
            draw(
                frame,
                &engine,
                &mut render::ScreenBuffer::rebuild(&engine),
                &flow,
                &menu,
                Screen::Menu,
                DrawFlags {
                    blink_on: true,
                    pause_blink: None,
                    transition_fill: false,
                },
            )
        })
        .expect("draw");
    let text = buffer_text(terminal.backend().buffer());
    assert!(text.contains("<=-  ZZT  -=>"));
    assert!(text.contains("Game Configuration"));
    assert!(text.contains("Video mode:  C)olor,  M)onochrome?"));
    assert!(text.contains("Press ESC to abort"));
    assert!(!text.contains("Pick a command:"));
}

// Reference: `ElementPlayerTick` mutates the global `InputKeyPressed` in its
// key `case` (`SRC/ELEMENTS.PAS:1407-1456`): `B` rewrites it to Space
// (`1441-1446`), `?` clears it (`1453-1456`), and the modal branches consume
// it (`GamePromptEndPlay` sets `#0`, `1302-1313`; a help/save window returns
// with its close key). The port clears one-shot modal keys so clones later in
// the cycle cannot reopen the modal.
#[test]
fn play_keys_apply_the_reference_input_key_rewrites() {
    let cases = [
        (KeyCode::Char('b'), Some(b' ')),
        (KeyCode::Char('?'), None),
        (KeyCode::Char('h'), None),
        (KeyCode::Char('f'), None),
        (KeyCode::Char('s'), None),
        (KeyCode::Char('q'), None),
        (KeyCode::Esc, None),
        (KeyCode::Char('t'), Some(b'T')),
        (KeyCode::Char('p'), Some(b'P')),
        (KeyCode::Char('x'), Some(b'X')),
    ];
    for (code, expected) in cases {
        let mut engine = Engine::from_board(test_board("Play"), test_info());
        let mut flow = GameFlow::new(None, "Test", 0);
        let mut last_direction = Some((1, 0));

        apply_play_key(&mut engine, &mut flow, &mut last_direction, key(code));

        assert_eq!(
            engine.state().tick_input.key,
            expected,
            "key {code:?} should leave {expected:?}"
        );
    }
}

// Reference: after `B` rewrites `InputKeyPressed := ' '`
// (`SRC/ELEMENTS.PAS:1441-1446`), the next player stat in the cycle takes the
// shoot branch (`1351-1385`) instead of toggling the sound again.
#[test]
fn player_clone_shoots_after_the_b_key_rewrite() {
    let mut board = test_board("Play");
    board.info.max_shots = 5;
    let mut clone = test_stat(10, 5);
    clone.p1 = 2;
    board.stats.push(clone);
    board.tiles[4][9] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    let mut info = test_info();
    info.ammo = 5;
    let mut engine = Engine::from_board(board, info);
    let mut flow = GameFlow::new(None, "Test", 0);
    let mut last_direction = Some((1, 0));

    apply_play_key(
        &mut engine,
        &mut flow,
        &mut last_direction,
        key(KeyCode::Char('b')),
    );
    engine.tick_with_board_time(0).expect("tick");

    assert!(!flow.sound_enabled());
    assert_eq!(engine.info().ammo, 4);
    assert!(
        engine.state().board.stats.iter().any(|stat| {
            engine
                .tile(stat.x as i16, stat.y as i16)
                .map(|tile| tile.element)
                == Some(E_BULLET)
        }),
        "the clone should fire a bullet"
    );
}

// Reference: a stat-backed player clone runs the same key `case`
// (`SRC/ELEMENTS.PAS:1407-1456`). The engine queues the flow-level request and
// the play loop opens the one-shot modal after the cycle.
#[test]
fn clone_key_requests_open_the_tui_modals() {
    for (key_byte, expected_mode) in [
        (b'Q', Mode::EndGamePrompt),
        (b'S', Mode::SavePrompt),
        (b'?', Mode::DebugPrompt),
        (b'P', Mode::Paused),
        (b'B', Mode::Playing),
    ] {
        let mut board = test_board("Play");
        let mut clone = test_stat(10, 5);
        clone.p1 = 2;
        board.stats.push(clone);
        board.tiles[4][9] = Tile {
            element: E_PLAYER,
            color: 0x1F,
        };
        let mut engine = Engine::from_board(board, test_info());
        engine.set_tick_input(TickInput {
            key: Some(key_byte),
            ..TickInput::default()
        });
        engine.tick_with_board_time(0).expect("tick");
        let mut flow = GameFlow::new(None, "Test", 0);
        let mut menu = TitleMenu::new(None, "Test", 0);
        let mut screen = Screen::Play;
        let mut last_direction = None;
        let mut ui = PlayUi::new();

        apply_player_key_requests(
            &mut engine,
            &mut flow,
            &mut menu,
            &mut screen,
            &mut last_direction,
            &mut ui,
        );

        assert_eq!(flow.mode(), expected_mode, "key {key_byte}");
        if key_byte == b'B' {
            assert!(!flow.sound_enabled());
        }
    }
}

// Reference: `H` displays `GAME.HLP` with the `Playing ZZT` title
// (`SRC/ELEMENTS.PAS:1447-1449`); a clone's request maps to the same TUI help
// window.
#[test]
fn clone_help_request_opens_the_reference_help_window() {
    let directory = std::env::temp_dir().join(format!(
        "zzt-port-p43-help-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    fs::create_dir_all(&directory).expect("create temp dir");
    let world_path = directory.join("TEST.ZZT");
    fs::write(&world_path, b"").expect("write world");
    fs::write(directory.join("GAME.HLP"), b"$Playing ZZT\r\n").expect("write help");

    let mut board = test_board("Play");
    let mut clone = test_stat(10, 5);
    clone.p1 = 2;
    board.stats.push(clone);
    board.tiles[4][9] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    let mut engine = Engine::from_board(board, test_info());
    engine.set_tick_input(TickInput {
        key: Some(b'H'),
        ..TickInput::default()
    });
    engine.tick_with_board_time(0).expect("tick");
    let mut flow = GameFlow::new(Some(&world_path), "Test", 0);
    let mut menu = TitleMenu::new(Some(&world_path), "Test", 0);
    let mut screen = Screen::Play;
    let mut last_direction = None;
    let mut ui = PlayUi::new();

    apply_player_key_requests(
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut last_direction,
        &mut ui,
    );

    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(flow.help_title(), "Playing ZZT");
    let _ = fs::remove_dir_all(&directory);
}

// Reference: restoring a zero-health `.SAV` enters `GamePaused = true`
// (`SRC/GAME.PAS:1519-1568`, `1678-1682`): it stays paused showing
// `Pausing...` until a walkable move unpauses (into zero-health play) or
// `Esc` exits directly through `HighScoresAdd` (`Mode::NameEntry`).
#[test]
fn zero_health_paused_restore_stays_paused_and_esc_opens_name_entry() {
    let mut info = test_info();
    info.health = 0;
    info.score = 250;
    let mut engine = Engine::from_board(test_board("DeadSav"), info.clone());
    let mut flow = GameFlow::new(None, "DeadSav", 250);
    let mut menu = TitleMenu::new(None, "DeadSav", 0);
    let mut screen = Screen::Play;
    let mut last_direction = None;
    let mut ui = PlayUi::new();

    flow.begin_paused();
    engine.begin_paused();
    sync_play_state(&mut engine, &mut flow, &mut ui);
    assert_eq!(
        flow.mode(),
        Mode::Paused,
        "sync_play_state must not convert Paused to GameOver at zero health (R13-H4)"
    );

    // Pressing Esc while paused at zero health skips `End this game?` and
    // opens `Mode::NameEntry` for a qualifying score (`SRC/ELEMENTS.PAS:1302-1306`).
    engine
        .state_mut()
        .sounds
        .push(crate::sound::SoundRequest::from_bytes(5, &[32, 4]));
    ui.drain(&mut engine);
    assert!(ui.sound.is_playing());
    handle_play_key(
        key(KeyCode::Esc),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );
    assert_eq!(flow.mode(), Mode::NameEntry);
    // `SoundClearQueue` runs before `HighScoresAdd` (`SRC/GAME.PAS:1594`).
    assert!(
        !ui.sound.is_playing(),
        "entering Mode::NameEntry must clear the death jingle (S10-3)"
    );

    // A walkable move while paused at zero health unpauses into `Mode::GameOver`.
    let mut engine2 = Engine::from_board(test_board("DeadSav2"), info);
    let mut flow2 = GameFlow::new(None, "DeadSav2", 250);
    let mut ui2 = PlayUi::new();
    flow2.begin_paused();
    engine2.begin_paused();
    sync_play_state(&mut engine2, &mut flow2, &mut ui2);
    assert_eq!(flow2.mode(), Mode::Paused);
    handle_play_key(
        key(KeyCode::Right),
        &mut engine2,
        &mut flow2,
        &mut menu,
        &mut screen,
        &mut ui2,
        &mut last_direction,
    );
    assert_eq!(flow2.mode(), Mode::GameOver);
    assert!(!engine2.is_paused());
    assert_eq!(engine2.player_position(), (2, 1));
}

// Reference: zero-health unpaused play obeys `stats[0].cycle`
// (`SRC/GAME.PAS:1570-1573`), so a dead `Cycle = 0` player cannot
// shoot, light a torch, or quit via stat 0's `ElementPlayerTick`.
#[test]
fn dead_cycle_zero_player_cannot_shoot_or_quit() {
    let mut board = test_board("DeadFrozen");
    board.info.max_shots = 5;
    board.stats[0].cycle = 0;
    let mut info = test_info();
    info.health = 0;
    info.ammo = 5;
    let mut engine = Engine::from_board(board, info);
    let mut flow = GameFlow::new(None, "DeadFrozen", 0);
    let mut menu = TitleMenu::new(None, "DeadFrozen", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = Some((1, 0));
    flow.note_game_over(0);

    step_play_cycle_with_key(
        Some(key(KeyCode::Char(' '))),
        0,
        &mut PlayContext {
            engine: &mut engine,
            flow: &mut flow,
            menu: &mut menu,
            screen: &mut screen,
            ui: &mut ui,
        },
        &mut last_direction,
    )
    .expect("dead cycle-0 space");
    assert_eq!(engine.info().ammo, 5, "Cycle = 0 dead player cannot shoot");

    step_play_cycle_with_key(
        Some(key(KeyCode::Esc)),
        0,
        &mut PlayContext {
            engine: &mut engine,
            flow: &mut flow,
            menu: &mut menu,
            screen: &mut screen,
            ui: &mut ui,
        },
        &mut last_direction,
    )
    .expect("dead cycle-0 esc");
    assert_eq!(screen, Screen::Play, "Cycle = 0 dead player cannot quit");
    assert_eq!(flow.mode(), Mode::GameOver);
}

// Reference: `GamePlayLoop` calls `SoundClearQueue` and `HighScoresAdd`
// whenever play exits at zero health (`SRC/GAME.PAS:1594-1599`),
// including via a stat-backed `E_MONITOR` exit or a player clone's `Q`/`Esc`.
#[test]
fn zero_health_monitor_exit_and_clone_end_play_open_name_entry_and_clear_audio() {
    // 1. Zero-health `E_MONITOR` play exit.
    let mut board = test_board("DeadMon");
    board.tiles[0][1] = Tile {
        element: crate::engine::E_MONITOR,
        color: 0x07,
    };
    let mut mon = test_stat(2, 1);
    mon.cycle = 1;
    board.stats.push(mon);
    let mut info = test_info();
    info.health = 0;
    info.score = 300;
    let mut engine = Engine::from_board(board, info.clone());
    let mut flow = GameFlow::new(None, "DeadMon", 300);
    let mut menu = TitleMenu::new(None, "DeadMon", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;
    flow.note_game_over(300);
    engine
        .state_mut()
        .sounds
        .push(crate::sound::SoundRequest::from_bytes(5, &[32, 4]));
    ui.drain(&mut engine);
    assert!(ui.sound.is_playing());

    // Pressing `A` (an `ElementMonitorTick` exit key that stat 0 ignores).
    step_play_cycle_with_key(
        Some(key(KeyCode::Char('a'))),
        0,
        &mut PlayContext {
            engine: &mut engine,
            flow: &mut flow,
            menu: &mut menu,
            screen: &mut screen,
            ui: &mut ui,
        },
        &mut last_direction,
    )
    .expect("dead monitor exit");
    assert_eq!(
        flow.mode(),
        Mode::NameEntry,
        "zero-health E_MONITOR exit must run HighScoresAdd (R13-L5)"
    );
    assert!(
        !ui.sound.is_playing(),
        "audio must be cleared on NameEntry (S10-3)"
    );

    // 2. Player clone `Q`/`Esc` while dead (with stat 0 frozen at `Cycle = 0`).
    let mut board2 = test_board("DeadClone");
    board2.stats[0].cycle = 0;
    board2.tiles[0][1] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    let mut clone = test_stat(2, 1);
    clone.cycle = 1;
    board2.stats.push(clone);
    let mut engine2 = Engine::from_board(board2, info);
    let mut flow2 = GameFlow::new(None, "DeadClone", 300);
    let mut screen2 = Screen::Play;
    let mut ui2 = PlayUi::new();
    flow2.note_game_over(300);

    step_play_cycle_with_key(
        Some(key(KeyCode::Char('q'))),
        0,
        &mut PlayContext {
            engine: &mut engine2,
            flow: &mut flow2,
            menu: &mut menu,
            screen: &mut screen2,
            ui: &mut ui2,
        },
        &mut last_direction,
    )
    .expect("dead clone quit");
    assert_eq!(
        flow2.mode(),
        Mode::NameEntry,
        "player clone Q/Esc while dead must exit through HighScoresAdd (R13-L5)"
    );
}

// Reference: `TextWindowDrawOpen` saves the screen rows behind the window
// (`SRC/TXTWIND.PAS:108-127`, save at 114) and `TextWindowDrawClose` restores
// them (`129-145`, restore at 139-142). The port snapshots the board-only buffer
// at open, ignores draws while the overlay owns the screen, and restores the
// snapshot at close before the interrupted cycle resumes (ADR 0061).
#[test]
fn text_window_close_restores_the_board_saved_at_open() {
    let mut engine = Engine::from_board(test_board("Test"), test_info());
    let mut ui = PlayUi::new();
    let rebuild_menu = TitleMenu::new(None, "Test", 0);
    ui.rebuild_screen(&mut engine, Screen::Play, &rebuild_menu, true);

    // A draw before the window opens is part of the saved screen: the reference
    // saves the rows in `TextWindowDrawOpen` after the preceding draws
    // (`SRC/TXTWIND.PAS:108-127`, save at 114).
    engine.state_mut().board.tiles[0][0].color = 0x4E;
    engine.state_mut().record_draw(1, 1);
    ui.drain(&mut engine);
    let saved = ui.screen.clone();
    assert_eq!(saved.cell(0, 0).unwrap().attribute, 0x4E);

    engine.state_mut().text_window = Some(crate::engine::TextWindow::new("Test", &[], 1));
    ui.sync_text_window(&engine);

    // A draw under the overlay does not reach the board buffer.
    engine.state_mut().board.tiles[0][0].color = 0x1F;
    engine.state_mut().record_draw(1, 1);
    ui.drain(&mut engine);
    assert_eq!(ui.screen, saved, "the open window owns the screen");

    // A write inside the reference saved region (rows 3-21 x columns 5-54) is
    // undone by the close restore. The engine drops draws under the overlay, so
    // write the buffer directly to exercise the restore.
    let marker = crate::engine::CellAppearance {
        glyph: b'X',
        attribute: 0x4E,
        text: false,
        text_white: false,
    };
    ui.screen.apply(crate::engine::ScreenEvent {
        x: 5,
        y: 5,
        appearance: marker,
    });
    assert_eq!(ui.screen.cell(5, 5), Some(marker));

    // Closing restores the saved region.
    engine.close_text_window();
    ui.sync_text_window(&engine);
    assert_eq!(
        ui.screen.cell(5, 5),
        saved.cell(5, 5),
        "the saved text-window region is restored"
    );
    assert_eq!(ui.screen, saved);

    // A draw after the close applies to the restored board.
    engine.state_mut().record_draw(1, 1);
    ui.drain(&mut engine);
    assert_eq!(ui.screen.cell(0, 0).unwrap().attribute, 0x1F);
}

// Reference: the restored board is in place before the interrupted cycle's
// remaining stats run (`TextWindowDrawClose`, `SRC/TXTWIND.PAS:129-145`;
// `TextWindowSelect` returns to `GamePlayLoop`, `SRC/GAME.PAS:1570-1591`). A
// later stat's resumed draw must land on the restored board, not be overwritten
// by the snapshot.
#[test]
fn text_window_restore_happens_before_the_resumed_cycle() {
    let mut board = test_board("Resume");
    let mut object = test_stat(5, 5);
    object.data = b"@Talker\rHello\rWorld\r#END\r".to_vec();
    board.stats.push(object);
    board.tiles[4][4] = Tile {
        element: E_OBJECT,
        color: 0x0F,
    };
    let mut star = test_stat(6, 6);
    star.p1 = 1;
    star.p2 = 100;
    board.stats.push(star);
    board.tiles[5][5] = Tile {
        element: E_STAR,
        color: 0x0F,
    };
    let mut engine = Engine::from_board(board, test_info());
    let mut ui = PlayUi::new();
    let rebuild_menu = TitleMenu::new(None, "Resume", 0);
    ui.rebuild_screen(&mut engine, Screen::Play, &rebuild_menu, true);
    let saved = ui.screen.clone();

    // The object opens a window inside the tick, freezing the remaining stats
    // (`SRC/TXTWIND.PAS:273`, `SRC/GAME.PAS:1570-1591`).
    engine.tick().expect("tick");
    assert!(engine.text_window().is_some());
    assert!(engine.cycle_resume_pending());
    ui.drain(&mut engine);
    ui.sync_text_window(&engine);

    // An undrawn mutation while the overlay owns the screen is not visible.
    engine.state_mut().board.tiles[5][5].color = 0x4E;
    assert_eq!(ui.screen.cell(5, 5), saved.cell(5, 5));

    engine.close_text_window();
    let mut flow = GameFlow::new(None, "Resume", 0);
    let mut menu = TitleMenu::new(None, "Resume", 0);
    let mut screen = Screen::Play;
    let mut last_direction = None;
    resume_after_text_window(
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut last_direction,
        &mut ui,
    )
    .expect("resume");

    // The star's resumed draw lands on the restored board: the cell shows the
    // live drawn appearance, not the pre-window snapshot.
    let live = crate::engine::board_cell(&engine.state, 6, 6).expect("live star cell");
    assert_eq!(ui.screen.cell(5, 5), Some(live));
    assert_ne!(ui.screen.cell(5, 5), saved.cell(5, 5));
}

// Reference: `TextWindowDrawClose` restores the saved screen before `OopSend`
// and the `StartParsing` continuation (`SRC/OOP.PAS:844-849`), so a hyperlink
// label's tile draws land on the restored board.
#[test]
fn send_link_draws_land_on_the_restored_board() {
    let mut board = test_board("Send");
    let mut object = test_stat(5, 5);
    object.data = b"@Obj\r:GO\r#put N gem\r#end\r".to_vec();
    board.stats.push(object);
    board.tiles[4][4] = Tile {
        element: E_OBJECT,
        color: 0x0F,
    };
    let mut engine = Engine::from_board(board, test_info());
    let mut ui = PlayUi::new();
    let rebuild_menu = TitleMenu::new(None, "Send", 0);
    ui.rebuild_screen(&mut engine, Screen::Play, &rebuild_menu, true);
    engine.state_mut().text_window = Some(crate::engine::TextWindow::new(
        "Obj",
        &["!GO;go".to_string()],
        1,
    ));
    ui.sync_text_window(&engine);

    let flow = GameFlow::new(None, "Send", 0);
    handle_text_window_key(
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        &mut engine,
        &flow,
        &TitleMenu::new(None, "Test", 0),
        Screen::Play,
        &mut ui,
    );
    assert!(engine.text_window().is_none());

    // `#put N gem` writes north of the object at (5,5).
    let live = crate::engine::board_cell(&engine.state, 5, 4).expect("gem cell");
    assert_eq!(ui.screen.cell(4, 3), Some(live));
    assert_eq!(live.glyph, element_def(E_GEM).character);
}

// Reference: `TextWindowDrawClose` restores the saved board region BEFORE
// `OopExecute` runs deferred `replaceStat` (`#DIE`/`#BECOME`)
// (`SRC/TXTWIND.PAS:129-145`, `SRC/OOP.PAS:844-860`), so an object inside the
// window box that displays multi-line text and then `#DIE`s or `#BECOME`s must
// disappear or transform immediately on the screen buffer when the window
// closes (not remain as a stale ghost until touched again).
#[test]
fn text_window_close_draws_deferred_die_and_become_on_restored_board() {
    let mut board = test_board("Kitchen");
    board.stats[0].x = 26;
    board.stats[0].y = 16;
    board.tiles[0][0] = Tile {
        element: E_EMPTY,
        color: 0,
    };
    board.tiles[15][25] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };

    let mut bacon = test_stat(27, 16);
    bacon.p1 = b'@';
    bacon.data =
        b"@Bacon\r#end\r:touch\rYum!\rDino Bacon!\rFood for the gods!\r#give health 25\r#die\r#end\r"
            .to_vec();
    board.stats.push(bacon);
    board.tiles[15][26] = Tile {
        element: E_OBJECT,
        color: 0x0C,
    };

    let mut changer = test_stat(27, 15);
    changer.p1 = b'*';
    changer.data = b"@Changer\r#end\r:touch\rLine 1\rLine 2\r#become gem\r#end\r".to_vec();
    board.stats.push(changer);
    board.tiles[14][26] = Tile {
        element: E_OBJECT,
        color: 0x0E,
    };

    let mut engine = Engine::from_board(board, test_info());
    let mut ui = PlayUi::new();
    let mut flow = GameFlow::new(None, "Kitchen", 0);
    let mut menu = TitleMenu::new(None, "Kitchen", 0);
    let mut screen = Screen::Play;
    let mut last_direction = None;
    ui.rebuild_screen(&mut engine, Screen::Play, &menu, true);
    assert_eq!(ui.screen.cell(26, 15).unwrap().glyph, b'@');

    // Touch `@Bacon` to the east, then tick so stat 1 executes `:touch` and
    // opens its 3-line text window with deferred `#die`.
    engine.move_player(1, 0);
    engine.tick().expect("tick bacon touch");
    assert!(engine.text_window().is_some());
    ui.drain(&mut engine);
    ui.sync_text_window(&engine);

    // Close with Enter: `#die` must land on the restored screen immediately.
    handle_text_window_key(
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        &mut engine,
        &flow,
        &menu,
        screen,
        &mut ui,
    );
    resume_after_text_window(
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut last_direction,
        &mut ui,
    )
    .expect("resume after bacon");

    assert_eq!(engine.tile(27, 16).unwrap().element, E_EMPTY);
    assert_eq!(
        ui.screen.cell(26, 15),
        Some(crate::engine::CellAppearance::blank()),
        "closing a multi-line #die object window must erase its glyph from the screen buffer"
    );

    // Move north to (26, 15) and touch `@Changer` at (27, 15), closing with Esc.
    engine.move_player(0, -1);
    ui.drain(&mut engine);
    engine.move_player(1, 0);
    engine.tick().expect("tick changer touch");
    assert!(engine.text_window().is_some());
    ui.drain(&mut engine);
    ui.sync_text_window(&engine);

    handle_text_window_key(
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
        &mut engine,
        &flow,
        &menu,
        screen,
        &mut ui,
    );
    resume_after_text_window(
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut last_direction,
        &mut ui,
    )
    .expect("resume after changer");

    assert_eq!(engine.tile(27, 15).unwrap().element, E_GEM);
    let live_gem = crate::engine::board_cell(&engine.state, 27, 15).expect("live gem");
    assert_eq!(
        ui.screen.cell(26, 14),
        Some(live_gem),
        "closing a multi-line #become object window must draw the replacement tile"
    );
}

// Reference: `ElementScrollTouch` removes the scroll after `OopExecute`'s
// `TextWindowDrawClose` restores the board (`SRC/ELEMENTS.PAS:1035-1039`,
// `SRC/TXTWIND.PAS:129-145`), so closing a multi-line scroll with Enter must
// immediately erase the scroll from the screen buffer.
#[test]
fn text_window_close_erases_multiline_scroll_from_restored_board() {
    let mut board = test_board("ScrollRoom");
    board.stats[0].x = 26;
    board.stats[0].y = 16;
    board.tiles[0][0] = Tile {
        element: E_EMPTY,
        color: 0,
    };
    board.tiles[15][25] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    let mut scroll = test_stat(27, 16);
    scroll.data = b"Line one\rLine two\r".to_vec();
    board.stats.push(scroll);
    board.tiles[15][26] = Tile {
        element: E_SCROLL,
        color: 0x0F,
    };

    let mut engine = Engine::from_board(board, test_info());
    let mut ui = PlayUi::new();
    let mut flow = GameFlow::new(None, "ScrollRoom", 0);
    let mut menu = TitleMenu::new(None, "ScrollRoom", 0);
    let mut screen = Screen::Play;
    let mut last_direction = None;
    ui.rebuild_screen(&mut engine, Screen::Play, &menu, true);
    assert_eq!(
        ui.screen.cell(26, 15).unwrap().glyph,
        element_def(E_SCROLL).character
    );

    engine.move_player(1, 0);
    assert!(engine.text_window().is_some());
    ui.drain(&mut engine);
    ui.sync_text_window(&engine);

    handle_text_window_key(
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        &mut engine,
        &flow,
        &menu,
        screen,
        &mut ui,
    );
    resume_after_text_window(
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut last_direction,
        &mut ui,
    )
    .expect("resume after scroll");

    assert_eq!(engine.tile(27, 16).unwrap().element, E_EMPTY);
    assert_eq!(
        ui.screen.cell(26, 15),
        Some(crate::engine::CellAppearance::blank()),
        "closing a multi-line scroll window must erase the scroll from the screen buffer"
    );
}

// Reference: the board-only buffer is rebuilt from live state on load/board
// change (`SRC/GAME.PAS:401-425`), and recorded draws are applied after an
// engine entry point (ADR 0061).
#[test]
fn play_ui_rebuilds_and_drains_the_board_screen() {
    let mut engine = Engine::from_board(test_board("Test"), test_info());
    let mut ui = PlayUi::new();
    let menu = TitleMenu::new(None, "Test", 0);

    ui.rebuild_screen(&mut engine, Screen::Play, &menu, true);
    assert_eq!(ui.screen.cell(0, 0).unwrap().glyph, 2);
    assert_eq!(ui.screen.cell(0, 0).unwrap().attribute, 0x1F);

    // A recorded draw is applied at the next drain.
    engine.state_mut().record_draw(1, 1);
    ui.drain(&mut engine);
    assert_eq!(ui.screen.cell(0, 0).unwrap().attribute, 0x1F);

    // An undrawn mutation is overwritten by a rebuild.
    engine.state_mut().board.tiles[0][0].color = 0x7F;
    assert_eq!(ui.screen.cell(0, 0).unwrap().attribute, 0x1F);
    ui.rebuild_screen(&mut engine, Screen::Play, &menu, true);
    assert_eq!(ui.screen.cell(0, 0).unwrap().attribute, 0x7F);
}

// Reference: monitor entry runs `TransitionDrawToBoard` (`SRC/GAME.PAS:1508-1509`,
// `416-425`). The TUI rebuilds the buffer from live state on the same entry,
// clearing the superseded transition log; the live monitor tile is shown.
#[test]
fn monitor_enter_draws_are_superseded_by_the_rebuild() {
    let mut engine = Engine::from_board(test_board("Test"), test_info());
    let mut ui = PlayUi::new();
    let menu = TitleMenu::new(None, "Test", 0);

    assert!(engine.enter_monitor());
    assert!(
        !engine.state().screen_events().is_empty(),
        "monitor entry records the transition draw"
    );
    ui.rebuild_screen(&mut engine, Screen::Menu, &menu, true);
    assert!(
        engine.state().screen_events().is_empty(),
        "the rebuild clears the superseded log"
    );
    let (x, y) = engine.player_position();
    assert_eq!(
        ui.screen
            .cell((x - 1) as u16, (y - 1) as u16)
            .unwrap()
            .glyph,
        element_def(E_MONITOR).character
    );
}

// N3. Reference: the scroll touch runs inside `ElementPlayerTick`;
// `TextWindowSelect` blocks inside `OopExecute`, and after it returns the same
// cycle continues with the end-of-tick torch/energizer/time blocks and stats
// 1..n (`SRC/ELEMENTS.PAS:1391-1404`, `1407-1493`, `SRC/GAME.PAS:1570-1591`).
// The port opens the window from the TUI key path and
// `cycle_blocks_tick_after_key` skips the tick (`src/tui/mod.rs:967-976`);
// a bump does not set `cycle_resume`, so `resume_after_text_window` returns
// without ticking (`:1995-1997`) and the whole turn is lost.
#[test]
fn scroll_touch_after_the_window_still_ticks_the_cycle() {
    let mut board = test_board("Scroll turn");
    board.tiles[0][0] = Tile::default();
    board.stats[0].x = 5;
    board.stats[0].y = 5;
    board.tiles[4][4] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };

    let mut scroll = test_stat(6, 5);
    scroll.data = b"Line1\rLine2\r".to_vec();
    board.stats.push(scroll);
    board.tiles[4][5] = Tile {
        element: E_SCROLL,
        color: 0x0E,
    };

    // A deterministic later stat: an object with a fixed east step.
    let mut walker = test_stat(8, 5);
    walker.step_x = 1;
    board.stats.push(walker);
    board.tiles[4][7] = Tile {
        element: E_OBJECT,
        color: 0x0F,
    };

    let mut engine = Engine::from_board(board, test_info());
    engine.state_mut().info.torch_ticks = 50;
    let mut flow = GameFlow::new(None, "Scroll turn", 0);
    let mut menu = TitleMenu::new(None, "Scroll turn", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;
    ui.rebuild_screen(&mut engine, screen, &menu, true);

    handle_play_key(
        key(KeyCode::Right),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );

    // The bump opens the scroll window and cancels the step, like
    // `TextWindowSelect`'s `InputUpdate` (`SRC/TXTWIND.PAS:287-290`).
    assert!(engine.text_window().is_some());
    assert_eq!(engine.player_position(), (5, 5));
    assert!(cycle_blocks_tick(
        flow.mode(),
        engine.text_window().is_some()
    ));

    handle_text_window_key(
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        &mut engine,
        &flow,
        &TitleMenu::new(None, "Test", 0),
        Screen::Play,
        &mut ui,
    );
    assert!(engine.text_window().is_none());
    resume_after_text_window(
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut last_direction,
        &mut ui,
    )
    .expect("resume");

    let walker_position = engine
        .board()
        .stats
        .iter()
        .find(|stat| stat.step_x == 1)
        .map(|stat| (stat.x, stat.y));
    assert_eq!(
        (walker_position, engine.info().torch_ticks),
        (Some((9, 5)), 49),
        "the same cycle's remaining stats and torch countdown run after the window"
    );
}

// N4. Reference: `ElementPlayerTick` opens the help/save/end/debug
// modal inside its key `case` (`SRC/ELEMENTS.PAS:1431-1456`); the modal blocks
// there and the same tick then runs the torch/energizer/time blocks and the
// Reference: `ElementPlayerTick` Stage C (`SRC/ELEMENTS.PAS:1431-1456`,
// ADR 0068): opening a blocking modal (`S`/`?`/`H`/`F`/`Q`/`Esc`)
// freezes Stage D and stats `1..` BEFORE the modal executes:
// - `S` saves pre-tick health before an adjacent lion ticks,
// - `?ZAP` kills an adjacent lion before it can tick,
// - `Q -> N`/`Esc` runs the lion only AFTER the modal closes,
// - `Q -> Y` aborts the cycle and NEVER ticks the lion!
#[test]
fn modal_keys_yield_before_stage_d_and_later_stats_then_resume_or_abort() {
    let directory = std::env::temp_dir().join(format!(
        "zzt-port-r12-h3-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    fs::create_dir_all(&directory).expect("create temp dir");
    let world_path = directory.join("TEST.ZZT");
    fs::write(&world_path, b"").expect("write world");
    fs::write(directory.join("GAME.HLP"), b"$Playing ZZT\r\n").expect("write game help");
    fs::write(directory.join("ORDER.HLP"), b"$Order form\r\n").expect("write order help");

    let build_with_adjacent_object = || {
        let mut board = test_board("Modal");
        // Adjacent object at `(2, 1)` sets flag `TICKED` when stat 1 runs.
        board.tiles[0][1] = Tile {
            element: crate::engine::E_OBJECT,
            color: 0x0F,
        };
        let mut obj = test_stat(2, 1);
        obj.cycle = 1;
        obj.data = b"@Guard\r#set TICKED\r#end\r".to_vec();
        board.stats.push(obj);
        let mut info = test_info();
        info.torch_ticks = 41;
        Engine::from_board(board, info)
    };

    // 1. Opening each modal parks BEFORE Stage D (torch stays 41) and BEFORE
    //    stat 1 (`TICKED` stays false), then closing resumes both!
    for (open_key, close_key) in [
        (KeyCode::Char('h'), KeyCode::Esc),
        (KeyCode::Char('f'), KeyCode::Esc),
        (KeyCode::Char('?'), KeyCode::Esc),
        (KeyCode::Char('s'), KeyCode::Esc),
        (KeyCode::Char('q'), KeyCode::Char('n')),
    ] {
        let mut engine = build_with_adjacent_object();
        let mut flow = GameFlow::new(Some(&world_path), "Modal", 0);
        let mut menu = TitleMenu::new(Some(&world_path), "Modal", 0);
        let mut screen = Screen::Play;
        let mut ui = PlayUi::new();
        let mut last_direction = None;

        step_play_cycle_with_key(
            Some(key(open_key)),
            0,
            &mut PlayContext {
                engine: &mut engine,
                flow: &mut flow,
                menu: &mut menu,
                screen: &mut screen,
                ui: &mut ui,
            },
            &mut last_direction,
        )
        .expect("open modal");
        assert_ne!(flow.mode(), Mode::Playing, "key {open_key:?} opens modal");
        assert!(engine.has_modal_resume());
        assert_eq!(
            engine.info().torch_ticks,
            41,
            "Stage D must not run before {open_key:?} modal closes"
        );
        assert!(
            !engine.flag_set("TICKED"),
            "stat 1 must not tick before {open_key:?} modal closes (R12-H3)"
        );

        handle_play_key(
            key(close_key),
            &mut engine,
            &mut flow,
            &mut menu,
            &mut screen,
            &mut ui,
            &mut last_direction,
        );
        finish_modal_if_closed(
            &mut engine,
            &mut flow,
            &mut menu,
            &mut screen,
            &mut ui,
            &mut last_direction,
            0,
        )
        .expect("resume after modal");
        assert_eq!(flow.mode(), Mode::Playing);
        assert!(!engine.has_modal_resume());
        assert_eq!(engine.info().torch_ticks, 40, "Stage D runs after close");
        assert!(
            engine.flag_set("TICKED"),
            "stat 1 ticks after {open_key:?} modal closes"
        );
    }

    // 2. `?ZAP` kills the adjacent object BEFORE stat 1 can tick!
    {
        let mut engine = build_with_adjacent_object();
        let mut flow = GameFlow::new(Some(&world_path), "Modal", 0);
        let mut menu = TitleMenu::new(Some(&world_path), "Modal", 0);
        let mut screen = Screen::Play;
        let mut ui = PlayUi::new();
        let mut last_direction = None;

        step_play_cycle_with_key(
            Some(key(KeyCode::Char('?'))),
            0,
            &mut PlayContext {
                engine: &mut engine,
                flow: &mut flow,
                menu: &mut menu,
                screen: &mut screen,
                ui: &mut ui,
            },
            &mut last_direction,
        )
        .expect("open debug");
        for ch in "ZAP".chars() {
            handle_play_key(
                key(KeyCode::Char(ch)),
                &mut engine,
                &mut flow,
                &mut menu,
                &mut screen,
                &mut ui,
                &mut last_direction,
            );
        }
        handle_play_key(
            key(KeyCode::Enter),
            &mut engine,
            &mut flow,
            &mut menu,
            &mut screen,
            &mut ui,
            &mut last_direction,
        );
        finish_modal_if_closed(
            &mut engine,
            &mut flow,
            &mut menu,
            &mut screen,
            &mut ui,
            &mut last_direction,
            0,
        )
        .expect("resume after zap");
        assert!(
            !engine.flag_set("TICKED"),
            "?ZAP must destroy the adjacent stat before it can tick (R12-H3)"
        );
    }

    // 3. `Q -> Y` aborts the cycle and NEVER ticks Stage D or stat 1!
    {
        let mut engine = build_with_adjacent_object();
        let mut flow = GameFlow::new(Some(&world_path), "Modal", 0);
        let mut menu = TitleMenu::new(Some(&world_path), "Modal", 0);
        let mut screen = Screen::Play;
        let mut ui = PlayUi::new();
        let mut last_direction = None;

        step_play_cycle_with_key(
            Some(key(KeyCode::Char('q'))),
            0,
            &mut PlayContext {
                engine: &mut engine,
                flow: &mut flow,
                menu: &mut menu,
                screen: &mut screen,
                ui: &mut ui,
            },
            &mut last_direction,
        )
        .expect("open quit");
        handle_play_key(
            key(KeyCode::Char('y')),
            &mut engine,
            &mut flow,
            &mut menu,
            &mut screen,
            &mut ui,
            &mut last_direction,
        );
        finish_modal_if_closed(
            &mut engine,
            &mut flow,
            &mut menu,
            &mut screen,
            &mut ui,
            &mut last_direction,
            0,
        )
        .expect("abort after quit");
        assert_eq!(screen, Screen::Menu);
        assert!(!engine.has_modal_resume());
        assert_eq!(engine.info().torch_ticks, 41);
        assert!(
            !engine.flag_set("TICKED"),
            "Q -> Y must never tick stat 1 (R12-H3)"
        );
    }

    let _ = fs::remove_dir_all(&directory);
}

// Reference: closing a Stage C modal (`GameDebugPrompt`) inside `step_dos_tick`
// resumes and completes the parked cycle once (`SRC/GAME.PAS:1573-1586`) without
// running a second `engine.tick()` in the same call. RUNTIME-CONFIRMED against
// real ZZT.EXE 3.2.
#[test]
fn step_dos_tick_modal_close_advances_exactly_one_cycle() {
    let mut engine = Engine::from_board(test_board("ModalTick"), test_info());
    engine.state_mut().tick = 10;
    let mut flow = GameFlow::new(None, "ModalTick", 0);
    let mut last_direction = None;
    let mut board_screen = render::ScreenBuffer::rebuild(&engine);
    let mut text_window_board = None;

    step_dos_tick(
        &mut engine,
        &mut flow,
        &mut last_direction,
        &[key(KeyCode::Char('?'))],
        &mut board_screen,
        &mut text_window_board,
    )
    .expect("open debug prompt");
    assert_eq!(flow.mode(), Mode::DebugPrompt);
    assert_eq!(
        engine.state().tick,
        11,
        "Stage A advances CurrentTick once at cycle start (10 -> 11)"
    );

    for ch in "ammo".chars() {
        step_dos_tick(
            &mut engine,
            &mut flow,
            &mut last_direction,
            &[key(KeyCode::Char(ch))],
            &mut board_screen,
            &mut text_window_board,
        )
        .expect("type debug char");
    }
    step_dos_tick(
        &mut engine,
        &mut flow,
        &mut last_direction,
        &[key(KeyCode::Enter)],
        &mut board_screen,
        &mut text_window_board,
    )
    .expect("accept debug prompt");

    assert_eq!(flow.mode(), Mode::Playing);
    assert_eq!(engine.info().ammo, 5);
    assert_eq!(
        engine.state().tick,
        11,
        "closing a modal must finish only the parked cycle without ticking a second cycle"
    );
}

// N5. Reference: `TextWindowSelect` calls `InputUpdate` in its loop
// (`SRC/TXTWIND.PAS:287`); a Shift+Right accept sets `InputDeltaX = 1`
// (`SRC/INPUT.PAS:225-242`), and `ElementPlayerTick` then steps the player
// (`SRC/ELEMENTS.PAS:1393-1400`). The port always clears the tick delta when a
// touch opens a window (`src/engine/mod.rs:4110-4112`) and the bump path stores
// no `cycle_resume`, so the player stays put.
#[test]
fn shift_right_accepting_a_scroll_steps_the_player_in_dos() {
    let mut board = test_board("ScrollShift");
    board.tiles[0][0] = Tile::default();
    board.stats[0].x = 5;
    board.stats[0].y = 5;
    board.tiles[4][4] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };

    let mut scroll = test_stat(5, 4);
    scroll.data = b"Line1\rLine2\r".to_vec();
    board.stats.push(scroll);
    board.tiles[3][4] = Tile {
        element: E_SCROLL,
        color: 0x0E,
    };

    let mut engine = Engine::from_board(board, test_info());
    let mut flow = GameFlow::new(None, "ScrollShift", 0);
    let mut menu = TitleMenu::new(None, "ScrollShift", 0);
    let mut screen = Screen::Play;
    let mut ui = PlayUi::new();
    let mut last_direction = None;
    ui.rebuild_screen(&mut engine, screen, &menu, true);

    handle_play_key(
        key(KeyCode::Up),
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut ui,
        &mut last_direction,
    );
    assert!(engine.text_window().is_some());
    assert_eq!(engine.player_position(), (5, 5));

    handle_text_window_key(
        KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT),
        &mut engine,
        &flow,
        &TitleMenu::new(None, "Test", 0),
        Screen::Play,
        &mut ui,
    );
    assert!(engine.text_window().is_none());
    resume_after_text_window(
        &mut engine,
        &mut flow,
        &mut menu,
        &mut screen,
        &mut last_direction,
        &mut ui,
    )
    .expect("resume");

    assert_eq!(
        engine.player_position(),
        (6, 5),
        "DOS steps right when the scroll is accepted with Shift+Right"
    );
}

// Reference: `WindowOrigin` text-window resume (`SRC/TXTWIND.PAS:287-291, 362`,
// `SRC/ELEMENTS.PAS:1387-1405`, `SRC/GAME.PAS:1539-1567`):
// 1. Object window closed with Shift+Right does NOT move stat 0.
// 2. Stat-0 scroll closed with Shift+Right checks `Walkable` only (does NOT
//    re-run `TouchProc` on a gem at `(6, 5)`) and plays the 110 Hz blip.
// 3. Stat-0 scroll closed with Shift+Up steps up onto the vacated scroll cell
//    and plays the 110 Hz blip.
// 4. Paused scroll closed with Shift+Up moves stat 0 and unpauses.
// 5. Title/monitor OOP window closed with Shift+Right does NOT move stat 0.
#[test]
fn window_origin_resume_and_scroll_blip_match_dos() {
    // 1. Object window Shift+Right does NOT move the player.
    {
        let mut board = test_board("ObjWin");
        board.tiles[0][0] = Tile::default();
        board.stats[0].x = 5;
        board.stats[0].y = 5;
        board.tiles[4][4] = Tile {
            element: E_PLAYER,
            color: 0x1F,
        };
        let mut obj = test_stat(10, 5);
        obj.data = b"@Talk\rLine 1\rLine 2\r#end\r".to_vec();
        board.stats.push(obj);
        board.tiles[4][9] = Tile {
            element: E_OBJECT,
            color: 0x0F,
        };
        let mut engine = Engine::from_board(board, test_info());
        let mut flow = GameFlow::new(None, "ObjWin", 0);
        let mut menu = TitleMenu::new(None, "ObjWin", 0);
        let mut screen = Screen::Play;
        let mut ui = PlayUi::new();
        let mut last_direction = None;

        engine.tick().expect("object opens window");
        assert!(engine.text_window().is_some());
        handle_text_window_key(
            KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT),
            &mut engine,
            &flow,
            &menu,
            screen,
            &mut ui,
        );
        resume_after_text_window(
            &mut engine,
            &mut flow,
            &mut menu,
            &mut screen,
            &mut last_direction,
            &mut ui,
        )
        .expect("resume");
        assert_eq!(
            engine.player_position(),
            (5, 5),
            "Shift+Right on an object window must NOT move the player (R13-H1)"
        );
    }

    // 2. Stat-0 scroll closed with Shift+Right onto a GEM does NOT re-run
    // `TouchProc` (gem stays uncollected) AND plays the 110 Hz blip.
    {
        let mut board = test_board("ScrollNoRetouch");
        board.tiles[0][0] = Tile::default();
        board.stats[0].x = 5;
        board.stats[0].y = 5;
        board.tiles[4][4] = Tile {
            element: E_PLAYER,
            color: 0x1F,
        };
        let mut scroll = test_stat(5, 4);
        scroll.data = b"Line1\rLine2\r".to_vec();
        board.stats.push(scroll);
        board.tiles[3][4] = Tile {
            element: E_SCROLL,
            color: 0x0F,
        };
        // Non-walkable gem to the right of the player at `(6, 5)` -> `[4][5]`.
        board.tiles[4][5] = Tile {
            element: E_GEM,
            color: 0x0B,
        };
        let mut engine = Engine::from_board(board, test_info());
        let mut flow = GameFlow::new(None, "ScrollNoRetouch", 0);
        let mut menu = TitleMenu::new(None, "ScrollNoRetouch", 0);
        let mut screen = Screen::Play;
        let mut ui = PlayUi::new();
        let (audio, audio_state) = recording_audio();
        ui.audio = audio;
        ui.audio_opened = true;
        let mut last_direction = None;

        handle_play_key(
            key(KeyCode::Up),
            &mut engine,
            &mut flow,
            &mut menu,
            &mut screen,
            &mut ui,
            &mut last_direction,
        );
        assert!(engine.text_window().is_some());
        // Simulate the 165 ms scroll-touch cue finishing while the window is
        // open so `not SoundIsPlaying` holds when the player closes it.
        ui.clear();
        handle_text_window_key(
            KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT),
            &mut engine,
            &flow,
            &menu,
            screen,
            &mut ui,
        );
        resume_after_text_window(
            &mut engine,
            &mut flow,
            &mut menu,
            &mut screen,
            &mut last_direction,
            &mut ui,
        )
        .expect("resume");
        assert_eq!(engine.player_position(), (5, 5));
        assert_eq!(
            engine.info().gems,
            0,
            "post-scroll Shift+Right must check Walkable only without TouchProc (R13-H1)"
        );
        assert_eq!(
            audio_state.lock().expect("audio").blips,
            1,
            "Shift-accept scroll must play the 110 Hz movement blip (S10-8)"
        );
    }

    // 3. Stat-0 scroll closed with Shift+Up steps onto the vacated scroll cell
    //    `(5, 4)` and plays the 110 Hz blip.
    {
        let mut board = test_board("ScrollShiftUp");
        board.tiles[0][0] = Tile::default();
        board.stats[0].x = 5;
        board.stats[0].y = 5;
        board.tiles[4][4] = Tile {
            element: E_PLAYER,
            color: 0x1F,
        };
        let mut scroll = test_stat(5, 4);
        scroll.data = b"Line1\rLine2\r".to_vec();
        board.stats.push(scroll);
        board.tiles[3][4] = Tile {
            element: E_SCROLL,
            color: 0x0F,
        };
        let mut engine = Engine::from_board(board, test_info());
        let mut flow = GameFlow::new(None, "ScrollShiftUp", 0);
        let mut menu = TitleMenu::new(None, "ScrollShiftUp", 0);
        let mut screen = Screen::Play;
        let mut ui = PlayUi::new();
        let (audio, audio_state) = recording_audio();
        ui.audio = audio;
        ui.audio_opened = true;
        let mut last_direction = None;

        handle_play_key(
            key(KeyCode::Up),
            &mut engine,
            &mut flow,
            &mut menu,
            &mut screen,
            &mut ui,
            &mut last_direction,
        );
        ui.clear();
        handle_text_window_key(
            KeyEvent::new(KeyCode::Up, KeyModifiers::SHIFT),
            &mut engine,
            &flow,
            &menu,
            screen,
            &mut ui,
        );
        resume_after_text_window(
            &mut engine,
            &mut flow,
            &mut menu,
            &mut screen,
            &mut last_direction,
            &mut ui,
        )
        .expect("resume");
        assert_eq!(engine.player_position(), (5, 4));
        assert_eq!(audio_state.lock().expect("audio").blips, 1);
    }

    // 4. Paused scroll touch closed with Shift+Up moves stat 0 and unpauses
    // without running `Sound(110)` (`SRC/GAME.PAS:1539-1567`).
    {
        let mut board = test_board("PausedScroll");
        board.tiles[0][0] = Tile::default();
        board.stats[0].x = 5;
        board.stats[0].y = 5;
        board.tiles[4][4] = Tile {
            element: E_PLAYER,
            color: 0x1F,
        };
        let mut scroll = test_stat(5, 4);
        scroll.data = b"Line1\rLine2\r".to_vec();
        board.stats.push(scroll);
        board.tiles[3][4] = Tile {
            element: E_SCROLL,
            color: 0x0F,
        };
        let mut engine = Engine::from_board(board, test_info());
        let mut flow = GameFlow::new(None, "PausedScroll", 0);
        let mut menu = TitleMenu::new(None, "PausedScroll", 0);
        let mut screen = Screen::Play;
        let mut ui = PlayUi::new();
        let mut last_direction = None;
        flow.begin_paused();
        engine.begin_paused();

        handle_play_key(
            key(KeyCode::Up),
            &mut engine,
            &mut flow,
            &mut menu,
            &mut screen,
            &mut ui,
            &mut last_direction,
        );
        assert!(engine.text_window().is_some());
        assert_eq!(flow.mode(), Mode::Paused);
        handle_text_window_key(
            KeyEvent::new(KeyCode::Up, KeyModifiers::SHIFT),
            &mut engine,
            &flow,
            &menu,
            screen,
            &mut ui,
        );
        resume_after_text_window(
            &mut engine,
            &mut flow,
            &mut menu,
            &mut screen,
            &mut last_direction,
            &mut ui,
        )
        .expect("resume");
        assert_eq!(engine.player_position(), (5, 4));
        assert_eq!(flow.mode(), Mode::Playing);
        assert!(!engine.is_paused());
    }

    // 5. Title/monitor OOP window closed with Shift+Right does NOT move stat 0.
    {
        let mut board = test_board("MonWin");
        let mut obj = test_stat(10, 5);
        obj.data = b"@Title\rLine 1\rLine 2\r#end\r".to_vec();
        board.stats.push(obj);
        board.tiles[4][9] = Tile {
            element: E_OBJECT,
            color: 0x0F,
        };
        let mut engine = Engine::from_board(board, test_info());
        engine.enter_monitor();
        let mut flow = GameFlow::new(None, "MonWin", 0);
        let mut menu = TitleMenu::new(None, "MonWin", 0);
        let mut screen = Screen::Menu;
        let mut ui = PlayUi::new();
        let mut last_direction = None;

        engine.tick_monitor().expect("monitor opens window");
        assert!(engine.text_window().is_some());
        handle_text_window_key(
            KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT),
            &mut engine,
            &flow,
            &menu,
            screen,
            &mut ui,
        );
        resume_after_text_window(
            &mut engine,
            &mut flow,
            &mut menu,
            &mut screen,
            &mut last_direction,
            &mut ui,
        )
        .expect("resume");
        assert_eq!(
            engine.player_position(),
            (1, 1),
            "Shift+Right on a monitor window must NOT move stat 0 (R13-H1)"
        );
    }
}

// Reference: `B` sound toggle timing (`SRC/ELEMENTS.PAS:1441-1446`):
// 1. Pressing `B` OFF -> ON updates `ui.audio.enabled` immediately so same-tick
//    cues survive.
// 2. A player clone pressing `B` clears `state.sounds` inline so earlier cues
//    in the same cycle are dropped.
// 3. `resume_after_text_window` enforces mute in play and drains monitor cues.
#[test]
fn sound_toggle_timing_clone_clear_and_resumed_window_mute_match_dos() {
    // 1. `B` OFF -> ON updates `ui.audio.enabled` immediately.
    {
        let mut engine = Engine::from_board(test_board("Toggle"), test_info());
        let mut flow = GameFlow::new(None, "Toggle", 0);
        let mut menu = TitleMenu::new(None, "Toggle", 0);
        let mut screen = Screen::Play;
        let mut ui = PlayUi::new();
        let mut last_direction = None;
        flow.set_sound_enabled(false);
        engine.set_sound_enabled(false);
        ui.audio.set_enabled(false);

        handle_play_key(
            key(KeyCode::Char('b')),
            &mut engine,
            &mut flow,
            &mut menu,
            &mut screen,
            &mut ui,
            &mut last_direction,
        );
        assert!(flow.sound_enabled());
        assert!(
            ui.audio.enabled,
            "B OFF->ON must enable ui.audio immediately (S10-5)"
        );
    }

    // 2. Player clone `B` clears `state.sounds` inline.
    {
        let mut board = test_board("CloneB");
        board.stats[0].cycle = 0; // stat 0 skipped so clone sees `B`
        // Stat 1 object queues `#play c`, stat 2 player clone handles `B`.
        let mut obj = test_stat(10, 5);
        obj.data = b"@Beep\r#play c\r#end\r".to_vec();
        board.stats.push(obj);
        board.tiles[4][9] = Tile {
            element: E_OBJECT,
            color: 0x0F,
        };
        let clone = test_stat(12, 5);
        board.stats.push(clone);
        board.tiles[4][11] = Tile {
            element: E_PLAYER,
            color: 0x1F,
        };
        let mut engine = Engine::from_board(board, test_info());
        engine.set_tick_input(TickInput {
            key: Some(b'B'),
            ..TickInput::default()
        });
        engine.tick().expect("tick");
        assert!(
            engine.state().sounds.is_empty(),
            "clone B must clear earlier same-cycle cues inline (S10-5)"
        );
    }

    // 3. `resume_after_text_window` clears audio when muted.
    {
        let mut board = test_board("MuteResume");
        let mut obj1 = test_stat(5, 5);
        obj1.data = b"@Win\rLine 1\rLine 2\r#end\r".to_vec();
        board.stats.push(obj1);
        board.tiles[4][4] = Tile {
            element: E_OBJECT,
            color: 0x0F,
        };
        let mut obj2 = test_stat(7, 5);
        obj2.data = b"@Beep\r#play c\r#end\r".to_vec();
        board.stats.push(obj2);
        board.tiles[4][6] = Tile {
            element: E_OBJECT,
            color: 0x0F,
        };
        let mut engine = Engine::from_board(board, test_info());
        let mut flow = GameFlow::new(None, "MuteResume", 0);
        let mut menu = TitleMenu::new(None, "MuteResume", 0);
        let mut screen = Screen::Play;
        let mut ui = PlayUi::new();
        let mut last_direction = None;
        flow.set_sound_enabled(false);
        ui.audio.set_enabled(false);

        engine.tick().expect("open window");
        assert!(engine.text_window().is_some());
        engine.close_text_window();
        resume_after_text_window(
            &mut engine,
            &mut flow,
            &mut menu,
            &mut screen,
            &mut last_direction,
            &mut ui,
        )
        .expect("resume");
        assert!(
            !ui.sound.is_playing(),
            "resumed window while muted must not leave sound playing (S10-5)"
        );
    }
}

// step behind the window. Reference: `ElementObjectTick` applies the
// step after `OopExecute` returns (`SRC/ELEMENTS.PAS:940-945`), so the window's
// `TextWindowDrawOpen` snapshot shows the object before it moves
// (`SRC/TXTWIND.PAS:108-127`, save at `114`). The port applies the step inside
// `run_object_tick` before the TUI snapshots the board
// (`src/engine/mod.rs:6042`, `src/tui/mod.rs:523`), so the moved object is
// already visible behind the window.
#[test]
fn an_object_step_is_not_visible_behind_the_open_window() {
    let mut board = test_board("WindowStep");
    let mut object = test_stat(5, 5);
    object.data = b"@Talker\rHi\rThere\r#walk e\r#end\r".to_vec();
    board.stats.push(object);
    board.tiles[4][4] = Tile {
        element: E_OBJECT,
        color: 0x0F,
    };

    let mut engine = Engine::from_board(board, test_info());
    let mut ui = PlayUi::new();
    let menu = TitleMenu::new(None, "WindowStep", 0);
    ui.rebuild_screen(&mut engine, Screen::Play, &menu, true);

    engine.tick().expect("tick");
    assert!(engine.text_window().is_some());
    ui.drain(&mut engine);
    ui.sync_text_window(&engine);

    assert_eq!(
        ui.screen.cell(4, 4).expect("object cell").glyph,
        element_def(E_OBJECT).character,
        "the snapshot must show the object before its post-window step"
    );
}

// Reference: a `.SAV` on the command line enters paused, like every `R`
// restore (`SRC/GAME.PAS:1678-1682`, ADR 0064).
#[test]
fn direct_saved_game_launch_starts_paused_in_dos() {
    assert!(direct_play_starts_paused(Some(Path::new("RUN1.SAV"))));
    assert!(!direct_play_starts_paused(Some(Path::new("DEMO.ZZT"))));
    assert!(!direct_play_starts_paused(None));
}

// C4/: `SavedGameFileName` is a process global (`SRC/ZZT.PAS:168`), so
// starting or restoring another game keeps the remembered save name.
#[test]
fn start_play_carries_the_saved_game_name() {
    let mut engine = Engine::from_board(test_board("Config"), test_info());
    let mut flow = GameFlow::new(None, "Config", 0);
    flow.set_saved_game_name("RUN1");
    let menu = TitleMenu::new(None, "Config", 0);
    let mut screen = Screen::Menu;

    start_play(&mut engine, &mut flow, &menu, &mut screen, None);

    assert_eq!(flow.saved_game_name(), "RUN1");
}

// -----------------------------------------------------------------------------
// Live-vs-ScreenBuffer invariant monkey-tester (ADR 0061, ADR 0062)
// -----------------------------------------------------------------------------

fn is_allowed_animation_frame_diff(
    element: u8,
    actual: crate::engine::CellAppearance,
    expected: crate::engine::CellAppearance,
) -> bool {
    const STAR_GLYPHS: [u8; 4] = [179, 47, 196, 92];
    const LINE_GLYPHS: [u8; 16] = [
        249, 208, 210, 186, 181, 188, 187, 185, 198, 200, 201, 204, 205, 202, 203, 206,
    ];
    const TRANSPORTER_GLYPHS: [u8; 11] = [
        b'^', b'~', b'-', b'v', b'_', b'<', b'(', b'>', b')', 179, 196,
    ];
    match element {
        crate::engine::E_STAR => STAR_GLYPHS.contains(&actual.glyph),
        crate::engine::E_LINE => {
            // `OopPlaceTile`/`BoardDamageTile` only redraw the modified cell,
            // not adjacent `E_LINE` neighbors (`SRC/OOP.PAS:438`), so a line
            // wall keeps its pre-change connector glyph until redrawn.
            actual.attribute == expected.attribute && LINE_GLYPHS.contains(&actual.glyph)
        }
        crate::engine::E_CONVEYOR_CW | crate::engine::E_CONVEYOR_CCW => {
            actual.attribute == expected.attribute && STAR_GLYPHS.contains(&actual.glyph)
        }
        crate::engine::E_TRANSPORTER => {
            actual.attribute == expected.attribute && TRANSPORTER_GLYPHS.contains(&actual.glyph)
        }
        crate::engine::E_SPINNING_GUN => {
            actual.attribute == expected.attribute && matches!(actual.glyph, 24..=27)
        }
        // `ElementCentipedeHeadTick` reversal (`SRC/ELEMENTS.PAS:245, 254`) and
        // `ElementCentipedeSegmentTick` promotion (`:312`) mutate `Element`
        // between head/segment without calling `BoardDrawTile` until the next
        // `MoveStat`.
        crate::engine::E_CENTIPEDE_HEAD | crate::engine::E_CENTIPEDE_SEGMENT => {
            actual.attribute == expected.attribute && matches!(actual.glyph, 233 | b'O')
        }
        _ => false,
    }
}

/// Checks every cell in the 60x25 board region of `ui.screen` against the live
/// `board_cell(&engine.state, x, y)`, allowing only the narrow documented DOS
/// divergences (`DIV-152` undrawn `$7F` damage flash, `DIV-174` dark clone
/// torch residue, `DIV-215` cols 55..58 text-window overflow, row-25 active
/// message banner, paused passage landing tile, and non-ticking animation
/// frames for star/conveyor/transporter).
fn assert_screen_buffer_matches_live_board(
    engine: &Engine,
    flow: &GameFlow,
    ui: &PlayUi,
    had_text_overflow: bool,
    bleed_cells: &std::collections::BTreeSet<(i16, i16)>,
    bleed_border: bool,
    context: &str,
) {
    let board = engine.board();
    let has_message_banner =
        !board.info.message.is_empty() || board.stats.iter().any(|s| s.x == 0 && s.y == 0);
    let has_player_clone = board
        .stats
        .iter()
        .skip(1)
        .any(|s| engine.tile(s.x as i16, s.y as i16).map(|t| t.element) == Some(E_PLAYER));
    let stat0_pos = engine.player_position();
    let stat0_cycle = board.stats.first().map_or(1, |s| s.cycle);
    let energized = engine.info().energizer_ticks > 0;
    let paused = flow.mode() == Mode::Paused;

    for y in 1..=BOARD_HEIGHT as i16 {
        if y == BOARD_HEIGHT as i16 && has_message_banner {
            // `ElementMessageTimerTick` writes directly onto screen row 24.
            continue;
        }
        for x in 1..=BOARD_WIDTH as i16 {
            let actual = ui.screen.cell((x - 1) as u16, (y - 1) as u16).unwrap();
            let expected = crate::engine::board_cell(engine.state(), x, y).unwrap();
            if actual == expected {
                continue;
            }
            let tile = engine.tile(x, y).unwrap();

            // `DIV-152`: `DamageStat(0)` writes `$7F` without `BoardDrawTile`.
            if tile.element == E_PLAYER && tile.color == 0x7F {
                continue;
            }
            // Stat-0 player glyph/color toggles on player tick (not on non-tick
            // cycles when `cycle != 1` or while energized).
            if tile.element == E_PLAYER && (energized || stat0_cycle != 1 || has_player_clone) {
                continue;
            }
            // `BoardPassageTeleport` leaves the passage tile drawn at stat 0
            // until unpause (`SRC/GAME.PAS:1341-1346`).
            if paused && (x, y) == stat0_pos && tile.element == E_PASSAGE {
                continue;
            }
            // `DIV-174`: clone torch expiry in dark rooms leaves residue outside
            // the clone's rectangle.
            if board.info.is_dark && has_player_clone {
                continue;
            }
            // `DIV-215`: long text-window lines can leave close residue in cols
            // 55..=58, rows 3..=21 (0-based).
            if had_text_overflow && (55..=58).contains(&(x - 1)) && (3..=21).contains(&(y - 1)) {
                continue;
            }
            // `ElementBoardEdgeTouch` (`SRC/ELEMENTS.PAS:1238-1256`) calls
            // `TouchProc` on the neighbor board's entry cell before reverting
            // without a board redraw, so a blocked neighbor touch (e.g.
            // `ElementInvisibleTouch`) legitimately bleeds onto `(entryX, entryY)`.
            if bleed_cells.contains(&(x, y))
                || (bleed_border
                    && (x == 1 || x == BOARD_WIDTH as i16 || y == 1 || y == BOARD_HEIGHT as i16))
            {
                continue;
            }
            // Animation-frame-only lag on non-tick cycles.
            if is_allowed_animation_frame_diff(tile.element, actual, expected) {
                continue;
            }
            // Unlit dark-room star color advance or darkness mismatch is still
            // caught unless explicitly allowed above.
            panic!(
                "ScreenBuffer desync [{context}] at ({x},{y}) board={} ('{}') tile=(el={},col=0x{:02X}): \
                 screen=(glyph={},attr=0x{:02X}) != live=(glyph={},attr=0x{:02X})",
                engine.info().current_board,
                String::from_utf8_lossy(board.name.as_bytes()),
                tile.element,
                tile.color,
                actual.glyph,
                actual.attribute,
                expected.glyph,
                expected.attribute,
            );
        }
    }
}

fn monkey_play_world_boards(world: &World, world_label: &str, ticks_per_board: usize) {
    let dirs: [(KeyCode, i16, i16); 4] = [
        (KeyCode::Up, 0, -1),
        (KeyCode::Down, 0, 1),
        (KeyCode::Left, -1, 0),
        (KeyCode::Right, 1, 0),
    ];
    let mut prng: u32 = 0x5A5A_1991;
    let mut next_u32 = || -> u32 {
        prng = prng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        prng
    };

    let start_board = if world.boards.len() > 1 { 1 } else { 0 };
    for board_idx in start_board..world.boards.len() {
        if world.board_error(board_idx).is_some() {
            continue;
        }
        let Ok(mut engine) = Engine::new_without_initial_hint(world) else {
            continue;
        };
        engine.seed_rng(0x1234_5678 ^ (board_idx as u32));
        if engine.select_board(board_idx as i16).is_err() {
            continue;
        }
        engine.begin_play();
        let mut flow = GameFlow::new(None, world_label, 0);
        let mut menu = TitleMenu::new(None, world_label, 0);
        let mut screen = Screen::Play;
        let mut last_direction = None;
        let mut ui = PlayUi::new();
        ui.rebuild_screen(&mut engine, Screen::Play, &menu, true);

        let mut prev_board = engine.info().current_board;
        let mut had_text_overflow = false;
        let mut bleed_cells: std::collections::BTreeSet<(i16, i16)> =
            std::collections::BTreeSet::new();
        let mut bleed_border = false;

        for step in 0..ticks_per_board {
            if screen != Screen::Play {
                break;
            }
            sync_play_state(&mut engine, &mut flow, &mut ui);
            ui.sync_text_window(&engine);

            // Handle any open OOP/scroll text window (and chained windows).
            let mut close_guard = 0;
            while engine.text_window().is_some() && close_guard < 16 {
                close_guard += 1;
                if let Some(window) = engine.text_window()
                    && window.lines.iter().any(|l| l.len() > 42)
                {
                    had_text_overflow = true;
                }
                let close_key = match (step + close_guard) % 6 {
                    0 => KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
                    1 => KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
                    2 => KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
                    3 => KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT),
                    4 => KeyEvent::new(KeyCode::Up, KeyModifiers::SHIFT),
                    _ => KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
                };
                handle_text_window_key(close_key, &mut engine, &flow, &menu, screen, &mut ui);
                resume_after_text_window(
                    &mut engine,
                    &mut flow,
                    &mut menu,
                    &mut screen,
                    &mut last_direction,
                    &mut ui,
                )
                .expect("resume after text window");
                ui.sync_text_window(&engine);
                if engine.info().current_board != prev_board {
                    prev_board = engine.info().current_board;
                    had_text_overflow = false;
                    bleed_cells.clear();
                    bleed_border = false;
                    ui.rebuild_board_only(&mut engine, flow.sound_enabled());
                }
            }
            if engine.text_window().is_some() || screen != Screen::Play {
                continue;
            }

            // Pick a purposeful key: prefer bumping adjacent objects/scrolls/items
            // to trigger multi-line `#die`/`#become`/scroll/item paths, mixed with
            // shooting, torches, pause, mute, and random movement.
            let (px, py) = engine.player_position();
            let interesting_dir = dirs.iter().find(|&&(_, dx, dy)| {
                matches!(
                    engine.tile(px + dx, py + dy).map(|t| t.element),
                    Some(
                        E_OBJECT
                            | E_SCROLL
                            | E_GEM
                            | crate::engine::E_AMMO
                            | crate::engine::E_TORCH
                            | crate::engine::E_KEY
                            | crate::engine::E_DOOR
                            | crate::engine::E_BOMB
                            | crate::engine::E_ENERGIZER
                            | E_PASSAGE
                    )
                )
            });

            let roll = next_u32() % 24;
            let chosen = if flow.mode() == Mode::Paused {
                let (code, _, _) = dirs[(next_u32() as usize) % 4];
                Some(KeyEvent::new(code, KeyModifiers::NONE))
            } else if let Some(&(code, _, _)) = interesting_dir
                && roll < 10
            {
                Some(KeyEvent::new(code, KeyModifiers::NONE))
            } else if roll == 10 {
                let (code, _, _) = dirs[(next_u32() as usize) % 4];
                Some(KeyEvent::new(code, KeyModifiers::SHIFT))
            } else if roll == 11 {
                Some(KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE))
            } else if roll == 12 {
                Some(KeyEvent::new(KeyCode::Char('t'), KeyModifiers::NONE))
            } else if roll == 13 {
                Some(KeyEvent::new(KeyCode::Char('b'), KeyModifiers::NONE))
            } else if roll == 14 {
                Some(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE))
            } else if roll == 15 {
                Some(KeyEvent::new(KeyCode::Char('?'), KeyModifiers::NONE))
            } else {
                let (code, _, _) = dirs[(next_u32() as usize) % 4];
                Some(KeyEvent::new(code, KeyModifiers::NONE))
            };

            // Track potential board-edge-peek bleed if the player bumps an outer
            // border (or interior `E_BOARD_EDGE`) and the neighbor reverts.
            if let Some(k) = chosen
                && k.modifiers.is_empty()
                && let Some(&(_, dx, dy)) = dirs.iter().find(|&&(c, _, _)| c == k.code)
            {
                let nx = px + dx;
                let ny = py + dy;
                let hits_edge = nx < 1
                    || nx > BOARD_WIDTH as i16
                    || ny < 1
                    || ny > BOARD_HEIGHT as i16
                    || engine.tile(nx, ny).map(|t| t.element) == Some(crate::engine::E_BOARD_EDGE);
                if hits_edge {
                    let ex = if dx == -1 {
                        BOARD_WIDTH as i16
                    } else if dx == 1 {
                        1
                    } else {
                        px
                    };
                    let ey = if dy == -1 {
                        BOARD_HEIGHT as i16
                    } else if dy == 1 {
                        1
                    } else {
                        py
                    };
                    bleed_cells.insert((ex, ey));
                    // Push on a blocked neighbor entry can also draw the pushed cell.
                    bleed_cells.insert((ex + dx, ey + dy));
                    // Repeated `DisplayMessage` on a blocked neighbor runs
                    // `BoardDrawBorder` on that neighbor before reverting.
                    bleed_border = true;
                }
            }

            if flow.mode() == Mode::Paused {
                if let Some(k) = chosen {
                    handle_play_key(
                        k,
                        &mut engine,
                        &mut flow,
                        &mut menu,
                        &mut screen,
                        &mut ui,
                        &mut last_direction,
                    );
                }
            } else if flow.tick_allowed() {
                let mut ctx = PlayContext {
                    engine: &mut engine,
                    flow: &mut flow,
                    menu: &mut menu,
                    screen: &mut screen,
                    ui: &mut ui,
                };
                step_play_cycle_with_key(chosen, 10, &mut ctx, &mut last_direction)
                    .expect("monkey play cycle");
            } else if flow.mode() == Mode::DebugPrompt {
                // Submit a rotating cheat through the live `?` prompt modal.
                let cheat = match step % 6 {
                    0 => "AMMO",
                    1 => "TORCHES",
                    2 => "DARK",
                    3 => "-DARK",
                    4 => "ZAP",
                    _ => "HEALTH",
                };
                for ch in cheat.chars() {
                    handle_play_key(
                        KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE),
                        &mut engine,
                        &mut flow,
                        &mut menu,
                        &mut screen,
                        &mut ui,
                        &mut last_direction,
                    );
                }
                handle_play_key(
                    KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
                    &mut engine,
                    &mut flow,
                    &mut menu,
                    &mut screen,
                    &mut ui,
                    &mut last_direction,
                );
                finish_modal_if_closed(
                    &mut engine,
                    &mut flow,
                    &mut menu,
                    &mut screen,
                    &mut ui,
                    &mut last_direction,
                    0,
                )
                .expect("finish debug modal");
            } else {
                // Close any other modal (help, save, etc.) with Esc.
                handle_play_key(
                    KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
                    &mut engine,
                    &mut flow,
                    &mut menu,
                    &mut screen,
                    &mut ui,
                    &mut last_direction,
                );
                finish_modal_if_closed(
                    &mut engine,
                    &mut flow,
                    &mut menu,
                    &mut screen,
                    &mut ui,
                    &mut last_direction,
                    0,
                )
                .expect("finish modal");
            }

            if engine.info().current_board != prev_board {
                prev_board = engine.info().current_board;
                had_text_overflow = false;
                bleed_cells.clear();
                bleed_border = false;
                ui.rebuild_board_only(&mut engine, flow.sound_enabled());
            }
            ui.sync_text_window(&engine);

            if screen == Screen::Play && engine.text_window().is_none() {
                assert_screen_buffer_matches_live_board(
                    &engine,
                    &flow,
                    &ui,
                    had_text_overflow,
                    &bleed_cells,
                    bleed_border,
                    &format!("{world_label} start_board={board_idx} step={step}"),
                );
            }
        }
    }
}

// Reference: `ScreenBuffer` (`ADR 0061`/`ADR 0062`) must stay in sync with
// `BoardDrawTile` across live `PlayUi` cycles, text-window closes, scrolls,
// combat, and board transitions (`SRC/GAME.PAS:366-399`, `SRC/OOP.PAS:844-860`).
#[test]
fn live_vs_buffer_monkey_play_committed_fixtures() {
    let fixtures_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for name in [
        "DEMO.ZZT",
        "ARENA.ZZT",
        "DUP.ZZT",
        "TIMER.ZZT",
        "TEXTID.ZZT",
        "ENTRY.ZZT",
    ] {
        let path = fixtures_dir.join(name);
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {name}: {e}"));
        let world = parse_world(&bytes).unwrap_or_else(|e| panic!("parse {name}: {e}"));
        monkey_play_world_boards(&world, name, 40);
    }
}

#[test]
#[ignore = "local-only: sweeps untracked *.ZZT worlds in the workspace root"]
fn live_vs_buffer_monkey_play_local_root_worlds() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut paths: Vec<PathBuf> = std::fs::read_dir(root)
        .expect("read repo root")
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("zzt"))
        })
        .collect();
    paths.sort();
    assert!(!paths.is_empty(), "no local *.ZZT worlds in workspace root");
    for path in paths {
        let label = path.file_name().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {label}: {e}"));
        let world = parse_world(&bytes).unwrap_or_else(|e| panic!("parse {label}: {e}"));
        // Verify binary `.ZZT`/`.SAV` and JSON round-trips on every local world.
        let reserialized =
            serialize_world(&world).unwrap_or_else(|e| panic!("serialize {label}: {e}"));
        let reparsed =
            parse_world(&reserialized).unwrap_or_else(|e| panic!("reparse {label}: {e}"));
        assert_eq!(
            reparsed.boards.len(),
            world.boards.len(),
            "{label} board count"
        );
        let json = crate::world::json::world_to_json(&world)
            .unwrap_or_else(|e| panic!("world_to_json {label}: {e}"));
        let from_json = crate::world::json::world_from_json(&json)
            .unwrap_or_else(|e| panic!("world_from_json {label}: {e}"));
        assert_eq!(
            from_json.boards.len(),
            world.boards.len(),
            "{label} json board count"
        );

        println!("sweeping {label} ({} boards)...", world.boards.len());
        monkey_play_world_boards(&world, &label, 60);
    }
}
