use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::*;
use crate::audio::{AudioError, AudioSink};
use crate::editor::prompts::{CharacterPrompt, DirectionPrompt, SliderPrompt, YesNoPrompt};
use crate::editor::{Editor, stat_template_default};
use crate::sound::{SoundQueueOutput, SoundStep};
use crate::timing::PIT_TICK;
use crate::world::PascalString;

// DIV-202: `EditorLoop` entry appends a board for a blank `WorldCreate` world
// and prompts `Room's Title:` (`SRC/EDITOR.PAS:63-65`, `641-643`).
#[test]
fn editor_entry_appended_board_opens_the_room_title_prompt() {
    let mut editor = Editor::from_live_world(
        crate::editor::world_create(),
        None,
        crate::editor::init_editor_stat_settings(),
        "TEMP".to_string(),
        false,
    );
    assert_eq!(editor.world.boards.len(), 2);
    assert_eq!(editor.board_index, 1);
    assert!(editor.entry_append_pending);

    let session = Session::new(&mut editor);
    assert!(!editor.entry_append_pending);
    assert!(matches!(
        session.prompt,
        Some((
            Prompt::String(_),
            PendingAction::NewBoardTitle(NewBoardPurpose::Entry)
        ))
    ));
}

#[test]
fn resolves_editor_save_names_beside_the_world() {
    let mut editor = Editor::new_world();
    editor.path = Some(PathBuf::from("worlds/DEMO.ZZT"));
    assert_eq!(
        resolve_editor_world_path(&editor, "DEMO"),
        Some(PathBuf::from("worlds/DEMO.ZZT"))
    );
    assert_eq!(
        resolve_editor_world_path(&editor, "DEMO.ZZT"),
        Some(PathBuf::from("worlds/DEMO.ZZT"))
    );
    assert_eq!(
        resolve_editor_world_path(&editor, "MY.WORLD"),
        Some(PathBuf::from("worlds/MY.WORLD.ZZT"))
    );
    assert_eq!(resolve_editor_world_path(&editor, ""), None);
    assert_eq!(
        resolve_editor_world_path(&editor, "sub/DEMO"),
        Some(PathBuf::from("sub/DEMO.ZZT"))
    );
}

#[test]
fn board_items_include_add_new_board() {
    let editor = Editor::new_world();
    let items = board_items(&editor, false);
    assert_eq!(items, vec!["Title screen", "Add new board"]);
}

#[test]
fn save_only_flow_does_not_quit() {
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.perform_flow(&mut editor, Flow::Stay);
    assert!(!session.quit);
}

// Reference: `TextWindowSelect` centers `LinePos` and draws the selected
// row with `TextWindowStrInnerArrows` (`SRC/TXTWIND.PAS:155-160`,
// `201-210`).
#[test]
fn board_list_scrolls_the_selected_row_into_the_text_window() {
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.list = Some(ListState {
        purpose: ListPurpose::SwitchBoards,
        title: "Switch boards".to_string(),
        items: (0..40).map(|index| format!("Board {index}")).collect(),
        paths: Vec::new(),
        selected: 30,
        hint_shown: false,
    });
    let view = editor_text_window_view(&editor, &session).expect("text window");
    let grid = crate::tui::text_window::cells(&view.as_view());
    let row: String = grid[10][2..47]
        .iter()
        .map(|(character, _)| *character)
        .collect();
    assert!(row.contains("Board 30"));
    assert_eq!(grid[10][2].0, '»');
    assert_eq!(grid[10][46].0, '«');
}

// Reference: `EditorSelectBoard('Switch boards', ...)` (`SRC/EDITOR.PAS:788`).
#[test]
fn switch_boards_list_uses_the_reference_title() {
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.open_switch_boards(&editor);
    assert_eq!(session.list.as_ref().unwrap().title, "Switch boards");
}

// Reference: `NeighborBoardStrs` titles the four neighbor lists
// (`SRC/EDITOR.PAS:48-49`, `317-323`).
#[test]
fn neighbor_board_lists_use_the_reference_titles() {
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    for (slot, expected) in NEIGHBOR_BOARD_TITLES.iter().enumerate() {
        session.open_board_list(&editor, ListPurpose::Neighbor(slot));
        assert_eq!(session.list.as_ref().unwrap().title, *expected);
    }
}

// Reference: `TextWindowSelect` turns Esc into `#0` and
// sets `TextWindowRejected` (`SRC/TXTWIND.PAS:363-366`). `EditorSelectBoard`
// does not check the rejected flag, so its `KEY_ESCAPE` branch
// (`SRC/EDITOR.PAS:1105-1108`) never fires and it returns `LinePos - 1`, the
// highlighted row. The neighbor caller stores that value
// (`SRC/EDITOR.PAS:317-323`), so Esc keeps the link. The port now rewrites Esc
// to the accept path and keeps the highlighted neighbor
// (`Session::accept_list_row`, DIV-183).
#[test]
fn esc_in_the_neighbor_picker_keeps_the_highlighted_board() {
    let mut editor = Editor::new_world();
    editor.append_board("Second").unwrap();
    editor.select_board(0).unwrap();
    editor.set_board_neighbor(0, 1).unwrap();
    let mut session = Session::new(&mut editor);

    session.open_board_list(&editor, ListPurpose::Neighbor(0));
    assert_eq!(session.list.as_ref().unwrap().selected, 1);

    session.handle_list_key(&mut editor, KeyCode::Esc);

    assert_eq!(
        editor.world.boards[0].info.neighbor_boards[0], 1,
        "DOS returns the highlighted board, keeping the link"
    );
}

// Reference: pressing Esc in `EditorSelectBoard` is rewritten
// to `#0` by `TextWindowSelect` (`SRC/TXTWIND.PAS:363-366`), so the
// `KEY_ESCAPE` branch never runs and the highlighted row is returned
// (`SRC/EDITOR.PAS:1105-1108`). From Board Info, the North row stores that row
// back into `NeighborBoards[0]` (`SRC/EDITOR.PAS:317-323`), so Esc keeps the
// current neighbor. Port `handle_list_key` now keeps the highlighted neighbor
// (`Session::accept_list_row`, DIV-183).
#[test]
fn esc_in_board_info_neighbor_picker_keeps_the_neighbor() {
    let mut editor = Editor::new_world();
    editor.append_board("Second").unwrap();
    editor.append_board("Third").unwrap();
    editor.select_board(0).unwrap();
    editor.set_board_neighbor_on(0, 0, 2).unwrap();
    let mut session = Session::new(&mut editor);

    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('I')));
    for _ in 0..3 {
        session.handle_key(&mut editor, KeyEvent::from(KeyCode::Down));
    }
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Enter));

    assert_eq!(session.list.as_ref().unwrap().selected, 2);

    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Esc));

    assert_eq!(
        editor.world.boards[0].info.neighbor_boards[0], 2,
        "DOS keeps the highlighted North neighbor"
    );
}

// Reference: `PopupPromptString` clears `buffer` before
// calling `PromptString(..., TextWindowWidth - 16, ...)` (`SRC/GAME.PAS:
// 1055-1067`), so the title prompt opens empty and is capped at 34 characters.
// `PromptString` restores `oldBuffer` only on Esc (`:606-608`), and
// `oldBuffer` is the empty buffer, so Enter or Esc without typing leaves no
// title. The port opens both title flows blank at 34 characters
// (`src/editor/ui.rs`, `open_title`/`open_new_board_title`).
#[test]
fn board_title_prompt_opens_empty_and_caps_at_34_chars() {
    // Enter without typing: DOS leaves the board name empty.
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('I')));
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Enter));
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Enter));
    let empty_name = editor.world.boards[0].name.as_bytes().to_vec();

    // Type 40 characters: DOS keeps 34.
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('I')));
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Enter));
    for _ in 0..40 {
        session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('A')));
    }
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Enter));
    let long_name_len = editor.world.boards[0].name.as_bytes().len();

    assert_eq!(
        (empty_name, long_name_len),
        (Vec::new(), 34),
        "DOS opens the title prompt empty and caps it at 34 characters"
    );
}

// Reference: the Board Info rename uses `PopupPromptString` with a cleared
// buffer (`SRC/EDITOR.PAS:303`, `SRC/GAME.PAS:1066-1067`). `PromptString`
// restores the empty `oldBuffer` on Esc (`SRC/GAME.PAS:606-608`), so Esc
// leaves the board name blank rather than restoring the previous title.
#[test]
fn esc_on_the_board_title_leaves_the_name_blank() {
    let mut editor = Editor::new_world();
    editor.set_board_name("Old");
    let mut session = Session::new(&mut editor);
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('I')));
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Enter));
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Esc));

    assert_eq!(
        editor.world.boards[0].name.as_bytes(),
        b"",
        "DOS restores the cleared buffer, not the old title"
    );
    assert!(session.board_info.is_none());
}

// Reference: `PromptString` only accepts printable keys while
// `Length(buffer) < width` (`SRC/GAME.PAS:579-599`), and `PopupPromptString`
// passes `TextWindowWidth - 16` = 34 (`SRC/GAME.PAS:1067`). Typing 40
// characters leaves the first 34.
#[test]
fn board_title_prompt_caps_typed_input_at_34_characters() {
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('I')));
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Enter));
    for _ in 0..40 {
        session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('A')));
    }
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Enter));

    assert_eq!(editor.world.boards[0].name.len(), 34);
}

// Reference: `EditorEditBoardInfo` runs `SidebarPromptString`
// for Maximum shots and Time limit, then continues its `repeat` loop; only Esc
// on the window itself exits (`SRC/EDITOR.PAS:297-347`). The port's prompt
// cancellation handler closes `board_info` for `BoardMaxShots` and
// `BoardTimeLimit` (`src/editor/ui.rs:705-708`), so Esc leaves Board Info.
#[test]
fn esc_on_board_info_numeric_prompts_keeps_the_window_open() {
    let mut max_shots_editor = Editor::new_world();
    let mut max_shots = Session::new(&mut max_shots_editor);
    max_shots.handle_key(&mut max_shots_editor, KeyEvent::from(KeyCode::Char('I')));
    max_shots.handle_key(&mut max_shots_editor, KeyEvent::from(KeyCode::Down));
    max_shots.handle_key(&mut max_shots_editor, KeyEvent::from(KeyCode::Enter));
    max_shots.handle_key(&mut max_shots_editor, KeyEvent::from(KeyCode::Esc));

    let mut time_limit_editor = Editor::new_world();
    let mut time_limit = Session::new(&mut time_limit_editor);
    time_limit.handle_key(&mut time_limit_editor, KeyEvent::from(KeyCode::Char('I')));
    for _ in 0..8 {
        time_limit.handle_key(&mut time_limit_editor, KeyEvent::from(KeyCode::Down));
    }
    time_limit.handle_key(&mut time_limit_editor, KeyEvent::from(KeyCode::Enter));
    time_limit.handle_key(&mut time_limit_editor, KeyEvent::from(KeyCode::Esc));

    assert_eq!(
        (max_shots.board_info, time_limit.board_info),
        (Some(1), Some(8)),
        "DOS stays in Board Info on the same line after Esc"
    );
}

// Reference: `EditorEditBoardInfo` sets `wasModified := true`
// only when Enter is pressed on rows 1-8 (`SRC/EDITOR.PAS:298-299`); row 9
// (Time limit) is excluded, so changing only the time limit leaves the world
// unmodified and `Q` does not ask to save. Port `set_board_time_limit` sets
// `was_modified = true` (`src/editor/mod.rs:680-683`), and the Board Info
// numeric prompt calls it on Enter (`src/editor/ui.rs:785-788`).
#[test]
fn entering_the_time_limit_does_not_mark_the_world_modified() {
    let mut max_editor = Editor::new_world();
    max_editor.was_modified = false;
    let mut max_shots = Session::new(&mut max_editor);
    max_shots.handle_key(&mut max_editor, KeyEvent::from(KeyCode::Char('I')));
    max_shots.handle_key(&mut max_editor, KeyEvent::from(KeyCode::Down));
    max_shots.handle_key(&mut max_editor, KeyEvent::from(KeyCode::Enter));
    max_shots.handle_key(&mut max_editor, KeyEvent::from(KeyCode::Enter));
    let max_shots_modified = max_editor.was_modified;

    let mut time_editor = Editor::new_world();
    time_editor.was_modified = false;
    let mut time_limit = Session::new(&mut time_editor);
    time_limit.handle_key(&mut time_editor, KeyEvent::from(KeyCode::Char('I')));
    for _ in 0..8 {
        time_limit.handle_key(&mut time_editor, KeyEvent::from(KeyCode::Down));
    }
    time_limit.handle_key(&mut time_editor, KeyEvent::from(KeyCode::Enter));
    time_limit.handle_key(&mut time_editor, KeyEvent::from(KeyCode::Enter));
    let time_limit_modified = time_editor.was_modified;

    assert_eq!(
        (max_shots_modified, time_limit_modified),
        (true, false),
        "DOS marks rows 1-8 modified but excludes the time-limit row"
    );
}

// Reference assigns `Val`'s result directly into the
// `byte`/`integer` board fields (`SRC/EDITOR.PAS:309-311`, `333-335`). With
// Turbo Pascal range checking off an out-of-range value wraps (300 -> 44,
// 40000 -> -25536), but the audit labels this SOURCE-ONLY and asks for a DOS
// capture. The port's `parse::<u8>`/`parse::<i16>` ignores the value
// (`src/editor/ui.rs:780-788`), which is the safe DIV-123 behavior this test
// now pins; the historical name keeps the original reproduction label.
#[test]
fn out_of_range_board_info_numbers_wrap_in_dos() {
    let mut shots_editor = Editor::new_world();
    let initial_max_shots = shots_editor.board().info.max_shots;
    let mut shots = Session::new(&mut shots_editor);
    shots.handle_key(&mut shots_editor, KeyEvent::from(KeyCode::Char('I')));
    shots.handle_key(&mut shots_editor, KeyEvent::from(KeyCode::Down));
    shots.handle_key(&mut shots_editor, KeyEvent::from(KeyCode::Enter));
    for character in "300".chars() {
        shots.handle_key(&mut shots_editor, KeyEvent::from(KeyCode::Char(character)));
    }
    shots.handle_key(&mut shots_editor, KeyEvent::from(KeyCode::Enter));
    let max_shots = shots_editor.board().info.max_shots;

    let mut time_editor = Editor::new_world();
    let initial_time_limit = time_editor.board().info.time_limit_sec;
    let mut time_limit = Session::new(&mut time_editor);
    time_limit.handle_key(&mut time_editor, KeyEvent::from(KeyCode::Char('I')));
    for _ in 0..8 {
        time_limit.handle_key(&mut time_editor, KeyEvent::from(KeyCode::Down));
    }
    time_limit.handle_key(&mut time_editor, KeyEvent::from(KeyCode::Enter));
    for character in "40000".chars() {
        time_limit.handle_key(&mut time_editor, KeyEvent::from(KeyCode::Char(character)));
    }
    time_limit.handle_key(&mut time_editor, KeyEvent::from(KeyCode::Enter));
    let time_limit_sec = time_editor.board().info.time_limit_sec;

    let _ = (initial_max_shots, initial_time_limit);
    assert_eq!(
        (max_shots, time_limit_sec),
        (44, -25536),
        "TP Val stores the low 8/16 bits of a LongInt-fitting value (DIV-123, RUNTIME-CONFIRMED)"
    );
}

// Reference calls
// `SidebarPromptString('Time limit?', ' Sec', numStr, PROMPT_NUMERIC)`
// (`SRC/EDITOR.PAS:333`), so the sidebar shows the ` Sec` extension. The port's
// numeric prompt now carries that extension; the Maximum-shots prompt keeps the
// reference empty extension (`SRC/EDITOR.PAS:309`).
#[test]
fn the_time_limit_prompt_shows_the_sec_suffix_in_dos() {
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('I')));
    for _ in 0..8 {
        session.handle_key(&mut editor, KeyEvent::from(KeyCode::Down));
    }
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Enter));

    let Some((Prompt::String(prompt), PendingAction::BoardTimeLimit)) = session.prompt.as_ref()
    else {
        panic!("Time limit should open a numeric prompt");
    };
    assert_eq!(prompt.label, "Time limit?");
    assert_eq!(prompt.extension, " Sec");
}

// claims Board Info lines are not cut to the DOS 50-character
// `TString50` limit. The port builds the untruncated line, but
// `format_line_cells` cuts every rendered line to the reference 50 columns
// (`src/tui/text_window.rs:609`), exactly like the DOS assignment to
// `TString50` (`SRC/EDITOR.PAS:251`, `278`). A 50-byte board name therefore
// renders only the first 50 characters, with the reference 5-cell overflow.
#[test]
fn board_info_lines_render_at_the_fifty_character_dos_width() {
    let mut editor = Editor::new_world();
    editor.board_mut().name = PascalString::new(&"A".repeat(50));
    let lines = board_info_lines(&editor);
    assert_eq!(
        lines[0].chars().count(),
        66,
        "the port builds the full 16-character prefix plus the 50-byte name"
    );

    let view = crate::tui::text_window::OwnedView::new(
        "Board Information",
        lines,
        Some(0),
        Some(0),
        false,
        false,
    );
    let overflow = crate::tui::text_window::overflow_cells(&view.as_view());
    let title_row: Vec<_> = overflow
        .into_iter()
        .filter(|(row, ..)| *row == 10)
        .collect();
    assert_eq!(
        title_row.len(),
        5,
        "a 50-character line writes the reference 5 cells past the 49-cell grid"
    );
}

