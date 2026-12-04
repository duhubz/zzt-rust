//! `DisplayIOError` (`SRC/GAME.PAS:644-680`).
//!
//! The reference guard is `if IOResult = 0 then exit`. Turbo Pascal's
//! `IOResult` read consumes the pending error, so the `Str(IOResult, ...)`
//! that builds the title immediately afterwards reads 0: the title is always
//! `Error # 0`, regardless of the actual DOS error. The body is fixed text.
//! A leading `$` is the reference color marker consumed by
//! `TextWindowDrawLine`.

use crossterm::event::{KeyCode, KeyEvent};

use crate::tui::input::{is_text_window_accept, is_text_window_shift_move};
use crate::tui::text_window::OwnedView;

pub const TITLE: &str = "Error # 0";

/// Number of `TextWindowAppend` lines (`SRC/GAME.PAS:660-668`).
pub const LINE_COUNT: usize = 8;

/// `TextWindowSelect` pages by `TextWindowHeight - 4` (`SRC/TXTWIND.PAS:336-339`).
const PAGE_LINES: usize = 14;

/// The eight `TextWindowAppend` lines (`SRC/GAME.PAS:660-668`).
pub fn lines() -> Vec<String> {
    [
        "$DOS Error: ",
        "",
        "This may be caused by missing",
        "ZZT files or a bad disk.  If",
        "you are trying to save a game,",
        "your disk may be full -- try",
        "using a blank, formatted disk",
        "for saving the game!",
    ]
    .into_iter()
    .map(str::to_string)
    .collect()
}

/// Builds the `TextWindowSelect(textWindow, false, false)` view with
/// `LinePos` centered (`SRC/GAME.PAS:658-679`, `SRC/TXTWIND.PAS:94-100`).
pub fn view(selected: usize) -> OwnedView {
    OwnedView::new(
        TITLE,
        lines(),
        Some(selected.min(LINE_COUNT - 1)),
        None,
        false,
        false,
    )
}

/// Handles one key inside `DisplayIOError`'s `TextWindowSelect(state, false, false)`
/// (`SRC/GAME.PAS:677`, `SRC/TXTWIND.PAS:273-368`). Returns `true` when the
/// window closes.
pub fn handle_key(selected: &mut usize, key: KeyEvent) -> bool {
    let max = LINE_COUNT - 1;
    let shift_move = is_text_window_shift_move(key);
    match key.code {
        KeyCode::Esc => true,
        KeyCode::Up | KeyCode::Char('8') => {
            *selected = selected.saturating_sub(1);
            shift_move
        }
        KeyCode::Down | KeyCode::Char('2') => {
            *selected = (*selected + 1).min(max);
            shift_move
        }
        KeyCode::PageUp => {
            *selected = selected.saturating_sub(PAGE_LINES);
            false
        }
        KeyCode::PageDown => {
            *selected = (*selected + PAGE_LINES).min(max);
            false
        }
        _ if is_text_window_accept(key) => true,
        _ => false,
    }
}
