//! Rendering helpers for the 60x25 board and 20-column status sidebar.
//!
//! Glyph and color selection follows `BoardDrawTile` and `GameUpdateSidebar` in
//! `reference/reconstruction-of-zzt/SRC/GAME.PAS`.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use crate::engine::{
    CellAppearance, E_PLAYER, E_TEXT_MIN, E_TEXT_WHITE, Engine, ScreenEvent, board_cell,
    element_def, play_sidebar_cells_with_sound,
};

use super::cp437::{cp437_char, encode_cp437};
use super::game_flow::{GameFlow, Mode};
use super::menu::{MenuMode, TitleMenu};
use super::save_game::SAVE_EXTENSION;

pub const BOARD_WIDTH: usize = 60;
pub const BOARD_HEIGHT: usize = 25;
pub const SIDEBAR_WIDTH: usize = 20;
pub const SCREEN_WIDTH: usize = crate::engine::SCREEN_WIDTH;
pub const SCREEN_HEIGHT: usize = crate::engine::SCREEN_HEIGHT;

/// The terminal video mode selected by the `Game Configuration` screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VideoMode {
    /// The DOS/CGA color palette.
    #[default]
    Color,
    /// The reference `VideoWriteTextBW80` attribute mapping over DOS
    /// grayscale (`SRC/VIDEO.PAS:174-186`).
    Monochrome,
}

/// The exact IBM CGA 16-color RGB table (`DIV-038`, ADR 0058).
///
/// CGA text mode drives these levels directly; there is no reference source
/// table because the hardware generates them. Index order is the DOS color
/// number `0..=15` (`0` black through `15` white, with `6` brown and `8` dark
/// gray). `$11` is index `1` for both foreground and background, so it renders
/// dark blue on dark blue (`SRC/GAME.PAS:112-115`).
pub const CGA_PALETTE: [(u8, u8, u8); 16] = [
    (0, 0, 0),
    (0, 0, 170),
    (0, 170, 0),
    (0, 170, 170),
    (170, 0, 0),
    (170, 0, 170),
    (170, 85, 0),
    (170, 170, 170),
    (85, 85, 85),
    (85, 85, 255),
    (85, 255, 85),
    (85, 255, 255),
    (255, 85, 85),
    (255, 85, 255),
    (255, 255, 85),
    (255, 255, 255),
];

/// Maps a DOS/CGA palette index (`0..=15`) to its exact CGA RGB color.
pub fn dos_color(index: u8) -> Color {
    let (red, green, blue) = CGA_PALETTE[(index & 0x0F) as usize];
    Color::Rgb(red, green, blue)
}

/// How the port renders DOS blink-flagged cells (`DIV-102`, ADR 0058).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlinkMode {
    /// Portable fallback: the caller toggles the glyph at ~1.875 Hz and the
    /// blink bit is dropped from the attribute (`ratatui` has no blink).
    #[default]
    GlyphToggle,
    /// Terminal SGR 5 (slow blink): keep the glyph and let the terminal blink
    /// the cell, matching the CGA hardware attribute.
    Sgr,
}

impl BlinkMode {
    /// Best-effort terminal detection. Terminals have no standard blink query,
    /// so only known SGR-5-capable terminals select `Sgr`; everything else keeps
    /// the portable glyph toggle. `ZZT_TERMINAL_BLINK` (`sgr`/`glyph`) forces
    /// either path for terminals the allowlist cannot identify.
    pub fn detect() -> Self {
        Self::from_env(
            std::env::var("TERM").ok().as_deref(),
            std::env::var("TERM_PROGRAM").ok().as_deref(),
            std::env::var("ZZT_TERMINAL_BLINK").ok().as_deref(),
        )
    }

    fn from_env(
        term: Option<&str>,
        term_program: Option<&str>,
        override_value: Option<&str>,
    ) -> Self {
        match override_value.map(str::to_ascii_lowercase).as_deref() {
            Some("sgr" | "1" | "on" | "true") => return Self::Sgr,
            Some("glyph" | "0" | "off" | "false") => return Self::GlyphToggle,
            _ => {}
        }

        let program = term_program.unwrap_or("").to_ascii_lowercase();
        if program.contains("iterm") || program.contains("wezterm") {
            return Self::Sgr;
        }
        // Apple Terminal, VS Code's xterm.js, Hyper, Alacritty, and Windows
        // Terminal ignore SGR 5, even when they report `TERM=xterm-256color`.
        if program.contains("apple_terminal")
            || program.contains("vscode")
            || program.contains("hyper")
            || program.contains("alacritty")
            || program.contains("windows_terminal")
        {
            return Self::GlyphToggle;
        }

        let term = term.unwrap_or("").to_ascii_lowercase();
        if term.contains("kitty")
            || term.contains("wezterm")
            || term.contains("rxvt")
            || term.contains("linux")
            || term.contains("konsole")
        {
            return Self::Sgr;
        }
        // `TERM=xterm*` is too common a default (Alacritty, Windows Terminal,
        // VS Code) to identify a blinking terminal, so it stays on the glyph
        // toggle unless `ZZT_TERMINAL_BLINK=sgr` opts in.
        Self::GlyphToggle
    }
}

/// Rendering options threaded through the TUI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RenderOptions {
    pub video: VideoMode,
    pub blink: BlinkMode,
}

impl RenderOptions {
    /// The portable options for a video mode: glyph-toggle blink fallback.
    pub fn portable(video: VideoMode) -> Self {
        Self {
            video,
            blink: BlinkMode::GlyphToggle,
        }
    }

    /// The session options for a video mode, with terminal blink detection.
    pub fn detected(video: VideoMode) -> Self {
        Self {
            video,
            blink: BlinkMode::detect(),
        }
    }
}

/// Reference `VideoWriteTextBW80` attribute mapping (`SRC/VIDEO.PAS:174-186`):
/// bright foreground without a background becomes white on black; bright
/// foreground with a background becomes white on light gray; dark foreground
/// with a nonzero color becomes light gray on black; black foreground with no
/// color becomes black on light gray.
pub fn bw_attribute(attribute: u8) -> u8 {
    if attribute & 0x08 == 0x08 {
        if attribute & 0xF0 == 0 { 0x0F } else { 0x7F }
    } else if attribute & 0x07 != 0 {
        0x07
    } else {
        0x70
    }
}

/// The DOS grayscale values used by the monochrome adapter: black `0`,
/// light gray `170`, and white `255`.
pub fn monochrome_color(index: u8) -> Color {
    match index & 0x0F {
        7 => Color::Rgb(170, 170, 170),
        15 => Color::Rgb(255, 255, 255),
        _ => Color::Rgb(0, 0, 0),
    }
}

/// Returns whether a cell with DOS `attribute` hides its foreground glyph on
/// the off-phase of `BlinkMode::GlyphToggle` (ADR 0058 amended):
/// only in `VideoMode::Color` + `BlinkMode::GlyphToggle` when bit 7 is set and
/// `!blink_on`. `VideoWriteTextBW80` drops bit 7 (`SRC/VIDEO.PAS:174-186`), so
/// monochrome never blinks.
pub fn blink_hides_cell(options: RenderOptions, attribute: u8, blink_on: bool) -> bool {
    options.video == VideoMode::Color
        && options.blink == BlinkMode::GlyphToggle
        && (attribute & 0x80) != 0
        && !blink_on
}

/// Applies `BlinkMode::GlyphToggle` hiding to `character` when bit 7 of
/// `attribute` is set on the off-phase in color mode; otherwise returns
/// `character`.
pub fn blink_glyph(character: char, options: RenderOptions, attribute: u8, blink_on: bool) -> char {
    if blink_hides_cell(options, attribute, blink_on) {
        ' '
    } else {
        character
    }
}

/// Maps a DOS text attribute to a `ratatui` style in the selected video mode.
pub fn dos_style(options: RenderOptions, attribute: u8) -> Style {
    match options.video {
        VideoMode::Color => {
            let style = Style::default()
                .fg(dos_color(attribute & 0x0F))
                .bg(dos_color((attribute & 0x70) >> 4));
            // `VideoWriteTextCO80` stores the attribute byte verbatim, so bit 7
            // blinks the foreground (`SRC/VIDEO.PAS:56-113`). Terminals that
            // support SGR 5 render the same cell; the glyph fallback drops it.
            if options.blink == BlinkMode::Sgr && attribute & 0x80 != 0 {
                style.add_modifier(Modifier::SLOW_BLINK)
            } else {
                style
            }
        }
        VideoMode::Monochrome => {
            // `VideoWriteTextBW80` rewrites the attribute and drops the blink
            // bit (`SRC/VIDEO.PAS:174-186`), so monochrome never blinks.
            let attribute = bw_attribute(attribute);
            Style::default()
                .fg(monochrome_color(attribute & 0x0F))
                .bg(monochrome_color((attribute & 0xF0) >> 4))
        }
    }
}

pub fn element_character(element: u8) -> u8 {
    element_def(element).character
}

/// `SidebarPromptYesNo`'s blinking underscore (`SRC/GAME.PAS:611-629`).
const QUIT_UNDERSCORE_ATTRIBUTE: u8 = 0x9E;

pub fn tile_glyph(engine: &Engine, x: u16, y: u16) -> char {
    let tx = x as i16 + 1;
    let ty = y as i16 + 1;
    match board_cell(&engine.state, tx, ty) {
        Some(cell) => cp437_char(cell.glyph),
        None => ' ',
    }
}

pub fn tile_style(engine: &Engine, x: u16, y: u16) -> Style {
    tile_style_with_options(engine, x, y, RenderOptions::default())
}

pub fn tile_style_with_options(engine: &Engine, x: u16, y: u16, options: RenderOptions) -> Style {
    let tx = x as i16 + 1;
    let ty = y as i16 + 1;
    let Some(tile) = engine.tile(tx, ty) else {
        return Style::default();
    };
    let Some(cell) = board_cell(&engine.state, tx, ty) else {
        return Style::default();
    };
    if !engine.tile_visible(tx, ty) {
        // Darkness overrides the text branch (`SRC/GAME.PAS:371-398`).
        return dos_style(options, cell.attribute);
    }
    if tile.element >= E_TEXT_MIN && tile.element != E_TEXT_WHITE {
        // `BoardDrawTile` draws every ID `>= E_TEXT_MIN` as text and derives
        // the background from the ID (`SRC/GAME.PAS:383-392`). IDs above 53
        // are outside the element table but still take this branch, including
        // the byte truncation of `((id - 47) + 1) * 16`. The monochrome mode
        // writes `background * 16` while color writes `background * 16 + $F`
        // (`SRC/GAME.PAS:387-392`), so the video-mode choice stays here.
        let background = tile.element - E_TEXT_MIN + 1;
        let attribute = match options.video {
            VideoMode::Monochrome => background << 4,
            VideoMode::Color => (background << 4) | 0x0F,
        };
        return dos_style(options, attribute);
    }
    // `DamageStat` sets stat 0's tile to `$7F` without drawing it
    // (`SRC/GAME.PAS:1175`); the buffer keeps the last drawn `$1F` until a later
    // `BoardDrawTile` touches the cell (DIV-152, ADR 0061). The live helper
    // reports the tile's current appearance, which is what a draw now would
    // write, including a statless `E_PLAYER` dummy or a clone authored with
    // `$7F` (`SRC/GAME.PAS:383-384`).
    dos_style(options, cell.attribute)
}

/// The persistent 80x25 DOS-style base-screen buffer (`ScreenBuffer`, ADR 0062).
///
/// Each cell stores the CP437 glyph and DOS attribute last written by a
/// base-screen write. Board cells occupy columns 0..60, the sidebar columns
/// 60..80, and the message row is row 24. A later state change that records no
/// write does not change the buffer; that is what reproduces the torch residue,
/// the undrawn `$7F` damage flash, and stale sidebar/message cells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenBuffer {
    cells: [[CellAppearance; SCREEN_WIDTH]; SCREEN_HEIGHT],
}

/// The reference text-window saved region: screen rows 3-21 and columns 5-54.
/// `TextWindowDrawOpen` runs `VideoMove(5, iy + 2, 50)` for `iy = 1..19`
/// (`SRC/TXTWIND.PAS:108-127`, save at `114`); `TextWindowDrawClose` restores
/// the same region (`129-145`, restore at `139-142`). The sidebar and message
/// row are outside it (ADR 0062).
const TEXT_WINDOW_SAVE_X: usize = 5;
const TEXT_WINDOW_SAVE_Y: usize = 3;
const TEXT_WINDOW_SAVE_WIDTH: usize = 50;
const TEXT_WINDOW_SAVE_HEIGHT: usize = 19;

/// The board region saved behind a text window (`SRC/TXTWIND.PAS:108-127`,
/// save at `114`). The reference saves only rows 3-21 x columns 5-54; the
/// sidebar and message row are not part of the snapshot (ADR 0062).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardSnapshot {
    cells: [[CellAppearance; TEXT_WINDOW_SAVE_WIDTH]; TEXT_WINDOW_SAVE_HEIGHT],
}

impl Default for ScreenBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl ScreenBuffer {
    pub fn new() -> Self {
        Self {
            cells: [[CellAppearance::blank(); SCREEN_WIDTH]; SCREEN_HEIGHT],
        }
    }

    /// Rebuilds every cell from live state. Board cells come from
    /// `BoardDrawTile` (`SRC/GAME.PAS:366-399`); the sidebar comes from the
    /// live `GameUpdateSidebar` layout (`SRC/GAME.PAS:1091-1147`) and the
    /// message row from the current message timer (`SRC/ELEMENTS.PAS:62-78`).
    /// Used on load, board change, play start, and monitor enter/exit, where
    /// the reference redraws the screen (`SRC/GAME.PAS:401-425`, `1503-1506`).
    pub fn rebuild(engine: &Engine) -> Self {
        Self::rebuild_with_sound(engine, true)
    }

    pub fn rebuild_with_sound(engine: &Engine, sound_enabled: bool) -> Self {
        let mut screen = Self::new();
        screen.rebuild_from_with_sound(engine, sound_enabled);
        screen
    }

    /// Rebuilds only the 60x25 board cells (and message row if active),
    /// leaving the 20-column sidebar intact so intra-play board changes
    /// (`TransitionDrawBoardChange` + `BoardEnter`, `SRC/ELEMENTS.PAS:1250-1253`,
    /// `SRC/GAME.PAS:1318`) preserve stale trailing `$1E` sidebar attributes.
    pub fn rebuild_board_from(&mut self, engine: &Engine) {
        for (y, row) in self.cells.iter_mut().enumerate().take(BOARD_HEIGHT) {
            for (x, cell) in row.iter_mut().enumerate().take(BOARD_WIDTH) {
                *cell = board_cell(&engine.state, x as i16 + 1, y as i16 + 1)
                    .unwrap_or_else(CellAppearance::blank);
            }
        }
        if let Some((message, attribute)) = engine.message_state() {
            let line = format!(" {message} ");
            let start = BOARD_WIDTH.saturating_sub(message.chars().count()) / 2;
            for (offset, glyph) in encode_cp437(&line).into_iter().enumerate() {
                if let Some(cell) = self
                    .cells
                    .get_mut(SCREEN_HEIGHT - 1)
                    .and_then(|row| row.get_mut(start + offset))
                {
                    *cell = CellAppearance {
                        glyph,
                        attribute,
                        text: false,
                        text_white: false,
                    };
                }
            }
        }
    }

    pub fn rebuild_from(&mut self, engine: &Engine) {
        self.rebuild_from_with_sound(engine, true);
    }

    pub fn rebuild_from_with_sound(&mut self, engine: &Engine, sound_enabled: bool) {
        self.cells = std::array::from_fn(|y| {
            std::array::from_fn(|x| {
                if x < BOARD_WIDTH && y < BOARD_HEIGHT {
                    board_cell(&engine.state, x as i16 + 1, y as i16 + 1)
                        .unwrap_or_else(CellAppearance::blank)
                } else {
                    CellAppearance::blank()
                }
            })
        });

        let sidebar = play_sidebar_cells_with_sound(&engine.state, sound_enabled);
        self.apply_sidebar_cells(sidebar);

        if let Some((message, attribute)) = engine.message_state() {
            // `ElementMessageTimerTick` writes `' '+Message+' '` at
            // `(60 - Length(Message)) div 2` (`SRC/ELEMENTS.PAS:67`).
            let line = format!(" {message} ");
            let start = BOARD_WIDTH.saturating_sub(message.chars().count()) / 2;
            for (offset, glyph) in encode_cp437(&line).into_iter().enumerate() {
                if let Some(cell) = self
                    .cells
                    .get_mut(SCREEN_HEIGHT - 1)
                    .and_then(|row| row.get_mut(start + offset))
                {
                    *cell = CellAppearance {
                        glyph,
                        attribute,
                        text: false,
                        text_white: false,
                    };
                }
            }
        }
    }