// Reference `SidebarPromptString` takes the filename as a
// `var` parameter (`SRC/GAME.PAS:631-645`), so the typed name is stored even
// when the import/export fails, and an empty Enter stores the empty name. The
// UI now stores the prompt result before validation (`src/editor/ui.rs`), while
// Esc still restores the old buffer through `PromptString`.
#[test]
fn a_failed_or_empty_transfer_remembers_the_typed_name_in_dos() {
    let dir = temp_dir("transfer-name");
    let mut editor = Editor::new_world();
    editor.path = Some(dir.join("WORLD.ZZT"));
    editor.working_directory = Some(dir.clone());
    editor.saved_board_file_name = "TEMP".to_string();

    let _ = editor.import_board("NOPE");
    let after_failure = editor.saved_board_file_name.clone();

    let mut session = Session::new(&mut editor);
    session.handle_main_key(&mut editor, KeyEvent::from(KeyCode::Char('T')));
    session.handle_prompt_key(&mut editor, KeyCode::Up);
    session.handle_prompt_key(&mut editor, KeyCode::Enter);
    for _ in 0..4 {
        session.handle_prompt_key(&mut editor, KeyCode::Backspace);
    }
    session.handle_prompt_key(&mut editor, KeyCode::Enter);
    let after_empty = editor.saved_board_file_name.clone();

    assert_eq!(
        (after_failure, after_empty),
        ("NOPE".to_string(), String::new()),
        "DOS stores the typed name even when the transfer fails or is empty"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// DOS `Rewrite` reuses an existing file regardless of case
// (`SRC/EDITOR.PAS:567-568`). Export now resolves an existing case variant
// through `fsutil::resolve_case_insensitive` before writing, like import. On a
// case-sensitive filesystem this prevents a second `ARENA.BRD` beside an
// existing `arena.brd`; Windows filesystems are case-insensitive, so this test
// is Unix-only.
#[cfg(unix)]
#[test]
fn export_reuses_an_existing_case_variant_board_file_in_dos() {
    let dir = temp_dir("transfer-case");
    std::fs::write(dir.join("arena.brd"), b"old").unwrap();
    let mut editor = Editor::new_world();
    editor.path = Some(dir.join("WORLD.ZZT"));
    editor.working_directory = Some(dir.clone());

    let path = editor.export_board("ARENA").unwrap();

    assert_eq!(
        path.file_name().unwrap().to_string_lossy(),
        "arena.brd",
        "DOS's case-insensitive Assign reuses the existing file"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `EditorSelectBoard` rewrites Esc to `#0`
// (`SRC/TXTWIND.PAS:363-366`), so the `B` caller's
// `InputKeyPressed <> KEY_ESCAPE` check passes and `BoardChange(i)` switches to
// the highlighted board (`SRC/EDITOR.PAS:787-796`). The port now switches to
// the highlighted board (`Session::accept_list_row`, DIV-183).
#[test]
fn esc_in_the_switch_boards_list_switches_to_the_highlighted_board() {
    let mut editor = Editor::new_world();
    editor.append_board("Second").unwrap();
    editor.select_board(0).unwrap();
    let mut session = Session::new(&mut editor);

    session.open_switch_boards(&editor);
    assert_eq!(session.list.as_ref().unwrap().selected, 0);
    session.handle_list_key(&mut editor, KeyCode::Down);
    assert_eq!(session.list.as_ref().unwrap().selected, 1);

    session.handle_list_key(&mut editor, KeyCode::Esc);

    assert_eq!(
        editor.board_index, 1,
        "DOS switches to the highlighted board"
    );
}

// Reference: selecting a row past the last board in the B
// list (`i > World.BoardCount`) asks
// `SidebarPromptYesNo('Add new board? ', false)` before appending
// (`SRC/EDITOR.PAS:790-792`). No reloads the current board; Yes appends and
// switches.
#[test]
fn add_new_board_from_the_switch_list_asks_first() {
    let mut editor = Editor::new_world();
    editor.append_board("Second").unwrap();
    editor.select_board(0).unwrap();
    let mut session = Session::new(&mut editor);
    session.open_switch_boards(&editor);
    let last = session.list.as_ref().unwrap().items.len() - 1;
    session.list.as_mut().unwrap().selected = last;
    session.handle_list_key(&mut editor, KeyCode::Enter);

    let (prompt, _) = session.prompt.as_ref().expect("prompt");
    let Prompt::YesNo(prompt) = prompt else {
        panic!("DOS asks 'Add new board?' before the title prompt");
    };
    assert_eq!(prompt.message, "Add new board? ");
    assert!(!prompt.default, "default is No");
}

// Reference: `TextWindowSelect` rewrites Esc to `#0`
// (`SRC/TXTWIND.PAS:363-366`), so `EditorSelectBoard`'s `KEY_ESCAPE` branch
// never runs and it returns `LinePos - 1` (`SRC/EDITOR.PAS:1105-1108`). For a
// passage, a non-"None" row stores that board in P3 and in the element default
// (`SRC/EDITOR.PAS:474-484`), then the accept branch copies the stat
// (`SRC/EDITOR.PAS:518-524`). Only the "None" row sets `InputKeyPressed :=
// KEY_ESCAPE` (`:485-487`), which makes the placement caller remove the new
// stat (`:880-882`). The port now accepts the highlighted row and keeps the
// new stat (`Session::accept_list_row`, DIV-183).
#[test]
fn esc_in_the_passage_picker_accepts_the_highlighted_board_and_keeps_the_new_stat() {
    let mut editor = Editor::new_world();
    editor.append_board("Second").unwrap();
    editor.select_board(0).unwrap();
    editor.copied_tile = crate::world::Tile {
        element: crate::engine::E_PASSAGE,
        color: 0x0F,
    };
    editor.copied_stat = Some(stat_template_default());
    editor.pattern = 6;
    editor.place_tile(5, 5);
    let stat_id = editor.board().stats.len() - 1;
    let mut session = Session::new(&mut editor);
    session.open_stat_editor(&mut editor, stat_id, true);
    assert_eq!(
        session.list.as_ref().map(|state| state.purpose),
        Some(ListPurpose::StatBoard(stat_id))
    );
    assert_eq!(
        session.list.as_ref().unwrap().selected,
        0,
        "the picker starts on the stat's P3 (0, shown as None)"
    );

    session.handle_list_key(&mut editor, KeyCode::Down);
    assert_eq!(session.list.as_ref().unwrap().selected, 1);
    session.handle_list_key(&mut editor, KeyCode::Esc);

    assert_eq!(
        editor.board().stats.len(),
        2,
        "DOS accepts the highlighted row and keeps the newly placed passage"
    );
    assert_eq!(editor.board().stats[stat_id].p3, 1);
    assert_eq!(
        editor.stat_settings(crate::engine::E_PASSAGE).p3,
        1,
        "the accepted row becomes the remembered element default"
    );
    assert_eq!(
        editor.copied_stat.as_ref().map(|stat| stat.p3),
        Some(1),
        "DOS copies the accepted stat"
    );
    assert!(session.stat.is_none());
}

// Reference: in the passage `P3` picker, a non-"None" row stores the board
// and accepts the stat (`SRC/EDITOR.PAS:470-484`, `518-524`); row 0 sets
// `InputKeyPressed := KEY_ESCAPE` (`:485-487`), so the placement caller removes
// the newly added stat (`:880-882`). `TextWindowSelect` rewrites Esc to accept
// (`SRC/TXTWIND.PAS:363-366`), so Esc on row 0 still takes the cancel path.
#[test]
fn esc_on_the_passage_none_row_cancels_the_new_stat() {
    let mut editor = Editor::new_world();
    editor.append_board("Second").unwrap();
    editor.select_board(0).unwrap();
    editor.copied_tile = crate::world::Tile {
        element: crate::engine::E_PASSAGE,
        color: 0x0F,
    };
    editor.copied_stat = Some(stat_template_default());
    editor.pattern = 6;
    editor.place_tile(5, 5);
    let stat_id = editor.board().stats.len() - 1;
    let mut session = Session::new(&mut editor);
    session.open_stat_editor(&mut editor, stat_id, true);
    assert_eq!(
        session.list.as_ref().map(|state| state.purpose),
        Some(ListPurpose::StatBoard(stat_id))
    );
    assert_eq!(session.list.as_ref().unwrap().selected, 0);

    session.handle_list_key(&mut editor, KeyCode::Esc);

    assert_eq!(
        editor.board().stats.len(),
        1,
        "DOS's None row cancels the placement and removes the new stat"
    );
    assert!(session.list.is_none());
    assert!(session.stat.is_none());
}

// `TextWindowSelect(state, false, false)` (`SRC/EDITOR.PAS:1103`), so a line
// starting with `!` is a hyperlink. Enter strips the `!`, searches for the
// matching `:` line case-insensitively, and moves the selection there
// (`SRC/TXTWIND.PAS:293-334`); it clears `InputKeyPressed`, so the window stays
// open for a second Enter. The B caller then switches to that board
// (`EDITOR.PAS:787-796`).
#[test]
fn board_list_enter_on_a_bang_link_jumps_to_the_colon_target() {
    let mut editor = Editor::new_world();
    editor.append_board("!Link").unwrap();
    editor.append_board(":Link").unwrap();
    editor.select_board(0).unwrap();
    let mut session = Session::new(&mut editor);
    session.open_switch_boards(&editor);
    session.handle_list_key(&mut editor, KeyCode::Down);
    assert_eq!(session.list.as_ref().unwrap().selected, 1);
    assert_eq!(session.list.as_ref().unwrap().items[1], "!Link");

    session.handle_list_key(&mut editor, KeyCode::Enter);

    assert_eq!(
        editor.board_index, 0,
        "the first Enter only follows the link; DOS keeps the board list open"
    );
    assert_eq!(
        session.list.as_ref().map(|state| state.selected),
        Some(2),
        "the selection moves to the :Link row"
    );

    session.handle_list_key(&mut editor, KeyCode::Enter);

    assert_eq!(
        editor.board_index, 2,
        "the second Enter accepts the :Link row and switches boards"
    );
}

// `TextWindowSelect` treats Shift+Left/Right as an accept with
// `InputShiftPressed` set; the leading-`!` branch runs first and clears the
// shift state, so the list stays open (`SRC/TXTWIND.PAS:291-334`, `362`).
#[test]
fn board_list_shift_accept_on_a_bang_link_keeps_the_list_open_in_dos() {
    let mut editor = Editor::new_world();
    editor.append_board("!Link").unwrap();
    editor.append_board(":Link").unwrap();
    editor.select_board(0).unwrap();
    let mut session = Session::new(&mut editor);
    session.open_switch_boards(&editor);
    session.handle_list_key(&mut editor, KeyCode::Down);
    assert_eq!(session.list.as_ref().unwrap().selected, 1);

    session.handle_key(
        &mut editor,
        KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT),
    );

    assert_eq!(
        editor.board_index, 0,
        "Shift+Right follows the link instead of accepting the ! row"
    );
    assert_eq!(
        session.list.as_ref().map(|state| state.selected),
        Some(2),
        "the selection moves to the :Link row"
    );
}

// A `!label` with no matching `:label` leaves `InputKeyPressed` set in DOS, so
// the Enter exits `TextWindowSelect` and `EditorSelectBoard` accepts the `!`
// row itself (`SRC/TXTWIND.PAS:316-334`, `362`).
#[test]
fn board_list_bang_link_without_a_target_accepts_its_own_row() {
    let mut editor = Editor::new_world();
    editor.append_board("!Missing").unwrap();
    editor.select_board(0).unwrap();
    let mut session = Session::new(&mut editor);
    session.open_switch_boards(&editor);
    session.handle_list_key(&mut editor, KeyCode::Down);
    assert_eq!(session.list.as_ref().unwrap().selected, 1);

    session.handle_list_key(&mut editor, KeyCode::Enter);

    assert_eq!(
        editor.board_index, 1,
        "an unmatched !label is accepted as a normal row"
    );
    assert!(session.list.is_none());
}

// Reference: when the selection moves onto a `!` line,
// `TextWindowSelect` replaces the title with
// `#174'Press ENTER for more info'#175` because `hyperlinkAsSelect` is false
// for the editor board list (`SRC/TXTWIND.PAS:353-357`, `SRC/EDITOR.PAS:1103`).
#[test]
fn board_list_shows_the_link_hint_on_a_bang_row() {
    let mut editor = Editor::new_world();
    editor.append_board("!Link").unwrap();
    editor.select_board(0).unwrap();
    let mut session = Session::new(&mut editor);
    session.open_switch_boards(&editor);
    session.handle_list_key(&mut editor, KeyCode::Down);

    let view = editor_text_window_view(&editor, &session).expect("board list view");
    assert!(
        view.title.contains("Press ENTER for more info"),
        "DOS replaces the list title with the link hint; got {:?}",
        view.title
    );
}

// Reference: `TextWindowDrawOpen` draws `state.Title` and `TextWindowSelect`
// replaces it with `#174'Press ENTER for more info'#175` only when
// `newLinePos <> LinePos` moves onto a `!` line (`SRC/TXTWIND.PAS:350-358`,
// RUNTIME-CONFIRMED against ZZT.EXE 3.2 on `BQUE.ZZT`'s `!;StArT BoARd`).
#[test]
fn board_list_keeps_title_on_initial_open_of_bang_board() {
    let mut editor = Editor::new_world();
    editor.append_board("!;StArT BoARd").unwrap();
    editor.select_board(1).unwrap();
    let mut session = Session::new(&mut editor);
    session.open_switch_boards(&editor);

    let initial = editor_text_window_view(&editor, &session).expect("board list view");
    assert_eq!(
        initial.title, "Switch boards",
        "initial open on a `!`-prefixed board must keep Switch boards"
    );

    session.handle_list_key(&mut editor, KeyCode::Up);
    session.handle_list_key(&mut editor, KeyCode::Down);
    let after_move = editor_text_window_view(&editor, &session).expect("board list view");
    assert!(
        after_move.title.contains("Press ENTER for more info"),
        "moving onto the `!` row replaces the title; got {:?}",
        after_move.title
    );
}

// F6. Reference: `EditorSelectBoard` uses `TextWindowSelect`
// (`SRC/EDITOR.PAS:1094-1103`), so PageDown moves by
// `TextWindowHeight - 4` = 14 (`SRC/TXTWIND.PAS:336-339`), keypad 2 is a Down
// delta (`SRC/INPUT.PAS:218-233`), and Shift+Left/Right accepts the highlighted
// row (`SRC/TXTWIND.PAS:291`, `362`).
#[test]
fn editor_board_list_supports_paging_keypad_and_shift_accept_in_dos() {
    let mut editor = Editor::new_world();
    for index in 0..39 {
        editor.append_board(&format!("Board {index}")).unwrap();
    }
    editor.select_board(0).unwrap();
    let mut session = Session::new(&mut editor);
    session.open_switch_boards(&editor);

    session.handle_key(&mut editor, KeyEvent::from(KeyCode::PageDown));
    assert_eq!(
        session.list.as_ref().unwrap().selected,
        14,
        "TextWindowSelect pages by TextWindowHeight - 4"
    );
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('2')));
    assert_eq!(
        session.list.as_ref().unwrap().selected,
        15,
        "InputUpdate maps keypad 2 to Down"
    );
    session.handle_key(
        &mut editor,
        KeyEvent::new(KeyCode::Left, KeyModifiers::SHIFT),
    );
    assert_eq!(
        editor.board_index, 15,
        "Shift+Left accepts the highlighted board in DOS"
    );
}

// Reference: in `TextEntry`, a printable key that
// `EditorPrepareModifyTile` refuses leaves the `InputUpdate` movement delta in
// place, so typing keypad `6` on the player moves the cursor right
// (`SRC/EDITOR.PAS:662-680`, `697-710`).
#[test]
fn text_entry_keypad_moves_the_cursor_on_the_player_in_dos() {
    let mut editor = Editor::new_world();
    editor.draw_mode = DrawMode::TextEntry;
    assert_eq!((editor.cursor_x, editor.cursor_y), (30, 12));
    let mut session = Session::new(&mut editor);
    session.handle_main_key(&mut editor, KeyEvent::from(KeyCode::Char('6')));
    assert_eq!(
        editor.cursor_x, 31,
        "DOS keeps the keypad 6 delta when the player tile cannot be modified"
    );
}

// Reference: a refused printable key that is not a movement key has no
// `InputUpdate` delta, so it does not move the cursor (`SRC/EDITOR.PAS:662-680`,
// `697-710`).
#[test]
fn text_entry_letter_on_the_player_does_not_move_in_dos() {
    let mut editor = Editor::new_world();
    editor.draw_mode = DrawMode::TextEntry;
    assert_eq!((editor.cursor_x, editor.cursor_y), (30, 12));
    let mut session = Session::new(&mut editor);
    session.handle_main_key(&mut editor, KeyEvent::from(KeyCode::Char('a')));
    assert_eq!((editor.cursor_x, editor.cursor_y), (30, 12));
}

// The editor also matches `KeyCode`; Ctrl+S is the BIOS
// control byte `#19`, not the `S` save command (`SRC/INPUT.PAS:217-234`).
#[test]
fn ctrl_s_does_not_open_the_editor_save_prompt_in_dos() {
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.handle_key(
        &mut editor,
        KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL),
    );
    assert!(
        session.prompt.is_none(),
        "Ctrl+S must not open the editor save prompt"
    );
}

// F6. Reference: `EditorEditBoardInfo` uses
// `TextWindowSelect(state, false, false)` (`SRC/EDITOR.PAS:297`), so keypad 2
// moves Down through the ten rows (`SRC/INPUT.PAS:218-233`,
// `SRC/TXTWIND.PAS:289-290`).
#[test]
fn board_info_supports_keypad_navigation_in_dos() {
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('I')));
    assert_eq!(session.board_info, Some(0));
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('2')));
    assert_eq!(
        session.board_info,
        Some(1),
        "InputUpdate maps keypad 2 to Down"
    );
    // `TextWindowSelect` pages by `TextWindowHeight - 4` = 14 and clamps to the
    // ten rows (`SRC/TXTWIND.PAS:336-339`).
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::PageDown));
    assert_eq!(session.board_info, Some(9));
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::PageUp));
    assert_eq!(session.board_info, Some(0));
    // Shift+letter does not set `InputShiftPressed`, so it is a no-op
    // (`SRC/INPUT.PAS:239-242`).
    session.handle_key(
        &mut editor,
        KeyEvent::new(KeyCode::Char('x'), KeyModifiers::SHIFT),
    );
    assert_eq!(session.board_info, Some(0));
}

