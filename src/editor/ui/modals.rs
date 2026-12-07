//! Editor modals: stat editor, board/load lists, category picker, Board Info, and help viewer.

use std::path::{Path, PathBuf};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::editor::elements::{editor_element_def, placement_color};
use crate::editor::prompts::{CharacterPrompt, ChoicePrompt, DirectionPrompt, SliderPrompt};
use crate::editor::render;
use crate::editor::text::{TextEditOutcome, TextWindow};
use crate::editor::{Editor, add_stat, move_stat, remove_stat, stat_template_default};
use crate::engine::{E_PLAYER, MAX_ELEMENT, element_def};
use crate::tui::cp437::cp437_char;

use super::prompts::{Prompt, slider_chars, slider_label};
use super::{
    CategoryState, Flow, ListPurpose, ListState, NEIGHBOR_BOARD_TITLES, NewBoardPurpose,
    PendingAction, Session, StatEditorState, StatField, TextEditorState, TextTarget,
    next_text_window_id,
};

impl Session {
    pub(super) fn close_board_info(&mut self, editor: &mut Editor) {
        self.board_info = None;
        // `I` calls `TransitionDrawToBoard` after `EditorEditBoardInfo` closes
        // (`SRC/EDITOR.PAS:918-921`).
        editor.draw_transition();
    }

    /// `TextWindowSelect`'s Enter/Shift branch for the file viewer
    /// (`SRC/TXTWIND.PAS:291-334`). A `!` line strips the `!` and any `;`
    /// suffix; `!-FILE` opens that file, otherwise the viewer jumps to the
    /// matching `:label` case-insensitively and stays open. A non-`!` line
    /// closes the viewer, and a missing label also closes it because the
    /// reference leaves `InputKeyPressed = KEY_ENTER` set (`293`, `362`).
    pub(super) fn record_help_residue(&self, editor: &mut Editor) {
        let view = crate::tui::text_window::View::new("World editor help", &self.help_lines)
            .selected(self.help_selected)
            .viewing_file(true);
        let overflow = crate::tui::text_window::overflow_cells(&view);
        editor.record_help_overflow(
            (crate::tui::text_window::X, crate::tui::text_window::Y),
            &overflow,
        );
    }

    /// Writes the current editor help file to `<stem>.TXT` beside the world
    /// (`TextWindowPrint`, `SRC/TXTWIND.PAS:232-263`, `340-341`, `DIV-050`).
    pub(super) fn print_help(&self, editor: &Editor) -> Result<PathBuf, String> {
        let directory = crate::fsutil::asset_directory(editor.path.as_deref());
        let stem = self
            .help_filename
            .rsplit_once('.')
            .map(|(stem, _)| stem)
            .filter(|stem| !stem.is_empty())
            .unwrap_or(&self.help_filename);
        let path = directory.join(format!("{stem}.TXT"));
        if crate::tui::game_flow::print_target_is_source(&path, &self.help_filename) {
            return Err(format!("Refusing to overwrite {}", path.display()));
        }
        let text = crate::tui::game_flow::format_print_text(&self.help_lines);
        crate::fsutil::write_atomic(&path, text.as_bytes()).map_err(|error| error.to_string())?;
        Ok(path)
    }

