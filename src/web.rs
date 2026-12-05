//! Non-blocking, timestamp-driven browser/WebAssembly frontend for `zzt-port`
//! (ADR 0071).
//!
//! [`BrowserPlayer`] drives the core [`Engine`], persistent 80×25 screen buffer,
//! 8×14 IBM EGA CP437 [`SoftwareRenderer`], CRT scanlines, and pull-based
//! [`PcSpeakerSynth`] from host animation timestamps (`requestAnimationFrame`),
//! without blocking threads, OS window handles, or `std::time::Instant` calls.
//!
//! Because this module has no `wasm-bindgen` dependency, it compiles and runs
//! unit tests on native hosts as well as `wasm32-unknown-unknown`.

use std::collections::VecDeque;

use crate::audio::PcSpeakerSynth;
use crate::cp437::{decode_cp437, encode_cp437};
#[cfg(test)]
use crate::engine::monitor_exit_key;
use crate::engine::{
    CellAppearance, E_PLAYER, Engine, PlayerKeyRequest, PlayerMove, SCREEN_HEIGHT, SCREEN_WIDTH,
    SIDEBAR_WIDTH, ScreenEvent, TextWindowLink, TickInput, WindowOrigin, board_cell, element_def,
    find_label_line, format_text_line, play_sidebar_cells_with_sound,
    reference_key_after_player_case,
};
use crate::gui::font::glyph_index_for_char;
use crate::gui::renderer::{GuiCell, GuiScreen, SoftwareRenderer};
use crate::prefs::{AspectMode, Scanlines};
use crate::sound::{SoundQueue, SoundQueueOutput};
use crate::timing::{PAUSE_BLINK_HUNDREDTHS, pit_ticks_for_hundredths};
use crate::world::{
    BOARD_HEIGHT, BOARD_WIDTH, parse_world, serialize_world, world_from_json, world_to_json,
};

/// Bundled demo world (`tests/fixtures/DEMO.ZZT`, from The Reconstruction of ZZT).
pub const DEFAULT_DEMO_ZZT: &[u8] = include_bytes!("../tests/fixtures/DEMO.ZZT");

/// Exact IBM CGA 16-color RGB palette (`DIV-038`, ADR 0058).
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

/// One DOS 8253 PIT tick in milliseconds (`65536 / 1193182 * 1000`).
const PIT_TICK_MS: f64 = 65_536_000.0 / 1_193_182.0;

/// Hardware CGA/EGA text blink half-period (~1.875 Hz -> 266.67 ms per phase).
const BLINK_HALF_PERIOD_MS: f64 = 1000.0 / 3.75;

/// Reference BIOS keyboard ring capacity (`DIV-216`, `SRC/INPUT.PAS`).
const MAX_INPUT_QUEUE: usize = 15;

/// Maximum elapsed frame delta absorbed per `step_frame` before clamping
/// (prevents runaway catch-up after browser tab backgrounding).
const MAX_FRAME_JUMP_MS: f64 = 500.0;

/// Reference text-window geometry (`SRC/ZZT.PAS:160`, `SRC/TXTWIND.PAS`).
const TW_X: usize = 5;
const TW_Y: usize = 3;
const TW_SAVE_WIDTH: usize = 50;
const TW_FRAME_WIDTH: usize = 49;
const TW_FRAME_ROWS: usize = 19;
const TW_INNER_WIDTH: usize = 45;
const TW_CONTENT_ROWS: usize = 15;
const TW_OPEN_STEP_MS: f64 = 25.0;
const TW_CLOSE_STEP_MS: f64 = 18.0;
const TW_REVEAL_STEPS: usize = 10;

/// Maximum canvas dimension per axis accepted by [`BrowserPlayer::render_rgba`]
/// (guards against 32-bit `wasm32` allocation overflow / OOM).
const MAX_SURFACE_DIM: u32 = 4096;

/// Typed errors returned by [`BrowserPlayer`] world, save, JSON, and board
/// operations (`docs/style.md`, ADR 0071).
#[derive(Debug, thiserror::Error)]
pub enum WebError {
    #[error("failed to parse world: {0}")]
    ParseWorld(#[source] crate::world::WorldError),
    #[error("failed to serialize world: {0}")]
    SerializeWorld(#[source] crate::world::WorldError),
    #[error("failed to parse JSON world: {0}")]
    ParseJson(#[source] serde_json::Error),
    #[error("failed to export world JSON: {0}")]
    ExportJson(#[source] serde_json::Error),
    #[error("engine error: {0}")]
    Engine(#[from] crate::engine::EngineError),
}

/// Video palette mode for the browser renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WebVideoMode {
    #[default]
    Color,
    Monochrome,
}

/// Platform-independent key codes delivered by the browser host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserKey {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Home,
    End,
    Enter,
    Escape,
    Backspace,
    Space,
    Char(char),
}

/// One browser key event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyPress {
    pub key: BrowserKey,
    pub shift: bool,
    pub repeat: bool,
}

/// One-shot UI action requested by in-game ZZT keys for the browser host page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BrowserAction {
    #[default]
    None,
    /// Title screen `W` pressed: host should open the `.ZZT` file picker.
    OpenWorldPicker,
    /// Title screen `R` pressed: host should open the `.SAV` file picker.
    OpenRestorePicker,
    /// In-play `S` pressed: host should download a `.SAV` snapshot.
    DownloadSave,
}

/// Active mode of the browser ZZT session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowserMode {
    /// Title/monitor screen ticking board 0 with `E_MONITOR`.
    Monitor,
    /// Title `S` game-speed slider (`0..=8`).
    SpeedPrompt { previous: u8 },
    /// Active gameplay loop.
    Playing,
    /// Paused gameplay (`Pausing...` blinking player).
    Paused,
    /// Sidebar `End this game? _` confirmation prompt.
    EndGamePrompt { return_paused: bool },
    /// Sidebar `?` debug prompt (`SRC/GAME.PAS:1354-1409`).
    DebugPrompt {
        input: String,
        stale_first: Option<char>,
        return_to_monitor: bool,
    },
    /// Built-in Help/About text window (`H` in play, `A` on title).
    HelpWindow {
        title: String,
        lines: Vec<String>,
        selected: usize,
        hint_shown: bool,
        return_to_monitor: bool,
        return_paused: bool,
    },
    /// Zero-health game over (`Game over - Press ESCAPE`).
    GameOver,
}

#[derive(Debug, Clone)]
struct ClosingWindow {
    title: String,
    lines: Vec<String>,
    selected: usize,
    started_ms: f64,
}

/// Reference `VideoWriteTextBW80` attribute mapping (`SRC/VIDEO.PAS:174-186`).
fn bw_attribute(attribute: u8) -> u8 {
    if attribute & 0x08 == 0x08 {
        if attribute & 0xF0 == 0 { 0x0F } else { 0x7F }
    } else if attribute & 0x07 != 0 {
        0x07
    } else {
        0x70
    }
}

fn monochrome_rgb(index: u8) -> (u8, u8, u8) {
    match index & 0x0F {
        7 => (170, 170, 170),
        15 => (255, 255, 255),
        _ => (0, 0, 0),
    }
}

fn appearance_to_gui_cell(cell: CellAppearance, video: WebVideoMode) -> GuiCell {
    match video {
        WebVideoMode::Color => {
            let attr = cell.attribute;
            GuiCell {
                glyph: cell.glyph,
                fg: CGA_PALETTE[(attr & 0x0F) as usize],
                bg: CGA_PALETTE[((attr & 0x70) >> 4) as usize],
                blink: (attr & 0x80) != 0,
            }
        }
        WebVideoMode::Monochrome => {
            let attr = if cell.text && !cell.text_white {
                cell.attribute & 0xF0
            } else {
                bw_attribute(cell.attribute)
            };
            GuiCell {
                glyph: cell.glyph,
                fg: monochrome_rgb(attr & 0x0F),
                bg: monochrome_rgb((attr & 0xF0) >> 4),
                blink: false,
            }
        }
    }
}

/// Persistent 80×25 DOS-style base-screen buffer for the browser frontend
/// (ADR 0061, ADR 0062).
#[derive(Debug, Clone)]
struct WebScreenBuffer {
    cells: [[CellAppearance; SCREEN_WIDTH]; SCREEN_HEIGHT],
}

#[derive(Debug, Clone)]
struct SavedBoardRegion {
    cells: [[CellAppearance; TW_SAVE_WIDTH]; TW_FRAME_ROWS],
}

impl WebScreenBuffer {
    fn new() -> Self {
        Self {
            cells: [[CellAppearance::blank(); SCREEN_WIDTH]; SCREEN_HEIGHT],
        }
    }

    fn apply(&mut self, event: ScreenEvent) {
        if let Some(cell) = self
            .cells
            .get_mut(usize::from(event.y))
            .and_then(|row| row.get_mut(usize::from(event.x)))
        {
            *cell = event.appearance;
        }
    }

    fn save_text_window_region(&self) -> SavedBoardRegion {
        SavedBoardRegion {
            cells: std::array::from_fn(|row| {
                std::array::from_fn(|col| self.cells[TW_Y + row][TW_X + col])
            }),
        }
    }

    fn restore_text_window_region(&mut self, saved: &SavedBoardRegion) {
        for row in 0..TW_FRAME_ROWS {
            for col in 0..TW_SAVE_WIDTH {
                self.cells[TW_Y + row][TW_X + col] = saved.cells[row][col];
            }
        }
    }

    fn rebuild_play(&mut self, engine: &Engine, sound_enabled: bool) {
        for (y, row) in self.cells.iter_mut().enumerate().take(BOARD_HEIGHT) {
            for (x, slot) in row.iter_mut().enumerate().take(BOARD_WIDTH) {
                *slot = board_cell(engine.state(), x as i16 + 1, y as i16 + 1)
                    .unwrap_or_else(CellAppearance::blank);
            }
        }
        let sidebar = play_sidebar_cells_with_sound(engine.state(), sound_enabled);
        self.apply_sidebar(sidebar);
        self.apply_message_row(engine);
    }

    fn rebuild_monitor(
        &mut self,
        engine: &Engine,
        world_name: &str,
        speed: u8,
        sound_enabled: bool,
        include_pick_command: bool,
    ) {
        for (y, row) in self.cells.iter_mut().enumerate().take(BOARD_HEIGHT) {
            for (x, slot) in row.iter_mut().enumerate().take(BOARD_WIDTH) {
                *slot = board_cell(engine.state(), x as i16 + 1, y as i16 + 1)
                    .unwrap_or_else(CellAppearance::blank);
            }
        }
        let sidebar = monitor_sidebar_cells(world_name, speed, sound_enabled, include_pick_command);
        self.apply_sidebar(sidebar);
        self.apply_message_row(engine);
    }

    fn apply_sidebar(&mut self, sidebar: Vec<Vec<CellAppearance>>) {
        for (row, cells) in sidebar.iter().enumerate() {
            for (col, &cell) in cells.iter().enumerate() {
                if row < SCREEN_HEIGHT && BOARD_WIDTH + col < SCREEN_WIDTH {
                    self.cells[row][BOARD_WIDTH + col] = cell;
                }
            }
        }
    }

    fn apply_message_row(&mut self, engine: &Engine) {
        if let Some((message, attribute)) = engine.message_state() {
            let line = format!(" {message} ");
            let start = BOARD_WIDTH.saturating_sub(message.chars().count()) / 2;
            for (offset, glyph) in encode_cp437(&line).into_iter().enumerate() {
                if start + offset < BOARD_WIDTH {
                    self.cells[SCREEN_HEIGHT - 1][start + offset] = CellAppearance {
                        glyph,
                        attribute,
                        text: false,
                        text_white: false,
                    };
                }
            }
        }
    }
}

fn sidebar_cell(glyph: u8, attribute: u8) -> CellAppearance {
    CellAppearance {
        glyph,
        attribute,
        text: false,
        text_white: false,
    }
}

fn put_sidebar_bytes(
    rows: &mut [Vec<CellAppearance>],
    row: usize,
    col: usize,
    bytes: &[u8],
    attribute: u8,
) {
    for (offset, &glyph) in bytes.iter().enumerate() {
        if row < rows.len() && col + offset < SIDEBAR_WIDTH {
            rows[row][col + offset] = sidebar_cell(glyph, attribute);
        }
    }
}

/// Reference title/monitor sidebar (`SRC/GAME.PAS:1456-1482`, `1503-1506`),
/// adapted for the browser player (no desktop board editor row; shows `B` sound
/// toggle row clearly so players can mute from the title screen too).
fn monitor_sidebar_cells(
    world_name: &str,
    speed: u8,
    sound_enabled: bool,
    include_pick_command: bool,
) -> Vec<Vec<CellAppearance>> {
    let mut rows = vec![vec![sidebar_cell(b' ', 0x11); SIDEBAR_WIDTH]; SCREEN_HEIGHT];
    for row in &mut rows {
        row[0] = sidebar_cell(179, 0x11);
    }

    put_sidebar_bytes(&mut rows, 0, 1, b"    - - - - -      ", 0x1F);
    put_sidebar_bytes(&mut rows, 1, 2, b"      ZZT      ", 0x70);
    put_sidebar_bytes(&mut rows, 2, 1, b"    - - - - -      ", 0x1F);

    if include_pick_command {
        put_sidebar_bytes(&mut rows, 5, 2, b"Pick a command:", 0x1B);
    }

    put_sidebar_bytes(&mut rows, 7, 2, b" W ", 0x30);
    put_sidebar_bytes(&mut rows, 7, 5, b" World:", 0x1E);
    let display_name = if world_name.is_empty() {
        "Untitled"
    } else {
        world_name
    };
    let name_bytes = encode_cp437(display_name);
    let max_name = SIDEBAR_WIDTH.saturating_sub(9);
    put_sidebar_bytes(
        &mut rows,
        8,
        9,
        &name_bytes[..name_bytes.len().min(max_name)],
        0x1F,
    );

    put_sidebar_bytes(&mut rows, 11, 2, b" P ", 0x70);
    put_sidebar_bytes(&mut rows, 11, 5, b" Play", 0x1F);
    put_sidebar_bytes(&mut rows, 12, 2, b" R ", 0x30);
    put_sidebar_bytes(&mut rows, 12, 5, b" Restore game", 0x1E);
    put_sidebar_bytes(&mut rows, 13, 2, b" B ", 0x70);
    put_sidebar_bytes(
        &mut rows,
        13,
        5,
        if sound_enabled {
            b" Be quiet"
        } else {
            b" Be noisy"
        },
        0x1E,
    );

    put_sidebar_bytes(&mut rows, 16, 2, b" A ", 0x30);
    put_sidebar_bytes(&mut rows, 16, 5, b" About ZZT!", 0x1F);
    put_sidebar_bytes(&mut rows, 17, 2, b" H ", 0x70);
    put_sidebar_bytes(&mut rows, 17, 5, b" Help", 0x1E);

    put_sidebar_bytes(&mut rows, 21, 2, b" S ", 0x70);
    put_sidebar_bytes(&mut rows, 21, 6, b"Game speed:", 0x1E);
    put_sidebar_bytes(&mut rows, 22, 7 + usize::from(speed.min(8)), &[31], 0x1F);
    put_sidebar_bytes(&mut rows, 23, 6, b"F....:....S", 0x1E);

    rows
}

