//! Reference loading indicator (`SidebarAnimateLoading`, `SRC/GAME.PAS:697-701`).
//!
//! `WorldLoad` clears sidebar rows 4 and 5, writes `Loading.....` at column 62
//! of row 5 (`SRC/GAME.PAS:706-709`), and advances an eight-frame spinner at
//! column 69 once per board read (`SRC/GAME.PAS:743-748`). The arrays are
//! `ProgressAnimColors`/`ProgressAnimStrings` (`SRC/GAME.PAS:89-91`).

use std::io;

use ratatui::Frame;
use ratatui::Terminal;
use ratatui::backend::Backend;
use ratatui::buffer::Cell;
use ratatui::layout::Rect;
use ratatui::widgets::Paragraph;

use crate::tui::MIN_TERMINAL_HEIGHT;
use crate::tui::MIN_TERMINAL_WIDTH;
use crate::tui::cp437::cp437_char;
use crate::tui::render::{BOARD_WIDTH, RenderOptions, SIDEBAR_WIDTH, cells_to_lines, dos_style};

/// `VideoWriteText(62, 5, $1F, 'Loading.....')` (`SRC/GAME.PAS:709`). The
/// reference `VideoWriteText` coordinates are 0-based.
pub const LOADING_TEXT_COLUMN: usize = 62;
pub const LOADING_ROW: usize = 5;
pub const SPINNER_COLUMN: usize = 69;
pub const LOADING_TEXT: &str = "Loading.....";
pub const LOADING_TEXT_ATTRIBUTE: u8 = 0x1F;
pub const SPINNER_COLORS: [u8; 8] = [0x14, 0x1C, 0x15, 0x1D, 0x16, 0x1E, 0x17, 0x1F];
pub const SPINNER_FRAMES: [&str; 8] = [
    "....|", "...*/", "..*.-", ".*..\\", "*...|", "..../", "....-", "....\\",
];

/// The sidebar's first cell is absolute column 60, so the reference column maps
/// to a local column by subtracting `BOARD_WIDTH`.
const fn local_column(column: usize) -> usize {
    column.saturating_sub(BOARD_WIDTH)
}

/// Cycles `ProgressAnimStrings`/`ProgressAnimColors` once per board.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LoadingAnimation {
    frame: usize,
}

impl LoadingAnimation {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn advance(&mut self) {
        self.frame = (self.frame + 1) % SPINNER_FRAMES.len();
    }

    pub fn frame(&self) -> usize {
        self.frame
    }

    /// The two reference-cleared sidebar rows (`SidebarClearLine(4)`, `(5)`):
    /// row 4 is blank, and row 5 carries the loading text and spinner.
    pub fn rows(&self) -> [Vec<(char, u8)>; 2] {
        [blank_row(), loading_row(self.frame)]
    }
}

/// The two rows after a successful or failed load (`SidebarClearLine(5)` and
/// the port's error cleanup): both are blank sidebar rows.
pub fn cleared_rows() -> [Vec<(char, u8)>; 2] {
    [blank_row(), blank_row()]
}

fn blank_row() -> Vec<(char, u8)> {
    let mut row = vec![(' ', 0x11); SIDEBAR_WIDTH];
    row[0] = (cp437_char(179), 0x11);
    row
}

fn loading_row(frame: usize) -> Vec<(char, u8)> {
    let mut row = blank_row();
    for (offset, character) in LOADING_TEXT.chars().enumerate() {
        let column = local_column(LOADING_TEXT_COLUMN) + offset;
        if let Some(cell) = row.get_mut(column) {
            *cell = (character, LOADING_TEXT_ATTRIBUTE);
        }
    }
    let frame = frame % SPINNER_FRAMES.len();
    for (offset, character) in SPINNER_FRAMES[frame].chars().enumerate() {
        let column = local_column(SPINNER_COLUMN) + offset;
        if let Some(cell) = row.get_mut(column) {
            *cell = (character, SPINNER_COLORS[frame]);
        }
    }
    row
}

/// Draws only sidebar rows 4 and 5 over the current frame without clearing the
/// board or any other sidebar rows (`SidebarClearLine(4)`, `SidebarClearLine(5)`,
/// `VideoWriteText(62, 5, $1F, 'Loading.....')`, `SRC/GAME.PAS:706-709`).
fn draw_loading_rows(frame: &mut Frame<'_>, rows: &[Vec<(char, u8)>; 2], options: RenderOptions) {
    let area = frame.area();
    if area.width < MIN_TERMINAL_WIDTH || area.height < MIN_TERMINAL_HEIGHT {
        return;
    }
    let loading_area = Rect {
        x: area.x + BOARD_WIDTH as u16,
        y: area.y + (LOADING_ROW - 1) as u16,
        width: SIDEBAR_WIDTH as u16,
        height: 2,
    };
    frame.render_widget(
        Paragraph::new(cells_to_lines(rows.to_vec(), options)),
        loading_area,
    );
}

