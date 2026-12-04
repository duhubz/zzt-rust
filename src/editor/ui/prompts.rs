//! Editor sidebar prompts, popup prompts, and stat/category sidebar panels.

use crossterm::event::KeyCode;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::editor::elements::{category_heading, editor_element_def, menu_color};
use crate::editor::prompts::{
    CharacterPrompt, ChoicePrompt, DirectionPrompt, PromptOutcome, SliderPrompt, StringMode,
    StringPrompt, YesNoPrompt,
};
use crate::editor::text::TextWindow;
use crate::editor::{Editor, EditorError};
use crate::tui::cp437::cp437_char;
use crate::tui::render::{RenderOptions, dos_style};

use super::modals::{board_name, resolve_editor_world_path};
use super::{
    CategoryState, Flow, NewBoardPurpose, PendingAction, Session, StatEditorState, StatField,
    TextEditorState, TextTarget, dos_buffer_warning, next_text_window_id,
};

#[derive(Debug, Clone)]
pub(super) enum Prompt {
    String(StringPrompt),
    YesNo(YesNoPrompt),
    Choice(ChoicePrompt),
    Slider(SliderPrompt),
    Direction(DirectionPrompt),
    Character(CharacterPrompt),
}

impl Prompt {
    pub(super) fn handle_key(&mut self, code: KeyCode) -> PromptOutcome {
        match self {
            Prompt::String(prompt) => prompt.handle_key(code),
            Prompt::YesNo(prompt) => prompt.handle_key(code),
            Prompt::Choice(prompt) => prompt.handle_key(code),
            Prompt::Slider(prompt) => prompt.handle_key(code),
            Prompt::Direction(prompt) => prompt.handle_key(code),
            Prompt::Character(prompt) => prompt.handle_key(code),
        }
    }

    pub(super) fn title(&self) -> String {
        match self {
            Prompt::String(prompt) => prompt.label.clone(),
            Prompt::YesNo(prompt) => prompt.message.clone(),
            Prompt::Choice(prompt) => prompt.label.clone(),
            Prompt::Slider(prompt) => prompt.label.clone(),
            Prompt::Direction(prompt) => prompt.label.clone(),
            Prompt::Character(prompt) => prompt.label.clone(),
        }
    }

    /// `GameDebugPrompt` clears only rows 4/5 and writes the value at row 5
    /// (`SRC/GAME.PAS:1361-1364`).
    pub(super) fn debug_sidebar_cells(&self) -> Vec<Vec<(char, u8)>> {
        let mut rows = vec![vec![(' ', 0x11); 20]; 2];
        for row in &mut rows {
            row[0] = ('│', 0x11);
        }
        if let Prompt::String(prompt) = self {
            // `PromptString(63, 5, $1E, $0F, 11, ...)` fills row 5 with `$0F`
            // and row 4 with `$1E` across the 11-character width plus one cell
            // (`SRC/GAME.PAS:559-575`, `1361-1364`).
            for cell in &mut rows[0][3..=14] {
                *cell = (' ', 0x1E);
            }
            for cell in &mut rows[1][3..=13] {
                *cell = (' ', 0x0F);
            }
            put_text(&mut rows[1], 3, &prompt.value, 0x0F);
            put_char(
                &mut rows[0],
                3 + prompt.value.chars().count(),
                cp437_char(31),
                0x1F,
            );
        }
        rows
    }

