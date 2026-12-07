//! Terminal frontend for the world editor.
//!
//! The editor loop follows `EditorLoop` in
//! `reference/reconstruction-of-zzt/SRC/EDITOR.PAS`: a 60x25 board, a 20-column
//! sidebar, reference key bindings, modal prompts, selectable lists, a stat
//! editor, and an editable text window.

mod modals;
mod prompts;

use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static NEXT_TEXT_WINDOW_ID: AtomicU64 = AtomicU64::new(1);

fn next_text_window_id() -> u64 {
    NEXT_TEXT_WINDOW_ID.fetch_add(1, Ordering::Relaxed)
}

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::Span;
use ratatui::widgets::Paragraph;

use crate::audio::PitchPlayer;
use crate::frontend::{FrontendEvent, FrontendSession};
use crate::gamepad::{ControllerSelection, GamepadContext};
use crate::gui::WindowHandle;
use crate::sound::{SoundQueue, SoundRequest};
use crate::timing::{EDITOR_BLINK_HUNDREDTHS, TickTimeCounter};
use crate::tui::cp437::cp437_char;
use crate::tui::input::{
    InputBuffer, is_control_or_alt_char, is_text_window_accept, is_text_window_shift_move,
    movement_for_key,
};
use crate::tui::render::{RenderOptions, VideoMode, dos_style};

use self::modals::{board_info_lines, load_editor_help, text_window_title_with_hint};
#[cfg(test)]
use self::modals::{board_items, board_name, resolve_editor_world_path};
use self::prompts::{
    Prompt, category_sidebar_cells, put_text, render_popup_prompt, sidebar_prompt_y,
    stat_editor_sidebar_cells, text_editor_sidebar_cells,
};

use super::prompts::{ChoicePrompt, StringMode, StringPrompt};
use super::render;
use super::text::TextWindow;
use super::{DrawMode, Editor, EditorError, get_stat_id_at};

const MESSAGE_DURATION: Duration = Duration::from_secs(2);

/// The reference `PauseOnError` cue (`SRC/GAME.PAS:647`).
const PAUSE_ON_ERROR_PATTERN: &str = "s004x114x9";

/// The reference `PauseOnError` `Delay(2000)` in milliseconds
/// (`SRC/GAME.PAS:648`).
const PAUSE_ON_ERROR_DELAY: Duration = Duration::from_millis(2000);

/// `NeighborBoardStrs` (`SRC/EDITOR.PAS:48-49`): the board-info neighbor list
/// titles keep their seven leading spaces and are centered by
/// `TextWindowDrawTitle`.
const NEIGHBOR_BOARD_TITLES: [&str; 4] = [
    "       Board \u{2191}",
    "       Board \u{2193}",
    "       Board \u{2190}",
    "       Board \u{2192}",
];

/// Port extension notice: a board above the reference's 20,000-byte DOS save
/// buffer is valid here but is not safely savable by the original DOS ZZT
/// (ADR 0037).
fn dos_buffer_warning(editor: &Editor) -> &'static str {
    if editor.board_exceeds_dos_buffer() {
        " (over 20,000 bytes; exceeds DOS ZZT's save buffer)"
    } else {
        ""
    }
}
/// Key-poll interval for the editor loop. The reference polls the keyboard
/// every loop iteration (`SRC/EDITOR.PAS:649`); a 16 ms poll is a terminal
/// approximation that also drives the drawing-on repeat rate.
const INPUT_POLL: Duration = Duration::from_millis(16);

/// Matches CGA hardware text-blink half-period (~1.875 Hz, ADR 0058 amended)
/// used by `BlinkMode::GlyphToggle` across play, menu, and editor.
const BLINK_INTERVAL: Duration = Duration::from_millis(267);