// Reference: the `B` branch calls `BoardChange(i)`
// (`SRC/EDITOR.PAS:787-796`), which writes `E_PLAYER` with
// `ElementDefs[E_PLAYER].Color` into the tile at stat 0's position on the
// board being left before closing it (`SRC/GAME.PAS:270-276`;
// `ELEMENTS.PAS:1578-1579` sets the player color to `$1F`). The port's
// `select_board` now stamps the current board before switching
// (`src/editor/mod.rs::Editor::stamp_player_tile`).
#[test]
fn switching_boards_stamps_the_player_tile_on_the_board_being_left() {
    let mut editor = Editor::new_world();
    editor.append_board("Second").unwrap();
    editor.select_board(0).unwrap();
    let (x, y) = {
        let stat = &editor.board().stats[0];
        (stat.x, stat.y)
    };
    editor.set_tile(
        x as i16,
        y as i16,
        crate::world::Tile {
            element: crate::engine::E_EMPTY,
            color: 0x0E,
        },
    );

    let mut session = Session::new(&mut editor);
    session.open_switch_boards(&editor);
    assert_eq!(session.list.as_ref().unwrap().selected, 0);
    session.handle_list_key(&mut editor, KeyCode::Down);
    session.handle_list_key(&mut editor, KeyCode::Enter);
    assert_eq!(editor.board_index, 1);

    assert_eq!(
        editor.world.boards[0].tiles[(y - 1) as usize][(x - 1) as usize],
        crate::world::Tile {
            element: crate::engine::E_PLAYER,
            color: 0x1F,
        },
        "DOS stamps the white-on-blue player tile at stat 0 before leaving the board"
    );
}

// Reference: `EditorSelectBoard(ElementDefs[element].ParamBoardName, ...)`
// titles the stat board list (`SRC/EDITOR.PAS:474`).
#[test]
fn stat_board_list_uses_the_element_prompt_title() {
    let mut editor = Editor::new_world();
    editor.copied_tile = crate::world::Tile {
        element: crate::engine::E_PASSAGE,
        color: 0x0F,
    };
    editor.copied_stat = Some(stat_template_default());
    editor.pattern = 6;
    editor.place_tile(5, 5);
    let stat_id = editor.board().stats.len() - 1;
    let mut session = Session::new(&mut editor);
    session.open_board_list(&editor, ListPurpose::StatBoard(stat_id));
    assert_eq!(session.list.as_ref().unwrap().title, "Room thru passage?");
}

// `GameWorldLoad('.ZZT')` lists `*.ZZT` with the reference descriptions and
// an `Exit` entry in a "ZZT Worlds" text window (`SRC/GAME.PAS:829-871`).
#[test]
fn load_picker_lists_world_descriptions_and_exit() {
    let dir = temp_dir("load-picker-list");
    write_world(&dir, "TOWN.ZZT", false, false);
    write_world(&dir, "DEMO.ZZT", false, false);
    std::fs::write(dir.join("SAVED.SAV"), b"x").unwrap();
    std::fs::write(dir.join("NOTES.TXT"), b"x").unwrap();

    let mut editor = Editor::new_world();
    editor.path = Some(dir.join("CURRENT.ZZT"));
    let mut session = Session::new(&mut editor);
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('l')));

    let state = session.list.as_ref().expect("picker open");
    assert_eq!(state.purpose, ListPurpose::LoadWorld);
    assert_eq!(
        state.items,
        vec![
            "DEMO       Demo of the ZZT World Editor".to_string(),
            "TOWN       The Town of ZZT".to_string(),
            "Exit".to_string(),
        ]
    );
    let view = editor_text_window_view(&editor, &session).expect("text window");
    assert_eq!(view.title, "ZZT Worlds");
}

#[test]
fn load_picker_enter_queues_the_selected_world() {
    let dir = temp_dir("load-picker-select");
    write_world(&dir, "DEMO.ZZT", false, false);
    let town = write_world(&dir, "TOWN.ZZT", false, false);

    let mut editor = Editor::new_world();
    editor.path = Some(dir.join("CURRENT.ZZT"));
    let mut session = Session::new(&mut editor);
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('l')));
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Down));
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Enter));

    assert!(session.list.is_none());
    assert_eq!(session.take_pending_load(), Some(town));
}

#[test]
fn load_picker_exit_entry_cancels_without_loading() {
    let dir = temp_dir("load-picker-exit");
    write_world(&dir, "DEMO.ZZT", false, false);

    let mut editor = Editor::new_world();
    editor.path = Some(dir.join("CURRENT.ZZT"));
    let mut session = Session::new(&mut editor);
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('l')));
    let last = session.list.as_ref().unwrap().items.len() - 1;
    session.list.as_mut().unwrap().selected = last;
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Enter));

    assert!(session.list.is_none());
    assert!(session.take_pending_load().is_none());
}

#[test]
fn load_picker_escape_cancels_without_loading() {
    let dir = temp_dir("load-picker-escape");
    write_world(&dir, "DEMO.ZZT", false, false);

    let mut editor = Editor::new_world();
    editor.path = Some(dir.join("CURRENT.ZZT"));
    let mut session = Session::new(&mut editor);
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('l')));
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Esc));

    assert!(session.list.is_none());
    assert!(session.take_pending_load().is_none());
}

// `GameWorldLoad` honors `TextWindowRejected` (`SRC/GAME.PAS:862`), so Esc
// cancels the picker even when a non-Exit world is highlighted. The shared
// `TextWindowSelect` rewrite still runs the accept path with the row
// (`SRC/TXTWIND.PAS:363-366`); only the caller's flag decides.
#[test]
fn load_picker_esc_rejects_the_highlighted_world() {
    let dir = temp_dir("load-picker-esc-highlighted");
    write_world(&dir, "DEMO.ZZT", false, false);
    write_world(&dir, "TOWN.ZZT", false, false);

    let mut editor = Editor::new_world();
    editor.path = Some(dir.join("CURRENT.ZZT"));
    let mut session = Session::new(&mut editor);
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('l')));
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Down));
    assert_eq!(
        session.list.as_ref().unwrap().selected,
        1,
        "a non-Exit world is highlighted"
    );

    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Esc));

    assert!(session.list.is_none());
    assert!(
        session.take_pending_load().is_none(),
        "DOS honors TextWindowRejected instead of loading the highlighted world"
    );
}

#[test]
fn load_picker_missing_world_reports_the_load_error() {
    let dir = temp_dir("load-picker-missing");
    let path = write_world(&dir, "DEMO.ZZT", false, false);

    let mut editor = Editor::new_world();
    editor.path = Some(dir.join("CURRENT.ZZT"));
    let mut session = Session::new(&mut editor);
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('l')));
    std::fs::remove_file(&path).unwrap();
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Enter));

    let pending = session.take_pending_load().expect("pending load");
    let result = editor.load(&pending);
    session.finish_load(&pending, result);
    assert!(session.io_error, "missing world opens DisplayIOError");
    assert!(
        session.message.is_none(),
        "no port-only bottom-row notice on I/O error (R14-L8a)"
    );
}

#[test]
fn adding_a_neighbor_board_updates_the_source_board() {
    let mut editor = Editor::new_world();
    editor.append_board("Second").unwrap();
    editor.select_board(0).unwrap();
    let mut session = Session::new(&mut editor);
    let prompt = Prompt::String(StringPrompt::new(
        "Room's Title:",
        "Third",
        StringMode::Any,
        50,
    ));
    session.apply_prompt(
        &mut editor,
        prompt,
        PendingAction::NewBoardTitle(NewBoardPurpose::Neighbor(0)),
        None,
    );
    assert_eq!(editor.world.boards[0].info.neighbor_boards[0], 2);
    assert_eq!(editor.world.boards[2].info.neighbor_boards[0], 0);
    assert_eq!(session.board_info, None);
}

#[test]
fn adding_a_stat_board_updates_the_source_board_and_continues() {
    let mut editor = Editor::new_world();
    editor.append_board("Second").unwrap();
    editor.select_board(0).unwrap();
    editor.copied_tile = crate::world::Tile {
        element: crate::engine::E_PASSAGE,
        color: 0x0F,
    };
    editor.copied_stat = Some(stat_template_default());
    editor.pattern = 6;
    editor.place_tile(5, 5);
    let stat_id = editor.board().stats.len() - 1;
    let mut session = Session::new(&mut editor);
    session.open_stat_editor(&mut editor, stat_id, false);
    assert_eq!(
        session.list.as_ref().map(|state| state.purpose),
        Some(ListPurpose::StatBoard(stat_id))
    );

    let last = session.list.as_ref().unwrap().items.len() - 1;
    session.list.as_mut().unwrap().selected = last;
    session.handle_list_key(&mut editor, KeyCode::Enter);
    assert!(session.prompt.is_some());

    let prompt = Prompt::String(StringPrompt::new(
        "Room's Title:",
        "Third",
        StringMode::Any,
        50,
    ));
    session.apply_prompt(
        &mut editor,
        prompt,
        PendingAction::NewBoardTitle(NewBoardPurpose::StatBoard(stat_id)),
        None,
    );
    assert_eq!(editor.world.boards[0].stats[stat_id].p3, 2);
    // The new board starts with its player stat; the source stat keeps the
    // new board index.
    assert_eq!(editor.world.boards[2].stats[0].p3, 0);
    assert_eq!(
        editor.board_index, 2,
        "DOS's EditorAppendBoard leaves the editor on the new board"
    );
    // The board field was the only field; the stat is accepted and copied.
    assert!(session.stat.is_none());
    assert!(editor.copied_stat.is_some());
}

// Reference `EditorEditStatSettings` stores the selected
// board index in `P3` and `EditorAppendBoard` leaves the editor on the new
// board (`SRC/EDITOR.PAS:470-484`, `51-69`). The historical test name keeps the
// original reproduction label; the port now matches DOS instead of reselecting
// the source board (DIV-229 closed).
#[test]
fn adding_a_stat_board_stays_on_the_new_board_in_dos() {
    let mut editor = Editor::new_world();
    editor.append_board("Second").unwrap();
    editor.select_board(0).unwrap();
    editor.copied_tile = crate::world::Tile {
        element: crate::engine::E_PASSAGE,
        color: 0x0F,
    };
    editor.copied_stat = Some(stat_template_default());
    editor.pattern = 6;
    editor.place_tile(5, 5);
    let stat_id = editor.board().stats.len() - 1;
    let mut session = Session::new(&mut editor);
    session.open_stat_editor(&mut editor, stat_id, false);

    let last = session.list.as_ref().unwrap().items.len() - 1;
    session.list.as_mut().unwrap().selected = last;
    session.handle_list_key(&mut editor, KeyCode::Enter);

    let prompt = Prompt::String(StringPrompt::new(
        "Room's Title:",
        "Third",
        StringMode::Any,
        50,
    ));
    session.apply_prompt(
        &mut editor,
        prompt,
        PendingAction::NewBoardTitle(NewBoardPurpose::StatBoard(stat_id)),
        None,
    );

    assert_eq!(editor.world.boards[0].stats[stat_id].p3, 2);
    assert_eq!(
        editor.board_index, 2,
        "DOS's EditorAppendBoard leaves the editor on the new board (DIV-229)"
    );
}

// Reference `EditorAppendBoard` repeats `Room's Title:`
// until the name is non-empty (`SRC/EDITOR.PAS:63-65`); Esc in
// `PopupPromptString` returns an empty buffer, so the title cannot be
// cancelled. The port reopens the blank title prompt on Esc and keeps the
// pending stat edit (`src/editor/ui.rs`, `open_new_board_title`).
#[test]
fn esc_on_the_new_board_title_keeps_prompting_in_dos() {
    let mut editor = Editor::new_world();
    editor.copied_tile = crate::world::Tile {
        element: crate::engine::E_PASSAGE,
        color: 0x0F,
    };
    editor.copied_stat = Some(stat_template_default());
    editor.pattern = 6;
    editor.place_tile(5, 5);
    let stat_id = editor.board().stats.len() - 1;
    let mut session = Session::new(&mut editor);
    session.open_stat_editor(&mut editor, stat_id, true);

    let last = session.list.as_ref().unwrap().items.len() - 1;
    session.list.as_mut().unwrap().selected = last;
    session.handle_list_key(&mut editor, KeyCode::Enter);
    assert!(session.prompt.is_some());

    session.handle_prompt_key(&mut editor, KeyCode::Esc);

    assert!(
        session.prompt.is_some(),
        "DOS repeats the Room's Title prompt until it is non-empty"
    );
    assert!(session.stat.is_some());
}

// (board limit). Reference `EditorAppendBoard` does nothing
// when `BoardCount = MAX_BOARD`, and the stat field flow continues
// (`SRC/EDITOR.PAS:53`, `476-485`, `518-524`). The port's failed append leaves
// `session.stat` set with no prompt (`src/editor/ui.rs:810`).
#[test]
fn the_board_limit_completes_the_stat_edit_in_dos() {
    let mut editor = Editor::new_world();
    while editor.world.boards.len() <= crate::editor::MAX_BOARD {
        editor.append_board("B").unwrap();
    }
    editor.select_board(0).unwrap();
    editor.copied_tile = crate::world::Tile {
        element: crate::engine::E_PASSAGE,
        color: 0x0F,
    };
    editor.copied_stat = Some(stat_template_default());
    editor.pattern = 6;
    editor.place_tile(5, 5);
    let stat_id = editor.board().stats.len() - 1;
    let mut session = Session::new(&mut editor);
    session.open_stat_editor(&mut editor, stat_id, true);

    let last = session.list.as_ref().unwrap().items.len() - 1;
    session.list.as_mut().unwrap().selected = last;
    session.handle_list_key(&mut editor, KeyCode::Enter);

    let prompt = Prompt::String(StringPrompt::new(
        "Room's Title:",
        "Third",
        StringMode::Any,
        50,
    ));
    session.apply_prompt(
        &mut editor,
        prompt,
        PendingAction::NewBoardTitle(NewBoardPurpose::StatBoard(stat_id)),
        None,
    );

    assert!(
        session.stat.is_none(),
        "DOS's no-op append continues the stat field flow"
    );
    assert!(editor.copied_stat.is_some());
}

// Reference: `EditorEditStatSettings` draws a `SidebarPromptCharacter`
// strip for a parameter with `ParamTextName` and no sidebar row for the
// text field itself (`SRC/EDITOR.PAS:411-431`).
#[test]
fn stat_editor_panel_draws_reference_character_strip_without_text_or_done_rows() {
    let mut editor = Editor::new_world();
    editor.copied_tile = crate::world::Tile {
        element: crate::engine::E_OBJECT,
        color: 0x0F,
    };
    editor.copied_stat = Some(stat_template_default());
    editor.pattern = 6;
    editor.place_tile(5, 5);
    let stat_id = editor.board().stats.len() - 1;
    let mut session = Session::new(&mut editor);
    session.open_stat_editor(&mut editor, stat_id, true);
    let state = session.stat.as_ref().unwrap();
    let rows = stat_editor_sidebar_cells(&editor, state);

    let label: String = rows[9][3..]
        .iter()
        .map(|(character, _)| *character)
        .collect();
    assert!(label.starts_with("Character?"));
    assert_eq!(rows[10][8], (cp437_char(31), 0x1F));
    assert_eq!(rows[11][8].1, 0x1E);
    let all: String = rows
        .iter()
        .flat_map(|row| row.iter().map(|(character, _)| *character))
        .collect();
    assert!(!all.contains("Done"));
    assert!(!all.contains("Edit Program"));
}

// Reference: `SidebarPromptSlider` draws the label at `y`, the cursor at
// `y + 1`, and the bar at `y + 2`; `SidebarPromptChoice` draws the choices
// at `y + 2` (`SRC/GAME.PAS:458-540`).
#[test]
fn stat_editor_panel_draws_reference_sliders_and_bullet_choice() {
    let mut editor = Editor::new_world();
    editor.copied_tile = crate::world::Tile {
        element: crate::engine::E_TIGER,
        color: 0x0F,
    };
    editor.copied_stat = Some(stat_template_default());
    editor.pattern = 6;
    editor.place_tile(5, 5);
    let stat_id = editor.board().stats.len() - 1;
    editor.set_stat_p1(stat_id, 4);
    editor.set_stat_p2_full(stat_id, 0x80 | 3);
    let mut session = Session::new(&mut editor);
    session.open_stat_editor(&mut editor, stat_id, true);
    let state = session.stat.as_ref().unwrap();
    let rows = stat_editor_sidebar_cells(&editor, state);

    let p1_label: String = rows[9][3..]
        .iter()
        .map(|(character, _)| *character)
        .collect();
    let p1_bar: String = rows[11][3..]
        .iter()
        .map(|(character, _)| *character)
        .collect();
    assert!(p1_label.starts_with("Intelligence?"));
    assert!(p1_bar.starts_with("1....:....9"));
    assert_eq!(rows[10][3 + 4 + 1], (cp437_char(31), 0x1F));

    let p2_label: String = rows[13][3..]
        .iter()
        .map(|(character, _)| *character)
        .collect();
    let p2_bar: String = rows[15][3..]
        .iter()
        .map(|(character, _)| *character)
        .collect();
    assert!(p2_label.starts_with("Firing rate?"));
    assert!(p2_bar.starts_with("1....:....9"));
    assert_eq!(rows[14][3 + 3 + 1], (cp437_char(31), 0x1F));

    let bullet_label: String = rows[17][3..]
        .iter()
        .map(|(character, _)| *character)
        .collect();
    let bullet_choices: String = rows[19][3..]
        .iter()
        .map(|(character, _)| *character)
        .collect();
    assert!(bullet_label.starts_with("Firing type?"));
    assert!(bullet_choices.starts_with("Bullets Stars"));
    assert_eq!(rows[18][3 + "Bullets ".len()], (cp437_char(31), 0x1F));
}

