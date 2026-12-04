//! Title/monitor menu integration tests.
//!
//! Reference: `GameTitleLoop` (`SRC/GAME.PAS:1610-1686`) and `GameWorldLoad`
//! (`GAME.PAS:829-871`).

use std::fs;
use std::path::{Path, PathBuf};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use zzt_port::engine::{E_MONITOR, E_PLAYER, Engine};
use zzt_port::tui::menu::{DEFAULT_SPEED, MenuAction, MenuMode, TitleMenu};
use zzt_port::world::parse_world;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/DEMO.ZZT")
}

fn temp_dir(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("zzt-port-title-menu-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

/// Builds a synthetic `ZZT.DAT` with one entry, matching the reference
/// `TResourceDataHeader` layout (`TXTWIND.PAS:46-50`): an `i16` count, 24
/// Pascal `string[50]` names, and 24 little-endian `i32` offsets.
fn write_zztdat(dir: &Path, name: &str, lines: &[&[u8]]) {
    const HEADER_SIZE: usize = 2 + 24 * 51 + 24 * 4;
    let mut data = vec![0u8; HEADER_SIZE];
    data[0..2].copy_from_slice(&1i16.to_le_bytes());
    data[2] = name.len() as u8;
    data[3..3 + name.len()].copy_from_slice(name.as_bytes());
    let offset_start = 2 + 24 * 51;
    data[offset_start..offset_start + 4].copy_from_slice(&(HEADER_SIZE as u32).to_le_bytes());

    let mut entry = Vec::new();
    for line in lines {
        entry.push(line.len() as u8);
        entry.extend_from_slice(line);
    }
    entry.push(1);
    entry.push(b'@');
    data.extend_from_slice(&entry);
    fs::write(dir.join("ZZT.DAT"), data).expect("write ZZT.DAT");
}

// Reference: `GameAboutScreen` displays `ABOUT.HLP` through
// `TextWindowDisplayFile` (`GAME.PAS:1411-1414`), which reads `ZZT.DAT` before a
// plain file (`TXTWIND.PAS:619-632`, `518-598`).
#[test]
fn about_window_reads_about_help_from_zzt_dat() {
    let dir = temp_dir("about-dat");
    fs::copy(fixture(), dir.join("DEMO.ZZT")).expect("copy fixture");
    fs::write(dir.join("ABOUT.HLP"), b"plain\r\n").expect("write plain ABOUT");
    write_zztdat(&dir, "ABOUT.HLP", &[b"$About ZZT", b"From the container"]);

    let menu = TitleMenu::new(Some(&dir.join("DEMO.ZZT")), "DEMO", 0);
    assert_eq!(
        menu.about_lines(),
        vec![
            "About ZZT".to_string(),
            "From the container".to_string(),
            String::new()
        ]
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pickers_list_worlds_and_saved_games_beside_the_world() {
    let dir = temp_dir("pickers");
    fs::copy(fixture(), dir.join("DEMO.ZZT")).expect("copy fixture");
    fs::write(dir.join("RUN1.SAV"), b"placeholder").expect("write saved game");
    fs::write(dir.join("README.TXT"), b"placeholder").expect("write text file");

    let world = dir.join("DEMO.ZZT");
    let mut menu = TitleMenu::new(Some(&world), "DEMO", 0);

    // `W` opens the `.ZZT` picker (`GAME.PAS:1629-1634`).
    menu.handle_key(key(KeyCode::Char('w')));
    assert_eq!(menu.mode(), MenuMode::WorldPicker);
    assert_eq!(menu.entries().len(), 1);
    assert_eq!(menu.entries()[0].path, world);
    assert_eq!(
        menu.entries()[0].label,
        "DEMO       Demo of the ZZT World Editor"
    );
    assert_eq!(menu.picker_all_lines().last().unwrap(), "Exit");

    // `R` opens the `.SAV` picker (`GAME.PAS:1659-1665`).
    menu.handle_key(key(KeyCode::Esc));
    menu.handle_key(key(KeyCode::Char('r')));
    assert_eq!(menu.mode(), MenuMode::SavedGamePicker);
    assert_eq!(menu.entries().len(), 1);
    assert_eq!(menu.entries()[0].path, dir.join("RUN1.SAV"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn play_and_restore_actions_resolve_the_expected_paths() {
    let dir = temp_dir("actions");
    fs::copy(fixture(), dir.join("DEMO.ZZT")).expect("copy fixture");
    fs::write(dir.join("RUN1.SAV"), b"placeholder").expect("write saved game");

    let mut menu = TitleMenu::new(Some(&dir.join("DEMO.ZZT")), "DEMO", 0);
    assert_eq!(
        menu.handle_key(key(KeyCode::Char('p'))),
        MenuAction::PlayCurrent
    );
    assert_eq!(
        menu.handle_key(key(KeyCode::Char('e'))),
        MenuAction::OpenEditor(Some(dir.join("DEMO.ZZT")))
    );

    // A saved game's `P` reloads `<World.Info.Name>.ZZT` (`GAME.PAS:1636-1645`).
    let saved = dir.join("RUN1.SAV");
    menu.set_world(Some(&saved), "DEMO", 4);
    assert_eq!(menu.return_board(), 4);
    // `E` reaches `EditorLoop`, whose live `IsSave` gate opens a blank world
    // (`SRC/EDITOR.PAS:621-624`); the menu does not refuse the saved game.
    assert!(menu.can_edit());
    assert_eq!(
        menu.handle_key(key(KeyCode::Char('P'))),
        MenuAction::PlayCurrent
    );
    assert_eq!(
        menu.handle_key(key(KeyCode::Char('E'))),
        MenuAction::OpenEditor(Some(saved.clone()))
    );
    assert_eq!(menu.notice(), None);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn monitor_mode_round_trips_on_the_demo_fixture() {
    let data = fs::read(fixture()).expect("read fixture");
    let world = parse_world(&data).expect("parse fixture");
    let mut engine = Engine::new(&world).expect("build engine");
    let return_board = engine.info().current_board;

    assert!(engine.enter_monitor());
    assert!(engine.is_monitor_mode());
    assert_eq!(engine.info().current_board, 0);
    let (x, y) = engine.player_position();
    assert_eq!(engine.tile(x, y).expect("tile").element, E_MONITOR);

    // The monitor glyph is display-only; a snapshot keeps the player tile.
    let snapshot = engine.snapshot();
    let row = (y - 1) as usize;
    let column = (x - 1) as usize;
    assert_eq!(snapshot.boards[0].tiles[row][column].element, E_PLAYER);
    assert!(snapshot.info.is_save);

    assert!(engine.leave_monitor(return_board));
    assert!(!engine.is_monitor_mode());
    assert_eq!(engine.info().current_board, return_board);
    let (x, y) = engine.player_position();
    assert_eq!(engine.tile(x, y).expect("tile").element, E_PLAYER);
}

#[test]
fn speed_slider_uses_the_reference_default_and_tick_mapping() {
    let menu = TitleMenu::new(None, "Untitled", 0);
    assert_eq!(menu.speed(), DEFAULT_SPEED);
    // `TickTimeDuration := TickSpeed * 2` hundredths (`GAME.PAS:1511`); the
    // default speed 4 is 8 hundredths, two PIT ticks (~109.9 ms).
    assert_eq!(menu.cycle_hundredths(), 8);
}
