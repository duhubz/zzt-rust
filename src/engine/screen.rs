//! Draw-time screen cell appearance shared by the engine draw log and the
//! terminal renderer.
//!
//! `BoardDrawTile` (`SRC/GAME.PAS:366-399`) computes one cell's glyph and DOS
//! attribute from the live board when a reference draw site runs. The engine
//! records that appearance as a screen-coordinate event in
//! [`EngineState::screen_events`], and `tui::render::ScreenBuffer` stores it.
//! Keeping the computation here (engine side, without terminal or `ratatui`
//! types) means an event captures the appearance at draw time instead of
//! recomputing it from later live state (ADR 0061, ADR 0062).

use crate::world::{BOARD_HEIGHT, BOARD_WIDTH, Tile};

use super::{
    E_BLINK_WALL, E_BOARD_EDGE, E_BOMB, E_CONVEYOR_CCW, E_CONVEYOR_CW, E_DUPLICATOR, E_EMPTY,
    E_LINE, E_OBJECT, E_PLAYER, E_PUSHER, E_SPINNING_GUN, E_STAR, E_TEXT_MIN, E_TEXT_WHITE,
    E_TRANSPORTER, EngineState, element_def,
};

/// The DOS 80x25 text screen (`SRC/VIDEO.PAS:354-369`). Board cells occupy
/// columns 0..60, the sidebar columns 60..80, and the message row is row 24.
pub const SCREEN_WIDTH: usize = 80;
pub const SCREEN_HEIGHT: usize = 25;

/// The 20-column play sidebar (`SRC/GAME.PAS:112-115`, `1420-1456`).
pub const SIDEBAR_WIDTH: usize = SCREEN_WIDTH - BOARD_WIDTH;

/// The darkness glyph/attribute `BoardDrawTile` writes for a hidden cell
/// (`SRC/GAME.PAS:396-398`).
const DARKNESS_GLYPH: u8 = 176;
const DARKNESS_COLOR: u8 = 0x07;

const STAR_ANIM: [u8; 4] = [179, 47, 196, 92];
const TRANSPORTER_NS: [u8; 8] = *b"^~^-v_v-";
const TRANSPORTER_EW: [u8; 8] = [b'(', b'<', b'(', 179, b')', b'>', b')', 179];
const LINE_CHARS: [u8; 16] = [
    249, 208, 210, 186, 181, 188, 187, 185, 198, 200, 201, 204, 205, 202, 203, 206,
];

/// One board cell's appearance at draw time: the CP437 glyph byte and the DOS
/// color attribute `BoardDrawTile` writes (`SRC/GAME.PAS:366-399`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellAppearance {
    pub glyph: u8,
    pub attribute: u8,
    /// Whether the cell took `BoardDrawTile`'s text branch
    /// (`SRC/GAME.PAS:383-392`). The reference writes `background * 16` in
    /// monochrome and `background * 16 + $F` in color, so the buffer keeps this
    /// flag for the Phase 3 renderer's monochrome mapping; the color attribute
    /// alone cannot distinguish a text cell from a non-text cell with the same
    /// byte.
    pub text: bool,
    /// Whether the text branch was the `E_TEXT_WHITE` case, which always writes
    /// `$0F` in both video modes (`SRC/GAME.PAS:387-388`). A colored text cell
    /// whose truncated background is a multiple of 16 also stores `$0F` in the
    /// color attribute, so this flag is required to reproduce the reference
    /// monochrome attribute.
    pub text_white: bool,
}

impl CellAppearance {
    /// A blank cell (`BoardDrawTile`'s `E_EMPTY` branch, `SRC/GAME.PAS:377-378`).
    pub const fn blank() -> Self {
        Self {
            glyph: b' ',
            attribute: 0x0F,
            text: false,
            text_white: false,
        }
    }
}