// S8. Reference `SidebarPromptSlider` strips a trailing `;XY`
// range suffix from the label before drawing it (`SRC/GAME.PAS:463-470`).
#[test]
fn slime_slider_label_strips_the_range_suffix_in_dos() {
    let mut editor = Editor::new_world();
    editor.copied_tile = crate::world::Tile {
        element: crate::engine::E_SLIME,
        color: 0x0F,
    };
    editor.copied_stat = Some(stat_template_default());
    editor.pattern = 6;
    editor.place_tile(5, 5);
    let stat_id = editor.board().stats.len() - 1;
    let mut session = Session::new(&mut editor);
    session.open_stat_editor(&mut editor, stat_id, true);
    let state = session.stat.as_ref().unwrap();
    let rows = stat_editor_sidebar_cells(&editor, state);
    let label: String = rows[9][3..]
        .iter()
        .map(|(character, _)| *character)
        .collect();

    assert!(
        label.starts_with("Movement speed?") && !label.contains(';'),
        "DOS strips the ;FS suffix, got {label:?}"
    );
}

// S9. Reference `EditorEditStatSettings` redraws each selected
// field's label with `Integer(true) + $1E = $1F` and leaves it there, so fields
// already passed stay white (`SRC/GAME.PAS:430`, `472`, `506`).
#[test]
fn passed_stat_field_labels_stay_white_in_dos() {
    let mut editor = Editor::new_world();
    editor.copied_tile = crate::world::Tile {
        element: crate::engine::E_TIGER,
        color: 0x0F,
    };
    editor.copied_stat = Some(stat_template_default());
    editor.pattern = 6;
    editor.place_tile(5, 5);
    let stat_id = editor.board().stats.len() - 1;
    editor.set_stat_p1(stat_id, 4);
    editor.set_stat_p2_full(stat_id, 0x80 | 3);
    let mut session = Session::new(&mut editor);
    session.open_stat_editor(&mut editor, stat_id, false);
    // Accept P1 so the P2 prompt is active; P1's label was already passed.
    session.handle_prompt_key(&mut editor, KeyCode::Enter);
    let state = session.stat.as_ref().unwrap();
    let rows = stat_editor_sidebar_cells(&editor, state);

    assert_eq!(rows[9][3].1, 0x1F, "DOS leaves the passed P1 label at $1F");
}

// Reference: `EditorEditStat` runs each field prompt in order; accepting
// the last field copies the stat (`SRC/EDITOR.PAS:496-524`).
#[test]
fn stat_editor_sequential_prompts_keep_a_newly_added_stat() {
    let mut editor = Editor::new_world();
    editor.copied_tile = crate::world::Tile {
        element: crate::engine::E_OBJECT,
        color: 0x0F,
    };
    editor.copied_stat = Some(stat_template_default());
    editor.pattern = 6;
    editor.place_tile(5, 5);
    let stat_id = editor.board().stats.len() - 1;
    let stat_count = editor.board().stats.len();
    let mut session = Session::new(&mut editor);
    session.open_stat_editor(&mut editor, stat_id, true);

    // The object starts with `Character?`, then its text window.
    assert!(matches!(session.prompt, Some((Prompt::Character(_), _))));
    session.handle_prompt_key(&mut editor, KeyCode::Enter);
    assert!(session.text.is_some());
    session.handle_text_key(&mut editor, KeyEvent::from(KeyCode::Esc));

    assert!(session.stat.is_none());
    assert_eq!(editor.board().stats.len(), stat_count);
    assert_eq!(editor.board().stats[stat_id].x, 5);
    assert_eq!(editor.board().stats[stat_id].y, 5);
    // Accept copies the stat by ID, not by the current cursor position.
    assert!(editor.copied_stat.is_some());
    assert_eq!(editor.copied_tile.element, crate::engine::E_OBJECT);
    assert_eq!((editor.copied_x, editor.copied_y), (5, 5));
}

// Reference: `Esc` at any stat prompt sets `InputKeyPressed = KEY_ESCAPE`
// and removes the newly added stat (`SRC/EDITOR.PAS:518-524`, `881-882`).
#[test]
fn stat_editor_escape_removes_a_newly_added_stat() {
    let mut editor = Editor::new_world();
    editor.copied_tile = crate::world::Tile {
        element: crate::engine::E_OBJECT,
        color: 0x0F,
    };
    editor.copied_stat = Some(stat_template_default());
    editor.pattern = 6;
    editor.place_tile(5, 5);
    let stat_id = editor.board().stats.len() - 1;
    let stat_count = editor.board().stats.len();
    let mut session = Session::new(&mut editor);
    session.open_stat_editor(&mut editor, stat_id, true);
    session.handle_prompt_key(&mut editor, KeyCode::Esc);

    assert!(session.stat.is_none());
    assert_eq!(editor.board().stats.len(), stat_count - 1);
}

// Reference: `SidebarPromptSlider` takes `var value` and
// writes every change in place; Esc exits the repeat loop without restoring the
// original (`SRC/GAME.PAS:458-499`). `EditorEditStatSettings` copies P1/P2/Step
// into `World.EditorStatSettings` whenever the field was selected, without
// checking Esc (`SRC/EDITOR.PAS:411-468`). The sidebar prompts now keep the
// changed value on Esc, and `apply_stat_field_value` writes it into the stat and
// the element default before the cancelled stat editor closes.
#[test]
fn esc_in_an_existing_stat_prompt_keeps_the_changed_value_and_default() {
    let mut editor = Editor::new_world();
    editor.copied_tile = crate::world::Tile {
        element: crate::engine::E_TIGER,
        color: 0x0F,
    };
    editor.copied_stat = Some(stat_template_default());
    editor.pattern = 6;
    editor.place_tile(5, 5);
    let stat_id = editor.board().stats.len() - 1;
    editor.set_stat_p1(stat_id, 4);
    let mut session = Session::new(&mut editor);
    session.open_stat_editor(&mut editor, stat_id, false);

    session.handle_prompt_key(&mut editor, KeyCode::Right);
    session.handle_prompt_key(&mut editor, KeyCode::Esc);

    assert_eq!(
        (
            editor.board().stats[stat_id].p1,
            editor.stat_settings(crate::engine::E_TIGER).p1,
        ),
        (5, 5),
        "DOS keeps the changed P1 and copies it into the element default"
    );
}

// Reference `EditorEditStat` runs the read-only
// `EditorEditStatSettings(false)` pass first, and `SidebarPromptDirection`
// writes the normalized `NeighborDelta` into `StepX/StepY` even when the
// prompt is not editable (`SRC/EDITOR.PAS:515`, `SRC/GAME.PAS:542-557`).
// Opening a pusher with step (0,0) and pressing Esc therefore leaves it facing
// east in DOS. The port writes the step only on Accept
// (`src/editor/ui.rs:925-929`).
#[test]
fn opening_a_zero_step_pusher_and_escaping_normalizes_to_east_in_dos() {
    let mut editor = Editor::new_world();
    editor.copied_tile = crate::world::Tile {
        element: crate::engine::E_PUSHER,
        color: 0x0F,
    };
    editor.copied_stat = Some(stat_template_default());
    editor.pattern = 6;
    editor.place_tile(5, 5);
    let stat_id = editor.board().stats.len() - 1;
    editor.set_stat_direction(stat_id, 0, 0);
    editor.cursor_x = 5;
    editor.cursor_y = 5;
    let mut session = Session::new(&mut editor);
    session.open_stat_editor(&mut editor, stat_id, false);
    assert!(matches!(session.prompt, Some((Prompt::Direction(_), _))));

    session.handle_prompt_key(&mut editor, KeyCode::Esc);

    assert_eq!(
        (
            editor.board().stats[stat_id].step_x,
            editor.board().stats[stat_id].step_y,
        ),
        (1, 0),
        "DOS's read-only direction pass normalizes (0,0) to east"
    );
}

// Reference: `EditorEditStat` runs the read-only
// `EditorEditStatSettings(false)` pass before the selected pass
// (`SRC/EDITOR.PAS:515-516`). `SidebarPromptDirection` writes the normalized
// `NeighborDelta` back even when the prompt is not editable
// (`SRC/GAME.PAS:542-557`), so a duplicator's (0,0) source step is already east
// while the first interactive prompt (P2) is open.
#[test]
fn opening_a_stat_normalizes_the_direction_before_the_first_prompt() {
    let mut editor = Editor::new_world();
    editor.copied_tile = crate::world::Tile {
        element: crate::engine::E_DUPLICATOR,
        color: 0x0F,
    };
    editor.copied_stat = Some(stat_template_default());
    editor.pattern = 6;
    editor.place_tile(5, 5);
    let stat_id = editor.board().stats.len() - 1;
    editor.set_stat_direction(stat_id, 0, 0);
    let mut session = Session::new(&mut editor);
    session.open_stat_editor(&mut editor, stat_id, false);

    assert!(
        matches!(session.prompt, Some((Prompt::Slider(_), _))),
        "the duplicator opens on its P2 slider"
    );
    assert_eq!(
        (
            editor.board().stats[stat_id].step_x,
            editor.board().stats[stat_id].step_y,
        ),
        (1, 0),
        "the read-only pass normalizes the step before the first prompt"
    );
}

// Reference `EditorEditStat` sets `wasModified := true`
// unconditionally when a stat is opened (`SRC/EDITOR.PAS:501`), even for stat 0
// and Esc. The port sets it only when a field is accepted.
#[test]
fn opening_a_stat_marks_the_world_modified_in_dos() {
    let mut editor = Editor::new_world();
    editor.was_modified = false;
    editor.cursor_x = 30;
    editor.cursor_y = 12;
    let mut session = Session::new(&mut editor);
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Enter));

    assert!(
        editor.was_modified,
        "DOS's EditorEditStat sets wasModified unconditionally"
    );
}

// Reference: `TextWindowEdit` draws the selected row with the reference
// arrows and the `$70` cursor at `TextWindowX + 3 + charPos`
// (`SRC/TXTWIND.PAS:410-419`).
#[test]
fn text_editor_window_draws_the_reference_cursor() {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    let mut window = TextWindow::from_data(b"@end\r");
    window.char_pos = 2;
    session.text = Some(TextEditorState {
        window_id: next_text_window_id(),
        target: TextTarget::Stat(0),
        title: "Test".to_string(),
        window,
    });
    let options = RenderOptions::default();
    let backend = TestBackend::new(80, 25);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| draw(frame, &editor, &session, options, false, true))
        .expect("draw");
    let buffer = terminal.backend().buffer();

    // The selected row is centered in the 15-row content area.
    let cursor_x = crate::tui::text_window::X + 4 + 2;
    let cursor_y = crate::tui::text_window::Y + 10;
    let cursor = buffer.cell((cursor_x, cursor_y)).expect("cursor cell");
    assert_eq!(cursor.symbol(), "n");
    // `$70` is black on light gray.
    assert_eq!(cursor.style().fg, Some(crate::tui::render::dos_color(0)));
    assert_eq!(cursor.style().bg, Some(crate::tui::render::dos_color(7)));
    assert_eq!(
        buffer.cell((5 + 2, 3 + 10)).expect("left arrow").symbol(),
        "»"
    );
    assert_eq!(
        buffer.cell((5 + 46, 3 + 10)).expect("right arrow").symbol(),
        "«"
    );
}

// `TextWindowDrawLine` fills the selected inner row with `$1C`, then
// writes the line text with `$1E` (`TXTWIND.PAS:155-160`).
#[test]
fn text_editor_window_fills_the_row_background() {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.text = Some(TextEditorState {
        window_id: next_text_window_id(),
        target: TextTarget::Stat(0),
        title: "Test".to_string(),
        window: TextWindow::from_data(b"hello\r"),
    });
    let options = RenderOptions::default();
    let backend = TestBackend::new(80, 25);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| draw(frame, &editor, &session, options, false, true))
        .expect("draw");
    let buffer = terminal.backend().buffer();
    let trailing = buffer
        .cell((
            crate::tui::text_window::X + 12,
            crate::tui::text_window::Y + 10,
        ))
        .expect("content cell");
    // Selected-row blanks past the text use `$1C` (light red on blue); the
    // text itself would use `$1E` (`SRC/TXTWIND.PAS:155-160`).
    assert_eq!(trailing.style().fg, Some(crate::tui::render::dos_color(12)));
    assert_eq!(trailing.style().bg, Some(crate::tui::render::dos_color(1)));
}

// Reference: `TextWindowDrawLine` writes up to 50 characters at
// `TextWindowX + 4`, overwriting the right border and the cells beyond it
// (`SRC/TXTWIND.PAS:160`, `185-187`).
#[test]
fn text_editor_window_overflows_the_frame_like_the_reference() {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.text = Some(TextEditorState {
        window_id: next_text_window_id(),
        target: TextTarget::Stat(0),
        title: "Test".to_string(),
        window: TextWindow::from_data(&[b'X'; 50]),
    });
    let options = RenderOptions::default();
    let backend = TestBackend::new(80, 25);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| draw(frame, &editor, &session, options, false, true))
        .expect("draw");
    let buffer = terminal.backend().buffer();

    let x = crate::tui::text_window::X;
    let y = crate::tui::text_window::Y + 10;
    for column in [4, 47, 48, 49, 53] {
        assert_eq!(
            buffer.cell((x + column, y)).expect("line cell").symbol(),
            "X",
            "column {column} should carry the long line"
        );
    }
    assert_ne!(buffer.cell((x + 54, y)).expect("board cell").symbol(), "X");
}

// Reference: `EditorOpenEditTextWindow` clears the sidebar and writes the
// edit hints at columns 61/64, with the insert indicator at `(77, 14)`
// (`SRC/EDITOR.PAS:1003-1019`, `SRC/TXTWIND.PAS:405-408`).
#[test]
fn text_editor_window_draws_the_reference_edit_hints() {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.text = Some(TextEditorState {
        window_id: next_text_window_id(),
        target: TextTarget::Stat(0),
        title: "Test".to_string(),
        window: TextWindow::from_data(b"hello\r"),
    });
    let options = RenderOptions::default();
    let backend = TestBackend::new(80, 25);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| draw(frame, &editor, &session, options, false, true))
        .expect("draw");
    let buffer = terminal.backend().buffer();

    let row = |y: u16, start: u16, end: u16| -> String {
        (start..end)
            .map(|x| buffer.cell((x, y)).expect("sidebar cell").symbol())
            .collect()
    };
    assert_eq!(row(4, 61, 69), " Return ");
    assert_eq!(row(5, 64, 76), " Insert line");
    assert_eq!(row(7, 61, 69), " Ctrl-Y ");
    assert_eq!(row(8, 64, 76), " Delete line");
    assert_eq!(row(10, 61, 74), " Cursor keys ");
    assert_eq!(row(11, 64, 76), " Move cursor");
    assert_eq!(row(13, 61, 69), " Insert ");
    assert_eq!(row(14, 64, 77), " Insert mode:");
    assert_eq!(row(14, 77, 80), "on ");
    assert_eq!(row(16, 61, 69), " Delete ");
    assert_eq!(row(17, 64, 76), " Delete char");
    assert_eq!(row(19, 61, 69), " Escape ");
    assert_eq!(row(20, 64, 76), " Exit editor");
}

// ADR 0031: the editor follows the session monochrome mode for the board,
// sidebar, message line, and modal frame.
#[test]
fn editor_draws_monochrome_board_sidebar_message_and_modal() {
    use crate::tui::render::VideoMode;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::style::Color;

    let mut editor = Editor::new_world();
    editor.board_mut().name = PascalString::new("Test");
    let mut session = Session::new(&mut editor);
    session.set_message("Hi");
    let options = RenderOptions::portable(VideoMode::Monochrome);
    let backend = TestBackend::new(80, 25);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| draw(frame, &editor, &session, options, false, true))
        .expect("draw");
    let buffer = terminal.backend().buffer();

    // `$11` sidebar border -> light gray on black.
    let border = buffer.cell((60, 0)).expect("sidebar border");
    assert_eq!(border.style().fg, Some(Color::Rgb(170, 170, 170)));
    assert_eq!(border.style().bg, Some(Color::Rgb(0, 0, 0)));

    // Message line `$E0` -> black on light gray.
    let message = buffer.cell((0, 24)).expect("message cell");
    assert_eq!(message.style().fg, Some(Color::Rgb(0, 0, 0)));
    assert_eq!(message.style().bg, Some(Color::Rgb(170, 170, 170)));

    // `H` opens the reference text window at (5, 3) (`ZZT.PAS:160`), not a
    // centered modal. The frame is `$0F` -> white on black.
    session.help = true;
    terminal
        .draw(|frame| draw(frame, &editor, &session, options, false, true))
        .expect("draw text window");
    let buffer = terminal.backend().buffer();
    let border = buffer
        .cell((crate::tui::text_window::X, crate::tui::text_window::Y))
        .expect("text-window border");
    assert_eq!(border.style().fg, Some(Color::Rgb(255, 255, 255)));
    assert_eq!(border.style().bg, Some(Color::Rgb(0, 0, 0)));
    // Inner blanks are `$1E` -> light gray on black.
    let blank = buffer
        .cell((
            crate::tui::text_window::X + 2,
            crate::tui::text_window::Y + 3,
        ))
        .expect("text-window blank");
    // `$1E` maps through `bw_attribute` to white on light gray.
    assert_eq!(blank.style().fg, Some(Color::Rgb(255, 255, 255)));
    assert_eq!(blank.style().bg, Some(Color::Rgb(170, 170, 170)));
}

// Reference: `SidebarPromptYesNo` writes the message at `(63, 5)` and the
// blinking underscore after it (`SRC/GAME.PAS:611-617`).
#[test]
fn sidebar_yes_no_prompt_uses_the_reference_row() {
    let prompt = Prompt::YesNo(YesNoPrompt::new("Clear board? ", false));
    let rows = prompt.sidebar_cells();
    let text: String = rows[2].iter().map(|(character, _)| *character).collect();
    assert!(text.contains("Clear board?"));
    // `SidebarClearLine` keeps the `#179` border at column 60.
    assert_eq!(rows[2][0], ('│', 0x11));
    assert_eq!(rows[2][3], ('C', 0x1F));
    assert_eq!(rows[2][3 + "Clear board? ".len()], ('_', 0x9E));
}