#[derive(Debug, thiserror::Error)]
pub enum EditorUiError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Editor(#[from] EditorError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Flow {
    Quit,
    Load,
    NewWorld,
    Stay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NewBoardPurpose {
    /// Rename the board already appended by `EditorLoop` entry.
    Entry,
    Switch,
    Neighbor(usize),
    StatBoard(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingAction {
    SavePath(Flow),
    BoardTitle,
    BoardMaxShots,
    BoardTimeLimit,
    NewBoardTitle(NewBoardPurpose),
    StatP1(usize),
    StatP2(usize),
    StatBullet(usize),
    StatDir(usize),
    ConfirmSaveFirst(Flow),
    ConfirmClearBoard,
    ConfirmNewWorld,
    ConfirmAddBoard,
    TransferBoard,
    ImportBoard,
    ExportBoard,
    EditHelp,
    Debug,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListPurpose {
    SwitchBoards,
    Neighbor(usize),
    StatBoard(usize),
    LoadWorld,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatField {
    P1,
    Text,
    P2,
    Bullet,
    Direction,
    Board,
}

#[derive(Debug, Clone)]
struct StatEditorState {
    stat_id: usize,
    /// Applicable fields in reference order (`SRC/EDITOR.PAS:411-492`). `Text`
    /// opens a text window but has no sidebar row.
    fields: Vec<StatField>,
    /// The next field to prompt. When it reaches `fields.len()`, the stat is
    /// accepted and copied.
    field_index: usize,
    added: bool,
}

#[derive(Debug, Clone)]
enum TextTarget {
    Stat(usize),
    HelpFile(PathBuf),
}

#[derive(Debug, Clone)]
struct TextEditorState {
    window_id: u64,
    target: TextTarget,
    title: String,
    window: TextWindow,
}

#[derive(Debug, Clone)]
struct ListState {
    purpose: ListPurpose,
    title: String,
    items: Vec<String>,
    /// Paths for `LoadWorld`; `None` for the `Exit` entry.
    paths: Vec<Option<PathBuf>>,
    selected: usize,
    /// `TextWindowSelect` draws `«Press ENTER for more info»` only after a
    /// selection move (`newLinePos <> LinePos`) lands on a `!` line
    /// (`SRC/TXTWIND.PAS:350-358`); initial open keeps `title`.
    hint_shown: bool,
}

#[derive(Debug, Clone)]
struct CategoryState {
    elements: Vec<u8>,
}

struct Session {
    prompt: Option<(Prompt, PendingAction)>,
    stat: Option<StatEditorState>,
    text: Option<TextEditorState>,
    list: Option<ListState>,
    category: Option<CategoryState>,
    board_info: Option<usize>,
    help: bool,
    help_selected: usize,
    help_lines: Vec<String>,
    /// Loaded filename for `Alt-P` printing in editor `H` help (`DIV-050`).
    help_filename: String,
    /// `TextWindowSelect` draws the `«Press ENTER for more info»` hint only
    /// after a selection move onto a `!` line (`SRC/TXTWIND.PAS:350-358`).
    help_hint_shown: bool,
    message: Option<(String, Instant)>,
    /// `DisplayIOError` modal (`SRC/GAME.PAS:652-680`); `TextWindowSelect`
    /// scrolling and Enter/Esc/Shift-movement close it.
    io_error: bool,
    io_error_selected: usize,
    /// `WorldLoad`'s newer-version sidebar notice (`SRC/GAME.PAS:723-727`).
    newer_version: bool,
    /// `EditorLoop` `L` saved-game/`SECRET` refusal text drawn on sidebar rows
    /// 4–5 at column 63 in `$1E` (clearing rows 3–5) before `PauseOnError`
    /// (`SRC/EDITOR.PAS:738-746`; DIV-034).
    refusal_sidebar: Option<[String; 2]>,
    quit: bool,
    /// A portable `PauseOnError` substitute: play the reference pattern (or one
    /// bell when audio is unavailable) before the next draw after an `L` load
    /// refusal of a saved game or `SECRET` world
    /// (`SRC/GAME.PAS:646-650`, `SRC/EDITOR.PAS:736-749`).
    pause_on_error: bool,
    /// The reference refusal branch runs `WorldUnload; WorldCreate` after
    /// `PauseOnError` (`SRC/EDITOR.PAS:746-748`), so the reset waits for the
    /// cue/delay before the next draw.
    reset_after_pause: bool,
    /// `GameDebugPrompt` finishes by queuing priority-10 `#39#4`
    /// (`SRC/EDITOR.PAS:799`, `SRC/GAME.PAS:1405`) on both Enter and Esc.
    pending_debug_cue: bool,
    /// An accepted `L` load path. The terminal loop performs the load so it can
    /// draw the reference `Loading.....` indicator (DIV-109).
    pending_load: Option<PathBuf>,
    /// Shared text-window open/close animation (`TEXT_WINDOW_ANIM_SPEED`,
    /// `SRC/TXTWIND.PAS:82`, `108-145`).
    text_animator: RefCell<crate::tui::text_window::TextWindowAnimator>,
}

impl Session {
    fn new(editor: &mut Editor) -> Self {
        let mut session = Self {
            prompt: None,
            stat: None,
            text: None,
            list: None,
            category: None,
            board_info: None,
            help: false,
            help_selected: 0,
            help_lines: Vec::new(),
            help_filename: "EDITOR.HLP".to_string(),
            help_hint_shown: false,
            message: None,
            io_error: false,
            io_error_selected: 0,
            newer_version: false,
            refusal_sidebar: None,
            quit: false,
            pause_on_error: false,
            reset_after_pause: false,
            pending_debug_cue: false,
            pending_load: None,
            text_animator: RefCell::new(crate::tui::text_window::TextWindowAnimator::new()),
        };
        if let Some(notice) = editor.notice.take() {
            session.set_message(notice);
        }
        if editor.entry_append_pending {
            editor.entry_append_pending = false;
            session.open_new_board_title(NewBoardPurpose::Entry);
        }
        session
    }

    fn take_pause_on_error(&mut self) -> bool {
        std::mem::take(&mut self.pause_on_error)
    }

    fn take_reset_after_pause(&mut self) -> bool {
        std::mem::take(&mut self.reset_after_pause)
    }

    fn take_debug_cue(&mut self) -> bool {
        std::mem::take(&mut self.pending_debug_cue)
    }

    fn take_pending_load(&mut self) -> Option<PathBuf> {
        self.pending_load.take()
    }

    /// Applies the result of a pending `L` load and restores the reference
    /// messages/`PauseOnError` behavior (`SRC/EDITOR.PAS:733-749`).
    fn finish_load(&mut self, _path: &Path, result: Result<(), EditorError>) {
        match result {
            Ok(()) => {
                self.reset_modals();
                self.newer_version = false;
                self.refusal_sidebar = None;
            }
            Err(error) => {
                // `PauseOnError` is only called by the reference's
                // saved-game/`SECRET` refusal branch (`SRC/EDITOR.PAS:736-749`),
                // not on I/O errors. The refusal branch clears rows 3-5, writes
                // `Can not edit` / `a saved game!` or `  <name>!` at `(63, 4..5)`
                // in `$1E`, runs `PauseOnError`, then `WorldUnload; WorldCreate`
                // (`SRC/EDITOR.PAS:738-749`; DIV-034).
                match &error {
                    EditorError::SavedGame => {
                        self.pause_on_error = true;
                        self.reset_after_pause = true;
                        self.io_error = false;
                        self.newer_version = false;
                        self.refusal_sidebar =
                            Some(["Can not edit".to_string(), "a saved game!".to_string()]);
                    }
                    EditorError::SecretWorld(name) => {
                        self.pause_on_error = true;
                        self.reset_after_pause = true;
                        self.io_error = false;
                        self.newer_version = false;
                        self.refusal_sidebar =
                            Some(["Can not edit".to_string(), format!("  {name}!")]);
                    }
                    EditorError::World(crate::world::WorldError::UnsupportedVersion(_)) => {
                        self.newer_version = true;
                        self.io_error = false;
                        self.refusal_sidebar = None;
                    }
                    _ => {
                        self.newer_version = false;
                        self.refusal_sidebar = None;
                        self.open_io_error();
                    }
                }
            }
        }
    }

    fn open_io_error(&mut self) {
        self.io_error = true;
        self.io_error_selected = 0;
    }

    fn set_message(&mut self, message: impl Into<String>) {
        self.message = Some((message.into(), Instant::now() + MESSAGE_DURATION));
    }

    fn expire_message(&mut self) {
        if self
            .message
            .as_ref()
            .is_some_and(|(_, until)| Instant::now() >= *until)
        {
            self.message = None;
        }
    }

    fn reset_modals(&mut self) {
        self.prompt = None;
        self.stat = None;
        self.text = None;
        self.list = None;
        self.category = None;
        self.board_info = None;
        self.help = false;
    }

    fn has_modal(&self) -> bool {
        self.help
            || self.prompt.is_some()
            || self.stat.is_some()
            || self.text.is_some()
            || self.list.is_some()
            || self.category.is_some()
            || self.board_info.is_some()
    }

    fn gamepad_context(&self) -> GamepadContext {
        // Mirror `handle_key` dispatch precedence (`io_error -> text -> help
        // -> prompt -> list -> category -> stat -> board_info`) so sub-prompts
        // opened over Board Info receive YesNo/TextPrompt bindings.
        if self.io_error {
            return GamepadContext::TextWindow;
        }
        if self.text.is_some() {
            return GamepadContext::TextPrompt;
        }
        if self.help {
            return GamepadContext::TextWindow;
        }
        if let Some((prompt, _)) = self.prompt.as_ref() {
            return match prompt {
                Prompt::YesNo(_) => GamepadContext::YesNoPrompt,
                Prompt::Choice(_)
                | Prompt::Slider(_)
                | Prompt::Direction(_)
                | Prompt::Character(_) => GamepadContext::SpeedSlider,
                Prompt::String(_) => GamepadContext::TextPrompt,
            };
        }
        if self.list.is_some() {
            return GamepadContext::TextWindow;
        }
        if self.category.is_some() || self.stat.is_some() {
            return GamepadContext::TextPrompt;
        }
        if self.board_info.is_some() {
            return GamepadContext::TextWindow;
        }
        GamepadContext::Editor
    }

    fn handle_key(&mut self, editor: &mut Editor, key: KeyEvent) {
        if self.io_error {
            if crate::tui::io_error::handle_key(&mut self.io_error_selected, key) {
                self.io_error = false;
            }
            return;
        }
        // Any subsequent editor key redraws the sidebar (`SRC/EDITOR.PAS:753`),
        // clearing the transient `You need a newer / version of ZZT!` notice.
        self.newer_version = false;
        // The editable text window uses Ctrl-Y/Ctrl-V; every other editor
        // surface reads the key byte, so Ctrl/Alt+letter is not its command
        // (`SRC/INPUT.PAS:217-234`).
        if self.text.is_some() {
            self.handle_text_key(editor, key);
            return;
        }
        if self.help {
            // Handle `Alt-P` printing BEFORE the generic Ctrl/Alt filter
            // (`SRC/TXTWIND.PAS:340-341`, `DIV-050`).
            if key.modifiers.contains(KeyModifiers::ALT)
                && matches!(key.code, KeyCode::Char('p') | KeyCode::Char('P'))
            {
                let _ = self.print_help(editor);
                return;
            }
            if is_control_or_alt_char(key) {
                return;
            }
            // `TextWindowDisplayFile` runs `TextWindowSelect(state, false, true)`
            // (`SRC/TXTWIND.PAS:619-632`): Up/Down/keypad `8`/`2` move by
            // `InputDeltaY` (`289-290`), PageUp/PageDown move by 14
            // (`336-339`), and Enter or Shift+Left/Right follows a `!` link or
            // closes (`291-334`, `362`). `InputShiftPressed` is only set when a
            // movement key produced a delta (`SRC/INPUT.PAS:239-242`), so
            // Shift+letter/PageUp is a no-op.
            let previous_selected = self.help_selected;
            let mut opened_file = false;
            let max = self.help_lines.len().saturating_sub(1);
            let shift_move = is_text_window_shift_move(key);
            // Record any overflow cells beyond col 54 (`cols 55..=58`) before
            // closing or scrolling (`SRC/TXTWIND.PAS:129-145`, `160`).
            self.record_help_residue(editor);
            match key.code {
                KeyCode::Esc => self.help = false,
                KeyCode::Up | KeyCode::Char('8') => {
                    self.help_selected = self.help_selected.saturating_sub(1);
                    if shift_move {
                        self.help = false;
                    }
                }
                KeyCode::Down | KeyCode::Char('2') => {
                    self.help_selected = (self.help_selected + 1).min(max);
                    if shift_move {
                        self.help = false;
                    }
                }
                KeyCode::PageUp => {
                    self.help_selected = self.help_selected.saturating_sub(14);
                }
                KeyCode::PageDown => {
                    self.help_selected = (self.help_selected + 14).min(max);
                }
                _ if is_text_window_accept(key) => {
                    opened_file = self.activate_help_line(editor);
                }
                _ => {}
            }
            // `TextWindowSelect` redraws the title/hint only when `LinePos`
            // changes (`SRC/TXTWIND.PAS:350-358`).
            if self.help && !opened_file && self.help_selected != previous_selected {
                self.help_hint_shown = self
                    .help_lines
                    .get(self.help_selected)
                    .is_some_and(|line| line.starts_with('!'));
            }
            if self.help {
                self.record_help_residue(editor);
            }
            return;
        }
        if is_control_or_alt_char(key) {
            return;
        }
        if self.prompt.is_some() {
            // `SidebarPromptChoice`/`Direction`/`Slider`/`Character` exit their
            // repeat loop on `InputShiftPressed` (`SRC/GAME.PAS:453`, `496`,
            // `537`, `542-557`). `InputShiftPressed` is only set when a
            // movement key produced a delta (`SRC/INPUT.PAS:239-242`), so a
            // Shift+letter or Shift+PageUp is a no-op. Apply the key's delta
            // first, then accept with Enter.
            let shift_ends_prompt = key.modifiers.contains(KeyModifiers::SHIFT)
                && movement_for_key(key.code).is_some()
                && matches!(
                    self.prompt.as_ref().map(|(prompt, _)| prompt),
                    Some(
                        Prompt::Choice(_)
                            | Prompt::Direction(_)
                            | Prompt::Slider(_)
                            | Prompt::Character(_)
                    )
                );
            if shift_ends_prompt {
                if let Some((mut prompt, action)) = self.prompt.take() {
                    let _ = prompt.handle_key(key.code);
                    self.prompt = Some((prompt, action));
                }
                self.handle_prompt_key(editor, KeyCode::Enter);
            } else {
                self.handle_prompt_key(editor, key.code);
            }
            return;
        }
        if self.list.is_some() {
            // `TextWindowSelect` exits on `InputShiftPressed` after applying the
            // key's `InputDeltaY` move (`SRC/TXTWIND.PAS:289-291`, `362`), so
            // Shift+Up/Down moves then accepts and Shift+Left/Right accepts the
            // highlighted row. A Shift+letter is a no-op.
            let shift = key.modifiers.contains(KeyModifiers::SHIFT);
            if shift && is_text_window_shift_move(key) {
                self.handle_list_key(editor, key.code);
                if self.list.is_some() {
                    self.accept_list_row(editor, false);
                }
            } else if shift && is_text_window_accept(key) {
                // `TextWindowSelect` enters the same leading-`!` branch for
                // Shift+Left/Right as for Enter (`SRC/TXTWIND.PAS:291-334`);
                // a followed link clears `InputShiftPressed`, so the list stays
                // open instead of accepting the `!` row.
                if !self.follow_list_link(editor) {
                    self.accept_list_row(editor, false);
                }
            } else {
                self.handle_list_key(editor, key.code);
            }
            return;
        }
        if self.category.is_some() {
            self.handle_category_key(editor, key.code);
            return;
        }
        if self.stat.is_some() {
            // `EditorEditStatSettings` prompts each field in order; the stat
            // state itself has no persistent key handling. This branch is a
            // safety net if a field fails to open a prompt.
            if matches!(key.code, KeyCode::Esc) {
                self.close_stat_editor(editor, true);
            }
            return;
        }
        if self.board_info.is_some() {
            // `TextWindowSelect` moves on `InputDeltaY`, pages by 14, and exits
            // on Enter or `InputShiftPressed` (`SRC/TXTWIND.PAS:289-291`,
            // `336-339`, `362`). `InputShiftPressed` only follows a movement
            // delta (`SRC/INPUT.PAS:239-242`), so Shift+letter/PageUp is a
            // no-op. Board Info's caller acts only on Enter and otherwise closes
            // the window (`SRC/EDITOR.PAS:297-346`).
            let shift_move = is_text_window_shift_move(key);
            match key.code {
                KeyCode::Up | KeyCode::Char('8') => {
                    if let Some(selected) = self.board_info.as_mut() {
                        *selected = selected.saturating_sub(1);
                    }
                    if shift_move {
                        self.close_board_info(editor);
                    }
                }
                KeyCode::Down | KeyCode::Char('2') => {
                    if let Some(selected) = self.board_info.as_mut() {
                        *selected = (*selected + 1).min(9);
                    }
                    if shift_move {
                        self.close_board_info(editor);
                    }
                }
                KeyCode::PageUp => {
                    if let Some(selected) = self.board_info.as_mut() {
                        *selected = selected.saturating_sub(14);
                    }
                }
                KeyCode::PageDown => {
                    if let Some(selected) = self.board_info.as_mut() {
                        *selected = (*selected + 14).min(9);
                    }
                }
                KeyCode::Enter => self.handle_board_info_key(editor, KeyCode::Enter),
                _ if key.modifiers.contains(KeyModifiers::SHIFT) && is_text_window_accept(key) => {
                    self.close_board_info(editor);
                }
                _ => self.handle_board_info_key(editor, key.code),
            }
            return;
        }
        self.handle_main_key(editor, key);
    }

    fn handle_main_key(&mut self, editor: &mut Editor, key: KeyEvent) {
        let code = key.code;
        let modifiers = key.modifiers;

        // `InputUpdate` maps only the key byte (`SRC/INPUT.PAS:217-234`), so
        // Ctrl/Alt+letter is not the editor command (and not a text-entry
        // character, which must be printable).
        if is_control_or_alt_char(key) {
            return;
        }

        if editor.draw_mode == DrawMode::TextEntry {
            match code {
                KeyCode::Esc | KeyCode::Enter => {
                    editor.draw_mode = DrawMode::DrawingOff;
                    return;
                }
                KeyCode::Backspace => {
                    editor.text_backspace();
                    return;
                }
                KeyCode::Char(character) if (32..128).contains(&(character as u32)) => {
                    // `EditorPrepareModifyTile` can refuse the player tile. The
                    // reference clears `InputKeyPressed` but leaves the
                    // `InputUpdate` delta, and the movement block applies it
                    // (`SRC/EDITOR.PAS:662-680`, `697-710`). On success the
                    // reference forces `InputDeltaX := 1`.
                    if !editor.enter_text_char(character)
                        && let Some((delta_x, delta_y)) = movement_for_key(code)
                    {
                        editor.move_cursor(delta_x, delta_y);
                    }
                    return;
                }
                _ => {}
            }
        }

        if !matches!(code, KeyCode::Char('s') | KeyCode::Char('S'))
            && let Some((delta_x, delta_y)) = movement_for_key(code)
        {
            if modifiers.contains(KeyModifiers::SHIFT) {
                editor.plot_or_clear(editor.cursor_x, editor.cursor_y, true);
            }
            editor.move_cursor(delta_x, delta_y);
            return;
        }

        match code {
            KeyCode::Esc | KeyCode::Char('Q') | KeyCode::Char('q') => self.request_quit(editor),
            KeyCode::Char(' ') => {
                editor.plot_or_clear(editor.cursor_x, editor.cursor_y, false);
            }
            KeyCode::Tab => editor.toggle_draw_mode(),
            KeyCode::Char('P') | KeyCode::Char('p') => editor.cycle_pattern(),
            KeyCode::Char('C') | KeyCode::Char('c') => editor.cycle_color(),
            KeyCode::F(4) => editor.toggle_text_mode(),
            KeyCode::Enter => {
                if let Some(stat_id) =
                    get_stat_id_at(editor.board(), editor.cursor_x, editor.cursor_y)
                {
                    self.open_stat_editor(editor, stat_id, false);
                } else {
                    editor.copy_tile_at_cursor();
                }
            }
            KeyCode::Char('X') | KeyCode::Char('x') => {
                editor.flood_fill(editor.cursor_x, editor.cursor_y);
            }
            KeyCode::Char('B') | KeyCode::Char('b') => self.open_switch_boards(editor),
            KeyCode::Char('I') | KeyCode::Char('i') => self.board_info = Some(0),
            KeyCode::Char('L') | KeyCode::Char('l') => self.request_load(editor),
            KeyCode::Char('S') | KeyCode::Char('s') => self.open_save_prompt(editor, Flow::Stay),
            KeyCode::Char('N') | KeyCode::Char('n') => {
                self.open_yes_no("Make new world? ", false, PendingAction::ConfirmNewWorld)
            }
            KeyCode::Char('Z') | KeyCode::Char('z') => {
                self.open_yes_no("Clear board? ", false, PendingAction::ConfirmClearBoard)
            }
            KeyCode::Char('H') | KeyCode::Char('h') => {
                self.help = true;
                self.help_selected = 0;
                self.help_lines = load_editor_help(editor);
                self.help_filename = "EDITOR.HLP".to_string();
                self.help_hint_shown = false;
                self.record_help_residue(editor);
            }
            KeyCode::Char('T') | KeyCode::Char('t') => {
                self.open_prompt(
                    Prompt::Choice(ChoicePrompt::new(
                        "Transfer board:",
                        ["Import", "Export"],
                        1,
                    )),
                    PendingAction::TransferBoard,
                );
            }
            KeyCode::Char('!') => {
                self.open_prompt(
                    Prompt::String(
                        StringPrompt::new("File to edit", "", StringMode::Alphanumeric, 8)
                            .with_extension(".HLP"),
                    ),
                    PendingAction::EditHelp,
                );
            }
            KeyCode::Char('?') => {
                // `PromptString(63, 5, $1E, $0F, 11, PROMPT_ANY, input)`
                // (`SRC/GAME.PAS:1364`).
                self.open_prompt(
                    Prompt::String(StringPrompt::new("", "", StringMode::Any, 11)),
                    PendingAction::Debug,
                );
            }
            KeyCode::F(1) => self.open_category(super::CATEGORY_ITEM),
            KeyCode::F(2) => self.open_category(super::CATEGORY_CREATURE),
            KeyCode::F(3) => self.open_category(super::CATEGORY_TERRAIN),
            KeyCode::Char('`') => editor.clear_marker_spans(),
            _ => {}
        }
    }
}

pub fn run(editor: Editor) -> Result<Option<PathBuf>, EditorUiError> {
    // Respect `ZZT_TERMINAL_BLINK` and terminal blink detection in direct
    // `--edit` launches (ADR 0058 amended).
    run_with_options(editor, RenderOptions::detected(VideoMode::Color))
}

/// Runs the editor with the session's color/monochrome mode (ADR 0031).
pub fn run_with_options(
    mut editor: Editor,
    options: RenderOptions,
) -> Result<Option<PathBuf>, EditorUiError> {
    let mut tick_counter = TickTimeCounter::stale(Instant::now());
    run_with_options_and_counter(&mut editor, options, &mut tick_counter)
}

/// Runs the editor with the session's color/monochrome mode on an existing
/// foreground `TickTimeCounter`.
///
/// The reference enters `EditorLoop` from the monitor command handler
/// (`SRC/GAME.PAS:1650-1651`) and resets only `cursorBlinker`
/// (`SRC/EDITOR.PAS:633`); the cursor blink then shares the global
/// `TickTimeCounter` with the play/monitor cycle (`SRC/EDITOR.PAS:651`,
/// `SRC/GAMEVARS.PAS:194`). The process main loop owns the counter so the
/// handoff keeps the phase in both directions. See ADR 0054 (amended).
///
/// `SoundEnabled` starts true at process startup (`SRC/SOUNDS.PAS:348`); use
/// [`run_with_options_and_counter_with_sound`] to carry the live toggle across
/// the monitor/editor handoff.
pub fn run_with_options_and_counter(
    editor: &mut Editor,
    options: RenderOptions,
    tick_counter: &mut TickTimeCounter,
) -> Result<Option<PathBuf>, EditorUiError> {
    run_with_options_and_counter_with_sound(editor, options, tick_counter, true)
}

/// Runs the editor on an existing foreground `TickTimeCounter` and carries the
/// process-global `SoundEnabled` (`SRC/SOUNDS.PAS:35`) into the `PauseOnError`
/// gate (DIV-034).
pub fn run_with_options_and_counter_with_sound(
    editor: &mut Editor,
    options: RenderOptions,
    tick_counter: &mut TickTimeCounter,
    sound_enabled: bool,
) -> Result<Option<PathBuf>, EditorUiError> {
    let mut audio_probe_failed = false;
    run_with_options_and_counter_with_sound_and_probe(
        editor,
        options,
        tick_counter,
        sound_enabled,
        &mut audio_probe_failed,
    )
}

/// Runs the editor carrying both `SoundEnabled` and the process-wide audio
/// probe status (`audio_probe_failed`, ADR 0064 amendment) so a failed
/// audio device is probed at most once across TUI and editor handoffs.
pub fn run_with_options_and_counter_with_sound_and_probe(
    editor: &mut Editor,
    options: RenderOptions,
    tick_counter: &mut TickTimeCounter,
    sound_enabled: bool,
    audio_probe_failed: &mut bool,
) -> Result<Option<PathBuf>, EditorUiError> {
    run_with_window(
        editor,
        options,
        tick_counter,
        sound_enabled,
        audio_probe_failed,
        None,
    )
}

/// Runs the editor inside the native graphical window (ADR 0069), or in the
/// terminal when `window` is `None`.
pub fn run_with_window(
    editor: &mut Editor,
    options: RenderOptions,
    tick_counter: &mut TickTimeCounter,
    sound_enabled: bool,
    audio_probe_failed: &mut bool,
    window: Option<&WindowHandle>,
) -> Result<Option<PathBuf>, EditorUiError> {
    run_with_window_and_controller(
        editor,
        options,
        tick_counter,
        sound_enabled,
        audio_probe_failed,
        window,
        ControllerSelection::Auto,
    )
}

/// Runs the editor inside the native graphical window or terminal while
/// preserving the session's active game-controller selection (ADR 0072).
pub fn run_with_window_and_controller(
    editor: &mut Editor,
    options: RenderOptions,
    tick_counter: &mut TickTimeCounter,
    sound_enabled: bool,
    audio_probe_failed: &mut bool,
    window: Option<&WindowHandle>,
    controller_selection: ControllerSelection,
) -> Result<Option<PathBuf>, EditorUiError> {
    let (mut frontend, _) = FrontendSession::open(window, false, false)?;
    frontend.set_controller_selection(controller_selection);

    // Debug-only terminal restore check; no-op unless
    // `ZZT_FORCE_PANIC` is set in a debug build.
    crate::tui::force_panic_if_requested();

    let mut audio = EditorAudio::new(*audio_probe_failed);
    let result = run_loop(
        &mut frontend,
        editor,
        options,
        tick_counter,
        sound_enabled,
        &mut audio,
    );
    *audio_probe_failed = audio.probe_failed();
    let path = editor.path.clone();

    let restore_result = frontend.restore();
    match result {
        Err(error) => Err(error),
        Ok(()) => {
            restore_result?;
            Ok(path)
        }
    }
}

/// Runs a standalone `--edit` session inside the native graphical window
/// (ADR 0069), or in the terminal when `window` is `None`.
pub fn run_in_window(
    mut editor: Editor,
    options: RenderOptions,
    window: Option<&WindowHandle>,
) -> Result<Option<PathBuf>, EditorUiError> {
    let mut tick_counter = TickTimeCounter::stale(Instant::now());
    let mut audio_probe_failed = false;
    run_with_window(
        &mut editor,
        options,
        &mut tick_counter,
        true,
        &mut audio_probe_failed,
        window,
    )
}

/// The editor's sound state: a lazily opened `PitchPlayer` and the reference
/// `SoundQueue` used for `PauseOnError` (`SRC/GAME.PAS:646-650`).
#[derive(Default)]
struct EditorAudio {
    player: Option<PitchPlayer>,
    attempted: bool,
    probe_failed: bool,
    queue: SoundQueue,
}

impl EditorAudio {
    fn new(probe_failed: bool) -> Self {
        Self {
            player: None,
            attempted: probe_failed,
            probe_failed,
            queue: SoundQueue::default(),
        }
    }

    fn ensure_player(&mut self) {
        if !self.attempted {
            self.attempted = true;
            match PitchPlayer::new() {
                Ok(player) => self.player = Some(player),
                Err(_) => {
                    self.player = None;
                    self.probe_failed = true;
                }
            }
        }
    }

    fn probe_failed(&self) -> bool {
        self.probe_failed
            || self
                .player
                .as_ref()
                .is_some_and(|player| player.is_failed())
    }
}

/// Runs the reference `PauseOnError` (`SRC/GAME.PAS:646-650`): queue
/// `s004x114x9` with priority 1 through `SoundQueue`, then block for
/// `Delay(2000)` while the independent sound clock plays it. The reference
/// `SoundTimerHandler` silences playback while `SoundEnabled` is false
/// (`SRC/SOUNDS.PAS:192-195`), so the port skips the device and the cue but
/// still runs the delay. Invokes `on_bell` immediately *before* sleeping when
/// the terminal bell substitutes for a missing or failed device (DIV-033).
fn pause_on_error_with(
    sound_enabled: bool,
    audio: &mut EditorAudio,
    mut on_bell: impl FnMut(),
    mut sleep: impl FnMut(Duration),
) {
    if sound_enabled {
        queue_editor_sound_with(
            audio,
            &SoundRequest::from_text(1, PAUSE_ON_ERROR_PATTERN),
            &mut on_bell,
        );
    }
    sleep(PAUSE_ON_ERROR_DELAY);
}

/// Queues the editor `?` `GameDebugPrompt` completion cue (`SoundQueue(10,
/// #39#4)`, `SRC/EDITOR.PAS:799`, `SRC/GAME.PAS:1405`).
fn queue_debug_cue_with(sound_enabled: bool, audio: &mut EditorAudio, mut on_bell: impl FnMut()) {
    if sound_enabled {
        queue_editor_sound_with(audio, &SoundRequest::from_bytes(10, &[39, 4]), &mut on_bell);
    }
}

fn queue_editor_sound_with(
    audio: &mut EditorAudio,
    request: &SoundRequest,
    on_bell: &mut impl FnMut(),
) {
    audio.ensure_player();
    let failed = if let Some(player) = audio.player.as_mut() {
        audio.queue.enqueue(request, player);
        let failed = player.is_failed();
        if failed {
            audio.queue.clear(player);
        }
        failed
    } else {
        true
    };
    if failed {
        audio.player = None;
        audio.probe_failed = true;
        on_bell();
    }
}

/// The reference refusal branch runs `WorldUnload; WorldCreate` after
/// `PauseOnError` (`SRC/EDITOR.PAS:746-748`), resetting the editor to a blank
/// world and clearing the refusal text.
fn reset_after_refusal(editor: &mut Editor, session: &mut Session) {
    if session.take_reset_after_pause() {
        editor.new_world_state();
        session.reset_modals();
        session.refusal_sidebar = None;
        session.message = None;
    }
}

fn run_loop(
    frontend: &mut FrontendSession<'_>,
    editor: &mut Editor,
    options: RenderOptions,
    blink_counter: &mut TickTimeCounter,
    sound_enabled: bool,
    audio: &mut EditorAudio,
) -> Result<(), EditorUiError> {
    let mut session = Session::new(editor);
    // The reference shares the global `TickTimeCounter` with the game loop; the
    // editor resets only `cursorBlinker` at entry (`SRC/EDITOR.PAS:633`, `651`).
    // Keys typed during a text-window reveal stay in the BIOS buffer
    // (`TextWindowDrawOpen`/`DrawClose` only `Delay`, `SRC/TXTWIND.PAS:108-145`)
    // and are handled by the first editor read after it (`INPUT.PAS:210-215`).
    let mut animation_keys = InputBuffer::default();
    let mut blink_on = true;
    let mut last_blink = Instant::now();

    loop {
        if frontend.is_window_closed() {
            break;
        }
        let now = Instant::now();
        if now.duration_since(last_blink) >= BLINK_INTERVAL {
            blink_on = !blink_on;
            last_blink = now;
        }
        session.expire_message();
        let too_small = frontend
            .terminal
            .size()
            .is_ok_and(|size| !crate::tui::terminal_fits(size.width, size.height));
        frontend
            .terminal
            .draw(|frame| draw(frame, editor, &session, options, false, blink_on))?;
        if too_small {
            // Mirror the TUI's `< 80x25` guard (`DIV-045`): keep the
            // editor state frozen until resized, allowing only Ctrl-C to exit.
            match frontend.poll_event(Duration::from_millis(100))? {
                Some(FrontendEvent::CloseRequested) => break,
                Some(FrontendEvent::Input(Event::Key(key)))
                    if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat)
                        && key.modifiers.contains(KeyModifiers::CONTROL)
                        && matches!(key.code, KeyCode::Char('c') | KeyCode::Char('C')) =>
                {
                    break;
                }
                _ => {}
            }
            continue;
        }
        if session.take_debug_cue() {
            let mut bell_err = Ok(());
            queue_debug_cue_with(sound_enabled, audio, || {
                bell_err = frontend.ring_bell();
            });
            bell_err?;
        }
        if session.take_pause_on_error() {
            // The reference writes the refusal text, then `PauseOnError`
            // queues the cue and blocks (`SRC/EDITOR.PAS:740-748`), so draw
            // first to show the message during the delay.
            let mut bell_err = Ok(());
            pause_on_error_with(
                sound_enabled,
                audio,
                || {
                    bell_err = frontend.ring_bell();
                },
                std::thread::sleep,
            );
            bell_err?;
            reset_after_refusal(editor, &mut session);
        }
        if session.text_animator.borrow().is_animating(Instant::now()) {
            // `TextWindowDrawOpen`/`DrawClose` block input until the reveal
            // finishes (`SRC/TXTWIND.PAS:108-145`), but `Delay` does not consume
            // the BIOS buffer, so keep the key for the next editor read.
            match frontend.poll_event(Duration::from_millis(16))? {
                Some(FrontendEvent::CloseRequested) => break,
                Some(FrontendEvent::Input(Event::Key(key)))
                    if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) =>
                {
                    animation_keys.push(key);
                }
                _ => {}
            }
            continue;
        }
        if session.quit {
            break;
        }

        if editor.draw_mode == DrawMode::DrawingOn && !session.has_modal() {
            editor.place_tile(editor.cursor_x, editor.cursor_y);
        }

        let now = Instant::now();
        let blink_remaining = BLINK_INTERVAL.saturating_sub(now.duration_since(last_blink));
        let timeout = INPUT_POLL
            .min(blink_counter.remaining(EDITOR_BLINK_HUNDREDTHS, now))
            .min(blink_remaining);
        let key_event = if let Some(key) = animation_keys.update() {
            Some(key)
        } else {
            let ctx = session.gamepad_context();
            match frontend.poll_event_for(timeout, ctx)? {
                Some(FrontendEvent::CloseRequested) => break,
                Some(FrontendEvent::Input(Event::Key(key)))
                    if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) =>
                {
                    Some(key)
                }
                Some(FrontendEvent::GamepadKey(key)) => Some(key),
                _ => None,
            }
        };
        if let Some(key) = key_event {
            let before = (editor.cursor_x, editor.cursor_y);
            session.handle_key(editor, key);
            if let Some(path) = session.take_pending_load() {
                let mut snap_term = Terminal::new(TestBackend::new(80, 25))
                    .expect("snapshot terminal for editor loading");
                let _ =
                    snap_term.draw(|frame| draw(frame, editor, &session, options, true, blink_on));
                let snapshot = snap_term.backend().buffer().clone();
                let result = crate::tui::loading::run_loading_over(
                    &mut frontend.terminal,
                    options,
                    &snapshot,
                    |on_board| editor.load_with_progress(&path, |_| on_board()),
                );
                session.finish_load(&path, result);
            }
            // The reference redraws the cursor tile on every key (`658-660`);
            // a movement delta writes `#197` at the new cell (`710`) even when
            // the cursor is clamped at an edge, and the F1-F3 menu writes it
            // before blocking (`808-809`). The blink phase itself is not reset.
            let moved = movement_for_key(key.code).is_some()
                || (editor.cursor_x, editor.cursor_y) != before;
            editor.cursor_override = Some(session.category.is_some() || moved);
        } else {
            editor.cursor_override = None;
            advance_cursor_blink(blink_counter, &mut editor.cursor_blink, Instant::now());
        }
        // The cursor cell is redrawn on every pass (tile on the key path/idle
        // phase 0, `#197` otherwise), so a row-1 cursor erases the title cell
        // until the next refresh (`SRC/EDITOR.PAS:653-660`).
        editor.note_cursor_drawn();
    }
    Ok(())
}

/// `SoundHasTimeElapsed(TickTimeCounter, 15)` advances the cursor phase once per
/// fifteen DOS hundredths (`SRC/EDITOR.PAS:651-652`), three PIT ticks
/// (~164.8 ms). The phase is `(cursorBlinker + 1) mod 3`. Returns whether the
/// phase advanced.
fn advance_cursor_blink(counter: &mut TickTimeCounter, blink: &mut u8, now: Instant) -> bool {
    if counter.has_elapsed(EDITOR_BLINK_HUNDREDTHS, now) {
        *blink = (*blink + 1) % 3;
        true
    } else {
        false
    }
}

fn draw(
    frame: &mut ratatui::Frame<'_>,
    editor: &Editor,
    session: &Session,
    options: RenderOptions,
    headless: bool,
    blink_on: bool,
) {
    let area = frame.area();
    if !crate::tui::terminal_fits(area.width, area.height) {
        crate::tui::draw_too_small(frame, area.width, area.height, options);
        return;
    }
    let columns = Layout::horizontal([Constraint::Length(60), Constraint::Length(20)]).split(area);
    let board_area = columns[0];

    // `EditorLoop` draws the tile on the key path (`SRC/EDITOR.PAS:658-660`);
    // only cursor movement and the F1-F3 menu write `#197` (`710`, `808-809`).
    // Prompts and other modals block with the tile showing.
    let cursor = if session.category.is_some() {
        Some(true)
    } else if session.has_modal() {
        Some(false)
    } else {
        editor.cursor_override
    };
    frame.render_widget(
        Paragraph::new(render::board_lines_with_cursor_and_blink(
            editor, options, cursor, blink_on,
        )),
        board_area,
    );
    // Render any retained editor `H` help close residue in cols 55..=58
    // (`SRC/TXTWIND.PAS:129-145`, `160`).
    if !editor.help_residue.is_empty() {
        let buffer = frame.buffer_mut();
        for &(x, y, character, attr) in &editor.help_residue {
            let sx = board_area.x + x;
            let sy = board_area.y + y;
            if sx < buffer.area.right() && sy < buffer.area.bottom() {
                let ch = if character.is_control() {
                    '?'
                } else {
                    crate::tui::render::blink_glyph(character, options, attr, blink_on)
                };
                buffer.set_string(sx, sy, ch.to_string(), dos_style(options, attr));
            }
        }
    }
    frame.render_widget(
        Paragraph::new(render::sidebar_lines_with_options_and_blink(
            editor, options, blink_on,
        )),
        columns[1],
    );

    if let Some((message, _)) = &session.message {
        let message_area = Rect {
            x: board_area.x,
            y: board_area.y + board_area.height.saturating_sub(1),
            width: board_area.width,
            height: 1,
        };
        frame.render_widget(
            Paragraph::new(crate::tui::render::message_line_with_options(
                message, options,
            )),
            message_area,
        );
    }

    let text_view = editor_text_window_view(editor, session);
    let (text_view, reveal, phase, blocking) = if cfg!(test) || headless {
        // Unit tests and the headless screen harness draw the completed window;
        // the animator has its own deterministic timing tests
        // (`tui::text_window::tests`).
        (text_view, None, None, false)
    } else {
        let animation = session
            .text_animator
            .borrow_mut()
            .observe(text_view, Instant::now());
        (
            animation.view,
            animation.reveal,
            animation.phase,
            animation.blocking,
        )
    };
    // Sidebar overlays. The reference clears rows 3..24 for stat/text panels
    // and rows 3..20 for the category menu, keeping the header rows intact
    // (`SRC/GAME.PAS:117-123`, `SRC/EDITOR.PAS:808-842`, `1003-1019`).
    if let Some([line1, line2]) = &session.refusal_sidebar {
        // `EditorLoop` `L` refusal (`SRC/EDITOR.PAS:738-746`; DIV-034):
        // clears rows 3-5 and writes `Can not edit` / `a saved game!` or
        // `  <name>!` at column 63 (local column 3) in `$1E`.
        let mut rows = vec![vec![(' ', 0x11); 20]; 3];
        for row in &mut rows {
            row[0] = (cp437_char(179), 0x11);
        }
        put_text(&mut rows[1], 3, line1, 0x1E);
        put_text(&mut rows[2], 3, line2, 0x1E);
        render_sidebar_panel(frame, columns[1], 3, rows, options, blink_on);
    } else if session.newer_version {
        // `WorldLoad` writes `VideoWriteText(63, 5, $1E, ...)` and `(63, 6, ...)`
        // (`SRC/GAME.PAS:723-727`); sidebar-local column 3 is absolute 63, and
        // each line writes only its 16 cells without touching columns 60-62 or 79.
        let line = |text: &str| {
            text.chars()
                .map(|character| (character, 0x1E))
                .collect::<Vec<_>>()
        };
        let rows = vec![line("You need a newer"), line(" version of ZZT!")];
        let area = Rect {
            x: columns[1].x + 3,
            y: columns[1].y + 5,
            width: 16u16.min(columns[1].width.saturating_sub(3)),
            height: 2u16.min(columns[1].height.saturating_sub(5)),
        };
        frame.render_widget(
            Paragraph::new(crate::tui::render::cells_to_lines(rows, options)),
            area,
        );
    }
    if let Some(state) = &session.text {
        let rows = text_editor_sidebar_cells(&state.window);
        render_sidebar_panel(
            frame,
            columns[1],
            3,
            rows[3..25].to_vec(),
            options,
            blink_on,
        );
    } else if let Some(state) = &session.category {
        let rows = category_sidebar_cells(state, editor.color, editor.editor_elements_active);
        render_sidebar_panel(
            frame,
            columns[1],
            3,
            rows[3..21].to_vec(),
            options,
            blink_on,
        );
    } else if let Some(state) = &session.stat {
        let rows = stat_editor_sidebar_cells(editor, state);
        render_sidebar_panel(
            frame,
            columns[1],
            3,
            rows[3..25].to_vec(),
            options,
            blink_on,
        );
    }

    if let Some(view) = text_view {
        render_editor_text_window(frame, board_area, view.as_view(), options, reveal, phase);
        if let Some(state) = &session.text
            && !blocking
        {
            draw_text_editor_cursor(frame, board_area, state, options);
        }
    }

    // `SidebarPrompt*` overlays are drawn after the stat panel, matching the
    // reference's non-editable pass followed by the selected-field prompt
    // (`SRC/EDITOR.PAS:405-494`, `SRC/GAME.PAS:427-644`). The
    // `PopupPromptString` popup is drawn after the text window so it overlays
    // the still-open Board Info window (`SRC/GAME.PAS:1055-1067`).
    if let Some((prompt, action)) = &session.prompt {
        if *action == PendingAction::Debug {
            render_sidebar_panel(
                frame,
                columns[1],
                4,
                prompt.debug_sidebar_cells(),
                options,
                blink_on,
            );
        } else if let Some(y) = sidebar_prompt_y(*action, session.stat.as_ref()) {
            render_sidebar_panel(
                frame,
                columns[1],
                y,
                prompt.sidebar_cells(),
                options,
                blink_on,
            );
        } else {
            // Reference `PopupPromptString` draws a six-row text-window frame
            // at screen `(3, 18)`..`(3, 23)` over the still-open modal
            // (`SRC/GAME.PAS:1055-1067`). The frame and question use
            // `$4F`; the input line uses `$4E` (DIV-041).
            render_popup_prompt(frame, board_area, prompt, options);
        }
    }
}

/// The active editor text window, if any. Only one modal text window is shown
/// at a time (`TextWindowDrawOpen`/`DrawClose`, `SRC/TXTWIND.PAS:108-145`).
fn editor_text_window_view(
    editor: &Editor,
    session: &Session,
) -> Option<crate::tui::text_window::OwnedView> {
    if session.io_error {
        return Some(crate::tui::io_error::view(session.io_error_selected));
    }
    if session.help {
        // `H` calls `TextWindowDisplayFile('editor.hlp', ...)`
        // (`SRC/EDITOR.PAS:896-898`). The reference reads `ZZT.DAT` first, then
        // a plain file beside the world (`SRC/TXTWIND.PAS:518-598`); the
        // hardcoded lines are only a fallback when the resource is absent.
        let title = if session.help_hint_shown {
            format!(
                "{}Press ENTER for more info{}",
                cp437_char(174),
                cp437_char(175)
            )
        } else {
            "World editor help".to_string()
        };
        return Some(crate::tui::text_window::OwnedView::new(
            title,
            session.help_lines.clone(),
            Some(session.help_selected),
            Some(0),
            true,
            false,
        ));
    }
    if let Some(state) = &session.text {
        // `TextWindowEdit` uses the reference 50x18 text window
        // (`SRC/TXTWIND.PAS:370-516`). Passing `state.window_id` keeps live
        // edits from replaying the open/close animation.
        return Some(
            crate::tui::text_window::OwnedView::new(
                state.title.clone(),
                state.window.lines_as_strings(),
                Some(state.window.line_pos),
                Some(0),
                false,
                true,
            )
            .with_window_id(state.window_id),
        );
    }
    if let Some(state) = &session.list {
        // `EditorSelectBoard` uses a selectable text window
        // (`SRC/EDITOR.PAS:1092-1105`); `GameWorldLoad` titles its window
        // "ZZT Worlds" (`SRC/GAME.PAS:829-871`).
        return Some(crate::tui::text_window::OwnedView::new(
            text_window_title_with_hint(
                &state.title,
                &state.items,
                state.hint_shown.then_some(state.selected),
            ),
            state.items.clone(),
            Some(state.selected),
            Some(0),
            false,
            false,
        ));
    }
    if let Some(selected) = session.board_info {
        // `EditorEditBoardInfo` uses a selectable text window
        // (`SRC/EDITOR.PAS:262-350`).
        let lines = board_info_lines(editor);
        return Some(crate::tui::text_window::OwnedView::new(
            text_window_title_with_hint("Board Information", &lines, Some(selected)),
            lines,
            Some(selected),
            Some(0),
            false,
            false,
        ));
    }
    None
}

fn render_sidebar_panel(
    frame: &mut ratatui::Frame<'_>,
    sidebar_area: Rect,
    y: usize,
    rows: Vec<Vec<(char, u8)>>,
    options: RenderOptions,
    blink_on: bool,
) {
    let height = rows.len() as u16;
    let area = Rect {
        x: sidebar_area.x,
        y: sidebar_area.y + y as u16,
        width: 20,
        height: height.min(sidebar_area.height.saturating_sub(y as u16)),
    };
    frame.render_widget(
        Paragraph::new(crate::tui::render::cells_to_lines_with_blink(
            rows, options, blink_on,
        )),
        area,
    );
}

fn render_editor_text_window(
    frame: &mut ratatui::Frame<'_>,
    board_area: Rect,
    view: crate::tui::text_window::View<'_>,
    options: RenderOptions,
    reveal: Option<(usize, usize)>,
    phase: Option<crate::tui::text_window::RevealPhase>,
) {
    let area = Rect {
        x: board_area.x + crate::tui::text_window::X,
        y: board_area.y + crate::tui::text_window::Y,
        width: crate::tui::text_window::WIDTH - 1,
        height: crate::tui::text_window::FRAME_ROWS,
    };
    let rendered = match phase {
        Some(crate::tui::text_window::RevealPhase::Close) => {
            crate::tui::text_window::render_closing(&view, reveal)
        }
        _ => crate::tui::text_window::render(&view, reveal),
    };
    crate::tui::render::draw_window_cells(
        frame.buffer_mut(),
        (area.x, area.y),
        &rendered.cells,
        options,
    );
    crate::tui::render::draw_overflow_cells(frame, (area.x, area.y), &rendered.overflow, options);
}

fn draw_text_editor_cursor(
    frame: &mut ratatui::Frame<'_>,
    board_area: Rect,
    state: &TextEditorState,
    options: RenderOptions,
) {
    let character = state
        .window
        .lines
        .get(state.window.line_pos)
        .and_then(|line| line.get(state.window.char_pos))
        .map(|byte| cp437_char(*byte))
        .unwrap_or(' ');
    let x = board_area.x + crate::tui::text_window::X + 4 + state.window.char_pos as u16;
    let y = board_area.y + crate::tui::text_window::Y + 10;
    frame.render_widget(
        Paragraph::new(Span::styled(
            character.to_string(),
            dos_style(options, 0x70),
        )),
        Rect::new(x, y, 1, 1),
    );
}

/// Headless editor screen harness for the differential tests.
///
/// This is a doc-hidden test boundary: it applies the same `Session` key
/// handling as the terminal loop and renders through the same `draw` path into
/// an 80x25 `TestBackend` buffer. It exists so the editor screen matrix can
/// compare modals and prompts without a terminal. See ADR 0051.
#[doc(hidden)]
pub struct HeadlessEditor {
    editor: Editor,
    session: Session,
}

impl HeadlessEditor {
    pub fn new(editor: Editor) -> Self {
        let mut editor = editor;
        let session = Session::new(&mut editor);
        Self { editor, session }
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        let before = (self.editor.cursor_x, self.editor.cursor_y);
        self.session.handle_key(&mut self.editor, key);
        // Mirror `run_loop`'s loop-top drawing placement: the next pass paints
        // the cursor cell when drawing mode is on and no modal is open
        // (`SRC/EDITOR.PAS:646-647`).
        if self.editor.draw_mode == DrawMode::DrawingOn && !self.session.has_modal() {
            self.editor
                .place_tile(self.editor.cursor_x, self.editor.cursor_y);
        }
        // Mirror `run_loop`'s one-frame cursor override so the screen harness
        // models the reference movement/F1-F3 solid `#197` (DIV-224).
        let moved = movement_for_key(key.code).is_some()
            || (self.editor.cursor_x, self.editor.cursor_y) != before;
        self.editor.cursor_override = Some(self.session.category.is_some() || moved);
    }

    pub fn editor(&self) -> &Editor {
        &self.editor
    }

    pub fn has_modal(&self) -> bool {
        self.session.has_modal()
    }

    pub fn quit(&self) -> bool {
        self.session.quit
    }

    pub fn render(&mut self, options: RenderOptions, blink: u8) -> ratatui::buffer::Buffer {
        self.render_with_blink(options, blink, true)
    }

    pub fn render_with_blink(
        &mut self,
        options: RenderOptions,
        blink: u8,
        blink_on: bool,
    ) -> ratatui::buffer::Buffer {
        self.editor.cursor_blink = blink;
        // The reference redraws the cursor cell every pass, erasing a row-1
        // title cell (`SRC/EDITOR.PAS:653-660`).
        self.editor.note_cursor_drawn();
        let backend = TestBackend::new(80, 25);
        let mut terminal = Terminal::new(backend).expect("headless editor terminal");
        terminal
            .draw(|frame| draw(frame, &self.editor, &self.session, options, true, blink_on))
            .expect("headless editor draw");
        terminal.backend().buffer().clone()
    }
}

#[cfg(test)]
mod tests;