/// One recorded base-screen cell write at 0-based screen coordinates
/// (`SRC/GAME.PAS:366-399`, `SRC/GAME.PAS:1091-1161`). A board draw is mapped
/// from its 1-based board coordinate when it is recorded; sidebar and message
/// writes use the screen coordinate directly (ADR 0062).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenEvent {
    pub x: u8,
    pub y: u8,
    pub appearance: CellAppearance,
}

impl ScreenEvent {
    /// Maps a 1-based board coordinate to its 0-based screen cell.
    pub fn from_board(x: i16, y: i16, appearance: CellAppearance) -> Option<Self> {
        let column = x.checked_sub(1)?;
        let row = y.checked_sub(1)?;
        if !(0..BOARD_WIDTH as i16).contains(&column) || !(0..BOARD_HEIGHT as i16).contains(&row) {
            return None;
        }
        Some(Self {
            x: column as u8,
            y: row as u8,
            appearance,
        })
    }

    /// A write inside the 80x25 base screen, or `None` when the coordinate is
    /// outside it. The reference `VideoWriteText` writes only the text screen.
    pub fn cell(x: u8, y: u8, appearance: CellAppearance) -> Option<Self> {
        if usize::from(x) < SCREEN_WIDTH && usize::from(y) < SCREEN_HEIGHT {
            Some(Self { x, y, appearance })
        } else {
            None
        }
    }
}

/// Computes the appearance `BoardDrawTile` writes for `(x, y)` now.
///
/// Returns `None` for a coordinate outside the 60x25 board. The attribute is
/// the reference color-mode attribute; the `text` flag lets the renderer pick
/// the reference monochrome text attribute (`background * 16`) instead of
/// mapping the color attribute through `bw_attribute` (`SRC/GAME.PAS:387-392`).
pub fn board_cell(state: &EngineState, x: i16, y: i16) -> Option<CellAppearance> {
    let tile = state.tile(x, y)?;
    if !state.tile_visible(x, y) {
        // Darkness: `VideoWriteText(..., $07, #176)` (`SRC/GAME.PAS:396-398`).
        return Some(CellAppearance {
            glyph: DARKNESS_GLYPH,
            attribute: DARKNESS_COLOR,
            text: false,
            text_white: false,
        });
    }
    if tile.element == E_EMPTY {
        return Some(CellAppearance::blank());
    }
    if tile.element >= E_TEXT_MIN {
        // Text drawing: the tile byte is the glyph (`SRC/GAME.PAS:383-392`).
        if tile.element == E_TEXT_WHITE {
            return Some(CellAppearance {
                glyph: tile.color,
                attribute: 0x0F,
                text: true,
                text_white: true,
            });
        }
        let background = tile.element - E_TEXT_MIN + 1;
        return Some(CellAppearance {
            glyph: tile.color,
            attribute: (background << 4) | 0x0F,
            text: true,
            text_white: false,
        });
    }
    Some(CellAppearance {
        glyph: glyph_for(state, tile, x, y),
        attribute: tile.color,
        text: false,
        text_white: false,
    })
}

/// The glyph `BoardDrawTile` writes for a non-empty, non-text cell.
fn glyph_for(state: &EngineState, tile: Tile, x: i16, y: i16) -> u8 {
    match tile.element {
        E_PLAYER => state.player_character,
        E_OBJECT => state
            .live_stat_at(x, y)
            .map_or(state.dummy_stat.p1, |stat| stat.p1),
        _ => dynamic_character(state, tile.element, x, y),
    }
}