    pub(super) fn activate_help_line(&mut self, editor: &mut Editor) -> bool {
        let Some(line) = self.help_lines.get(self.help_selected).cloned() else {
            self.help = false;
            return false;
        };
        if !line.starts_with('!') {
            self.help = false;
            return false;
        }
        let pointer = line[1..].split(';').next().unwrap_or("");
        if let Some(filename) = pointer.strip_prefix('-') {
            match load_editor_text_file(editor, filename) {
                Some((lines, loaded_name)) if !lines.is_empty() => {
                    self.help_lines = lines;
                    self.help_filename = loaded_name;
                    self.help_selected = 0;
                    self.help_hint_shown = false;
                    // A file link replaces the viewer contents in place; it does
                    // not run `TextWindowDrawClose`/`DrawOpen`
                    // (`SRC/TXTWIND.PAS:300-312`).
                    self.text_animator.borrow_mut().replace_in_place();
                }
                _ => {
                    self.help = false;
                }
            }
            return true;
        }
        let target = format!(":{pointer}");
        if let Some(index) = self.help_lines.iter().position(|line| {
            line.get(..target.len())
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case(&target))
        }) {
            self.help_selected = index;
        } else {
            self.help = false;
        }
        false
    }

    pub(super) fn request_quit(&mut self, editor: &mut Editor) {
        if editor.was_modified {
            self.open_yes_no(
                "Save first? ",
                true,
                PendingAction::ConfirmSaveFirst(Flow::Quit),
            );
        } else {
            editor.sync_world_name_from_path();
            self.quit = true;
        }
    }

    pub(super) fn request_load(&mut self, editor: &mut Editor) {
        if editor.was_modified {
            self.open_yes_no(
                "Save first? ",
                true,
                PendingAction::ConfirmSaveFirst(Flow::Load),
            );
        } else {
            self.open_load_picker(editor);
        }
    }

    pub(super) fn open_stat_editor(&mut self, editor: &mut Editor, stat_id: usize, added: bool) {
        let Some(element) = editor.stat_element(stat_id) else {
            return;
        };
        // `EditorEditStat` sets `wasModified := true` unconditionally before the
        // settings passes (`SRC/EDITOR.PAS:501`), even when the stat is opened
        // and cancelled.
        editor.was_modified = true;
        let def = editor_element_def(element);
        if !def.param1_name.is_empty()
            && !def.param_text_name.is_empty()
            && editor.board().stats[stat_id].p1 == 0
        {
            let p1 = editor.stat_settings(element).p1;
            editor.set_stat_p1(stat_id, p1);
        }
        // The read-only `EditorEditStatSettings(false)` pass runs first
        // (`SRC/EDITOR.PAS:515`). It writes the normalized direction into the
        // stat before any interactive prompt (`SRC/GAME.PAS:542-557`).
        if !def.param_dir_name.is_empty() {
            editor.normalize_stat_direction(stat_id);
        }
        let mut fields = Vec::new();
        if !def.param1_name.is_empty() {
            fields.push(StatField::P1);
        }
        if !def.param_text_name.is_empty() {
            fields.push(StatField::Text);
        }
        if !def.param2_name.is_empty() {
            fields.push(StatField::P2);
        }
        if !def.param_bullet_type_name.is_empty() {
            fields.push(StatField::Bullet);
        }
        if !def.param_dir_name.is_empty() {
            fields.push(StatField::Direction);
        }
        if !def.param_board_name.is_empty() {
            fields.push(StatField::Board);
        }
        self.stat = Some(StatEditorState {
            stat_id,
            fields,
            field_index: 0,
            added,
        });
        self.start_stat_field(editor);
    }

    /// Opens the prompt/window/list for the next stat field, or accepts the
    /// stat when every field has run (`SRC/EDITOR.PAS:405-524`).
    pub(super) fn start_stat_field(&mut self, editor: &mut Editor) {
        let Some((stat_id, field)) = self.stat.as_ref().and_then(|state| {
            state
                .fields
                .get(state.field_index)
                .copied()
                .map(|field| (state.stat_id, field))
        }) else {
            self.close_stat_editor(editor, false);
            return;
        };
        let element = editor.stat_element(stat_id).unwrap_or(0);
        let def = editor_element_def(element);
        let (p1, p2, step_x, step_y, data) = {
            let stat = &editor.board().stats[stat_id];
            (
                stat.p1,
                stat.p2,
                stat.step_x,
                stat.step_y,
                stat.data.clone(),
            )
        };
        match field {
            StatField::P1 => {
                if def.param_text_name.is_empty() {
                    self.open_prompt(
                        Prompt::Slider(SliderPrompt::new(
                            slider_label(def.param1_name),
                            p1,
                            '1',
                            '9',
                        )),
                        PendingAction::StatP1(stat_id),
                    );
                } else {
                    self.open_prompt(
                        Prompt::Character(CharacterPrompt::new(def.param1_name, p1)),
                        PendingAction::StatP1(stat_id),
                    );
                }
            }
            StatField::Text => {
                let window = TextWindow::from_data(&data);
                self.text = Some(TextEditorState {
                    window_id: next_text_window_id(),
                    target: TextTarget::Stat(stat_id),
                    title: def.param_text_name.to_string(),
                    window,
                });
            }
            StatField::P2 => {
                let value = p2 & 0x7F;
                let (start, end) = slider_chars(def.param2_name);
                self.open_prompt(
                    Prompt::Slider(SliderPrompt::new(
                        slider_label(def.param2_name),
                        value,
                        start,
                        end,
                    )),
                    PendingAction::StatP2(stat_id),
                );
            }
            StatField::Bullet => {
                let selected = usize::from(p2 & 0x80 != 0);
                self.open_prompt(
                    Prompt::Choice(ChoicePrompt::new(
                        def.param_bullet_type_name,
                        ["Bullets", "Stars"],
                        selected,
                    )),
                    PendingAction::StatBullet(stat_id),
                );
            }
            StatField::Direction => {
                self.open_prompt(
                    Prompt::Direction(DirectionPrompt::new(def.param_dir_name, step_x, step_y)),
                    PendingAction::StatDir(stat_id),
                );
            }
            StatField::Board => {
                self.open_board_list(editor, ListPurpose::StatBoard(stat_id));
            }
        }
    }

    pub(super) fn advance_stat_field(&mut self, editor: &mut Editor) {
        if let Some(state) = self.stat.as_mut() {
            state.field_index += 1;
        }
        self.start_stat_field(editor);
    }

    pub(super) fn close_stat_editor(&mut self, editor: &mut Editor, cancelled: bool) {
        let Some(state) = self.stat.take() else {
            return;
        };
        if cancelled {
            if state.added {
                remove_stat(editor.board_mut(), state.stat_id);
            }
        } else {
            editor.copy_stat(state.stat_id);
        }
        // `EditorEditStat` returns to `EditorDrawSidebar` (`SRC/EDITOR.PAS:912`).
        editor.clear_marker_spans();
    }

    pub(super) fn handle_text_key(&mut self, editor: &mut Editor, key: KeyEvent) {
        let mut finished = None;
        {
            let Some(state) = self.text.as_mut() else {
                return;
            };
            if key.modifiers.contains(KeyModifiers::CONTROL)
                && matches!(key.code, KeyCode::Char('y') | KeyCode::Char('Y'))
            {
                state.window.handle_ctrl('y');
                return;
            }
            // Ignore all other Ctrl/Alt-modified keys before `type_char`
            // (`SRC/INPUT.PAS:203-234`, `SRC/TXTWIND.PAS:481`).
            if key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            {
                return;
            }
            match key.code {
                KeyCode::Char(character) if (32..128).contains(&(character as u32)) => {
                    state.window.type_char(character);
                }
                _ => {
                    if state.window.handle_key(key.code) == TextEditOutcome::Done {
                        finished = Some((
                            state.target.clone(),
                            state.window.to_data(),
                            state.window.lines.clone(),
                        ));
                    }
                }
            }
        }
        if let Some((target, data, lines)) = finished {
            let stat_text = matches!(target, TextTarget::Stat(_));
            match target {
                TextTarget::Stat(stat_id) => editor.edit_stat_text(stat_id, data),
                TextTarget::HelpFile(path) => {
                    if editor.write_help_file(&path, &lines).is_err() {
                        self.open_io_error();
                    }
                }
            }
            self.text = None;
            // `EditorEditStatText` clears `InputKeyPressed` before returning, so
            // Esc in the stat text window continues to the next stat field
            // (`SRC/EDITOR.PAS:392`, `426-431`).
            if stat_text {
                self.advance_stat_field(editor);
            }
        }
        if self.text.is_none() && self.prompt.is_none() && self.stat.is_none() {
            editor.clear_marker_spans();
        }
    }

    pub(super) fn open_switch_boards(&mut self, editor: &Editor) {
        self.open_board_list(editor, ListPurpose::SwitchBoards);
    }

    pub(super) fn open_board_list(&mut self, editor: &Editor, purpose: ListPurpose) {
        let title_screen_is_none = !matches!(purpose, ListPurpose::SwitchBoards);
        let items = board_items(editor, title_screen_is_none);
        let selected = match purpose {
            ListPurpose::SwitchBoards => editor.board_index,
            ListPurpose::Neighbor(slot) => editor.board().info.neighbor_boards[slot] as usize,
            ListPurpose::StatBoard(stat_id) => editor.board().stats[stat_id].p3 as usize,
            ListPurpose::LoadWorld => 0,
        }
        .min(items.len().saturating_sub(1));
        let title = match purpose {
            // `EditorSelectBoard('Switch boards', ...)` (`SRC/EDITOR.PAS:788`).
            ListPurpose::SwitchBoards => "Switch boards".to_string(),
            // `EditorSelectBoard(NeighborBoardStrs[slot], ...)`
            // (`SRC/EDITOR.PAS:48-49`, `317-323`).
            ListPurpose::Neighbor(slot) => NEIGHBOR_BOARD_TITLES[slot].to_string(),
            // `EditorSelectBoard(ElementDefs[element].ParamBoardName, ...)`
            // (`SRC/EDITOR.PAS:474`).
            ListPurpose::StatBoard(stat_id) => editor
                .stat_element(stat_id)
                .map(|element| editor_element_def(element).param_board_name)
                .filter(|name| !name.is_empty())
                .unwrap_or("Select")
                .to_string(),
            ListPurpose::LoadWorld => "ZZT Worlds".to_string(),
        };
        self.list = Some(ListState {
            purpose,
            title,
            items,
            paths: Vec::new(),
            selected,
            hint_shown: false,
        });
    }

    /// `GameWorldLoad('.ZZT')` (`SRC/GAME.PAS:829-871`) from the editor's `L`
    /// command (`SRC/EDITOR.PAS:733-735`): a text-window list of world names
    /// with the reference descriptions and an `Exit` entry.
    pub(super) fn open_load_picker(&mut self, editor: &Editor) {
        let entries = crate::tui::menu::list_files(&editor.asset_dir(), "ZZT");
        let mut items: Vec<String> = entries.iter().map(|entry| entry.label.clone()).collect();
        let mut paths: Vec<Option<PathBuf>> =
            entries.into_iter().map(|entry| Some(entry.path)).collect();
        items.push("Exit".to_string());
        paths.push(None);
        self.list = Some(ListState {
            purpose: ListPurpose::LoadWorld,
            title: "ZZT Worlds".to_string(),
            items,
            paths,
            selected: 0,
            hint_shown: false,
        });
    }

    pub(super) fn handle_list_key(&mut self, editor: &mut Editor, code: KeyCode) {
        let previous_selected = self.list.as_ref().map(|state| state.selected);
        match code {
            // `TextWindowSelect` moves on `InputDeltaY` (`SRC/TXTWIND.PAS:289-290`),
            // which `InputUpdate` maps from Up/keypad `8` and Down/keypad `2`
            // (`SRC/INPUT.PAS:218-233`).
            KeyCode::Up | KeyCode::Char('8') => {
                if let Some(state) = self.list.as_mut() {
                    state.selected = state.selected.saturating_sub(1);
                    if previous_selected != Some(state.selected) {
                        state.hint_shown = state
                            .items
                            .get(state.selected)
                            .is_some_and(|line| line.starts_with('!'));
                    }
                }
                return;
            }
            KeyCode::Down | KeyCode::Char('2') => {
                if let Some(state) = self.list.as_mut()
                    && state.selected + 1 < state.items.len()
                {
                    state.selected += 1;
                    if previous_selected != Some(state.selected) {
                        state.hint_shown = state
                            .items
                            .get(state.selected)
                            .is_some_and(|line| line.starts_with('!'));
                    }
                }
                return;
            }
            // `TextWindowSelect` pages by `TextWindowHeight - 4` = 14
            // (`SRC/TXTWIND.PAS:336-339`).
            KeyCode::PageUp => {
                if let Some(state) = self.list.as_mut() {
                    state.selected = state.selected.saturating_sub(14);
                    if previous_selected != Some(state.selected) {
                        state.hint_shown = state
                            .items
                            .get(state.selected)
                            .is_some_and(|line| line.starts_with('!'));
                    }
                }
                return;
            }
            KeyCode::PageDown => {
                if let Some(state) = self.list.as_mut() {
                    state.selected = (state.selected + 14).min(state.items.len().saturating_sub(1));
                    if previous_selected != Some(state.selected) {
                        state.hint_shown = state
                            .items
                            .get(state.selected)
                            .is_some_and(|line| line.starts_with('!'));
                    }
                }
                return;
            }
            KeyCode::Esc => {
                // `TextWindowSelect` rewrites Esc to `#0` and sets
                // `TextWindowRejected` (`SRC/TXTWIND.PAS:363-366`), so the
                // accept path still runs with the highlighted row.
                self.accept_list_row(editor, true);
                return;
            }
            KeyCode::Enter => {
                // `TextWindowSelect` treats a leading `!` as a link before its
                // Enter handling (`SRC/TXTWIND.PAS:293-334`): a `!label` jumps
                // to the matching `:label` (case-insensitive prefix), and
                // `!-FILE` opens the file. The caller then accepts the target
                // row (`SRC/EDITOR.PAS:787-796`).
                if self.follow_list_link(editor) {
                    return;
                }
            }
            _ => return,
        }

        self.accept_list_row(editor, false);
    }

    /// `TextWindowSelect`'s `!` link branch for a list row
    /// (`SRC/TXTWIND.PAS:293-334`). Returns true when the Enter was consumed by
    /// the link (a `!-FILE` viewer, or a jump to the matching `:label`), so the
    /// caller must not accept the row.
    ///
    /// DOS clears `InputKeyPressed` after a successful `:label` jump, so the
    /// select loop stays open and needs a second Enter (`SRC/TXTWIND.PAS:326`,
    /// `362`). A `!label` with no matching row leaves Enter set and accepts the
    /// `!` row itself.
    pub(super) fn follow_list_link(&mut self, editor: &mut Editor) -> bool {
        let Some(line) = self
            .list
            .as_ref()
            .and_then(|state| state.items.get(state.selected))
            .cloned()
        else {
            return false;
        };
        // An empty row has no first byte to test; `starts_with` guards the
        // reference's out-of-bounds read (DIV-177).
        if !line.starts_with('!') {
            return false;
        }
        let pointer = line[1..].split(';').next().unwrap_or("");
        if let Some(filename) = pointer.strip_prefix('-') {
            let Some((lines, loaded_name)) = load_editor_text_file(editor, filename) else {
                // `TextWindowOpenFile` leaves `LineCount = 0` and the reference
                // exits the viewer with Enter still set (`SRC/TXTWIND.PAS:304-305`),
                // so the caller accepts the current row.
                return false;
            };
            if lines.is_empty() {
                return false;
            }
            self.list = None;
            self.help = true;
            self.help_lines = lines;
            self.help_filename = loaded_name;
            self.help_selected = 0;
            self.help_hint_shown = false;
            // `!-FILE` inside a list picker replaces the window in place
            // without running a `DrawClose`/`DrawOpen` animation
            // (`SRC/TXTWIND.PAS:300-312`).
            self.text_animator.borrow_mut().replace_in_place();
            self.record_help_residue(editor);
            return true;
        }
        let target = format!(":{pointer}");
        let matched = self.list.as_ref().and_then(|state| {
            state.items.iter().position(|item| {
                item.get(..target.len())
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case(&target))
            })
        });
        if let Some(index) = matched
            && let Some(state) = self.list.as_mut()
        {
            if state.selected != index {
                state.selected = index;
                state.hint_shown = state
                    .items
                    .get(index)
                    .is_some_and(|line| line.starts_with('!'));
            }
            // `InputKeyPressed := #0` keeps the select loop open
            // (`SRC/TXTWIND.PAS:326`).
            return true;
        }
        false
    }

    /// Accepts the highlighted list row. `rejected` is the reference
    /// `TextWindowRejected` flag: Esc rewrites to accept but sets it
    /// (`SRC/TXTWIND.PAS:363-366`). Callers that mirror `EditorSelectBoard`
    /// ignore it and take `LinePos - 1` (`SRC/EDITOR.PAS:1105-1108`);
    /// `GameWorldLoad` honors it and cancels (`SRC/GAME.PAS:862`).
    pub(super) fn accept_list_row(&mut self, editor: &mut Editor, rejected: bool) {
        let Some((purpose, selected, path)) = self.list.as_ref().map(|state| {
            (
                state.purpose,
                state.selected,
                state.paths.get(state.selected).cloned().flatten(),
            )
        }) else {
            return;
        };
        self.list = None;
        match purpose {
            ListPurpose::SwitchBoards => {
                if selected < editor.world.boards.len() {
                    let _ = editor.select_board(selected);
                    // `B` calls `EditorDrawRefresh` after `BoardChange`
                    // (`SRC/EDITOR.PAS:787-797`), which resets the marker row.
                    editor.clear_marker_spans();
                } else {
                    // The "Add new board" row asks `Add new board?` first
                    // (`SRC/EDITOR.PAS:790-792`).
                    self.open_yes_no("Add new board? ", false, PendingAction::ConfirmAddBoard);
                }
            }
            ListPurpose::Neighbor(slot) => {
                if selected < editor.world.boards.len() {
                    let _ = editor.set_board_neighbor(slot, selected as u8);
                    self.board_info = None;
                    // Closing the Board Info window runs `TransitionDrawToBoard`
                    // (`SRC/EDITOR.PAS:918-921`).
                    editor.draw_transition();
                } else {
                    self.open_new_board_title(NewBoardPurpose::Neighbor(slot));
                }
            }
            ListPurpose::StatBoard(stat_id) => {
                if selected == 0 {
                    // Selecting "None" cancels the stat edit, matching
                    // EditorSelectBoard returning 0.
                    self.close_stat_editor(editor, true);
                } else if selected < editor.world.boards.len() {
                    editor.set_stat_board(stat_id, selected as u8);
                    self.advance_stat_field(editor);
                } else {
                    self.open_new_board_title(NewBoardPurpose::StatBoard(stat_id));
                }
            }
            ListPurpose::LoadWorld => {
                // `GameWorldLoad` treats the `Exit` entry as a cancel and
                // honors `TextWindowRejected` (`SRC/GAME.PAS:862`).
                if !rejected && let Some(path) = path {
                    self.pending_load = Some(path);
                }
            }
        }
        if matches!(purpose, ListPurpose::SwitchBoards | ListPurpose::LoadWorld)
            && self.list.is_none()
            && self.prompt.is_none()
            && self.stat.is_none()
            && self.board_info.is_none()
        {
            editor.clear_marker_spans();
        }
    }

    pub(super) fn open_category(&mut self, category: u8) {
        let elements: Vec<u8> = (1..=MAX_ELEMENT)
            .filter(|element| editor_element_def(*element).category == category)
            .collect();
        self.category = Some(CategoryState { elements });
    }

    /// `F1`/`F2`/`F3` list the category, then `InputReadWaitKey` consumes one
    /// key; a matching shortcut places the element and any other key closes the
    /// menu (`SRC/EDITOR.PAS:808-843`). There is no persistent cursor.
    pub(super) fn handle_category_key(&mut self, editor: &mut Editor, code: KeyCode) {
        let Some(state) = self.category.take() else {
            return;
        };
        let KeyCode::Char(character) = code else {
            // The reference `KEY_F1..KEY_F3` menu always falls through to
            // `EditorDrawSidebar` (`SRC/EDITOR.PAS:887`).
            editor.clear_marker_spans();
            return;
        };
        let shortcut = character.to_ascii_uppercase() as u8;
        let Some(element) = state
            .elements
            .iter()
            .copied()
            .find(|element| editor_element_def(*element).shortcut == shortcut)
        else {
            editor.clear_marker_spans();
            return;
        };
        self.place_category_element(editor, element);
        if self.category.is_none() && self.stat.is_none() && self.prompt.is_none() {
            editor.clear_marker_spans();
        }
    }

    pub(super) fn place_category_element(&mut self, editor: &mut Editor, element: u8) {
        let cycle = element_def(element).cycle;
        if element == E_PLAYER {
            let cursor_x = editor.cursor_x;
            let cursor_y = editor.cursor_y;
            if editor.prepare_modify_tile(cursor_x, cursor_y) {
                move_stat(editor.board_mut(), 0, cursor_x, cursor_y);
            }
        } else if cycle == -1 {
            if editor.prepare_modify_tile(editor.cursor_x, editor.cursor_y) {
                let color = placement_color(element, editor.color);
                editor.set_and_copy_tile(editor.cursor_x, editor.cursor_y, element, color);
            }
        } else if editor.prepare_modify_stat_at(editor.cursor_x, editor.cursor_y) {
            let color = placement_color(element, editor.color);
            let template = stat_template_default();
            let cursor_x = editor.cursor_x;
            let cursor_y = editor.cursor_y;
            if let Some(stat_id) = add_stat(
                editor.board_mut(),
                cursor_x,
                cursor_y,
                element,
                color,
                cycle,
                &template,
            ) {
                let def = editor_element_def(element);
                let settings = editor.stat_settings(element);
                if !def.param1_name.is_empty() {
                    editor.set_stat_p1(stat_id, settings.p1);
                }
                if !def.param2_name.is_empty() {
                    editor.set_stat_p2_full(stat_id, settings.p2);
                }
                if !def.param_dir_name.is_empty() {
                    editor.set_stat_direction(stat_id, settings.step_x, settings.step_y);
                }
                if !def.param_board_name.is_empty() {
                    editor.set_stat_board(stat_id, settings.p3);
                }
                self.open_stat_editor(editor, stat_id, true);
            }
        }
    }

    pub(super) fn handle_board_info_key(&mut self, editor: &mut Editor, code: KeyCode) {
        match code {
            KeyCode::Esc => {
                self.board_info = None;
                // `I` calls `TransitionDrawToBoard` after `EditorEditBoardInfo`
                // closes (`SRC/EDITOR.PAS:918-921`).
                editor.draw_transition();
                return;
            }
            KeyCode::Up | KeyCode::Char('8') => {
                if let Some(selected) = self.board_info.as_mut() {
                    *selected = selected.saturating_sub(1);
                }
                return;
            }
            KeyCode::Down | KeyCode::Char('2') => {
                if let Some(selected) = self.board_info.as_mut()
                    && *selected + 1 < 10
                {
                    *selected += 1;
                }
                return;
            }
            KeyCode::Enter => {}
            _ => return,
        }

        let Some(line) = self.board_info else {
            return;
        };
        // `EditorEditBoardInfo` sets `wasModified := true` on Enter for rows 1-8
        // (`SRC/EDITOR.PAS:298-299`); row 9 (Time limit) is excluded.
        if line <= 7 {
            editor.was_modified = true;
        }
        match line {
            0 => {
                // Reference line 1 keeps the Board Info window open while
                // `PopupPromptString` draws over it; the window closes after
                // the prompt returns (`SRC/EDITOR.PAS:302-306`).
                self.open_title("New title for board:", PendingAction::BoardTitle);
            }
            1 => self.open_numeric(
                "Maximum shots?",
                "",
                editor.board().info.max_shots.to_string(),
                PendingAction::BoardMaxShots,
            ),
            2 => editor.toggle_board_dark(),
            3..=6 => {
                self.open_board_list(editor, ListPurpose::Neighbor(line - 3));
            }
            7 => editor.toggle_board_reenter(),
            8 => self.open_numeric(
                "Time limit?",
                " Sec",
                editor.board().info.time_limit_sec.to_string(),
                PendingAction::BoardTimeLimit,
            ),
            _ => {
                self.board_info = None;
                // `I` calls `TransitionDrawToBoard` after the info window closes
                // (`SRC/EDITOR.PAS:918-921`).
                editor.draw_transition();
            }
        }
    }
}

