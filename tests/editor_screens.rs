//! CI-safe editor screen rendering tests.
//!
//! These pin the reference editor layout through the headless editor harness.
//! The DOS-oracle comparisons live in `tests/dos_oracle.rs`; this file checks
//! the port-side screen without oracle assets.

mod harness;

use std::path::Path;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use harness::snapshot::{BOARD_WIDTH, Screen, snapshot_editor};
use zzt_port::editor::{Editor, ui::HeadlessEditor};
use zzt_port::tui::render::RenderOptions;

fn demo_editor() -> HeadlessEditor {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/DEMO.ZZT");
    let mut editor = Editor::open(&path).expect("DEMO.ZZT should open");
    // The DOS editor route enters from the monitor's title board (board 0).
    editor.board_index = 0;
    HeadlessEditor::new(editor)
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn sidebar_text(screen: &Screen, row: usize) -> String {
    screen.rows[row][BOARD_WIDTH..]
        .iter()
        .map(|cell| cell.character as char)
        .collect()
}

fn screen_text(screen: &Screen) -> String {
    screen
        .rows
        .iter()
        .flat_map(|row| row.iter().map(|cell| cell.character as char))
        .collect()
}

// Reference: `EditorDrawSidebar` writes the `ZZT Editor` header at row 1,
// `Mode:` at row 24, and the cursor at `(cursorX - 1, cursorY - 1)`
// (`SRC/EDITOR.PAS:89-143`, `650-660`).
#[test]
fn editor_main_screen_renders_the_reference_sidebar_and_cursor() {
    let mut editor = demo_editor();
    let screen = snapshot_editor(&mut editor, RenderOptions::default(), 1);

    assert!(sidebar_text(&screen, 1).contains("ZZT Editor"));
    assert!(sidebar_text(&screen, 24).contains("Mode:"));
    assert!(sidebar_text(&screen, 24).contains("Drawing off"));

    let cursor_x = editor.editor().cursor_x as usize - 1;
    let cursor_y = editor.editor().cursor_y as usize - 1;
    assert_eq!(screen.rows[cursor_y][cursor_x].character, 197);
}

// Reference: `EditorUpdateSidebar` writes the selected pattern/color markers on
// row 21 and the pattern/color strips on row 22 (`SRC/EDITOR.PAS:128-140`,
// `158-170`). `P`/`C` move the markers.
#[test]
fn editor_pattern_and_color_keys_move_the_sidebar_markers() {
    let mut editor = demo_editor();
    let before = snapshot_editor(&mut editor, RenderOptions::default(), 1);

    editor.handle_key(key(KeyCode::Char('P')));
    editor.handle_key(key(KeyCode::Char('C')));
    let after = snapshot_editor(&mut editor, RenderOptions::default(), 1);

    assert_ne!(
        sidebar_text(&before, 21),
        sidebar_text(&after, 21),
        "the pattern/color marker row changes"
    );
    assert_ne!(
        sidebar_text(&before, 19),
        sidebar_text(&after, 19),
        "the color name changes"
    );
}

// Reference: `B` opens `EditorSelectBoard('Switch boards', ...)`
// (`SRC/EDITOR.PAS:787-797`); the window title is `Switch boards`.
#[test]
fn editor_board_list_opens_a_text_window() {
    let mut editor = demo_editor();
    editor.handle_key(key(KeyCode::Char('B')));
    assert!(editor.has_modal());

    let screen = snapshot_editor(&mut editor, RenderOptions::default(), 1);
    assert!(screen_text(&screen).contains("Switch boards"));
}

// Reference: `F1` opens the item category menu and waits for a shortcut
// (`SRC/EDITOR.PAS:808-842`).
#[test]
fn editor_element_menu_opens_the_item_category() {
    let mut editor = demo_editor();
    editor.handle_key(key(KeyCode::F(1)));
    let screen = snapshot_editor(&mut editor, RenderOptions::default(), 1);
    let sidebar: String = (3..21).map(|row| sidebar_text(&screen, row)).collect();
    assert!(sidebar.contains("Items:"));
    assert!(sidebar.contains("Player"));
}

// Reference: `I` opens the `Board Information` text window
// (`SRC/EDITOR.PAS:262-350`).
#[test]
fn editor_board_info_opens_the_reference_window() {
    let mut editor = demo_editor();
    editor.handle_key(key(KeyCode::Char('I')));
    let screen = snapshot_editor(&mut editor, RenderOptions::default(), 1);
    assert!(screen_text(&screen).contains("Board Information"));
}

// Reference: Board Info keeps its window open while the title
// `PopupPromptString` is drawn over it at screen `(3, 18)`..`(3, 23)`
// (`SRC/EDITOR.PAS:302-306`, `SRC/GAME.PAS:1055-1067`, BI-9).
#[test]
fn editor_board_info_title_popup_overlays_the_open_window() {
    let mut editor = demo_editor();
    editor.handle_key(key(KeyCode::Char('I')));
    editor.handle_key(key(KeyCode::Enter));
    let screen = snapshot_editor(&mut editor, RenderOptions::default(), 1);

    assert!(screen_text(&screen).contains("Board Information"));
    assert!(screen_text(&screen).contains("New title for board:"));
    assert_eq!(
        screen.rows[18][3].character, 198,
        "the popup top border starts at screen (3, 18)"
    );
    let question_row: String = screen.rows[19][3..52]
        .iter()
        .map(|cell| cell.character as char)
        .collect();
    assert!(question_row.contains("New title for board:"));
    assert_eq!(
        screen.rows[21][10].character, 31,
        "the input arrow sits on row 21 at column 10"
    );
}

// Reference: `B` switches to board 1, the cursor moves to the passage at
// `(39,10)`, and Enter opens the passage stat's board list
// (`SRC/EDITOR.PAS:405-494`, `909-917`).
#[test]
fn editor_stat_editor_opens_the_passage_board_list() {
    let mut editor = demo_editor();
    for code in [KeyCode::Char('B'), KeyCode::Down, KeyCode::Enter] {
        editor.handle_key(key(code));
    }
    for _ in 0..9 {
        editor.handle_key(key(KeyCode::Right));
    }
    for _ in 0..2 {
        editor.handle_key(key(KeyCode::Up));
    }
    editor.handle_key(key(KeyCode::Enter));
    let screen = snapshot_editor(&mut editor, RenderOptions::default(), 1);
    let text = screen_text(&screen);
    assert!(text.contains("Room thru passage?"));
    assert!(text.contains("Menu"));
}

// Reference: `F4` enters text mode and writes the reference text tile
// (`SRC/EDITOR.PAS:662-679`).
#[test]
fn editor_text_mode_writes_text_tiles() {
    let mut editor = HeadlessEditor::new(Editor::new_world());
    // Move off the player stat so `EditorPrepareModifyTile` accepts the tile.
    for _ in 0..5 {
        editor.handle_key(key(KeyCode::Right));
    }
    editor.handle_key(key(KeyCode::F(4)));
    for character in ['H', 'E', 'L', 'L', 'O'] {
        editor.handle_key(key(KeyCode::Char(character)));
    }
    let screen = snapshot_editor(&mut editor, RenderOptions::default(), 1);
    assert!(screen_text(&screen).contains("HELLO"));
}

// Reference: `H` opens `editor.hlp` through `TextWindowDisplayFile`
// (`SRC/EDITOR.PAS:896-898`).
#[test]
fn editor_help_opens_the_reference_window() {
    let mut editor = demo_editor();
    editor.handle_key(key(KeyCode::Char('H')));
    let screen = snapshot_editor(&mut editor, RenderOptions::default(), 1);
    assert!(screen_text(&screen).contains("World editor help"));
}

// Reference: `TextWindowDisplayFile` reads `ZZT.DAT` first and then a plain
// file beside the world (`SRC/TXTWIND.PAS:619-632`). A plain `editor.hlp`
// proves the content comes from the resource, not the hardcoded fallback.
#[test]
fn editor_help_loads_the_reference_resource() {
    let dir = std::env::temp_dir().join(format!("zzt-editor-help-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/DEMO.ZZT"),
        dir.join("DEMO.ZZT"),
    )
    .expect("copy DEMO");
    std::fs::write(
        dir.join("editor.hlp"),
        "$The ZZT Editor\nUnique editor help line\n",
    )
    .expect("write editor.hlp");

    let mut editor = Editor::open(&dir.join("DEMO.ZZT")).expect("open DEMO");
    editor.board_index = 0;
    let mut headless = HeadlessEditor::new(editor);
    headless.handle_key(key(KeyCode::Char('H')));
    let screen = snapshot_editor(&mut headless, RenderOptions::default(), 1);
    let text = screen_text(&screen);
    assert!(text.contains("The ZZT Editor"));
    assert!(text.contains("Unique editor help line"));

    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `S` opens the 8-character `SidebarPromptString` save prompt
// (`SRC/EDITOR.PAS:756-761`, `SRC/GAME.PAS:631-644`).
#[test]
fn editor_save_prompt_uses_the_reference_sidebar_layout() {
    let mut editor = demo_editor();
    editor.handle_key(key(KeyCode::Char('S')));
    let screen = snapshot_editor(&mut editor, RenderOptions::default(), 1);
    let sidebar: String = (3..6).map(|row| sidebar_text(&screen, row)).collect();
    assert!(sidebar.contains("Save world:"));
    assert!(sidebar.contains(".ZZT"));
    let cursor_column = 3 + "DEMO".len();
    for column in 3..=11 {
        let expected = if column == cursor_column { 0x1F } else { 0x1E };
        assert_eq!(screen.rows[4][BOARD_WIDTH + column].attribute, expected);
    }
    for column in 3..=10 {
        assert_eq!(screen.rows[5][BOARD_WIDTH + column].attribute, 0x0F);
    }
}

// Reference: closing a sidebar prompt returns to `EditorDrawSidebar`, which
// resets the marker row to `$11` (`SRC/EDITOR.PAS:585` for the transfer
// prompt, `887` for the F1 category menu).
#[test]
fn editor_marker_row_resets_after_modal_closes() {
    let mut editor = demo_editor();
    editor.handle_key(key(KeyCode::Char('P')));
    editor.handle_key(key(KeyCode::Char('C')));
    let before = snapshot_editor(&mut editor, RenderOptions::default(), 1);
    assert_eq!(before.rows[21][BOARD_WIDTH + 8].attribute, 0x1F);
    assert_eq!(before.rows[19][BOARD_WIDTH + 17].attribute, 0x1E);

    editor.handle_key(key(KeyCode::Char('T')));
    editor.handle_key(key(KeyCode::Esc));
    let after = snapshot_editor(&mut editor, RenderOptions::default(), 1);
    assert_eq!(after.rows[21][BOARD_WIDTH + 8].attribute, 0x11);
    assert_eq!(after.rows[19][BOARD_WIDTH + 17].attribute, 0x11);

    let mut editor = demo_editor();
    editor.handle_key(key(KeyCode::Char('P')));
    editor.handle_key(key(KeyCode::F(1)));
    editor.handle_key(key(KeyCode::Esc));
    let screen = snapshot_editor(&mut editor, RenderOptions::default(), 1);
    assert_eq!(screen.rows[21][BOARD_WIDTH + 8].attribute, 0x11);
}

// Reference: `Z`/`N` open `SidebarPromptYesNo` prompts
// (`SRC/EDITOR.PAS:762-782`).
#[test]
fn editor_clear_and_new_world_prompts_are_sidebar_yes_no() {
    let mut editor = demo_editor();
    editor.handle_key(key(KeyCode::Char('Z')));
    let screen = snapshot_editor(&mut editor, RenderOptions::default(), 1);
    assert!(sidebar_text(&screen, 5).contains("Clear board?"));

    let mut editor = demo_editor();
    editor.handle_key(key(KeyCode::Char('N')));
    let screen = snapshot_editor(&mut editor, RenderOptions::default(), 1);
    assert!(sidebar_text(&screen, 5).contains("Make new world?"));
}

// Reference: `T` opens `SidebarPromptChoice('Transfer board:', ...)`
// (`SRC/EDITOR.PAS:528-535`).
#[test]
fn editor_transfer_prompt_lists_import_and_export() {
    let mut editor = demo_editor();
    editor.handle_key(key(KeyCode::Char('T')));
    let screen = snapshot_editor(&mut editor, RenderOptions::default(), 1);
    let sidebar: String = (3..6).map(|row| sidebar_text(&screen, row)).collect();
    assert!(sidebar.contains("Transfer board:"));
    assert!(sidebar.contains("Import Export"));
}

// Reference: `?` opens `GameDebugPrompt` at sidebar rows 4-5
// (`SRC/GAME.PAS:1354-1409`).
#[test]
fn editor_debug_prompt_accepts_a_command() {
    let mut editor = demo_editor();
    editor.handle_key(key(KeyCode::Char('?')));
    for character in ['H', 'E', 'A', 'L', 'T', 'H'] {
        editor.handle_key(key(KeyCode::Char(character)));
    }
    let screen = snapshot_editor(&mut editor, RenderOptions::default(), 1);
    let sidebar: String = (4..6).map(|row| sidebar_text(&screen, row)).collect();
    assert!(sidebar.contains("HEALTH"));
    let cursor_column = 3 + "HEALTH".len();
    for column in 3..=14 {
        let expected = if column == cursor_column { 0x1F } else { 0x1E };
        assert_eq!(screen.rows[4][BOARD_WIDTH + column].attribute, expected);
    }
    for column in 3..=13 {
        assert_eq!(screen.rows[5][BOARD_WIDTH + column].attribute, 0x0F);
    }
}

// Reference: `Q` asks `Save first?` when the board was modified
// (`SRC/EDITOR.PAS:200-208`, `784-786`).
// Reference: `!` opens `EditorEditHelpFile` and returns to `EditorDrawSidebar`
// (`SRC/EDITOR.PAS:902-905`); the marker row resets when the text editor closes.
#[test]
fn editor_help_file_text_close_resets_the_marker_row() {
    let dir = std::env::temp_dir().join(format!("zzt-editor-help-marker-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/DEMO.ZZT"),
        dir.join("DEMO.ZZT"),
    )
    .expect("copy DEMO");
    std::fs::write(dir.join("editor.hlp"), "Test help\n").expect("write editor.hlp");

    let mut editor = Editor::open(&dir.join("DEMO.ZZT")).expect("open DEMO");
    editor.board_index = 0;
    // `!` saves the edited `.HLP` from the DOS current directory
    // (`SRC/EDITOR.PAS:1021-1037`, DIV-210), so pin it away from the process
    // CWD; otherwise the Esc save drops an empty `EDITOR.HLP` in the repo.
    editor.working_directory = Some(dir.clone());
    let mut headless = HeadlessEditor::new(editor);
    headless.handle_key(key(KeyCode::Char('P')));
    headless.handle_key(key(KeyCode::Char('C')));
    headless.handle_key(key(KeyCode::Char('!')));
    for character in ['E', 'D', 'I', 'T', 'O', 'R'] {
        headless.handle_key(key(KeyCode::Char(character)));
    }
    headless.handle_key(key(KeyCode::Enter));
    headless.handle_key(key(KeyCode::Esc));
    let screen = snapshot_editor(&mut headless, RenderOptions::default(), 1);
    assert_eq!(screen.rows[21][BOARD_WIDTH + 8].attribute, 0x11);
    assert_eq!(screen.rows[19][BOARD_WIDTH + 17].attribute, 0x11);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn editor_quit_prompt_asks_to_save_a_modified_board() {
    let mut editor = demo_editor();
    editor.handle_key(key(KeyCode::Char(' ')));
    editor.handle_key(key(KeyCode::Char('Q')));
    let screen = snapshot_editor(&mut editor, RenderOptions::default(), 1);
    assert!(sidebar_text(&screen, 5).contains("Save first?"));
}

#[test]
fn editor_quit_without_changes_exits_immediately() {
    let mut editor = demo_editor();
    editor.handle_key(key(KeyCode::Char('Q')));
    assert!(editor.quit());
}

// Reference: `EditorAskSaveChanged` uses the colon-less `'Save world'` label
// (`SRC/EDITOR.PAS:206`), while `S` uses `'Save world:'` (`:757`).
#[test]
fn editor_save_first_prompt_uses_the_colonless_label() {
    let mut editor = demo_editor();
    editor.handle_key(key(KeyCode::Char(' ')));
    editor.handle_key(key(KeyCode::Char('Q')));
    editor.handle_key(key(KeyCode::Char('Y')));
    let screen = snapshot_editor(&mut editor, RenderOptions::default(), 1);
    let label = sidebar_text(&screen, 3);
    assert!(label.contains("Save world"));
    assert!(!label.contains("Save world:"));
}
