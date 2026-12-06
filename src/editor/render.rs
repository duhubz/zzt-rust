//! Rendering helpers for the editor's 60x25 board and 20-column sidebar.
//!
//! The editor always draws boards fully lit (`InitElementsEditor`,
//! `SRC/ELEMENTS.PAS:1952-1958`) and uses the reference sidebar layout from
//! `EditorDrawSidebar` (`SRC/EDITOR.PAS:89-143`).

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use crate::engine::{
    E_BLINK_WALL, E_BOARD_EDGE, E_BOMB, E_CONVEYOR_CCW, E_CONVEYOR_CW, E_DUPLICATOR, E_EMPTY,
    E_INVISIBLE, E_LINE, E_OBJECT, E_PLAYER, E_PUSHER, E_SPINNING_GUN, E_STAR, E_TEXT_MIN,
    E_TEXT_WHITE, E_TRANSPORTER, element_def,
};
use crate::tui::cp437::cp437_char;
use crate::tui::render::{RenderOptions, VideoMode, blink_glyph, dos_style};
use crate::world::{BOARD_HEIGHT, BOARD_WIDTH, Stat};

use super::Editor;
use super::elements::EDITOR_PATTERNS;

pub const SIDEBAR_WIDTH: usize = 20;

const STAR_ANIM: [u8; 4] = [179, 47, 196, 92];
const TRANSPORTER_NS: [u8; 8] = *b"^~^-v_v-";
const TRANSPORTER_EW: [u8; 8] = [b'(', b'<', b'(', 179, b')', b'>', b')', 179];
const LINE_CHARS: [u8; 16] = [
    249, 208, 210, 186, 181, 188, 187, 185, 198, 200, 201, 204, 205, 202, 203, 206,
];

fn attr_style(options: RenderOptions, attr: u8) -> Style {
    dos_style(options, attr)
}

/// `SidebarClearLine` fills blanks and the border with `$11`
/// (`SRC/GAME.PAS:112-115`); the editor uses the same sidebar background.
fn sidebar_default_style(options: RenderOptions) -> Style {
    dos_style(options, 0x11)
}

fn stat_at(editor: &Editor, x: i16, y: i16) -> Option<&Stat> {
    editor
        .board()
        .stats
        .iter()
        .find(|stat| stat.x as i16 == x && stat.y as i16 == y)
}

/// Draw-state character at tick 0 for dynamic elements.
pub fn dynamic_character(editor: &Editor, element: u8, x: i16, y: i16) -> u8 {
    match element {
        E_CONVEYOR_CW => 179,
        E_CONVEYOR_CCW => 92,
        E_TRANSPORTER => {
            let Some(stat) = stat_at(editor, x, y) else {
                return element_def(element).character;
            };
            if stat.step_x == 0 {
                let index = (stat.step_y * 2 + 2).rem_euclid(8) as usize;
                TRANSPORTER_NS[index]
            } else {
                let index = (stat.step_x * 2 + 2).rem_euclid(8) as usize;
                TRANSPORTER_EW[index]
            }
        }
        E_STAR => STAR_ANIM[0],
        E_BOMB => {
            let p1 = stat_at(editor, x, y).map(|stat| stat.p1).unwrap_or(0);
            if p1 <= 1 { 11 } else { 48u8.wrapping_add(p1) }
        }
        E_DUPLICATOR => {
            let p1 = stat_at(editor, x, y).map(|stat| stat.p1).unwrap_or(0);
            match p1 {
                1 => 250,
                2 => 249,
                3 => 248,
                4 => 111,
                5 => 79,
                _ => 250,
            }
        }
        E_PUSHER => {
            let Some(stat) = stat_at(editor, x, y) else {
                // `ElementPusherDraw` reads `Board.Stats[-1]` for a statless
                // tile; the wiki `Pusher` page documents char 31 for the
                // zero-step dummy record (DIV-171).
                return 31;
            };
            if stat.step_x == 1 {
                16
            } else if stat.step_x == -1 {
                17
            } else if stat.step_y == -1 {
                30
            } else {
                31
            }
        }
        E_SPINNING_GUN => 24,
        E_BLINK_WALL => 206,
        E_LINE => {
            // `ElementLineDraw` reads `Board.Tiles` in the reference's
            // `NeighborDeltaX`/`NeighborDeltaY` order (`SRC/GAME.PAS:97-98`);
            // `WorldLoad` fills the out-of-board border with `TileBoardEdge`
            // (`SRC/GAME.PAS:292-297`), so an off-board neighbor counts as
            // `E_BOARD_EDGE` (`SRC/ELEMENTS.PAS:398-411`, `SRC/GAME.PAS:107`).
            // The editor's `BoardDrawTile` uses the same glyph
            // (`SRC/EDITOR.PAS:145-156`).
            let neighbors = [(0, -1), (0, 1), (-1, 0), (1, 0)];
            let mut value = 1u16;
            let mut shift = 1u16;
            for (dx, dy) in neighbors {
                let neighbor = editor
                    .tile(x + dx, y + dy)
                    .map_or(E_BOARD_EDGE, |tile| tile.element);
                if neighbor == E_LINE || neighbor == E_BOARD_EDGE {
                    value += shift;
                }
                shift <<= 1;
            }
            LINE_CHARS[(value.saturating_sub(1) as usize).min(LINE_CHARS.len() - 1)]
        }
        _ => element_def(element).character,
    }
}

