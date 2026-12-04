//! Test-only 80x25 `(character, attribute)` snapshots for differential replay.
//!
//! The port renders through `ratatui`, so this module rebuilds the same cell
//! grid from the public render helpers before RGB conversion. It deliberately
//! compares DOS attribute bytes, not palette RGB values (`docs/adr/0047-differential-trace-harness.md`).

#![allow(dead_code)]

use ratatui::style::{Color, Style};
use ratatui::text::Line;
use zzt_port::cp437::encode_cp437;
use zzt_port::editor::ui::HeadlessEditor;
use zzt_port::engine::Engine;
use zzt_port::tui::game_flow::{GameFlow, Mode, NAME_ENTRY_QUESTION};
use zzt_port::tui::menu::{MenuMode, TitleMenu};
use zzt_port::tui::{render, text_window};

pub const SCREEN_WIDTH: usize = 80;
pub const SCREEN_HEIGHT: usize = 25;
pub const BOARD_WIDTH: usize = 60;
pub const SIDEBAR_WIDTH: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub character: u8,
    pub attribute: u8,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            character: b' ',
            attribute: 0x07,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    pub rows: [[Cell; SCREEN_WIDTH]; SCREEN_HEIGHT],
}

impl Default for Screen {
    fn default() -> Self {
        Self {
            rows: [[Cell::default(); SCREEN_WIDTH]; SCREEN_HEIGHT],
        }
    }
}

impl Screen {
    /// Builds a screen from the oracle's raw 80x25 character/attribute dump.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() != SCREEN_WIDTH * SCREEN_HEIGHT * 2 {
            return Err(format!(
                "oracle dump is {} bytes; expected {}",
                bytes.len(),
                SCREEN_WIDTH * SCREEN_HEIGHT * 2
            ));
        }
        let mut screen = Screen::default();
        for (y, row) in screen.rows.iter_mut().enumerate() {
            for (x, cell) in row.iter_mut().enumerate() {
                let offset = (y * SCREEN_WIDTH + x) * 2;
                *cell = Cell {
                    character: bytes[offset],
                    attribute: bytes[offset + 1],
                };
            }
        }
        Ok(screen)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(SCREEN_WIDTH * SCREEN_HEIGHT * 2);
        for row in &self.rows {
            for cell in row {
                bytes.push(cell.character);
                bytes.push(cell.attribute);
            }
        }
        bytes
    }

    pub fn set(&mut self, x: usize, y: usize, character: char, attribute: u8) {
        if x < SCREEN_WIDTH && y < SCREEN_HEIGHT {
            let encoded = encode_cp437(&character.to_string());
            self.rows[y][x] = Cell {
                character: encoded.first().copied().unwrap_or(b'?'),
                attribute,
            };
        }
    }

    pub fn set_raw(&mut self, x: usize, y: usize, character: u8, attribute: u8) {
        if x < SCREEN_WIDTH && y < SCREEN_HEIGHT {
            self.rows[y][x] = Cell {
                character,
                attribute,
            };
        }
    }
}

/// One comparison region from the trace schema.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Region {
    Board,
    Sidebar,
    Message,
    TextWindow,
    Monitor,
    Menu,
}

impl Region {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "board" => Some(Region::Board),
            "sidebar" => Some(Region::Sidebar),
            "message" => Some(Region::Message),
            "text_window" => Some(Region::TextWindow),
            "monitor" => Some(Region::Monitor),
            "menu" => Some(Region::Menu),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Region::Board => "board",
            Region::Sidebar => "sidebar",
            Region::Message => "message",
            Region::TextWindow => "text_window",
            Region::Monitor => "monitor",
            Region::Menu => "menu",
        }
    }

    /// Inclusive row/column bounds. `text_window` includes the reference
    /// overflow cells written past the 49-column frame (`SRC/TXTWIND.PAS:185-187`).
    pub fn bounds(self) -> (usize, usize, usize, usize) {
        match self {
            Region::Board => (0, SCREEN_HEIGHT - 1, 0, BOARD_WIDTH - 1),
            Region::Sidebar => (0, SCREEN_HEIGHT - 1, BOARD_WIDTH, SCREEN_WIDTH - 1),
            Region::Message => (SCREEN_HEIGHT - 1, SCREEN_HEIGHT - 1, 0, BOARD_WIDTH - 1),
            Region::TextWindow => (
                text_window::Y as usize,
                (text_window::Y + text_window::FRAME_ROWS - 1) as usize,
                text_window::X as usize,
                text_window::X as usize + text_window::GRID_WIDTH + text_window::OVERFLOW_WIDTH - 1,
            ),
            // The monitor/menu sidebar is the reference command column.
            Region::Monitor => (0, SCREEN_HEIGHT - 1, BOARD_WIDTH, SCREEN_WIDTH - 1),
            // A menu checkpoint compares the full screen because menu text
            // windows overlay the board.
            Region::Menu => (0, SCREEN_HEIGHT - 1, 0, SCREEN_WIDTH - 1),
        }
    }

    pub fn cells(self, screen: &Screen) -> Vec<Cell> {
        let (top, bottom, left, right) = self.bounds();
        let mut cells = Vec::with_capacity((bottom - top + 1) * (right - left + 1));
        for row in &screen.rows[top..=bottom] {
            cells.extend_from_slice(&row[left..=right]);
        }
        cells
    }
}