    /// The reference `SidebarPrompt*` layouts (`SRC/GAME.PAS:427-557`,
    /// `631-644`). Each row is 20 cells wide and starts at local column 0.
    pub(super) fn sidebar_cells(&self) -> Vec<Vec<(char, u8)>> {
        let mut rows = vec![vec![(' ', 0x11); 20]; 3];
        // `SidebarClearLine` keeps the `#179` border at column 60
        // (`SRC/GAME.PAS:112-115`).
        for row in &mut rows {
            row[0] = ('│', 0x11);
        }
        match self {
            Prompt::String(prompt) => {
                // `SidebarPromptString`: label on row 3, value/extension on
                // row 5, cursor above the value (`SRC/GAME.PAS:631-644`).
                let label_start = 15usize.saturating_sub(prompt.label.chars().count());
                put_text(&mut rows[0], label_start, &prompt.label, 0x1F);
                // `PromptString` fills row 4 with `$1E` and row 5 with `$0F`
                // across the prompt width (`SRC/GAME.PAS:559-575`).
                for column in 3..=3 + prompt.width {
                    put_char(&mut rows[1], column, ' ', 0x1E);
                }
                for column in 3..3 + prompt.width {
                    put_char(&mut rows[2], column, ' ', 0x0F);
                }
                let cursor = 3 + prompt.value.chars().count();
                put_char(&mut rows[1], cursor, cp437_char(31), 0x1F);
                let mut extension = String::from("        ");
                extension.push_str(&prompt.extension);
                put_text(&mut rows[2], 3, &extension, 0x0F);
                put_text(&mut rows[2], 3, &prompt.value, 0x0F);
            }
            Prompt::YesNo(prompt) => {
                put_text(&mut rows[2], 3, &prompt.message, 0x1F);
                let cursor = 3 + prompt.message.chars().count();
                put_char(&mut rows[2], cursor, '_', 0x9E);
            }
            Prompt::Choice(prompt) => {
                // `SidebarPromptChoice` writes `Integer(editable) + $1E`; the
                // selected field is editable, so its label is `$1F`.
                put_text(&mut rows[0], 3, &prompt.label, 0x1F);
                let joined = prompt.choices.join(" ");
                put_text(&mut rows[2], 3, &joined, 0x1E);
                let offset: usize = prompt.choices[..prompt.selected]
                    .iter()
                    .map(|choice| choice.chars().count() + 1)
                    .sum();
                put_char(&mut rows[1], 3 + offset, cp437_char(31), 0x9F);
            }
            Prompt::Slider(prompt) => {
                // `SidebarPromptSlider` uses `Integer(editable) + $1E`.
                put_text(&mut rows[0], 3, &prompt.label, 0x1F);
                let bar = format!("{}....:....{}", prompt.start_char, prompt.end_char);
                put_text(&mut rows[2], 3, &bar, 0x1E);
                put_char(
                    &mut rows[1],
                    3 + prompt.value as usize + 1,
                    cp437_char(31),
                    0x9F,
                );
            }
            Prompt::Direction(prompt) => {
                // `SidebarPromptDirection` delegates to `SidebarPromptChoice`.
                put_text(&mut rows[0], 3, &prompt.label, 0x1F);
                let arrows = format!(
                    "{} {} {} {}",
                    cp437_char(24),
                    cp437_char(25),
                    cp437_char(27),
                    cp437_char(26)
                );
                put_text(&mut rows[2], 3, &arrows, 0x1E);
                put_char(
                    &mut rows[1],
                    3 + prompt.choice as usize * 2,
                    cp437_char(31),
                    0x9F,
                );
            }
            Prompt::Character(prompt) => {
                // `SidebarPromptCharacter` uses `Integer(editable) + $1E`.
                put_text(&mut rows[0], 3, &prompt.label, 0x1F);
                for offset in -4i16..=4 {
                    let value = (i16::from(prompt.value) + offset).rem_euclid(256) as u8;
                    put_char(
                        &mut rows[2],
                        (4 + (offset + 4)) as usize,
                        cp437_char(value),
                        0x1E,
                    );
                }
                put_char(&mut rows[1], 8, cp437_char(31), 0x9F);
            }
        }
        rows
    }
}

pub(super) fn put_char(row: &mut [(char, u8)], column: usize, character: char, attribute: u8) {
    if let Some(cell) = row.get_mut(column) {
        *cell = (character, attribute);
    }
}

pub(super) fn put_text(row: &mut [(char, u8)], column: usize, text: &str, attribute: u8) {
    for (offset, character) in text.chars().enumerate() {
        put_char(row, column + offset, character, attribute);
    }
}

/// Writes a stat field prompt's current value into the stat and the element's
/// `EditorStatSettings`, matching `EditorEditStatSettings`'s selected pass
/// (`SRC/EDITOR.PAS:411-468`). The reference prompts take their values by
/// `var`, so this runs for both Enter and Esc. Returns whether the action was a
/// stat field.
pub(super) fn apply_stat_field_value(
    editor: &mut Editor,
    prompt: &Prompt,
    action: PendingAction,
) -> bool {
    match (prompt, action) {
        (Prompt::Slider(prompt), PendingAction::StatP1(stat_id)) => {
            editor.set_stat_p1(stat_id, prompt.value);
            true
        }
        (Prompt::Character(prompt), PendingAction::StatP1(stat_id)) => {
            editor.set_stat_p1(stat_id, prompt.value);
            true
        }
        (Prompt::Slider(prompt), PendingAction::StatP2(stat_id)) => {
            editor.set_stat_p2_low(stat_id, prompt.value);
            true
        }
        (Prompt::Choice(prompt), PendingAction::StatBullet(stat_id)) => {
            editor.set_stat_bullet_type(stat_id, prompt.selected == 0);
            true
        }
        (Prompt::Direction(prompt), PendingAction::StatDir(stat_id)) => {
            let (delta_x, delta_y) = prompt.delta();
            editor.set_stat_direction(stat_id, delta_x, delta_y);
            true
        }
        _ => false,
    }
}

impl Session {
    pub(super) fn open_prompt(&mut self, prompt: Prompt, action: PendingAction) {
        self.prompt = Some((prompt, action));
    }

    pub(super) fn open_yes_no(
        &mut self,
        message: impl Into<String>,
        default: bool,
        action: PendingAction,
    ) {
        self.open_prompt(Prompt::YesNo(YesNoPrompt::new(message, default)), action);
    }

    pub(super) fn open_numeric(
        &mut self,
        label: impl Into<String>,
        extension: impl Into<String>,
        initial: impl Into<String>,
        action: PendingAction,
    ) {
        self.open_prompt(
            Prompt::String(
                StringPrompt::new(label, initial, StringMode::Numeric, 8).with_extension(extension),
            ),
            action,
        );
    }

    /// Board Info's `New title for board:` prompt (`SRC/EDITOR.PAS:303`).
    /// `PopupPromptString` clears the buffer before prompting, so the prompt
    /// opens blank and Esc restores that blank buffer (`SRC/GAME.PAS:1066-1067`,
    /// `559-608`); the input is capped at `TextWindowWidth - 16` = 34.
    pub(super) fn open_title(&mut self, label: impl Into<String>, action: PendingAction) {
        self.open_prompt(
            Prompt::String(StringPrompt::new(label, "", StringMode::Any, 34)),
            action,
        );
    }