/// Mirrors the element `DrawProc`s that select a glyph from stat/cycle state
/// (`SRC/ELEMENTS.PAS`; `BoardDrawTile`'s `HasDrawProc` branch,
/// `SRC/GAME.PAS:379-382`).
fn dynamic_character(state: &EngineState, element: u8, x: i16, y: i16) -> u8 {
    let tick = state.tick;
    match element {
        E_CONVEYOR_CW => {
            let cycle = element_def(element).cycle.max(1);
            match (tick / cycle).rem_euclid(4) {
                0 => 179,
                1 => 47,
                2 => 196,
                _ => 92,
            }
        }
        E_CONVEYOR_CCW => {
            let cycle = element_def(element).cycle.max(1);
            match (tick / cycle).rem_euclid(4) {
                3 => 179,
                2 => 47,
                1 => 196,
                _ => 92,
            }
        }
        E_TRANSPORTER => {
            let Some(stat) = state.live_stat_at(x, y) else {
                return element_def(element).character;
            };
            let cycle = stat.cycle.max(1);
            let offset = ((tick / cycle).rem_euclid(4)) as usize;
            if stat.step_x == 0 {
                let index = (stat.step_y * 2 + 2 + offset as i16).rem_euclid(8) as usize;
                TRANSPORTER_NS[index]
            } else {
                let index = (stat.step_x * 2 + 2 + offset as i16).rem_euclid(8) as usize;
                TRANSPORTER_EW[index]
            }
        }
        E_STAR => STAR_ANIM[(tick.rem_euclid(4)) as usize],
        E_BOMB => {
            // `ElementBombDraw` reads `Board.Stats[GetStatIdAt(x, y)].P1`; a
            // statless bomb reads `Board.Stats[-1].P1` (`SRC/ELEMENTS.PAS:546-553`).
            let p1 = state
                .live_stat_at(x, y)
                .map_or(state.dummy_stat.p1, |stat| stat.p1);
            if p1 <= 1 { 11 } else { 48u8.wrapping_add(p1) }
        }
        E_DUPLICATOR => {
            // `ElementDuplicatorDraw` reads `Board.Stats[-1].P1` when statless
            // (`SRC/ELEMENTS.PAS:920-930`).
            let p1 = state
                .live_stat_at(x, y)
                .map_or(state.dummy_stat.p1, |stat| stat.p1);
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
            // `ElementPusherDraw` reads `Board.Stats[GetStatIdAt(x, y)]`
            // (`SRC/ELEMENTS.PAS:1124-1136`). The statless `Board.Stats[-1]`
            // record has `StepX = StepY = 256`, which falls through to char 31.
            let (step_x, step_y) = match state.live_stat_at(x, y) {
                Some(stat) => (stat.step_x, stat.step_y),
                None => (state.dummy_stat.step_x, state.dummy_stat.step_y),
            };
            if step_x == 1 {
                16
            } else if step_x == -1 {
                17
            } else if step_y == -1 {
                30
            } else {
                31
            }
        }
        E_SPINNING_GUN => match tick.rem_euclid(8) {
            0 | 1 => 24,
            2 | 3 => 26,
            4 | 5 => 25,
            _ => 27,
        },
        E_BLINK_WALL => 206,
        E_LINE => {
            // `ElementLineDraw` reads `Board.Tiles` in the reference's
            // `NeighborDeltaX`/`NeighborDeltaY` order (`SRC/GAME.PAS:97-98`);
            // `WorldLoad` fills the out-of-board border with `TileBoardEdge`
            // (`SRC/GAME.PAS:292-297`), so an off-board neighbor counts as
            // `E_BOARD_EDGE` (`SRC/ELEMENTS.PAS:398-411`, `SRC/GAME.PAS:107`).
            let neighbors = [(0, -1), (0, 1), (-1, 0), (1, 0)];
            let mut value = 1u16;
            let mut shift = 1u16;
            for (dx, dy) in neighbors {
                let neighbor = state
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

/// The play sidebar as `GameDrawSidebar` (`SRC/GAME.PAS:1420-1456`) followed by
/// `GameUpdateSidebar` (`1091-1147`) would leave it. The 20 columns are
/// screen columns 60..80; rows are screen rows 0..25. Values come from live
/// state at the call site, so a snapshot records the reference's draw-time
/// appearance (ADR 0062).
pub fn play_sidebar_cells(state: &EngineState) -> Vec<Vec<CellAppearance>> {
    play_sidebar_cells_with_sound(state, state.sound_enabled)
}

/// The play sidebar with an explicit `SoundEnabled` value (`SRC/GAME.PAS:1137-1140`).
/// The live renderer passes its `GameFlow` flag; `record_sidebar` uses the
/// engine's mirrored process-global.
pub fn play_sidebar_cells_with_sound(
    state: &EngineState,
    sound_enabled: bool,
) -> Vec<Vec<CellAppearance>> {
    let mut rows = vec![
        vec![
            CellAppearance {
                glyph: b' ',
                attribute: 0x11,
                text: false,
                text_white: false,
            };
            SIDEBAR_WIDTH
        ];
        SCREEN_HEIGHT
    ];
    for row in &mut rows {
        // `SidebarClearLine` writes the `$11` border at column 60
        // (`SRC/GAME.PAS:112-115`).
        row[0] = sidebar_cell(179, 0x11);
    }

    // `GameDrawSidebar` static rows (`SRC/GAME.PAS:1422-1455`).
    put_bytes(&mut rows, 0, 1, b"    - - - - -      ", 0x1F);
    put_bytes(&mut rows, 1, 2, b"      ZZT      ", 0x70);
    put_bytes(&mut rows, 2, 1, b"    - - - - -      ", 0x1F);

    if state.debug_enabled {
        // `GameUpdateSidebar` writes `m<MemAvail> ` at `(69, 4)`
        // (`SRC/GAME.PAS:1142-1144`); the port substitutes free stat slots.
        put_bytes(
            &mut rows,
            4,
            9,
            format!("m{} ", state.free_stat_slots()).as_bytes(),
            0x1E,
        );
    }

    if state.board.info.time_limit_sec > 0 {
        put_bytes(&mut rows, 6, 4, b"   Time:", 0x1E);
        let remaining =
            i32::from(state.board.info.time_limit_sec) - i32::from(state.info.board_time_sec);
        put_bytes(&mut rows, 6, 12, format!("{remaining} ").as_bytes(), 0x1E);
    }

    // `GameDrawSidebar` draws `ElementDefs[E_PLAYER].Character` (`SRC/GAME.PAS:1436`,
    // DIV-105), so an energized flip to `#1` (`☺`) appears on the Health icon.
    put_byte(&mut rows, 7, 2, state.player_character, 0x1F);
    put_bytes(&mut rows, 7, 4, b" Health:", 0x1E);
    put_bytes(
        &mut rows,
        7,
        12,
        format!("{} ", state.info.health.max(0)).as_bytes(),
        0x1E,
    );

    put_byte(&mut rows, 8, 2, 132, 0x1B);
    put_bytes(&mut rows, 8, 4, b"   Ammo:", 0x1E);
    put_bytes(
        &mut rows,
        8,
        12,
        format!("{}  ", state.info.ammo).as_bytes(),
        0x1E,
    );

    put_byte(&mut rows, 9, 2, 157, 0x16);
    put_bytes(&mut rows, 9, 4, b"Torches:", 0x1E);
    put_bytes(
        &mut rows,
        9,
        12,
        format!("{} ", state.info.torches).as_bytes(),
        0x1E,
    );
    put_torch_bar(&mut rows, 9, state.info.torch_ticks);

    put_byte(&mut rows, 10, 2, 4, 0x1B);
    put_bytes(&mut rows, 10, 4, b"   Gems:", 0x1E);
    put_bytes(
        &mut rows,
        10,
        12,
        format!("{} ", state.info.gems).as_bytes(),
        0x1E,
    );

    put_bytes(&mut rows, 11, 4, b"  Score:", 0x1E);
    put_bytes(
        &mut rows,
        11,
        12,
        format!("{} ", state.info.score).as_bytes(),
        0x1E,
    );

    put_byte(&mut rows, 12, 2, 12, 0x1F);
    put_bytes(&mut rows, 12, 4, b"   Keys:", 0x1E);
    // `GameUpdateSidebar` writes a `$1F` space in every unheld key slot
    // (`SRC/GAME.PAS:1130-1134`).
    for column in 12..=18 {
        put_byte(&mut rows, 12, column, b' ', 0x1F);
    }
    for (index, has_key) in state.info.keys.iter().enumerate() {
        if *has_key {
            put_byte(&mut rows, 12, 12 + index, 12, 0x18 + (index as u8) + 1);
        }
    }

    put_bytes(&mut rows, 14, 2, b" T ", 0x70);
    put_bytes(&mut rows, 14, 5, b" Torch", 0x1F);
    put_bytes(&mut rows, 15, 2, b" B ", 0x30);
    put_bytes(
        &mut rows,
        15,
        5,
        if sound_enabled {
            b" Be quiet"
        } else {
            b" Be noisy"
        },
        0x1F,
    );
    put_bytes(&mut rows, 16, 2, b" H ", 0x70);
    put_bytes(&mut rows, 16, 5, b" Help", 0x1F);

    // `VideoWriteText(67, 18, $30, ' '#24#25#26#27' ')` and
    // `VideoWriteText(61, 19, $70, ' Shift '#24#25#26#27' ')`
    // (`SRC/GAME.PAS:1446-1449`).
    put_bytes(&mut rows, 18, 7, &[b' ', 24, 25, 26, 27, b' '], 0x30);
    put_bytes(&mut rows, 18, 12, b" Move", 0x1F);
    put_bytes(&mut rows, 19, 1, b" Shift ", 0x70);
    put_bytes(&mut rows, 19, 7, &[b' ', 24, 25, 26, 27, b' '], 0x70);
    put_bytes(&mut rows, 19, 12, b" Shoot", 0x1F);

    put_bytes(&mut rows, 21, 2, b" S ", 0x70);
    put_bytes(&mut rows, 21, 5, b" Save game", 0x1F);
    put_bytes(&mut rows, 22, 2, b" P ", 0x30);
    put_bytes(&mut rows, 22, 5, b" Pause", 0x1F);
    put_bytes(&mut rows, 23, 2, b" Q ", 0x70);
    put_bytes(&mut rows, 23, 5, b" Quit", 0x1F);

    rows
}

fn sidebar_cell(glyph: u8, attribute: u8) -> CellAppearance {
    CellAppearance {
        glyph,
        attribute,
        text: false,
        text_white: false,
    }
}

/// The cells `GameUpdateSidebar` writes (`SRC/GAME.PAS:1091-1147`) as
/// `(sidebar_column, row, appearance)` tuples.
///
/// Unlike [`play_sidebar_cells`], this does not rewrite the `GameDrawSidebar`
/// static rows or labels: cells the reference leaves alone keep their previous
/// appearance. That is what leaves a shorter health/ammo/score value's trailing
/// cell at its old `$1E` attribute, the stale-cell behavior the full-screen
/// buffer reproduces (ADR 0062).
pub fn game_update_sidebar_cells(
    state: &EngineState,
    sound_enabled: bool,
) -> Vec<(usize, usize, CellAppearance)> {
    let mut cells = Vec::new();

    if state.board.info.time_limit_sec > 0 {
        push_run(&mut cells, 6, 4, b"   Time:", 0x1E);
        let remaining =
            i32::from(state.board.info.time_limit_sec) - i32::from(state.info.board_time_sec);
        push_run(&mut cells, 6, 12, format!("{remaining} ").as_bytes(), 0x1E);
    } else {
        // `SidebarClearLine(6)` rewrites the whole row (`SRC/GAME.PAS:1102`).
        push_run(&mut cells, 6, 0, &[179], 0x11);
        push_run(&mut cells, 6, 1, &[b' '; SIDEBAR_WIDTH - 1], 0x11);
    }

    // The labels/icons are `GameDrawSidebar` writes; `GameUpdateSidebar` writes
    // only the values and the gauge (`SRC/GAME.PAS:1105-1128`).
    push_run(
        &mut cells,
        7,
        12,
        format!("{} ", state.info.health.max(0)).as_bytes(),
        0x1E,
    );
    push_run(
        &mut cells,
        8,
        12,
        format!("{}  ", state.info.ammo).as_bytes(),
        0x1E,
    );
    push_run(
        &mut cells,
        9,
        12,
        format!("{} ", state.info.torches).as_bytes(),
        0x1E,
    );
    push_torch_bar_cells(&mut cells, 9, state.info.torch_ticks);
    push_run(
        &mut cells,
        10,
        12,
        format!("{} ", state.info.gems).as_bytes(),
        0x1E,
    );
    push_run(
        &mut cells,
        11,
        12,
        format!("{} ", state.info.score).as_bytes(),
        0x1E,
    );

    // `VideoWriteText(71 + i, 12, $18 + i, ...)` for `i = 1..7`
    // (`SRC/GAME.PAS:1130-1134`).
    for (index, has_key) in state.info.keys.iter().enumerate() {
        let column = 12 + index;
        if *has_key {
            push_run(&mut cells, 12, column, &[12], 0x18 + (index as u8) + 1);
        } else {
            push_run(&mut cells, 12, column, b" ", 0x1F);
        }
    }

    push_run(
        &mut cells,
        15,
        5,
        if sound_enabled {
            b" Be quiet"
        } else {
            b" Be noisy"
        },
        0x1F,
    );

    if state.debug_enabled {
        // `m<MemAvail> ` at `(69, 4)`; the port substitutes free stat slots.
        push_run(
            &mut cells,
            4,
            9,
            format!("m{} ", state.free_stat_slots()).as_bytes(),
            0x1E,
        );
    }

    cells
}

fn push_run(
    cells: &mut Vec<(usize, usize, CellAppearance)>,
    row: usize,
    column: usize,
    text: &[u8],
    attribute: u8,
) {
    for (offset, glyph) in text.iter().enumerate() {
        let column = column + offset;
        if column < SIDEBAR_WIDTH {
            cells.push((column, row, sidebar_cell(*glyph, attribute)));
        }
    }
}

fn push_torch_bar_cells(
    cells: &mut Vec<(usize, usize, CellAppearance)>,
    row: usize,
    torch_ticks: i16,
) {
    let filled = (i32::from(torch_ticks.max(0)) * 5) / i32::from(super::TORCH_DURATION);
    for index in 0..4 {
        let phase = index as i32 + 2;
        let glyph = if torch_ticks == 0 {
            b' '
        } else if phase <= filled {
            177
        } else {
            176
        };
        push_run(cells, row, 15 + index, &[glyph], 0x16);
    }
}

/// Writes raw CP437 bytes into a sidebar row (`VideoWriteText`,
/// `SRC/VIDEO.PAS:354-369`). Control bytes are stored verbatim; the renderer
/// decodes them with `cp437_char`.
fn put_bytes(
    rows: &mut [Vec<CellAppearance>],
    row: usize,
    column: usize,
    text: &[u8],
    attribute: u8,
) {
    for (offset, glyph) in text.iter().enumerate() {
        let column = column + offset;
        if column < SIDEBAR_WIDTH {
            rows[row][column] = sidebar_cell(*glyph, attribute);
        }
    }
}

fn put_byte(rows: &mut [Vec<CellAppearance>], row: usize, column: usize, glyph: u8, attribute: u8) {
    if column < SIDEBAR_WIDTH {
        rows[row][column] = sidebar_cell(glyph, attribute);
    }
}

/// The torch gauge (`SRC/GAME.PAS:1119-1128`): four cells at columns 15-18
/// (`VideoWriteText(73 + i, 9, ...)` for `i = 2..5`).
fn put_torch_bar(rows: &mut [Vec<CellAppearance>], row: usize, torch_ticks: i16) {
    let filled = (i32::from(torch_ticks.max(0)) * 5) / i32::from(super::TORCH_DURATION);
    for index in 0..4 {
        let phase = index as i32 + 2;
        let glyph = if torch_ticks == 0 {
            b' '
        } else if phase <= filled {
            177
        } else {
            176
        };
        put_byte(rows, row, 15 + index, glyph, 0x16);
    }
}