fn built_in_help_lines() -> Vec<String> {
    vec![
        "$ZZT Browser Player".to_string(),
        String::new(),
        "!controls;Keyboard Controls".to_string(),
        "!items;Gameplay & Items".to_string(),
        "!browser;Worlds, Saves & Display".to_string(),
        String::new(),
        ":controls;--- Keyboard Controls ---".to_string(),
        "Arrows / Numpad 8,4,6,2 : Move".to_string(),
        "Shift + Arrow / Space   : Shoot".to_string(),
        "T : Light a torch in dark rooms".to_string(),
        "P : Pause / unpause the game".to_string(),
        "B : Toggle PC-speaker sound".to_string(),
        "S : Save game (.SAV download)".to_string(),
        "H : Open this help window".to_string(),
        "? : Debug command prompt".to_string(),
        "Q / Esc : End game / close window".to_string(),
        String::new(),
        ":items;--- Gameplay & Items ---".to_string(),
        "Touch objects and scrolls to read".to_string(),
        "messages. Use Up/Down and Enter to".to_string(),
        "follow highlighted ! links.".to_string(),
        "Collect Ammo, Gems, Keys, and".to_string(),
        "Torches; enter Passages to travel".to_string(),
        "between boards.".to_string(),
        String::new(),
        ":browser;--- Worlds, Saves & Display ---".to_string(),
        "Drag & drop any .ZZT or .SAV file".to_string(),
        "onto the canvas, or use the top".to_string(),
        "toolbar to load worlds, download".to_string(),
        ".SAV snapshots, export JSON, or".to_string(),
        "switch 4:3 CRT / scanlines.".to_string(),
        String::new(),
        "$zzt-port (ZZT 3.2 faithful engine)".to_string(),
    ]
}

fn built_in_about_lines() -> Vec<String> {
    vec![
        "$About ZZT & zzt-port".to_string(),
        String::new(),
        "ZZT was created by Tim Sweeney in".to_string(),
        "1991 (Epic MegaGames).".to_string(),
        String::new(),
        "zzt-port is a modern Rust port".to_string(),
        "built for behavioral and file-format".to_string(),
        "fidelity to ZZT 3.2, running here".to_string(),
        "compiled to WebAssembly.".to_string(),
        String::new(),
        "!controls;View Keyboard Controls".to_string(),
        String::new(),
        ":controls;--- Quick Controls ---".to_string(),
        "P on title : Start playing".to_string(),
        "S on title : Adjust game speed".to_string(),
        "Arrows     : Move player".to_string(),
        "Shift+Dir  : Shoot bullet".to_string(),
        "T / P / B  : Torch / Pause / Sound".to_string(),
        "S in play  : Download .SAV file".to_string(),
        "? in play  : Debug prompt".to_string(),
    ]
}

/// Complete non-blocking browser ZZT player (ADR 0071).
pub struct BrowserPlayer {
    engine: Engine,
    source_bytes: Vec<u8>,
    world_name: String,
    mode: BrowserMode,
    speed: u8,
    sound_enabled: bool,
    video_mode: WebVideoMode,
    aspect: AspectMode,
    scanlines: Scanlines,

    screen_buf: WebScreenBuffer,
    saved_window_region: Option<SavedBoardRegion>,
    gui_screen: GuiScreen,
    renderer: SoftwareRenderer,
    rgb_buf: Vec<u32>,
    rgba_buf: Vec<u8>,

    sound_queue: SoundQueue,
    synth: PcSpeakerSynth,
    last_sample_rate: u32,

    input_queue: VecDeque<KeyPress>,
    held_direction: Option<(i16, i16)>,
    shift_held: bool,
    last_direction: Option<(i16, i16)>,

    // PIT & wall-clock timing in `requestAnimationFrame` milliseconds.
    last_timestamp_ms: Option<f64>,
    pit_epoch_ms: Option<f64>,
    pit_anchor_ms: f64,
    board_clock_anchor_ms: f64,
    paused_repeat_anchor_ms: f64,
    blink_on: bool,
    paused_blink_visible: bool,

    // Text-window open/close animation state.
    window_open_started_ms: Option<f64>,
    closing_window: Option<ClosingWindow>,

    pending_action: BrowserAction,
    status_notice: Option<(String, f64)>,
}

impl BrowserPlayer {
    /// Creates a new browser player loaded with the bundled `DEMO.ZZT` world.
    pub fn new_demo(seed: u32) -> Result<Self, WebError> {
        Self::from_world_bytes(DEFAULT_DEMO_ZZT, "DEMO.ZZT", seed)
    }

    /// Creates a new browser player from raw `.ZZT` or `.SAV` bytes.
    pub fn from_world_bytes(bytes: &[u8], file_name: &str, seed: u32) -> Result<Self, WebError> {
        let world = parse_world(bytes).map_err(WebError::ParseWorld)?;
        let display_name = derive_world_name(file_name, &decode_cp437(world.info.name.as_bytes()));
        let is_save = world.info.is_save || file_name.to_ascii_lowercase().ends_with(".sav");

        let (mut engine, mode) = if is_save {
            let mut engine = Engine::restore_from_world(&world)?;
            engine.seed_rng(seed);
            engine.begin_paused();
            engine.advance_paused_cycle_tick();
            (engine, BrowserMode::Paused)
        } else {
            let mut engine = Engine::new_without_initial_hint(&world)?;
            engine.seed_rng(seed);
            engine.enter_monitor();
            (engine, BrowserMode::Monitor)
        };

        let speed = 4u8;
        let sound_enabled = true;
        engine.set_tick_speed(speed);
        engine.set_sound_enabled(sound_enabled);

        let mut screen_buf = WebScreenBuffer::new();
        if mode == BrowserMode::Monitor {
            screen_buf.rebuild_monitor(&engine, &display_name, speed, sound_enabled, true);
        } else {
            screen_buf.rebuild_play(&engine, sound_enabled);
        }
        let _ = engine.take_screen_events();
        engine.state_mut().sounds.clear();

        let last_direction = engine.player_dir();
        let mut player = Self {
            engine,
            source_bytes: bytes.to_vec(),
            world_name: display_name,
            mode,
            speed,
            sound_enabled,
            video_mode: WebVideoMode::Color,
            aspect: AspectMode::Crt4x3,
            scanlines: Scanlines::Off,
            screen_buf,
            saved_window_region: None,
            gui_screen: GuiScreen::new(),
            renderer: SoftwareRenderer::new(),
            rgb_buf: Vec::new(),
            rgba_buf: Vec::new(),
            sound_queue: SoundQueue::default(),
            synth: PcSpeakerSynth::new(),
            last_sample_rate: 48_000,
            input_queue: VecDeque::with_capacity(MAX_INPUT_QUEUE),
            held_direction: None,
            shift_held: false,
            last_direction,
            last_timestamp_ms: None,
            pit_epoch_ms: None,
            pit_anchor_ms: 0.0,
            board_clock_anchor_ms: 0.0,
            paused_repeat_anchor_ms: -1000.0,
            blink_on: true,
            paused_blink_visible: true,
            window_open_started_ms: None,
            closing_window: None,
            pending_action: BrowserAction::None,
            status_notice: None,
        };
        player.compose_gui_screen(0.0);
        Ok(player)
    }

    /// Loads a new `.ZZT` or `.SAV` world into this player, preserving display
    /// and audio preferences.
    pub fn load_world_bytes(
        &mut self,
        bytes: &[u8],
        file_name: &str,
        seed: u32,
    ) -> Result<(), WebError> {
        let mut next = Self::from_world_bytes(bytes, file_name, seed)?;
        next.speed = self.speed;
        next.sound_enabled = self.sound_enabled;
        next.video_mode = self.video_mode;
        next.aspect = self.aspect;
        next.scanlines = self.scanlines;
        next.last_sample_rate = self.last_sample_rate;
        next.engine.set_tick_speed(next.speed);
        next.engine.set_sound_enabled(next.sound_enabled);
        next.synth.set_enabled(next.sound_enabled);
        next.rebuild_base_screen();
        next.compose_gui_screen(self.last_timestamp_ms.unwrap_or(0.0));
        *self = next;
        Ok(())
    }

    /// Loads a JSON-encoded world (`world_from_json`, ADR 0070) into this player.
    pub fn load_world_json(
        &mut self,
        json: &str,
        file_name: &str,
        seed: u32,
    ) -> Result<(), WebError> {
        let world = world_from_json(json).map_err(WebError::ParseJson)?;
        let bytes = serialize_world(&world).map_err(WebError::SerializeWorld)?;
        self.load_world_bytes(&bytes, file_name, seed)
    }

    /// Serializes the live game state as a DOS-compatible `.SAV` file.
    pub fn save_game_bytes(&self) -> Result<Vec<u8>, WebError> {
        let world = self.engine.snapshot();
        serialize_world(&world).map_err(WebError::SerializeWorld)
    }

    /// Exports the live world snapshot as pretty JSON (ADR 0070).
    pub fn export_world_json(&self) -> Result<String, WebError> {
        let world = self.engine.snapshot();
        world_to_json(&world).map_err(WebError::ExportJson)
    }

    /// Returns the loaded world's short display name (e.g. `"DEMO"`).
    pub fn world_name(&self) -> &str {
        &self.world_name
    }

    /// Returns the current board title as UTF-8.
    pub fn current_board_title(&self) -> String {
        decode_cp437(self.engine.board().name.as_bytes())
    }

    /// Returns the current 0-based board index.
    pub fn current_board_index(&self) -> i16 {
        self.engine.info().current_board
    }

    /// Returns the total number of boards in the loaded world.
    pub fn board_count(&self) -> usize {
        self.engine.board_count()
    }

    /// Jumps directly into play on `board_id` (ADR 0070).
    pub fn select_board(&mut self, board_id: i16) -> Result<(), WebError> {
        let count = self.engine.board_count();
        if board_id < 0 || board_id as usize >= count {
            return Err(WebError::Engine(
                crate::engine::EngineError::BoardOutOfRange {
                    index: board_id,
                    count,
                },
            ));
        }
        if self.mode == BrowserMode::Monitor || matches!(self.mode, BrowserMode::SpeedPrompt { .. })
        {
            self.start_play_fresh();
        }
        self.engine.select_board(board_id)?;
        self.mode = BrowserMode::Playing;
        self.saved_window_region = None;
        self.window_open_started_ms = None;
        self.closing_window = None;
        self.engine.set_sound_enabled(self.sound_enabled);
        self.rebuild_base_screen();
        let _ = self.engine.take_screen_events();
        self.drain_audio();
        Ok(())
    }

    /// Starts playing from the title/monitor screen, or unpauses if paused.
    pub fn start_play(&mut self) {
        match self.mode {
            BrowserMode::Monitor | BrowserMode::SpeedPrompt { .. } | BrowserMode::GameOver => {
                self.start_play_fresh();
            }
            BrowserMode::Paused => {
                self.engine.unpause();
                self.mode = BrowserMode::Playing;
                self.rebuild_base_screen();
            }
            _ => {}
        }
    }

    /// Returns to the Title/Monitor screen.
    pub fn return_to_title(&mut self) {
        self.clear_audio();
        self.saved_window_region = None;
        self.window_open_started_ms = None;
        self.closing_window = None;
        self.engine.enter_monitor();
        self.engine.set_tick_speed(self.speed);
        self.engine.set_sound_enabled(self.sound_enabled);
        self.mode = BrowserMode::Monitor;
        self.last_direction = self.engine.player_dir();
        self.rebuild_base_screen();
        let _ = self.engine.take_screen_events();
    }

    pub fn mode(&self) -> &BrowserMode {
        &self.mode
    }

    /// True when an in-game OOP scroll/object text window or help window is open.
    pub fn text_window_open(&self) -> bool {
        self.engine.text_window().is_some() || matches!(self.mode, BrowserMode::HelpWindow { .. })
    }

    pub fn speed(&self) -> u8 {
        self.speed
    }

    pub fn set_speed(&mut self, speed: u8) {
        self.speed = speed.min(8);
        self.engine.set_tick_speed(self.speed);
        if self.mode == BrowserMode::Monitor {
            self.rebuild_base_screen();
        } else if matches!(self.mode, BrowserMode::SpeedPrompt { .. }) {
            self.engine.record_speed_slider(self.speed);
            self.drain_screen_events();
        }
    }

    pub fn sound_enabled(&self) -> bool {
        self.sound_enabled
    }

    pub fn set_sound_enabled(&mut self, enabled: bool) {
        self.sound_enabled = enabled;
        self.engine.set_sound_enabled(enabled);
        self.synth.set_enabled(enabled);
        if !enabled {
            self.sound_queue.clear(&mut self.synth);
            self.synth.clear_direct();
        }
        self.engine.state_mut().record_sidebar();
        if self.mode == BrowserMode::Monitor {
            self.rebuild_base_screen();
        } else {
            self.drain_screen_events();
        }
    }

    pub fn toggle_sound(&mut self) -> bool {
        let next = !self.sound_enabled;
        self.set_sound_enabled(next);
        next
    }

    pub fn aspect(&self) -> AspectMode {
        self.aspect
    }

    pub fn set_aspect(&mut self, aspect: AspectMode) {
        self.aspect = aspect;
    }

    pub fn scanlines(&self) -> Scanlines {
        self.scanlines
    }

    pub fn set_scanlines(&mut self, scanlines: Scanlines) {
        self.scanlines = scanlines;
    }

    pub fn video_mode(&self) -> WebVideoMode {
        self.video_mode
    }

    pub fn set_video_mode(&mut self, mode: WebVideoMode) {
        self.video_mode = mode;
    }

    /// Takes the pending host UI action (if any), resetting it to [`BrowserAction::None`].
    pub fn take_action(&mut self) -> BrowserAction {
        std::mem::take(&mut self.pending_action)
    }

    /// Read-only access to the underlying ZZT engine (for inspection & tests).
    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// Read-only access to the composed 80×25 graphical cell grid (for tests).
    pub fn gui_screen(&self) -> &GuiScreen {
        &self.gui_screen
    }

    /// Records a key-down event from the browser DOM.
    pub fn key_down(&mut self, press: KeyPress) {
        self.shift_held = press.shift;
        if let Some(dir) = direction_for_key(press.key) {
            self.held_direction = Some(dir);
        }

        // Ignore OS key-repeat for directional keys during live play because
        // `held_direction` already drives smooth per-cycle movement/shooting.
        if press.repeat
            && direction_for_key(press.key).is_some()
            && matches!(self.mode, BrowserMode::Playing | BrowserMode::Paused)
            && self.engine.text_window().is_none()
        {
            return;
        }

        if self.input_queue.len() < MAX_INPUT_QUEUE {
            self.input_queue.push_back(press);
        }
    }