    /// `EditorAppendBoard`'s `Room's Title:` prompt (`SRC/EDITOR.PAS:63-65`).
    /// It opens blank and caps at 34 characters like the rename prompt, and
    /// the caller repeats it until the board name is non-empty, so Esc does
    /// not cancel a new board.
    pub(super) fn open_new_board_title(&mut self, purpose: NewBoardPurpose) {
        self.open_title("Room's Title:", PendingAction::NewBoardTitle(purpose));
    }

    pub(super) fn open_save_prompt(&mut self, editor: &Editor, flow: Flow) {
        // `GameWorldSave('Save world:', LoadedGameFileName, '.ZZT')` uses the
        // loaded file name without the extension (`SRC/GAME.PAS:815-827`,
        // `SRC/EDITOR.PAS:756-761`). `EditorAskSaveChanged` uses the
        // colon-less `'Save world'` label (`SRC/EDITOR.PAS:206`).
        let label = match flow {
            Flow::Stay => "Save world:",
            Flow::Quit | Flow::Load | Flow::NewWorld => "Save world",
        };
        // The reference prompt is an 8.3 DOS filename prompt; clamp and
        // uppercase the loaded stem to match it.
        let value = editor
            .path
            .as_ref()
            .and_then(|path| path.file_stem())
            .map(|stem| {
                stem.to_string_lossy()
                    .to_ascii_uppercase()
                    .chars()
                    .take(8)
                    .collect::<String>()
            })
            .unwrap_or_default();
        self.open_prompt(
            Prompt::String(
                StringPrompt::new(label, value, StringMode::Alphanumeric, 8).with_extension(".ZZT"),
            ),
            PendingAction::SavePath(flow),
        );
    }

    pub(super) fn perform_flow(&mut self, editor: &mut Editor, flow: Flow) {
        match flow {
            Flow::Quit => {
                // `EditorAskSaveChanged` sets `World.Info.Name := LoadedGameFileName`
                // even when quitting without saving (`SRC/EDITOR.PAS:207`).
                editor.sync_world_name_from_path();
                self.quit = true;
            }
            // `L` calls `GameWorldLoad('.ZZT')` directly (`SRC/EDITOR.PAS:733-735`).
            Flow::Load => self.open_load_picker(editor),
            Flow::NewWorld => {
                editor.new_world_state();
                self.reset_modals();
            }
            Flow::Stay => {}
        }
    }

    pub(super) fn handle_prompt_key(&mut self, editor: &mut Editor, code: KeyCode) {
        let Some((mut prompt, action)) = self.prompt.take() else {
            return;
        };
        let yes_no_answer = if matches!(prompt, Prompt::YesNo(_)) {
            Some(matches!(code, KeyCode::Char('y') | KeyCode::Char('Y')))
        } else {
            None
        };
        match prompt.handle_key(code) {
            PromptOutcome::Pending => self.prompt = Some((prompt, action)),
            PromptOutcome::Cancelled => match action {
                // `PopupPromptString` writes the restored (blank) buffer back
                // into the board name (`SRC/GAME.PAS:1066-1068`, `606-608`),
                // so Esc on the rename prompt clears the title.
                PendingAction::BoardTitle => {
                    if let Prompt::String(prompt) = prompt {
                        editor.set_board_name(&prompt.value);
                    }
                    // `PopupPromptString` redraws `(4..=54, 19..=24)` before
                    // returning (`SRC/GAME.PAS:1068-1070`).
                    redraw_popup_tiles(editor);
                    self.board_info = None;
                    // `EditorEditBoardInfo` closes the window after the popup
                    // returns (`SRC/EDITOR.PAS:302-306`), and `I` then runs
                    // `TransitionDrawToBoard` (`918-921`).
                    editor.draw_transition();
                }
                PendingAction::BoardMaxShots | PendingAction::BoardTimeLimit => {
                    // `EditorEditBoardInfo` continues its `repeat` loop after
                    // the numeric prompt returns, so Esc on the prompt keeps the
                    // window open on the same line
                    // (`SRC/EDITOR.PAS:307-313`, `331-337`, `347`).
                }
                // `EditorAppendBoard` repeats the blank title prompt until the
                // name is non-empty (`SRC/EDITOR.PAS:63-65`).
                PendingAction::NewBoardTitle(purpose) => {
                    redraw_popup_tiles(editor);
                    self.open_new_board_title(purpose);
                }
                PendingAction::StatP1(_)
                | PendingAction::StatP2(_)
                | PendingAction::StatBullet(_)
                | PendingAction::StatDir(_) => {
                    // `SidebarPrompt*` keeps the changed value on Esc, and
                    // `EditorEditStatSettings` copies it into the element
                    // default for a selected pass without checking Esc
                    // (`SRC/GAME.PAS:427-557`, `SRC/EDITOR.PAS:411-468`).
                    apply_stat_field_value(editor, &prompt, action);
                    self.close_stat_editor(editor, true);
                }
                // `GameDebugPrompt` still refreshes `DebugEnabled` when the
                // prompt is cancelled with an empty buffer (`GAME.PAS:1360-1380`).
                PendingAction::Debug => {
                    let stale = match &prompt {
                        Prompt::String(prompt) => prompt.stale_first(),
                        _ => 0,
                    };
                    editor.debug_command(&crate::tui::game_flow::effective_debug_input("", stale));
                    self.pending_debug_cue = true;
                }
                // `EditorAskSaveChanged` leaves `KEY_ESCAPE` set and the caller
                // cancels the quit/load/new-world (`SRC/EDITOR.PAS:733-735`,
                // `773-777`, `926-933`).
                _ => {}
            },
            PromptOutcome::Accepted => {
                self.apply_prompt(editor, prompt, action, yes_no_answer);
            }
        }
        let clears_marker_row = matches!(
            action,
            PendingAction::SavePath(_)
                | PendingAction::Debug
                | PendingAction::BoardMaxShots
                | PendingAction::BoardTimeLimit
                | PendingAction::ConfirmClearBoard
                | PendingAction::ConfirmNewWorld
                | PendingAction::ConfirmAddBoard
                | PendingAction::ConfirmSaveFirst(_)
                | PendingAction::NewBoardTitle(_)
                | PendingAction::TransferBoard
                | PendingAction::ImportBoard
                | PendingAction::ExportBoard
                | PendingAction::EditHelp
        );
        if clears_marker_row && self.prompt.is_none() && self.text.is_none() && self.stat.is_none()
        {
            // These prompts return to `EditorDrawSidebar`, which resets the
            // marker row and runs the copied-tile preview's draw procedure
            // (`SRC/EDITOR.PAS:136-140`, `760-800`, `904-912`). The
            // `PopupPromptString` board-title prompt and the save-first prompt
            // do not.
            editor.clear_marker_spans();
            editor.draw_sidebar();
        }
    }