// Reference: `SidebarPromptChoice` writes the label at row `y`, choices at
// `y + 2`, and the cursor at `y + 1` (`SRC/GAME.PAS:501-540`).
#[test]
fn sidebar_choice_prompt_uses_the_reference_rows() {
    let prompt = Prompt::Choice(ChoicePrompt::new(
        "Transfer board:",
        ["Import", "Export"],
        1,
    ));
    let rows = prompt.sidebar_cells();
    let label: String = rows[0].iter().map(|(character, _)| *character).collect();
    let choices: String = rows[2].iter().map(|(character, _)| *character).collect();
    assert!(label.contains("Transfer board:"));
    assert_eq!(rows[0][3].1, 0x1F);
    assert!(choices.contains("Import Export"));
    assert_eq!(rows[1][3 + "Import ".len()], (cp437_char(31), 0x9F));
}

// Reference: `SidebarPromptSlider` writes the label at `y`, the cursor at
// `y + 1`, and the bar at `y + 2` (`SRC/GAME.PAS:458-499`).
#[test]
fn sidebar_slider_prompt_uses_the_reference_rows() {
    let prompt = Prompt::Slider(SliderPrompt::new("P1", 4, '1', '9'));
    let rows = prompt.sidebar_cells();
    let label: String = rows[0].iter().map(|(character, _)| *character).collect();
    let bar: String = rows[2].iter().map(|(character, _)| *character).collect();
    assert!(label.contains("P1"));
    assert_eq!(rows[0][3].1, 0x1F);
    assert!(bar.contains("1....:....9"));
    assert_eq!(rows[1][3 + 4 + 1], (cp437_char(31), 0x9F));
}

// Reference: `SidebarPromptDirection` uses the arrow choices
// (`SRC/GAME.PAS:542-557`).
#[test]
fn sidebar_direction_prompt_uses_the_reference_rows() {
    let prompt = Prompt::Direction(DirectionPrompt::new("Direction", 0, 1));
    let rows = prompt.sidebar_cells();
    let label: String = rows[0].iter().map(|(character, _)| *character).collect();
    let arrows: String = rows[2].iter().map(|(character, _)| *character).collect();
    assert!(label.contains("Direction"));
    assert_eq!(rows[0][3].1, 0x1F);
    assert!(arrows.contains(&cp437_char(24).to_string()));
    assert_eq!(rows[1][5], (cp437_char(31), 0x9F));
}

// Reference: `SidebarPromptCharacter` shows the character strip and the
// cursor at the center (`SRC/GAME.PAS:427-456`).
#[test]
fn sidebar_character_prompt_uses_the_reference_rows() {
    let prompt = Prompt::Character(CharacterPrompt::new("Char", b'A'));
    let rows = prompt.sidebar_cells();
    assert_eq!(rows[0][3].1, 0x1F);
    assert_eq!(rows[2][8].0, 'A');
    assert_eq!(rows[1][8], (cp437_char(31), 0x9F));
}

// Reference: `F1`/`F2`/`F3` clear only sidebar rows 3..20; the header stays
// (`SRC/EDITOR.PAS:808-842`).
#[test]
fn category_panel_preserves_the_sidebar_header() {
    use crate::tui::render::VideoMode;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.open_category(super::super::CATEGORY_ITEM);
    let options = RenderOptions::portable(VideoMode::Color);
    let backend = TestBackend::new(80, 25);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| draw(frame, &editor, &session, options, false, true))
        .expect("draw");
    let buffer = terminal.backend().buffer();
    assert_eq!(buffer.cell((64, 1)).expect("header").symbol(), "Z");
}

#[test]
fn sidebar_prompt_is_drawn_in_the_sidebar_not_a_modal() {
    use crate::tui::render::VideoMode;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.open_yes_no("Clear board? ", false, PendingAction::ConfirmClearBoard);
    let options = RenderOptions::portable(VideoMode::Color);
    let backend = TestBackend::new(80, 25);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| draw(frame, &editor, &session, options, false, true))
        .expect("draw");
    let buffer = terminal.backend().buffer();
    let message: String = (63..80)
        .map(|x| buffer.cell((x, 5)).expect("sidebar cell").symbol())
        .collect();
    assert!(message.contains("Clear board?"));
    // The old centered modal started at column 15; the board is still drawn
    // there now.
    assert_ne!(buffer.cell((15, 5)).expect("board cell").symbol(), "┌");
}

// Reference: `PopupPromptString` writes the popup frame and question with
// `$4F` and calls `PromptString(10, 22, $4F, $4E, ...)` so the input row is
// `$4E` (`SRC/GAME.PAS:1059-1067`). `PromptString` fills the input row with
// `color` and the arrow row above it with `arrowColor`
// (`SRC/GAME.PAS:559-575`).
#[test]
fn editor_board_title_popup_uses_the_reference_popup_colors() {
    use crate::tui::render::VideoMode;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::style::Color;

    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.open_title("New title for board:", PendingAction::BoardTitle);
    let options = RenderOptions::portable(VideoMode::Color);
    let backend = TestBackend::new(80, 25);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| draw(frame, &editor, &session, options, false, true))
        .expect("draw");
    let buffer = terminal.backend().buffer();

    // `PopupPromptString` draws a 49-column text-window frame at screen
    // (3, 18)..(3, 23) (`SRC/GAME.PAS:1059-1064`); `$4F` is white on CGA red.
    let frame = buffer.cell((3, 18)).expect("popup frame");
    assert_eq!(frame.style().fg, Some(Color::Rgb(255, 255, 255)));
    assert_eq!(frame.style().bg, Some(Color::Rgb(170, 0, 0)));

    // The question is centered on row 19 with the `$4F` frame color
    // (`SRC/GAME.PAS:1065`). `New title for board:` starts at column 19.
    let question = buffer.cell((19, 19)).expect("question cell");
    assert_eq!(question.symbol(), "N");
    assert_eq!(question.style().fg, Some(Color::Rgb(255, 255, 255)));
    assert_eq!(question.style().bg, Some(Color::Rgb(170, 0, 0)));

    // `PromptString(10, 22, $4F, $4E, ...)` (`SRC/GAME.PAS:1067`): the arrow
    // row at (10, 21) is `$4F` and the input row at (10, 22) is `$4E` (yellow
    // on CGA red), not `$0F`.
    let arrow = buffer.cell((10, 21)).expect("arrow cell");
    assert_eq!(arrow.symbol(), cp437_char(31).to_string());
    assert_eq!(arrow.style().fg, Some(Color::Rgb(255, 255, 255)));
    assert_eq!(arrow.style().bg, Some(Color::Rgb(170, 0, 0)));

    let input = buffer.cell((10, 22)).expect("input cell");
    assert_eq!(input.symbol(), " ");
    assert_eq!(input.style().fg, Some(Color::Rgb(255, 255, 85)));
    assert_eq!(input.style().bg, Some(Color::Rgb(170, 0, 0)));
}

#[test]
fn board_info_lines_match_the_reference_menu() {
    let editor = Editor::new_world();
    let lines = board_info_lines(&editor);
    assert_eq!(lines.len(), 10);
    assert!(lines[0].starts_with("         Title:"));
    assert!(lines[1].starts_with("      Can fire:"));
    assert!(lines[2].starts_with(" Board is dark:"));
    assert!(lines[7].starts_with("Re-enter when zapped:"));
    assert!(lines[8].starts_with("  Time limit"));
    assert_eq!(lines[9], "          Quit!");
}

// Reference: `EditorAskSaveChanged` leaves `KEY_ESCAPE` set, and the caller
// cancels the quit/load/new-world (`SRC/EDITOR.PAS:733-735`, `773-777`,
// `926-933`). `N` proceeds without saving.
#[test]
fn escape_in_save_first_cancels_the_flow() {
    let mut editor = Editor::new_world();
    editor.was_modified = true;
    let mut session = Session::new(&mut editor);
    session.request_quit(&mut editor);
    assert!(session.prompt.is_some());
    session.handle_prompt_key(&mut editor, KeyCode::Esc);
    assert!(!session.quit);
}

#[test]
fn no_in_save_first_still_performs_the_flow() {
    let mut editor = Editor::new_world();
    editor.was_modified = true;
    let mut session = Session::new(&mut editor);
    session.request_quit(&mut editor);
    session.handle_prompt_key(&mut editor, KeyCode::Char('n'));
    assert!(session.quit);
}

#[test]
fn escape_in_the_save_prompt_cancels_the_flow() {
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.open_save_prompt(&editor, Flow::Quit);
    session.handle_prompt_key(&mut editor, KeyCode::Esc);
    assert!(!session.quit);
}

// Reference: editing the title keeps the info window open under
// `PopupPromptString` and closes it after the prompt returns
// (`SRC/EDITOR.PAS:299-306`).
#[test]
fn board_info_title_closes_the_info_window() {
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.board_info = Some(0);
    session.handle_board_info_key(&mut editor, KeyCode::Enter);
    assert!(session.prompt.is_some());
    assert_eq!(
        session.board_info,
        Some(0),
        "the Board Info window stays open while the title popup is drawn over it"
    );
    session.handle_prompt_key(&mut editor, KeyCode::Enter);
    assert_eq!(session.board_info, None);
}

// Reference: `F1`/`F2`/`F3` start at sidebar row 3, add a heading row, then
// one row per element (`SRC/EDITOR.PAS:817-840`).
#[test]
fn category_panel_lists_headings_and_elements() {
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.open_category(super::super::CATEGORY_ITEM);
    let state = session.category.as_ref().unwrap();
    let rows = category_sidebar_cells(state, editor.color, true);
    let heading: String = rows[4][5..]
        .iter()
        .map(|(character, _)| *character)
        .collect();
    let first: String = rows[5][5..]
        .iter()
        .map(|(character, _)| *character)
        .collect();
    assert!(heading.starts_with("Items:"));
    assert!(first.starts_with("Player"));
    assert_eq!(rows[5][5].1, 0x1F);
    assert_eq!(rows[5][2], ('Z', 0x70));
}

// Reference: `EditorDrawSidebar` colors a category-menu glyph from
// `cursorColor` for choice-colored elements (`SRC/EDITOR.PAS:828-838`), so
// changing the paint color with `C` updates the preview.
#[test]
fn category_menu_glyph_follows_the_paint_color() {
    let state = CategoryState {
        elements: vec![crate::engine::E_DOOR],
    };
    assert_eq!(category_sidebar_cells(&state, 0x0E, true)[3][18].1, 0x6F);
    assert_eq!(category_sidebar_cells(&state, 0x0C, true)[3][18].1, 0x4F);
}

// Reference `InitElementsEditor` overrides the Invisible
// element's character to CP437 #176 (`SRC/ELEMENTS.PAS:1952-1958`), and the
// category menu draws `ElementDefs[].Character` (`SRC/EDITOR.PAS:838`).
#[test]
fn terrain_menu_shows_the_invisible_glyph_as_176_in_dos() {
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.open_category(super::super::CATEGORY_TERRAIN);
    let state = session.category.as_ref().unwrap();
    let rows = category_sidebar_cells(state, editor.color, true);
    let row = rows
        .iter()
        .position(|row| {
            row[5..]
                .iter()
                .map(|(character, _)| *character)
                .collect::<String>()
                .starts_with("Invisible")
        })
        .expect("Invisible row");

    assert_eq!(
        rows[row][18].0,
        cp437_char(176),
        "DOS's InitElementsEditor overrides the Invisible glyph to #176"
    );
}

// Reference: `EditorGetBoardName` returns the stored name, which can be
// empty (`SRC/EDITOR.PAS:1071-1085`).
#[test]
fn board_names_return_the_stored_name_and_none() {
    let mut editor = Editor::new_world();
    editor.board_mut().name = PascalString::new("");
    assert_eq!(board_name(&editor, 0, false), "");
    assert_eq!(board_name(&editor, 0, true), "None");
}

// Reference `EditorGetBoardName` reads
// `World.BoardData[P3]` for an out-of-range P3 (`SRC/EDITOR.PAS:1081-1083`),
// which is an undefined out-of-bounds read. The port returns "None" safely
// (`src/editor/ui.rs:1582-1601`).
#[test]
fn board_name_returns_none_for_an_out_of_range_index() {
    let editor = Editor::new_world();
    assert_eq!(board_name(&editor, 99, true), "None");
}

// Reference: `EditorTransferBoard` starts on `Export`
// (`SRC/EDITOR.PAS:528-535`).
#[test]
fn transfer_key_opens_the_import_export_choice() {
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.handle_main_key(&mut editor, KeyEvent::from(KeyCode::Char('T')));
    let Some((Prompt::Choice(choice), PendingAction::TransferBoard)) = session.prompt.as_ref()
    else {
        panic!("T should open the transfer choice");
    };
    assert_eq!(choice.choices, vec!["Import", "Export"]);
    assert_eq!(choice.selected, 1);
}

// Reference: `EditorTransferBoard` shows no status notice on a successful
// export or import (`SRC/EDITOR.PAS:528-586`, DIV-240).
#[test]
fn successful_board_transfer_shows_no_notice_in_dos() {
    let dir = temp_dir("transfer-silent");
    let mut editor = Editor::new_world();
    editor.working_directory = Some(dir.clone());
    let mut session = Session::new(&mut editor);

    // Export (default choice 1).
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('T')));
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Enter));
    for ch in "SILENT".chars() {
        session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char(ch)));
    }
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Enter));
    assert!(session.message.is_none(), "export shows no success notice");
    assert!(!session.io_error);
    assert!(dir.join("SILENT.BRD").exists());

    // Import (choice 0 via Left).
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('T')));
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Left));
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Enter));
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Enter));
    assert!(session.message.is_none(), "import shows no success notice");
    assert!(!session.io_error);

    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `!` opens `EditorEditHelpFile` (`SRC/EDITOR.PAS:902-905`).
#[test]
fn help_key_opens_the_hlp_prompt() {
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.handle_main_key(&mut editor, KeyEvent::from(KeyCode::Char('!')));
    let Some((Prompt::String(prompt), PendingAction::EditHelp)) = session.prompt.as_ref() else {
        panic!("! should open the help-file prompt");
    };
    assert_eq!(prompt.label, "File to edit");
    assert_eq!(prompt.extension, ".HLP");
    assert_eq!(prompt.mode, StringMode::Alphanumeric);
}

// Reference: `EditorEditHelpFile` saves on Escape through
// `TextWindowSaveFile` (`SRC/EDITOR.PAS:1021-1037`,
// `SRC/TXTWIND.PAS:600-617`).
#[test]
fn help_prompt_saves_on_escape() {
    let dir = std::env::temp_dir().join(format!(
        "zzt-port-editor-ui-help-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let mut editor = Editor::new_world();
    editor.path = Some(dir.join("DEMO.ZZT"));
    editor.working_directory = Some(dir.clone());
    let mut session = Session::new(&mut editor);

    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('!')));
    for character in "NEW".chars() {
        session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char(character)));
    }
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Enter));
    let state = session.text.as_ref().expect("help window should open");
    assert_eq!(state.title, "Editing NEW");

    for character in "HELP".chars() {
        session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char(character)));
    }
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Esc));
    assert!(session.text.is_none());
    assert_eq!(std::fs::read(dir.join("NEW.HLP")).unwrap(), b"HELP\r\n");

    let _ = std::fs::remove_dir_all(&dir);
}

// F5. Reference: `H` calls `TextWindowDisplayFile` with
// `TextWindowSelect(state, false, true)` (`SRC/EDITOR.PAS:896-898`,
// `SRC/TXTWIND.PAS:619-632`), which follows `!label` links to their `:label`
// and keeps the window open (`SRC/TXTWIND.PAS:313-334`).
#[test]
fn editor_help_follows_a_link_in_dos() {
    let dir = temp_dir("help-link");
    std::fs::write(dir.join("editor.hlp"), b"!lbl;go\r:lbl\rplain\r").unwrap();
    let mut editor = Editor::new_world();
    editor.path = Some(dir.join("WORLD.ZZT"));
    let mut session = Session::new(&mut editor);
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('h')));
    assert!(session.help);
    assert_eq!(session.help_lines, vec!["!lbl;go", ":lbl", "plain"]);

    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Enter));
    assert!(
        session.help,
        "DOS keeps the file viewer open after a :label jump"
    );
    assert_eq!(session.help_selected, 1);
    let _ = std::fs::remove_dir_all(&dir);
}

// F5. Reference: the file viewer maps keypad 8/2 to the vertical
// delta in `InputUpdate` (`SRC/INPUT.PAS:218-233`) and replaces the title with
// `#174'Press ENTER for more info'#175` when the selected line is a `!` link
// (`SRC/TXTWIND.PAS:350-358`).
#[test]
fn editor_help_uses_the_file_viewer_keys_and_hint_in_dos() {
    let dir = temp_dir("help-keys");
    std::fs::write(dir.join("editor.hlp"), b"!lbl;go\r:lbl\rplain\r").unwrap();
    let mut editor = Editor::new_world();
    editor.path = Some(dir.join("WORLD.ZZT"));
    let mut session = Session::new(&mut editor);
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('h')));
    assert!(session.help);

    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('2')));
    assert_eq!(
        session.help_selected, 1,
        "InputUpdate maps keypad 2 to Down"
    );
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Up));
    let view = editor_text_window_view(&editor, &session).expect("help view");
    assert!(
        view.title.contains("Press ENTER for more info"),
        "DOS replaces the title with the link hint; got {:?}",
        view.title
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// DIV-047: the file viewer closes only on Esc, Enter, or Shift
// (`SRC/TXTWIND.PAS:362`); a plain letter, including `Q`, stays open.
#[test]
fn editor_help_ignores_q_in_dos() {
    let dir = temp_dir("help-q");
    std::fs::write(dir.join("editor.hlp"), b"plain\r").unwrap();
    let mut editor = Editor::new_world();
    editor.path = Some(dir.join("WORLD.ZZT"));
    let mut session = Session::new(&mut editor);
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('h')));
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('q')));
    assert!(
        session.help,
        "Q is not a reference close key for the viewer"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// `InputShiftPressed` is only set when a movement key produced a delta
// (`SRC/INPUT.PAS:239-242`), so Shift+letter does not close the viewer.
#[test]
fn editor_help_ignores_shift_letter_in_dos() {
    let dir = temp_dir("help-shift");
    std::fs::write(dir.join("editor.hlp"), b"plain\r").unwrap();
    let mut editor = Editor::new_world();
    editor.path = Some(dir.join("WORLD.ZZT"));
    let mut session = Session::new(&mut editor);
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('h')));
    session.handle_key(
        &mut editor,
        KeyEvent::new(KeyCode::Char('x'), KeyModifiers::SHIFT),
    );
    assert!(session.help, "Shift+letter is a no-op in DOS");
    let _ = std::fs::remove_dir_all(&dir);
}