/// Resolves the reference editor's 8-character save filename beside the loaded
/// world. A value with a path separator keeps the port's full-path extension.
pub(super) fn resolve_editor_world_path(editor: &Editor, value: &str) -> Option<PathBuf> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let mut path = PathBuf::from(value);
    if !value.to_ascii_lowercase().ends_with(".zzt") {
        path = PathBuf::from(format!("{value}.ZZT"));
    }
    if path.is_absolute() || path.components().count() > 1 {
        return Some(path);
    }
    let base = editor
        .path
        .as_ref()
        .and_then(|path| path.parent())
        .unwrap_or_else(|| Path::new("."));
    Some(base.join(path))
}

pub(super) fn board_name(editor: &Editor, index: usize, title_screen_is_none: bool) -> String {
    if index == 0 && title_screen_is_none {
        return "None".to_string();
    }
    // `EditorGetBoardName` returns the stored name, which can be empty
    // (`SRC/EDITOR.PAS:1071-1085`).
    editor
        .world
        .boards
        .get(index)
        .map(|board| {
            board
                .name
                .as_bytes()
                .iter()
                .map(|byte| cp437_char(*byte))
                .collect()
        })
        .unwrap_or_else(|| "None".to_string())
}

pub(super) fn board_items(editor: &Editor, title_screen_is_none: bool) -> Vec<String> {
    let mut items: Vec<String> = (0..editor.world.boards.len())
        .map(|index| board_name(editor, index, title_screen_is_none))
        .collect();
    items.push("Add new board".to_string());
    items
}