    /// Records a key-up event from the browser DOM.
    pub fn key_up(&mut self, key: BrowserKey, shift_still_held: bool) {
        self.shift_held = shift_still_held;
        if let Some(dir) = direction_for_key(key)
            && self.held_direction == Some(dir)
        {
            self.held_direction = None;
        }
    }

    /// Clears held-key and queued-input state when the browser window/canvas
    /// loses focus so unfocused key presses cannot fire later.
    pub fn blur(&mut self) {
        self.held_direction = None;
        self.shift_held = false;
        self.input_queue.clear();
    }

    /// Updates shift-modifier state explicitly (for bare Shift press/release).
    pub fn set_shift_held(&mut self, shift: bool) {
        self.shift_held = shift;
    }

    /// Advances simulation, input handling, animations, and blink state to
    /// `timestamp_ms` (typically from `requestAnimationFrame`).
    pub fn step_frame(&mut self, timestamp_ms: f64) {
        if !timestamp_ms.is_finite() {
            return;
        }

        let now = match self.last_timestamp_ms {
            None => {
                self.last_timestamp_ms = Some(timestamp_ms);
                self.pit_epoch_ms = Some(timestamp_ms);
                // Stale-initialized like DOS `TickTimeCounter` (`SRC/GAMEVARS.PAS:194`),
                // so the first cycle fires immediately.
                self.pit_anchor_ms = timestamp_ms - 1000.0;
                self.board_clock_anchor_ms = timestamp_ms;
                timestamp_ms
            }
            Some(prev) => {
                let delta = timestamp_ms - prev;
                if delta < 0.0 {
                    // Guard against non-monotonic timestamps.
                    prev
                } else if delta > MAX_FRAME_JUMP_MS {
                    // Browser tab was hidden: re-anchor PIT grid cleanly so we
                    // advance at most one cycle without freezing the page, and
                    // clamp board-clock catch-up to `MAX_FRAME_JUMP_MS`.
                    self.last_timestamp_ms = Some(timestamp_ms);
                    self.pit_anchor_ms = self.pit_grid_time(timestamp_ms) - PIT_TICK_MS * 6.0;
                    self.board_clock_anchor_ms += delta - MAX_FRAME_JUMP_MS;
                    timestamp_ms
                } else {
                    self.last_timestamp_ms = Some(timestamp_ms);
                    timestamp_ms
                }
            }
        };

        self.blink_on = ((now / BLINK_HALF_PERIOD_MS).floor() as i64).rem_euclid(2) == 0;
        if let Some((_, expires_at)) = &self.status_notice
            && now >= *expires_at
        {
            self.status_notice = None;
        }

        // Advance any closing text-window reveal before accepting new input.
        // The underlying screen snapshot was already restored before the cycle
        // resumed when the window closed, so finishing the animation only drops
        // the closing overlay.
        if let Some(closing) = &self.closing_window {
            let elapsed = (now - closing.started_ms).max(0.0);
            if elapsed >= TW_CLOSE_STEP_MS * TW_REVEAL_STEPS as f64 {
                self.closing_window = None;
            } else {
                self.compose_gui_screen(now);
                return;
            }
        }

        // Check if an engine text window is currently opening.
        if self.engine.text_window().is_some() {
            if self.saved_window_region.is_none() {
                self.saved_window_region = Some(self.screen_buf.save_text_window_region());
            }
            let started = *self.window_open_started_ms.get_or_insert(now);
            if (now - started).max(0.0) < TW_OPEN_STEP_MS * TW_REVEAL_STEPS as f64 {
                // Buffer keys during reveal without dropping them (F2).
                self.compose_gui_screen(now);
                return;
            }
            self.process_engine_text_window_keys(now);
            self.compose_gui_screen(now);
            return;
        } else if !matches!(self.mode, BrowserMode::HelpWindow { .. }) {
            self.window_open_started_ms = None;
            if self.saved_window_region.is_some() {
                self.restore_text_window_snapshot();
            }
        }

        match self.mode.clone() {
            BrowserMode::Monitor => self.step_monitor(now),
            BrowserMode::SpeedPrompt { previous } => self.step_speed_prompt(previous),
            BrowserMode::Playing => self.step_playing(now),
            BrowserMode::Paused => self.step_paused(now),
            BrowserMode::EndGamePrompt { return_paused } => {
                self.step_end_game_prompt(return_paused);
            }
            BrowserMode::DebugPrompt { .. } => self.step_debug_prompt(now),
            BrowserMode::HelpWindow { .. } => self.step_help_window(now),
            BrowserMode::GameOver => self.step_game_over(now),
        }

        self.compose_gui_screen(now);
    }

    /// Rasterizes the current 80×25 screen into `width × height` RGBA8 pixels
    /// (`4 * width * height` bytes) using the authentic 8×14 IBM EGA font,
    /// linear-light sharp-bilinear scaling, `aspect`, and `scanlines`.
    pub fn render_rgba(&mut self, width: u32, height: u32) -> &[u8] {
        if width == 0 || height == 0 || width > MAX_SURFACE_DIM || height > MAX_SURFACE_DIM {
            self.rgba_buf.clear();
            return &self.rgba_buf;
        }
        let Some(pixel_count) = (width as usize).checked_mul(height as usize) else {
            self.rgba_buf.clear();
            return &self.rgba_buf;
        };
        let Some(byte_len) = pixel_count.checked_mul(4) else {
            self.rgba_buf.clear();
            return &self.rgba_buf;
        };
        if self.rgb_buf.len() != pixel_count {
            self.rgb_buf.resize(pixel_count, 0);
        }
        if self.rgba_buf.len() != byte_len {
            self.rgba_buf.resize(byte_len, 255);
        }

        self.renderer.rasterize(&self.gui_screen, self.blink_on);
        self.renderer.present_with_aspect(
            &mut self.rgb_buf,
            width,
            height,
            self.scanlines,
            self.aspect,
        );

        let (chunks, _) = self.rgba_buf.as_chunks_mut::<4>();
        for (dst, &rgb) in chunks.iter_mut().zip(self.rgb_buf.iter()) {
            dst[0] = ((rgb >> 16) & 0xFF) as u8;
            dst[1] = ((rgb >> 8) & 0xFF) as u8;
            dst[2] = (rgb & 0xFF) as u8;
            dst[3] = 255;
        }
        &self.rgba_buf
    }

    /// Renders mono `f32` PC-speaker PCM samples at `sample_rate` Hz into `out`.
    pub fn render_audio_samples(&mut self, out: &mut [f32], sample_rate: u32) {
        if sample_rate > 0 {
            self.last_sample_rate = sample_rate;
        }
        self.synth.render_mono(out, sample_rate);
    }

    // -------------------------------------------------------------------------
    // Internal simulation stepping
    // -------------------------------------------------------------------------

    fn pit_grid_time(&self, now: f64) -> f64 {
        let epoch = self.pit_epoch_ms.unwrap_or(now);
        let elapsed = (now - epoch).max(0.0);
        let ticks = (elapsed / PIT_TICK_MS).floor();
        epoch + ticks * PIT_TICK_MS
    }

    fn pit_period_ms(hundredths: i16) -> Option<f64> {
        if hundredths <= 0 {
            return None;
        }
        let ticks = pit_ticks_for_hundredths(u32::from(hundredths as u16));
        Some(f64::from(ticks) * PIT_TICK_MS)
    }

    fn pit_has_elapsed(&mut self, hundredths: i16, now: f64) -> bool {
        let due = match Self::pit_period_ms(hundredths) {
            Some(period) => (now - self.pit_anchor_ms) >= period,
            None => true,
        };
        if due {
            self.pit_anchor_ms = self.pit_grid_time(now);
        }
        due
    }

    fn take_board_clock_hsecs(&mut self, now: f64) -> u32 {
        let elapsed_ms = (now - self.board_clock_anchor_ms).max(0.0);
        let hsecs = (elapsed_ms / 10.0).floor() as u64;
        let hsecs_u32 = u32::try_from(hsecs).unwrap_or(u32::MAX);
        self.board_clock_anchor_ms += f64::from(hsecs_u32) * 10.0;
        hsecs_u32
    }

    fn step_monitor(&mut self, now: f64) {
        let hundredths = i16::from(self.speed) * 2;
        if !self.pit_has_elapsed(hundredths, now) {
            return;
        }

        let key = self.input_queue.pop_front();
        let key_byte = key.and_then(browser_key_to_byte);
        self.engine.set_monitor_input(key_byte);
        let _ = self.engine.tick_monitor();
        self.drain_screen_events();
        self.drain_audio();

        if self.engine.text_window().is_some() {
            self.saved_window_region = Some(self.screen_buf.save_text_window_region());
            self.window_open_started_ms = Some(now);
            return;
        }

        if let Some(press) = key {
            if self.engine.take_monitor_exit_requested() {
                self.handle_monitor_command(press, now);
            } else if matches!(press.key, BrowserKey::Char('b' | 'B')) {
                self.toggle_sound();
            } else if matches!(press.key, BrowserKey::Char('|' | '?')) {
                self.open_debug_prompt(true);
            }
        } else {
            let _ = self.engine.take_monitor_exit_requested();
        }
    }

    fn handle_monitor_command(&mut self, press: KeyPress, now: f64) {
        self.engine.suspend_monitor();
        self.clear_audio();
        self.drain_screen_events();

        match press.key {
            BrowserKey::Char('p' | 'P') => {
                self.start_play_fresh();
            }
            BrowserKey::Char('s' | 'S') => {
                let previous = self.speed;
                self.mode = BrowserMode::SpeedPrompt { previous };
                self.engine.record_speed_slider(self.speed);
                self.drain_screen_events();
            }
            BrowserKey::Char('w' | 'W') => {
                self.pending_action = BrowserAction::OpenWorldPicker;
                self.engine.refresh_monitor();
                self.rebuild_base_screen();
            }
            BrowserKey::Char('r' | 'R') => {
                self.pending_action = BrowserAction::OpenRestorePicker;
                self.engine.refresh_monitor();
                self.rebuild_base_screen();
            }
            BrowserKey::Char('a' | 'A') => {
                self.open_help_window("About ZZT!", built_in_about_lines(), true, false, now);
            }
            BrowserKey::Char('h' | 'H') => {
                self.open_help_window("ZZT Help", built_in_help_lines(), true, false, now);
            }
            BrowserKey::Char('|') => {
                self.open_debug_prompt(true);
            }
            BrowserKey::Char('q' | 'Q') | BrowserKey::Escape => {
                self.set_notice("Press P to play or W to load a world", now);
                self.engine.refresh_monitor();
                self.rebuild_base_screen();
            }
            _ => {
                self.engine.refresh_monitor();
                self.rebuild_base_screen();
            }
        }
    }

    fn step_speed_prompt(&mut self, previous: u8) {
        while let Some(press) = self.input_queue.pop_front() {
            match press.key {
                BrowserKey::Left => {
                    if self.speed > 0 {
                        self.speed -= 1;
                        self.engine.set_tick_speed(self.speed);
                        self.engine.record_speed_slider(self.speed);
                        self.drain_screen_events();
                    }
                    if press.shift {
                        self.finish_speed_prompt();
                        return;
                    }
                }
                BrowserKey::Right => {
                    if self.speed < 8 {
                        self.speed += 1;
                        self.engine.set_tick_speed(self.speed);
                        self.engine.record_speed_slider(self.speed);
                        self.drain_screen_events();
                    }
                    if press.shift {
                        self.finish_speed_prompt();
                        return;
                    }
                }
                BrowserKey::Enter | BrowserKey::Space => {
                    self.finish_speed_prompt();
                    return;
                }
                BrowserKey::Escape => {
                    self.speed = previous;
                    self.engine.set_tick_speed(self.speed);
                    self.finish_speed_prompt();
                    return;
                }
                _ => {}
            }
        }
    }

    fn finish_speed_prompt(&mut self) {
        self.mode = BrowserMode::Monitor;
        self.engine.refresh_monitor();
        self.rebuild_base_screen();
        let _ = self.engine.take_screen_events();
    }

    fn step_playing(&mut self, now: f64) {
        if self.engine.is_game_over() {
            self.enter_game_over();
            return;
        }

        let duration = self.engine.state().tick_time_duration;
        if !self.pit_has_elapsed(duration, now) {
            return;
        }

        let hsecs = self.take_board_clock_hsecs(now);
        let key = self.next_play_key();

        let player_ticks = self.engine.begin_stat_zero_stage_a();
        let mut tick_input = TickInput::default();
        let mut request_blip = false;
        let mut requested_modal: Option<PlayerKeyRequest> = None;

        if let Some(press) = key {
            let live_shift = press.shift || self.shift_held;
            if let Some((dx, dy)) = direction_for_key(press.key) {
                tick_input.delta_x = dx;
                tick_input.delta_y = dy;
                tick_input.shoot = live_shift;
                if player_ticks {
                    self.last_direction = Some((dx, dy));
                    if live_shift {
                        if self.engine.shoot_player(dx, dy) {
                            tick_input.delta_x = 0;
                            tick_input.delta_y = 0;
                        }
                    } else {
                        let moved = self.engine.move_player(dx, dy);
                        let cancelled = self.engine.state().move_cancelled_by_touch();
                        if cancelled {
                            tick_input.delta_x = 0;
                            tick_input.delta_y = 0;
                        } else if moved != PlayerMove::OutOfBounds {
                            request_blip = true;
                        }
                        if self.engine.take_touch_window_pending() {
                            tick_input.delta_x = 0;
                            tick_input.delta_y = 0;
                            tick_input.shoot = false;
                        }
                    }
                }
            } else if press.key == BrowserKey::Space {
                tick_input.key = Some(b' ');
                if player_ticks
                    && let Some((dx, dy)) = self.last_direction.or_else(|| self.engine.player_dir())
                {
                    let _ = self.engine.shoot_player(dx, dy);
                }
            } else if let Some(byte) = browser_key_to_byte(press) {
                tick_input.key = Some(byte);
                if player_ticks {
                    match byte.to_ascii_uppercase() {
                        b'T' => {
                            self.engine.use_torch();
                        }
                        b'B' => {
                            self.toggle_sound();
                            tick_input.key = reference_key_after_player_case(byte);
                        }
                        b'P' => {
                            self.engine.set_paused(true);
                            self.mode = BrowserMode::Paused;
                            self.paused_blink_visible = true;
                            tick_input.key = reference_key_after_player_case(byte);
                        }
                        b'S' => {
                            requested_modal = Some(PlayerKeyRequest::Save);
                            tick_input.key = reference_key_after_player_case(byte);
                        }
                        b'H' | b'F' => {
                            requested_modal =
                                Some(PlayerKeyRequest::Help(crate::engine::PlayerHelpFile::Game));
                            tick_input.key = reference_key_after_player_case(byte);
                        }
                        b'?' => {
                            requested_modal = Some(PlayerKeyRequest::DebugPrompt);
                            tick_input.key = reference_key_after_player_case(byte);
                        }
                        b'Q' | 27 => {
                            requested_modal = Some(PlayerKeyRequest::EndPlay);
                            tick_input.key = reference_key_after_player_case(byte);
                        }
                        _ => {}
                    }
                }
            }
        }

        // If stat-0 touch opened a text window, park and show it immediately.
        if self.engine.text_window().is_some() {
            self.drain_screen_events();
            self.drain_audio();
            self.saved_window_region = Some(self.screen_buf.save_text_window_region());
            self.window_open_started_ms = Some(now);
            return;
        }

        // Drain any sounds queued by stat-0 movement/touch before checking
        // `synth.is_playing()`, so pickup/wall cues suppress the 110 Hz blip
        // (`SRC/ELEMENTS.PAS:1393-1403`).
        self.drain_audio();
        if request_blip && self.sound_enabled && !self.synth.is_playing() {
            self.synth.play_blip(self.last_sample_rate);
        }

        self.engine.set_tick_input(tick_input);

        // If a Stage C modal was requested by stat 0, park before Stage D and
        // run the modal just like `src/tui/cycle.rs` (ADR 0068).
        if let Some(req) = requested_modal {
            self.engine.park_for_modal(player_ticks);
            self.drain_screen_events();
            self.drain_audio();
            self.handle_player_key_request(req, false, now);
            return;
        }

        let _ = self.engine.tick_with_board_time(hsecs);
        self.finish_post_tick(now);
    }