fn dos_index(color: Color) -> u8 {
    match color {
        Color::Rgb(0, 0, 0) => 0,
        Color::Rgb(0, 0, 170) => 1,
        Color::Rgb(0, 170, 0) => 2,
        Color::Rgb(0, 170, 170) => 3,
        Color::Rgb(170, 0, 0) => 4,
        Color::Rgb(170, 0, 170) => 5,
        Color::Rgb(170, 85, 0) => 6,
        Color::Rgb(170, 170, 170) => 7,
        Color::Rgb(85, 85, 85) => 8,
        Color::Rgb(85, 85, 255) => 9,
        Color::Rgb(85, 255, 85) => 10,
        Color::Rgb(85, 255, 255) => 11,
        Color::Rgb(255, 85, 85) => 12,
        Color::Rgb(255, 85, 255) => 13,
        Color::Rgb(255, 255, 85) => 14,
        Color::Rgb(255, 255, 255) => 15,
        // The message highlight uses named ratatui colors (black on yellow),
        // which correspond to DOS attribute `$E0`.
        Color::Black => 0,
        Color::Red => 4,
        Color::Green => 2,
        Color::Yellow => 14,
        Color::Blue => 1,
        Color::Magenta => 5,
        Color::Cyan => 3,
        Color::Gray => 7,
        Color::DarkGray => 8,
        Color::LightRed => 12,
        Color::LightGreen => 10,
        Color::LightYellow => 14,
        Color::LightBlue => 9,
        Color::LightMagenta => 13,
        Color::LightCyan => 11,
        Color::White => 15,
        // ratatui's `Color::Reset`/ANSI variants are not used by the DOS
        // renderers; map unknown values to black so a future style change is
        // visible as a diff rather than silently borrowing another color.
        _ => 0,
    }
}

fn style_attribute(style: Style) -> u8 {
    let foreground = style.fg.map(dos_index).unwrap_or(0x0F);
    let background = style.bg.map(dos_index).unwrap_or(0);
    foreground | (background << 4)
}

fn cell_attribute(cell: &ratatui::buffer::Cell) -> u8 {
    style_attribute(Style::default().fg(cell.fg).bg(cell.bg))
}

/// The editor screen rendered through the headless editor harness.
///
/// The harness renders an 80x25 `TestBackend` buffer; the conversion assumes
/// that size and does not apply the DOS blink-bit normalization (the editor
/// renderer already drops it).
pub fn snapshot_editor(
    editor: &mut HeadlessEditor,
    options: render::RenderOptions,
    blink: u8,
) -> Screen {
    let buffer = editor.render(options, blink);
    let mut screen = Screen::default();
    for y in 0..SCREEN_HEIGHT {
        for x in 0..SCREEN_WIDTH {
            let cell = &buffer.content()[y * SCREEN_WIDTH + x];
            let character = cell.symbol().chars().next().unwrap_or(' ');
            screen.set(x, y, character, cell_attribute(cell));
        }
    }
    screen
}

fn write_line(screen: &mut Screen, x: usize, y: usize, line: &Line<'_>, max_width: usize) {
    let mut column = 0;
    for span in &line.spans {
        let attribute = style_attribute(span.style);
        for character in span.content.chars() {
            if column >= max_width {
                return;
            }
            screen.set(x + column, y, character, attribute);
            column += 1;
        }
    }
}