// `InputShiftPressed` only follows a movement delta, so Shift+letter does not
// accept the highlighted board (`SRC/INPUT.PAS:239-242`,
// `SRC/TXTWIND.PAS:289-291`).
#[test]
fn board_list_ignores_shift_letter_in_dos() {
    let mut editor = Editor::new_world();
    editor.append_board("Second").unwrap();
    editor.select_board(0).unwrap();
    let mut session = Session::new(&mut editor);
    session.open_switch_boards(&editor);
    session.handle_list_key(&mut editor, KeyCode::Down);
    session.handle_key(
        &mut editor,
        KeyEvent::new(KeyCode::Char('x'), KeyModifiers::SHIFT),
    );
    assert!(session.list.is_some());
    assert_eq!(session.list.as_ref().unwrap().selected, 1);
}

// `InputShiftPressed` only follows a movement delta, so Shift+letter does not
// accept a choice prompt (`SRC/INPUT.PAS:239-242`, `SRC/GAME.PAS:531-537`).
#[test]
fn choice_prompt_ignores_shift_letter_in_dos() {
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.open_prompt(
        Prompt::Choice(ChoicePrompt::new("Firing type?", ["Bullets", "Stars"], 0)),
        PendingAction::StatBullet(0),
    );
    session.handle_key(
        &mut editor,
        KeyEvent::new(KeyCode::Char('x'), KeyModifiers::SHIFT),
    );
    assert!(session.prompt.is_some());
    let Some((Prompt::Choice(prompt), _)) = session.prompt.as_ref() else {
        panic!("choice prompt");
    };
    assert_eq!(prompt.selected, 0);
}

// A clamped movement key still writes `#197`: the reference checks
// `InputDeltaX/Y`, not whether the cursor actually moved
// (`SRC/EDITOR.PAS:697-710`).
#[test]
fn a_clamped_movement_key_still_shows_the_solid_cursor_in_dos() {
    let mut editor = Editor::new_world();
    editor.cursor_x = 1;
    editor.cursor_y = 1;
    let mut headless = HeadlessEditor::new(editor);
    headless.handle_key(KeyEvent::from(KeyCode::Left));
    let options = RenderOptions::portable(crate::tui::render::VideoMode::Color);
    let buffer = headless.render(options, 0);
    let cursor = buffer.cell((0, 0)).expect("cursor cell");
    assert_eq!(cursor.symbol(), cp437_char(197).to_string());
}

// Reference: `?` calls `GameDebugPrompt` with an 11-column
// `PROMPT_ANY` input (`SRC/EDITOR.PAS:798-801`, `SRC/GAME.PAS:1364`).
#[test]
fn debug_key_opens_the_debug_prompt() {
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.handle_main_key(&mut editor, KeyEvent::from(KeyCode::Char('?')));
    let Some((Prompt::String(prompt), PendingAction::Debug)) = session.prompt.as_ref() else {
        panic!("? should open the debug prompt");
    };
    assert_eq!(prompt.width, 11);
    assert_eq!(prompt.mode, StringMode::Any);
}

// Reference: `GameDebugPrompt` refreshes `DebugEnabled` even when the
// prompt is cancelled with an empty buffer (`GAME.PAS:1360-1380`).
#[test]
fn cancelling_the_debug_prompt_refreshes_debug_enabled() {
    let mut editor = Editor::new_world();
    editor.set_flag("DEBUG");
    assert!(!editor.debug_enabled);

    let mut session = Session::new(&mut editor);
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('?')));
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Esc));

    assert!(editor.debug_enabled);
    assert!(session.prompt.is_none());
}

// Reference: `GameDebugPrompt` only applies the command and refreshes the
// sidebar; it does not report a `Debug: ...` message (DIV-070,
// `SRC/GAME.PAS:1405-1408`).
#[test]
fn debug_prompt_does_not_report_a_message_in_dos() {
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('?')));
    for character in "HEALTH".chars() {
        session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char(character)));
    }
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Enter));
    assert_eq!(editor.world.info.health, 150);
    assert!(session.message.is_none(), "DOS reports no Debug message");
}

fn temp_dir(label: &str) -> std::path::PathBuf {
    static NEXT_ID: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let seq = NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "zzt-port-editor-ui-{label}-{}-{}-{seq}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn load_world_path(session: &mut Session, editor: &mut Editor, path: &std::path::Path) {
    session.pending_load = Some(path.to_path_buf());
    if let Some(pending) = session.take_pending_load() {
        let result = editor.load(&pending);
        session.finish_load(&pending, result);
    }
}

fn write_world(dir: &std::path::Path, name: &str, is_save: bool, secret: bool) -> PathBuf {
    let mut world = crate::editor::world_create();
    let stem = name.strip_suffix(".ZZT").unwrap_or(name);
    world.info.name = PascalString::new(stem);
    world.info.is_save = is_save;
    if secret {
        world.info.flags[0] = PascalString::new("SECRET");
    }
    let path = dir.join(name);
    std::fs::write(&path, crate::world::serialize_world(&world).unwrap()).unwrap();
    path
}