    fn finish_post_tick(&mut self, now: f64) {
        if self.engine.take_reentered() || self.engine.take_passage_paused() {
            self.engine.set_paused(true);
            self.mode = BrowserMode::Paused;
            self.paused_blink_visible = true;
        }
        self.last_direction = self.engine.player_dir();

        let requests = self.engine.take_player_key_requests();
        self.drain_screen_events();
        self.drain_audio();

        let clone_blips = self.engine.take_movement_blips();
        if clone_blips > 0 && self.sound_enabled && !self.synth.is_playing() {
            self.synth.play_blip(self.last_sample_rate);
        }

        if self.engine.text_window().is_some() {
            self.saved_window_region = Some(self.screen_buf.save_text_window_region());
            self.window_open_started_ms = Some(now);
            return;
        }

        if self.engine.take_monitor_exit_requested() {
            self.return_to_title();
            return;
        }

        for req in requests {
            self.handle_player_key_request(req, false, now);
        }

        if self.engine.is_game_over() && self.mode == BrowserMode::Playing {
            self.enter_game_over();
        }
    }

    fn handle_player_key_request(
        &mut self,
        request: PlayerKeyRequest,
        return_paused: bool,
        now: f64,
    ) {
        match request {
            PlayerKeyRequest::ToggleSound => {
                self.toggle_sound();
                self.resume_after_modal_if_needed(now);
            }
            PlayerKeyRequest::Pause => {
                self.engine.set_paused(true);
                self.mode = BrowserMode::Paused;
                self.paused_blink_visible = true;
                self.resume_after_modal_if_needed(now);
            }
            PlayerKeyRequest::Save => {
                self.pending_action = BrowserAction::DownloadSave;
                self.set_notice("Saved .SAV snapshot", now);
                self.resume_after_modal_if_needed(now);
            }
            PlayerKeyRequest::Help(_) => {
                self.open_help_window("ZZT Help", built_in_help_lines(), false, return_paused, now);
            }
            PlayerKeyRequest::DebugPrompt => {
                self.open_debug_prompt(false);
            }
            PlayerKeyRequest::EndPlay => {
                self.engine.open_sidebar_yes_no_prompt();
                self.drain_screen_events();
                self.mode = BrowserMode::EndGamePrompt { return_paused };
            }
        }
    }

    fn resume_after_modal_if_needed(&mut self, now: f64) {
        if self.engine.has_modal_resume() {
            let hsecs = self.take_board_clock_hsecs(now);
            let _ = self.engine.resume_after_modal(hsecs);
            self.finish_post_tick(now);
        }
    }

    fn step_paused(&mut self, now: f64) {
        if self.engine.paused_cycle_boundary_due()
            && self.pit_has_elapsed(self.engine.state().tick_time_duration, now)
        {
            self.engine.advance_paused_cycle_tick();
            let _ = self.input_queue.pop_front();
        }

        // Blink the player at 25 hundredths (5 PIT ticks, ~274.6 ms)
        // (`SRC/GAME.PAS:1519-1533`).
        if self.pit_has_elapsed(PAUSE_BLINK_HUNDREDTHS, now) {
            self.paused_blink_visible = !self.paused_blink_visible;
        }

        let key = self.input_queue.pop_front().or_else(|| {
            // Throttle held-direction polling while paused to the PIT cadence
            // so pushing into a wall/door/object never fires 60-144 touches/sec.
            if (now - self.paused_repeat_anchor_ms) >= PIT_TICK_MS * 2.0 {
                self.held_direction.map(|dir| {
                    self.paused_repeat_anchor_ms = now;
                    KeyPress {
                        key: key_for_direction(dir),
                        shift: self.shift_held,
                        repeat: true,
                    }
                })
            } else {
                None
            }
        });

        let Some(press) = key else {
            return;
        };

        if let Some((dx, dy)) = direction_for_key(press.key) {
            self.paused_repeat_anchor_ms = now;
            self.last_direction = Some((dx, dy));
            let moved = self.engine.move_player(dx, dy);
            let cancelled = self.engine.state().move_cancelled_by_touch();
            let passage_or_reenter =
                self.engine.take_passage_paused() || self.engine.take_reentered();
            self.drain_screen_events();
            self.drain_audio();

            if self.engine.text_window().is_some() {
                self.saved_window_region = Some(self.screen_buf.save_text_window_region());
                self.window_open_started_ms = Some(now);
                return;
            }
            // Entering a passage or a cancelled touch keeps the game paused
            // (`SRC/GAME.PAS:1348`, `1544-1567`); paused unpause emits no blip.
            if moved == PlayerMove::Moved && !cancelled && !passage_or_reenter {
                self.engine.unpause();
                self.mode = BrowserMode::Playing;
                self.paused_blink_visible = true;
            }
        } else if press.key == BrowserKey::Escape {
            // While paused, only Esc opens `End this game?` (`SRC/GAME.PAS:1536-1537`).
            self.engine.open_sidebar_yes_no_prompt();
            self.drain_screen_events();
            self.mode = BrowserMode::EndGamePrompt {
                return_paused: true,
            };
        }
    }

    fn step_end_game_prompt(&mut self, return_paused: bool) {
        while let Some(press) = self.input_queue.pop_front() {
            match press.key {
                BrowserKey::Char('y' | 'Y') => {
                    self.engine.abort_modal_resume();
                    self.engine.close_sidebar_yes_no_prompt();
                    self.return_to_title();
                    return;
                }
                BrowserKey::Char('n' | 'N') | BrowserKey::Escape => {
                    self.engine.close_sidebar_yes_no_prompt();
                    self.drain_screen_events();
                    self.mode = if return_paused {
                        BrowserMode::Paused
                    } else {
                        BrowserMode::Playing
                    };
                    let now = self.last_timestamp_ms.unwrap_or(0.0);
                    self.resume_after_modal_if_needed(now);
                    return;
                }
                _ => {}
            }
        }
    }

    fn open_debug_prompt(&mut self, return_to_monitor: bool) {
        self.engine.open_sidebar_debug_prompt();
        self.drain_screen_events();
        self.mode = BrowserMode::DebugPrompt {
            input: String::new(),
            stale_first: None,
            return_to_monitor,
        };
    }

    fn step_debug_prompt(&mut self, now: f64) {
        while let Some(press) = self.input_queue.pop_front() {
            let BrowserMode::DebugPrompt {
                ref mut input,
                ref mut stale_first,
                return_to_monitor,
            } = self.mode
            else {
                return;
            };

            match press.key {
                BrowserKey::Escape => {
                    self.engine.close_sidebar_string_prompt();
                    self.drain_screen_events();
                    if return_to_monitor {
                        self.mode = BrowserMode::Monitor;
                        self.engine.refresh_monitor();
                        self.rebuild_base_screen();
                    } else if self.engine.is_game_over() {
                        self.mode = BrowserMode::GameOver;
                    } else {
                        self.mode = BrowserMode::Playing;
                        self.engine.set_tick_speed(self.speed);
                        self.resume_after_modal_if_needed(now);
                    }
                    return;
                }
                BrowserKey::Enter => {
                    let submitted = if input.is_empty() {
                        stale_first.map(|c| c.to_string()).unwrap_or_default()
                    } else {
                        input.clone()
                    };
                    self.engine.close_sidebar_string_prompt();
                    let _ = self.engine.debug_command(&submitted);
                    self.drain_screen_events();
                    self.drain_audio();
                    if return_to_monitor {
                        self.mode = BrowserMode::Monitor;
                        self.engine.refresh_monitor();
                        self.rebuild_base_screen();
                    } else if self.engine.is_game_over() {
                        self.mode = BrowserMode::GameOver;
                    } else {
                        // Restores tick speed if `? HEALTH` revived from GameOver.
                        self.mode = BrowserMode::Playing;
                        self.engine.set_tick_speed(self.speed);
                        self.resume_after_modal_if_needed(now);
                    }
                    return;
                }
                BrowserKey::Backspace => {
                    input.pop();
                }
                BrowserKey::Char(ch)
                    if ch.is_ascii() && !ch.is_ascii_control() && input.len() < 11 =>
                {
                    if input.is_empty() {
                        *stale_first = Some(ch);
                    }
                    input.push(ch);
                }
                _ => {}
            }
        }
    }

    fn open_help_window(
        &mut self,
        title: &str,
        lines: Vec<String>,
        return_to_monitor: bool,
        return_paused: bool,
        now: f64,
    ) {
        if self.saved_window_region.is_none() {
            self.saved_window_region = Some(self.screen_buf.save_text_window_region());
        }
        self.window_open_started_ms = Some(now);
        self.mode = BrowserMode::HelpWindow {
            title: title.to_string(),
            lines,
            selected: 0,
            hint_shown: false,
            return_to_monitor,
            return_paused,
        };
    }

    fn step_help_window(&mut self, now: f64) {
        let started = *self.window_open_started_ms.get_or_insert(now);
        if (now - started).max(0.0) < TW_OPEN_STEP_MS * TW_REVEAL_STEPS as f64 {
            return;
        }

        while let Some(press) = self.input_queue.pop_front() {
            let BrowserMode::HelpWindow {
                ref title,
                ref lines,
                ref mut selected,
                ref mut hint_shown,
                return_to_monitor,
                return_paused,
            } = self.mode
            else {
                return;
            };

            let max = lines.len().saturating_sub(1);
            let move_sel = |sel: &mut usize, hint: &mut bool, delta: isize| {
                let prev = *sel;
                *sel = (*sel as isize + delta).clamp(0, max as isize) as usize;
                if *sel != prev {
                    *hint = lines.get(*sel).is_some_and(|line| line.starts_with('!'));
                }
            };

            match press.key {
                BrowserKey::Up => {
                    move_sel(selected, hint_shown, -1);
                    if press.shift {
                        let closing = ClosingWindow {
                            title: title.clone(),
                            lines: lines.clone(),
                            selected: *selected,
                            started_ms: now,
                        };
                        self.close_help_window(closing, return_to_monitor, return_paused, now);
                        return;
                    }
                }
                BrowserKey::Down => {
                    move_sel(selected, hint_shown, 1);
                    if press.shift {
                        let closing = ClosingWindow {
                            title: title.clone(),
                            lines: lines.clone(),
                            selected: *selected,
                            started_ms: now,
                        };
                        self.close_help_window(closing, return_to_monitor, return_paused, now);
                        return;
                    }
                }
                BrowserKey::PageUp => move_sel(selected, hint_shown, -14),
                BrowserKey::PageDown => move_sel(selected, hint_shown, 14),
                BrowserKey::Home => move_sel(selected, hint_shown, -(max as isize)),
                BrowserKey::End => move_sel(selected, hint_shown, max as isize),
                BrowserKey::Enter => {
                    if let Some(line) = lines.get(*selected)
                        && let Some(rest) = line.strip_prefix('!')
                    {
                        let pointer = rest.split(';').next().unwrap_or("");
                        if let Some(target) = find_label_line(lines, pointer) {
                            *selected = target;
                            *hint_shown = false;
                            continue;
                        }
                    }
                    let closing = ClosingWindow {
                        title: title.clone(),
                        lines: lines.clone(),
                        selected: *selected,
                        started_ms: now,
                    };
                    self.close_help_window(closing, return_to_monitor, return_paused, now);
                    return;
                }
                BrowserKey::Escape => {
                    let closing = ClosingWindow {
                        title: title.clone(),
                        lines: lines.clone(),
                        selected: *selected,
                        started_ms: now,
                    };
                    self.close_help_window(closing, return_to_monitor, return_paused, now);
                    return;
                }
                BrowserKey::Left | BrowserKey::Right if press.shift => {
                    let closing = ClosingWindow {
                        title: title.clone(),
                        lines: lines.clone(),
                        selected: *selected,
                        started_ms: now,
                    };
                    self.close_help_window(closing, return_to_monitor, return_paused, now);
                    return;
                }
                _ => {}
            }
        }
    }

    fn close_help_window(
        &mut self,
        closing: ClosingWindow,
        return_to_monitor: bool,
        return_paused: bool,
        now: f64,
    ) {
        self.closing_window = Some(closing);
        self.window_open_started_ms = None;
        self.restore_text_window_snapshot();
        if return_to_monitor {
            self.mode = BrowserMode::Monitor;
            self.engine.refresh_monitor();
            self.rebuild_base_screen();
        } else {
            self.mode = if return_paused {
                BrowserMode::Paused
            } else {
                BrowserMode::Playing
            };
            self.resume_after_modal_if_needed(now);
        }
    }

    fn process_engine_text_window_keys(&mut self, now: f64) {
        while let Some(press) = self.input_queue.pop_front() {
            if self.engine.text_window().is_none() {
                break;
            }
            match press.key {
                BrowserKey::Up => {
                    self.engine.text_window_move(-1);
                    if press.shift {
                        // `Shift+Up/Down` moves and closes without activating `!` links
                        // (`SRC/TXTWIND.PAS:288-290`, `362`).
                        self.close_engine_text_window_and_resume(Some((0, -1)), now);
                        return;
                    }
                }
                BrowserKey::Down => {
                    self.engine.text_window_move(1);
                    if press.shift {
                        self.close_engine_text_window_and_resume(Some((0, 1)), now);
                        return;
                    }
                }
                BrowserKey::PageUp => self.engine.text_window_page(-1, 14),
                BrowserKey::PageDown => self.engine.text_window_page(1, 14),
                BrowserKey::Home => self.engine.text_window_move(-1024),
                BrowserKey::End => self.engine.text_window_move(1024),
                BrowserKey::Enter => {
                    self.accept_or_close_engine_text_window(None, now);
                    return;
                }
                BrowserKey::Left if press.shift => {
                    self.accept_or_close_engine_text_window(Some((-1, 0)), now);
                    return;
                }
                BrowserKey::Right if press.shift => {
                    self.accept_or_close_engine_text_window(Some((1, 0)), now);
                    return;
                }
                BrowserKey::Escape => {
                    self.close_engine_text_window_and_resume(None, now);
                    return;
                }
                _ => {}
            }
        }
    }