/// Writes only sidebar rows 4 and 5 directly to the terminal backend so the
/// existing board and rows 0..4 / 6..25 stay untouched during `WorldLoad`
/// (`SRC/GAME.PAS:706-709`).
fn draw_loading_rows_direct<B: Backend>(
    terminal: &mut Terminal<B>,
    rows: &[Vec<(char, u8)>; 2],
    options: RenderOptions,
) {
    let mut cells = Vec::with_capacity(SIDEBAR_WIDTH * 2);
    for (row_offset, row) in rows.iter().enumerate() {
        let y = (LOADING_ROW - 1 + row_offset) as u16;
        for (col_offset, &(character, attribute)) in row.iter().enumerate() {
            let x = (BOARD_WIDTH + col_offset) as u16;
            let mut cell = Cell::default();
            let ch = if character.is_control() {
                '?'
            } else {
                character
            };
            cell.set_char(ch);
            cell.set_style(dos_style(options, attribute));
            cells.push((x, y, cell));
        }
    }
    let _ = terminal
        .backend_mut()
        .draw(cells.iter().map(|(x, y, cell)| (*x, *y, cell)));
    let _ = terminal.backend_mut().flush();
}

/// Runs `load`, drawing the reference spinner on sidebar rows 4–5 before each
/// board read without clearing the board or any other sidebar rows.
/// The terminal size is checked once; a too-small terminal skips the animation
/// and leaves the normal too-small overlay path untouched.
pub fn run_loading<B: Backend, T, E>(
    terminal: &mut Terminal<B>,
    options: RenderOptions,
    load: impl FnOnce(&mut dyn FnMut()) -> Result<T, E>,
) -> Result<T, E> {
    let fits = terminal
        .size()
        .is_ok_and(|size| size.width >= MIN_TERMINAL_WIDTH && size.height >= MIN_TERMINAL_HEIGHT);
    let mut animation = LoadingAnimation::new();
    let mut on_board = || {
        if fits {
            draw_loading_rows_direct(terminal, &animation.rows(), options);
        }
        animation.advance();
    };
    let result = load(&mut on_board);
    if fits {
        draw_loading_rows_direct(terminal, &cleared_rows(), options);
    }
    result
}

/// Runs `load` like [`run_loading`], redrawing `base_frame` underneath sidebar
/// rows 4–5 through `terminal.draw` so `ratatui`'s double-buffer stays in sync
/// while preserving every cell outside rows 4–5.
pub fn run_loading_over<B: Backend, T, E>(
    terminal: &mut Terminal<B>,
    options: RenderOptions,
    base_frame: &ratatui::buffer::Buffer,
    load: impl FnOnce(&mut dyn FnMut()) -> Result<T, E>,
) -> Result<T, E> {
    let fits = terminal
        .size()
        .is_ok_and(|size| size.width >= MIN_TERMINAL_WIDTH && size.height >= MIN_TERMINAL_HEIGHT);
    let mut animation = LoadingAnimation::new();
    let copy_base = |frame: &mut Frame<'_>| {
        let overlap = frame.area().intersection(base_frame.area);
        let dst = frame.buffer_mut();
        for y in overlap.top()..overlap.bottom() {
            for x in overlap.left()..overlap.right() {
                dst[(x, y)] = base_frame[(x, y)].clone();
            }
        }
    };
    let mut on_board = || {
        if fits {
            let rows = animation.rows();
            let _ = terminal.draw(|frame| {
                copy_base(frame);
                draw_loading_rows(frame, &rows, options);
            });
        }
        animation.advance();
    };
    let result = load(&mut on_board);
    if fits {
        let cleared = cleared_rows();
        let _ = terminal.draw(|frame| {
            copy_base(frame);
            draw_loading_rows(frame, &cleared, options);
        });
    }
    result
}