fn is_dark_hidden(editor: &Editor, x: i16, y: i16) -> bool {
    if editor.editor_elements_active || !editor.board().info.is_dark {
        return false;
    }
    let Some(tile) = editor.tile(x, y) else {
        return false;
    };
    if element_def(tile.element).visible_in_dark {
        return false;
    }
    if editor.world.info.torch_ticks > 0 {
        let (px, py) = editor
            .board()
            .stats
            .first()
            .map(|stat| (stat.x as i16, stat.y as i16))
            .unwrap_or((1, 1));
        let dx = px - x;
        let dy = py - y;
        if dx * dx + dy * dy * 2 < 50 {
            return false;
        }
    }
    true
}

pub fn tile_glyph(editor: &Editor, x: i16, y: i16) -> char {
    let Some(tile) = editor.tile(x, y) else {
        return ' ';
    };
    if is_dark_hidden(editor, x, y) {
        return cp437_char(176);
    }
    match tile.element {
        E_EMPTY => ' ',
        // `ElementObjectDraw` reads `Board.Stats[GetStatIdAt(x, y)].P1`
        // (`SRC/ELEMENTS.PAS:949-952`). A statless object reads `Board.Stats[-1]`
        // at `Tiles[61][15].Color`, which is `0` after `BoardCreate`
        // (`SRC/GAME.PAS:291-298`), so it draws a blank cell rather than `?`.
        E_OBJECT => stat_at(editor, x, y).map_or(cp437_char(0), |stat| cp437_char(stat.p1)),
        E_PLAYER => cp437_char(2),
        element if element >= E_TEXT_MIN => cp437_char(tile.color),
        E_INVISIBLE => {
            if editor.editor_elements_active {
                cp437_char(176)
            } else {
                ' '
            }
        }
        _ => cp437_char(dynamic_character(editor, tile.element, x, y)),
    }
}

pub fn tile_style(editor: &Editor, x: i16, y: i16) -> Style {
    tile_style_with_options(editor, x, y, RenderOptions::default())
}

fn tile_attribute(editor: &Editor, x: i16, y: i16, options: RenderOptions) -> u8 {
    let Some(tile) = editor.tile(x, y) else {
        return 0x0F;
    };
    if is_dark_hidden(editor, x, y) {
        return 0x07;
    }
    if tile.element == E_EMPTY {
        return 0x0F;
    }
    if tile.element >= E_TEXT_MIN {
        if tile.element == E_TEXT_WHITE {
            return 0x0F;
        }
        // `BoardDrawTile` draws every ID `>= E_TEXT_MIN` as text and derives
        // the background from the ID (`SRC/GAME.PAS:383-392`). IDs above 53
        // are outside the element table but still take this branch, including
        // the byte truncation of `((id - 47) + 1) * 16`.
        let background = tile.element - E_TEXT_MIN + 1;
        // `BoardDrawTile` uses `background * 16` in monochrome and
        // `background * 16 + $F` in color (`SRC/GAME.PAS:387-392`).
        return match options.video {
            VideoMode::Monochrome => background << 4,
            VideoMode::Color => (background << 4) | 0x0F,
        };
    }
    tile.color
}

pub fn tile_style_with_options(editor: &Editor, x: i16, y: i16, options: RenderOptions) -> Style {
    attr_style(options, tile_attribute(editor, x, y, options))
}

pub fn cursor_visible(blink: u8) -> bool {
    !blink.is_multiple_of(3)
}

/// Builds the board lines, including the centered board title and the cursor
/// (`EditorDrawRefresh`, `SRC/EDITOR.PAS:172-185`; cursor `SRC/EDITOR.PAS:650-660`).
pub fn board_lines(editor: &Editor) -> Vec<Line<'static>> {
    board_lines_with_options(editor, RenderOptions::default())
}

pub fn board_lines_with_options(editor: &Editor, options: RenderOptions) -> Vec<Line<'static>> {
    board_lines_with_cursor(editor, options, editor.cursor_override)
}

/// Builds the board lines with an explicit cursor drawing decision. `None`
/// follows the blink phase; `Some(true)` writes the solid `#197` and
/// `Some(false)` leaves the tile showing.
pub(crate) fn board_lines_with_cursor(
    editor: &Editor,
    options: RenderOptions,
    cursor: Option<bool>,
) -> Vec<Line<'static>> {
    board_lines_with_cursor_and_blink(editor, options, cursor, true)
}

pub(crate) fn board_lines_with_cursor_and_blink(
    editor: &Editor,
    options: RenderOptions,
    cursor: Option<bool>,
    blink_on: bool,
) -> Vec<Line<'static>> {
    let mut cells: Vec<Vec<(char, Style)>> = (1..=BOARD_HEIGHT as i16)
        .map(|y| {
            (1..=BOARD_WIDTH as i16)
                .map(|x| {
                    let attr = tile_attribute(editor, x, y, options);
                    let glyph = blink_glyph(tile_glyph(editor, x, y), options, attr, blink_on);
                    (glyph, attr_style(options, attr))
                })
                .collect()
        })
        .collect();

    let name_bytes = editor.board().name.as_bytes();
    let (title, start) = if name_bytes.is_empty() {
        (" Untitled ".to_string(), 26)
    } else {
        let name: String = name_bytes.iter().map(|byte| cp437_char(*byte)).collect();
        let start = (BOARD_WIDTH - 1).saturating_sub(name_bytes.len()) / 2;
        (format!(" {name} "), start)
    };
    let title_chars: Vec<char> = title.chars().collect();
    let title_style = attr_style(options, 0x70);
    // `EditorDrawRefresh` writes the title once (`SRC/EDITOR.PAS:172-185`).
    // A tile drawn over row 1 replaces its cell until the next refresh, so the
    // title is hidden once the live tile no longer matches the refresh
    // snapshot.
    for (offset, character) in title_chars.into_iter().enumerate() {
        let column = start + offset;
        if column >= BOARD_WIDTH {
            continue;
        }
        let title_shown = editor.title_columns.get(column).copied().unwrap_or(false)
            && editor
                .title_row_tiles
                .get(column)
                .is_some_and(|tile| *tile == editor.board().tiles[0][column]);
        if title_shown {
            cells[0][column] = (character, title_style);
        }
    }

    let draw_cursor = match cursor {
        Some(visible) => visible,
        None => cursor_visible(editor.cursor_blink),
    };
    if draw_cursor {
        let row = (editor.cursor_y - 1) as usize;
        let column = (editor.cursor_x - 1) as usize;
        cells[row][column] = (cp437_char(197), attr_style(options, 0x0F));
    }

    cells
        .into_iter()
        .map(|row| {
            Line::from(
                row.into_iter()
                    .map(|(character, style)| Span::styled(character.to_string(), style))
                    .collect::<Vec<_>>(),
            )
        })
        .collect()
}