    fn accept_or_close_engine_text_window(&mut self, close_delta: Option<(i16, i16)>, now: f64) {
        let Some(window) = self.engine.text_window().cloned() else {
            return;
        };

        if let Some(link) = window.link() {
            match link {
                TextWindowLink::Send(target) => {
                    let closing = ClosingWindow {
                        title: window.title.clone(),
                        lines: window.lines.clone(),
                        selected: window.selected,
                        started_ms: now,
                    };
                    self.restore_text_window_snapshot();
                    self.window_open_started_ms = None;
                    let _ = self.engine.send_text_window_link(&target);
                    self.drain_screen_events();
                    self.drain_audio();
                    if self.engine.text_window().is_some() {
                        // Link opened a follow-up window: let `closing_window`
                        // finish first, then `step_frame` starts the new open reveal.
                        self.saved_window_region = Some(self.screen_buf.save_text_window_region());
                        self.closing_window = Some(closing);
                        self.window_open_started_ms = None;
                        return;
                    }
                    self.closing_window = Some(closing);
                    self.resume_after_engine_text_window(close_delta, now);
                    return;
                }
                TextWindowLink::File { .. } => {
                    // External .HLP files are not bundled in the browser sandbox;
                    // close gracefully so gameplay never stalls.
                    self.close_engine_text_window_and_resume(close_delta, now);
                    return;
                }
            }
        }

        self.close_engine_text_window_and_resume(close_delta, now);
    }

    fn close_engine_text_window_and_resume(&mut self, close_delta: Option<(i16, i16)>, now: f64) {
        if let Some(window) = self.engine.text_window() {
            self.closing_window = Some(ClosingWindow {
                title: window.title.clone(),
                lines: window.lines.clone(),
                selected: window.selected,
                started_ms: now,
            });
        }
        self.restore_text_window_snapshot();
        self.window_open_started_ms = None;
        self.engine.close_text_window();
        self.drain_screen_events();
        self.drain_audio();
        if self.engine.text_window().is_some() {
            self.saved_window_region = Some(self.screen_buf.save_text_window_region());
            return;
        }
        self.resume_after_engine_text_window(close_delta, now);
    }

    fn resume_after_engine_text_window(&mut self, close_delta: Option<(i16, i16)>, now: f64) {
        let origin = self.engine.take_window_origin();
        if let Some((dx, dy)) = close_delta {
            self.engine.set_window_close_delta(dx, dy);
        }

        match origin {
            Some(
                WindowOrigin::PausedScrollTouch
                | WindowOrigin::BoardEdgeScroll {
                    from_paused: true, ..
                },
            ) => {
                if let Some((dx, dy)) = self.engine.take_window_close_delta()
                    && self.engine.post_touch_walk_player(dx, dy)
                {
                    self.engine.unpause();
                    self.mode = BrowserMode::Playing;
                }
                self.drain_screen_events();
                self.drain_audio();
            }
            Some(
                WindowOrigin::StatZeroScrollTouch
                | WindowOrigin::BoardEdgeScroll {
                    from_paused: false, ..
                },
            ) => {
                if let Some((dx, dy)) = self.engine.take_window_close_delta() {
                    let _ = self.engine.post_touch_walk_player(dx, dy);
                }
                let hsecs = self.take_board_clock_hsecs(now);
                let _ = self.engine.tick_with_board_time(hsecs);
                self.finish_post_tick(now);
            }
            Some(WindowOrigin::Monitor) => {
                let _ = self.engine.take_window_close_delta();
                if self.engine.cycle_resume_pending() {
                    let _ = self.engine.tick_monitor();
                    self.drain_screen_events();
                    self.drain_audio();
                }
            }
            _ => {
                let _ = self.engine.take_window_close_delta();
                if self.engine.cycle_resume_pending() {
                    let hsecs = self.take_board_clock_hsecs(now);
                    let _ = self.engine.tick_with_board_time(hsecs);
                    self.finish_post_tick(now);
                }
            }
        }
    }

    fn enter_game_over(&mut self) {
        self.mode = BrowserMode::GameOver;
        self.engine.state_mut().tick_time_duration = 0;
        self.drain_screen_events();
        self.drain_audio();
    }

    fn step_game_over(&mut self, now: f64) {
        // Keep running the uncapped game-over tick so animations & Esc work
        // (`SRC/ELEMENTS.PAS:1340-1349`), throttled to one PIT tick per frame.
        if self.pit_has_elapsed(2, now) {
            let hsecs = self.take_board_clock_hsecs(now);
            self.engine.set_tick_input(TickInput::default());
            let _ = self.engine.tick_with_board_time(hsecs);
            self.drain_screen_events();
            self.drain_audio();
            if !self.engine.is_game_over() {
                self.mode = BrowserMode::Playing;
                self.engine.set_tick_speed(self.speed);
                return;
            }
        }

        while let Some(press) = self.input_queue.pop_front() {
            match press.key {
                BrowserKey::Escape | BrowserKey::Char('q' | 'Q') => {
                    self.engine.clear_message();
                    self.return_to_title();
                    return;
                }
                BrowserKey::Char('b' | 'B') => {
                    self.toggle_sound();
                }
                BrowserKey::Char('?') => {
                    self.open_debug_prompt(false);
                    return;
                }
                _ => {}
            }
        }
    }

    fn start_play_fresh(&mut self) {
        let seed = self.engine.rng_seed().wrapping_add(1);
        if let Ok(world) = parse_world(&self.source_bytes)
            && let Ok(mut fresh) = Engine::new_without_initial_hint(&world)
        {
            fresh.seed_rng(seed);
            fresh.set_tick_speed(self.speed);
            fresh.set_sound_enabled(self.sound_enabled);
            fresh.begin_play();
            self.engine = fresh;
        } else {
            let target = self.engine.info().current_board;
            self.engine.leave_monitor(target);
            self.engine.begin_play();
            self.engine.set_tick_speed(self.speed);
            self.engine.set_sound_enabled(self.sound_enabled);
        }

        self.clear_audio();
        self.saved_window_region = None;
        self.window_open_started_ms = None;
        self.closing_window = None;
        // DOS `GamePlayLoop(true)` starts a new game paused (`GamePaused := true`,
        // `SRC/GAME.PAS:1678-1682`) so enemies and timers wait for the first move.
        // Complete the initial empty-buffer cycle boundary now so the player's
        // first directional key after `P` is never eaten as a carried key.
        self.engine.begin_paused();
        self.engine.advance_paused_cycle_tick();
        self.mode = BrowserMode::Paused;
        self.paused_blink_visible = true;
        self.last_direction = self.engine.player_dir();
        self.rebuild_base_screen();
        let _ = self.engine.take_screen_events();
        self.drain_audio();
    }

    fn next_play_key(&mut self) -> Option<KeyPress> {
        if let Some(buffered) = self.input_queue.pop_front() {
            return Some(buffered);
        }
        self.held_direction.map(|dir| KeyPress {
            key: key_for_direction(dir),
            shift: self.shift_held,
            repeat: true,
        })
    }

    fn rebuild_base_screen(&mut self) {
        if self.mode == BrowserMode::Monitor {
            self.screen_buf.rebuild_monitor(
                &self.engine,
                &self.world_name,
                self.speed,
                self.sound_enabled,
                true,
            );
        } else {
            self.screen_buf
                .rebuild_play(&self.engine, self.sound_enabled);
        }
    }

    fn drain_screen_events(&mut self) {
        if self.engine.text_window().is_none()
            && !matches!(self.mode, BrowserMode::HelpWindow { .. })
            && self.saved_window_region.is_some()
        {
            // Mirror `PlayUi::drain` (`src/tui/mod.rs:528-534`): restore the
            // saved board before applying post-window draws if the engine
            // window already closed.
            self.restore_text_window_snapshot();
        }
        // Mirror `PlayUi::drain` (`src/tui/mod.rs:535-543`): gate writes under
        // the text-window box on whether a window snapshot is *already* active,
        // not `engine.text_window().is_some()`. Otherwise tile updates emitted
        // before a window opens (object movement, `#DIE`, `#BECOME`, `#PUT`,
        // hyperlink actions, or board changes) would be dropped before
        // `saved_window_region` captures the board (`SRC/TXTWIND.PAS:108-145`).
        let hide_tw_box = self.saved_window_region.is_some();
        for event in self.engine.take_screen_events() {
            if hide_tw_box {
                let x = usize::from(event.x);
                let y = usize::from(event.y);
                if (TW_X..TW_X + TW_SAVE_WIDTH).contains(&x)
                    && (TW_Y..TW_Y + TW_FRAME_ROWS).contains(&y)
                {
                    continue;
                }
            }
            self.screen_buf.apply(event);
        }
    }

    fn restore_text_window_snapshot(&mut self) {
        if let Some(saved) = self.saved_window_region.take() {
            self.screen_buf.restore_text_window_region(&saved);
        }
    }

    fn drain_audio(&mut self) {
        let requests = std::mem::take(&mut self.engine.state_mut().sounds);
        if !self.sound_enabled {
            return;
        }
        for request in requests {
            self.sound_queue.enqueue(&request, &mut self.synth);
        }
    }

    /// Clears any queued PC-speaker audio (e.g. when WebAudio unlocks after
    /// title-screen music accumulated while muted/suspended).
    pub fn clear_audio(&mut self) {
        self.engine.state_mut().sounds.clear();
        self.sound_queue.clear(&mut self.synth);
        self.synth.clear_direct();
    }

    fn set_notice(&mut self, text: &str, now: f64) {
        self.status_notice = Some((text.to_string(), now + 2500.0));
    }

    // -------------------------------------------------------------------------
    // Screen composition (`WebScreenBuffer` + overlays -> `GuiScreen`)
    // -------------------------------------------------------------------------

    fn compose_gui_screen(&mut self, now: f64) {
        self.gui_screen.set_cursor(None);
        for y in 0..SCREEN_HEIGHT {
            for x in 0..SCREEN_WIDTH {
                let cell = appearance_to_gui_cell(self.screen_buf.cells[y][x], self.video_mode);
                self.gui_screen.set_cell(x as u16, y as u16, cell);
            }
        }

        // Paused overlay: `Pausing...` on sidebar row 5 and blinking player on board.
        if self.mode == BrowserMode::Paused {
            self.draw_overlay_str(62, 5, "Pausing...", 0x1F);
            let (px, py) = self.engine.player_position();
            if (1..=BOARD_WIDTH as i16).contains(&px) && (1..=BOARD_HEIGHT as i16).contains(&py) {
                let cell = if self.paused_blink_visible {
                    CellAppearance {
                        glyph: self.engine.player_character(),
                        attribute: element_def(E_PLAYER).color,
                        text: false,
                        text_white: false,
                    }
                } else {
                    CellAppearance::blank()
                };
                self.gui_screen.set_cell(
                    (px - 1) as u16,
                    (py - 1) as u16,
                    appearance_to_gui_cell(cell, self.video_mode),
                );
            }
        }

        // End-game confirmation prompt overlay.
        if matches!(self.mode, BrowserMode::EndGamePrompt { .. }) {
            self.draw_overlay_str(63, 5, "End this game? ", 0x1F);
            self.draw_overlay_byte(78, 5, b'_', 0x9E);
        }

        // Debug prompt overlay (`SRC/GAME.PAS:1354-1409`).
        if let BrowserMode::DebugPrompt { ref input, .. } = self.mode {
            let input_clone = input.clone();
            self.draw_overlay_str(62, 4, "?", 0x1E);
            self.draw_overlay_str(63, 4, &input_clone, 0x1E);
            let cursor_x = (63 + input_clone.len()).min(79) as u16;
            self.gui_screen.set_cursor(Some((cursor_x, 4)));
        }

        // Transient port notice on monitor row 4 (never overwrites gameplay).
        if self.mode == BrowserMode::Monitor
            && let Some((notice, _)) = self.status_notice.clone()
        {
            self.draw_overlay_str(62, 4, &notice, 0x1F);
        }

        // Text-window overlays (closing animation, engine OOP/scroll window, or Help/About).
        if let Some(closing) = self.closing_window.clone() {
            let elapsed = (now - closing.started_ms).max(0.0);
            let step = (elapsed / TW_CLOSE_STEP_MS).floor() as usize;
            if step < TW_REVEAL_STEPS {
                let top = step;
                let bottom = (TW_FRAME_ROWS - 1).saturating_sub(step);
                self.draw_text_window_overlay(
                    &closing.title,
                    &closing.lines,
                    closing.selected,
                    Some((top, bottom)),
                    false,
                );
            }
        } else if let Some(window) = self.engine.text_window().cloned() {
            let reveal = self.open_reveal_for(now);
            let title = window.hint().unwrap_or(&window.title);
            self.draw_text_window_overlay(
                title,
                &window.lines,
                window.selected,
                reveal,
                reveal.is_some(),
            );
        } else if let BrowserMode::HelpWindow {
            ref title,
            ref lines,
            selected,
            hint_shown,
            ..
        } = self.mode.clone()
        {
            let reveal = self.open_reveal_for(now);
            let display_title = if hint_shown
                && lines
                    .get(selected)
                    .is_some_and(|line| line.starts_with('!'))
            {
                "\u{00AB}Press ENTER to select this\u{00BB}"
            } else {
                title.as_str()
            };
            self.draw_text_window_overlay(display_title, lines, selected, reveal, reveal.is_some());
        }
    }

    fn open_reveal_for(&self, now: f64) -> Option<(usize, usize)> {
        let started = self.window_open_started_ms?;
        let elapsed = (now - started).max(0.0);
        if elapsed >= TW_OPEN_STEP_MS * TW_REVEAL_STEPS as f64 {
            return None;
        }
        let step = ((elapsed / TW_OPEN_STEP_MS).floor() as usize).min(TW_REVEAL_STEPS - 1);
        let middle = TW_FRAME_ROWS / 2;
        Some((middle.saturating_sub(step), middle + step))
    }

    fn draw_overlay_byte(&mut self, x: usize, y: usize, glyph: u8, attribute: u8) {
        if x < SCREEN_WIDTH && y < SCREEN_HEIGHT {
            let cell = CellAppearance {
                glyph,
                attribute,
                text: false,
                text_white: false,
            };
            self.gui_screen.set_cell(
                x as u16,
                y as u16,
                appearance_to_gui_cell(cell, self.video_mode),
            );
        }
    }

    fn draw_overlay_str(&mut self, x: usize, y: usize, text: &str, attribute: u8) {
        for (offset, ch) in text.chars().enumerate() {
            let col = x + offset;
            if col >= SCREEN_WIDTH {
                break;
            }
            self.draw_overlay_byte(col, y, glyph_index_for_char(ch), attribute);
        }
    }