/// The play screen: 60x25 board plus the 20-column status sidebar, the message
/// row, sidebar prompts, and any open OOP/scroll text window.
///
/// Uses the recorded `BoardDrawTile` log as the screen buffer. Callers that run
/// multiple ticks (the trace replay) should keep their own `ScreenBuffer` and
/// call [`snapshot_play_with_screen`] so residue survives between checkpoints.
pub fn snapshot_play(
    engine: &Engine,
    flow: &GameFlow,
    options: render::RenderOptions,
    blink_on: bool,
) -> Screen {
    let board_screen = render::ScreenBuffer::from_draw_log(engine);
    snapshot_play_with_screen(engine, &board_screen, flow, options, blink_on)
}

/// The play screen rendered from an explicit persistent board buffer.
pub fn snapshot_play_with_screen(
    engine: &Engine,
    board_screen: &render::ScreenBuffer,
    flow: &GameFlow,
    options: render::RenderOptions,
    blink_on: bool,
) -> Screen {
    let mut screen = Screen::default();

    // Trace/DOS checkpoints are captured after a tick, before the paused
    // branch's blink overlay runs (`SRC/GAME.PAS:1519-1533`), so render the
    // board without a pause phase. The UI loop supplies the phase at draw time.
    let board = render::board_lines_from_screen(board_screen, engine, options, None);
    for (y, line) in board.iter().enumerate() {
        write_line(&mut screen, 0, y, line, BOARD_WIDTH);
    }

    // The base-screen buffer owns the sidebar and the message row (ADR 0062);
    // the message row is board row 25, already rendered above.
    let sidebar = render::sidebar_lines_from_screen(board_screen, options);
    for (y, line) in sidebar.iter().enumerate() {
        write_line(&mut screen, BOARD_WIDTH, y, line, SIDEBAR_WIDTH);
    }

    if let Some((row, lines)) = render::play_prompt_lines(flow, options, blink_on) {
        for (offset, line) in lines.iter().enumerate() {
            write_line(&mut screen, BOARD_WIDTH, row + offset, line, SIDEBAR_WIDTH);
        }
    }

    if let Some(status) = flow.status() {
        let line = render::status_line_with_options(status, options);
        write_line(&mut screen, BOARD_WIDTH + 4, 5, &line, SIDEBAR_WIDTH - 4);
    }

    if let Some(window) = engine.text_window() {
        let title = window.hint().unwrap_or(window.title.as_str());
        let view = text_window::View {
            title,
            lines: &window.lines,
            selected: Some(window.selected),
            start: Some(0),
            viewing_file: window.viewing_file,
            without_formatting: false,
        };
        overlay_text_window(&mut screen, &view);
    } else if flow.mode() == Mode::HelpWindow {
        // `H` displays `GAME.HLP` through `TextWindowDisplayFile`
        // (`SRC/ELEMENTS.PAS:1447-1452`, `SRC/TXTWIND.PAS:619-632`), which uses
        // the same file-viewer layout as About. The engine's OOP/scroll window
        // takes priority, matching `play_text_window_view`.
        let lines = flow.help_window_all_lines();
        let view = text_window::View {
            title: flow.help_window_title(),
            lines: &lines,
            selected: Some(flow.help_selected()),
            start: Some(0),
            viewing_file: true,
            without_formatting: false,
        };
        overlay_text_window(&mut screen, &view);
    } else if flow.mode() == Mode::NameEntry {
        // `HighScoresAdd` draws the preview with `LinePos := listPos` and the
        // `$1C` selection arrows, then `PopupPromptString` overlays its prompt
        // (`SRC/EDITOR.PAS:1054-1061`, `SRC/GAME.PAS:1055-1071`).
        let title = flow.name_entry_title();
        let lines = flow.preview_lines();
        let view = text_window::View {
            title: &title,
            lines: &lines,
            selected: flow.preview_selected(),
            start: None,
            viewing_file: false,
            without_formatting: false,
        };
        overlay_text_window(&mut screen, &view);
        overlay_name_entry_popup(&mut screen, flow.name());
    }

    screen
}