fn copied_tile_glyph(editor: &Editor) -> char {
    let tile = editor.copied_tile;
    match tile.element {
        // Text elements (and out-of-range IDs > 53, DIV-245) have
        // `Character = ' '` and no draw procedure (`SRC/EDITOR.PAS:136-140`).
        element if element >= E_TEXT_MIN => ' ',
        E_INVISIBLE => {
            if editor.editor_elements_active {
                cp437_char(176)
            } else {
                ' '
            }
        }
        // `ElementDefs[element].HasDrawProc` calls `DrawProc(copiedX, copiedY, ch)`
        // against the live board and stats at `(copied_x, copied_y)`
        // (`SRC/EDITOR.PAS:136-140`). For an object, `ElementObjectDraw` reads
        // `Board.Stats[GetStatIdAt(...)].P1`; a statless position reads
        // `Board.Stats[-1].P1 = 0`, drawing a blank cell rather than `?`.
        E_OBJECT => stat_at(editor, editor.copied_x, editor.copied_y)
            .map_or(cp437_char(0), |stat| cp437_char(stat.p1)),
        E_CONVEYOR_CW | E_CONVEYOR_CCW | E_TRANSPORTER | E_STAR | E_BOMB | E_DUPLICATOR
        | E_PUSHER | E_SPINNING_GUN | E_BLINK_WALL | E_LINE => cp437_char(dynamic_character(
            editor,
            tile.element,
            editor.copied_x,
            editor.copied_y,
        )),
        _ => cp437_char(element_def(tile.element).character),
    }
}

fn put(
    cells: &mut [Vec<(char, Style)>],
    row: usize,
    column: usize,
    text: &str,
    attr: u8,
    options: RenderOptions,
    blink_on: bool,
) {
    let style = attr_style(options, attr);
    for (offset, character) in text.chars().enumerate() {
        let column = column + offset;
        if column < SIDEBAR_WIDTH && row < cells.len() {
            let glyph = blink_glyph(character, options, attr, blink_on);
            cells[row][column] = (glyph, style);
        }
    }
}

fn put_char(
    cells: &mut [Vec<(char, Style)>],
    row: usize,
    column: usize,
    character: char,
    attr: u8,
    options: RenderOptions,
    blink_on: bool,
) {
    if column < SIDEBAR_WIDTH && row < cells.len() {
        let glyph = blink_glyph(character, options, attr, blink_on);
        cells[row][column] = (glyph, attr_style(options, attr));
    }
}