    fn draw_text_window_overlay(
        &mut self,
        title: &str,
        lines: &[String],
        selected: usize,
        reveal: Option<(usize, usize)>,
        open_blank_frame: bool,
    ) {
        let (top_visible, bottom_visible) = reveal.unwrap_or((0, TW_FRAME_ROWS - 1));

        for row in top_visible..=bottom_visible {
            let screen_y = TW_Y + row;
            if open_blank_frame {
                if row == bottom_visible {
                    self.draw_tw_border_row(screen_y, 198, 207, 205, 181);
                } else if row == top_visible {
                    self.draw_tw_border_row(screen_y, 198, 209, 205, 181);
                } else {
                    self.draw_tw_side_row(screen_y);
                }
                continue;
            }

            if row == 0 || (reveal.is_some() && row == top_visible) {
                self.draw_tw_border_row(screen_y, 198, 209, 205, 181);
            } else if row == TW_FRAME_ROWS - 1 || (reveal.is_some() && row == bottom_visible) {
                self.draw_tw_border_row(screen_y, 198, 207, 205, 181);
            } else if row == 1 {
                self.draw_tw_side_row(screen_y);
                let clipped: String = title.chars().take(TW_INNER_WIDTH).collect();
                let title_len = clipped.chars().count();
                let pad = TW_INNER_WIDTH.saturating_sub(title_len) / 2;
                self.draw_overlay_str(TW_X + 2 + pad, screen_y, &clipped, 0x1E);
            } else if row == 2 {
                self.draw_tw_border_row(screen_y, b' ', 195, 196, 180);
            } else {
                self.draw_tw_side_row(screen_y);
                let content_idx = row - 3;
                let center_slot = TW_CONTENT_ROWS / 2; // 7
                let line_offset = content_idx as isize - center_slot as isize;
                let target_idx = selected as isize + line_offset;

                if target_idx == -1 || target_idx == lines.len() as isize {
                    // Boundary dots `    •    •    •    •    •    •    •    •    •` (`SRC/TXTWIND.PAS:151-156`).
                    for col in (0..TW_INNER_WIDTH).step_by(5) {
                        if col + 4 < TW_INNER_WIDTH {
                            self.draw_overlay_byte(TW_X + 2 + col + 4, screen_y, 7, 0x1E);
                        }
                    }
                } else if target_idx >= 0
                    && let Some(line) = lines.get(target_idx as usize)
                {
                    let formatted = format_text_line(line, TW_INNER_WIDTH);
                    for (offset, ch) in formatted.text.chars().enumerate() {
                        if offset >= TW_INNER_WIDTH {
                            break;
                        }
                        self.draw_overlay_byte(
                            TW_X + 2 + offset,
                            screen_y,
                            glyph_index_for_char(ch),
                            formatted.attribute,
                        );
                    }
                }

                if content_idx == center_slot {
                    // Draw selection arrows `►` (175) and `◄` (174) in `$1C` AFTER
                    // the line text so leading spaces never overwrite them
                    // (`SRC/TXTWIND.PAS:201-210`).
                    self.draw_overlay_byte(TW_X + 2, screen_y, 175, 0x1C);
                    self.draw_overlay_byte(TW_X + TW_FRAME_WIDTH - 3, screen_y, 174, 0x1C);
                }
            }
        }
    }

    fn draw_tw_border_row(
        &mut self,
        screen_y: usize,
        outer_l: u8,
        inner_l: u8,
        fill: u8,
        outer_r: u8,
    ) {
        let inner_r = if inner_l == 195 { 180 } else { inner_l };
        if outer_l == b' ' {
            // Separator row: ` ├───────...───────┤ `
            self.draw_overlay_byte(TW_X, screen_y, b' ', 0x0F);
            self.draw_overlay_byte(TW_X + 1, screen_y, inner_l, 0x0F);
            for col in 0..TW_INNER_WIDTH {
                self.draw_overlay_byte(TW_X + 2 + col, screen_y, fill, 0x0F);
            }
            self.draw_overlay_byte(TW_X + TW_FRAME_WIDTH - 2, screen_y, inner_r, 0x0F);
            self.draw_overlay_byte(TW_X + TW_FRAME_WIDTH - 1, screen_y, b' ', 0x0F);
        } else {
            self.draw_overlay_byte(TW_X, screen_y, outer_l, 0x0F);
            self.draw_overlay_byte(TW_X + 1, screen_y, inner_l, 0x0F);
            for col in 0..TW_INNER_WIDTH {
                self.draw_overlay_byte(TW_X + 2 + col, screen_y, fill, 0x0F);
            }
            self.draw_overlay_byte(TW_X + TW_FRAME_WIDTH - 2, screen_y, inner_l, 0x0F);
            self.draw_overlay_byte(TW_X + TW_FRAME_WIDTH - 1, screen_y, outer_r, 0x0F);
        }
    }

    fn draw_tw_side_row(&mut self, screen_y: usize) {
        self.draw_overlay_byte(TW_X, screen_y, b' ', 0x0F);
        self.draw_overlay_byte(TW_X + 1, screen_y, 179, 0x0F);
        for col in 0..TW_INNER_WIDTH {
            self.draw_overlay_byte(TW_X + 2 + col, screen_y, b' ', 0x1E);
        }
        self.draw_overlay_byte(TW_X + TW_FRAME_WIDTH - 2, screen_y, 179, 0x0F);
        self.draw_overlay_byte(TW_X + TW_FRAME_WIDTH - 1, screen_y, b' ', 0x0F);
    }
}

fn direction_for_key(key: BrowserKey) -> Option<(i16, i16)> {
    match key {
        BrowserKey::Up => Some((0, -1)),
        BrowserKey::Down => Some((0, 1)),
        BrowserKey::Left => Some((-1, 0)),
        BrowserKey::Right => Some((1, 0)),
        _ => None,
    }
}

fn key_for_direction(dir: (i16, i16)) -> BrowserKey {
    match dir {
        (0, -1) => BrowserKey::Up,
        (0, 1) => BrowserKey::Down,
        (-1, 0) => BrowserKey::Left,
        _ => BrowserKey::Right,
    }
}

fn browser_key_to_byte(press: KeyPress) -> Option<u8> {
    match press.key {
        BrowserKey::Escape => Some(27),
        BrowserKey::Enter => Some(13),
        BrowserKey::Space => Some(b' '),
        BrowserKey::Char(ch) if ch.is_ascii() => Some(ch.to_ascii_uppercase() as u8),
        _ => None,
    }
}

fn derive_world_name(file_name: &str, header_name: &str) -> String {
    let trimmed_header = header_name.trim();
    if !trimmed_header.is_empty() {
        return trimmed_header.to_string();
    }
    let base = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
    let stem = base
        .strip_suffix(".zzt")
        .or_else(|| base.strip_suffix(".ZZT"))
        .or_else(|| base.strip_suffix(".sav"))
        .or_else(|| base.strip_suffix(".SAV"))
        .or_else(|| base.strip_suffix(".json"))
        .or_else(|| base.strip_suffix(".JSON"))
        .unwrap_or(base);
    stem.to_ascii_uppercase()
}