    pub(super) fn apply_prompt(
        &mut self,
        editor: &mut Editor,
        prompt: Prompt,
        action: PendingAction,
        yes_no_answer: Option<bool>,
    ) {
        match (prompt, action) {
            (Prompt::String(prompt), PendingAction::SavePath(flow)) => {
                // `EditorLoop` `S` clears `wasModified := false` whenever the
                // save prompt is accepted (`InputKeyPressed <> KEY_ESCAPE`),
                // even if the write fails or the filename is empty
                // (`SRC/EDITOR.PAS:757-759`).
                if flow == Flow::Stay {
                    editor.was_modified = false;
                }
                if let Some(path) = resolve_editor_world_path(editor, &prompt.value) {
                    match editor.save(&path) {
                        Ok(()) => {
                            // Keep only the ADR 0037 `> 20,000`-byte warning
                            // (`DIV-100`).
                            let warning = dos_buffer_warning(editor);
                            if !warning.is_empty() {
                                self.set_message(warning.trim_start().to_string());
                            }
                            self.perform_flow(editor, flow);
                        }
                        Err(_) => {
                            self.open_io_error();
                        }
                    }
                }
            }
            (Prompt::String(prompt), PendingAction::BoardTitle) => {
                editor.set_board_name(&prompt.value);
                // `PopupPromptString` redraws `(4..=54, 19..=24)` before
                // returning (`SRC/GAME.PAS:1068-1070`).
                redraw_popup_tiles(editor);
                // The Board Info window stays open under `PopupPromptString`
                // and closes after it returns (`SRC/EDITOR.PAS:302-306`).
                self.board_info = None;
                editor.draw_transition();
            }
            (Prompt::String(prompt), PendingAction::BoardMaxShots) => {
                // `Val` stores the low 8 bits of a `LongInt`-fitting value
                // (DIV-123, RUNTIME-CONFIRMED).
                if let Some(value) = crate::oop::tokenizer::tp_val_u8(&prompt.value) {
                    editor.set_board_max_shots(value);
                }
            }
            (Prompt::String(prompt), PendingAction::BoardTimeLimit) => {
                if let Some(value) = crate::oop::tokenizer::tp_val_i16(&prompt.value) {
                    editor.set_board_time_limit(value);
                }
            }
            (Prompt::String(prompt), PendingAction::NewBoardTitle(purpose)) => {
                redraw_popup_tiles(editor);
                if prompt.value.is_empty() {
                    self.open_new_board_title(purpose);
                    return;
                }
                if purpose == NewBoardPurpose::Entry {
                    // `EditorAppendBoard` sets `Board.Name` without
                    // `wasModified` (`SRC/EDITOR.PAS:51-69`, DIV-129) and ends
                    // with `TransitionDrawToBoard`, so the title stays erased
                    // until a later refresh.
                    editor.board_mut().name.assign(&prompt.value);
                    editor.draw_transition();
                    return;
                }
                let source_board = editor.board_index;
                match editor.append_board(&prompt.value) {
                    Ok(index) => match purpose {
                        NewBoardPurpose::Entry => {}
                        NewBoardPurpose::Switch => {
                            // `B` runs `BoardChange(i)` + `EditorDrawRefresh`
                            // after `EditorAppendBoard` (`SRC/EDITOR.PAS:787-796`).
                            editor.draw_refresh();
                        }
                        NewBoardPurpose::Neighbor(slot) => {
                            let _ = editor.set_board_neighbor_on(source_board, slot, index as u8);
                            self.board_info = None;
                            // Closing the Board Info window runs
                            // `TransitionDrawToBoard` (`SRC/EDITOR.PAS:918-921`).
                            editor.draw_transition();
                        }
                        NewBoardPurpose::StatBoard(stat_id) => {
                            editor.set_stat_board_on(source_board, stat_id, index as u8);
                            // `EditorAppendBoard` leaves the editor on the new
                            // board (`SRC/EDITOR.PAS:478-484`, `51-69`); the
                            // reference's later `Board.Stats[statId]` copy then
                            // indexes the new board with the old stat id. The
                            // field flow ends here, and `copy_stat` is
                            // bounds-guarded, so an absent index keeps the
                            // previous copy (DIV-241).
                            self.advance_stat_field(editor);
                        }
                    },
                    Err(error) => {
                        // `EditorAppendBoard` no-ops at `MAX_BOARD`; the stat
                        // settings pass still stores the attempted board index
                        // and continues the field flow (`SRC/EDITOR.PAS:478-484`,
                        // `518-524`).
                        if matches!(error, EditorError::BoardLimit)
                            && let NewBoardPurpose::StatBoard(stat_id) = purpose
                        {
                            let attempted = editor.world.boards.len() as u8;
                            editor.set_stat_board_on(source_board, stat_id, attempted);
                            self.advance_stat_field(editor);
                        }
                    }
                }
            }
            (Prompt::YesNo(_), PendingAction::ConfirmSaveFirst(flow)) => {
                if yes_no_answer.unwrap_or(false) {
                    self.open_save_prompt(editor, flow);
                } else {
                    self.perform_flow(editor, flow);
                }
            }
            (Prompt::YesNo(_), PendingAction::ConfirmClearBoard) => {
                if yes_no_answer.unwrap_or(false) {
                    editor.clear_board();
                    editor.clear_marker_spans();
                }
            }
            (Prompt::YesNo(_), PendingAction::ConfirmNewWorld) => {
                if yes_no_answer.unwrap_or(false) {
                    if editor.was_modified {
                        self.open_yes_no(
                            "Save first? ",
                            true,
                            PendingAction::ConfirmSaveFirst(Flow::NewWorld),
                        );
                    } else {
                        self.perform_flow(editor, Flow::NewWorld);
                    }
                }
            }
            (Prompt::YesNo(_), PendingAction::ConfirmAddBoard) => {
                // `B` asks `SidebarPromptYesNo('Add new board? ', false)` when
                // the selected row is past the last board (`SRC/EDITOR.PAS:790-792`).
                if yes_no_answer.unwrap_or(false) {
                    // `EditorAppendBoard` no-ops at `MAX_BOARD` before prompting
                    // (`SRC/EDITOR.PAS:53-68`); `BoardChange` then reloads the
                    // current board because the index is past the count.
                    if editor.world.boards.len() > crate::editor::MAX_BOARD {
                        let current = editor.board_index;
                        let _ = editor.select_board(current);
                        editor.clear_marker_spans();
                    } else {
                        self.open_new_board_title(NewBoardPurpose::Switch);
                    }
                } else {
                    // No reloads the current board through `BoardChange`
                    // (`SRC/EDITOR.PAS:793-794`).
                    let current = editor.board_index;
                    let _ = editor.select_board(current);
                    editor.clear_marker_spans();
                }
            }
            (Prompt::Choice(prompt), PendingAction::TransferBoard) => {
                // `EditorTransferBoard` starts on `Export` (`SRC/EDITOR.PAS:534-535`).
                let import = prompt.selected == 0;
                self.open_prompt(
                    Prompt::String(
                        StringPrompt::new(
                            if import {
                                "Import board"
                            } else {
                                "Export board"
                            },
                            editor.saved_board_file_name.clone(),
                            StringMode::Alphanumeric,
                            8,
                        )
                        .with_extension(".BRD"),
                    ),
                    if import {
                        PendingAction::ImportBoard
                    } else {
                        PendingAction::ExportBoard
                    },
                );
            }
            (Prompt::String(prompt), PendingAction::ImportBoard) => {
                // `SidebarPromptString` takes the filename as a `var` parameter
                // (`SRC/GAME.PAS:631-645`), so Enter stores the typed name even
                // when the import fails or the name is empty; only Esc restores
                // the old buffer.
                editor.saved_board_file_name = prompt.value.clone();
                if prompt.value.is_empty() {
                    return;
                }
                match editor.import_board(&prompt.value) {
                    Ok(_) => {
                        // `EditorTransferBoard` refreshes without a success
                        // notice (`SRC/EDITOR.PAS:528-563`, DIV-240).
                    }
                    Err(_) => {
                        self.open_io_error();
                    }
                }
            }
            (Prompt::String(prompt), PendingAction::ExportBoard) => {
                editor.saved_board_file_name = prompt.value.clone();
                if prompt.value.is_empty() {
                    return;
                }
                match editor.export_board(&prompt.value) {
                    Ok(_) => {
                        // `EditorTransferBoard` shows no notice on a normal
                        // export (`SRC/EDITOR.PAS:564-586`, DIV-240); surface
                        // only the ADR 0037 DOS-buffer safety warning when due.
                        let warning = dos_buffer_warning(editor);
                        if !warning.is_empty() {
                            self.set_message(warning.trim_start().to_string());
                        }
                    }
                    Err(_) => {
                        self.open_io_error();
                    }
                }
            }
            (Prompt::String(prompt), PendingAction::EditHelp) => {
                if prompt.value.is_empty() {
                    return;
                }
                match editor.read_help_file(&prompt.value) {
                    Ok((path, lines)) => {
                        let mut window = TextWindow::from_data(b"");
                        window.lines = if lines.is_empty() {
                            vec![Vec::new()]
                        } else {
                            lines
                        };
                        self.text = Some(TextEditorState {
                            window_id: next_text_window_id(),
                            target: TextTarget::HelpFile(path),
                            title: format!("Editing {}", prompt.value.to_ascii_uppercase()),
                            window,
                        });
                    }
                    Err(_) => {
                        self.open_io_error();
                    }
                }
            }
            (Prompt::String(prompt), PendingAction::Debug) => {
                // `GameDebugPrompt` applies the command and refreshes the
                // sidebar; it does not report a `Debug: ...` message (DIV-070).
                // An erased `+`/`-` survives in the stale `input[1]` byte.
                editor.debug_command(&crate::tui::game_flow::effective_debug_input(
                    &prompt.value,
                    prompt.stale_first(),
                ));
                self.pending_debug_cue = true;
            }
            (prompt, action) => {
                // Stat field prompts write their value into the stat and the
                // element default on both Enter and Esc
                // (`SRC/EDITOR.PAS:411-468`).
                if apply_stat_field_value(editor, &prompt, action) {
                    self.advance_stat_field(editor);
                }
            }
        }
    }
}