// Reference: `PauseOnError` queues `SoundParse('s004x114x9')` and delays two
// seconds (`SRC/GAME.PAS:646-650`); its single call site is the saved-game/
// `SECRET` refusal branch, which then resets the world (`SRC/EDITOR.PAS:736-749`).
#[test]
fn saved_game_refusal_requests_pause_on_error() {
    let dir = temp_dir("saved-game");
    let path = write_world(&dir, "SAVED.ZZT", true, false);

    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    load_world_path(&mut session, &mut editor, &path);

    assert!(session.pause_on_error);
    assert!(session.reset_after_pause);
    assert!(
        !session.io_error,
        "saved-game refusal uses PauseOnError, not DisplayIOError"
    );
    assert!(!session.newer_version);
    assert_eq!(
        session.refusal_sidebar.as_ref(),
        Some(&["Can not edit".to_string(), "a saved game!".to_string()])
    );
    assert!(session.message.is_none());
    assert!(session.take_pause_on_error());
    assert!(!session.pause_on_error);

    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: the same `PauseOnError` branch refuses `SECRET` worlds
// (`SRC/EDITOR.PAS:736-749`).
#[test]
fn secret_world_refusal_requests_pause_on_error() {
    let dir = temp_dir("secret-world");
    let path = write_world(&dir, "SECRET.ZZT", false, true);

    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    load_world_path(&mut session, &mut editor, &path);

    assert!(session.pause_on_error);
    assert!(session.reset_after_pause);
    assert!(
        !session.io_error,
        "SECRET refusal uses PauseOnError, not DisplayIOError"
    );
    assert!(!session.newer_version);
    assert_eq!(
        session.refusal_sidebar.as_ref(),
        Some(&["Can not edit".to_string(), "  SECRET!".to_string()])
    );
    assert!(session.message.is_none());
    assert!(session.take_pause_on_error());

    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `DebugEnabled` bypasses the saved-game/`SECRET` refusal, so
// the load succeeds and `PauseOnError` is never called
// (`SRC/EDITOR.PAS:736-749`).
#[test]
fn debug_enabled_load_bypasses_the_refusal_and_stays_silent() {
    let dir = temp_dir("debug-bypass");
    let path = write_world(&dir, "SAVED.ZZT", true, false);

    let mut editor = Editor::new_world();
    editor.debug_enabled = true;
    let mut session = Session::new(&mut editor);
    load_world_path(&mut session, &mut editor, &path);

    assert!(!session.pause_on_error);
    assert!(!session.reset_after_pause);
    assert!(session.refusal_sidebar.is_none());
    assert!(session.message.is_none());
    assert_eq!(editor.path.as_deref(), Some(path.as_path()));

    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `PauseOnError` is not called for I/O failures; only the
// saved-game/`SECRET` refusal branch rings it (`SRC/EDITOR.PAS:736-749`).
#[test]
fn load_io_errors_stay_silent() {
    let dir = temp_dir("missing");
    let path = dir.join("MISSING.ZZT");

    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    load_world_path(&mut session, &mut editor, &path);

    assert!(!session.pause_on_error);
    assert!(!session.reset_after_pause);
    assert!(session.io_error, "DisplayIOError opens the fixed modal");
    assert!(session.message.is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

// Parse failures are not `PauseOnError` call sites in the reference either
// (`SRC/EDITOR.PAS:736-749`).
#[test]
fn load_parse_errors_stay_silent() {
    let dir = temp_dir("bad-world");
    let path = dir.join("BAD.ZZT");
    std::fs::write(&path, b"not a world").unwrap();

    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    load_world_path(&mut session, &mut editor, &path);

    assert!(!session.pause_on_error);
    assert!(!session.reset_after_pause);
    assert!(session.io_error);
    assert!(session.message.is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: a header word below -1 writes the two-line newer-version notice
// into the sidebar (`SRC/GAME.PAS:723-727`), not the I/O modal.
#[test]
fn a_newer_version_load_shows_the_sidebar_notice_in_dos() {
    let dir = temp_dir("newer");
    let path = dir.join("NEWER.ZZT");
    let mut bytes = vec![0u8; 600];
    bytes[0..2].copy_from_slice(&(-2i16).to_le_bytes());
    std::fs::write(&path, bytes).unwrap();

    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    load_world_path(&mut session, &mut editor, &path);

    assert!(session.newer_version);
    assert!(!session.io_error);

    // Any subsequent editor key clears the transient sidebar notice.
    session.handle_key(
        &mut editor,
        KeyEvent::new(KeyCode::Right, KeyModifiers::NONE),
    );
    assert!(!session.newer_version);

    let _ = std::fs::remove_dir_all(&dir);
}

#[derive(Default)]
struct AudioLog {
    queued: Vec<(u32, i32, Vec<SoundStep>)>,
    appended: Vec<Vec<SoundStep>>,
    cleared_program: bool,
    failed: bool,
}

struct LoggingSink {
    log: Arc<Mutex<AudioLog>>,
    fail: bool,
}

impl SoundQueueOutput for LoggingSink {
    fn replace(&mut self, generation: u32, priority: i32, steps: &[SoundStep]) {
        let mut log = self.log.lock().expect("audio log");
        log.queued.push((generation, priority, steps.to_vec()));
        if self.fail {
            log.failed = true;
        }
    }

    fn append(&mut self, steps: &[SoundStep]) {
        self.log
            .lock()
            .expect("audio log")
            .appended
            .push(steps.to_vec());
    }

    fn clear_program(&mut self) {
        self.log.lock().expect("audio log").cleared_program = true;
    }
}

impl AudioSink for LoggingSink {
    fn play(&mut self, _step: SoundStep, _tick_ms: u32) -> Result<(), AudioError> {
        Ok(())
    }

    fn set_paused(&mut self, _paused: bool) {}

    fn clear(&mut self) {}

    fn is_failed(&self) -> bool {
        self.log.lock().expect("audio log").failed
    }
}

fn logging_audio(fail: bool) -> (EditorAudio, Arc<Mutex<AudioLog>>) {
    let log = Arc::new(Mutex::new(AudioLog::default()));
    let sink = LoggingSink {
        log: Arc::clone(&log),
        fail,
    };
    let audio = EditorAudio {
        player: Some(PitchPlayer::with_sink(Box::new(sink))),
        attempted: true,
        probe_failed: false,
        queue: SoundQueue::default(),
    };
    (audio, log)
}

/// `SoundParse('s004x114x9')`: `s` sets duration 2; `0`..`9` map to drums
/// `240..=249` and `x` to rest `0` (`SRC/SOUNDS.PAS:223-339`).
fn expected_pause_on_error_steps() -> Vec<SoundStep> {
    [240, 240, 244, 0, 241, 241, 244, 0, 249]
        .into_iter()
        .map(|tone| SoundStep { tone, duration: 2 })
        .collect()
}

// Reference: `PauseOnError` queues `SoundParse('s004x114x9')` with priority 1
// (`SRC/GAME.PAS:646-650`) and then blocks for `Delay(2000)`; the queue
// replaces an idle buffer (`SRC/SOUNDS.PAS:60-79`). The cue plays on the
// independent sound clock while the editor thread sleeps.
#[test]
fn pause_on_error_queues_the_reference_pattern_and_blocks_two_seconds() {
    let (mut audio, log) = logging_audio(false);
    let mut bells = 0usize;
    let mut sleeps = Vec::new();
    pause_on_error_with(true, &mut audio, || bells += 1, |delay| sleeps.push(delay));

    assert_eq!(bells, 0);
    assert_eq!(sleeps, vec![Duration::from_millis(2000)]);

    let log = log.lock().expect("audio log");
    assert_eq!(log.queued.len(), 1);
    let (generation, priority, steps) = &log.queued[0];
    assert_eq!(*generation, 1);
    assert_eq!(*priority, 1);
    assert_eq!(steps, &expected_pause_on_error_steps());
    assert!(!log.cleared_program);
    assert!(!log.failed);
}

// Reference: `SoundTimerHandler` silences output while `SoundEnabled` is false
// (`SRC/SOUNDS.PAS:192-195`); `PauseOnError` still runs `Delay(2000)`
// (`SRC/GAME.PAS:646-650`).
#[test]
fn pause_on_error_is_silent_when_sound_is_disabled_but_still_delays() {
    let (mut audio, log) = logging_audio(false);
    let mut bells = 0usize;
    let mut sleeps = Vec::new();
    pause_on_error_with(false, &mut audio, || bells += 1, |delay| sleeps.push(delay));

    assert_eq!(bells, 0);
    assert_eq!(sleeps, vec![Duration::from_millis(2000)]);
    assert!(log.lock().expect("audio log").queued.is_empty());
}

// The DOS PC speaker is always present (`DIV-033`); the port substitutes one
// terminal bell immediately *before* the 2000 ms delay when the device fails
// (`SRC/GAME.PAS:646-650`).
#[test]
fn pause_on_error_falls_back_to_the_bell_on_audio_failure() {
    let (mut audio, log) = logging_audio(true);
    let events = std::cell::RefCell::new(Vec::new());
    pause_on_error_with(
        true,
        &mut audio,
        || events.borrow_mut().push("bell".to_string()),
        |delay| {
            events
                .borrow_mut()
                .push(format!("sleep:{}ms", delay.as_millis()));
        },
    );

    assert_eq!(*events.borrow(), vec!["bell", "sleep:2000ms"]);
    let log = log.lock().expect("audio log");
    assert_eq!(log.queued.len(), 1);
    assert!(log.cleared_program);
    assert!(log.failed);
    drop(log);
    assert!(audio.player.is_none());
    assert!(audio.probe_failed());
}

// Reference: editor `?` calls `GameDebugPrompt` (`SRC/EDITOR.PAS:799`), which
// always finishes with `SoundQueue(10, #39#4)` (`SRC/GAME.PAS:1405`) on
// both Enter and Esc when `SoundEnabled` is true.
#[test]
fn editor_debug_prompt_queues_completion_cue_on_enter_and_escape() {
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    let (mut audio, log) = logging_audio(false);
    let press = |code| KeyEvent::new(code, KeyModifiers::NONE);

    // Accepted `?HEALTH` sets pending_debug_cue and queues priority-10 `#39#4`.
    session.handle_key(&mut editor, press(KeyCode::Char('?')));
    for ch in "HEALTH".chars() {
        session.handle_key(&mut editor, press(KeyCode::Char(ch)));
    }
    session.handle_key(&mut editor, press(KeyCode::Enter));
    assert!(session.take_debug_cue());
    queue_debug_cue_with(true, &mut audio, || {});

    // Esc also finishes `GameDebugPrompt` and queues `#39#4`.
    session.handle_key(&mut editor, press(KeyCode::Char('?')));
    session.handle_key(&mut editor, press(KeyCode::Esc));
    assert!(session.take_debug_cue());
    queue_debug_cue_with(true, &mut audio, || {});

    // When sound is disabled, no cue is queued.
    session.handle_key(&mut editor, press(KeyCode::Char('?')));
    session.handle_key(&mut editor, press(KeyCode::Esc));
    assert!(session.take_debug_cue());
    queue_debug_cue_with(false, &mut audio, || {});

    let log = log.lock().expect("audio log");
    assert_eq!(log.queued.len(), 2);
    for (_, priority, steps) in &log.queued {
        assert_eq!(*priority, 10);
        assert_eq!(
            steps,
            &[SoundStep {
                tone: 39,
                duration: 4,
            }]
        );
    }
}

// Reference: the `L` refusal branch writes `Can not edit`, calls
// `PauseOnError`, then `WorldUnload; WorldCreate` (`SRC/EDITOR.PAS:736-749`).
#[test]
fn refused_load_resets_to_a_blank_world_after_the_pause() {
    let dir = temp_dir("refusal-reset");
    let path = write_world(&dir, "SAVED.ZZT", true, false);

    let mut editor = Editor::new_world();
    editor.append_board("Keep").unwrap();
    editor.select_board(0).unwrap();
    editor.was_modified = true;
    let mut session = Session::new(&mut editor);
    load_world_path(&mut session, &mut editor, &path);

    assert!(session.reset_after_pause);
    reset_after_refusal(&mut editor, &mut session);
    assert_eq!(editor.world.boards.len(), 1);
    assert_eq!(editor.path, None);
    assert!(!editor.was_modified);
    assert!(session.message.is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `SoundHasTimeElapsed(TickTimeCounter, 15)` advances `cursorBlinker`
// (`SRC/EDITOR.PAS:651-652`); 15 hundredths is three PIT ticks (~164.8 ms), not
// the old 50 ms port cadence, and the phase is `(cursorBlinker + 1) mod 3`.
#[test]
fn editor_cursor_blink_uses_the_reference_fifteen_hundredths() {
    let base = Instant::now();
    let mut counter = TickTimeCounter::new(base);
    let mut blink = 1;

    assert!(!advance_cursor_blink(
        &mut counter,
        &mut blink,
        base + PIT_TICK * 2
    ));
    assert_eq!(blink, 1);
    assert!(advance_cursor_blink(
        &mut counter,
        &mut blink,
        base + PIT_TICK * 3
    ));
    assert_eq!(blink, 2);
    // The counter resets on fire, so the next step is three ticks later.
    assert!(!advance_cursor_blink(
        &mut counter,
        &mut blink,
        base + PIT_TICK * 5
    ));
    assert!(advance_cursor_blink(
        &mut counter,
        &mut blink,
        base + PIT_TICK * 6
    ));
    assert_eq!(blink, 0);
    assert!(advance_cursor_blink(
        &mut counter,
        &mut blink,
        base + PIT_TICK * 9
    ));
    assert_eq!(blink, 1);
}

// Reference: `EditorLoop` runs inside the monitor command handler
// (`SRC/GAME.PAS:1650-1651`) and resets only `cursorBlinker`
// (`SRC/EDITOR.PAS:633`); the cursor blink (`SRC/EDITOR.PAS:651`) and the
// play/monitor cycle (`SRC/GAME.PAS:1582`) share the one global
// `TickTimeCounter` (`SRC/GAMEVARS.PAS:194`). The handoff therefore keeps the
// phase: the first editor blink is measured from the last play-cycle fire, and
// the first cycle after the editor exits is measured from the last blink fire.
#[test]
fn editor_handoff_shares_the_foreground_tick_counter_phase() {
    let base = Instant::now();
    let mut counter = TickTimeCounter::new(base);
    let mut blink = 0;

    // Default play speed is `TickSpeed * 2 = 8` hundredths, two PIT ticks.
    assert!(counter.has_elapsed(8, base + PIT_TICK * 2));

    // Enter the editor one tick later. `cursorBlinker := 0`
    // (`SRC/EDITOR.PAS:633`) does not reset the counter, so the first
    // 15-hundredth blink is due three ticks after the cycle fire, not three
    // ticks after editor entry.
    assert!(!advance_cursor_blink(
        &mut counter,
        &mut blink,
        base + PIT_TICK * 4
    ));
    assert_eq!(blink, 0);
    assert!(advance_cursor_blink(
        &mut counter,
        &mut blink,
        base + PIT_TICK * 5
    ));
    assert_eq!(blink, 1);

    // Exit the editor after that blink. The next two-tick cycle is measured
    // from the blink fire: not due one tick later, due at two ticks. A fresh
    // stale counter would have fired immediately.
    assert!(!counter.is_due(8, base + PIT_TICK * 6));
    assert!(counter.is_due(8, base + PIT_TICK * 7));
}

// F-H. Reference `EditorLoop` places a tile at the top of every
// pass when `drawMode = DrawingOn` (`SRC/EDITOR.PAS:646-647`); the port's
// terminal loop does the same (`src/editor/ui.rs:2062-2064`). `HeadlessEditor`
// now mirrors that loop-top placement, so this test pins the harness/port
// behavior instead of an ignored harness gap.
#[test]
fn headless_editor_places_the_cursor_cell_at_the_loop_top_in_dos() {
    let mut editor = Editor::new_world();
    editor.clear_board();
    editor.cursor_x = 5;
    editor.cursor_y = 5;
    editor.pattern = 1;
    editor.color = 0x0E;
    let mut harness = HeadlessEditor::new(editor);
    harness.handle_key(KeyEvent::from(KeyCode::Tab));
    harness.handle_key(KeyEvent::from(KeyCode::Right));

    assert_eq!(
        harness.editor().tile(6, 5).map(|tile| tile.element),
        Some(crate::editor::EDITOR_PATTERNS[0]),
        "DOS's loop-top placement paints the cursor cell after the move"
    );
}

// Reference: pressing F1/F2/F3 writes a solid `#197` at the
// cursor (`SRC/EDITOR.PAS:808-809`) and then blocks in `InputReadWaitKey`
// (`:843`), so the cursor cannot advance while the menu is open.
#[test]
fn category_menu_shows_a_solid_cursor_regardless_of_blink_phase() {
    use crate::tui::render::VideoMode;

    let editor = Editor::new_world();
    let (cursor_x, cursor_y) = (editor.cursor_x, editor.cursor_y);
    let mut headless = HeadlessEditor::new(editor);
    headless.handle_key(KeyEvent::from(KeyCode::F(1)));
    let options = RenderOptions::portable(VideoMode::Color);
    let buffer = headless.render(options, 0);
    let cursor = buffer
        .cell(((cursor_x - 1) as u16, (cursor_y - 1) as u16))
        .expect("cursor cell");
    assert_eq!(
        cursor.symbol(),
        cp437_char(197).to_string(),
        "DOS writes a solid #197 before the F1-F3 menu blocks"
    );
}

// Reference: a prompt blocks the editor loop, and the key
// that opened it had already redrawn the cursor cell as the underlying tile
// (`SRC/EDITOR.PAS:658-660`); no prompt path writes `#197`. The port keeps the
// blink phase while a prompt is open but forces the tile under the cursor.
#[test]
fn prompt_keeps_the_board_cursor_hidden() {
    use crate::tui::render::VideoMode;

    let mut editor = Editor::new_world();
    let (cursor_x, cursor_y) = (editor.cursor_x, editor.cursor_y);
    // The port's loop leaves the cursor visible after the opening key press.
    editor.cursor_blink = 1;
    let mut session = Session::new(&mut editor);
    session.open_yes_no("Clear board? ", false, PendingAction::ConfirmClearBoard);
    let options = RenderOptions::portable(VideoMode::Color);
    let backend = ratatui::backend::TestBackend::new(80, 25);
    let mut terminal = ratatui::Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| draw(frame, &editor, &session, options, false, true))
        .expect("draw");
    let buffer = terminal.backend().buffer();
    let cursor = buffer
        .cell(((cursor_x - 1) as u16, (cursor_y - 1) as u16))
        .expect("cursor cell");
    assert_ne!(
        cursor.symbol(),
        cp437_char(197).to_string(),
        "DOS shows the tile, not the cursor, while a prompt blocks the loop"
    );
}

// ADR 0058 (amended): in `VideoMode::Color` + `BlinkMode::GlyphToggle`,
// editor board Water (`$F9`), sidebar `Drawing on ` (`$9E`), and F3 Terrain
// Water (`$F9`) hide their foreground glyph when `blink_on = false`, and stay
// visible in `VideoMode::Monochrome` or `BlinkMode::Sgr`.
#[test]
fn editor_glyph_toggle_blinks_water_drawing_mode_and_f3_water_in_color_only_r11_1() {
    use crate::engine::E_WATER;
    use crate::tui::render::{BlinkMode, VideoMode};
    use crate::world::Tile;

    let mut editor = Editor::new_world();
    editor.clear_board();
    editor.cursor_x = 10;
    editor.cursor_y = 10;
    editor.board_mut().tiles[4][4] = Tile {
        element: E_WATER,
        color: 0xF9,
    };
    editor.draw_mode = DrawMode::DrawingOn;
    let mut harness = HeadlessEditor::new(editor);

    let color_glyph = RenderOptions {
        video: VideoMode::Color,
        blink: BlinkMode::GlyphToggle,
    };
    let on = harness.render_with_blink(color_glyph, 0, true);
    let off = harness.render_with_blink(color_glyph, 0, false);

    // Water tile at board (5, 5) -> screen (4, 4).
    assert_eq!(
        on.cell((4, 4)).unwrap().symbol(),
        cp437_char(176).to_string()
    );
    assert_eq!(off.cell((4, 4)).unwrap().symbol(), " ");

    // Sidebar `Drawing on ` at row 24, col 60 + 8 = 68 (`$9E`).
    assert_eq!(on.cell((68, 24)).unwrap().symbol(), "D");
    assert_eq!(off.cell((68, 24)).unwrap().symbol(), " ");

    // Monochrome must NEVER hide Water or `Drawing on ` even when `blink_on = false`.
    let mono_glyph = RenderOptions {
        video: VideoMode::Monochrome,
        blink: BlinkMode::GlyphToggle,
    };
    let mono_off = harness.render_with_blink(mono_glyph, 0, false);
    assert_eq!(
        mono_off.cell((4, 4)).unwrap().symbol(),
        cp437_char(176).to_string()
    );
    assert_eq!(mono_off.cell((68, 24)).unwrap().symbol(), "D");

    // Open F3 Terrain category menu: Water preview cell uses `$F9` (`menu_color`).
    harness.handle_key(KeyEvent::from(KeyCode::F(3)));
    let f3_on = harness.render_with_blink(color_glyph, 0, true);
    let f3_off = harness.render_with_blink(color_glyph, 0, false);
    // Find the Water preview glyph (`#176`) in the F3 sidebar column 78 (60 + 18).
    let water_row = (3..21u16)
        .find(|&row| f3_on.cell((78, row)).unwrap().symbol() == cp437_char(176).to_string())
        .expect("Water preview cell in F3 Terrain menu");
    assert_eq!(f3_off.cell((78, water_row)).unwrap().symbol(), " ");
}

// Reference `DIV-045`: an editor terminal smaller than 80x25 renders
// the shared too-small overlay instead of clipping the fixed 60x25+20 layout.
#[test]
fn editor_below_80x25_draws_too_small_overlay_r11_3() {
    use crate::tui::render::VideoMode;

    let mut editor = Editor::new_world();
    let session = Session::new(&mut editor);
    let options = RenderOptions::portable(VideoMode::Color);
    let backend = ratatui::backend::TestBackend::new(60, 20);
    let mut terminal = ratatui::Terminal::new(backend).expect("small test terminal");
    terminal
        .draw(|frame| draw(frame, &editor, &session, options, true, true))
        .expect("draw small terminal");
    let buffer = terminal.backend().buffer();
    let text: String = (0..20)
        .map(|y| {
            (0..60)
                .map(|x| buffer.cell((x, y)).unwrap().symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text.contains("80x25"),
        "editor < 80x25 must render the too-small overlay (R11-3); got:\n{text}"
    );
}

// Reference `SRC/EDITOR.PAS:136-140`: the editor sidebar copied-tile
// preview runs `ElementDefs[elem].DrawProc(copiedX, copiedY)` for every
// `HasDrawProc` element (Star, Conveyor, Line, Pusher, Bomb, Duplicator,
// Transporter, Object), while keeping text elements blank.
#[test]
fn editor_copied_tile_preview_uses_draw_proc_at_copied_xy_r11_7() {
    use crate::engine::{
        E_BOMB, E_CONVEYOR_CCW, E_CONVEYOR_CW, E_DUPLICATOR, E_LINE, E_OBJECT, E_PUSHER, E_STAR,
        E_TRANSPORTER,
    };
    use crate::world::{Stat, Tile};

    let mut editor = Editor::new_world();
    editor.clear_board();

    let preview_char = |ed: &Editor| {
        let rows = render::sidebar_rows(ed);
        rows[22]
            .chars()
            .nth(2 + crate::editor::EDITOR_PATTERNS.len())
            .unwrap()
    };

    // 1. Star (`HasDrawProc`, `STAR_ANIM[0] = 179`, NOT `ElementDefs[E_STAR].Character = 'S'`).
    editor.board_mut().tiles[4][4] = Tile {
        element: E_STAR,
        color: 0x0E,
    };
    editor.copied_x = 5;
    editor.copied_y = 5;
    editor.copied_tile = Tile {
        element: E_STAR,
        color: 0x0E,
    };
    assert_eq!(preview_char(&editor), cp437_char(179));

    // 2. Conveyor CW (`179`) & CCW (`92`).
    editor.copied_tile = Tile {
        element: E_CONVEYOR_CW,
        color: 0x0F,
    };
    assert_eq!(preview_char(&editor), cp437_char(179));
    editor.copied_tile = Tile {
        element: E_CONVEYOR_CCW,
        color: 0x0F,
    };
    assert_eq!(preview_char(&editor), cp437_char(92));

    // 3. Line at (5, 5) with east & south line neighbors -> top-left corner `╔` (#201).
    editor.board_mut().tiles[4][4] = Tile {
        element: E_LINE,
        color: 0x0F,
    };
    editor.board_mut().tiles[4][5] = Tile {
        element: E_LINE,
        color: 0x0F,
    };
    editor.board_mut().tiles[5][4] = Tile {
        element: E_LINE,
        color: 0x0F,
    };
    editor.copied_tile = Tile {
        element: E_LINE,
        color: 0x0F,
    };
    assert_eq!(preview_char(&editor), cp437_char(201));

    // 4. Pusher with stat at (10, 10) facing east (`StepX = 1`) -> `#16`.
    let mut pusher_stat = Stat {
        x: 10,
        y: 10,
        step_x: 1,
        step_y: 0,
        cycle: 4,
        p1: 0,
        p2: 0,
        p3: 0,
        follower: -1,
        leader: -1,
        under: Tile::default(),
        data_pointer: [0; 4],
        data_pos: 0,
        data: Vec::new(),
        shared_from: None,
        unk1: [0; 4],
        unk2: [0; 4],
    };
    editor.board_mut().stats.push(pusher_stat.clone());
    editor.copied_x = 10;
    editor.copied_y = 10;
    editor.copied_tile = Tile {
        element: E_PUSHER,
        color: 0x0E,
    };
    assert_eq!(preview_char(&editor), cp437_char(16));

    // 5. Bomb with `P1 = 5` at (10, 10) -> `'5'`.
    editor.board_mut().stats.last_mut().unwrap().p1 = 5;
    editor.copied_tile = Tile {
        element: E_BOMB,
        color: 0x0C,
    };
    assert_eq!(preview_char(&editor), '5');

    // 6. Duplicator with `P1 = 5` at (10, 10) -> `'O'` (#79).
    editor.copied_tile = Tile {
        element: E_DUPLICATOR,
        color: 0x0F,
    };
    assert_eq!(preview_char(&editor), 'O');

    // 7. Transporter with `StepX = 1, StepY = 0` at (10, 10) -> `')'`.
    editor.copied_tile = Tile {
        element: E_TRANSPORTER,
        color: 0x0B,
    };
    assert_eq!(preview_char(&editor), ')');

    // 8. Object reads live stat at `(copied_x, copied_y)` (`P1 = 'Z'`).
    pusher_stat.p1 = b'Z';
    *editor.board_mut().stats.last_mut().unwrap() = pusher_stat;
    editor.copied_tile = Tile {
        element: E_OBJECT,
        color: 0x0F,
    };
    assert_eq!(preview_char(&editor), 'Z');
}

// Reference `SRC/GAME.PAS:1068-1070`, `SRC/EDITOR.PAS:302-306`, `918-921`:
// closing Board Info's `PopupPromptString` redraws
// `(4..=54, 19..=24)` before the Board Info exit `TransitionDrawToBoard`, so a
// star at `(10, 20)` bumps twice (once for the popup close, once for the
// transition), whereas a star at `(10, 10)` outside the popup bumps only once.
#[test]
fn board_info_rename_popup_close_bumps_star_twice_r11_9b() {
    use crate::engine::E_STAR;
    use crate::world::Tile;

    let mut editor = Editor::new_world();
    editor.clear_board();
    editor.board_mut().tiles[19][9] = Tile {
        element: E_STAR,
        color: 9,
    }; // (10, 20) inside popup `(4..=54, 19..=24)`
    editor.board_mut().tiles[9][9] = Tile {
        element: E_STAR,
        color: 9,
    }; // (10, 10) outside popup

    let mut session = Session::new(&mut editor);
    let press = |code| KeyEvent::new(code, KeyModifiers::NONE);
    session.handle_key(&mut editor, press(KeyCode::Char('i')));
    // Row 0 of Board Info is the title rename popup.
    session.handle_key(&mut editor, press(KeyCode::Enter));
    session.handle_key(&mut editor, press(KeyCode::Char('X')));
    session.handle_key(&mut editor, press(KeyCode::Enter));

    assert_eq!(
        editor.tile(10, 20).unwrap().color,
        11,
        "star at (10, 20) inside popup must bump twice (9 -> 10 -> 11) (R11-9b)"
    );
    assert_eq!(
        editor.tile(10, 10).unwrap().color,
        10,
        "star at (10, 10) outside popup must bump only once (9 -> 10)"
    );
}

// Reference `SRC/TXTWIND.PAS:129-145`, `160` (DIV-215): closing
// editor `H` help with a line overflowing past column 54 leaves residue in
// columns 55..=58 until cleared by a tile draw or `draw_refresh`.
#[test]
fn editor_help_close_retains_cols_55_58_residue_until_refresh_r11_11b() {
    use crate::tui::render::VideoMode;

    let dir = temp_dir("help-residue");
    // 50-char line at row 10 (selected=0 -> window row 10 -> screen y = 3 + 10 = 13).
    // Starts at x = 5 + 4 = 9 -> 9 + 49 = 58 -> overflows cols 55..=58 with "WXYZ"!
    let long_line = format!("{}WXYZ", "A".repeat(46));
    std::fs::write(dir.join("EDITOR.HLP"), format!("{long_line}\r\n")).unwrap();

    let mut editor = Editor::new_world();
    editor.path = Some(dir.join("TEST.ZZT"));
    editor.clear_board();
    editor.cursor_x = 1;
    editor.cursor_y = 1;
    let mut harness = HeadlessEditor::new(editor);
    let press = |code| KeyEvent::new(code, KeyModifiers::NONE);

    // Open `H` help and close with `Esc`.
    harness.handle_key(press(KeyCode::Char('h')));
    harness.handle_key(press(KeyCode::Esc));

    let buf = harness.render(RenderOptions::portable(VideoMode::Color), 0);
    // Cols 55..=58 on screen row 13 retain "WXYZ" close residue!
    let residue: String = (55..=58u16)
        .map(|x| buf.cell((x, 13)).unwrap().symbol().to_string())
        .collect();
    assert_eq!(
        residue, "WXYZ",
        "editor help close must retain cols 55..=58 overflow residue (R11-11b)"
    );

    // A full refresh clears the residue.
    harness.editor.draw_refresh();
    let after = harness.render(RenderOptions::portable(VideoMode::Color), 0);
    let cleared: String = (55..=58u16)
        .map(|x| after.cell((x, 13)).unwrap().symbol().to_string())
        .collect();
    assert_eq!(cleared, "    ");

    let _ = std::fs::remove_dir_all(&dir);
}

// Reference `SRC/TXTWIND.PAS:300-312`, `370-516` (DIV-106):
// (a) live `TextWindowEdit` edits (typing on line 1, Enter, Ctrl-Y, Backspace)
// keep the same `window_id` so `TextWindowAnimator` never replays the 430 ms
// close/open animation; (b) `follow_list_link` `!-FILE` replaces in place.
#[test]
fn text_window_edit_never_replays_animation_and_list_file_link_replaces_in_place_r14_h1() {
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.text = Some(TextEditorState {
        window_id: next_text_window_id(),
        target: TextTarget::Stat(0),
        title: "Edit Program".to_string(),
        window: TextWindow::from_data(b"hello\r"),
    });

    let start = Instant::now();
    let view0 = editor_text_window_view(&editor, &session);
    session.text_animator.borrow_mut().observe(view0, start);
    // Finish the 250 ms open animation.
    let settled = start + Duration::from_millis(300);
    let view_open = editor_text_window_view(&editor, &session);
    let frame = session
        .text_animator
        .borrow_mut()
        .observe(view_open, settled);
    assert!(!frame.blocking);
    assert!(!session.text_animator.borrow().is_animating(settled));

    // Type on line 1, press Enter (changes `lines.len()`), press Ctrl-Y, press Backspace.
    let keys = [
        KeyEvent::new(KeyCode::Char('A'), KeyModifiers::NONE),
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        KeyEvent::new(KeyCode::Char('B'), KeyModifiers::NONE),
        KeyEvent::new(KeyCode::Char('y'), KeyModifiers::CONTROL),
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE),
    ];
    for (idx, key) in keys.into_iter().enumerate() {
        session.handle_key(&mut editor, key);
        let now = settled + Duration::from_millis((idx as u64 + 1) * 10);
        let view = editor_text_window_view(&editor, &session);
        let frame = session.text_animator.borrow_mut().observe(view, now);
        assert!(
            !frame.blocking && !session.text_animator.borrow().is_animating(now),
            "live TextWindowEdit key #{idx} must not replay close/open animation (R14-H1)"
        );
    }

    // `follow_list_link` `!-FILE` calls `replace_in_place()` so switching to
    // the linked file does not replay close/open animation.
    let dir = temp_dir("list-file-link-in-place");
    std::fs::write(dir.join("NOTE.HLP"), b"Linked file\r\n").unwrap();
    let mut editor2 = Editor::new_world();
    editor2.path = Some(dir.join("TEST.ZZT"));
    editor2.board_mut().name.assign("!-note;Read note");
    let mut session2 = Session::new(&mut editor2);
    session2.open_switch_boards(&editor2);
    let t0 = Instant::now();
    session2
        .text_animator
        .borrow_mut()
        .observe(editor_text_window_view(&editor2, &session2), t0);
    let t1 = t0 + Duration::from_millis(300);
    session2
        .text_animator
        .borrow_mut()
        .observe(editor_text_window_view(&editor2, &session2), t1);
    assert!(!session2.text_animator.borrow().is_animating(t1));

    session2.handle_key(
        &mut editor2,
        KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
    );
    assert!(session2.help);
    let frame = session2.text_animator.borrow_mut().observe(
        editor_text_window_view(&editor2, &session2),
        t1 + Duration::from_millis(10),
    );
    assert!(
        !frame.blocking && frame.phase.is_none(),
        "list `!-FILE` link must replace in place without close/open animation (R14-H1)"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference `SRC/INPUT.PAS:203-234`, `SRC/TXTWIND.PAS:481`: Ctrl and
// Alt modified characters (other than Ctrl-Y) must not insert text into
// `TextWindowEdit`.
#[test]
fn text_window_edit_ignores_ctrl_and_alt_chars_r14_l1() {
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    session.text = Some(TextEditorState {
        window_id: next_text_window_id(),
        target: TextTarget::Stat(0),
        title: "Edit Program".to_string(),
        window: TextWindow::from_data(b""),
    });

    session.handle_key(
        &mut editor,
        KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL),
    );
    session.handle_key(
        &mut editor,
        KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT),
    );
    assert_eq!(
        session.text.as_ref().unwrap().window.current_line(),
        b"",
        "Ctrl+S and Alt+X must insert nothing into TextWindowEdit (R14-L1)"
    );

    // Plain 'A' still types normally.
    session.handle_key(
        &mut editor,
        KeyEvent::new(KeyCode::Char('A'), KeyModifiers::NONE),
    );
    assert_eq!(session.text.as_ref().unwrap().window.current_line(), b"A");
}

// Reference `SRC/TXTWIND.PAS:35, 293-341, 350-358, 530-540, 561-568, 611`
// (`DIV-050`, `DIV-073`, `DIV-214`):
// - `!-*GAME` skips `ZZT.DAT` and reads plain `GAME.HLP`
// - `!-../secret` refused by `is_plain_file_name` (`DIV-073`)
// - 60-byte `editor.hlp` and linked lines truncate to 50 chars
// - `Alt-P` prints `<stem>.TXT` inside editor `H` help (`DIV-050`)
// - initial `!` row keeps `"World editor help"` title until selection moves
// - `!-instructions` resolves `INSTRUCT.HLP` across `H`/`F`, About, editor `H`, & board list
// - editor `!` `.HLP` read/write truncates lines to 50 bytes.
#[test]
fn editor_help_link_fixes_and_shared_8_3_fallback_r14_m3_m4() {
    let dir = temp_dir("editor-help-p14-3");
    let world_path = dir.join("TEST.ZZT");
    // Build a minimal ZZT.DAT containing GAME.HLP = "FROM DAT".
    let mut dat = vec![0u8; 2 + 24 * 51 + 24 * 4];
    dat[0..2].copy_from_slice(&1i16.to_le_bytes());
    let name_bytes = b"GAME.HLP";
    dat[2] = name_bytes.len() as u8;
    dat[3..3 + name_bytes.len()].copy_from_slice(name_bytes);
    let data_offset = dat.len() as u32;
    let offset_pos = 2 + 24 * 51;
    dat[offset_pos..offset_pos + 4].copy_from_slice(&data_offset.to_le_bytes());
    let dat_line = b"FROM DAT";
    dat.push(dat_line.len() as u8);
    dat.extend_from_slice(dat_line);
    dat.push(1);
    dat.push(b'@');
    std::fs::write(dir.join("ZZT.DAT"), &dat).unwrap();
    std::fs::write(dir.join("GAME.HLP"), b"FROM PLAIN\r\n").unwrap();
    std::fs::write(dir.join("INSTRUCT.HLP"), format!("{}\r\n", "X".repeat(60))).unwrap();
    std::fs::write(
        dir.join("EDITOR.HLP"),
        b"!-instructions;Read instructions\r\n!-*GAME;Plain game\r\n!-../secret;Escape\r\n",
    )
    .unwrap();

    let mut editor = Editor::new_world();
    editor.path = Some(world_path.clone());
    let mut session = Session::new(&mut editor);
    let press = |code| KeyEvent::new(code, KeyModifiers::NONE);

    // Open `H`: row 0 is a `!` link, but title stays `"World editor help"` until move.
    session.handle_key(&mut editor, press(KeyCode::Char('h')));
    let view0 = editor_text_window_view(&editor, &session).unwrap();
    assert_eq!(view0.title, "World editor help");

    // `Alt-P` prints `EDITOR.TXT` beside the world.
    session.handle_key(
        &mut editor,
        KeyEvent::new(KeyCode::Char('p'), KeyModifiers::ALT),
    );
    assert!(
        dir.join("EDITOR.TXT").is_file(),
        "Alt-P in editor H help must write EDITOR.TXT (R14-M3d)"
    );

    // Move Down onto `!-*GAME`: now link hint appears.
    session.handle_key(&mut editor, press(KeyCode::Down));
    let view1 = editor_text_window_view(&editor, &session).unwrap();
    assert!(view1.title.contains("Press ENTER for more info"));

    // Activate `!-*GAME`: `*` bypasses `ZZT.DAT` and reads plain `GAME.HLP`.
    session.handle_key(&mut editor, press(KeyCode::Enter));
    assert_eq!(session.help_lines, vec!["FROM PLAIN".to_string()]);

    // Reopen `H`, move to `!-../secret`, activate -> refused & closes.
    session.handle_key(&mut editor, press(KeyCode::Esc));
    session.handle_key(&mut editor, press(KeyCode::Char('h')));
    session.handle_key(&mut editor, press(KeyCode::Down));
    session.handle_key(&mut editor, press(KeyCode::Down));
    session.handle_key(&mut editor, press(KeyCode::Enter));
    assert!(!session.help, "`!-../secret` must be refused (R14-M3b)");

    // Reopen `H`, activate row 0 `!-instructions` -> 8.3 fallback opens `INSTRUCT.HLP`
    // and truncates its 60-byte line to 50 chars.
    session.handle_key(&mut editor, press(KeyCode::Char('h')));
    session.handle_key(&mut editor, press(KeyCode::Enter));
    assert!(session.help);
    assert_eq!(session.help_lines, vec!["X".repeat(50)]);

    // Editor `!` `.HLP` edit/load/save truncates lines to 50 bytes.
    let mut ed_hlp = Editor::new_world();
    ed_hlp.working_directory = Some(dir.clone());
    let (hlp_path, loaded) = ed_hlp.read_help_file("INSTRUCT").unwrap();
    assert_eq!(loaded, vec![vec![b'X'; 50]]);
    ed_hlp
        .write_help_file(&hlp_path, &[vec![b'Y'; 60]])
        .unwrap();
    assert_eq!(
        std::fs::read(&hlp_path).unwrap(),
        [vec![b'Y'; 50], b"\r\n".to_vec()].concat()
    );

    // Shared 8.3 fallback also works for About (`TitleMenu`) and `H`/`F` (`GameFlow`).
    let (res_lines, res_name) =
        crate::zztdat::load_linked_help_file(Some(&world_path), "instructions").unwrap();
    assert_eq!(res_name, "INSTRUCT.HLP");
    assert_eq!(res_lines, vec!["Y".repeat(50)]);

    let _ = std::fs::remove_dir_all(&dir);
}

// Reference `SRC/EDITOR.PAS:738-746` (`DIV-034`): refused `L` draws
// `Can not edit` at `(63, 4)` and `a saved game!` / `  <name>!` at `(63, 5)`
// in `$1E` (clearing rows 3–5) before `PauseOnError`.
#[test]
fn editor_refusal_sidebar_draws_reference_cells_r14_m2() {
    use crate::tui::render::VideoMode;

    let dir = temp_dir("refusal-sidebar");
    let saved_path = write_world(&dir, "SAVED.ZZT", true, false);
    let secret_path = write_world(&dir, "SECRET.ZZT", false, true);

    for (path, expected_line2) in [(&saved_path, "a saved game!"), (&secret_path, "  SECRET!")] {
        let mut editor = Editor::new_world();
        let mut session = Session::new(&mut editor);
        load_world_path(&mut session, &mut editor, path);

        let options = RenderOptions::portable(VideoMode::Color);
        let backend = ratatui::backend::TestBackend::new(80, 25);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| draw(frame, &editor, &session, options, true, true))
            .unwrap();
        let buf = terminal.backend().buffer();
        let row4: String = (63..75u16)
            .map(|x| buf.cell((x, 4)).unwrap().symbol().to_string())
            .collect();
        let row5: String = (63..63 + expected_line2.len() as u16)
            .map(|x| buf.cell((x, 5)).unwrap().symbol().to_string())
            .collect();
        assert_eq!(row4, "Can not edit");
        assert_eq!(row5, expected_line2);
        let expected_style = dos_style(options, 0x1E);
        assert_eq!(buf.cell((63, 4)).unwrap().style().fg, expected_style.fg);
        assert_eq!(buf.cell((63, 4)).unwrap().style().bg, expected_style.bg);
        assert_eq!(buf.cell((63, 5)).unwrap().style().fg, expected_style.fg);
        assert_eq!(buf.cell((63, 5)).unwrap().style().bg, expected_style.bg);
    }

    let _ = std::fs::remove_dir_all(&dir);
}

// Reference `SRC/EDITOR.PAS:207, 733-783`, `SRC/GAME.PAS:331`:
// - `Z` leaves `was_modified` unchanged; accepted `S` clears `was_modified` even on write error
// - `L`/`N` preserve `cursor_x/y`, `pattern`, `color`, and `copied_*`
// - `N` runs `WorldCreate -> InitElementsGame`, reverting `E_INVISIBLE` to `' '`
// - Quitting without saving sets `world.info.name` to loaded file stem
// - Missing `.BRD` import opens `DisplayIOError` with no port-only bottom-row notice.
#[test]
fn editor_z_failed_s_l_n_quit_name_and_no_notices_r14_l3_l4_l7c_l8a() {
    let dir = temp_dir("editor-p14-4");
    let world_path = write_world(&dir, "MYWORLD.ZZT", false, false);

    let mut editor = Editor::open(&world_path).unwrap();
    editor.cursor_x = 12;
    editor.cursor_y = 7;
    editor.pattern = 3;
    editor.color = 0x0A;
    editor.copied_tile = crate::world::Tile {
        element: crate::engine::E_GEM,
        color: 0x0A,
    };
    editor.copied_x = 12;
    editor.copied_y = 7;

    // 1. `L` preserves cursor, pattern, color, copied tile.
    editor.load(&world_path).unwrap();
    assert_eq!((editor.cursor_x, editor.cursor_y), (12, 7));
    assert_eq!(editor.pattern, 3);
    assert_eq!(editor.color, 0x0A);
    assert_eq!(editor.copied_tile.element, crate::engine::E_GEM);

    // 2. Quit without saving sets `world.info.name = "MYWORLD"`.
    editor.world.info.name.assign("STALE");
    let mut session = Session::new(&mut editor);
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('q')));
    assert!(session.quit);
    assert_eq!(editor.world.info.name.as_bytes(), b"MYWORLD");

    // 3. Accepted `S` clears `was_modified` even on write error (Opt 1).
    let mut editor2 = Editor::new_world();
    let blocker = dir.join("BLOCKER.ZZT");
    std::fs::create_dir(&blocker).unwrap(); // directory causes save write error
    editor2.path = Some(dir.join("BASE.ZZT"));
    editor2.was_modified = true;
    let mut session2 = Session::new(&mut editor2);
    session2.handle_key(&mut editor2, KeyEvent::from(KeyCode::Char('s')));
    for ch in "BLOCKER".chars() {
        session2.handle_key(&mut editor2, KeyEvent::from(KeyCode::Char(ch)));
    }
    session2.handle_key(&mut editor2, KeyEvent::from(KeyCode::Enter));
    assert!(session2.io_error, "failed save opens DisplayIOError");
    assert!(
        !editor2.was_modified,
        "accepted S clears was_modified even on write error (R14-L3)"
    );
    assert!(
        session2.message.is_none(),
        "failed save shows no bottom-row notice (R14-L8a)"
    );

    // 4. `N` preserves locals and sets `editor_elements_active = false`.
    editor.new_world_state();
    assert_eq!((editor.cursor_x, editor.cursor_y), (12, 7));
    assert_eq!(editor.pattern, 3);
    assert_eq!(editor.color, 0x0A);
    assert_eq!(editor.copied_tile.element, crate::engine::E_GEM);
    assert!(!editor.editor_elements_active);
    editor.board_mut().tiles[4][4] = crate::world::Tile {
        element: crate::engine::E_INVISIBLE,
        color: 0x0E,
    };
    assert_eq!(
        render::tile_glyph(&editor, 5, 5),
        ' ',
        "WorldCreate -> InitElementsGame reverts Invisible to blank after N (R14-L4b)"
    );

    // 5. Missing `.BRD` import opens `DisplayIOError` with no bottom-row notice.
    let mut editor3 = Editor::new_world();
    editor3.working_directory = Some(dir.clone());
    let mut session3 = Session::new(&mut editor3);
    session3.handle_key(&mut editor3, KeyEvent::from(KeyCode::Char('t')));
    session3.handle_key(&mut editor3, KeyEvent::from(KeyCode::Left)); // Import
    session3.handle_key(&mut editor3, KeyEvent::from(KeyCode::Enter));
    for ch in "NOPE".chars() {
        session3.handle_key(&mut editor3, KeyEvent::from(KeyCode::Char(ch)));
    }
    session3.handle_key(&mut editor3, KeyEvent::from(KeyCode::Enter));
    assert!(session3.io_error);
    assert!(session3.message.is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

// ADR 0072: `Session::gamepad_context` must follow `Session::handle_key`
// dispatch precedence so sub-prompts opened over Board Info (like the board
// title string prompt) receive `TextPrompt` instead of `TextWindow`.
#[test]
fn gamepad_context_prioritizes_prompt_over_board_info() {
    let mut editor = Editor::new_world();
    let mut session = Session::new(&mut editor);
    assert_eq!(session.gamepad_context(), GamepadContext::Editor);

    // Open Board Info (`I`) -> TextWindow.
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Char('i')));
    assert!(session.board_info.is_some());
    assert_eq!(session.gamepad_context(), GamepadContext::TextWindow);

    // Select row 0 (`Title:`) -> opens PopupPromptString over Board Info.
    session.handle_key(&mut editor, KeyEvent::from(KeyCode::Enter));
    assert!(session.board_info.is_some());
    assert!(session.prompt.is_some());
    assert_eq!(session.gamepad_context(), GamepadContext::TextPrompt);
}