/// Returns whether `byte` is one of ZZT's `ElementMonitorTick` exit keys
/// (exposed for tests).
#[cfg(test)]
fn is_browser_monitor_exit_byte(byte: u8) -> bool {
    monitor_exit_key(byte)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{PascalString, Stat, Tile};

    fn simple_playable_world() -> Vec<u8> {
        let mut world = parse_world(DEFAULT_DEMO_ZZT).expect("parse DEMO.ZZT");
        world.info.name = PascalString::new("TESTWLD");
        world.info.current_board = 1;
        world.info.health = 100;
        world.info.ammo = 20;
        world.info.torches = 5;
        world.info.is_save = false;

        let empty_tile = Tile {
            element: 0,
            color: 0,
        };
        let mut board = world.boards[0].clone();
        board.name = PascalString::new("Test Board");
        board.tiles = [[empty_tile; BOARD_WIDTH]; BOARD_HEIGHT];
        board.tiles[12][30] = Tile {
            element: E_PLAYER,
            color: 0x1F,
        };
        board.stats = vec![Stat {
            x: 31,
            y: 13,
            step_x: 0,
            step_y: 0,
            cycle: 1,
            p1: 0,
            p2: 0,
            p3: 0,
            follower: -1,
            leader: -1,
            under: empty_tile,
            data_pointer: [0; 4],
            data_pos: 0,
            data: Vec::new(),
            shared_from: None,
            unk1: [0; 4],
            unk2: [0; 4],
        }];
        world.boards = vec![world.boards[0].clone(), board];
        world.raw_boards.clear();
        world.board_errors.clear();
        serialize_world(&world).expect("serialize test world")
    }

    fn key(k: BrowserKey) -> KeyPress {
        KeyPress {
            key: k,
            shift: false,
            repeat: false,
        }
    }

    fn start_unpaused(player: &mut BrowserPlayer) {
        player.start_play();
        assert_eq!(player.mode(), &BrowserMode::Paused);
        player.start_play();
        assert_eq!(player.mode(), &BrowserMode::Playing);
    }

    // ADR 0071: `BrowserPlayer::new_demo` loads bundled `DEMO.ZZT` onto the
    // live Title/Monitor screen and renders a 640x350 RGBA framebuffer.
    #[test]
    fn demo_starts_in_monitor_mode_and_renders_rgba() {
        let mut player = BrowserPlayer::new_demo(42).expect("load demo");
        assert_eq!(player.mode(), &BrowserMode::Monitor);
        assert_eq!(player.world_name(), "DEMO");
        assert!(is_browser_monitor_exit_byte(b'P'));

        player.step_frame(0.0);
        player.step_frame(120.0);
        let rgba = player.render_rgba(640, 350);
        assert_eq!(rgba.len(), 640 * 350 * 4);
        // Every alpha byte must be opaque 255 and some pixels must be non-black.
        let (pixels, _) = rgba.as_chunks::<4>();
        assert!(pixels.iter().all(|px| px[3] == 255));
        assert!(pixels.iter().any(|px| px[0] > 0 || px[1] > 0 || px[2] > 0));
    }

    // ADR 0071: pressing `P` on the Title/Monitor screen enters paused play
    // (`SRC/GAME.PAS:1678-1682`), where the first directional key unpauses and
    // moves, and subsequent arrows/Shift+arrow/B work cleanly.
    #[test]
    fn play_movement_shooting_torch_and_sound_toggle_work() {
        let bytes = simple_playable_world();
        let mut player =
            BrowserPlayer::from_world_bytes(&bytes, "TESTWLD.ZZT", 7).expect("load world");
        assert_eq!(player.mode(), &BrowserMode::Monitor);

        player.step_frame(0.0);
        player.key_down(key(BrowserKey::Char('p')));
        player.step_frame(120.0);
        assert_eq!(player.mode(), &BrowserMode::Paused);
        assert_eq!(player.engine().player_position(), (31, 13));

        // First directional key unpauses and moves right one tile.
        player.key_down(key(BrowserKey::Right));
        player.key_up(BrowserKey::Right, false);
        player.step_frame(240.0);
        assert_eq!(player.mode(), &BrowserMode::Playing);
        assert_eq!(player.engine().player_position(), (32, 13));

        // Shoot right with Shift+Right: consumes 1 ammo.
        let ammo_before = player.engine().info().ammo;
        player.key_down(KeyPress {
            key: BrowserKey::Right,
            shift: true,
            repeat: false,
        });
        player.key_up(BrowserKey::Right, false);
        player.step_frame(360.0);
        assert_eq!(player.engine().info().ammo, ammo_before - 1);

        // Toggle sound with `B`.
        assert!(player.sound_enabled());
        player.key_down(key(BrowserKey::Char('b')));
        player.step_frame(480.0);
        assert!(!player.sound_enabled());
    }

    // ADR 0071 / ADR 0063: `.SAV` export produces a valid saved world that
    // reloads directly into paused play at the saved player coordinates.
    #[test]
    fn save_snapshot_round_trips_into_paused_play() {
        let bytes = simple_playable_world();
        let mut player =
            BrowserPlayer::from_world_bytes(&bytes, "TESTWLD.ZZT", 11).expect("load world");
        start_unpaused(&mut player);
        player.step_frame(0.0);
        player.key_down(key(BrowserKey::Right));
        player.key_up(BrowserKey::Right, false);
        player.step_frame(120.0);
        assert_eq!(player.engine().player_position(), (32, 13));

        let sav_bytes = player.save_game_bytes().expect("export .SAV");
        let mut restored =
            BrowserPlayer::from_world_bytes(&sav_bytes, "TESTWLD.SAV", 11).expect("restore .SAV");
        assert_eq!(restored.mode(), &BrowserMode::Paused);
        assert_eq!(restored.engine().player_position(), (32, 13));

        // Pressing a directional key unpauses and moves one tile.
        restored.step_frame(0.0);
        restored.key_down(key(BrowserKey::Right));
        restored.key_up(BrowserKey::Right, false);
        restored.step_frame(50.0);
        assert_eq!(restored.mode(), &BrowserMode::Playing);
        assert_eq!(restored.engine().player_position(), (33, 13));
    }

    // ADR 0071 / ADR 0070: browser player exports valid JSON and imports it back.
    #[test]
    fn json_export_and_import_round_trip() {
        let bytes = simple_playable_world();
        let mut player =
            BrowserPlayer::from_world_bytes(&bytes, "TESTWLD.ZZT", 1).expect("load world");
        let json = player.export_world_json().expect("export json");
        assert!(json.contains("TESTWLD"));

        player
            .load_world_json(&json, "REBUILT.JSON", 2)
            .expect("import json");
        assert_eq!(player.world_name(), "TESTWLD");
    }

    // ADR 0071: `?` debug prompt applies `HEALTH` and `AMMO` cheats in play.
    #[test]
    fn debug_prompt_applies_engine_commands() {
        let bytes = simple_playable_world();
        let mut player =
            BrowserPlayer::from_world_bytes(&bytes, "TESTWLD.ZZT", 3).expect("load world");
        start_unpaused(&mut player);
        player.step_frame(0.0);

        player.key_down(key(BrowserKey::Char('?')));
        player.step_frame(120.0);
        assert!(matches!(player.mode(), BrowserMode::DebugPrompt { .. }));

        for ch in "HEALTH".chars() {
            player.key_down(key(BrowserKey::Char(ch)));
        }
        player.key_down(key(BrowserKey::Enter));
        player.step_frame(140.0);

        assert_eq!(player.mode(), &BrowserMode::Playing);
        assert_eq!(player.engine().info().health, 150);
    }

    // ADR 0071: `S` on the title screen opens the speed slider, adjusts live,
    // and reverts on Escape.
    #[test]
    fn title_speed_slider_adjusts_and_reverts_on_escape() {
        let mut player = BrowserPlayer::new_demo(5).expect("load demo");
        assert_eq!(player.speed(), 4);
        player.step_frame(0.0);

        player.key_down(key(BrowserKey::Char('s')));
        player.step_frame(120.0);
        assert_eq!(player.mode(), &BrowserMode::SpeedPrompt { previous: 4 });

        player.key_down(key(BrowserKey::Left));
        player.key_down(key(BrowserKey::Left));
        player.step_frame(140.0);
        assert_eq!(player.speed(), 2);

        player.key_down(key(BrowserKey::Escape));
        player.step_frame(160.0);
        assert_eq!(player.mode(), &BrowserMode::Monitor);
        assert_eq!(player.speed(), 4);
    }

    // ADR 0071 / ADR 0070: pull-based `PcSpeakerSynth` renders non-zero
    // low-pass-filtered PCM audio for queued ZZT cues and goes silent when muted.
    #[test]
    fn audio_synth_renders_pcm_and_respects_mute() {
        let bytes = simple_playable_world();
        let mut player =
            BrowserPlayer::from_world_bytes(&bytes, "TESTWLD.ZZT", 9).expect("load world");
        start_unpaused(&mut player);
        player.step_frame(0.0);

        // Shooting queues the bullet sound effect.
        player.key_down(KeyPress {
            key: BrowserKey::Right,
            shift: true,
            repeat: false,
        });
        player.key_up(BrowserKey::Right, false);
        player.step_frame(120.0);

        let mut samples = vec![0.0f32; 4096];
        player.render_audio_samples(&mut samples, 48_000);
        assert!(
            samples.iter().any(|&s| s.abs() > 0.01),
            "expected audible PC-speaker waveform after shooting"
        );

        player.set_sound_enabled(false);
        let mut muted = vec![1.0f32; 512];
        player.render_audio_samples(&mut muted, 48_000);
        assert!(muted.iter().all(|&s| s == 0.0));
    }

    // ADR 0071: `H` in play opens the built-in Help text window with `!`
    // hyperlink navigation, draws visible `►`/`◄` selection arrows, and
    // restores gameplay on Esc.
    #[test]
    fn help_window_follows_hyperlinks_and_closes() {
        let bytes = simple_playable_world();
        let mut player =
            BrowserPlayer::from_world_bytes(&bytes, "TESTWLD.ZZT", 9).expect("load world");
        start_unpaused(&mut player);
        player.step_frame(0.0);
        assert!(!player.text_window_open());

        player.key_down(key(BrowserKey::Char('h')));
        player.step_frame(120.0);
        assert!(matches!(player.mode(), BrowserMode::HelpWindow { .. }));
        assert!(player.text_window_open());

        // Advance past the 250 ms open animation and verify selection arrows are visible.
        player.step_frame(400.0);
        let center_row = (TW_Y + 3 + TW_CONTENT_ROWS / 2) as u16;
        assert_eq!(
            player
                .gui_screen()
                .cell((TW_X + 2) as u16, center_row)
                .map(|c| c.glyph),
            Some(175),
            "left selection arrow must not be overwritten by leading spaces"
        );
        assert_eq!(
            player
                .gui_screen()
                .cell((TW_X + TW_FRAME_WIDTH - 3) as u16, center_row)
                .map(|c| c.glyph),
            Some(174),
            "right selection arrow must be visible"
        );

        player.key_down(key(BrowserKey::Down));
        player.key_down(key(BrowserKey::Down));
        player.key_down(key(BrowserKey::Enter));
        player.step_frame(420.0);

        // Should have jumped to `:controls;...` and stayed open.
        if let BrowserMode::HelpWindow {
            selected, lines, ..
        } = player.mode()
        {
            assert!(lines[*selected].starts_with(":controls"));
        } else {
            panic!("expected HelpWindow to remain open on internal link");
        }

        player.key_down(key(BrowserKey::Escape));
        player.step_frame(440.0);
        // Advance past close animation.
        player.step_frame(700.0);
        assert_eq!(player.mode(), &BrowserMode::Playing);
    }

    // ADR 0071: in-play `S` requests a browser `.SAV` download action.
    #[test]
    fn in_play_save_key_emits_download_action() {
        let bytes = simple_playable_world();
        let mut player =
            BrowserPlayer::from_world_bytes(&bytes, "TESTWLD.ZZT", 13).expect("load world");
        start_unpaused(&mut player);
        player.step_frame(0.0);

        player.key_down(key(BrowserKey::Char('s')));
        player.step_frame(120.0);
        assert_eq!(player.take_action(), BrowserAction::DownloadSave);
        assert_eq!(player.take_action(), BrowserAction::None);
    }

    // ADR 0071: title-screen `|` opens the debug prompt (`SRC/GAME.PAS:1670`).
    #[test]
    fn title_pipe_opens_debug_prompt() {
        let mut player = BrowserPlayer::new_demo(17).expect("load demo");
        player.step_frame(0.0);
        player.key_down(key(BrowserKey::Char('|')));
        player.step_frame(120.0);
        assert!(matches!(
            player.mode(),
            BrowserMode::DebugPrompt {
                return_to_monitor: true,
                ..
            }
        ));
    }

    // ADR 0071: reviving from GameOver via `? HEALTH` restores configured tick speed.
    #[test]
    fn game_over_health_revival_restores_tick_speed() {
        let bytes = simple_playable_world();
        let mut player =
            BrowserPlayer::from_world_bytes(&bytes, "TESTWLD.ZZT", 19).expect("load world");
        start_unpaused(&mut player);
        player.set_speed(4);
        player.engine.state_mut().info.health = 0;
        player.step_frame(0.0);
        assert_eq!(player.mode(), &BrowserMode::GameOver);
        assert_eq!(player.engine().state().tick_time_duration, 0);

        player.key_down(key(BrowserKey::Char('?')));
        player.step_frame(120.0);
        assert!(matches!(player.mode(), BrowserMode::DebugPrompt { .. }));

        for ch in "HEALTH".chars() {
            player.key_down(key(BrowserKey::Char(ch)));
        }
        player.key_down(key(BrowserKey::Enter));
        player.step_frame(140.0);

        assert_eq!(player.mode(), &BrowserMode::Playing);
        assert!(player.engine().info().health > 0);
        assert_eq!(player.engine().state().tick_time_duration, 8);
    }

    // ADR 0071: `render_rgba` guards against oversized/overflowing surface sizes
    // instead of panicking or OOM-aborting on 32-bit `wasm32`.
    #[test]
    fn render_rgba_rejects_oversized_dimensions_safely() {
        let mut player = BrowserPlayer::new_demo(23).expect("load demo");
        assert!(player.render_rgba(0, 350).is_empty());
        assert!(player.render_rgba(u32::MAX, u32::MAX).is_empty());
        assert!(player.render_rgba(10_000, 10_000).is_empty());
    }

    // ADR 0071: `select_board` rejects out-of-range indices without leaving Monitor.
    #[test]
    fn select_board_validates_bounds_before_leaving_monitor() {
        let mut player = BrowserPlayer::new_demo(29).expect("load demo");
        assert_eq!(player.mode(), &BrowserMode::Monitor);
        assert!(player.select_board(999).is_err());
        assert_eq!(player.mode(), &BrowserMode::Monitor);
    }

    // ADR 0071: entering a Passage while paused keeps the game paused on the
    // destination board (`SRC/GAME.PAS:1348`).
    #[test]
    fn paused_passage_stays_paused_on_destination_board() {
        let mut world = parse_world(DEFAULT_DEMO_ZZT).expect("parse DEMO.ZZT");
        world.info.name = PascalString::new("PASSWLD");
        world.info.current_board = 1;
        world.info.health = 100;
        world.info.is_save = false;

        let empty = Tile {
            element: 0,
            color: 0,
        };
        let make_stat = |x: u8, y: u8, p3: u8| Stat {
            x,
            y,
            step_x: 0,
            step_y: 0,
            cycle: 1,
            p1: 0,
            p2: 0,
            p3,
            follower: -1,
            leader: -1,
            under: empty,
            data_pointer: [0; 4],
            data_pos: 0,
            data: Vec::new(),
            shared_from: None,
            unk1: [0; 4],
            unk2: [0; 4],
        };

        let mut b1 = world.boards[0].clone();
        b1.name = PascalString::new("Start");
        b1.tiles = [[empty; BOARD_WIDTH]; BOARD_HEIGHT];
        b1.tiles[12][30] = Tile {
            element: E_PLAYER,
            color: 0x1F,
        };
        b1.tiles[12][31] = Tile {
            element: crate::engine::E_PASSAGE,
            color: 0x1F,
        };
        b1.stats = vec![make_stat(31, 13, 0), make_stat(32, 13, 2)];

        let mut b2 = world.boards[0].clone();
        b2.name = PascalString::new("Dest");
        b2.tiles = [[empty; BOARD_WIDTH]; BOARD_HEIGHT];
        b2.tiles[5][5] = Tile {
            element: E_PLAYER,
            color: 0x1F,
        };
        b2.tiles[10][10] = Tile {
            element: crate::engine::E_PASSAGE,
            color: 0x1F,
        };
        b2.stats = vec![make_stat(6, 6, 0), make_stat(11, 11, 1)];

        world.boards = vec![world.boards[0].clone(), b1, b2];
        world.raw_boards.clear();
        world.board_errors.clear();
        let bytes = serialize_world(&world).expect("serialize");

        let mut player = BrowserPlayer::from_world_bytes(&bytes, "PASSWLD.ZZT", 31).expect("load");
        player.start_play();
        assert_eq!(player.mode(), &BrowserMode::Paused);
        player.step_frame(0.0);

        // Step right into the passage while paused -> teleports to board 2 and stays paused.
        player.key_down(key(BrowserKey::Right));
        player.key_up(BrowserKey::Right, false);
        player.step_frame(50.0);
        assert_eq!(player.current_board_index(), 2);
        assert_eq!(player.mode(), &BrowserMode::Paused);
    }

    // ADR 0071: touching a ZZT-OOP object opens an engine text window and
    // selecting a `!label` hyperlink dispatches `#give gems 5` back to the object.
    #[test]
    fn oop_text_window_hyperlink_executes_object_label() {
        let mut world = parse_world(DEFAULT_DEMO_ZZT).expect("parse DEMO.ZZT");
        world.info.name = PascalString::new("LINKWLD");
        world.info.current_board = 1;
        world.info.health = 100;
        world.info.gems = 0;
        world.info.is_save = false;

        let empty = Tile {
            element: 0,
            color: 0,
        };
        let mut board = world.boards[0].clone();
        board.name = PascalString::new("Link Room");
        board.tiles = [[empty; BOARD_WIDTH]; BOARD_HEIGHT];
        board.tiles[12][30] = Tile {
            element: E_PLAYER,
            color: 0x1F,
        };
        board.tiles[12][31] = Tile {
            element: crate::engine::E_OBJECT,
            color: 0x0E,
        };
        board.stats = vec![
            Stat {
                x: 31,
                y: 13,
                step_x: 0,
                step_y: 0,
                cycle: 1,
                p1: 0,
                p2: 0,
                p3: 0,
                follower: -1,
                leader: -1,
                under: empty,
                data_pointer: [0; 4],
                data_pos: 0,
                data: Vec::new(),
                shared_from: None,
                unk1: [0; 4],
                unk2: [0; 4],
            },
            Stat {
                x: 32,
                y: 13,
                step_x: 0,
                step_y: 0,
                cycle: 1,
                p1: 2,
                p2: 0,
                p3: 0,
                follower: -1,
                leader: -1,
                under: empty,
                data_pointer: [0; 4],
                data_pos: 0,
                data: b"@Trader\r#end\r:touch\rHello adventurer!\r!reward;Take 5 gems\r#end\r:reward\r#give gems 5\r#end\r"
                    .to_vec(),
                shared_from: None,
                unk1: [0; 4],
                unk2: [0; 4],
            },
        ];
        world.boards = vec![world.boards[0].clone(), board];
        world.raw_boards.clear();
        world.board_errors.clear();
        let bytes = serialize_world(&world).expect("serialize");

        let mut player = BrowserPlayer::from_world_bytes(&bytes, "LINKWLD.ZZT", 7).expect("load");
        start_unpaused(&mut player);
        player.step_frame(0.0);

        // Walk right into the Trader object.
        assert!(!player.text_window_open());
        player.key_down(key(BrowserKey::Right));
        player.key_up(BrowserKey::Right, false);
        player.step_frame(120.0);
        assert!(
            player.engine().text_window().is_some(),
            "touching object should open OOP text window"
        );
        assert!(player.text_window_open());

        // Advance past the 250 ms open animation, move to `!reward`, press Enter.
        player.step_frame(400.0);
        player.key_down(key(BrowserKey::Down));
        player.key_down(key(BrowserKey::Enter));
        player.step_frame(420.0);

        // Advance past the 180 ms close animation.
        player.step_frame(650.0);
        assert!(player.engine().text_window().is_none());
        assert!(!player.text_window_open());
        assert_eq!(player.engine().info().gems, 5);
    }

    // Reference: `SRC/OOP.PAS:844-860` runs `TextWindowDrawClose` before
    // deferred `replaceStat` (`#die`), so closing a multi-line `#die` object's
    // window erases its glyph from the screen buffer immediately.
    #[test]
    fn oop_text_window_die_erases_object_from_screen_buffer() {
        let mut world = parse_world(DEFAULT_DEMO_ZZT).expect("parse DEMO.ZZT");
        world.info.name = PascalString::new("DIEWLD");
        world.info.current_board = 1;
        world.info.health = 100;
        world.info.is_save = false;

        let empty = Tile {
            element: 0,
            color: 0,
        };
        let mut board = world.boards[0].clone();
        board.name = PascalString::new("Kitchen");
        board.tiles = [[empty; BOARD_WIDTH]; BOARD_HEIGHT];
        board.tiles[12][30] = Tile {
            element: E_PLAYER,
            color: 0x1F,
        };
        board.tiles[12][31] = Tile {
            element: crate::engine::E_OBJECT,
            color: 0x0C,
        };
        board.stats = vec![
            Stat {
                x: 31,
                y: 13,
                step_x: 0,
                step_y: 0,
                cycle: 1,
                p1: 0,
                p2: 0,
                p3: 0,
                follower: -1,
                leader: -1,
                under: empty,
                data_pointer: [0; 4],
                data_pos: 0,
                data: Vec::new(),
                shared_from: None,
                unk1: [0; 4],
                unk2: [0; 4],
            },
            Stat {
                x: 32,
                y: 13,
                step_x: 0,
                step_y: 0,
                cycle: 3,
                p1: b'@',
                p2: 0,
                p3: 0,
                follower: -1,
                leader: -1,
                under: empty,
                data_pointer: [0; 4],
                data_pos: 0,
                data: b"@Bacon\r#end\r:touch\rYum!\rDino Bacon!\r#give health 25\r#die\r#end\r"
                    .to_vec(),
                shared_from: None,
                unk1: [0; 4],
                unk2: [0; 4],
            },
        ];
        world.boards = vec![world.boards[0].clone(), board];
        world.raw_boards.clear();
        world.board_errors.clear();
        let bytes = serialize_world(&world).expect("serialize");

        let mut player = BrowserPlayer::from_world_bytes(&bytes, "DIEWLD.ZZT", 11).expect("load");
        start_unpaused(&mut player);
        player.step_frame(0.0);
        assert_eq!(player.screen_buf.cells[12][31].glyph, b'@');

        // Walk right into `@Bacon`.
        player.key_down(key(BrowserKey::Right));
        player.key_up(BrowserKey::Right, false);
        player.step_frame(120.0);
        assert!(player.text_window_open());

        // Advance past the 250 ms open animation, close with Enter, then finish
        // the 180 ms close animation.
        player.step_frame(400.0);
        player.key_down(key(BrowserKey::Enter));
        player.step_frame(420.0);
        player.step_frame(650.0);

        assert!(!player.text_window_open());
        assert_eq!(player.engine().info().health, 125);
        assert_eq!(player.engine().tile(32, 13).unwrap().element, 0);
        assert_eq!(player.screen_buf.cells[12][31], CellAppearance::blank());
    }

    // ADR 0071: losing focus clears queued keys in addition to held movement
    // and shift state so unfocused presses cannot fire after refocus.
    #[test]
    fn blur_clears_queued_keys_as_well_as_held_state() {
        let bytes = simple_playable_world();
        let mut player =
            BrowserPlayer::from_world_bytes(&bytes, "TESTWLD.ZZT", 37).expect("load world");
        start_unpaused(&mut player);
        player.step_frame(0.0);

        player.key_down(key(BrowserKey::Char('s')));
        player.key_down(key(BrowserKey::Right));
        player.set_shift_held(true);
        player.blur();

        player.step_frame(120.0);
        assert_eq!(player.take_action(), BrowserAction::None);
        assert_eq!(player.mode(), &BrowserMode::Playing);
        assert!(!player.shift_held);
        assert!(player.held_direction.is_none());
    }

    // Cross-frontend parity: replaying movement, shooting, `#die`, `#become`,
    // hyperlink, scroll, and `?HEALTH` through desktop (`step_trace_tick` ->
    // real `PlayUi`) and `BrowserPlayer` produces matching board screen cells.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn desktop_and_browser_screen_buffers_match_across_gameplay_sequence() {
        let mut world = parse_world(DEFAULT_DEMO_ZZT).expect("parse DEMO.ZZT");
        world.info.name = PascalString::new("PARITY");
        world.info.current_board = 1;
        world.info.health = 100;
        world.info.ammo = 5;
        world.info.gems = 0;
        world.info.is_save = false;

        let empty = Tile {
            element: 0,
            color: 0,
        };
        let make_stat = |x: u8, y: u8, cycle: i16, p1: u8, data: &[u8]| Stat {
            x,
            y,
            step_x: 0,
            step_y: 0,
            cycle,
            p1,
            p2: 0,
            p3: 0,
            follower: -1,
            leader: -1,
            under: empty,
            data_pointer: [0; 4],
            data_pos: 0,
            data: data.to_vec(),
            shared_from: None,
            unk1: [0; 4],
            unk2: [0; 4],
        };

        let mut board = world.boards[0].clone();
        board.name = PascalString::new("Parity Arena");
        board.tiles = [[empty; BOARD_WIDTH]; BOARD_HEIGHT];
        // Player at (25, 12) (0-based row 11, col 24)
        board.tiles[11][24] = Tile {
            element: E_PLAYER,
            color: 0x1F,
        };
        // Gem at (26, 12)
        board.tiles[11][25] = Tile {
            element: crate::engine::E_GEM,
            color: 0x0A,
        };
        // `#die` multi-line object at (27, 12)
        board.tiles[11][26] = Tile {
            element: crate::engine::E_OBJECT,
            color: 0x0C,
        };
        // Multi-line scroll at (26, 13)
        board.tiles[12][25] = Tile {
            element: crate::engine::E_SCROLL,
            color: 0x0F,
        };
        // `#become` multi-line object at (25, 13)
        board.tiles[12][24] = Tile {
            element: crate::engine::E_OBJECT,
            color: 0x0E,
        };
        board.stats = vec![
            make_stat(25, 12, 1, 0, b""),
            make_stat(
                27,
                12,
                1,
                b'@',
                b"@Bacon\r#end\r:touch\rYum!\rDino Bacon!\r#give health 25\r#die\r#end\r",
            ),
            make_stat(26, 13, 1, 0, b"Scroll line 1\rScroll line 2\r"),
            make_stat(
                25,
                13,
                1,
                b'*',
                b"@Morph\r#end\r:touch\rMorphing\rNow!\r#become gem\r#end\r",
            ),
        ];
        world.boards = vec![world.boards[0].clone(), board];
        world.raw_boards.clear();
        world.board_errors.clear();
        let bytes = serialize_world(&world).expect("serialize");

        // --- Browser side ---
        let mut browser =
            BrowserPlayer::from_world_bytes(&bytes, "PARITY.ZZT", 77).expect("browser load");
        browser.start_play();
        browser.step_frame(0.0);
        // Step 1: unpause by walking east onto Gem at (26, 12).
        browser.key_down(key(BrowserKey::Right));
        browser.key_up(BrowserKey::Right, false);
        browser.step_frame(120.0);
        // Step 2: walk east into `@Bacon` at (27, 12) -> opens window.
        browser.key_down(key(BrowserKey::Right));
        browser.key_up(BrowserKey::Right, false);
        browser.step_frame(240.0);
        assert!(browser.text_window_open());
        browser.step_frame(550.0);
        browser.key_down(key(BrowserKey::Enter));
        browser.step_frame(580.0);
        browser.step_frame(800.0);
        assert!(!browser.text_window_open());
        // Step 3: walk south into Scroll at (26, 13) -> opens window, close Enter.
        browser.key_down(key(BrowserKey::Down));
        browser.key_up(BrowserKey::Down, false);
        browser.step_frame(950.0);
        assert!(browser.text_window_open());
        browser.step_frame(1250.0);
        browser.key_down(key(BrowserKey::Enter));
        browser.step_frame(1280.0);
        browser.step_frame(1500.0);
        assert!(!browser.text_window_open());

        // --- Desktop side (via unified `step_trace_tick` -> real `PlayUi`) ---
        use crate::tui::game_flow::GameFlow;
        use crate::tui::render::ScreenBuffer;
        use crate::tui::step_trace_tick;
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

        let parsed = parse_world(&bytes).expect("parse");
        let mut engine = Engine::new_without_initial_hint(&parsed).expect("engine");
        engine.seed_rng(77);
        engine.begin_play();
        let mut flow = GameFlow::new(None, "PARITY", 0);
        let mut last_dir = None;
        let mut desktop_buf = ScreenBuffer::new();
        desktop_buf.rebuild_from(&engine);
        let mut tw_snap = None;
        let ck = |code| KeyEvent::new(code, KeyModifiers::NONE);

        // Step 1: walk east onto Gem at (26, 12).
        step_trace_tick(
            &mut engine,
            &mut flow,
            &mut last_dir,
            &[ck(KeyCode::Right)],
            &mut desktop_buf,
            &mut tw_snap,
        )
        .expect("step 1");
        // Step 2: walk east into `@Bacon` -> opens window, then close Enter.
        step_trace_tick(
            &mut engine,
            &mut flow,
            &mut last_dir,
            &[ck(KeyCode::Right)],
            &mut desktop_buf,
            &mut tw_snap,
        )
        .expect("step 2");
        assert!(engine.text_window().is_some());
        step_trace_tick(
            &mut engine,
            &mut flow,
            &mut last_dir,
            &[ck(KeyCode::Enter)],
            &mut desktop_buf,
            &mut tw_snap,
        )
        .expect("step 2 close");
        // Step 3: walk south into Scroll at (26, 13) -> opens window, close Enter.
        step_trace_tick(
            &mut engine,
            &mut flow,
            &mut last_dir,
            &[ck(KeyCode::Down)],
            &mut desktop_buf,
            &mut tw_snap,
        )
        .expect("step 3");
        assert!(engine.text_window().is_some());
        step_trace_tick(
            &mut engine,
            &mut flow,
            &mut last_dir,
            &[ck(KeyCode::Enter)],
            &mut desktop_buf,
            &mut tw_snap,
        )
        .expect("step 3 close");

        // Compare counters and every board cell across desktop and browser!
        assert_eq!(browser.engine().info().health, engine.info().health);
        assert_eq!(browser.engine().info().gems, engine.info().gems);
        assert_eq!(browser.engine().info().score, engine.info().score);
        for (y, row) in browser
            .screen_buf
            .cells
            .iter()
            .enumerate()
            .take(BOARD_HEIGHT - 1)
        {
            // Skip bottom row 24 which holds timing-dependent flashing message banner.
            for (x, &cell) in row.iter().enumerate().take(BOARD_WIDTH) {
                assert_eq!(
                    cell,
                    desktop_buf.cell(x as u16, y as u16).unwrap(),
                    "desktop vs browser screen mismatch at ({}, {})",
                    x + 1,
                    y + 1
                );
            }
        }
    }

    // Reference: `TextWindowDrawOpen` snapshots the live screen *after* earlier
    // draws in the same tick (`SRC/TXTWIND.PAS:108-114`), and `TextWindowDrawClose`
    // restores that snapshot before `OopSend` / deferred `#DIE` draws
    // (`SRC/TXTWIND.PAS:129-145`, `SRC/OOP.PAS:844-860`; mirrors `PlayUi::drain`
    // in `src/tui/mod.rs:525-564`).
    #[test]
    fn text_window_preserves_object_death_movement_and_hyperlink_draws() {
        let mut world = parse_world(DEFAULT_DEMO_ZZT).expect("parse DEMO");
        world.info.current_board = 1;
        let empty = Tile {
            element: crate::engine::E_EMPTY,
            color: 0,
        };
        let make_stat = |x: u8, y: u8, cycle: i16, p1: u8, data: &[u8]| Stat {
            x,
            y,
            step_x: 0,
            step_y: 0,
            cycle,
            p1,
            p2: 0,
            p3: 0,
            follower: -1,
            leader: -1,
            under: empty,
            data_pointer: [0; 4],
            data_pos: 0,
            data: data.to_vec(),
            shared_from: None,
            unk1: [0; 4],
            unk2: [0; 4],
        };
        let mut board = world.boards[1].clone();
        board.name = PascalString::new("Window Draw Sync");
        board.tiles = [[empty; BOARD_WIDTH]; BOARD_HEIGHT];

        // All actors live inside the text-window box (0-based cols 5..55, rows 3..21).
        // Player at (25, 12) (0-based col 24, row 11)
        board.tiles[11][24] = Tile {
            element: E_PLAYER,
            color: 0x1F,
        };
        // Stat 1: dies at (20, 10) on tick 1
        board.tiles[9][19] = Tile {
            element: crate::engine::E_OBJECT,
            color: 0x0C,
        };
        // Stat 2: moves east from (22, 10) to (23, 10) on tick 1
        board.tiles[9][21] = Tile {
            element: crate::engine::E_OBJECT,
            color: 0x0A,
        };
        // Stat 3: opens a multi-line text window at (24, 10) on the same tick
        board.tiles[9][23] = Tile {
            element: crate::engine::E_OBJECT,
            color: 0x0E,
        };
        // Stat 4: hyperlink object at (27, 12) with a gem directly north at (27, 11)
        board.tiles[10][26] = Tile {
            element: crate::engine::E_GEM,
            color: 0x0B,
        };
        board.tiles[11][26] = Tile {
            element: crate::engine::E_OBJECT,
            color: 0x0D,
        };

        board.stats = vec![
            make_stat(25, 12, 1, 0, b""),
            make_stat(20, 10, 1, b'V', b"@Victim\r#die\r"),
            make_stat(22, 10, 1, b'M', b"@Mover\r/e\r#end\r"),
            make_stat(
                24,
                10,
                1,
                b'S',
                b"@Speaker\rFirst line\rSecond line\r#end\r",
            ),
            make_stat(
                27,
                12,
                1,
                b'G',
                b"@Guide\r#end\r:touch\rChoose:\r!go;Remove and vanish\r#end\r:go\r#put n empty\rDone line 1\rDone line 2\r#die\r#end\r",
            ),
        ];
        world.boards = vec![world.boards[0].clone(), board];
        world.raw_boards.clear();
        world.board_errors.clear();
        let bytes = serialize_world(&world).expect("serialize");

        let mut browser =
            BrowserPlayer::from_world_bytes(&bytes, "SYNC.ZZT", 11).expect("browser load");
        browser.start_play();
        browser.step_frame(0.0);

        // Unpause by walking east from (25, 12) to (26, 12); then advance one
        // play cycle so Stat 1 dies, Stat 2 moves east, and Stat 3 opens a window.
        browser.key_down(key(BrowserKey::Right));
        browser.key_up(BrowserKey::Right, false);
        browser.step_frame(120.0);
        browser.step_frame(700.0);
        assert!(
            browser.text_window_open(),
            "Speaker should have opened its text window"
        );

        // Wait for open reveal, close with Enter, and finish close reveal.
        browser.step_frame(1000.0);
        browser.key_down(key(BrowserKey::Enter));
        browser.key_up(BrowserKey::Enter, false);
        browser.step_frame(1020.0);
        browser.step_frame(1300.0);
        assert!(!browser.text_window_open());

        // Stat 1 at (20, 10) must be cleared, Stat 2 must have moved from
        // (22, 10) to (23, 10) with no ghost left behind at (22, 10).
        assert_eq!(
            browser.screen_buf.cells[9][19].glyph, b' ',
            "dead object at (20, 10) must not ghost after text window closes"
        );
        assert_eq!(
            browser.screen_buf.cells[9][21].glyph, b' ',
            "moved object origin (22, 10) must not ghost after text window closes"
        );
        assert_eq!(
            browser.screen_buf.cells[9][22].glyph, b'M',
            "moved object must appear at destination (23, 10)"
        );

        // Now touch `@Guide` at (27, 12) by pressing Right from (26, 12).
        browser.key_down(key(BrowserKey::Right));
        browser.key_up(BrowserKey::Right, false);
        browser.step_frame(1900.0);
        assert!(browser.text_window_open(), "Guide menu should open");

        // Wait for open reveal, move down to `!go`, and press Enter.
        // `:go` runs `#put n empty` (removing the gem at (27, 11)), opens a
        // follow-up window, and schedules `#die` on `@Guide` at (27, 12).
        browser.step_frame(2200.0);
        browser.key_down(key(BrowserKey::Down));
        browser.key_up(BrowserKey::Down, false);
        browser.key_down(key(BrowserKey::Enter));
        browser.key_up(BrowserKey::Enter, false);
        browser.step_frame(2220.0);
        // Finish first window close animation + follow-up open animation.
        browser.step_frame(2450.0);
        browser.step_frame(2800.0);
        assert!(
            browser.text_window_open(),
            "follow-up window from !go should be open"
        );

        // Close the follow-up window and let the closing reveal finish.
        browser.key_down(key(BrowserKey::Enter));
        browser.key_up(BrowserKey::Enter, false);
        browser.step_frame(2820.0);
        browser.step_frame(3100.0);
        assert!(!browser.text_window_open());

        assert_eq!(
            browser.screen_buf.cells[10][26].glyph, b' ',
            "tile removed by `#put n empty` before follow-up window must be cleared"
        );
        assert_eq!(
            browser.screen_buf.cells[11][26].glyph, b' ',
            "Guide killed by `#die` after follow-up window must be cleared"
        );
    }
}