    /// Rebuilds the base screen for the title/monitor screen: board and
    /// message row from live state, and the monitor sidebar from the menu state
    /// (`SRC/GAME.PAS:1456-1482`, `1503-1506`). Prompts and port-only notices
    /// are overlays and stay out of the buffer (ADR 0062).
    pub fn rebuild_from_monitor_with_sound(
        &mut self,
        engine: &Engine,
        menu: &TitleMenu,
        sound_enabled: bool,
    ) {
        self.rebuild_from_with_sound(engine, sound_enabled);
        self.apply_monitor_sidebar(menu);
    }

    /// Builds a monitor-screen buffer; see
    /// [`ScreenBuffer::rebuild_from_monitor_with_sound`].
    pub fn rebuild_monitor_with_sound(
        engine: &Engine,
        menu: &TitleMenu,
        sound_enabled: bool,
    ) -> Self {
        let mut screen = Self::rebuild_with_sound(engine, sound_enabled);
        screen.apply_monitor_sidebar(menu);
        screen
    }

    /// Rebuilds the pre-`TransitionDrawBoardChange` startup screen shown behind
    /// `JustStarted`'s `About ZZT...` window (`SRC/ZZT.PAS:158, 164`,
    /// `SRC/VIDEO.PAS:348-377`, `SRC/GAME.PAS:1485-1489`).
    ///
    /// `VideoInstall(80, Blue)` + `ClrScr` clears the 60x25 board region to
    /// blue spaces (`$17` in color, mapping to `$07` black in monochrome via
    /// `bw_attribute`), and `GameDrawSidebar`/`GameUpdateSidebar` paint only
    /// the sidebar before `Pick a command:` (`1503-1506`) or the board draw
    /// (`1508-1509`) runs.
    pub fn rebuild_from_startup(&mut self, menu: &TitleMenu) {
        let backdrop = CellAppearance {
            glyph: b' ',
            attribute: 0x17,
            text: false,
            text_white: false,
        };
        for row in &mut self.cells {
            for cell in row.iter_mut().take(BOARD_WIDTH) {
                *cell = backdrop;
            }
        }
        self.apply_sidebar_cells(monitor_startup_sidebar_appearances(menu));
    }

    /// Builds a startup-screen buffer; see [`ScreenBuffer::rebuild_from_startup`].
    pub fn rebuild_startup(menu: &TitleMenu) -> Self {
        let mut screen = Self::new();
        screen.rebuild_from_startup(menu);
        screen
    }

    fn apply_monitor_sidebar(&mut self, menu: &TitleMenu) {
        self.apply_sidebar_cells(monitor_static_sidebar_appearances(menu));
    }

    fn apply_sidebar_cells(&mut self, sidebar: Vec<Vec<CellAppearance>>) {
        for (row, cells) in sidebar.iter().enumerate() {
            for (column, &appearance) in cells.iter().enumerate() {
                if let Some(cell) = self
                    .cells
                    .get_mut(row)
                    .and_then(|row| row.get_mut(BOARD_WIDTH + column))
                {
                    *cell = appearance;
                }
            }
        }
    }

    /// Builds a buffer from the writes the engine has recorded since the last
    /// rebuild, in reference order (ADR 0061, ADR 0062).
    ///
    /// The baseline is `GamePlayLoop`'s `GameDrawSidebar` + `GameUpdateSidebar`
    /// layout (`SRC/GAME.PAS:1420-1456`, `1091-1147`); the recorded
    /// `GameUpdateSidebar` segment writes then overwrite only the cells the
    /// reference rewrites, preserving stale trailing attributes.
    ///
    /// Test-only harness helper: it assumes the log contains a full-board
    /// baseline draw (the play-start transition) and does not model a rebuild
    /// after the tick/board is changed. The trace replay instead keeps its own
    /// persistent buffer and rebuilds at the pinned phase.
    pub fn from_draw_log(engine: &Engine) -> Self {
        let mut screen = Self::new();
        screen.apply_sidebar_cells(play_sidebar_cells_with_sound(
            &engine.state,
            engine.state().sound_enabled,
        ));
        for event in engine.state().screen_events() {
            screen.apply(*event);
        }
        screen
    }

    /// Builds a title/monitor buffer from the engine's recorded draws plus the
    /// static monitor sidebar (`GamePlayLoop`'s `GameDrawSidebar` monitor
    /// branch, `SRC/GAME.PAS:1420-1482`, and the entry `Pick a command:` row,
    /// `1503-1506`). Test-only harness helper for the DOS title/menu
    /// checkpoints (ADR 0062).
    pub fn from_draw_log_monitor(engine: &Engine, menu: &TitleMenu) -> Self {
        let mut screen = Self::from_draw_log(engine);
        screen.apply_monitor_sidebar(menu);
        screen
    }

    /// The stored appearance at 0-based screen coordinates.
    pub fn cell(&self, x: u16, y: u16) -> Option<CellAppearance> {
        self.cells.get(y as usize)?.get(x as usize).copied()
    }

    /// Applies one recorded base-screen write. Out-of-screen coordinates are
    /// ignored (`SRC/GAME.PAS:366`, `SRC/VIDEO.PAS:354-369`).
    pub fn apply(&mut self, event: ScreenEvent) {
        if let Some(cell) = self
            .cells
            .get_mut(usize::from(event.y))
            .and_then(|row| row.get_mut(usize::from(event.x)))
        {
            *cell = event.appearance;
        }
    }

    /// Saves the reference text-window region (`SRC/TXTWIND.PAS:114`).
    pub fn save_board(&self) -> BoardSnapshot {
        BoardSnapshot {
            cells: std::array::from_fn(|y| {
                std::array::from_fn(|x| self.cells[TEXT_WINDOW_SAVE_Y + y][TEXT_WINDOW_SAVE_X + x])
            }),
        }
    }

    /// Restores the saved text-window region (`SRC/TXTWIND.PAS:139-142`).
    pub fn restore_board(&mut self, snapshot: &BoardSnapshot) {
        for y in 0..TEXT_WINDOW_SAVE_HEIGHT {
            for x in 0..TEXT_WINDOW_SAVE_WIDTH {
                self.cells[TEXT_WINDOW_SAVE_Y + y][TEXT_WINDOW_SAVE_X + x] = snapshot.cells[y][x];
            }
        }
    }

    /// Records the cells a text-window line writes beyond the saved region.
    /// `TextWindowDrawLine` writes up to 50 characters from screen column 9
    /// (`SRC/TXTWIND.PAS:160`, `185-187`), while `TextWindowDrawClose` restores
    /// only columns 5-54 (`129-145`), so columns 55 and later keep the last
    /// drawn line as residue. Recording these cells into the base buffer makes
    /// that residue survive the close; column 54 is restored normally.
    pub(crate) fn record_text_window_overflow(
        &mut self,
        origin: (u16, u16),
        overflow: &[(usize, usize, char, u8)],
    ) {
        for &(row, column, character, attribute) in overflow {
            let x = usize::from(origin.0) + column;
            let y = usize::from(origin.1) + row;
            if let Some(cell) = self.cells.get_mut(y).and_then(|row| row.get_mut(x)) {
                *cell = CellAppearance {
                    glyph: encode_cp437(&character.to_string())
                        .into_iter()
                        .next()
                        .unwrap_or(b'?'),
                    attribute,
                    text: false,
                    text_white: false,
                };
            }
        }
    }
}

/// The DOS text attribute `BoardDrawTile` writes for a stored cell
/// (`SRC/GAME.PAS:366-399`). Colored text cells use `background * 16` in
/// monochrome and `background * 16 + $F` in color, so the buffer's `text` and
/// `text_white` flags select the monochrome form; `E_TEXT_WHITE` always writes
/// `$0F` (`SRC/GAME.PAS:387-392`).
fn screen_cell_attribute(options: RenderOptions, cell: CellAppearance) -> u8 {
    if options.video == VideoMode::Monochrome && cell.text && !cell.text_white {
        (cell.attribute >> 4) << 4
    } else {
        cell.attribute
    }
}

pub fn screen_cell_style(options: RenderOptions, cell: CellAppearance) -> Style {
    dos_style(options, screen_cell_attribute(options, cell))
}

/// The paused player blink (`GamePlayLoop`, `SRC/GAME.PAS:1519-1533`): every 25
/// hundredths of a second the reference toggles `pauseBlink`. On the on phase it
/// writes the player glyph in `ElementDefs[E_PLAYER].Color` at stat 0's cell; on
/// the off phase it writes a `$0F` blank when that tile is `E_PLAYER`, otherwise
/// it redraws the tile (`BoardDrawTile`).
///
/// The board comes from the persistent [`ScreenBuffer`] (ADR 0061, ADR 0062);
/// the overlay is applied at render time and does not change the stored cell.
pub fn board_lines_from_screen(
    screen: &ScreenBuffer,
    engine: &Engine,
    options: RenderOptions,
    pause_blink: Option<bool>,
) -> Vec<Line<'static>> {
    board_lines_from_screen_with_blink(screen, engine, options, pause_blink, true)
}

/// Like [`board_lines_from_screen`], toggling all DOS bit-7 cells in
/// `VideoMode::Color` + `BlinkMode::GlyphToggle` according to `blink_on`
/// (ADR 0058 amended).
pub fn board_lines_from_screen_with_blink(
    screen: &ScreenBuffer,
    engine: &Engine,
    options: RenderOptions,
    pause_blink: Option<bool>,
    blink_on: bool,
) -> Vec<Line<'static>> {
    let mut lines = (0..BOARD_HEIGHT)
        .map(|y| {
            let spans = (0..BOARD_WIDTH)
                .map(|x| {
                    let cell = screen
                        .cell(x as u16, y as u16)
                        .unwrap_or_else(CellAppearance::blank);
                    let attribute = screen_cell_attribute(options, cell);
                    let glyph = blink_glyph(cp437_char(cell.glyph), options, attribute, blink_on);
                    Span::styled(glyph.to_string(), dos_style(options, attribute))
                })
                .collect::<Vec<_>>();
            Line::from(spans)
        })
        .collect::<Vec<_>>();

    if let Some(pause_blink) = pause_blink {
        let (x, y) = engine.player_position();
        if (1..=BOARD_WIDTH as i16).contains(&x) && (1..=BOARD_HEIGHT as i16).contains(&y) {
            let span = &mut lines[(y - 1) as usize].spans[(x - 1) as usize];
            if pause_blink {
                // `VideoWriteText(..., ElementDefs[E_PLAYER].Color, ...)`
                // (`SRC/GAME.PAS:1523-1526`).
                *span = Span::styled(
                    cp437_char(engine.player_character()).to_string(),
                    dos_style(options, 0x1F),
                );
            } else if engine
                .tile(x, y)
                .is_some_and(|tile| tile.element == E_PLAYER)
            {
                // The off phase blanks an `E_PLAYER` tile (`SRC/GAME.PAS:1527-1531`).
                *span = Span::styled(" ", dos_style(options, 0x0F));
            } else {
                // Any other tile is redrawn by `BoardDrawTile` from live state
                // (`SRC/GAME.PAS:1531`), so an undrawn mutation is visible even
                // while the buffer is otherwise authoritative.
                let cell = board_cell(&engine.state, x, y).unwrap_or_else(CellAppearance::blank);
                let attribute = screen_cell_attribute(options, cell);
                let glyph = blink_glyph(cp437_char(cell.glyph), options, attribute, blink_on);
                *span = Span::styled(glyph.to_string(), dos_style(options, attribute));
            }
        }
    }
    lines
}

/// The 20-column sidebar from the persistent [`ScreenBuffer`] (ADR 0062).
///
/// The buffer stores the appearance last written by `GameDrawSidebar`/
/// `GameUpdateSidebar` (`SRC/GAME.PAS:1420-1456`, `1091-1147`) or a monitor
/// write (`1456-1482`, `1503-1506`), so a value that changed without a sidebar
/// write stays stale exactly as on the DOS screen.
pub fn sidebar_lines_from_screen(
    screen: &ScreenBuffer,
    options: RenderOptions,
) -> Vec<Line<'static>> {
    sidebar_lines_from_screen_with_blink(screen, options, true)
}

/// Like [`sidebar_lines_from_screen`], toggling all DOS bit-7 cells in
/// `VideoMode::Color` + `BlinkMode::GlyphToggle` according to `blink_on`
/// (ADR 0058 amended).
pub fn sidebar_lines_from_screen_with_blink(
    screen: &ScreenBuffer,
    options: RenderOptions,
    blink_on: bool,
) -> Vec<Line<'static>> {
    (0..SCREEN_HEIGHT)
        .map(|y| {
            let spans = (BOARD_WIDTH..SCREEN_WIDTH)
                .map(|x| {
                    let cell = screen
                        .cell(x as u16, y as u16)
                        .unwrap_or_else(CellAppearance::blank);
                    let attribute = screen_cell_attribute(options, cell);
                    let glyph = blink_glyph(cp437_char(cell.glyph), options, attribute, blink_on);
                    Span::styled(glyph.to_string(), dos_style(options, attribute))
                })
                .collect::<Vec<_>>();
            Line::from(spans)
        })
        .collect()
}

/// The port-only monitor notice overlay (`TitleMenu::note_error`). The
/// reference has no base-screen write for it, so it stays above the buffer
/// (ADR 0062). Returns the screen row, the sidebar-local column, and the
/// styled line.
pub fn menu_notice_overlay(
    menu: &TitleMenu,
    options: RenderOptions,
) -> Option<(usize, usize, Vec<Line<'static>>)> {
    if menu.mode() != MenuMode::Monitor {
        return None;
    }
    if menu.newer_version() {
        // `VideoWriteText(63, 5, $1E, 'You need a newer')` and `(63, 6, ...)`
        // (`SRC/GAME.PAS:723-727`). Sidebar-local column 3 is absolute 63; write
        // only the 16 characters of each line without clobbering column 79.
        let line = |text: &str| {
            text.chars()
                .map(|character| (character, 0x1E))
                .collect::<Vec<_>>()
        };
        let rows = vec![line("You need a newer"), line(" version of ZZT!")];
        return Some((5, 3, cells_to_lines(rows, options)));
    }
    let notice = menu.notice()?;
    Some((4, 2, vec![status_line_with_options(notice, options)]))
}

/// The play sidebar. The port draws the reference's vertical border in local
/// column 0; the sidebar starts at absolute column 60, so local column `n` is
/// absolute column `60 + n`. Reference `VideoWriteText` x values are 0-based,
/// so reference labels map directly to the same local columns
/// (`SRC/GAME.PAS:112-115`, `1422-1455`). Blank cells and the border use the
/// reference `$11` attribute; each segment keeps its own reference attribute.
pub fn sidebar_rows(engine: &Engine) -> Vec<String> {
    sidebar_rows_with_sound(engine, true)
}

pub fn sidebar_rows_with_sound(engine: &Engine, sound_enabled: bool) -> Vec<String> {
    sidebar_cells_with_sound(engine, sound_enabled)
        .into_iter()
        .map(|row| row.into_iter().map(|(character, _)| character).collect())
        .collect()
}

fn sidebar_cells_with_sound(engine: &Engine, sound_enabled: bool) -> Vec<Vec<(char, u8)>> {
    // The engine helper is the single source of truth for the
    // `GameDrawSidebar` + `GameUpdateSidebar` layout (`SRC/GAME.PAS:1420-1456`,
    // `1091-1147`); `record_sidebar` snapshots the same cells (ADR 0062).
    play_sidebar_cells_with_sound(&engine.state, sound_enabled)
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|cell| (cp437_char(cell.glyph), cell.attribute))
                .collect()
        })
        .collect()
}

pub fn sidebar_lines(engine: &Engine) -> Vec<Line<'static>> {
    sidebar_lines_with_sound(engine, true)
}

pub fn sidebar_lines_with_sound(engine: &Engine, sound_enabled: bool) -> Vec<Line<'static>> {
    sidebar_lines_with_sound_options(engine, sound_enabled, RenderOptions::default())
}

pub fn sidebar_lines_with_sound_options(
    engine: &Engine,
    sound_enabled: bool,
    options: RenderOptions,
) -> Vec<Line<'static>> {
    cells_to_lines(sidebar_cells_with_sound(engine, sound_enabled), options)
}

/// Draws a text-window grid into the frame buffer, leaving
/// [`super::text_window::TRANSPARENT`] cells untouched so the board behind a
/// growing or closing frame stays visible (`SRC/TXTWIND.PAS:108-145`).
pub(crate) fn draw_window_cells(
    buffer: &mut ratatui::buffer::Buffer,
    origin: (u16, u16),
    cells: &[Vec<(char, u8)>],
    options: RenderOptions,
) {
    for (row, line) in cells.iter().enumerate() {
        for (column, &(character, attribute)) in line.iter().enumerate() {
            if character == super::text_window::TRANSPARENT {
                continue;
            }
            let x = origin.0 + column as u16;
            let y = origin.1 + row as u16;
            if x < buffer.area.right() && y < buffer.area.bottom() {
                let character = if character.is_control() {
                    '?'
                } else {
                    character
                };
                buffer.set_string(x, y, character.to_string(), dos_style(options, attribute));
            }
        }
    }
}