pub(super) fn slider_chars(prompt: &str) -> (char, char) {
    let bytes = prompt.as_bytes();
    if bytes.len() >= 3 && bytes[bytes.len() - 3] == b';' {
        (
            bytes[bytes.len() - 2] as char,
            bytes[bytes.len() - 1] as char,
        )
    } else {
        ('1', '9')
    }
}

/// `SidebarPromptSlider` strips a trailing `;XY` range suffix before drawing
/// the label (`SRC/GAME.PAS:463-470`).
pub(super) fn slider_label(prompt: &str) -> &str {
    let bytes = prompt.as_bytes();
    if bytes.len() >= 3 && bytes[bytes.len() - 3] == b';' {
        prompt.get(..prompt.len() - 3).unwrap_or(prompt)
    } else {
        prompt
    }
}

/// The sidebar row where a `SidebarPrompt*` is drawn. `None` keeps the
/// reference `PopupPromptString` popups as modals (`SRC/GAME.PAS:1055`).
pub(super) fn sidebar_prompt_y(
    action: PendingAction,
    stat: Option<&StatEditorState>,
) -> Option<usize> {
    match action {
        // `PopupPromptString` board-title prompts are centered popups
        // (`SRC/GAME.PAS:1055-1096`); the save prompt is a reference
        // `SidebarPromptString` (`SRC/GAME.PAS:631-644`).
        PendingAction::BoardTitle | PendingAction::NewBoardTitle(_) => None,
        PendingAction::StatP1(_) => stat.and_then(|state| stat_field_y(state, StatField::P1)),
        PendingAction::StatP2(_) => stat.and_then(|state| stat_field_y(state, StatField::P2)),
        PendingAction::StatBullet(_) => {
            stat.and_then(|state| stat_field_y(state, StatField::Bullet))
        }
        PendingAction::StatDir(_) => {
            stat.and_then(|state| stat_field_y(state, StatField::Direction))
        }
        _ => Some(3),
    }
}