pub(super) fn board_info_lines(editor: &Editor) -> Vec<String> {
    let info = &editor.board().info;
    let yes_no = |value: bool| if value { "Yes" } else { "No " };
    let arrows = [
        "Board \u{2191}",
        "Board \u{2193}",
        "Board \u{2190}",
        "Board \u{2192}",
    ];
    let mut lines = vec![
        format!(
            "         Title: {}",
            board_name(editor, editor.board_index, false)
        ),
        format!("      Can fire: {} shots.", info.max_shots),
        format!(" Board is dark: {}", yes_no(info.is_dark)),
    ];
    for (slot, arrow) in arrows.iter().enumerate() {
        lines.push(format!(
            "       {arrow}: {}",
            board_name(editor, info.neighbor_boards[slot] as usize, true)
        ));
    }
    lines.push(format!(
        "Re-enter when zapped: {}",
        yes_no(info.reenter_when_zapped)
    ));
    lines.push(format!(
        "  Time limit, 0=None: {} sec.",
        info.time_limit_sec
    ));
    lines.push("          Quit!".to_string());
    lines
}

/// Loads `editor.hlp` through `ZZT.DAT` first, then beside the world, matching
/// `TextWindowDisplayFile` (`SRC/TXTWIND.PAS:619-632`). Falls back to the
/// port-authored help when the resource is absent.
pub(super) fn load_editor_help(editor: &Editor) -> Vec<String> {
    match crate::zztdat::load_resource(editor.path.as_deref(), "editor.hlp", true) {
        Some(lines) => crate::zztdat::decode_lines(lines)
            .into_iter()
            .map(|line| crate::textfile::truncate_line(&line))
            .collect(),
        None => render::help_lines(),
    }
}