fn sidebar_cells(
    editor: &Editor,
    options: RenderOptions,
    blink_on: bool,
) -> Vec<Vec<(char, Style)>> {
    let mut cells = vec![vec![(' ', sidebar_default_style(options)); SIDEBAR_WIDTH]; BOARD_HEIGHT];
    for row in &mut cells {
        row[0] = (cp437_char(179), sidebar_default_style(options));
    }

    put(
        &mut cells,
        0,
        1,
        "     - - - -       ",
        0x1F,
        options,
        blink_on,
    );
    put(&mut cells, 1, 2, "  ZZT Editor   ", 0x70, options, blink_on);
    put(
        &mut cells,
        2,
        1,
        "     - - - -       ",
        0x1F,
        options,
        blink_on,
    );

    put(&mut cells, 4, 1, " L ", 0x70, options, blink_on);
    put(&mut cells, 4, 4, " Load", 0x1F, options, blink_on);
    put(&mut cells, 4, 10, " H ", 0x70, options, blink_on);
    put(&mut cells, 4, 13, " Help", 0x1E, options, blink_on);

    put(&mut cells, 5, 1, " S ", 0x30, options, blink_on);
    put(&mut cells, 5, 4, " Save", 0x1F, options, blink_on);
    put(&mut cells, 5, 10, " Q ", 0x30, options, blink_on);
    put(&mut cells, 5, 13, " Quit", 0x1F, options, blink_on);

    put(&mut cells, 7, 1, " B ", 0x70, options, blink_on);
    put(&mut cells, 7, 5, " Switch boards", 0x1F, options, blink_on);
    put(&mut cells, 8, 1, " I ", 0x30, options, blink_on);
    put(&mut cells, 8, 5, " Board Info", 0x1F, options, blink_on);

    put(&mut cells, 10, 1, "  f1   ", 0x70, options, blink_on);
    put(&mut cells, 10, 8, " Item", 0x1F, options, blink_on);
    put(&mut cells, 11, 1, "  f2   ", 0x30, options, blink_on);
    put(&mut cells, 11, 8, " Creature", 0x1F, options, blink_on);
    put(&mut cells, 12, 1, "  f3   ", 0x70, options, blink_on);
    put(&mut cells, 12, 8, " Terrain", 0x1F, options, blink_on);
    put(&mut cells, 13, 1, "  f4   ", 0x30, options, blink_on);
    put(&mut cells, 13, 8, " Enter text", 0x1F, options, blink_on);

    put(&mut cells, 15, 1, " Space ", 0x70, options, blink_on);
    put(&mut cells, 15, 8, " Plot", 0x1F, options, blink_on);
    put(&mut cells, 16, 1, "  Tab  ", 0x30, options, blink_on);
    put(&mut cells, 16, 8, " Draw mode", 0x1F, options, blink_on);

    put(&mut cells, 18, 1, " P ", 0x70, options, blink_on);
    put(&mut cells, 18, 4, " Pattern", 0x1F, options, blink_on);
    put(&mut cells, 19, 1, " C ", 0x30, options, blink_on);
    put(&mut cells, 19, 4, " Color:", 0x1F, options, blink_on);

    for index in 9..=15usize {
        put_char(
            &mut cells,
            22,
            index + 1,
            cp437_char(219),
            index as u8,
            options,
            blink_on,
        );
    }
    for (index, element) in EDITOR_PATTERNS.iter().enumerate() {
        put_char(
            &mut cells,
            22,
            index + 2,
            cp437_char(element_def(*element).character),
            0x0F,
            options,
            blink_on,
        );
    }
    put_char(
        &mut cells,
        22,
        2 + EDITOR_PATTERNS.len(),
        copied_tile_glyph(editor),
        editor.copied_tile.color,
        options,
        blink_on,
    );

    // `SidebarClear` fills the marker row with `$11` (`SRC/GAME.PAS:117-122`);
    // `P`/`C` clear only their own spans with `$1F` before `EditorUpdateSidebar`
    // draws the markers (`SRC/EDITOR.PAS:718-732`, `158-170`).
    if editor.marker_pattern_cleared {
        for column in 2..=8 {
            put_char(&mut cells, 21, column, ' ', 0x1F, options, blink_on);
        }
    }
    if editor.marker_color_cleared {
        for column in 9..=16 {
            put_char(&mut cells, 21, column, ' ', 0x1F, options, blink_on);
        }
    }
    put_char(
        &mut cells,
        21,
        editor.pattern as usize + 1,
        cp437_char(31),
        0x1F,
        options,
        blink_on,
    );
    put_char(
        &mut cells,
        21,
        editor.color as usize + 1,
        cp437_char(31),
        0x1F,
        options,
        blink_on,
    );

    // `C` clears the color-name span with `$1E` before
    // `EditorUpdateSidebar` writes the new name (`SRC/EDITOR.PAS:725-732`,
    // `158-170`).
    if editor.marker_color_cleared {
        for column in 12..=18 {
            put_char(&mut cells, 19, column, ' ', 0x1E, options, blink_on);
        }
    }
    let color_name = match editor.color & 0x0F {
        9 => "Blue",
        10 => "Green",
        11 => "Cyan",
        12 => "Red",
        13 => "Purple",
        14 => "Yellow",
        _ => "White",
    };
    put(&mut cells, 19, 12, color_name, 0x1E, options, blink_on);

    put(&mut cells, 24, 1, " Mode:", 0x1F, options, blink_on);
    match editor.draw_mode {
        super::DrawMode::DrawingOn => {
            put(&mut cells, 24, 8, "Drawing on ", 0x9E, options, blink_on)
        }
        super::DrawMode::TextEntry => {
            put(&mut cells, 24, 8, "Text entry ", 0x9E, options, blink_on)
        }
        super::DrawMode::DrawingOff => {
            put(&mut cells, 24, 8, "Drawing off", 0x1E, options, blink_on)
        }
    }

    cells
}

pub fn sidebar_rows(editor: &Editor) -> Vec<String> {
    sidebar_cells(editor, RenderOptions::default(), true)
        .into_iter()
        .map(|row| row.into_iter().map(|(character, _)| character).collect())
        .collect()
}

pub fn sidebar_lines(editor: &Editor) -> Vec<Line<'static>> {
    sidebar_lines_with_options(editor, RenderOptions::default())
}

pub fn sidebar_lines_with_options(editor: &Editor, options: RenderOptions) -> Vec<Line<'static>> {
    sidebar_lines_with_options_and_blink(editor, options, true)
}

pub fn sidebar_lines_with_options_and_blink(
    editor: &Editor,
    options: RenderOptions,
    blink_on: bool,
) -> Vec<Line<'static>> {
    sidebar_cells(editor, options, blink_on)
        .into_iter()
        .map(|row| {
            Line::from(
                row.into_iter()
                    .map(|(character, style)| Span::styled(character.to_string(), style))
                    .collect::<Vec<_>>(),
            )
        })
        .collect()
}