/// Draws text-window cells that the reference writes beyond the 49-column
/// frame. These are written directly into the frame buffer so the underlying
/// board/menu cells stay visible everywhere else (`SRC/TXTWIND.PAS:160`,
/// `185-187`).
pub(crate) fn draw_overflow_cells(
    frame: &mut ratatui::Frame<'_>,
    origin: (u16, u16),
    overflow: &[(usize, usize, char, u8)],
    options: RenderOptions,
) {
    let buffer = frame.buffer_mut();
    for &(row, column, character, attribute) in overflow {
        let x = origin.0 + column as u16;
        let y = origin.1 + row as u16;
        if x < buffer.area.width && y < buffer.area.height {
            let character = if character.is_control() {
                '?'
            } else {
                character
            };
            buffer.set_string(x, y, character.to_string(), dos_style(options, attribute));
        }
    }
}

/// Converts a cell grid to styled ratatui lines.
pub(crate) fn cells_to_lines(
    rows: Vec<Vec<(char, u8)>>,
    options: RenderOptions,
) -> Vec<Line<'static>> {
    cells_to_lines_with_blink(rows, options, true)
}

/// Converts a cell grid to styled ratatui lines, toggling bit-7 foreground
/// glyphs in `VideoMode::Color` + `BlinkMode::GlyphToggle` according to
/// `blink_on` (ADR 0058 amended).
pub(crate) fn cells_to_lines_with_blink(
    rows: Vec<Vec<(char, u8)>>,
    options: RenderOptions,
    blink_on: bool,
) -> Vec<Line<'static>> {
    rows.into_iter()
        .map(|row| {
            Line::from(
                row.into_iter()
                    .map(|(character, attribute)| {
                        let character = if character.is_control() {
                            '?'
                        } else {
                            character
                        };
                        let character = blink_glyph(character, options, attribute, blink_on);
                        Span::styled(character.to_string(), dos_style(options, attribute))
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .collect()
}

/// Builds a cleared sidebar block with the reference `$11` border and blanks
/// (`SidebarClearLine`, `SRC/GAME.PAS:112-115`).
fn prompt_rows(count: usize) -> Vec<Vec<(char, u8)>> {
    let mut rows = vec![vec![(' ', 0x11); SIDEBAR_WIDTH]; count];
    for row in &mut rows {
        row[0] = (cp437_char(179), 0x11);
    }
    rows
}

/// The `$9E` blink attribute (`SRC/GAME.PAS:611-629`, `ADR 0058` amended).
/// With SGR blink or monochrome mode (`SRC/VIDEO.PAS:174-186`) the
/// underscore is always written; in `VideoMode::Color` + `BlinkMode::GlyphToggle`
/// it toggles every 267 ms (~1.875 Hz CGA blink).
fn blink_underscore(blink_on: bool, options: RenderOptions) -> char {
    blink_glyph('_', options, QUIT_UNDERSCORE_ATTRIBUTE, blink_on)
}

/// The play sidebar prompt overlay for the reference sidebar prompts:
/// `SidebarPromptYesNo` (`SRC/GAME.PAS:611-629`),
/// `SidebarPromptString` (`SRC/GAME.PAS:631-644`), and `GameDebugPrompt`
/// (`SRC/GAME.PAS:1354-1409`). Returns the first sidebar row and full-width
/// styled lines, or `None` when the mode has no sidebar prompt.
pub fn play_prompt_lines(
    flow: &GameFlow,
    options: RenderOptions,
    blink_on: bool,
) -> Option<(usize, Vec<Line<'static>>)> {
    match flow.mode() {
        Mode::EndGamePrompt => {
            // `GamePromptEndPlay` uses `SidebarPromptYesNo('End this game? ')`
            // (`SRC/ELEMENTS.PAS:1302-1313`): clear rows 3-5, then write the
            // message at local column 3 and the blinking underscore after it.
            let mut rows = prompt_rows(3);
            put(&mut rows, 2, 3, "End this game? ", 0x1F);
            put_char(
                &mut rows,
                2,
                18,
                blink_underscore(blink_on, options),
                QUIT_UNDERSCORE_ATTRIBUTE,
            );
            Some((3, cells_to_lines_with_blink(rows, options, blink_on)))
        }
        Mode::SavePrompt => {
            // `GameWorldSave` -> `SidebarPromptString('Save game:', '.SAV')`
            // (`SRC/ELEMENTS.PAS:1435`, `SRC/GAME.PAS:631-644`): the label is
            // right-aligned on row 3, the cursor/arrow row is row 4, and the
            // eight-column name plus extension is row 5.
            let mut rows = prompt_rows(3);
            put(&mut rows, 0, 5, "Save game:", 0x1F);
            for column in 3..=10 {
                put_char(&mut rows, 1, column, ' ', 0x1E);
            }
            put_char(&mut rows, 1, 11, ' ', 0x1E);
            let cursor_column = 3 + flow.save_name().len();
            put_char(&mut rows, 1, cursor_column, cp437_char(31), 0x1F);
            let padded_name = format!("{:<8}", flow.save_name());
            put(&mut rows, 2, 3, &padded_name, 0x0F);
            put(&mut rows, 2, 11, SAVE_EXTENSION, 0x0F);
            Some((3, cells_to_lines(rows, options)))
        }
        Mode::DebugPrompt => {
            // `GameDebugPrompt` clears rows 4-5 and uses an eleven-column
            // `PromptString` at local column 3 (`SRC/GAME.PAS:1361-1364`).
            let mut rows = prompt_rows(2);
            for column in 3..=13 {
                put_char(&mut rows, 0, column, ' ', 0x1E);
            }
            put_char(&mut rows, 0, 14, ' ', 0x1E);
            let cursor_column = 3 + flow.debug_input().len();
            put_char(&mut rows, 0, cursor_column, cp437_char(31), 0x1F);
            for column in 3..=13 {
                put_char(&mut rows, 1, column, ' ', 0x0F);
            }
            put(&mut rows, 1, 3, flow.debug_input(), 0x0F);
            Some((4, cells_to_lines(rows, options)))
        }
        _ => None,
    }
}

/// The title/monitor sidebar prompt overlay: `SidebarPromptYesNo` for
/// `Quit ZZT?` (`SRC/GAME.PAS:1674`) and `GameDebugPrompt` for the title `|`
/// prompt (`SRC/GAME.PAS:1670-1671`).
pub fn menu_prompt_lines(
    menu: &TitleMenu,
    options: RenderOptions,
    blink_on: bool,
) -> Option<(usize, Vec<Line<'static>>)> {
    match menu.mode() {
        MenuMode::QuitPrompt => {
            let mut rows = prompt_rows(1);
            put(&mut rows, 0, 3, "Quit ZZT? ", 0x1F);
            put_char(
                &mut rows,
                0,
                13,
                blink_underscore(blink_on, options),
                QUIT_UNDERSCORE_ATTRIBUTE,
            );
            Some((5, cells_to_lines_with_blink(rows, options, blink_on)))
        }
        MenuMode::DebugPrompt => {
            let mut rows = prompt_rows(2);
            for column in 3..=13 {
                put_char(&mut rows, 0, column, ' ', 0x1E);
            }
            put_char(&mut rows, 0, 14, ' ', 0x1E);
            let cursor_column = 3 + menu.debug_input().len();
            put_char(&mut rows, 0, cursor_column, cp437_char(31), 0x1F);
            for column in 3..=13 {
                put_char(&mut rows, 1, column, ' ', 0x0F);
            }
            put(&mut rows, 1, 3, menu.debug_input(), 0x0F);
            Some((4, cells_to_lines(rows, options)))
        }
        _ => None,
    }
}

/// The monitor menu sidebar (`GamePlayLoop` monitor branch,
/// `GAME.PAS:1456-1482`). The reference draws `Pick a command:` at row 5, the
/// commands in the same columns as the play sidebar, and the speed slider at
/// rows 21-23.
pub fn monitor_sidebar_rows(menu: &TitleMenu) -> Vec<String> {
    monitor_sidebar_cells(menu)
        .into_iter()
        .map(|row| row.into_iter().map(|(character, _)| character).collect())
        .collect()
}

/// The monitor sidebar's reference base-screen writes (`GameDrawSidebar`'s
/// monitor branch, `SRC/GAME.PAS:1456-1482`) plus the monitor-entry row-5
/// prompt (`1503-1506`). Port-only notices and sidebar prompts are overlays
/// and are not part of the base screen (ADR 0062).
fn monitor_static_sidebar_cells(menu: &TitleMenu) -> Vec<Vec<(char, u8)>> {
    monitor_static_sidebar_cells_with_prompt(menu, true)
}

fn monitor_static_sidebar_cells_with_prompt(
    menu: &TitleMenu,
    include_pick_command: bool,
) -> Vec<Vec<(char, u8)>> {
    let mut rows = vec![vec![(' ', 0x11); SIDEBAR_WIDTH]; BOARD_HEIGHT];
    for row in &mut rows {
        row[0] = (cp437_char(179), 0x11);
    }

    put(&mut rows, 0, 1, "    - - - - -      ", 0x1F);
    put(&mut rows, 1, 2, "      ZZT      ", 0x70);
    put(&mut rows, 2, 1, "    - - - - -      ", 0x1F);

    if include_pick_command {
        // Every `GamePlayLoop` entry writes `Pick a command:` after the message
        // clear (`SRC/GAME.PAS:1503-1506`), AFTER `JustStarted`'s startup About
        // (`1488-1498`). The monitor loop exit clears row 5 (`1600-1601`) and a
        // modal does not re-enter the loop, so the recorded clear stays on the
        // base screen while a modal is open (DIV-158); the TUI only rebuilds
        // this snapshot on a monitor re-entry or a screen change.
        put(&mut rows, 5, 2, "Pick a command:", 0x1B);
    }

    put(&mut rows, 7, 2, " W ", 0x30);
    put(&mut rows, 7, 5, " World:", 0x1E);
    let world_name = if menu.world_name().is_empty() {
        "Untitled"
    } else {
        menu.world_name()
    };
    put(&mut rows, 8, 9, world_name, 0x1F);

    put(&mut rows, 11, 2, " P ", 0x70);
    put(&mut rows, 11, 5, " Play", 0x1F);
    put(&mut rows, 12, 2, " R ", 0x30);
    put(&mut rows, 12, 5, " Restore game", 0x1E);
    put(&mut rows, 13, 2, " Q ", 0x70);
    put(&mut rows, 13, 5, " Quit", 0x1E);

    put(&mut rows, 16, 2, " A ", 0x30);
    put(&mut rows, 16, 5, " About ZZT!", 0x1F);
    put(&mut rows, 17, 2, " H ", 0x70);
    put(&mut rows, 17, 5, " High Scores", 0x1E);
    if menu.can_edit() {
        put(&mut rows, 18, 2, " E ", 0x30);
        put(&mut rows, 18, 5, " Board Editor", 0x1E);
    }

    put(&mut rows, 21, 2, " S ", 0x70);
    put(&mut rows, 21, 6, "Game speed:", 0x1E);
    put_char(
        &mut rows,
        22,
        7 + menu.speed() as usize,
        cp437_char(31),
        0x1F,
    );
    // `SidebarPromptSlider(false, 66, 21, 'Game speed:;FS', TickSpeed)` uses
    // the `;FS` suffix for its end labels (`SRC/GAME.PAS:1457`, `458-476`).
    put(&mut rows, 23, 6, "F....:....S", 0x1E);

    rows
}

/// The monitor sidebar as the pre-switch renderer drew it: the reference base
/// rows plus the port-only notice overlay and the `SidebarPromptYesNo` quit
/// prompt. Test-support layout; production monitor rendering reads
/// `ScreenBuffer` and applies `menu_notice_overlay`/`menu_prompt_lines`.
fn monitor_sidebar_cells(menu: &TitleMenu) -> Vec<Vec<(char, u8)>> {
    let mut rows = monitor_static_sidebar_cells(menu);
    if menu.mode() == MenuMode::QuitPrompt {
        // `SidebarPromptYesNo` clears rows 3-5 (`GAME.PAS:611-629`, `613-615`)
        // and writes the prompt at `VideoWriteText(63, 5, $1F, message)` with a
        // `$9E` underscore (`616-617`). In the portable glyph-toggle mode
        // `dos_style` drops the high bit and the underscore keeps the `$1E`
        // colors; in SGR mode the terminal blinks it (ADR 0058). The attribute
        // byte is pinned by a constant.
        for row in rows.iter_mut().take(6).skip(3) {
            for cell in row.iter_mut().take(SIDEBAR_WIDTH).skip(1) {
                *cell = (' ', 0x11);
            }
        }
        put(&mut rows, 5, 3, "Quit ZZT? ", 0x1F);
        put_char(&mut rows, 5, 13, '_', QUIT_UNDERSCORE_ATTRIBUTE);
    } else if menu.mode() == MenuMode::Monitor
        && let Some(notice) = menu.notice()
    {
        // Port-only error notice; an overlay, not a base-screen write.
        put(&mut rows, 4, 2, notice, 0x1F);
    }
    rows
}

/// The static monitor sidebar as base-screen cell appearances for the
/// `ScreenBuffer` snapshot (ADR 0062). Overlay rows stay out of the buffer.
pub(crate) fn monitor_static_sidebar_appearances(menu: &TitleMenu) -> Vec<Vec<CellAppearance>> {
    cells_to_appearances(monitor_static_sidebar_cells(menu))
}

/// The pre-`Pick a command:` monitor sidebar drawn by `GameDrawSidebar` +
/// `GameUpdateSidebar` before `JustStarted`'s `GameAboutScreen`
/// (`SRC/GAME.PAS:1485-1489`).
fn monitor_startup_sidebar_appearances(menu: &TitleMenu) -> Vec<Vec<CellAppearance>> {
    cells_to_appearances(monitor_static_sidebar_cells_with_prompt(menu, false))
}

fn cells_to_appearances(cells: Vec<Vec<(char, u8)>>) -> Vec<Vec<CellAppearance>> {
    cells
        .into_iter()
        .map(|row| {
            row.into_iter()
                .map(|(character, attribute)| CellAppearance {
                    glyph: encode_cp437(&character.to_string())
                        .first()
                        .copied()
                        .unwrap_or(b' '),
                    attribute,
                    text: false,
                    text_white: false,
                })
                .collect()
        })
        .collect()
}

pub fn monitor_sidebar_lines(menu: &TitleMenu) -> Vec<Line<'static>> {
    monitor_sidebar_lines_with_options(menu, RenderOptions::default())
}

pub fn monitor_sidebar_lines_with_options(
    menu: &TitleMenu,
    options: RenderOptions,
) -> Vec<Line<'static>> {
    cells_to_lines(monitor_sidebar_cells(menu), options)
}

pub fn message_line(message: &str) -> Line<'static> {
    message_line_with_options(message, RenderOptions::default())
}

pub fn message_line_with_options(message: &str, options: RenderOptions) -> Line<'static> {
    let style = match options.video {
        // Use CGA RGB palette entries (`CGA_PALETTE[0]` / `CGA_PALETTE[14]`)
        // instead of terminal-theme-dependent ANSI `Color::Black`/`Color::Yellow`.
        VideoMode::Color => Style::default().fg(dos_color(0)).bg(dos_color(14)),
        VideoMode::Monochrome => dos_style(options, 0xE0),
    };
    Line::from(Span::styled(sanitize_text(message), style))
}

/// Renders an engine message with its reference `9 + (P2 mod 7)` attribute
/// (`SRC/ELEMENTS.PAS:67`). The message-timer text starts at the reference
/// `(60 - Length(Message)) div 2` column on row 24.
pub fn message_line_colored(message: &str, attribute: u8, options: RenderOptions) -> Line<'static> {
    Line::from(Span::styled(
        sanitize_text(message),
        dos_style(options, attribute),
    ))
}

/// The `Pausing...` status line, drawn in the sidebar with the reference
/// `$1F` style (white on blue) from `GAME.PAS:1533`.
pub fn status_line(status: &str) -> Line<'static> {
    status_line_with_options(status, RenderOptions::default())
}

pub fn status_line_with_options(status: &str, options: RenderOptions) -> Line<'static> {
    Line::from(Span::styled(status.to_string(), dos_style(options, 0x1F)))
}

pub fn text_window_lines(lines: &[String]) -> Vec<Line<'static>> {
    text_window_lines_with_options(lines, RenderOptions::default())
}

pub fn text_window_lines_with_options(
    lines: &[String],
    options: RenderOptions,
) -> Vec<Line<'static>> {
    // `TextWindowDrawLine` writes content with `$1E` (`TXTWIND.PAS:155-186`).
    let style = dos_style(options, 0x1E);
    lines
        .iter()
        .map(|line| Line::from(Span::styled(sanitize_text(line), style)))
        .collect()
}

