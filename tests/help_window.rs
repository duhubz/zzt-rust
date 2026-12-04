//! In-game `H`/`F` help windows and the `B` sound toggle.
//!
//! Reference: `ElementPlayerTick` binds `B`, `H`, and `F`
//! (`SRC/ELEMENTS.PAS:1441-1452`); `TextWindowDisplayFile` reads and displays
//! `.HLP` files (`SRC/TXTWIND.PAS:619-632`), and `GameUpdateSidebar` draws the
//! ` Be quiet`/` Be noisy` row (`SRC/GAME.PAS:1137-1140`).

use std::fs;
use std::path::{Path, PathBuf};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use zzt_port::tui::game_flow::{FlowAction, GameFlow, Mode};

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn temp_world(name: &str) -> (PathBuf, PathBuf) {
    let directory =
        std::env::temp_dir().join(format!("zzt-port-help-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).expect("create temp dir");
    let world_path = directory.join("DEMO.ZZT");
    fs::write(&world_path, b"placeholder").expect("write world placeholder");
    (directory, world_path)
}

fn flow(world_path: &Path) -> GameFlow {
    GameFlow::new(Some(world_path), "DEMO", 0)
}

/// Builds a canonical `ZZT.DAT` (`TXTWIND.PAS:46-50`): an `i16` entry count,
/// 24 Pascal `string[50]` names, 24 `i32` offsets, then Pascal-string lines
/// terminated by `@`.
fn write_zztdat(directory: &Path, entries: &[(&str, &[&[u8]])]) {
    const HEADER_SIZE: usize = 2 + 24 * 51 + 24 * 4;
    let mut data = vec![0u8; HEADER_SIZE];
    data[0..2].copy_from_slice(&(entries.len() as i16).to_le_bytes());
    let mut offset = HEADER_SIZE;
    for (index, (name, lines)) in entries.iter().enumerate() {
        let name_start = 2 + index * 51;
        data[name_start] = name.len() as u8;
        data[name_start + 1..name_start + 1 + name.len()].copy_from_slice(name.as_bytes());
        let offset_start = 2 + 24 * 51 + index * 4;
        data[offset_start..offset_start + 4].copy_from_slice(&(offset as u32).to_le_bytes());

        let mut entry = Vec::new();
        for line in *lines {
            entry.push(line.len() as u8);
            entry.extend_from_slice(line);
        }
        entry.push(1);
        entry.push(b'@');
        data.extend_from_slice(&entry);
        offset += entry.len();
    }
    fs::write(directory.join("ZZT.DAT"), data).expect("write ZZT.DAT");
}

// Round 5 audit T4. Reference: `TextWindowOpenFile` appends `.HLP` and passes
// the name to `Assign` (`SRC/TXTWIND.PAS:530-533`, `561-563`); DOS truncates a
// long base name to 8.3, so `!-instructions` opens `INSTRUCT.HLP`. The loader
// keeps the exact-name lookup first and then tries the 8.3-truncated base.
#[test]
fn eight_three_instruction_names_resolve_in_dos() {
    let (directory, world_path) = temp_world("instructions");
    fs::write(directory.join("INSTRUCT.HLP"), b"instructions\r\n").expect("write instructions");
    let flow = flow(&world_path);
    let loaded = flow.load_linked_file("instructions", true);
    assert!(
        loaded.is_some(),
        "DOS truncates the 12-char base name to INSTRUCT.HLP"
    );
}

// Reference: `H` displays `GAME.HLP` with `Playing ZZT`, `F` displays
// `ORDER.HLP` with `Order form` (`ELEMENTS.PAS:1447-1452`). The port resolves
// `.HLP` names case-insensitively beside the world.
#[test]
fn h_and_f_open_the_reference_help_windows() {
    let (directory, world_path) = temp_world("open");
    fs::write(
        directory.join("game.hlp"),
        b"Playing ZZT\r\n\xB1Second line\r\n",
    )
    .expect("write game help");
    fs::write(directory.join("ORDER.HLP"), b"Order ZZT today!\r\n").expect("write order help");

    let mut flow = flow(&world_path);
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('H')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(flow.help_title(), "Playing ZZT");
    assert_eq!(
        flow.help_window_lines(),
        vec!["Playing ZZT", "▒Second line"]
    );
    assert!(!flow.tick_allowed());

    assert_eq!(flow.handle_key(key(KeyCode::Esc), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::Playing);

    assert_eq!(
        flow.handle_key(key(KeyCode::Char('f')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(flow.help_title(), "Order form");
    assert_eq!(flow.help_window_lines(), vec!["Order ZZT today!"]);
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::Playing);

    let _ = fs::remove_dir_all(&directory);
}

// Reference: `TextWindowOpenFile` looks up `ZZT.DAT` before a plain file
// (`TXTWIND.PAS:544-570`); the `@` terminator remains as a trailing empty line
// (`TXTWIND.PAS:583-592`).
#[test]
fn h_opens_game_help_from_zzt_dat() {
    let (directory, world_path) = temp_world("dat");
    write_zztdat(
        &directory,
        &[("GAME.HLP", &[b"$Playing ZZT", b"From ZZT.DAT"])],
    );

    let mut flow = flow(&world_path);
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('H')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(flow.help_title(), "Playing ZZT");
    assert_eq!(
        flow.help_window_lines(),
        vec!["Playing ZZT", "From ZZT.DAT", ""]
    );

    let _ = fs::remove_dir_all(&directory);
}

// Reference: `TextWindowSelect` scrolls by arrows/page keys and clamps to the
// file (`TXTWIND.PAS:273-368`); `TextWindowDraw` shows 15 content rows
// (`TXTWIND.PAS:201-210`).
#[test]
fn help_window_scrolls_with_arrows_and_page_keys() {
    let (directory, world_path) = temp_world("scroll");
    let mut content = String::new();
    for line in 0..40 {
        content.push_str(&format!("Line {line}\r\n"));
    }
    fs::write(directory.join("GAME.HLP"), content).expect("write game help");

    let mut flow = flow(&world_path);
    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(flow.help_window_lines().len(), 15);
    assert_eq!(flow.help_scroll(), 0);

    flow.handle_key(key(KeyCode::PageDown), None);
    assert_eq!(flow.help_selected(), 14);
    assert_eq!(flow.help_scroll(), 7);
    flow.handle_key(key(KeyCode::PageDown), None);
    assert_eq!(flow.help_selected(), 28);
    assert_eq!(flow.help_scroll(), 21);
    flow.handle_key(key(KeyCode::PageDown), None);
    assert_eq!(flow.help_selected(), 39);
    assert_eq!(flow.help_scroll(), 25);
    assert_eq!(
        flow.help_window_lines().last().map(String::as_str),
        Some("Line 39")
    );
    flow.handle_key(key(KeyCode::Up), None);
    assert_eq!(flow.help_selected(), 38);
    flow.handle_key(key(KeyCode::PageUp), None);
    assert_eq!(flow.help_selected(), 24);
    assert_eq!(flow.help_scroll(), 17);
    flow.handle_key(key(KeyCode::PageUp), None);
    assert_eq!(flow.help_selected(), 10);
    flow.handle_key(key(KeyCode::PageUp), None);
    assert_eq!(flow.help_selected(), 0);
    assert_eq!(flow.help_scroll(), 0);
    assert_eq!(flow.help_window_lines()[0], "Line 0");

    flow.handle_key(key(KeyCode::Esc), None);
    assert_eq!(flow.mode(), Mode::Playing);

    let _ = fs::remove_dir_all(&directory);
}

// Reference: `TextWindowDrawLine` strips `$` headings and the text before `;`
// on `!`/`:` lines (`TXTWIND.PAS:161-187`).
#[test]
fn help_lines_strip_reference_formatting_markers() {
    let (directory, world_path) = temp_world("format");
    fs::write(
        directory.join("GAME.HLP"),
        b"$Getting Started.\r\n!-license;License information\r\n:Ov;Overview.\r\n",
    )
    .expect("write game help");

    let mut flow = flow(&world_path);
    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(
        flow.help_window_lines(),
        vec!["Getting Started.", "License information", "Overview."]
    );

    let _ = fs::remove_dir_all(&directory);
}

// Reference: `TextWindowDisplayFile` only opens a window when the file has
// lines (`TXTWIND.PAS:619-632`), so a missing file is a silent no-op.
#[test]
fn a_missing_help_file_leaves_the_game_playing() {
    let (directory, world_path) = temp_world("missing");
    let mut flow = flow(&world_path);

    assert_eq!(
        flow.handle_key(key(KeyCode::Char('H')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::Playing);
    assert!(flow.tick_allowed());

    assert_eq!(
        flow.handle_key(key(KeyCode::Char('F')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::Playing);

    let _ = fs::remove_dir_all(&directory);
}

// Reference: `TextWindowDisplayFile` only opens a window when the file has
// lines (`TXTWIND.PAS:619-632`), so a zero-byte file is also a silent no-op.
#[test]
fn an_empty_help_file_leaves_the_game_playing() {
    let (directory, world_path) = temp_world("empty");
    fs::write(directory.join("GAME.HLP"), b"").expect("write empty game help");
    fs::write(directory.join("ORDER.HLP"), b"").expect("write empty order help");
    let mut flow = flow(&world_path);

    assert_eq!(
        flow.handle_key(key(KeyCode::Char('H')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::Playing);
    assert!(flow.tick_allowed());

    assert_eq!(
        flow.handle_key(key(KeyCode::Char('F')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::Playing);
    assert!(flow.tick_allowed());

    let _ = fs::remove_dir_all(&directory);
}

// Reference: `SoundEnabled` starts true (`SOUNDS.PAS:348`) and `B` toggles it
// (`ELEMENTS.PAS:1441-1446`).
#[test]
fn b_toggles_sound_without_leaving_play() {
    let (directory, world_path) = temp_world("sound");
    let mut flow = flow(&world_path);

    assert!(flow.sound_enabled());
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('B')), None),
        FlowAction::ToggleSound
    );
    assert!(!flow.sound_enabled());
    assert_eq!(flow.mode(), Mode::Playing);
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('B')), None),
        FlowAction::ToggleSound
    );
    assert!(flow.sound_enabled());

    let _ = fs::remove_dir_all(&directory);
}

// Reference: Enter on `!-file;text` opens the linked help file
// (`TXTWIND.PAS:293-334`, `518-598`).
#[test]
fn enter_follows_a_link_to_another_help_file() {
    let (directory, world_path) = temp_world("link");
    fs::write(
        directory.join("GAME.HLP"),
        b"!-license;License information\r\n",
    )
    .expect("write game help");
    fs::write(directory.join("LICENSE.HLP"), b"License terms\r\n").expect("write license help");

    let mut flow = flow(&world_path);
    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.mode(), Mode::HelpWindow);
    // The hint appears only after the selection moves onto a `!` line
    // (`TXTWIND.PAS:350-358`), not on the initial selection.
    assert_eq!(flow.help_window_title(), "Playing ZZT");
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(flow.help_window_lines(), vec!["License terms"]);

    let _ = fs::remove_dir_all(&directory);
}

// Reference: `TextWindowOpenFile` calls `TextWindowInitState`, which sets
// `LinePos := 1` (`TXTWIND.PAS:542`, `93-100`), so a file link opens on the
// first line.
#[test]
fn following_a_link_resets_the_selection_to_the_first_line() {
    let (directory, world_path) = temp_world("link-reset");
    fs::write(
        directory.join("GAME.HLP"),
        b"Line 0\r\nLine 1\r\n!-target;Target\r\n",
    )
    .expect("write game help");
    fs::write(directory.join("TARGET.HLP"), b"Target 0\r\nTarget 1\r\n")
        .expect("write target help");

    let mut flow = flow(&world_path);
    flow.handle_key(key(KeyCode::Char('H')), None);
    flow.handle_key(key(KeyCode::Down), None);
    flow.handle_key(key(KeyCode::Down), None);
    assert_eq!(flow.help_selected(), 2);
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(flow.help_selected(), 0);
    assert_eq!(flow.help_window_lines()[0], "Target 0");

    let _ = fs::remove_dir_all(&directory);
}

// Reference: `!label;text` jumps to the first matching `:label` line
// (`TXTWIND.PAS:312-333`).
#[test]
fn enter_jumps_to_a_label_within_the_help_file() {
    let (directory, world_path) = temp_world("label");
    fs::write(
        directory.join("GAME.HLP"),
        b"!ov;Overview\r\nIntro\r\n:ov;Overview text\r\n",
    )
    .expect("write game help");

    let mut flow = flow(&world_path);
    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(flow.help_selected(), 2);

    let _ = fs::remove_dir_all(&directory);
}

// Reference: `Alt-P` prints the loaded help file (`TXTWIND.PAS:340-341`). The
// port writes `<stem>.TXT` beside the world instead of the DOS printer.
#[test]
fn alt_p_writes_the_formatted_help_file_beside_the_world() {
    let (directory, world_path) = temp_world("print");
    fs::write(directory.join("GAME.HLP"), b"$Help\r\nplain\r\n").expect("write game help");

    let mut flow = flow(&world_path);
    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(
        flow.handle_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::ALT), None),
        FlowAction::None
    );
    let printed = fs::read(directory.join("GAME.TXT")).expect("read printed help");
    let expected = format!(
        "{}{heading}\r\n          plain\r\n\x0C",
        " ".repeat((80 - "Help".len()) / 2),
        heading = "Help"
    );
    assert_eq!(printed, expected.into_bytes());

    let _ = fs::remove_dir_all(&directory);
}

// Reference: the paused branch of `GamePlayLoop` handles only Esc and movement
// (`GAME.PAS:1519-1568`), so help and sound keys do nothing while paused.
#[test]
fn help_and_sound_keys_are_ignored_while_paused() {
    let (directory, world_path) = temp_world("paused");
    fs::write(directory.join("GAME.HLP"), b"Help\r\n").expect("write game help");
    let mut flow = flow(&world_path);

    flow.handle_key(key(KeyCode::Char('p')), None);
    assert_eq!(flow.mode(), Mode::Paused);
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('H')), None),
        FlowAction::None
    );
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('F')), None),
        FlowAction::None
    );
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('B')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::Paused);
    assert!(flow.sound_enabled());

    let _ = fs::remove_dir_all(&directory);
}