pub fn help_lines() -> Vec<String> {
    vec![
        "World editor help".to_string(),
        "".to_string(),
        "Arrows/Keypad 8 4 6 2   Move cursor".to_string(),
        "Space/Shift   Plot or clear tile".to_string(),
        "Tab           Toggle draw mode".to_string(),
        "F4            Enter text mode".to_string(),
        "P             Cycle pattern".to_string(),
        "C             Cycle color".to_string(),
        "Enter         Edit stat / copy tile".to_string(),
        "F1/F2/F3      Item / creature / terrain".to_string(),
        "X             Flood fill".to_string(),
        "B             Switch boards".to_string(),
        "I             Board information".to_string(),
        "L             Load world".to_string(),
        "S             Save world".to_string(),
        "N             New world".to_string(),
        "Z             Clear board".to_string(),
        "T             Transfer board (.BRD)".to_string(),
        "!             Edit help file (.HLP)".to_string(),
        "?             Debug prompt".to_string(),
        "`             Refresh".to_string(),
        "Q/Esc         Quit".to_string(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::{DrawMode, Editor};
    use crate::tui::render::dos_color;
    use crate::world::Tile;

    fn editor() -> Editor {
        let mut editor = Editor::new_world();
        editor.board_mut().name = crate::world::PascalString::new("Test");
        editor.cursor_blink = 0;
        editor
    }

    // Reference: `GameUpdateSidebar` guards the debug readout with
    // `GameStateElement = E_PLAYER` (`GAME.PAS:1096`, `1142-1145`); the editor
    // sidebar keeps its own row-4 Load/Help layout.
    #[test]
    fn editor_sidebar_does_not_show_the_debug_readout() {
        let editor = editor();
        let rows = sidebar_rows(&editor);
        assert_eq!(rows[4].chars().nth(9), Some(' '));
        assert_eq!(rows[4].chars().skip(1).take(3).collect::<String>(), " L ");
    }

    // Reference: `BoardDrawTile` draws empty tiles with `$0F`, not the
    // sidebar `$11` background (`SRC/GAME.PAS:378-379`).
    #[test]
    fn empty_board_tiles_keep_the_reference_board_background() {
        let editor = editor();
        let style = tile_style(&editor, 10, 10);
        assert_eq!(style.fg, Some(dos_color(15)));
        assert_eq!(style.bg, Some(dos_color(0)));
    }

    // Reference: `ElementLineDraw` counts a neighbor whose element is `E_LINE`
    // or `E_BOARD_EDGE` (`SRC/ELEMENTS.PAS:398-411`). `WorldLoad` fills the
    // out-of-board border with `TileBoardEdge` (`SRC/GAME.PAS:292-297`), and
    // the editor's `BoardDrawTile` uses the same glyph
    // (`SRC/EDITOR.PAS:145-156`). A top-edge line therefore uses a connected
    // glyph rather than the unconnected `#249`.
    #[test]
    fn line_tiles_on_the_board_edge_count_the_out_of_board_neighbor() {
        let mut editor = editor();
        editor.board_mut().tiles[0][9] = Tile {
            element: E_LINE,
            color: 0x0F,
        };
        assert_eq!(tile_glyph(&editor, 10, 1), cp437_char(208));

        editor.board_mut().tiles[24][9] = Tile {
            element: E_LINE,
            color: 0x0F,
        };
        assert_eq!(tile_glyph(&editor, 10, 25), cp437_char(210));
    }

    #[test]
    fn board_renders_tile_glyphs_and_text_colors() {
        let mut editor = editor();
        editor.board_mut().tiles[4][4] = Tile {
            element: 21,
            color: 0x07,
        };
        editor.board_mut().tiles[4][5] = Tile {
            element: 47,
            color: b'Z',
        };
        editor.board_mut().tiles[4][6] = Tile {
            element: 28,
            color: 0x0E,
        };

        assert_eq!(tile_glyph(&editor, 5, 5), '█');
        assert_eq!(tile_glyph(&editor, 6, 5), 'Z');
        assert_eq!(tile_glyph(&editor, 7, 5), cp437_char(176));

        let text_style = tile_style(&editor, 6, 5);
        assert_eq!(text_style.fg, Some(dos_color(15)));
        assert_eq!(text_style.bg, Some(dos_color(1)));

        let invisible_style = tile_style(&editor, 7, 5);
        assert_eq!(invisible_style.fg, Some(dos_color(14)));
    }

    // Reference: the statless dynamic elements read `Board.Stats[-1]` through
    // their draw procs (`SRC/ELEMENTS.PAS:546-553`, `920-930`, `1124-1136`);
    // the editor uses the same `BoardDrawTile` glyphs as play. Pusher 31 is the
    // wiki `Pusher` fallback (DIV-171); bomb 11, duplicator 250, blink wall 206,
    // and transporter 197 are the safe/constant branches.
    #[test]
    fn editor_statless_dynamic_elements_use_reference_or_safe_fallbacks() {
        let mut editor = editor();
        let set = |editor: &mut Editor, element: u8| {
            editor.board_mut().tiles[4][4] = Tile {
                element,
                color: 0x0F,
            };
        };

        set(&mut editor, E_PUSHER);
        assert_eq!(tile_glyph(&editor, 5, 5), cp437_char(31));
        set(&mut editor, E_BOMB);
        assert_eq!(tile_glyph(&editor, 5, 5), cp437_char(11));
        set(&mut editor, E_DUPLICATOR);
        assert_eq!(tile_glyph(&editor, 5, 5), cp437_char(250));
        set(&mut editor, E_BLINK_WALL);
        assert_eq!(tile_glyph(&editor, 5, 5), cp437_char(206));
        set(&mut editor, E_TRANSPORTER);
        assert_eq!(tile_glyph(&editor, 5, 5), cp437_char(197));
    }

    // Reference: `BoardDrawTile` draws every element ID `>= E_TEXT_MIN` as text
    // (`SRC/GAME.PAS:383-392`). IDs above 53 use the same derived background
    // with byte truncation; the wiki `Text` page documents 54..=61 and 69.
    #[test]
    fn text_ids_above_53_use_the_reference_text_drawing() {
        let mut editor = editor();
        let options = RenderOptions::default();

        editor.board_mut().tiles[4][5] = Tile {
            element: 54,
            color: b'Z',
        };
        assert_eq!(tile_glyph(&editor, 6, 5), 'Z');
        assert_eq!(
            tile_style_with_options(&editor, 6, 5, options),
            dos_style(options, 0x8F)
        );

        editor.board_mut().tiles[4][5] = Tile {
            element: 69,
            color: b'Q',
        };
        assert_eq!(tile_glyph(&editor, 6, 5), 'Q');
        assert_eq!(
            tile_style_with_options(&editor, 6, 5, options),
            dos_style(options, 0x7F)
        );

        editor.board_mut().tiles[4][5] = Tile {
            element: 246,
            color: 246,
        };
        assert_eq!(tile_glyph(&editor, 6, 5), cp437_char(246));
        assert_eq!(
            tile_style_with_options(&editor, 6, 5, options),
            dos_style(options, 0x8F)
        );
    }

    // Reference: SRC/EDITOR.PAS:650-660 cursor blinks with a mod-3 cadence.
    #[test]
    fn cursor_blinks_and_overlays_the_board() {
        let mut editor = editor();
        editor.cursor_x = 5;
        editor.cursor_y = 5;
        editor.board_mut().tiles[4][4] = Tile {
            element: 21,
            color: 0x07,
        };
        assert!(!cursor_visible(0));
        assert!(cursor_visible(1));
        assert!(cursor_visible(2));

        let lines = board_lines(&editor);
        assert_eq!(lines[4].spans[4].content.as_ref(), "█");

        editor.cursor_blink = 1;
        let lines = board_lines(&editor);
        assert_eq!(
            lines[4].spans[4].content.as_ref(),
            cp437_char(197).to_string()
        );
    }

    // Reference: SRC/EDITOR.PAS:181-184 centers the board title or Untitled.
    #[test]
    fn board_title_is_centered_on_the_first_row() {
        let editor = editor();
        let lines = board_lines(&editor);
        let row: String = lines[0]
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(row.chars().skip(27).take(6).collect::<String>(), " Test ");

        let mut editor = editor;
        editor.board_mut().name = crate::world::PascalString::new("");
        let lines = board_lines(&editor);
        let row: String = lines[0]
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(
            row.chars().skip(26).take(10).collect::<String>(),
            " Untitled "
        );
    }

    // Reference: only the full refresh `EditorDrawRefresh`
    // writes the board title (`SRC/EDITOR.PAS:172-185`). Drawing a tile runs
    // `EditorDrawTileAndNeighborsAt`, which redraws just that tile and its
    // neighbors (`SRC/EDITOR.PAS:145-156`, `187-198`) without restoring the
    // title, so a tile placed under the title stays visible until the next
    // refresh.
    #[test]
    fn placing_a_tile_under_the_title_overwrites_it_until_a_refresh() {
        let mut editor = editor();
        let first_row = |editor: &Editor| -> Vec<char> {
            board_lines(editor)[0]
                .spans
                .iter()
                .flat_map(|span| span.content.chars())
                .collect()
        };

        let before = first_row(&editor);
        let column = before
            .iter()
            .position(char::is_ascii_alphabetic)
            .expect("the title is drawn on the first row");
        let title_character = before[column];

        // Board tile `(x, 1)` draws at screen column `x - 1`
        // (`SRC/GAME.PAS:366`).
        let x = column as i16 + 1;
        editor.board_mut().tiles[0][(x - 1) as usize] = Tile {
            element: crate::engine::E_SOLID,
            color: 0x0F,
        };

        let after = first_row(&editor);
        assert_ne!(
            after[column], title_character,
            "the tile redraw should overwrite the title until a full refresh"
        );
    }

    // Reference: `SidebarClear`/`SidebarClearLine` fill blanks and the border
    // with `$11` (`SRC/EDITOR.PAS:89-143`, `SRC/GAME.PAS:112-115`); the
    // per-segment attributes match `EditorDrawSidebar`.
    #[test]
    fn editor_sidebar_uses_the_reference_palette() {
        let editor = editor();
        let options = RenderOptions::default();
        let lines = sidebar_lines_with_options(&editor, options);
        let style = |row: usize, column: usize| lines[row].spans[column].style;

        assert_eq!(style(0, 0), dos_style(options, 0x11));
        assert_eq!(style(0, 1), dos_style(options, 0x1F));
        assert_eq!(style(1, 2), dos_style(options, 0x70));
        assert_eq!(style(4, 1), dos_style(options, 0x70));
        assert_eq!(style(4, 4), dos_style(options, 0x1F));
        assert_eq!(style(4, 10), dos_style(options, 0x70));
        assert_eq!(style(4, 13), dos_style(options, 0x1E));
        assert_eq!(style(5, 1), dos_style(options, 0x30));
        assert_eq!(style(5, 4), dos_style(options, 0x1F));
        assert_eq!(style(5, 10), dos_style(options, 0x30));
        assert_eq!(style(10, 1), dos_style(options, 0x70));
        assert_eq!(style(11, 1), dos_style(options, 0x30));
        assert_eq!(style(15, 1), dos_style(options, 0x70));
        assert_eq!(style(16, 1), dos_style(options, 0x30));
        assert_eq!(style(18, 1), dos_style(options, 0x70));
        assert_eq!(style(19, 1), dos_style(options, 0x30));
        assert_eq!(style(24, 1), dos_style(options, 0x1F));
    }

    // ADR 0031: the editor follows the session monochrome mode through
    // `dos_style`; `$11` becomes light gray on black.
    #[test]
    fn editor_sidebar_renders_in_monochrome() {
        let editor = editor();
        let options = RenderOptions::portable(crate::tui::render::VideoMode::Monochrome);
        let lines = sidebar_lines_with_options(&editor, options);
        let border = lines[0].spans[0].style;
        assert_eq!(border.fg, Some(ratatui::style::Color::Rgb(170, 170, 170)));
        assert_eq!(border.bg, Some(ratatui::style::Color::Rgb(0, 0, 0)));

        // `$1F` is bright foreground with a background -> white on light gray.
        let label = lines[0].spans[1].style;
        assert_eq!(label.fg, Some(ratatui::style::Color::Rgb(255, 255, 255)));
        assert_eq!(label.bg, Some(ratatui::style::Color::Rgb(170, 170, 170)));
    }

    // ADR 0031: board tiles use the same monochrome mapping as the TUI.
    #[test]
    fn editor_board_renders_in_monochrome() {
        let mut editor = editor();
        editor.board_mut().tiles[4][4] = Tile {
            element: 21,
            color: 0x07,
        };
        let options = RenderOptions::portable(crate::tui::render::VideoMode::Monochrome);
        let style = tile_style_with_options(&editor, 5, 5, options);
        assert_eq!(style.fg, Some(ratatui::style::Color::Rgb(170, 170, 170)));
        assert_eq!(style.bg, Some(ratatui::style::Color::Rgb(0, 0, 0)));
    }

    // Reference: `BoardDrawTile` uses `background * 16` for monochrome text
    // tiles (`SRC/GAME.PAS:387-392`); `$10` maps to black on light gray.
    #[test]
    fn editor_monochrome_text_tiles_use_the_reference_attribute() {
        let mut editor = editor();
        editor.board_mut().tiles[4][4] = Tile {
            element: crate::engine::E_TEXT_MIN,
            color: 0x0F,
        };
        let options = RenderOptions::portable(crate::tui::render::VideoMode::Monochrome);
        let style = tile_style_with_options(&editor, 5, 5, options);
        assert_eq!(style.fg, Some(ratatui::style::Color::Rgb(0, 0, 0)));
        assert_eq!(style.bg, Some(ratatui::style::Color::Rgb(170, 170, 170)));
    }

    #[test]
    fn sidebar_matches_the_reference_layout() {
        let editor = editor();
        let rows = sidebar_rows(&editor);
        assert_eq!(rows.len(), BOARD_HEIGHT);
        assert!(rows.iter().all(|row| row.chars().count() == SIDEBAR_WIDTH));
        assert_eq!(rows[0].chars().next(), Some('│'));
        assert!(rows[0].contains("- - - -"));
        assert!(rows[1].contains("ZZT Editor"));
        assert!(rows[4].contains("Load"));
        assert!(rows[4].contains("Help"));
        assert!(rows[5].contains("Save"));
        assert!(rows[5].contains("Quit"));
        assert!(rows[7].contains("Switch boards"));
        assert!(rows[8].contains("Board Info"));
        assert!(rows[10].contains("Item"));
        assert!(rows[11].contains("Creature"));
        assert!(rows[12].contains("Terrain"));
        assert!(rows[13].contains("Enter text"));
        assert!(rows[15].contains("Plot"));
        assert!(rows[16].contains("Draw mode"));
        assert!(rows[18].contains("Pattern"));
        assert!(rows[19].contains("Color:"));
        assert!(rows[24].contains("Mode:"));
    }

    // Reference: SRC/EDITOR.PAS:128-140 patterns and colors are row 22, with
    // markers on row 21.
    #[test]
    fn pattern_and_color_strips_show_selected_markers() {
        let mut editor = editor();
        editor.pattern = 1;
        editor.color = 0x0E;
        let rows = sidebar_rows(&editor);

        assert_eq!(rows[22].chars().nth(2), Some('█'));
        assert_eq!(rows[22].chars().nth(3), Some('▓'));
        assert_eq!(rows[22].chars().nth(4), Some('▒'));
        assert_eq!(rows[22].chars().nth(10), Some('█'));
        assert_eq!(rows[21].chars().nth(2), Some(cp437_char(31)));
        assert_eq!(rows[21].chars().nth(15), Some(cp437_char(31)));

        // `SidebarClear` leaves the marker row `$11`; only the two marker cells
        // are `$1F` (`SRC/GAME.PAS:117-122`, `SRC/EDITOR.PAS:158-170`).
        let options = RenderOptions::default();
        let lines = sidebar_lines_with_options(&editor, options);
        assert_eq!(lines[21].spans[2].style, dos_style(options, 0x1F));
        assert_eq!(lines[21].spans[15].style, dos_style(options, 0x1F));
        assert_eq!(lines[21].spans[8].style, dos_style(options, 0x11));
        assert!(rows[19].contains("Yellow"));

        // `P`/`C` clear their spans with `$1F` before the markers are redrawn
        // (`SRC/EDITOR.PAS:718-732`).
        editor.cycle_pattern();
        editor.cycle_color();
        let lines = sidebar_lines_with_options(&editor, options);
        assert_eq!(lines[21].spans[3].style, dos_style(options, 0x1F));
        assert_eq!(lines[21].spans[8].style, dos_style(options, 0x1F));
        assert_eq!(lines[21].spans[16].style, dos_style(options, 0x1F));
        assert_eq!(lines[19].spans[17].style, dos_style(options, 0x1E));
    }

    #[test]
    fn mode_line_reports_the_draw_mode() {
        let mut editor = editor();
        editor.draw_mode = DrawMode::DrawingOff;
        assert!(sidebar_rows(&editor)[24].contains("Drawing off"));
        editor.draw_mode = DrawMode::DrawingOn;
        assert!(sidebar_rows(&editor)[24].contains("Drawing on"));
        editor.draw_mode = DrawMode::TextEntry;
        assert!(sidebar_rows(&editor)[24].contains("Text entry"));
    }

    #[test]
    fn copied_slot_uses_the_copied_tile_not_the_current_board() {
        let mut editor = editor();
        editor.copied_tile = Tile {
            element: 21,
            color: 0x0E,
        };
        editor.copied_stat = None;
        editor.copied_x = 5;
        editor.copied_y = 5;
        editor.board_mut().tiles[4][4] = Tile {
            element: 0,
            color: 0,
        };
        assert_eq!(sidebar_rows(&editor)[22].chars().nth(7), Some('█'));
    }

    // Reference `EditorDrawSidebar` uses the element's
    // `Character` when it has no draw procedure (`SRC/EDITOR.PAS:136-140`);
    // text elements have `Character = ' '`, so DOS shows a coloured blank.
    #[test]
    fn copied_text_tile_preview_is_blank_in_dos() {
        let mut editor = editor();
        editor.copied_tile = Tile {
            element: crate::engine::E_TEXT_MIN,
            color: b'A',
        };
        editor.copied_stat = None;
        assert_eq!(
            sidebar_rows(&editor)[22].chars().nth(7),
            Some(' '),
            "DOS shows the text element's blank character, not the text byte"
        );
    }

    // Reference: `ElementObjectDraw` reads `Board.Stats[GetStatIdAt(x, y)].P1`
    // (`SRC/ELEMENTS.PAS:949-952`), and `EditorDrawSidebar` calls `DrawProc`
    // at `(copiedX, copiedY)` (`SRC/EDITOR.PAS:136-140`). A statless `E_OBJECT`
    // reads `Board.Stats[-1].P1 = 0`, rendering a blank cell in both the board
    // and the copied-tile preview even if `copied_stat` still holds an old `P1`.
    #[test]
    fn statless_object_and_copied_preview_draw_blank_in_dos() {
        let mut editor = editor();
        editor.board_mut().stats.truncate(1);
        editor.board_mut().tiles[4][4] = Tile {
            element: crate::engine::E_OBJECT,
            color: 0x0E,
        };
        assert_eq!(tile_glyph(&editor, 5, 5), cp437_char(0));

        let mut stale_stat = editor.board().stats[0].clone();
        stale_stat.p1 = b'Z';
        editor.copied_tile = Tile {
            element: crate::engine::E_OBJECT,
            color: 0x0E,
        };
        editor.copied_stat = Some(stale_stat);
        editor.copied_x = 5;
        editor.copied_y = 5;
        assert_eq!(
            sidebar_rows(&editor)[22].chars().nth(7),
            Some(cp437_char(0))
        );
    }

    // Reference: every `EditorDrawSidebar` runs the copied
    // tile's draw procedure at `(copiedX, copiedY)` (`SRC/EDITOR.PAS:136-140`).
    // `ElementStarDraw` increments the color of the tile at those coordinates
    // and wraps above 15 to 9 (`SRC/ELEMENTS.PAS:669-675`), so a Solid `$1F`
    // there becomes `$09` after a sidebar draw and is saved that way.
    #[test]
    fn sidebar_draw_runs_the_copied_tiles_draw_procedure_at_its_position() {
        let mut editor = editor();
        editor.set_and_copy_tile(5, 5, crate::engine::E_STAR, 0x0E);
        editor.board_mut().tiles[4][4] = Tile {
            element: crate::engine::E_SOLID,
            color: 0x1F,
        };

        editor.draw_sidebar();
        let _ = sidebar_rows(&editor);

        assert_eq!(
            editor.board().tiles[4][4].color,
            0x09,
            "DOS's star draw proc wraps the Solid $1F at (5,5) to $09"
        );
    }

    // Reference: the idle/key cursor redraw runs `BoardDrawTile`/writes `#197`
    // at the cursor cell (`SRC/EDITOR.PAS:653-660`), so a cursor on row 1
    // erases the title character until the next refresh.
    #[test]
    fn a_row_one_cursor_erases_the_title_cell_in_dos() {
        let mut editor = editor();
        let before = board_lines(&editor)[0]
            .spans
            .iter()
            .flat_map(|span| span.content.chars())
            .collect::<Vec<_>>();
        let column = before
            .iter()
            .position(char::is_ascii_alphabetic)
            .expect("title");
        let title_character = before[column];
        editor.cursor_x = column as i16 + 1;
        editor.cursor_y = 1;
        editor.note_cursor_drawn();
        editor.cursor_x = 30;
        editor.cursor_y = 12;
        let after = board_lines(&editor)[0]
            .spans
            .iter()
            .flat_map(|span| span.content.chars())
            .collect::<Vec<_>>();
        assert_ne!(after[column], title_character);
    }

    #[test]
    fn help_overlay_lists_key_bindings() {
        let lines = help_lines();
        assert!(lines.iter().any(|line| line.contains("Tab")));
        assert!(lines.iter().any(|line| line.contains("Keypad 8 4 6 2")));
        assert!(lines.iter().any(|line| line.contains("F1/F2/F3")));
        assert!(lines.iter().any(|line| line.contains("Q/Esc")));
        assert!(lines.iter().any(|line| line.contains("Transfer board")));
        assert!(lines.iter().any(|line| line.contains("Edit help file")));
        assert!(lines.iter().any(|line| line.contains("Debug prompt")));
    }
}