pub(super) fn stat_field_y(state: &StatEditorState, field: StatField) -> Option<usize> {
    if field == StatField::Text {
        return None;
    }
    let mut y = 9;
    for candidate in &state.fields {
        if *candidate == field {
            return Some(y);
        }
        // `EditorEditStatSettings` opens a text window for `Text` without
        // advancing `iy`; every other parameter advances by four rows
        // (`SRC/EDITOR.PAS:409-468`).
        if *candidate != StatField::Text {
            y += 4;
        }
    }
    None
}

pub(super) fn blank_sidebar() -> Vec<Vec<(char, u8)>> {
    let mut rows = vec![vec![(' ', 0x11); 20]; 25];
    for row in &mut rows {
        row[0] = ('│', 0x11);
    }
    rows
}

/// `EditorOpenEditTextWindow` clears the sidebar and writes the edit hints at
/// columns 61/64 (`SRC/EDITOR.PAS:1003-1019`). The insert-mode indicator stays
/// at `(77, 14)` (`SRC/TXTWIND.PAS:405-408`).
pub(super) fn text_editor_sidebar_cells(window: &TextWindow) -> Vec<Vec<(char, u8)>> {
    let mut rows = blank_sidebar();
    put_text(&mut rows[4], 1, " Return ", 0x30);
    put_text(&mut rows[5], 4, " Insert line", 0x1F);
    put_text(&mut rows[7], 1, " Ctrl-Y ", 0x70);
    put_text(&mut rows[8], 4, " Delete line", 0x1F);
    put_text(&mut rows[10], 1, " Cursor keys ", 0x30);
    put_text(&mut rows[11], 4, " Move cursor", 0x1F);
    put_text(&mut rows[13], 1, " Insert ", 0x70);
    put_text(&mut rows[14], 4, " Insert mode: ", 0x1F);
    put_text(
        &mut rows[14],
        17,
        if window.insert_mode { "on " } else { "off" },
        0x1E,
    );
    put_text(&mut rows[16], 1, " Delete ", 0x30);
    put_text(&mut rows[17], 4, " Delete char", 0x1F);
    put_text(&mut rows[19], 1, " Escape ", 0x70);
    put_text(&mut rows[20], 4, " Exit editor", 0x1F);
    rows
}