/// The title/monitor screen: board plus the monitor sidebar and any menu text
/// window (picker/About/high scores).
pub fn snapshot_menu(
    engine: &Engine,
    menu: &TitleMenu,
    options: render::RenderOptions,
    blink_on: bool,
) -> Screen {
    let mut screen = Screen::default();

    // Checkpoints are after-tick states; the monitor is never paused, so no
    // pause overlay is applied (`SRC/GAME.PAS:1519-1533`). The board and base
    // sidebar come from the recorded draw log plus the static monitor sidebar
    // (ADR 0062).
    let board_screen = render::ScreenBuffer::from_draw_log_monitor(engine, menu);
    let board = render::board_lines_from_screen(&board_screen, engine, options, None);
    for (y, line) in board.iter().enumerate() {
        write_line(&mut screen, 0, y, line, BOARD_WIDTH);
    }

    let sidebar = render::sidebar_lines_from_screen(&board_screen, options);
    for (y, line) in sidebar.iter().enumerate() {
        write_line(&mut screen, BOARD_WIDTH, y, line, SIDEBAR_WIDTH);
    }

    if let Some((row, column, lines)) = render::menu_notice_overlay(menu, options) {
        for (offset, line) in lines.iter().enumerate() {
            write_line(
                &mut screen,
                BOARD_WIDTH + column,
                row + offset,
                line,
                SIDEBAR_WIDTH - column,
            );
        }
    }

    if let Some((row, lines)) = render::menu_prompt_lines(menu, options, blink_on) {
        for (offset, line) in lines.iter().enumerate() {
            write_line(&mut screen, BOARD_WIDTH, row + offset, line, SIDEBAR_WIDTH);
        }
    }

    match menu.mode() {
        MenuMode::WorldPicker | MenuMode::SavedGamePicker => {
            let lines = menu.picker_all_lines();
            let view = text_window::View {
                title: menu.picker_title(),
                lines: &lines,
                selected: Some(menu.selection()),
                start: Some(0),
                viewing_file: false,
                without_formatting: false,
            };
            overlay_text_window(&mut screen, &view);
        }
        MenuMode::About => {
            let lines = menu.about_window_lines();
            let view = text_window::View {
                title: "About ZZT...",
                lines: &lines,
                selected: Some(menu.about_selected()),
                start: None,
                viewing_file: true,
                without_formatting: false,
            };
            overlay_text_window(&mut screen, &view);
        }
        MenuMode::HighScores => {
            let lines = menu.high_score_lines();
            let title = format!("High scores for {}", menu.world_name());
            let view = text_window::View {
                title: &title,
                lines: &lines,
                selected: Some(menu.high_score_selected()),
                start: None,
                viewing_file: true,
                without_formatting: false,
            };
            overlay_text_window(&mut screen, &view);
        }
        _ => {}
    }

    screen
}

/// Overlays `PopupPromptString`'s six-row frame at `(3, 18)`
/// (`SRC/GAME.PAS:1055-1071`).
fn overlay_name_entry_popup(screen: &mut Screen, name: &str) {
    let cells = text_window::popup_cells(NAME_ENTRY_QUESTION, name);
    let origin_x = text_window::POPUP_X as usize;
    let origin_y = text_window::POPUP_Y as usize;
    for (row, cells) in cells.iter().enumerate() {
        for (column, &(character, attribute)) in cells.iter().enumerate() {
            screen.set(origin_x + column, origin_y + row, character, attribute);
        }
    }
}

fn overlay_text_window(screen: &mut Screen, view: &text_window::View<'_>) {
    let rendered = text_window::render(view, None);
    let origin_x = text_window::X as usize;
    let origin_y = text_window::Y as usize;
    for (row, cells) in rendered.cells.iter().enumerate() {
        for (column, &(character, attribute)) in cells.iter().enumerate() {
            screen.set(origin_x + column, origin_y + row, character, attribute);
        }
    }
    for (row, column, character, attribute) in rendered.overflow {
        screen.set(origin_x + column, origin_y + row, character, attribute);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_dump_bytes_round_trip() {
        let mut screen = Screen::default();
        screen.set_raw(0, 0, b'A', 0x1F);
        screen.set_raw(SCREEN_WIDTH - 1, SCREEN_HEIGHT - 1, 219, 0x70);
        let bytes = screen.to_bytes();
        assert_eq!(Screen::from_bytes(&bytes).unwrap(), screen);
        assert!(Screen::from_bytes(&bytes[..10]).is_err());
    }

    #[test]
    fn named_message_colors_map_to_dos_attribute_e0() {
        let style = Style::default().fg(Color::Black).bg(Color::Yellow);
        assert_eq!(style_attribute(style), 0xE0);
    }

    #[test]
    fn text_window_region_includes_overflow_columns() {
        let (_, _, left, right) = Region::TextWindow.bounds();
        assert_eq!(left, text_window::X as usize);
        assert_eq!(
            right,
            text_window::X as usize + text_window::GRID_WIDTH + text_window::OVERFLOW_WIDTH - 1
        );
    }
}