/// Loads a `!-FILE` link through the shared `TextWindowOpenFile` loader
/// (`SRC/TXTWIND.PAS:518-598`, `DIV-073`, `DIV-214`):
/// strips leading `*` to skip `ZZT.DAT`, enforces `is_plain_file_name`, appends
/// `.HLP` when no dot is present, applies DOS 8.3 fallback if absent, and
/// truncates every line to 50 characters.
pub(super) fn load_editor_text_file(
    editor: &Editor,
    filename: &str,
) -> Option<(Vec<String>, String)> {
    crate::zztdat::load_linked_help_file(editor.path.as_deref(), filename)
}

/// `TextWindowSelect` replaces the title with the link hint when the selection
/// moves onto a `!` line (`SRC/TXTWIND.PAS:350-358`). The editor lists and file
/// viewer use `hyperlinkAsSelect = false`, so the hint says "for more info".
pub(super) fn text_window_title_with_hint(
    title: &str,
    lines: &[String],
    selected: Option<usize>,
) -> String {
    let is_link = selected
        .and_then(|index| lines.get(index))
        .is_some_and(|line| line.starts_with('!'));
    if is_link {
        format!(
            "{}Press ENTER for more info{}",
            cp437_char(174),
            cp437_char(175)
        )
    } else {
        title.to_string()
    }
}