pub(super) fn stat_editor_sidebar_cells(
    editor: &Editor,
    state: &StatEditorState,
) -> Vec<Vec<(char, u8)>> {
    let mut rows = blank_sidebar();
    let Some(element) = editor.stat_element(state.stat_id) else {
        put_text(&mut rows[6], 4, "Stat unavailable", 0x1F);
        return rows;
    };
    let def = editor_element_def(element);
    let stat = &editor.board().stats[state.stat_id];
    put_text(&mut rows[6], 4, category_heading(element), 0x1E);
    put_text(&mut rows[7], 4, def.name, 0x1F);

    // `EditorEditStatSettings` draws each applicable parameter at `iy = 9`,
    // advancing four rows per parameter; `Text` opens a window without a
    // sidebar row (`SRC/EDITOR.PAS:409-492`).
    let mut y = 9usize;
    for (field_index, field) in state.fields.iter().enumerate() {
        // `EditorEditStatSettings` runs a non-editable pass that draws every
        // prompt with `$1E`, then an editable pass that redraws each selected
        // prompt with `Integer(editable) + $1E = $1F` (`SRC/GAME.PAS:430`,
        // `472`, `506`). Passed fields keep the `$1F` from their editable pass;
        // later fields stay `$1E`.
        let label_attr = if field_index <= state.field_index {
            0x1F
        } else {
            0x1E
        };
        match field {
            StatField::P1 => {
                if def.param_text_name.is_empty() {
                    let (start, end) = slider_chars(def.param1_name);
                    put_text(&mut rows[y], 3, slider_label(def.param1_name), label_attr);
                    put_text(&mut rows[y + 2], 3, &format!("{start}....:....{end}"), 0x1E);
                    put_char(
                        &mut rows[y + 1],
                        3 + stat.p1 as usize + 1,
                        cp437_char(31),
                        0x1F,
                    );
                } else {
                    put_text(&mut rows[y], 3, def.param1_name, label_attr);
                    for offset in -4i16..=4 {
                        let value = (i16::from(stat.p1) + offset).rem_euclid(256) as u8;
                        put_char(
                            &mut rows[y + 2],
                            (4 + (offset + 4)) as usize,
                            cp437_char(value),
                            0x1E,
                        );
                    }
                    put_char(&mut rows[y + 1], 8, cp437_char(31), 0x1F);
                }
                y += 4;
            }
            StatField::Text => {}
            StatField::P2 => {
                let value = stat.p2 & 0x7F;
                let (start, end) = slider_chars(def.param2_name);
                put_text(&mut rows[y], 3, slider_label(def.param2_name), label_attr);
                put_text(&mut rows[y + 2], 3, &format!("{start}....:....{end}"), 0x1E);
                put_char(
                    &mut rows[y + 1],
                    3 + value as usize + 1,
                    cp437_char(31),
                    0x1F,
                );
                y += 4;
            }
            StatField::Bullet => {
                let selected = usize::from(stat.p2 & 0x80 != 0);
                put_text(&mut rows[y], 3, def.param_bullet_type_name, label_attr);
                put_text(&mut rows[y + 2], 3, "Bullets Stars", 0x1E);
                let offset = if selected == 0 { 0 } else { "Bullets ".len() };
                put_char(&mut rows[y + 1], 3 + offset, cp437_char(31), 0x1F);
                y += 4;
            }
            StatField::Direction => {
                let selected = direction_choice(stat.step_x, stat.step_y);
                put_text(&mut rows[y], 3, def.param_dir_name, label_attr);
                put_text(
                    &mut rows[y + 2],
                    3,
                    &format!(
                        "{} {} {} {}",
                        cp437_char(24),
                        cp437_char(25),
                        cp437_char(27),
                        cp437_char(26)
                    ),
                    0x1E,
                );
                put_char(
                    &mut rows[y + 1],
                    3 + selected as usize * 2,
                    cp437_char(31),
                    0x1F,
                );
                y += 4;
            }
            StatField::Board => {
                let name: String = board_name(editor, stat.p3 as usize, true)
                    .chars()
                    .take(10)
                    .collect();
                put_text(&mut rows[y], 3, &format!("Room: {name}"), 0x1F);
                y += 4;
            }
        }
    }
    rows
}

pub(super) fn category_sidebar_cells(
    state: &CategoryState,
    cursor_color: u8,
    editor_elements_active: bool,
) -> Vec<Vec<(char, u8)>> {
    let mut rows = blank_sidebar();
    // `EditorLoop` starts `i := 3`, increments once for a heading, then once
    // per element, and clears rows 3..20 (`SRC/EDITOR.PAS:808-842`).
    let mut row = 3usize;
    let mut last_heading = "";
    for element in &state.elements {
        let def = editor_element_def(*element);
        if !def.category_name.is_empty() && def.category_name != last_heading {
            row += 1;
            if row > 20 {
                break;
            }
            put_text(&mut rows[row], 5, def.category_name, 0x1E);
            last_heading = def.category_name;
            row += 1;
        }
        if row > 20 {
            break;
        }
        let shortcut_attr = (((row % 2) << 6) + 0x30) as u8;
        put_char(&mut rows[row], 1, ' ', shortcut_attr);
        put_char(&mut rows[row], 2, def.shortcut as char, shortcut_attr);
        put_char(&mut rows[row], 3, ' ', shortcut_attr);
        put_text(&mut rows[row], 5, def.name, 0x1F);
        // `EditorDrawSidebar`'s category menu derives the glyph color from
        // `cursorColor` for choice-colored elements (`SRC/EDITOR.PAS:828-838`),
        // so the preview follows the selected paint color. `WorldCreate` on `N`/
        // refused `L` runs `InitElementsGame`,
        // reverting `E_INVISIBLE` from `#176` to `' '`.
        let glyph_byte = if *element == crate::engine::E_INVISIBLE && !editor_elements_active {
            b' '
        } else {
            crate::editor::elements::editor_element_character(*element)
        };
        put_char(
            &mut rows[row],
            18,
            cp437_char(glyph_byte),
            menu_color(*element, cursor_color),
        );
        row += 1;
    }
    rows
}