/// Replaces terminal control characters before text reaches the terminal.
/// World names, filenames, and OOP text can contain control bytes that would
/// otherwise be interpreted as escape sequences.
pub fn sanitize_text(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_control() {
                '?'
            } else {
                character
            }
        })
        .collect()
}

fn put(rows: &mut [Vec<(char, u8)>], row: usize, column: usize, text: &str, attribute: u8) {
    for (offset, character) in sanitize_text(text).chars().enumerate() {
        let column = column + offset;
        if column < SIDEBAR_WIDTH {
            rows[row][column] = (character, attribute);
        }
    }
}

fn put_char(
    rows: &mut [Vec<(char, u8)>],
    row: usize,
    column: usize,
    character: char,
    attribute: u8,
) {
    if column < SIDEBAR_WIDTH {
        rows[row][column] = (character, attribute);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Engine;
    use crate::engine::{
        E_BLINK_WALL, E_BOMB, E_CONVEYOR_CCW, E_CONVEYOR_CW, E_DUPLICATOR, E_LINE, E_OBJECT,
        E_PUSHER, E_SPINNING_GUN, E_STAR, E_TRANSPORTER, TORCH_DURATION,
    };
    use crate::world::{Board, BoardInfo, PascalString, Stat, Tile, WorldInfo};

    fn info() -> WorldInfo {
        WorldInfo {
            ammo: 7,
            gems: 3,
            keys: [true, false, false, false, false, false, false],
            keys_raw: [1, 0, 0, 0, 0, 0, 0],
            health: 42,
            current_board: 0,
            torches: 2,
            torch_ticks: 200,
            energizer_ticks: 0,
            unk1: 0,
            score: 99,
            name: PascalString::new("Render Test"),
            flags: std::array::from_fn(|_| PascalString::new("")),
            board_time_sec: 0,
            board_time_hsec: 0,
            is_save: false,
            is_save_raw: 0,
            padding: [0; 14],
        }
    }

    fn stat(x: u8, y: u8, p1: u8) -> Stat {
        Stat {
            x,
            y,
            step_x: 0,
            step_y: 0,
            cycle: 1,
            p1,
            p2: 0,
            p3: 0,
            follower: 0,
            leader: 0,
            under: Tile::default(),
            data_pointer: [0; 4],
            data_pos: 0,
            data: Vec::new(),
            shared_from: None,
            unk1: [0; 4],
            unk2: [0; 4],
        }
    }

    fn engine() -> Engine {
        let mut board = Board {
            name: PascalString::new("Render Test"),
            tiles: [[Tile::default(); BOARD_WIDTH]; BOARD_HEIGHT],
            info: BoardInfo {
                max_shots: 0,
                is_dark: false,
                is_dark_raw: 0,
                neighbor_boards: [0; 4],
                reenter_when_zapped: false,
                reenter_when_zapped_raw: 0,
                message: PascalString::new(""),
                start_player_x: 1,
                start_player_y: 1,
                time_limit_sec: 60,
                padding: [0; 16],
            },
            stats: vec![stat(1, 1, 2), stat(2, 1, b'O')],
            trailing: Vec::new(),
        };
        board.tiles[0][0] = Tile {
            element: E_PLAYER,
            color: 0x1F,
        };
        board.tiles[0][1] = Tile {
            element: E_OBJECT,
            color: 0x0F,
        };
        board.tiles[0][2] = Tile {
            element: 21,
            color: 0x07,
        };
        board.tiles[0][3] = Tile {
            element: E_TEXT_MIN,
            color: b'Z',
        };
        board.tiles[0][4] = Tile {
            element: 27,
            color: 0x07,
        };
        board.tiles[0][5] = Tile {
            element: E_TEXT_WHITE,
            color: b'W',
        };
        Engine::from_board(board, info())
    }

    #[test]
    fn board_glyphs_follow_reference_elements() {
        let engine = engine();
        assert_eq!(tile_glyph(&engine, 0, 0), '☻');
        assert_eq!(tile_glyph(&engine, 1, 0), 'O');
        assert_eq!(tile_glyph(&engine, 2, 0), '█');
        assert_eq!(tile_glyph(&engine, 3, 0), 'Z');
        assert_eq!(tile_glyph(&engine, 4, 0), '▓');
        assert_eq!(tile_glyph(&engine, 5, 0), 'W');
        assert_eq!(tile_glyph(&engine, 6, 0), ' ');
    }

    // Reference: `DamageStat` writes `$70 + (ElementDefs[E_PLAYER].Color mod
    // $10)` into stat 0's tile without drawing it (`SRC/GAME.PAS:1175`). The
    // buffer keeps the last drawn `$1F` until a later `BoardDrawTile` touches the
    // cell (DIV-152, ADR 0061).
    #[test]
    fn damage_flash_is_not_drawn_by_the_buffer() {
        let mut engine = engine();
        let mut screen = ScreenBuffer::rebuild(&engine);
        engine.state_mut().board.tiles[0][0].color = 0x7F;
        assert_eq!(screen.cell(0, 0).unwrap().attribute, 0x1F);

        engine.state_mut().record_draw(1, 1);
        for event in engine.take_screen_events() {
            screen.apply(event);
        }
        assert_eq!(screen.cell(0, 0).unwrap().attribute, 0x7F);
    }

    // Reference: `BoardDrawTile` draws an `E_PLAYER` tile with its live `Color`
    // (`SRC/GAME.PAS:383-384`). A statless dummy or a stat-backed clone authored
    // with `$7F` is drawn as `$7F`; only the undrawn `DamageStat(0)` mutation is
    // masked by the buffer (DIV-152).
    #[test]
    fn statless_and_clone_player_tiles_keep_their_authored_color() {
        let mut engine = engine();

        // A statless `E_PLAYER` dummy authored with `$7F`.
        engine.state_mut().board.tiles[0][4] = Tile {
            element: E_PLAYER,
            color: 0x7F,
        };
        // A stat-backed clone at (6, 1) authored with `$7F` before its first
        // tick: no reference draw has replaced the color yet.
        engine.state_mut().board.stats.push(stat(6, 1, 2));
        engine.state_mut().board.tiles[0][5] = Tile {
            element: E_PLAYER,
            color: 0x7F,
        };

        let screen = ScreenBuffer::rebuild(&engine);
        assert_eq!(screen.cell(4, 0).unwrap().attribute, 0x7F);
        assert_eq!(screen.cell(5, 0).unwrap().attribute, 0x7F);
    }

    // Reference: colored text writes `((Element - E_TEXT_MIN) + 1) * 16` in
    // monochrome, `E_TEXT_WHITE` writes `$0F`, and the multiplication truncates
    // to a byte (`SRC/GAME.PAS:387-392`). Element 62 (background 16) stores
    // `$0F` in the color attribute, so the buffer's `text_white` flag is needed
    // to tell it apart from `E_TEXT_WHITE`.
    #[test]
    fn monochrome_buffer_text_attributes_match_the_reference() {
        let mut engine = engine();
        engine.state_mut().board.tiles[0][6] = Tile {
            element: E_TEXT_MIN + 15,
            color: b'Q',
        };
        let screen = ScreenBuffer::rebuild(&engine);
        let options = RenderOptions {
            video: VideoMode::Monochrome,
            blink: BlinkMode::GlyphToggle,
        };
        let lines = board_lines_from_screen(&screen, &engine, options, None);

        // (3, 0) is `E_TEXT_MIN`, background 1: `$10` in monochrome.
        assert_eq!(lines[0].spans[3].style, dos_style(options, 0x10));
        // (5, 0) is `E_TEXT_WHITE`: `$0F`.
        assert_eq!(lines[0].spans[5].style, dos_style(options, 0x0F));
        // (6, 0) is element 62, background 16: `$00` after the byte truncation.
        assert_eq!(lines[0].spans[6].style, dos_style(options, 0x00));
    }

    // Reference: the paused branch toggles `pauseBlink` every 25 hundredths and
    // writes a `$0F` blank over the player cell on the off phase
    // (`SRC/GAME.PAS:1519-1533`).
    #[test]
    fn paused_blink_alternates_the_player_cell() {
        let engine = engine();
        let options = RenderOptions::default();
        let screen = ScreenBuffer::rebuild(&engine);
        let on = board_lines_from_screen(&screen, &engine, options, Some(true));
        let off = board_lines_from_screen(&screen, &engine, options, Some(false));

        assert_eq!(
            on[0].spans[0].content.as_ref(),
            tile_glyph(&engine, 0, 0).to_string()
        );
        assert_eq!(off[0].spans[0].content.as_ref(), " ");
        assert_eq!(off[0].spans[0].style, dos_style(options, 0x0F));
        // Non-player cells are untouched.
        assert_eq!(on[0].spans[1].content, off[0].spans[1].content);
    }

    // Reference: the on phase writes the player glyph in `$1F`; the off phase
    // blanks only an `E_PLAYER` tile and redraws any other tile with
    // `BoardDrawTile` from live state (`SRC/GAME.PAS:1519-1531`). A paused
    // passage teleport leaves stat 0 on the destination passage, so the off
    // phase keeps the passage glyph; an undrawn color mutation must show the
    // current color, not the buffer's stale one.
    #[test]
    fn paused_blink_redraws_a_non_player_tile_on_the_off_phase() {
        let mut engine = engine();
        engine.state_mut().board.tiles[0][0] = Tile {
            element: crate::engine::E_PASSAGE,
            color: 0x7F,
        };
        let options = RenderOptions::default();
        let screen = ScreenBuffer::rebuild(&engine);
        // The buffer still holds `$7F`; `BoardDrawTile` reads the live `$0E`.
        engine.state_mut().board.tiles[0][0].color = 0x0E;
        let on = board_lines_from_screen(&screen, &engine, options, Some(true));
        let off = board_lines_from_screen(&screen, &engine, options, Some(false));
        let player = cp437_char(engine.player_character()).to_string();
        let passage = tile_glyph(&engine, 0, 0).to_string();

        assert_eq!(on[0].spans[0].content.as_ref(), player.as_str());
        assert_eq!(on[0].spans[0].style, dos_style(options, 0x1F));
        assert_eq!(off[0].spans[0].content.as_ref(), passage.as_str());
        assert_eq!(off[0].spans[0].style, dos_style(options, 0x0E));
        assert_ne!(off[0].spans[0].content.as_ref(), " ");
    }

    // Reference draw procedures: `ElementConveyorCWDraw`/`CCWDraw`
    // (`ELEMENTS.PAS:512-536`), `ElementSpinningGunDraw` (`389-396`),
    // `ElementStarDraw` (`669-675`), `ElementBombDraw` (`546-553`),
    // `ElementDuplicatorDraw` (`920-930`), `ElementPusherDraw` (`1124-1136`),
    // `ElementTransporterDraw` (`659-667`), `ElementBlinkWallDraw` (`797-800`),
    // and `ElementLineDraw` (`398-411`).
    #[test]
    fn dynamic_draw_procs_follow_reference_characters() {
        let mut engine = engine();
        let set = |engine: &mut Engine, x: u8, y: u8, element: u8| {
            engine.state_mut().board.tiles[(y - 1) as usize][(x - 1) as usize] = Tile {
                element,
                color: 0x0F,
            };
        };

        engine.state_mut().tick = 0;
        set(&mut engine, 1, 1, E_CONVEYOR_CW);
        assert_eq!(tile_glyph(&engine, 0, 0), cp437_char(179));
        set(&mut engine, 1, 1, E_CONVEYOR_CCW);
        assert_eq!(tile_glyph(&engine, 0, 0), cp437_char(92));

        set(&mut engine, 1, 1, E_SPINNING_GUN);
        for (tick, glyph) in [(0, 24), (2, 26), (4, 25), (6, 27)] {
            engine.state_mut().tick = tick;
            assert_eq!(tile_glyph(&engine, 0, 0), cp437_char(glyph));
        }

        set(&mut engine, 1, 1, E_STAR);
        for (tick, glyph) in [(0, 179), (1, 47), (2, 196), (3, 92)] {
            engine.state_mut().tick = tick;
            assert_eq!(tile_glyph(&engine, 0, 0), cp437_char(glyph));
        }

        set(&mut engine, 2, 1, E_BOMB);
        engine.state_mut().board.stats[1].p1 = 1;
        assert_eq!(tile_glyph(&engine, 1, 0), cp437_char(11));
        engine.state_mut().board.stats[1].p1 = 5;
        assert_eq!(tile_glyph(&engine, 1, 0), cp437_char(53));

        set(&mut engine, 2, 1, E_DUPLICATOR);
        engine.state_mut().board.stats[1].p1 = 5;
        assert_eq!(tile_glyph(&engine, 1, 0), cp437_char(79));
        engine.state_mut().board.stats[1].p1 = 1;
        assert_eq!(tile_glyph(&engine, 1, 0), cp437_char(250));

        set(&mut engine, 2, 1, E_PUSHER);
        for (step_x, step_y, glyph) in [(1, 0, 16), (-1, 0, 17), (0, -1, 30), (0, 0, 31)] {
            engine.state_mut().board.stats[1].step_x = step_x;
            engine.state_mut().board.stats[1].step_y = step_y;
            assert_eq!(tile_glyph(&engine, 1, 0), cp437_char(glyph));
        }

        set(&mut engine, 2, 1, E_TRANSPORTER);
        engine.state_mut().tick = 0;
        engine.state_mut().board.stats[1].cycle = 2;
        engine.state_mut().board.stats[1].step_x = 0;
        engine.state_mut().board.stats[1].step_y = 1;
        assert_eq!(tile_glyph(&engine, 1, 0), 'v');
        engine.state_mut().board.stats[1].step_x = 1;
        engine.state_mut().board.stats[1].step_y = 0;
        assert_eq!(tile_glyph(&engine, 1, 0), ')');

        set(&mut engine, 1, 1, E_BLINK_WALL);
        assert_eq!(tile_glyph(&engine, 0, 0), cp437_char(206));

        set(&mut engine, 5, 5, E_LINE);
        assert_eq!(tile_glyph(&engine, 4, 4), cp437_char(249));
        for (x, y) in [(5, 4), (5, 6), (4, 5), (6, 5)] {
            set(&mut engine, x, y, E_LINE);
        }
        assert_eq!(tile_glyph(&engine, 4, 4), cp437_char(206));
    }

    // Reference: `ElementLineDraw` counts a neighbor whose element is `E_LINE`
    // or `E_BOARD_EDGE` (`SRC/ELEMENTS.PAS:398-411`). `WorldLoad` fills the
    // out-of-board border with `TileBoardEdge` (`SRC/GAME.PAS:292-297`), and
    // the neighbor order is `NeighborDeltaX`/`NeighborDeltaY` (`SRC/GAME.PAS:97-98`)
    // indexing `LineChars` (`SRC/GAME.PAS:107`). An edge line therefore uses a
    // connected glyph rather than the unconnected `#249`.
    #[test]
    fn line_tiles_on_the_board_edge_count_the_out_of_board_neighbor() {
        let mut engine = engine();
        let set = |engine: &mut Engine, x: u16, y: u16| {
            engine.state_mut().board.tiles[y as usize][x as usize] = Tile {
                element: E_LINE,
                color: 0x0F,
            };
        };

        // Top edge: only the up neighbor is `E_BOARD_EDGE` (shift 1 -> #208).
        set(&mut engine, 10, 0);
        assert_eq!(tile_glyph(&engine, 10, 0), cp437_char(208));

        // DOS-oracle `CODERED1` case: a top-edge line with an interior line
        // below it combines the edge bit (shift 1) and the down-line bit
        // (shift 2) into value 4 -> `LineChars[4]` = #186 (`BA`); the old port
        // produced #210 (`D2`).
        set(&mut engine, 10, 1);
        assert_eq!(tile_glyph(&engine, 10, 0), cp437_char(186));
        engine.state_mut().board.tiles[1][10] = Tile::default();

        // Bottom edge: only the down neighbor is `E_BOARD_EDGE` (shift 2 -> #210).
        set(&mut engine, 10, 24);
        assert_eq!(tile_glyph(&engine, 10, 24), cp437_char(210));

        // Left edge: only the left neighbor is `E_BOARD_EDGE` (shift 4 -> #181).
        set(&mut engine, 0, 10);
        assert_eq!(tile_glyph(&engine, 0, 10), cp437_char(181));

        // Right edge: only the right neighbor is `E_BOARD_EDGE` (shift 8 -> #198).
        set(&mut engine, 59, 10);
        assert_eq!(tile_glyph(&engine, 59, 10), cp437_char(198));
    }

    // Reference: `ElementObjectDraw` reads `Board.Stats[GetStatIdAt(x, y)].P1`
    // (`SRC/ELEMENTS.PAS:949-952`). `GetStatIdAt` returns -1 when no stat
    // occupies the tile, so the reference indexes `Board.Stats[-1]`, which
    // aliases `Board.Tiles[61][15].Color` = 0 after `BoardCreate`
    // (`SRC/GAMEVARS.PAS:130-136`, `SRC/GAME.PAS:291-298`). A statless object
    // therefore draws a blank cell, not `?` (DIV-008).
    #[test]
    fn object_tile_without_a_stat_draws_the_blank_stats_minus_one_glyph() {
        let mut engine = engine();
        engine.state_mut().board.stats.truncate(1);
        engine.state_mut().board.tiles[0][1].element = E_OBJECT;
        assert_eq!(tile_glyph(&engine, 1, 0), cp437_char(0));
    }

    // Reference: the statless dynamic elements read `Board.Stats[-1]` through
    // their draw procs (`SRC/ELEMENTS.PAS:546-553`, `920-930`, `1124-1136`,
    // `659-667`). The aliased border record has `P1 = 0` and
    // `StepX = StepY = 256` (`SRC/GAMEVARS.PAS:130-136`), so a statless bomb
    // draws 11, a duplicator 250, and a pusher 31 (the StepX/StepY fallthrough).
    // Blink wall 206 is the unconditional `ElementBlinkWallDraw` constant
    // (`SRC/ELEMENTS.PAS:797-800`); the statless transporter index is a
    // documented safety divergence (DIV-178), so it keeps the element default
    // 197.
    #[test]
    fn statless_dynamic_elements_use_reference_or_safe_fallbacks() {
        let mut engine = engine();
        engine.state_mut().board.stats.truncate(1);
        let set = |engine: &mut Engine, element: u8| {
            engine.state_mut().board.tiles[0][1] = Tile {
                element,
                color: 0x0F,
            };
        };

        set(&mut engine, E_PUSHER);
        assert_eq!(tile_glyph(&engine, 1, 0), cp437_char(31));
        set(&mut engine, E_BOMB);
        assert_eq!(tile_glyph(&engine, 1, 0), cp437_char(11));
        set(&mut engine, E_DUPLICATOR);
        assert_eq!(tile_glyph(&engine, 1, 0), cp437_char(250));
        set(&mut engine, E_BLINK_WALL);
        assert_eq!(tile_glyph(&engine, 1, 0), cp437_char(206));
        set(&mut engine, E_TRANSPORTER);
        assert_eq!(tile_glyph(&engine, 1, 0), cp437_char(197));
    }

    // Reference: `ElementPlayerTick` toggles the player glyph and sets the tile
    // color to `$0F` on odd ticks or `(((CurrentTick mod 7) + 1) * 16) + $0F`
    // on even ticks (`SRC/ELEMENTS.PAS:1322-1338`).
    #[test]
    fn energized_player_glyph_and_color_follow_the_global_character() {
        let mut engine = engine();
        engine.state_mut().info.energizer_ticks = 10;

        engine.state_mut().player_character = 1;
        engine.state_mut().board.tiles[0][0].color = 0x0F;
        assert_eq!(tile_glyph(&engine, 0, 0), cp437_char(1));
        let style = tile_style(&engine, 0, 0);
        assert_eq!(style.fg, Some(dos_color(15)));
        assert_eq!(style.bg, Some(dos_color(0)));

        engine.state_mut().player_character = 2;
        engine.state_mut().board.tiles[0][0].color = 0x3F;
        assert_eq!(tile_glyph(&engine, 0, 0), cp437_char(2));
        let style = tile_style(&engine, 0, 0);
        assert_eq!(style.fg, Some(dos_color(15)));
        assert_eq!(style.bg, Some(dos_color(3)));

        // Expiry restores the global character and the element default color.
        engine.state_mut().info.energizer_ticks = 0;
        engine.state_mut().player_character = 2;
        engine.state_mut().board.tiles[0][0].color = 0x1F;
        assert_eq!(tile_glyph(&engine, 0, 0), cp437_char(2));
        let style = tile_style(&engine, 0, 0);
        assert_eq!(style.fg, Some(dos_color(15)));
        assert_eq!(style.bg, Some(dos_color(1)));
    }

    #[test]
    fn text_elements_use_the_tile_byte_as_the_character() {
        let engine = engine();
        let style = tile_style(&engine, 3, 0);
        assert_eq!(style.fg, Some(dos_color(15)));
        assert_eq!(style.bg, Some(dos_color(1)));
    }

    // Reference: `BoardDrawTile` draws every element ID `>= E_TEXT_MIN` as text
    // (`SRC/GAME.PAS:383-392`). IDs above 53 use the same derived background
    // with byte truncation; the wiki `Text` page documents 54..=61 and 69.
    #[test]
    fn text_ids_above_53_use_the_reference_text_drawing() {
        let mut engine = engine();
        let options = RenderOptions::default();

        engine.state_mut().board.tiles[0][6] = Tile {
            element: 54,
            color: b'Z',
        };
        assert_eq!(tile_glyph(&engine, 6, 0), 'Z');
        assert_eq!(
            tile_style_with_options(&engine, 6, 0, options),
            dos_style(options, 0x8F)
        );

        engine.state_mut().board.tiles[0][6] = Tile {
            element: 69,
            color: b'Q',
        };
        assert_eq!(tile_glyph(&engine, 6, 0), 'Q');
        assert_eq!(
            tile_style_with_options(&engine, 6, 0, options),
            dos_style(options, 0x7F)
        );

        // The corpus uses out-of-range text IDs such as 246; the reference
        // still draws them with the byte-truncated background.
        engine.state_mut().board.tiles[0][6] = Tile {
            element: 246,
            color: 246,
        };
        assert_eq!(tile_glyph(&engine, 6, 0), cp437_char(246));
        assert_eq!(
            tile_style_with_options(&engine, 6, 0, options),
            dos_style(options, 0x8F)
        );
    }

    // Reference: `BoardDrawTile` uses `background * 16` for monochrome text
    // tiles (`SRC/GAME.PAS:387-392`); `$10` maps to black on light gray.
    #[test]
    fn monochrome_text_tiles_use_the_reference_attribute() {
        let engine = engine();
        let options = RenderOptions::portable(VideoMode::Monochrome);
        let style = tile_style_with_options(&engine, 3, 0, options);
        assert_eq!(style.fg, Some(Color::Rgb(0, 0, 0)));
        assert_eq!(style.bg, Some(Color::Rgb(170, 170, 170)));
    }

    // DIV-038/ADR 0058: CGA text mode drives these 16 levels directly; there
    // is no `SRC/*.PAS` table because the hardware generates them. The expected
    // values are the exact IBM CGA RGB table, listed independently here.
    #[test]
    fn cga_palette_matches_the_exact_sixteen_color_table() {
        let expected: [(u8, u8, u8); 16] = [
            (0, 0, 0),
            (0, 0, 170),
            (0, 170, 0),
            (0, 170, 170),
            (170, 0, 0),
            (170, 0, 170),
            (170, 85, 0),
            (170, 170, 170),
            (85, 85, 85),
            (85, 85, 255),
            (85, 255, 85),
            (85, 255, 255),
            (255, 85, 85),
            (255, 85, 255),
            (255, 255, 85),
            (255, 255, 255),
        ];
        for (index, (red, green, blue)) in expected.iter().enumerate() {
            assert_eq!(
                dos_color(index as u8),
                Color::Rgb(*red, *green, *blue),
                "CGA color {index}"
            );
        }
        // The high bit is the blink attribute, not a palette extension.
        assert_eq!(dos_color(0x81), dos_color(1));
        assert_eq!(dos_color(0xFF), dos_color(15));
    }

    // Reference: `SidebarClearLine` writes the border and blanks with `$11`
    // (`SRC/GAME.PAS:112-115`): foreground 1 and background 1, i.e. dark blue
    // on dark blue in the CGA table.
    #[test]
    fn blue_on_blue_uses_the_cga_blue_for_both_cells() {
        let style = dos_style(RenderOptions::default(), 0x11);
        assert_eq!(style.fg, Some(Color::Rgb(0, 0, 170)));
        assert_eq!(style.bg, Some(Color::Rgb(0, 0, 170)));
        assert!(!style.add_modifier.contains(Modifier::SLOW_BLINK));
    }

    // Reference: `VideoWriteTextCO80` stores the attribute byte verbatim, so
    // `$9E` keeps foreground 14 (yellow), background 1 (blue), and blink bit 7
    // (`SRC/VIDEO.PAS:56-113`; `SRC/GAME.PAS:611-617`).
    #[test]
    fn sgr_blink_keeps_the_blink_attribute_colors_and_adds_the_modifier() {
        let options = RenderOptions {
            video: VideoMode::Color,
            blink: BlinkMode::Sgr,
        };
        let style = dos_style(options, QUIT_UNDERSCORE_ATTRIBUTE);
        assert_eq!(style.fg, Some(Color::Rgb(255, 255, 85)));
        assert_eq!(style.bg, Some(Color::Rgb(0, 0, 170)));
        assert!(style.add_modifier.contains(Modifier::SLOW_BLINK));
    }

    // The portable fallback keeps the same colors but drops the blink bit;
    // the caller toggles the glyph at ~1.875 Hz (`ADR 0058`).
    #[test]
    fn glyph_toggle_mode_keeps_the_colors_without_a_blink_modifier() {
        let style = dos_style(RenderOptions::default(), QUIT_UNDERSCORE_ATTRIBUTE);
        assert_eq!(style.fg, Some(Color::Rgb(255, 255, 85)));
        assert_eq!(style.bg, Some(Color::Rgb(0, 0, 170)));
        assert!(!style.add_modifier.contains(Modifier::SLOW_BLINK));
    }

    // Reference: `VideoWriteTextBW80` rewrites the attribute and drops the
    // blink bit (`SRC/VIDEO.PAS:174-186`), so monochrome never blinks even
    // when SGR support was detected.
    #[test]
    fn monochrome_never_adds_the_sgr_blink_modifier() {
        let options = RenderOptions {
            video: VideoMode::Monochrome,
            blink: BlinkMode::Sgr,
        };
        let style = dos_style(options, QUIT_UNDERSCORE_ATTRIBUTE);
        assert_eq!(style.fg, Some(Color::Rgb(255, 255, 255)));
        assert_eq!(style.bg, Some(Color::Rgb(170, 170, 170)));
        assert!(!style.add_modifier.contains(Modifier::SLOW_BLINK));
    }

    // DIV-102/ADR 0058 (amended): with SGR blink or monochrome mode
    // (`SRC/VIDEO.PAS:174-186`), the glyph is always written and never
    // blanked; only `VideoMode::Color` + `BlinkMode::GlyphToggle` toggles it.
    #[test]
    fn blink_underscore_follows_the_selected_blink_mode() {
        let sgr = RenderOptions {
            video: VideoMode::Color,
            blink: BlinkMode::Sgr,
        };
        assert_eq!(blink_underscore(false, sgr), '_');
        assert_eq!(blink_underscore(true, sgr), '_');

        let glyph = RenderOptions::default();
        assert_eq!(blink_underscore(false, glyph), ' ');
        assert_eq!(blink_underscore(true, glyph), '_');

        // Monochrome never blinks even in `BlinkMode::GlyphToggle`.
        let mono_glyph = RenderOptions {
            video: VideoMode::Monochrome,
            blink: BlinkMode::GlyphToggle,
        };
        assert_eq!(blink_underscore(false, mono_glyph), '_');
        assert_eq!(blink_underscore(true, mono_glyph), '_');

        let mono_sgr = RenderOptions {
            video: VideoMode::Monochrome,
            blink: BlinkMode::Sgr,
        };
        assert_eq!(blink_underscore(false, mono_sgr), '_');
        assert_eq!(blink_underscore(true, mono_sgr), '_');
    }

    // ADR 0058 (amended): `BlinkMode::GlyphToggle` hides the
    // foreground glyph on ALL bit-7 cells in `VideoMode::Color` when
    // `blink_on = false` (Water `$F9`, kryptonite text `54..=61`, speed-slider
    // `#31` `$9F`), and NEVER hides any cell in `VideoMode::Monochrome`.
    #[test]
    fn glyph_toggle_blinks_all_bit_7_board_and_sidebar_cells_in_color_only_r11_1_r11_4() {
        use crate::engine::{E_WATER, Engine};
        use crate::tui::menu::{MenuMode, TitleMenu};
        use crossterm::event::{KeyCode, KeyEvent};

        let mut board = engine().board().clone();
        // Water ($F9) at (5, 1) and kryptonite text ID 54 ('A' = 65, attr 0x8F) at (6, 1).
        board.tiles[0][4] = Tile {
            element: E_WATER,
            color: 0xF9,
        };
        board.tiles[0][5] = Tile {
            element: 54,
            color: b'A',
        };
        let eng = Engine::from_board(board, info());
        let screen = ScreenBuffer::rebuild_with_sound(&eng, true);

        let color_glyph = RenderOptions {
            video: VideoMode::Color,
            blink: BlinkMode::GlyphToggle,
        };
        let on = board_lines_from_screen_with_blink(&screen, &eng, color_glyph, None, true);
        let off = board_lines_from_screen_with_blink(&screen, &eng, color_glyph, None, false);
        assert_eq!(on[0].spans[4].content, cp437_char(176).to_string());
        assert_eq!(off[0].spans[4].content, " ");
        assert_eq!(on[0].spans[5].content, "A");
        assert_eq!(off[0].spans[5].content, " ");

        // Monochrome must NOT blink Water or kryptonite text even when `blink_on = false`.
        let mono_glyph = RenderOptions {
            video: VideoMode::Monochrome,
            blink: BlinkMode::GlyphToggle,
        };
        let mono_off = board_lines_from_screen_with_blink(&screen, &eng, mono_glyph, None, false);
        assert_eq!(mono_off[0].spans[4].content, cp437_char(176).to_string());
        assert_eq!(mono_off[0].spans[5].content, "A");

        // Speed slider marker (`#31`, attr `$9F`) in sidebar blinks on `blink_on = false`.
        let mut menu = TitleMenu::new(None, "DEMO", 0);
        menu.handle_key(KeyEvent::from(KeyCode::Char('s')));
        let mut monitor_screen = ScreenBuffer::rebuild_monitor_with_sound(&eng, &menu, true);
        let mut speed_engine = engine();
        speed_engine.record_speed_slider(menu.speed());
        for event in speed_engine.take_screen_events() {
            monitor_screen.apply(event);
        }
        let sb_on = sidebar_lines_from_screen_with_blink(&monitor_screen, color_glyph, true);
        let sb_off = sidebar_lines_from_screen_with_blink(&monitor_screen, color_glyph, false);
        let marker_col = (0..SIDEBAR_WIDTH)
            .find(|&c| sb_on[22].spans[c].content == cp437_char(31).to_string())
            .expect("speed slider marker on row 22");
        assert_eq!(sb_off[22].spans[marker_col].content, " ");
        let sb_mono_off = sidebar_lines_from_screen_with_blink(&monitor_screen, mono_glyph, false);
        assert_eq!(
            sb_mono_off[22].spans[marker_col].content,
            cp437_char(31).to_string()
        );

        // Monochrome `Quit ZZT? _` stays `'_'` when `blink_on = false`.
        let mut quit_menu = TitleMenu::new(None, "DEMO", 0);
        quit_menu.handle_key(KeyEvent::from(KeyCode::Char('q')));
        assert_eq!(quit_menu.mode(), MenuMode::QuitPrompt);
        let (_, mono_quit_lines) = menu_prompt_lines(&quit_menu, mono_glyph, false).unwrap();
        assert_eq!(mono_quit_lines[0].spans[13].content, "_");
    }

    // Reference `SRC/GAME.PAS:1436` (DIV-105): the play sidebar
    // `Health:` icon draws `ElementDefs[E_PLAYER].Character` (`player_character`),
    // so flipping `player_character` to `#1` (`☺`) renders `☺` instead of `☻`.
    #[test]
    fn play_sidebar_health_icon_uses_live_player_character_r11_8() {
        let mut eng = engine();
        assert_eq!(eng.player_character(), 2);
        let before = sidebar_rows(&eng);
        assert_eq!(before[7].chars().nth(2), Some(cp437_char(2)));

        eng.state.player_character = 1;
        let after = sidebar_rows(&eng);
        assert_eq!(after[7].chars().nth(2), Some(cp437_char(1)));
    }

    // Reference `SRC/ELEMENTS.PAS:1250-1253`, `SRC/GAME.PAS:1091-1147`, `1318`:
    // after Health drops from 100 to 90 (leaving col 75 row 7 with
    // stale `$1E`), an intra-play board change redraws only the board and runs
    // `GameUpdateSidebar` without wiping the static sidebar, so col 75 row 7
    // keeps `$1E` instead of reverting to `$11`.
    #[test]
    fn board_change_preserves_stale_sidebar_1e_attribute_r11_11a() {
        let mut eng = engine();
        eng.state_mut().info.health = 100;
        let mut screen = ScreenBuffer::rebuild_with_sound(&eng, true);
        // Health "100 " occupies cols 72..=75 in `$1E`.
        assert_eq!(screen.cell(75, 7).unwrap().attribute, 0x1E);

        // Drop health to 90 and run `GameUpdateSidebar` ("90 " occupies cols 72..=74).
        eng.state_mut().info.health = 90;
        eng.state_mut().record_sidebar();
        for event in eng.take_screen_events() {
            screen.apply(event);
        }
        assert_eq!(screen.cell(75, 7).unwrap().attribute, 0x1E);

        // Intra-play board change redraws only the board (`rebuild_board_from`)
        // and applies `BoardEnter`'s `GameUpdateSidebar` — col 75 row 7 stays `$1E`!
        screen.rebuild_board_from(&eng);
        eng.state_mut().record_sidebar();
        for event in eng.take_screen_events() {
            screen.apply(event);
        }
        assert_eq!(
            screen.cell(75, 7).unwrap().attribute,
            0x1E,
            "intra-play board change must preserve stale trailing `$1E` cell at col 75 row 7 (R11-11a)"
        );
    }

    // Terminals have no standard blink query, so the allowlist is conservative:
    // only known SGR-5-capable terminals opt in, everything else keeps the
    // portable glyph toggle.
    #[test]
    fn blink_detection_defaults_to_the_glyph_toggle() {
        assert_eq!(
            BlinkMode::from_env(None, None, None),
            BlinkMode::GlyphToggle
        );
        assert_eq!(
            BlinkMode::from_env(Some("dumb"), Some("unknown"), None),
            BlinkMode::GlyphToggle
        );
        assert_eq!(
            BlinkMode::from_env(Some("xterm-256color"), None, None),
            BlinkMode::GlyphToggle
        );
    }

    #[test]
    fn blink_detection_enables_sgr_for_known_terminals() {
        assert_eq!(
            BlinkMode::from_env(Some("xterm-kitty"), None, None),
            BlinkMode::Sgr
        );
        assert_eq!(
            BlinkMode::from_env(Some("wezterm"), None, None),
            BlinkMode::Sgr
        );
        assert_eq!(
            BlinkMode::from_env(Some("rxvt-unicode-256color"), None, None),
            BlinkMode::Sgr
        );
        assert_eq!(
            BlinkMode::from_env(Some("linux"), None, None),
            BlinkMode::Sgr
        );
        assert_eq!(
            BlinkMode::from_env(Some("xterm-256color"), Some("iTerm.app"), None),
            BlinkMode::Sgr
        );
        assert_eq!(
            BlinkMode::from_env(Some("xterm-256color"), Some("WezTerm"), None),
            BlinkMode::Sgr
        );
    }

    #[test]
    fn blink_detection_keeps_known_non_blinking_terminals_on_the_glyph_toggle() {
        assert_eq!(
            BlinkMode::from_env(Some("xterm-256color"), Some("Apple_Terminal"), None),
            BlinkMode::GlyphToggle
        );
        assert_eq!(
            BlinkMode::from_env(Some("xterm-256color"), Some("vscode"), None),
            BlinkMode::GlyphToggle
        );
        assert_eq!(
            BlinkMode::from_env(Some("xterm-256color"), Some("Windows_Terminal"), None),
            BlinkMode::GlyphToggle
        );
        assert_eq!(
            BlinkMode::from_env(Some("xterm-256color"), Some("Alacritty"), None),
            BlinkMode::GlyphToggle
        );
    }

    #[test]
    fn blink_detection_honors_the_explicit_override() {
        assert_eq!(BlinkMode::from_env(None, None, Some("sgr")), BlinkMode::Sgr);
        assert_eq!(BlinkMode::from_env(None, None, Some("1")), BlinkMode::Sgr);
        assert_eq!(
            BlinkMode::from_env(Some("xterm-kitty"), None, Some("glyph")),
            BlinkMode::GlyphToggle
        );
        assert_eq!(
            BlinkMode::from_env(None, None, Some("bogus")),
            BlinkMode::GlyphToggle
        );
    }

    // Platform-gated pinning: the Windows Terminal host reports
    // `TERM=xterm-256color` but ignores SGR 5; the Linux console and kitty both
    // honor it.
    #[cfg(windows)]
    #[test]
    fn windows_terminal_keeps_the_glyph_toggle() {
        assert_eq!(
            BlinkMode::from_env(Some("xterm-256color"), Some("Windows_Terminal"), None),
            BlinkMode::GlyphToggle
        );
    }

    #[cfg(unix)]
    #[test]
    fn unix_terminals_use_sgr_when_the_allowlist_matches() {
        assert_eq!(
            BlinkMode::from_env(Some("xterm-kitty"), Some("kitty"), None),
            BlinkMode::Sgr
        );
        assert_eq!(
            BlinkMode::from_env(Some("linux"), None, None),
            BlinkMode::Sgr
        );
    }

    // Reference: the quit prompt writes `$9E` (`SRC/GAME.PAS:611-629`); with SGR
    // blink the overlay keeps the underscore in both phases and styles it with
    // `Modifier::SLOW_BLINK` instead of toggling the glyph.
    #[test]
    fn quit_prompt_uses_sgr_blink_when_the_terminal_supports_it() {
        let mut menu = TitleMenu::new(None, "DEMO", 0);
        menu.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('q'),
            crossterm::event::KeyModifiers::NONE,
        ));
        let options = RenderOptions {
            video: VideoMode::Color,
            blink: BlinkMode::Sgr,
        };
        let on = menu_prompt_lines(&menu, options, true).expect("prompt");
        let off = menu_prompt_lines(&menu, options, false).expect("prompt");
        assert_eq!(on.1[0].spans[13].content.as_ref(), "_");
        assert_eq!(off.1[0].spans[13].content.as_ref(), "_");
        assert!(
            off.1[0].spans[13]
                .style
                .add_modifier
                .contains(Modifier::SLOW_BLINK)
        );
    }

    // The portable fallback still toggles the glyph and never sets a modifier.
    #[test]
    fn quit_prompt_toggles_the_glyph_in_the_portable_fallback() {
        let mut menu = TitleMenu::new(None, "DEMO", 0);
        menu.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('q'),
            crossterm::event::KeyModifiers::NONE,
        ));
        let options = RenderOptions::default();
        let on = menu_prompt_lines(&menu, options, true).expect("prompt");
        let off = menu_prompt_lines(&menu, options, false).expect("prompt");
        assert_eq!(on.1[0].spans[13].content.as_ref(), "_");
        assert_eq!(off.1[0].spans[13].content.as_ref(), " ");
        assert!(
            !on.1[0].spans[13]
                .style
                .add_modifier
                .contains(Modifier::SLOW_BLINK)
        );
    }

    // Reference: `SidebarClearLine` fills blanks and the border with `$11`
    // (`SRC/GAME.PAS:112-115`); `GameDrawSidebar` and `GameUpdateSidebar` use
    // `$1F`/`$1E`/`$70`/`$30`/`$1B`/`$16` per segment
    // (`SRC/GAME.PAS:1090-1145`, `1422-1455`).
    #[test]
    fn play_sidebar_uses_the_reference_palette() {
        let engine = engine();
        let options = RenderOptions::default();
        let lines = sidebar_lines_with_sound_options(&engine, true, options);
        let style = |row: usize, column: usize| lines[row].spans[column].style;

        assert_eq!(style(0, 0), dos_style(options, 0x11));
        assert_eq!(style(1, 2), dos_style(options, 0x70));
        assert_eq!(style(7, 2), dos_style(options, 0x1F));
        assert_eq!(style(7, 4), dos_style(options, 0x1E));
        assert_eq!(style(7, 12), dos_style(options, 0x1E));
        // `GameUpdateSidebar` writes `numStr + ' '` (`SRC/GAME.PAS:1105-1118`).
        assert_eq!(style(7, 14), dos_style(options, 0x1E));
        assert_eq!(style(8, 2), dos_style(options, 0x1B));
        assert_eq!(style(8, 13), dos_style(options, 0x1E));
        assert_eq!(style(9, 2), dos_style(options, 0x16));
        assert_eq!(style(9, 15), dos_style(options, 0x16));
        assert_eq!(style(10, 2), dos_style(options, 0x1B));
        assert_eq!(style(12, 2), dos_style(options, 0x1F));
        assert_eq!(style(12, 12), dos_style(options, 0x19));
        // Unheld key slots are `$1F` spaces (`SRC/GAME.PAS:1126-1134`).
        assert_eq!(style(12, 13), dos_style(options, 0x1F));
        assert_eq!(style(12, 18), dos_style(options, 0x1F));
        assert_eq!(style(14, 2), dos_style(options, 0x70));
        assert_eq!(style(14, 5), dos_style(options, 0x1F));
        assert_eq!(style(15, 2), dos_style(options, 0x30));
        assert_eq!(style(15, 5), dos_style(options, 0x1F));
        assert_eq!(style(18, 7), dos_style(options, 0x30));
        assert_eq!(style(18, 12), dos_style(options, 0x1F));
        assert_eq!(style(19, 1), dos_style(options, 0x70));
        assert_eq!(style(19, 7), dos_style(options, 0x70));
        assert_eq!(style(19, 12), dos_style(options, 0x1F));
        assert_eq!(style(21, 2), dos_style(options, 0x70));
        assert_eq!(style(21, 5), dos_style(options, 0x1F));
        assert_eq!(style(22, 2), dos_style(options, 0x30));
        assert_eq!(style(22, 5), dos_style(options, 0x1F));
        assert_eq!(style(23, 2), dos_style(options, 0x70));
        assert_eq!(style(23, 5), dos_style(options, 0x1F));
    }

    // Reference: `GameDrawSidebar` writes the monitor prompt and commands with
    // `$1B`/`$1E`/`$70`/`$30`/`$1F` (`SRC/GAME.PAS:1456-1482`, `1505`).
    #[test]
    fn monitor_sidebar_uses_the_reference_palette() {
        let menu = TitleMenu::new(None, "DEMO", 0);
        let options = RenderOptions::default();
        let lines = monitor_sidebar_lines_with_options(&menu, options);
        let style = |row: usize, column: usize| lines[row].spans[column].style;

        assert_eq!(style(0, 0), dos_style(options, 0x11));
        assert_eq!(style(1, 2), dos_style(options, 0x70));
        assert_eq!(style(5, 2), dos_style(options, 0x1B));
        assert_eq!(style(7, 2), dos_style(options, 0x30));
        assert_eq!(style(7, 5), dos_style(options, 0x1E));
        assert_eq!(style(8, 9), dos_style(options, 0x1F));
        assert_eq!(style(11, 2), dos_style(options, 0x70));
        assert_eq!(style(11, 5), dos_style(options, 0x1F));
        assert_eq!(style(12, 2), dos_style(options, 0x30));
        assert_eq!(style(12, 5), dos_style(options, 0x1E));
        assert_eq!(style(13, 2), dos_style(options, 0x70));
        assert_eq!(style(13, 5), dos_style(options, 0x1E));
        assert_eq!(style(16, 2), dos_style(options, 0x30));
        assert_eq!(style(16, 5), dos_style(options, 0x1F));
        assert_eq!(style(17, 2), dos_style(options, 0x70));
        assert_eq!(style(17, 5), dos_style(options, 0x1E));
        assert_eq!(style(21, 2), dos_style(options, 0x70));
        assert_eq!(style(21, 6), dos_style(options, 0x1E));
        assert_eq!(
            style(22, 7 + menu.speed() as usize),
            dos_style(options, 0x1F)
        );
        assert_eq!(style(23, 6), dos_style(options, 0x1E));
    }

    // Reference: `SidebarPromptSlider(false, 66, 21, 'Game speed:;FS',
    // TickSpeed)` derives its end labels from the `;FS` suffix
    // (`SRC/GAME.PAS:1457`, `458-476`): `startChar + '....:....' + endChar`
    // is written at absolute column 66 on row 23. The port's sidebar starts at
    // absolute column 60, so that is local column 6.
    #[test]
    fn monitor_speed_slider_uses_the_reference_fs_end_labels() {
        let menu = TitleMenu::new(None, "DEMO", 0);
        let rows = monitor_sidebar_rows(&menu);
        assert_eq!(rows[23].chars().nth(6), Some('F'));
        assert_eq!(rows[23].chars().nth(16), Some('S'));
        assert_eq!(
            rows[23].chars().skip(6).take(11).collect::<String>(),
            "F....:....S"
        );
    }

    // Reference: `SidebarPromptYesNo` clears rows 3-5 and writes the prompt at
    // `VideoWriteText(63, 5, $1F, message)` (`SRC/GAME.PAS:611-629`).
    #[test]
    fn quit_prompt_uses_the_reference_column_and_palette() {
        let mut menu = TitleMenu::new(None, "DEMO", 0);
        menu.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('q'),
            crossterm::event::KeyModifiers::NONE,
        ));
        let options = RenderOptions::default();
        let lines = monitor_sidebar_lines_with_options(&menu, options);
        let style = |row: usize, column: usize| lines[row].spans[column].style;

        assert_eq!(lines[5].spans[3].content.as_ref(), "Q");
        assert_eq!(style(5, 3), dos_style(options, 0x1F));
        assert_eq!(style(5, 2), dos_style(options, 0x11));
        assert_eq!(lines[5].spans[13].content.as_ref(), "_");
        assert_eq!(QUIT_UNDERSCORE_ATTRIBUTE, 0x9E);
        // The portable glyph-toggle mode drops the blink bit; the underscore
        // keeps `$1E` colors (yellow on blue). SGR mode adds the modifier and
        // is pinned separately (ADR 0058).
        assert_eq!(style(5, 13).fg, Some(dos_color(14)));
        assert_eq!(style(5, 13).bg, Some(dos_color(1)));
    }

    // Reference: `GamePlayLoop` clears sidebar row 5 at the end of the monitor
    // cycle (`SRC/GAME.PAS:1600-1601`) before `GameTitleLoop` handles the key
    // (`SRC/GAME.PAS:1628-1676`). A modal blocks the loop, so the base screen
    // keeps the recorded clear; the next `GamePlayLoop` entry writes
    // `Pick a command:` again (`1503-1506`). The TUI only rebuilds the monitor
    // snapshot on that re-entry, not while the modal is open (DIV-158, ADR 0062).
    #[test]
    fn title_modals_clear_the_monitor_command_row() {
        let directory =
            std::env::temp_dir().join(format!("zzt-port-modal-sidebar-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("create temp dir");
        let world = directory.join("DEMO.ZZT");
        std::fs::write(&world, b"placeholder").expect("write world");
        std::fs::write(directory.join("ABOUT.HLP"), b"About text\r\n").expect("write ABOUT");
        let mut scores = crate::tui::high_scores::HighScoreList::default();
        scores.insert(100, "ALPHA");
        scores
            .save(&directory.join("DEMO.HI"))
            .expect("write scores");

        let mut engine = engine();
        assert!(engine.enter_monitor());
        let mut menu = TitleMenu::new(Some(&world), "DEMO", 0);
        let mut screen = ScreenBuffer::rebuild_monitor_with_sound(&engine, &menu, true);
        engine.state_mut().clear_screen_events();
        let row_five = |screen: &ScreenBuffer| {
            (0..SIDEBAR_WIDTH)
                .map(|offset| {
                    cp437_char(
                        screen
                            .cell((BOARD_WIDTH + offset) as u16, 5)
                            .expect("row five cell")
                            .glyph,
                    )
                })
                .collect::<String>()
        };
        assert!(row_five(&screen).contains("Pick a command:"));

        for key in ['w', 'a', 'h', 's'] {
            menu.handle_key(crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char(key),
                crossterm::event::KeyModifiers::NONE,
            ));
            assert_ne!(menu.mode(), MenuMode::Monitor);
            // The monitor loop exit clears row 5 before the title loop handles
            // the modal key (`SRC/GAME.PAS:1594-1601`, `1628-1676`).
            engine.suspend_monitor();
            for event in engine.take_screen_events() {
                screen.apply(event);
            }
            assert!(
                !row_five(&screen).contains("Pick a command:"),
                "mode {:?} should not show the monitor command prompt",
                menu.mode()
            );
            assert_eq!(
                row_five(&screen).chars().skip(1).collect::<String>().trim(),
                "",
                "mode {:?} row 5 should be blank",
                menu.mode()
            );
            // The modal close re-enters `GamePlayLoop`, which writes the prompt
            // again (`SRC/GAME.PAS:1503-1506`).
            menu.return_to_monitor();
            engine.refresh_monitor();
            screen = ScreenBuffer::rebuild_monitor_with_sound(&engine, &menu, true);
            engine.state_mut().clear_screen_events();
            assert!(row_five(&screen).contains("Pick a command:"));
        }
        let _ = std::fs::remove_dir_all(&directory);
    }

    // Reference: `GameUpdateSidebar` writes the debug readout with `$1E`
    // (`SRC/GAME.PAS:1142-1144`).
    #[test]
    fn debug_readout_uses_the_reference_attribute() {
        let mut engine = engine();
        engine.debug_command("+DEBUG");
        let options = RenderOptions::default();
        let lines = sidebar_lines_with_sound_options(&engine, true, options);
        assert_eq!(lines[4].spans[9].style, dos_style(options, 0x1E));
    }

    // Reference: `VideoWriteTextBW80` maps `$11` (dark foreground with a
    // color) to light gray on black (`SRC/VIDEO.PAS:174-186`).
    #[test]
    fn monochrome_sidebar_uses_the_reference_attribute_mapping() {
        let engine = engine();
        let options = RenderOptions::portable(VideoMode::Monochrome);
        let lines = sidebar_lines_with_sound_options(&engine, true, options);
        let border = lines[0].spans[0].style;
        assert_eq!(border.fg, Some(Color::Rgb(170, 170, 170)));
        assert_eq!(border.bg, Some(Color::Rgb(0, 0, 0)));

        // `$1F` is bright foreground with a background -> white on light gray.
        let label = lines[7].spans[4].style;
        assert_eq!(label.fg, Some(Color::Rgb(255, 255, 255)));
        assert_eq!(label.bg, Some(Color::Rgb(170, 170, 170)));
    }

    #[test]
    fn sidebar_is_twenty_columns_and_shows_counters() {
        let engine = engine();
        let rows = sidebar_rows(&engine);
        assert_eq!(rows.len(), BOARD_HEIGHT);
        assert!(rows.iter().all(|row| row.chars().count() == SIDEBAR_WIDTH));
        assert_eq!(rows[0].chars().next(), Some('│'));
        assert_eq!(rows[0].chars().nth(1), Some(' '));
        assert!(rows[7].contains("42"));
        assert!(rows[8].contains("7"));
        assert!(rows[11].contains("99"));
        assert_eq!(rows[12].chars().nth(12), Some('♀'));
        assert_eq!(rows[9].chars().nth(15), Some('▒'));
        assert_eq!(rows[14].chars().skip(2).take(3).collect::<String>(), " T ");
        assert_eq!(
            rows[14].chars().skip(5).take(6).collect::<String>(),
            " Torch"
        );
        assert_eq!(rows[15].chars().skip(2).take(3).collect::<String>(), " B ");
        assert_eq!(
            rows[15].chars().skip(5).take(9).collect::<String>(),
            " Be quiet"
        );
        assert_eq!(rows[16].chars().skip(2).take(3).collect::<String>(), " H ");
        assert_eq!(
            rows[16].chars().skip(5).take(5).collect::<String>(),
            " Help"
        );
        assert_eq!(
            rows[19].chars().skip(1).take(7).collect::<String>(),
            " Shift "
        );
        assert_eq!(
            rows[19].chars().skip(12).take(6).collect::<String>(),
            " Shoot"
        );
        assert_eq!(rows[21].chars().skip(2).take(3).collect::<String>(), " S ");
        assert_eq!(
            rows[21].chars().skip(5).take(10).collect::<String>(),
            " Save game"
        );
        assert!(rows[22].contains("Pause"));
        assert!(rows[23].contains("Quit"));
    }

    // Reference: `GameUpdateSidebar` writes ` Be quiet`/` Be noisy` at sidebar
    // row 15 (`GAME.PAS:1137-1140`), and `GameDrawSidebar` writes the T/B/H/S
    // hints at rows 14-21 (`GAME.PAS:1441-1454`).
    #[test]
    fn sidebar_sound_row_follows_the_sound_toggle() {
        let engine = engine();
        let quiet = sidebar_rows_with_sound(&engine, true);
        assert_eq!(
            quiet[15].chars().skip(5).take(9).collect::<String>(),
            " Be quiet"
        );
        let noisy = sidebar_rows_with_sound(&engine, false);
        assert_eq!(
            noisy[15].chars().skip(5).take(9).collect::<String>(),
            " Be noisy"
        );
        assert!(!noisy[15].contains("Be quiet"));
    }

    // Reference: `GameUpdateSidebar` writes `m<MemAvail> ` at row 4, column 69
    // only when `DebugEnabled` (`SRC/GAME.PAS:1142-1144`). The port substitutes
    // the free stat slots for Turbo Pascal's heap figure
    // (`SRC/GAMEVARS.PAS:30`, `SRC/GAME.PAS:898-900`).
    #[test]
    fn sidebar_shows_the_debug_stat_capacity_readout() {
        let mut engine = engine();
        assert!(!sidebar_rows(&engine)[4].contains('m'));

        engine.debug_command("+DEBUG");
        let rows = sidebar_rows(&engine);
        assert_eq!(rows[4].chars().skip(9).take(5).collect::<String>(), "m149 ");

        engine.debug_command("-DEBUG");
        assert!(!sidebar_rows(&engine)[4].contains('m'));
    }

    // Reference: `DebugEnabled` is refreshed only by `GameDebugPrompt`
    // (`SRC/GAME.PAS:1380`), so a world/OOP `DEBUG` flag alone does not show
    // the readout until the prompt runs.
    #[test]
    fn a_world_debug_flag_alone_does_not_show_the_readout() {
        let mut engine = engine();
        engine.set_flag("DEBUG");
        assert!(!engine.debug_enabled());
        assert!(!sidebar_rows(&engine)[4].contains('m'));

        engine.debug_command("");
        assert!(engine.debug_enabled());
        assert!(sidebar_rows(&engine)[4].contains('m'));
    }

    #[test]
    fn sidebar_clamps_health_and_handles_extreme_counters() {
        let mut engine = engine();
        engine.state_mut().info.health = -5;
        engine.state_mut().info.torch_ticks = i16::MAX;
        engine.state_mut().info.board_time_sec = i16::MIN;

        let rows = sidebar_rows(&engine);
        assert_eq!(rows[7].chars().nth(12), Some('0'));
        assert_eq!(rows[6].chars().nth(12), Some('3'));
    }

    #[test]
    fn message_line_is_highlighted() {
        let line = message_line("Ouch!");
        assert_eq!(line.spans.len(), 1);
        assert_eq!(line.spans[0].content.as_ref(), "Ouch!");
        assert_eq!(line.spans[0].style.fg, Some(dos_color(0)));
        assert_eq!(line.spans[0].style.bg, Some(dos_color(14)));
    }

    // Reference: `VideoWriteTextBW80` maps a bright foreground with no
    // background to white on black, bright with a background to white on light
    // gray, dark with a nonzero color to light gray on black, and black to
    // black on light gray (`SRC/VIDEO.PAS:174-186`).
    #[test]
    fn bw_attribute_follows_the_reference_rules() {
        assert_eq!(bw_attribute(0x0F), 0x0F);
        assert_eq!(bw_attribute(0x1F), 0x7F);
        assert_eq!(bw_attribute(0x0E), 0x0F);
        assert_eq!(bw_attribute(0x0A), 0x0F);
        assert_eq!(bw_attribute(0x07), 0x07);
        assert_eq!(bw_attribute(0x00), 0x70);
        assert_eq!(bw_attribute(0x0B), 0x0F);
        assert_eq!(bw_attribute(0xE0), 0x70);
        assert_eq!(bw_attribute(0x70), 0x70);
    }

    // ADR 0030: DOS grayscale is black `0`, light gray `170`, white `255`.
    #[test]
    fn monochrome_styles_use_dos_grayscale() {
        let options = RenderOptions::portable(VideoMode::Monochrome);
        let white_on_black = dos_style(options, 0x0F);
        assert_eq!(white_on_black.fg, Some(Color::Rgb(255, 255, 255)));
        assert_eq!(white_on_black.bg, Some(Color::Rgb(0, 0, 0)));

        let white_on_gray = dos_style(options, 0x1F);
        assert_eq!(white_on_gray.fg, Some(Color::Rgb(255, 255, 255)));
        assert_eq!(white_on_gray.bg, Some(Color::Rgb(170, 170, 170)));

        let gray_on_black = dos_style(options, 0x07);
        assert_eq!(gray_on_black.fg, Some(Color::Rgb(170, 170, 170)));
        assert_eq!(gray_on_black.bg, Some(Color::Rgb(0, 0, 0)));

        let black_on_gray = dos_style(options, 0x00);
        assert_eq!(black_on_gray.fg, Some(Color::Rgb(0, 0, 0)));
        assert_eq!(black_on_gray.bg, Some(Color::Rgb(170, 170, 170)));

        // `TextBackground(Yellow)` is attribute `$E0`: black foreground, so the
        // reference mapping turns it into black on light gray.
        let message = message_line_with_options("Ouch!", options);
        assert_eq!(message.spans[0].style.fg, Some(Color::Rgb(0, 0, 0)));
        assert_eq!(message.spans[0].style.bg, Some(Color::Rgb(170, 170, 170)));
    }

    // ADR 0030: color mode keeps the CGA palette for the same attributes.
    #[test]
    fn color_styles_keep_the_cga_palette() {
        let options = RenderOptions::default();
        let style = dos_style(options, 0x1F);
        assert_eq!(style.fg, Some(dos_color(15)));
        assert_eq!(style.bg, Some(dos_color(1)));
    }

    #[test]
    fn pause_status_line_uses_white_on_blue() {
        let line = status_line("Pausing...");
        assert_eq!(line.spans[0].content.as_ref(), "Pausing...");
        assert_eq!(line.spans[0].style.fg, Some(dos_color(15)));
        assert_eq!(line.spans[0].style.bg, Some(dos_color(1)));
    }

    #[test]
    fn text_window_lines_preserve_content() {
        let lines = text_window_lines(&["First".to_string(), "Second".to_string()]);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].spans[0].content.as_ref(), "First");
        assert_eq!(lines[1].spans[0].content.as_ref(), "Second");
    }

    // Reference: `TextWindowDrawLine` writes text-window content with `$1E`
    // (`TXTWIND.PAS:155-186`), covering high-score and name-entry windows.
    #[test]
    fn text_window_content_uses_yellow_on_blue() {
        let lines = text_window_lines(&["Score  Name".to_string()]);
        assert_eq!(lines[0].spans[0].style.fg, Some(dos_color(14)));
        assert_eq!(lines[0].spans[0].style.bg, Some(dos_color(1)));

        let options = RenderOptions::portable(VideoMode::Monochrome);
        let lines = text_window_lines_with_options(&["Score  Name".to_string()], options);
        // `$1E` is bright foreground with a background -> white on light gray.
        assert_eq!(lines[0].spans[0].style.fg, Some(Color::Rgb(255, 255, 255)));
        assert_eq!(lines[0].spans[0].style.bg, Some(Color::Rgb(170, 170, 170)));
    }

    // Reference: SRC/GAME.PAS:371-376 BoardDrawTile hides tiles in dark rooms
    // unless the element is VisibleInDark or a burning torch covers them.
    #[test]
    fn dark_board_hides_tiles_until_a_torch_lights_them() {
        let mut engine = engine();
        engine.state_mut().board.info.is_dark = true;
        engine.state_mut().info.torch_ticks = 0;

        assert_eq!(tile_glyph(&engine, 1, 0), cp437_char(176));
        let style = tile_style(&engine, 1, 0);
        assert_eq!(style.fg, Some(dos_color(7)));
        assert_eq!(style.bg, Some(dos_color(0)));

        engine.state_mut().info.torch_ticks = TORCH_DURATION;
        assert_eq!(tile_glyph(&engine, 1, 0), 'O');
        let style = tile_style(&engine, 1, 0);
        assert_eq!(style.fg, Some(dos_color(15)));
        assert_eq!(style.bg, Some(dos_color(0)));
        assert_eq!(tile_glyph(&engine, 9, 9), cp437_char(176));
    }

    // Reference: SRC/ELEMENTS.PAS:1723-1725 InitElementDefs sets
    // VisibleInDark for torches; SRC/GAME.PAS:371-373 keeps them drawn.
    #[test]
    fn visible_in_dark_elements_stay_drawn() {
        let mut engine = engine();
        engine.state_mut().board.info.is_dark = true;
        engine.state_mut().info.torch_ticks = 0;
        engine.state_mut().board.tiles[4][4] = Tile {
            element: crate::engine::E_TORCH,
            color: 0x06,
        };

        assert_eq!(tile_glyph(&engine, 4, 4), cp437_char(157));
    }

    // Reference: SRC/GAME.PAS:1119-1127 GameUpdateSidebar fills the torch
    // gauge from TorchTicks * 5 div TORCH_DURATION.
    #[test]
    fn sidebar_torch_gauge_follows_the_reference_fill() {
        let mut engine = engine();

        engine.state_mut().info.torch_ticks = 160;
        let rows = sidebar_rows(&engine);
        assert_eq!(rows[9].chars().skip(15).take(4).collect::<String>(), "▒▒▒░");
        let cells = sidebar_cells_with_sound(&engine, true);
        for cell in &cells[9][15..19] {
            assert_eq!(cell.1, 0x16);
        }

        engine.state_mut().info.torch_ticks = 40;
        let rows = sidebar_rows(&engine);
        assert_eq!(rows[9].chars().skip(15).take(4).collect::<String>(), "░░░░");
        let cells = sidebar_cells_with_sound(&engine, true);
        for cell in &cells[9][15..19] {
            assert_eq!(cell.1, 0x16);
        }

        engine.state_mut().info.torch_ticks = 0;
        let rows = sidebar_rows(&engine);
        assert_eq!(rows[9].chars().skip(15).take(4).collect::<String>(), "    ");
        // Reference: the empty gauge is still four `$16` spaces, not the
        // sidebar background (`GAME.PAS:1119-1121`).
        let cells = sidebar_cells_with_sound(&engine, true);
        for cell in &cells[9][15..19] {
            assert_eq!(*cell, (' ', 0x16));
        }

        // Reference: only `TorchTicks = 0` takes the empty branch; a negative
        // value falls through to the `#176` shade cells (`GAME.PAS:1119-1127`).
        engine.state_mut().info.torch_ticks = -10;
        let rows = sidebar_rows(&engine);
        assert_eq!(rows[9].chars().skip(15).take(4).collect::<String>(), "░░░░");
        let cells = sidebar_cells_with_sound(&engine, true);
        for cell in &cells[9][15..19] {
            assert_eq!(cell.1, 0x16);
        }
    }

    // Reference: `GameUpdateSidebar` guards the `m<MemAvail> ` readout with
    // `GameStateElement = E_PLAYER` (`GAME.PAS:1096`, `1142-1145`); with no
    // notice, the monitor sidebar leaves row 4 blank.
    #[test]
    fn monitor_sidebar_does_not_show_the_debug_readout() {
        let menu = TitleMenu::new(None, "DEMO", 0);
        let rows = monitor_sidebar_rows(&menu);
        assert!(rows[4].chars().skip(1).all(|character| character == ' '));
    }

    // Reference: the monitor sidebar draws `Pick a command:`, the command
    // keys, and the speed slider at rows 21-23 (`GAME.PAS:1456-1482`, 458-499).
    #[test]
    fn monitor_sidebar_shows_the_reference_commands_and_speed_slider() {
        let mut menu = TitleMenu::new(None, "Untitled", 0);
        let rows = monitor_sidebar_rows(&menu);
        assert_eq!(
            rows[5].chars().skip(2).take(15).collect::<String>(),
            "Pick a command:"
        );
        assert_eq!(rows[7].chars().skip(2).take(3).collect::<String>(), " W ");
        assert_eq!(
            rows[7].chars().skip(5).take(7).collect::<String>(),
            " World:"
        );
        assert_eq!(
            rows[8].chars().skip(9).take(8).collect::<String>(),
            "Untitled"
        );
        assert_eq!(
            rows[21].chars().skip(6).take(11).collect::<String>(),
            "Game speed:"
        );
        assert_eq!(
            rows[23].chars().skip(6).take(11).collect::<String>(),
            "F....:....S"
        );
        assert_eq!(
            rows[22].chars().nth(7 + menu.speed() as usize),
            Some(cp437_char(31))
        );

        // The reference title menu has no `C` Configure command; the port
        // exposes the configuration screen only through `--configure`.
        assert!(!rows[19].contains("Configure"));
        // The blank `WorldCreate` fallback is a loaded world, so `E` is shown
        // whenever `EditorEnabled` (`SRC/GAME.PAS:1478-1481`).
        assert!(rows[18].contains("Board Editor"));
        menu.set_world(Some(std::path::Path::new("DEMO.ZZT")), "DEMO", 0);
        let rows = monitor_sidebar_rows(&menu);
        assert!(rows[18].contains("Board Editor"));

        // Reference: `EditorEnabled := false` hides the command
        // (`ZZT.PAS:73-76`, `GAME.PAS:1478-1481`).
        menu.set_editor_enabled(false);
        let rows = monitor_sidebar_rows(&menu);
        assert!(!rows[18].contains("Board Editor"));
        menu.set_editor_enabled(true);

        // `SidebarPromptYesNo` writes the quit prompt on sidebar row 5
        // (`GAME.PAS:611-629`).
        menu.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('q'),
            crossterm::event::KeyModifiers::NONE,
        ));
        let rows = monitor_sidebar_rows(&menu);
        assert!(rows[5].contains("Quit ZZT? _"));
    }

    // Reference: `BoardDrawTile` writes every board cell from live state when
    // the screen is redrawn (`SRC/GAME.PAS:366-399`), and `GameUpdateSidebar`
    // fills the 20-column sidebar (`SRC/GAME.PAS:1091-1147`). A rebuild must
    // initialize all 80x25 base-screen cells (ADR 0062). The literal
    // expectations pin the reference glyph/attribute pairs instead of
    // re-deriving them with `board_cell`.
    #[test]
    fn screen_buffer_rebuild_initializes_every_cell() {
        let engine = engine();
        let screen = ScreenBuffer::rebuild(&engine);
        for y in 0..SCREEN_HEIGHT {
            for x in 0..SCREEN_WIDTH {
                assert!(
                    screen.cell(x as u16, y as u16).is_some(),
                    "cell ({x}, {y}) is initialized"
                );
            }
        }
        assert_eq!(screen.cell(SCREEN_WIDTH as u16, 0), None);
        assert_eq!(screen.cell(0, SCREEN_HEIGHT as u16), None);

        // Player, object, solid, colored text, fake, white text, and empty.
        let expected = [
            (0, 0, 2, 0x1F, false, false),
            (1, 0, b'O', 0x0F, false, false),
            (2, 0, 219, 0x07, false, false),
            (3, 0, b'Z', 0x1F, true, false),
            (4, 0, 178, 0x07, false, false),
            (5, 0, b'W', 0x0F, true, true),
            (6, 0, b' ', 0x0F, false, false),
        ];
        for (x, y, glyph, attribute, text, text_white) in expected {
            assert_eq!(
                screen.cell(x, y),
                Some(CellAppearance {
                    glyph,
                    attribute,
                    text,
                    text_white,
                }),
                "cell ({x}, {y})"
            );
        }
    }

    // Reference: `GameUpdateSidebar` writes the sidebar columns 61-80
    // (`SRC/GAME.PAS:1091-1147`). The Phase 1 rebuild initializes those cells
    // from the live sidebar layout so a later comparison harness has a full
    // base screen (ADR 0062).
    #[test]
    fn screen_buffer_rebuild_fills_the_sidebar_from_live_state() {
        let screen = ScreenBuffer::rebuild(&engine());
        // The reference border is `#179` in `$11` at column 61.
        assert_eq!(
            screen.cell(BOARD_WIDTH as u16, 0),
            Some(CellAppearance {
                glyph: 179,
                attribute: 0x11,
                text: false,
                text_white: false,
            })
        );
        // Row 8 (0-based 7): ` Health:` starts at local column 4.
        assert_eq!(
            screen.cell((BOARD_WIDTH + 5) as u16, 7).unwrap().glyph,
            b'H'
        );
        assert_eq!(
            screen.cell((BOARD_WIDTH + 5) as u16, 7).unwrap().attribute,
            0x1E
        );
        // The health value `42 ` starts at local column 12.
        assert_eq!(
            screen.cell((BOARD_WIDTH + 12) as u16, 7).unwrap().glyph,
            b'4'
        );
        assert_eq!(
            screen.cell((BOARD_WIDTH + 13) as u16, 7).unwrap().glyph,
            b'2'
        );
        // Row 9 (0-based 8): ammo `7  ` starts at local column 12.
        assert_eq!(
            screen.cell((BOARD_WIDTH + 12) as u16, 8).unwrap().glyph,
            b'7'
        );
    }

    // Reference: the monitor sidebar is `GameDrawSidebar`'s monitor branch
    // (`SRC/GAME.PAS:1456-1482`) plus `Pick a command:` on row 5
    // (`1503-1506`). The buffer snapshot keeps the static rows and leaves the
    // quit prompt/notice overlays out (ADR 0062).
    #[test]
    fn screen_buffer_rebuild_monitor_fills_the_monitor_sidebar() {
        let mut engine = engine();
        assert!(engine.enter_monitor());
        let mut menu = TitleMenu::new(None, "DEMO", 0);
        let mut screen = ScreenBuffer::rebuild_monitor_with_sound(&engine, &menu, true);
        engine.state_mut().clear_screen_events();

        // Header rows and the monitor entry prompt.
        assert_eq!(
            screen.cell(BOARD_WIDTH as u16, 0).expect("border").glyph,
            179
        );
        assert_eq!(
            screen
                .cell((BOARD_WIDTH + 2) as u16, 5)
                .expect("prompt")
                .glyph,
            b'P'
        );
        assert_eq!(
            screen
                .cell((BOARD_WIDTH + 2) as u16, 5)
                .expect("prompt")
                .attribute,
            0x1B
        );
        // ` W ` starts at local column 2 and the world name at local column 9
        // on row 8 (0-based 7).
        assert_eq!(
            screen.cell((BOARD_WIDTH + 3) as u16, 7).expect("W").glyph,
            b'W'
        );
        assert_eq!(
            screen
                .cell((BOARD_WIDTH + 9) as u16, 8)
                .expect("name")
                .glyph,
            b'D'
        );
        // The speed slider cursor sits at `7 + TickSpeed` on row 23 (0-based 22).
        let cursor = 7 + menu.speed() as u16;
        assert_eq!(
            screen
                .cell((BOARD_WIDTH as u16) + cursor, 22)
                .expect("slider")
                .glyph,
            31
        );
        // The play sidebar's health label is replaced by the monitor rows.
        assert_eq!(
            screen.cell((BOARD_WIDTH + 4) as u16, 7).expect("gap").glyph,
            b' '
        );

        // A quit prompt is an overlay. The monitor loop exits first and records
        // `SidebarClearLine(5)` (`SRC/GAME.PAS:1600-1601`); the TUI does not
        // rebuild the base screen while the modal is open (DIV-158, ADR 0062).
        menu.handle_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('q'),
            crossterm::event::KeyModifiers::NONE,
        ));
        engine.suspend_monitor();
        for event in engine.take_screen_events() {
            screen.apply(event);
        }
        assert_eq!(
            screen
                .cell((BOARD_WIDTH + 2) as u16, 5)
                .expect("row 5")
                .glyph,
            b' '
        );
        assert_eq!(
            screen
                .cell((BOARD_WIDTH + 2) as u16, 5)
                .expect("row 5")
                .attribute,
            0x11
        );
    }

    // Reference: `BoardDrawTile` checks darkness before the text branch
    // (`SRC/GAME.PAS:371-392`), so a colored text tile in a dark room draws the
    // `$07` block, not its text attribute.
    #[test]
    fn dark_board_hides_colored_text() {
        let mut engine = engine();
        engine.state_mut().board.info.is_dark = true;
        engine.state_mut().info.torch_ticks = 0;
        // (3, 0) is `E_TEXT_MIN` with color `b'Z'` in `engine()`.
        assert_eq!(tile_glyph(&engine, 3, 0), cp437_char(176));
        assert_eq!(
            tile_style(&engine, 3, 0),
            dos_style(RenderOptions::default(), 0x07)
        );
    }

    // Reference: a rebuild draws every cell from the current `CurrentTick`
    // (`SRC/GAME.PAS:366-399`). The trace harness rebuilds after pinning the
    // tick, so a dynamic draw proc must use the pinned phase rather than the
    // pre-pin transition draw.
    #[test]
    fn screen_buffer_rebuild_uses_the_current_tick_for_dynamic_glyphs() {
        let mut engine = engine();
        engine.state_mut().board.tiles[0][7] = Tile {
            element: E_SPINNING_GUN,
            color: 0x0F,
        };
        engine.state_mut().tick = 0;
        let tick0 = ScreenBuffer::rebuild(&engine);
        assert_eq!(tick0.cell(7, 0).expect("gun").glyph, 24);

        engine.state_mut().tick = 28;
        let tick28 = ScreenBuffer::rebuild(&engine);
        assert_eq!(tick28.cell(7, 0).expect("gun").glyph, 25);
    }

    // Reference: the buffer stores the appearance at draw time; a later state
    // change that records no draw does not change it (`SRC/GAME.PAS:1175`,
    // ADR 0061).
    #[test]
    fn screen_buffer_keeps_a_recorded_draw_across_an_undrawn_mutation() {
        let mut engine = engine();
        let mut screen = ScreenBuffer::rebuild(&engine);
        let (x, y) = engine.player_position();
        engine.state_mut().record_draw(x, y);
        let event = engine.take_screen_events().pop().expect("recorded draw");
        screen.apply(event);
        assert_eq!(screen.cell(0, 0).unwrap().attribute, 0x1F);

        // An undrawn mutation must not change the buffer.
        engine.state_mut().board.tiles[0][0].color = 0x7F;
        assert_eq!(screen.cell(0, 0).unwrap().attribute, 0x1F);

        // A later draw captures the new appearance.
        engine.state_mut().record_draw(x, y);
        let event = engine.take_screen_events().pop().expect("recorded draw");
        screen.apply(event);
        assert_eq!(screen.cell(0, 0).unwrap().attribute, 0x7F);
    }

    // Reference: `TextWindowDrawOpen` saves rows 3-21 x columns 5-54
    // (`SRC/TXTWIND.PAS:108-127`, save at `114`), and `TextWindowDrawClose`
    // restores exactly that region (`129-145`, restore at `139-142`). Cells
    // outside it are not part of the snapshot.
    #[test]
    fn board_snapshot_covers_the_reference_text_window_region() {
        let screen = ScreenBuffer::rebuild(&engine());
        let snapshot = screen.save_board();
        let marker = CellAppearance {
            glyph: b'X',
            attribute: 0x4E,
            text: false,
            text_white: false,
        };
        let mut mutated = screen.clone();
        let inside = [(5, 3), (54, 3), (5, 21), (54, 21), (10, 10)];
        let outside = [(4, 10), (55, 10), (10, 2), (10, 22), (0, 0)];
        for (x, y) in inside.into_iter().chain(outside) {
            mutated.apply(ScreenEvent {
                x,
                y,
                appearance: marker,
            });
        }
        mutated.restore_board(&snapshot);

        for (x, y) in inside {
            assert_eq!(
                mutated.cell(x as u16, y as u16),
                screen.cell(x as u16, y as u16),
                "({x}, {y}) is inside the saved region"
            );
        }
        for (x, y) in outside {
            assert_eq!(
                mutated.cell(x as u16, y as u16),
                Some(marker),
                "({x}, {y}) is outside rows 3-21 x columns 5-54"
            );
        }
    }

    // A screen write outside the 80x25 base screen has no cell to update
    // (`SRC/GAME.PAS:366`, `SRC/VIDEO.PAS:354-369`), including a write to the
    // sidebar edge or one row below the message row.
    #[test]
    fn screen_buffer_apply_ignores_out_of_screen_events() {
        let mut screen = ScreenBuffer::rebuild(&engine());
        let before = screen.cell(0, 0);
        for (x, y) in [(80, 0), (0, 25), (255, 255)] {
            screen.apply(ScreenEvent {
                x,
                y,
                appearance: CellAppearance {
                    glyph: b'X',
                    attribute: 0x4F,
                    text: false,
                    text_white: false,
                },
            });
        }
        assert_eq!(screen.cell(0, 0), before);
    }

    // Reference: a sidebar write is a base-screen event at 0-based screen
    // coordinates (`SRC/GAME.PAS:1091-1147`). The buffer applies it to the
    // sidebar region and leaves the board untouched (ADR 0062).
    #[test]
    fn screen_buffer_applies_a_sidebar_write() {
        let mut screen = ScreenBuffer::rebuild(&engine());
        let before = screen.cell(0, 0);
        screen.apply(ScreenEvent {
            x: (BOARD_WIDTH + 4) as u8,
            y: 7,
            appearance: CellAppearance {
                glyph: b'X',
                attribute: 0x4F,
                text: false,
                text_white: false,
            },
        });
        assert_eq!(
            screen.cell((BOARD_WIDTH + 4) as u16, 7),
            Some(CellAppearance {
                glyph: b'X',
                attribute: 0x4F,
                text: false,
                text_white: false,
            })
        );
        assert_eq!(screen.cell(0, 0), before);
    }

    // Reference: the renderer draws the sidebar from the stored base-screen
    // cells (`SRC/GAME.PAS:1091-1147`, ADR 0062), not from live state. A
    // recorded write survives an undrawn counter change.
    #[test]
    fn sidebar_lines_from_screen_reads_the_buffer() {
        let mut screen = ScreenBuffer::rebuild(&engine());
        screen.apply(ScreenEvent {
            x: (BOARD_WIDTH + 12) as u8,
            y: 7,
            appearance: CellAppearance {
                glyph: b'9',
                attribute: 0x1E,
                text: false,
                text_white: false,
            },
        });
        let options = RenderOptions::default();
        let lines = sidebar_lines_from_screen(&screen, options);
        assert_eq!(lines.len(), SCREEN_HEIGHT);
        let row = &lines[7];
        assert_eq!(row.spans[12].content.as_ref(), "9");
        assert_eq!(row.spans[12].style, dos_style(options, 0x1E));
        // The live health is 100 in this engine; the recorded write wins.
        let text: String = row.spans.iter().map(|span| span.content.as_ref()).collect();
        assert!(text.contains("Health:9"), "row={text:?}");
    }

    // `TextWindowDrawOpen` copies the saved board into the window area before
    // growing the frame, and `TextWindowDrawClose` restores rows as it shrinks
    // (`SRC/TXTWIND.PAS:108-145`). A transparent grid cell must leave the
    // buffer cell alone so the board shows through.
    #[test]
    fn window_reveal_leaves_unrevealed_cells_untouched() {
        use ratatui::buffer::Buffer;
        use ratatui::layout::Rect;

        let mut buffer = Buffer::empty(Rect::new(0, 0, 20, 5));
        buffer.set_string(2, 1, "BOARD", Style::default());
        let cells = vec![
            vec![
                ('A', 0x0F),
                (crate::tui::text_window::TRANSPARENT, 0),
                ('B', 0x0F),
                (crate::tui::text_window::TRANSPARENT, 0),
            ],
            vec![(crate::tui::text_window::TRANSPARENT, 0); 4],
        ];

        draw_window_cells(&mut buffer, (2, 1), &cells, RenderOptions::default());

        let row: String = (2..7).map(|x| buffer[(x, 1)].symbol()).collect();
        assert_eq!(
            row, "AOBRD",
            "transparent cells keep the saved board; drawn cells overwrite it"
        );
    }

    // Reference `SRC/ZZT.PAS:158, 164`, `SRC/VIDEO.PAS:348-377`,
    // `SRC/GAME.PAS:1485-1509`: `JustStarted` opens `About ZZT...` over the
    // `VideoInstall(80, Blue)` + `ClrScr` solid-blue backdrop and the sidebar
    // before `Pick a command:` (`1505`) or `TransitionDrawBoardChange` (`1509`)
    // draws the board (no yellow `WorldCreate` border). Monochrome clears to
    // black (`$07`).
    #[test]
    fn startup_screen_uses_solid_blue_backdrop_and_omits_pick_a_command() {
        let menu = TitleMenu::new(None, "", 0);
        let screen = ScreenBuffer::rebuild_startup(&menu);

        for y in 0..BOARD_HEIGHT as u16 {
            for x in 0..BOARD_WIDTH as u16 {
                let cell = screen.cell(x, y).expect("board cell");
                assert_eq!(cell.glyph, b' ', "board ({x},{y}) must be blank");
                assert_eq!(cell.attribute, 0x17, "board ({x},{y}) must be blue $17");
            }
        }

        // Color mode renders solid CGA blue; monochrome renders solid black.
        let color_style = dos_style(RenderOptions::portable(VideoMode::Color), 0x17);
        assert_eq!(color_style.bg, Some(Color::Rgb(0, 0, 170)));
        let mono_style = dos_style(RenderOptions::portable(VideoMode::Monochrome), 0x17);
        assert_eq!(mono_style.bg, Some(Color::Rgb(0, 0, 0)));

        // Sidebar row 5 (`Pick a command:`) is still blank before `JustStarted`
        // finishes, while `W World: Untitled` and commands are present.
        let row5: String = (BOARD_WIDTH as u16 + 1..SCREEN_WIDTH as u16)
            .map(|x| cp437_char(screen.cell(x, 5).unwrap().glyph))
            .collect();
        assert!(row5.trim().is_empty(), "row 5 must be blank, got {row5:?}");
        let row8: String = (BOARD_WIDTH as u16..SCREEN_WIDTH as u16)
            .map(|x| cp437_char(screen.cell(x, 8).unwrap().glyph))
            .collect();
        assert!(
            row8.contains("Untitled"),
            "row 8 must show Untitled: {row8:?}"
        );
    }
}