/// Convenience wrapper for the common `io::Result` load path used by tests.
pub fn run_loading_io<B: Backend, T>(
    terminal: &mut Terminal<B>,
    options: RenderOptions,
    load: impl FnOnce(&mut dyn FnMut()) -> io::Result<T>,
) -> io::Result<T> {
    run_loading(terminal, options, load)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn cell_text(row: &[(char, u8)]) -> String {
        row.iter().map(|(character, _)| *character).collect()
    }

    // Reference: `SidebarAnimateLoading` writes the frame at column 69 row 5
    // with the matching `ProgressAnimColors` entry (`SRC/GAME.PAS:89-91`,
    // `697-701`).
    #[test]
    fn spinner_frames_match_the_reference_arrays() {
        let mut animation = LoadingAnimation::new();
        for (frame, (text, color)) in SPINNER_FRAMES.iter().zip(SPINNER_COLORS).enumerate() {
            assert_eq!(animation.frame(), frame);
            let rows = animation.rows();
            // Local column 9 is reference column 69.
            let spinner: String = rows[1][9..14]
                .iter()
                .map(|(character, _)| *character)
                .collect();
            assert_eq!(&spinner, text);
            assert!(
                rows[1][9..14]
                    .iter()
                    .all(|(_, attribute)| *attribute == color)
            );
            animation.advance();
        }
        assert_eq!(animation.frame(), 0);
    }

    // Reference: `Loading.....` starts at column 62 row 5 in `$1F`
    // (`SRC/GAME.PAS:709`); the spinner overwrites its last five characters.
    #[test]
    fn loading_text_starts_at_column_62_and_uses_1f() {
        let rows = LoadingAnimation::new().rows();
        assert_eq!(rows[0][0], (cp437_char(179), 0x11));
        assert_eq!(
            &rows[1][2..9],
            &[
                ('L', 0x1F),
                ('o', 0x1F),
                ('a', 0x1F),
                ('d', 0x1F),
                ('i', 0x1F),
                ('n', 0x1F),
                ('g', 0x1F),
            ]
        );
        // The first frame `....|` replaces the trailing dots.
        assert_eq!(cell_text(&rows[1][9..14]), "....|");
        assert_eq!(rows[1][14..], [(' ', 0x11); 6]);
    }

    // Reference: rows 4 and 5 are cleared at load start (`SRC/GAME.PAS:706-708`)
    // and row 5 is cleared after a successful load (`:758`).
    #[test]
    fn loading_rows_are_cleared_after_the_load() {
        let rows = cleared_rows();
        assert!(
            rows[0][1..]
                .iter()
                .all(|(character, attribute)| { *character == ' ' && *attribute == 0x11 })
        );
        assert!(
            rows[1][1..]
                .iter()
                .all(|(character, attribute)| { *character == ' ' && *attribute == 0x11 })
        );
        assert_eq!(rows[0][0], (cp437_char(179), 0x11));
        assert_eq!(rows[1][0], (cp437_char(179), 0x11));
    }

    // Reference: the spinner advances once per board read
    // (`SRC/GAME.PAS:743-748`); `run_loading` calls the callback once per board.
    #[test]
    fn run_loading_draws_before_each_board_and_clears_afterwards() {
        let mut terminal =
            Terminal::new(TestBackend::new(MIN_TERMINAL_WIDTH, MIN_TERMINAL_HEIGHT)).unwrap();
        let mut boards = 0;
        let result: io::Result<()> =
            run_loading_io(&mut terminal, RenderOptions::default(), |on_board| {
                for _ in 0..3 {
                    boards += 1;
                    on_board();
                }
                Ok(())
            });
        result.unwrap();
        assert_eq!(boards, 3);

        let buffer = terminal.backend().buffer();
        // The cleared rows are blank after success.
        for row in [4, 5] {
            for column in 1..SIDEBAR_WIDTH {
                let cell = &buffer[((60 + column) as u16, row as u16)];
                assert_eq!(cell.symbol(), " ");
            }
        }
    }

    // A too-small terminal skips the loading draw, preserving the existing
    // too-small overlay path (`terminal_fits`, ADR 0029).
    #[test]
    fn run_loading_skips_the_animation_when_the_terminal_is_too_small() {
        let mut terminal = Terminal::new(TestBackend::new(40, 10)).unwrap();
        let mut calls = 0;
        let result: io::Result<()> =
            run_loading_io(&mut terminal, RenderOptions::default(), |on_board| {
                calls += 1;
                on_board();
                Ok(())
            });
        result.unwrap();
        assert_eq!(calls, 1);
    }

    // Reference `SRC/GAME.PAS:706-709` (DIV-109): `Loading.....` clears
    // only sidebar rows 4 and 5 and leaves the board (columns 0..60) and all
    // other sidebar rows (0..4, 6..25) intact.
    #[test]
    fn run_loading_preserves_board_and_other_sidebar_rows_r11_10() {
        let mut terminal =
            Terminal::new(TestBackend::new(MIN_TERMINAL_WIDTH, MIN_TERMINAL_HEIGHT)).unwrap();
        // Paint sentinel cells on the board and on sidebar rows 0..4 and 6..25.
        terminal
            .draw(|frame| {
                let buf = frame.buffer_mut();
                buf[(10, 10)].set_char('B');
                buf[(65, 1)].set_char('T');
                buf[(65, 10)].set_char('S');
            })
            .unwrap();
        let snapshot = terminal.backend().buffer().clone();

        let mut saw_loading = false;
        let result: io::Result<()> = run_loading_over(
            &mut terminal,
            RenderOptions::default(),
            &snapshot,
            |on_board| {
                on_board();
                saw_loading = true;
                Ok(())
            },
        );
        result.unwrap();
        assert!(saw_loading);

        let buf = terminal.backend().buffer();
        assert_eq!(
            buf[(10, 10)].symbol(),
            "B",
            "board cell must survive loading"
        );
        assert_eq!(
            buf[(65, 1)].symbol(),
            "T",
            "sidebar row 1 must survive loading"
        );
        assert_eq!(
            buf[(65, 10)].symbol(),
            "S",
            "sidebar row 10 must survive loading"
        );
        // Direct `run_loading` also preserves board & non-4/5 sidebar cells.
        let result2: io::Result<()> =
            run_loading_io(&mut terminal, RenderOptions::default(), |on_board| {
                on_board();
                Ok(())
            });
        result2.unwrap();
        let buf2 = terminal.backend().buffer();
        assert_eq!(buf2[(10, 10)].symbol(), "B");
        assert_eq!(buf2[(65, 1)].symbol(), "T");
        assert_eq!(buf2[(65, 10)].symbol(), "S");
    }
}