/// `SidebarPromptDirection` maps `StepX`/`StepY` to the arrow choice
/// (`SRC/GAME.PAS:546-553`).
pub(super) fn direction_choice(step_x: i16, step_y: i16) -> u8 {
    if step_y == -1 {
        0
    } else if step_y == 1 {
        1
    } else if step_x == -1 {
        2
    } else {
        3
    }
}

/// `PopupPromptString` redraws `(4..=54, 19..=24)` on close
/// (`for y := 18 to 23 do for x := 3 to TextWindowWidth + 3 do BoardDrawTile(x + 1, y + 1)`,
/// `SRC/GAME.PAS:1068-1070`).
pub(super) fn redraw_popup_tiles(editor: &mut Editor) {
    for y in 19..=24 {
        for x in 4..=54 {
            editor.draw_tile(x, y);
        }
    }
}

/// Builds the six-row `PopupPromptString` popup (`SRC/GAME.PAS:1055-1067`):
/// a 50-column text-window frame drawn at screen `(3, 18)`..`(3, 23)`, with the
/// centered question on row 19, the `$4F` arrow row on row 21, and the `$4E`
/// input row on row 22.
pub(super) fn popup_prompt_cells(prompt: &Prompt) -> Vec<Vec<(char, u8)>> {
    let inner: Vec<char> = std::iter::repeat_n(cp437_char(205), 45).collect();
    let mut rows = vec![vec![(' ', 0x4F); 49]; 6];

    let top: Vec<char> = [cp437_char(198), cp437_char(209)]
        .into_iter()
        .chain(inner.iter().copied())
        .chain([cp437_char(209), cp437_char(181)])
        .collect();
    let text: Vec<char> = [(' ', cp437_char(179))]
        .into_iter()
        .flat_map(|(space, border)| [space, border])
        .chain(std::iter::repeat_n(' ', 45))
        .chain([cp437_char(179), ' '])
        .collect();
    let sep: Vec<char> = [(' ', cp437_char(198))]
        .into_iter()
        .flat_map(|(space, border)| [space, border])
        .chain(inner.iter().copied())
        .chain([cp437_char(181), ' '])
        .collect();
    let bottom: Vec<char> = [cp437_char(198), cp437_char(207)]
        .into_iter()
        .chain(inner.iter().copied())
        .chain([cp437_char(207), cp437_char(181)])
        .collect();

    for (column, character) in top.into_iter().enumerate() {
        rows[0][column] = (character, 0x4F);
    }
    for row in [1usize, 3, 4] {
        for (column, character) in text.iter().copied().enumerate() {
            rows[row][column] = (character, 0x4F);
        }
    }
    for (column, character) in sep.into_iter().enumerate() {
        rows[2][column] = (character, 0x4F);
    }
    for (column, character) in bottom.into_iter().enumerate() {
        rows[5][column] = (character, 0x4F);
    }

    let question = prompt.title();
    let question_len = question.chars().count();
    let question_start = 1 + (50usize.saturating_sub(question_len)) / 2;
    for (offset, character) in question.chars().enumerate() {
        let column = question_start + offset;
        if column < rows[1].len() {
            rows[1][column] = (character, 0x4F);
        }
    }

    let value = match prompt {
        Prompt::String(prompt) => prompt.value.clone(),
        _ => String::new(),
    };
    // `PromptString(10, 22, $4F, $4E, TextWindowWidth - 16, ...)`
    // (`SRC/GAME.PAS:1067`): the popup starts at screen column 3, so the input
    // is local columns 7..=40 and the arrow row clears 7..=41.
    rows[3][7..=41].fill((' ', 0x4F));
    rows[4][7..=40].fill((' ', 0x4E));
    for (offset, character) in value.chars().enumerate() {
        let column = 7 + offset;
        if column <= 40 {
            rows[4][column] = (character, 0x4E);
        }
    }
    let cursor = (7 + value.chars().count()).min(41);
    rows[3][cursor] = (cp437_char(31), 0x4F);
    rows
}

pub(super) fn render_popup_prompt(
    frame: &mut ratatui::Frame<'_>,
    board_area: Rect,
    prompt: &Prompt,
    options: RenderOptions,
) {
    let rows = popup_prompt_cells(prompt);
    let area = Rect {
        x: board_area.x + 3,
        y: board_area.y + 18,
        width: 49.min(board_area.width.saturating_sub(3)),
        height: 6.min(board_area.height.saturating_sub(18)),
    };
    let lines: Vec<Line<'static>> = rows
        .into_iter()
        .map(|row| {
            Line::from(
                row.into_iter()
                    .map(|(character, attr)| {
                        Span::styled(character.to_string(), dos_style(options, attr))
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), area);
}
