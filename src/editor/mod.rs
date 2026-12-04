//! World editor state machine and board-mutation layer.
//!
//! The editor operates directly on [`crate::world::World`], [`crate::world::Board`],
//! and [`crate::world::Stat`]. It never constructs an [`crate::engine::Engine`].
//! Board mutation follows `SRC/EDITOR.PAS` and `SRC/GAME.PAS`; the terminal
//! frontend lives in [`ui`].

mod elements;
mod prompts;
pub mod render;
mod text;
pub mod ui;

pub use elements::{
    CATEGORY_CREATURE, CATEGORY_ITEM, CATEGORY_TERRAIN, COLOR_CHOICE_ON_CHOICE,
    EDITOR_PATTERN_COUNT, EDITOR_PATTERNS, EditorElementDef, category_heading, editor_element_def,
    menu_color, placement_color,
};
pub use prompts::{
    CharacterPrompt, ChoicePrompt, DIRECTION_DELTAS, DirectionPrompt, PromptOutcome, SliderPrompt,
    StringMode, StringPrompt, YesNoPrompt,
};
pub use text::{
    MAX_TEXT_LINE_LEN, MAX_TEXT_WINDOW_LINES, TEXT_WINDOW_HEIGHT, TEXT_WINDOW_WIDTH,
    TextEditOutcome, TextWindow,
};

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::engine::{
    E_EMPTY, E_NORMAL, E_PLAYER, E_STAR, E_TEXT_MIN, MAX_ELEMENT, element_def, is_placeable_on_top,
};
use crate::world::{
    BOARD_HEIGHT, BOARD_WIDTH, Board, BoardInfo, PascalString, Stat, Tile, World, WorldError,
    WorldInfo,
};

pub const MAX_STAT: usize = 150;
pub const MAX_BOARD: usize = 100;

/// Stops the reference's byte-sized flood-fill queue from looping forever when
/// `toFill`/`filled` wrap onto stale slots (`SRC/EDITOR.PAS:588-618`, DIV-130).
const FLOOD_FILL_STEP_GUARD: usize = 10_000;

#[derive(Debug, thiserror::Error)]
pub enum EditorError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    World(#[from] WorldError),
    #[error("can not edit a saved game")]
    SavedGame,
    #[error("can not edit {0}: the SECRET flag is set")]
    SecretWorld(String),
    #[error("too many boards (maximum 100)")]
    BoardLimit,
    #[error("too many stats (maximum 150)")]
    StatLimit,
    #[error("board {index} could not be decoded: {message}")]
    CorruptBoard { index: usize, message: String },
    #[error("board index {0} is out of range")]
    InvalidBoardIndex(usize),
    #[error("board title must not be empty")]
    EmptyTitle,
    #[error("not a valid board file: {0}")]
    InvalidBoardFile(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawMode {
    DrawingOff,
    DrawingOn,
    TextEntry,
}

/// Runtime-only editor defaults for one element (`TEditorStatSetting`,
/// `SRC/GAMEVARS.PAS:126-129`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditorStatSetting {
    pub p1: u8,
    pub p2: u8,
    pub p3: u8,
    pub step_x: i16,
    pub step_y: i16,
}

impl Default for EditorStatSetting {
    fn default() -> Self {
        Self {
            p1: 4,
            p2: 4,
            p3: 0,
            step_x: 0,
            step_y: -1,
        }
    }
}

/// `InitEditorStatSettings` (`SRC/ELEMENTS.PAS:1966-1984`).
pub fn init_editor_stat_settings() -> [EditorStatSetting; MAX_ELEMENT as usize + 1] {
    let mut settings = [EditorStatSetting::default(); MAX_ELEMENT as usize + 1];
    settings[36].p1 = 1;
    settings[34].p1 = 8;
    settings
}

#[derive(Debug, Clone)]
pub struct Editor {
    pub world: World,
    pub board_index: usize,
    pub cursor_x: i16,
    pub cursor_y: i16,
    pub draw_mode: DrawMode,
    pub pattern: u8,
    pub color: u8,
    pub copied_tile: Tile,
    pub copied_stat: Option<Stat>,
    pub copied_x: i16,
    pub copied_y: i16,
    pub was_modified: bool,
    pub path: Option<PathBuf>,
    /// DOS current directory used for the editor's `.BRD` transfer and `.HLP`
    /// files (`SRC/EDITOR.PAS:540`, `567`, `1021-1037`). `None` reads the
    /// process working directory; tests set it explicitly.
    pub working_directory: Option<PathBuf>,
    /// Last board filename typed into the transfer prompt
    /// (`SavedBoardFileName`, `SRC/GAMEVARS.PAS:159`). The reference initializes
    /// it to `TEMP` (`SRC/ZZT.PAS:169`) and keeps it across loads.
    pub saved_board_file_name: String,
    /// The reference `DebugEnabled` global (`SRC/ZZT.PAS:167`). It starts false,
    /// is updated by `GameDebugPrompt` (`SRC/GAME.PAS:1380`), and survives
    /// loads/new worlds; it is not derived from the world's `DEBUG` flag.
    pub debug_enabled: bool,
    pub settings: [EditorStatSetting; MAX_ELEMENT as usize + 1],
    pub notice: Option<String>,
    /// Cursor blink phase: `0` shows the tile, other values show the cursor.
    pub cursor_blink: u8,
    /// One-frame cursor drawing override (`SRC/EDITOR.PAS:658-660`, `710`,
    /// `808-809`): `Some(true)` writes a solid `#197`, `Some(false)` redraws the
    /// tile, and `None` falls back to the blink phase. A key that moves the
    /// cursor or opens the F1-F3 menu leaves the cursor solid; other keys and
    /// prompts leave the tile showing until the next idle blink pass.
    pub(crate) cursor_override: Option<bool>,
    /// `P` clears the pattern-marker span with `$1F`
    /// (`SRC/EDITOR.PAS:718-724`); the rest of the row keeps `$11`.
    pub(crate) marker_pattern_cleared: bool,
    /// `C` clears the color-marker span with `$1F`
    /// (`SRC/EDITOR.PAS:725-732`); the rest of the row keeps `$11`.
    pub(crate) marker_color_cleared: bool,
    /// Whether the editor entry appended a board and still owes the
    /// `Room's Title:` prompt (`SRC/EDITOR.PAS:63-65`, `641-643`).
    pub(crate) entry_append_pending: bool,
    /// Whether `WorldCreate` ran in this editor session, so its
    /// `ResetMessageNotShownFlags`/`InitEditorStatSettings` side effects must
    /// be applied on editor exit (`SRC/GAME.PAS:331-335`, `SRC/EDITOR.PAS:621-624`,
    /// `772-778`).
    pub(crate) world_created: bool,
    /// Columns that still show the board title drawn by the last
    /// `EditorDrawRefresh` (`SRC/EDITOR.PAS:172-185`). A tile drawn over row 1
    /// clears its column until the next refresh.
    pub(crate) title_columns: Vec<bool>,
    /// Row 1 tiles captured at the last refresh. The renderer hides a title
    /// cell once the live tile at that column no longer matches.
    pub(crate) title_row_tiles: Vec<Tile>,
    /// Text-window overflow cells (`cols 55..=58`) left behind by editor `H`
    /// help close (`TextWindowDrawClose` restores only cols 5–54,
    /// `SRC/TXTWIND.PAS:129-145`, `160`, `DIV-215`). Cleared
    /// cell-by-cell on tile/cursor draws and wholesale on `draw_transition`/`draw_refresh`.
    pub(crate) help_residue: Vec<(u16, u16, char, u8)>,
    /// Whether `InitElementsEditor` (`E_INVISIBLE = #176`, `ForceDarknessOff = true`)
    /// is still active (`SRC/ELEMENTS.PAS:1952-1964`). `N` and refused `L` call
    /// `WorldCreate -> InitElementsGame` (`SRC/GAME.PAS:331`) without re-running
    /// `InitElementsEditor`, reverting Invisible to
    /// `' '` and dark boards to normal darkness until editor exit.
    pub(crate) editor_elements_active: bool,
}

impl Editor {
    /// Creates an empty world (`WorldCreate`, `SRC/GAME.PAS:327-356`).
    pub fn new_world() -> Self {
        let mut editor = Self::from_world(world_create(), None);
        editor.world_created = true;
        editor
    }

    /// Opens a world for editing.
    ///
    /// A saved game or a world with the `SECRET` flag is refused by starting a
    /// new empty world and recording a notice (`EDITOR.PAS:621-624`).
    pub fn open(path: &Path) -> Result<Self, EditorError> {
        let data = fs::read(path)?;
        let mut world = crate::world::parse_world(&data)?;
        if let Some(error) = cannot_edit_reason(&world) {
            let mut editor = Self::new_world();
            editor.notice = Some(error.to_string());
            // `EditorLoop` runs `WorldCreate`, then `EditorAppendBoard` because
            // `World.BoardCount = 0` (`SRC/EDITOR.PAS:621-643`).
            editor.append_entry_board();
            return Ok(editor);
        }
        // The port's direct `--edit` path has no reference CLI equivalent; it
        // starts on board 0 rather than the file's `CurrentBoard`
        // (`SRC/EDITOR.PAS:636-639`).
        world.info.current_board = 0;
        let mut editor = Self::from_world(world, Some(path.to_path_buf()));
        if is_blank_entry_world(&editor.world) {
            editor.append_entry_board();
        }
        Ok(editor)
    }

    /// Opens the editor on the live process `World` (`SRC/EDITOR.PAS:621-643`)
    /// without re-reading the disk file. `settings`, `saved_board_file_name`,
    /// and `debug_enabled` are process globals carried by the caller
    /// (ADR 0064).
    ///
    /// `EditorLoop` silently runs `WorldUnload; WorldCreate` when the live world
    /// is a saved game or has the `SECRET` flag (`621-624`); the initial entry
    /// path has no "Can not edit" notice (that belongs to `L`, `735-749`).
    pub fn from_live_world(
        world: World,
        path: Option<PathBuf>,
        settings: [EditorStatSetting; MAX_ELEMENT as usize + 1],
        saved_board_file_name: String,
        debug_enabled: bool,
    ) -> Self {
        if cannot_edit_reason(&world).is_some() {
            // `WorldCreate` runs `InitEditorStatSettings`, so the editor
            // settings reset with the blank world; `SavedBoardFileName` and
            // `DebugEnabled` are process globals and survive (`SRC/ZZT.PAS:167`,
            // `169`, `SRC/GAME.PAS:331-335`). `EditorLoop` then appends a board
            // because `World.BoardCount = 0` (`SRC/EDITOR.PAS:641-643`).
            let mut editor = Self::new_world();
            editor.saved_board_file_name = saved_board_file_name;
            editor.debug_enabled = debug_enabled;
            editor.append_entry_board();
            return editor;
        }
        let mut editor = Self::from_world_with_entry_stamp(
            world,
            path,
            true,
            settings,
            saved_board_file_name,
            debug_enabled,
        );
        if is_blank_entry_world(&editor.world) {
            editor.append_entry_board();
        }
        editor
    }

    /// Appends the reference `EditorLoop` entry board for an empty
    /// `WorldCreate` world (`SRC/EDITOR.PAS:641-643`, `EditorAppendBoard`
    /// `51-69`). The title prompt is handled by the editor UI; this creates the
    /// board and selects it.
    fn append_entry_board(&mut self) {
        if self.world.boards.len() > MAX_BOARD {
            return;
        }
        let mut board = board_create();
        board.name = PascalString::new("");
        let index = self.world.boards.len();
        self.world.boards.push(board);
        self.board_index = index;
        self.world.info.current_board = index as i16;
        self.entry_append_pending = true;
        // `EditorAppendBoard` ends with `TransitionDrawToBoard` (`61`, `67`).
        self.draw_transition();
    }

    /// Loads a world, refusing saved games and `SECRET` worlds (unless
    /// `DebugEnabled` is true, `EDITOR.PAS:736-749`). On refusal this method
    /// returns `Err(SavedGame | SecretWorld(_))` without mutating `self` so the
    /// UI can draw the reference sidebar refusal text and run `PauseOnError`
    /// before resetting via `new_world_state()` (`EDITOR.PAS:738-748`).
    /// (`GAME.PAS:1380`), not derived from a world's `DEBUG` flag; only the
    /// initial `EditorLoop` refusal (`EDITOR.PAS:621-624`) is unconditional.
    pub fn load(&mut self, path: &Path) -> Result<(), EditorError> {
        self.load_with_progress(path, |_| {})
    }

    /// Loads a world while reporting each board read to `on_board`
    /// (`WorldLoad`'s `SidebarAnimateLoading`, `SRC/GAME.PAS:743-748`).
    pub fn load_with_progress(
        &mut self,
        path: &Path,
        on_board: impl FnMut(usize),
    ) -> Result<(), EditorError> {
        let data = fs::read(path)?;
        let world = crate::world::parse_world_with_progress(&data, on_board)?;
        if !self.debug_enabled
            && let Some(error) = cannot_edit_reason(&world)
        {
            return Err(error);
        }
        let saved_board_file_name = std::mem::take(&mut self.saved_board_file_name);
        let debug_enabled = self.debug_enabled;
        let settings = self.settings;
        let world_created = self.world_created;
        let editor_elements_active = self.editor_elements_active;
        // `EditorLoop` locals (`cursorX/Y`, `cursorPattern`, `cursorColor`,
        // `copiedTile/Stat/X/Y`) persist across `L` (`SRC/EDITOR.PAS:733-754`).
        let (cursor_x, cursor_y) = (self.cursor_x, self.cursor_y);
        let pattern = self.pattern;
        let color = self.color;
        let copied_tile = self.copied_tile;
        let copied_stat = self.copied_stat.clone();
        let (copied_x, copied_y) = (self.copied_x, self.copied_y);
        // The editor `L` branch calls `GameWorldLoad`/`WorldLoad` and then
        // `EditorDrawRefresh` without `BoardChange` (`SRC/EDITOR.PAS:735-749`),
        // so it does not stamp the player tile on the loaded board. `WorldLoad`
        // does not call `InitEditorStatSettings`, so the settings persist too.
        *self = Self::from_world_after_load(
            world,
            Some(path.to_path_buf()),
            settings,
            saved_board_file_name,
            debug_enabled,
        );
        self.world_created = world_created;
        self.editor_elements_active = editor_elements_active;
        self.cursor_x = cursor_x;
        self.cursor_y = cursor_y;
        self.pattern = pattern;
        self.color = color;
        self.copied_tile = copied_tile;
        self.copied_stat = copied_stat;
        self.copied_x = copied_x;
        self.copied_y = copied_y;
        Ok(())
    }

    /// `EditorAskSaveChanged` (`SRC/EDITOR.PAS:207`) always assigns
    /// `World.Info.Name := LoadedGameFileName` when leaving the editor, even
    /// when quitting without saving.
    pub(crate) fn sync_world_name_from_path(&mut self) {
        if let Some(stem) = self
            .path
            .as_ref()
            .and_then(|path| path.file_stem())
            .and_then(|stem| stem.to_str())
        {
            self.world.info.name.assign(stem);
        }
    }

    /// Saves the world through `serialize_world` and sets the world name to the
    /// file stem (`GameWorldSave`, `SRC/GAME.PAS:815-827`).
    pub fn save(&mut self, path: &Path) -> Result<(), EditorError> {
        let stem = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_default();
        self.world.info.name.assign(stem);
        self.world.info.current_board = self.board_index as i16;
        let bytes = crate::world::serialize_world(&self.world)?;
        crate::fsutil::write_atomic(path, &bytes)?;
        self.path = Some(path.to_path_buf());
        self.was_modified = false;
        Ok(())
    }

    fn from_world(world: World, path: Option<PathBuf>) -> Self {
        Self::from_world_with_entry_stamp(
            world,
            path,
            true,
            init_editor_stat_settings(),
            "TEMP".to_string(),
            false,
        )
    }

    /// Builds an editor state without the `EditorLoop` entry `BoardChange`
    /// (`SRC/EDITOR.PAS:638-639`); the `L` load path uses this.
    fn from_world_after_load(
        world: World,
        path: Option<PathBuf>,
        settings: [EditorStatSetting; MAX_ELEMENT as usize + 1],
        saved_board_file_name: String,
        debug_enabled: bool,
    ) -> Self {
        Self::from_world_with_entry_stamp(
            world,
            path,
            false,
            settings,
            saved_board_file_name,
            debug_enabled,
        )
    }

    fn from_world_with_entry_stamp(
        world: World,
        path: Option<PathBuf>,
        stamp_entry: bool,
        settings: [EditorStatSetting; MAX_ELEMENT as usize + 1],
        saved_board_file_name: String,
        debug_enabled: bool,
    ) -> Self {
        let mut board_index = if world.boards.is_empty() {
            0
        } else {
            (world.info.current_board.max(0) as usize).min(world.boards.len() - 1)
        };
        let mut notice = None;
        if let Some(error) = world.board_error(board_index) {
            notice = Some(format!(
                "Board {} could not be decoded: {error}",
                board_index
            ));
            board_index = 0;
        }
        let mut editor = Self {
            world,
            board_index,
            cursor_x: 30,
            cursor_y: 12,
            draw_mode: DrawMode::DrawingOff,
            pattern: 1,
            color: 0x0E,
            copied_tile: Tile {
                element: E_EMPTY,
                color: 0x0F,
            },
            copied_stat: None,
            copied_x: 30,
            copied_y: 12,
            was_modified: false,
            path,
            working_directory: None,
            // `SavedBoardFileName := 'TEMP'` (`SRC/ZZT.PAS:169`) unless the
            // process session carries an earlier value (ADR 0064).
            saved_board_file_name,
            // `DebugEnabled := false` (`SRC/ZZT.PAS:167`) unless the session
            // carries the live process-global (ADR 0064).
            debug_enabled,
            settings,
            notice,
            cursor_blink: 0,
            cursor_override: None,
            marker_pattern_cleared: false,
            marker_color_cleared: false,
            entry_append_pending: false,
            world_created: false,
            title_columns: vec![false; BOARD_WIDTH],
            title_row_tiles: vec![Tile::default(); BOARD_WIDTH],
            help_residue: Vec::new(),
            editor_elements_active: true,
        };
        // `EditorLoop` runs `BoardChange(World.Info.CurrentBoard)` on entry when
        // the live world is not on board 0 (`SRC/EDITOR.PAS:638-639`), and
        // `BoardChange` stamps `E_PLAYER` at stat 0 on the board being left
        // (`SRC/GAME.PAS:270-276`). This is the `W`-then-`E` case.
        if stamp_entry && editor.world.info.current_board != 0 {
            editor.stamp_player_tile(editor.board_index);
        }
        // Editor entry runs `EditorDrawRefresh` (`SRC/EDITOR.PAS:638-641`), and
        // the `L`/`N` paths do the same after a load/new world (`752`, `778`).
        // An empty world is port-only (the reference always has board 0), so
        // skip the draw until `EditorAppendBoard` creates one.
        if !editor.world.boards.is_empty() {
            editor.draw_refresh();
        }
        editor
    }

    /// Resets the marker-row clears, matching `EditorDrawRefresh` ->
    /// `EditorDrawSidebar` -> `SidebarClear` (`SRC/EDITOR.PAS:172-185`,
    /// `SRC/GAME.PAS:117-122`).
    pub(crate) fn clear_marker_spans(&mut self) {
        self.marker_pattern_cleared = false;
        self.marker_color_cleared = false;
    }

    pub fn board(&self) -> &Board {
        &self.world.boards[self.board_index]
    }

    pub fn board_mut(&mut self) -> &mut Board {
        // Any in-memory edit to the active board invalidates a preserved
        // corrupt raw-board sidecar (`DIV-192`) so saving persists the
        // live board instead of writing back stale corrupt bytes.
        self.world.clear_raw_board(self.board_index);
        &mut self.world.boards[self.board_index]
    }

    pub fn tile(&self, x: i16, y: i16) -> Option<Tile> {
        if !in_bounds(x, y) {
            return None;
        }
        Some(self.board().tiles[(y - 1) as usize][(x - 1) as usize])
    }

    pub fn tile_at_cursor(&self) -> Tile {
        self.tile(self.cursor_x, self.cursor_y).unwrap_or_default()
    }

    pub fn stat_at(&self, x: i16, y: i16) -> Option<usize> {
        get_stat_id_at(self.board(), x, y)
    }

    pub fn stat_settings(&self, element: u8) -> EditorStatSetting {
        self.settings[element.min(MAX_ELEMENT) as usize]
    }

    pub fn set_stat_settings(&mut self, element: u8, setting: EditorStatSetting) {
        self.settings[element.min(MAX_ELEMENT) as usize] = setting;
    }

    /// `BoardDrawTile`'s draw-proc side effect at an explicit editor draw site
    /// (`SRC/GAME.PAS:380-382`). Only `ElementStarDraw` stores a board mutation,
    /// incrementing the tile color and wrapping `> $0F` to `$09`
    /// (`SRC/ELEMENTS.PAS:669-675`); the other draw procs are read-only.
    pub fn draw_tile(&mut self, x: i16, y: i16) {
        draw_board_tile(&mut self.world.boards[self.board_index], x, y);
        self.clear_title_at(x, y);
        self.clear_residue_at(x, y);
    }

    /// `EditorDrawSidebar`'s copied-tile preview (`SRC/EDITOR.PAS:136-140`): it
    /// runs the copied tile's draw procedure at `(copiedX, copiedY)`. A copied
    /// star runs `ElementStarDraw`, which bumps the stored color of whatever
    /// tile now sits at those coordinates, not just a star
    /// (`SRC/ELEMENTS.PAS:669-675`).
    pub(crate) fn draw_sidebar(&mut self) {
        if self.copied_tile.element == E_STAR {
            let (x, y) = (self.copied_x, self.copied_y);
            bump_star_color(&mut self.world.boards[self.board_index], x, y);
        }
    }

    fn clear_title_at(&mut self, x: i16, y: i16) {
        if y == 1 && (1..=BOARD_WIDTH as i16).contains(&x) {
            self.title_columns[(x - 1) as usize] = false;
        }
    }

    fn clear_residue_at(&mut self, x: i16, y: i16) {
        if (1..=BOARD_WIDTH as i16).contains(&x) && (1..=BOARD_HEIGHT as i16).contains(&y) {
            let sx = (x - 1) as u16;
            let sy = (y - 1) as u16;
            self.help_residue
                .retain(|&(rx, ry, _, _)| rx != sx || ry != sy);
        }
    }

    /// Records editor `H` help overflow cells beyond column 54 (`cols 55..=58`)
    /// so they persist after `TextWindowDrawClose` until the next `draw_refresh`
    /// or tile edit touching them (`SRC/TXTWIND.PAS:129-145`, `160`).
    pub(crate) fn record_help_overflow(
        &mut self,
        origin: (u16, u16),
        overflow: &[(usize, usize, char, u8)],
    ) {
        for &(row, column, character, attribute) in overflow {
            let x = origin.0 + column as u16;
            let y = origin.1 + row as u16;
            if (55..BOARD_WIDTH as u16).contains(&x) && y < BOARD_HEIGHT as u16 {
                if let Some(existing) = self
                    .help_residue
                    .iter_mut()
                    .find(|(rx, ry, _, _)| *rx == x && *ry == y)
                {
                    *existing = (x, y, character, attribute);
                } else {
                    self.help_residue.push((x, y, character, attribute));
                }
            }
        }
    }

    /// Records that the cursor cell was redrawn (`BoardDrawTile` or the solid
    /// `#197`). A row-1 cursor overwrites the title cell until the next
    /// refresh (`SRC/EDITOR.PAS:653-660`).
    pub(crate) fn note_cursor_drawn(&mut self) {
        let (x, y) = (self.cursor_x, self.cursor_y);
        self.clear_title_at(x, y);
        self.clear_residue_at(x, y);
    }

    fn refresh_title(&mut self) {
        let name_len = self.board().name.as_bytes().len();
        let (start, width) = if name_len == 0 {
            (26, 10)
        } else {
            ((BOARD_WIDTH - 1).saturating_sub(name_len) / 2, name_len + 2)
        };
        self.title_columns = vec![false; BOARD_WIDTH];
        self.title_columns[start..(start + width).min(BOARD_WIDTH)].fill(true);
        self.title_row_tiles = self.board().tiles[0].to_vec();
    }

    /// `EditorDrawTileAndNeighborsAt` (`SRC/EDITOR.PAS:145-156`).
    pub fn draw_tile_and_neighbors(&mut self, x: i16, y: i16) {
        draw_board_tile_and_neighbors(&mut self.world.boards[self.board_index], x, y);
        self.clear_title_at(x, y);
        self.clear_residue_at(x, y);
        for (dx, dy) in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
            self.clear_title_at(x + dx, y + dy);
            self.clear_residue_at(x + dx, y + dy);
        }
    }

    /// `TransitionDrawToBoard` (`SRC/GAME.PAS:416-425`): `BoardDrawBorder`
    /// followed by every board cell. The border is drawn once by
    /// `BoardDrawBorder` and once more by the full pass, so a border star is
    /// bumped twice and a corner three times. It does not restore the board
    /// title, so the title stays erased until `EditorDrawRefresh`.
    pub fn draw_transition(&mut self) {
        let board = &mut self.world.boards[self.board_index];
        draw_board_border(board);
        for y in 1..=BOARD_HEIGHT as i16 {
            for x in 1..=BOARD_WIDTH as i16 {
                draw_board_tile(board, x, y);
            }
        }
        self.title_columns.fill(false);
        self.help_residue.clear();
    }

    /// `EditorDrawRefresh` (`SRC/EDITOR.PAS:172-185`): `BoardDrawBorder`, then
    /// `TransitionDrawToBoard` (which draws the border again and every cell),
    /// `EditorDrawSidebar` (whose copied-tile preview runs the draw procedure),
    /// and finally the board title.
    /// An interior star bumps once, a border star three times, and a corner
    /// five times.
    pub fn draw_refresh(&mut self) {
        draw_board_border(&mut self.world.boards[self.board_index]);
        self.draw_transition();
        self.draw_sidebar();
        self.refresh_title();
    }

    /// `EditorPrepareModifyTile` (`SRC/EDITOR.PAS:210-215`).
    pub fn prepare_modify_tile(&mut self, x: i16, y: i16) -> bool {
        self.was_modified = true;
        let result = board_prepare_tile_for_placement(self.board_mut(), x, y);
        // `BoardPrepareTileForPlacement` draws the target (`SRC/GAME.PAS:1002`);
        // `EditorPrepareModifyTile` then draws it and its neighbors
        // (`SRC/EDITOR.PAS:214`), so the target bumps twice.
        self.draw_tile(x, y);
        self.draw_tile_and_neighbors(x, y);
        result
    }

    /// `EditorPrepareModifyStatAtCursor` (`SRC/EDITOR.PAS:217-223`).
    pub fn prepare_modify_stat_at(&mut self, x: i16, y: i16) -> bool {
        let stat_count = self.board().stats.len().saturating_sub(1);
        if stat_count < MAX_STAT {
            self.prepare_modify_tile(x, y)
        } else {
            false
        }
    }

    /// `EditorPlaceTile` (`SRC/EDITOR.PAS:225-245`).
    pub fn place_tile(&mut self, x: i16, y: i16) {
        self.place_tile_with(x, y, false);
    }

    /// `EditorPlaceTile` with a switch for the copied-stat prepare target.
    ///
    /// The reference's copied-stat branch calls `EditorPrepareModifyStatAtCursor`
    /// (`SRC/EDITOR.PAS:233-235`), which prepares `cursorX`/`cursorY` rather than
    /// the tile being placed (`:217-222`). Normal placement has `x/y` at the
    /// cursor, but `EditorFloodFill` reaches this branch for every filled cell;
    /// `stat_prepare_at_cursor` reproduces the reference there (DIV-191).
    fn place_tile_with(&mut self, x: i16, y: i16, stat_prepare_at_cursor: bool) {
        if !in_bounds(x, y) {
            return;
        }
        if (self.pattern as usize) <= EDITOR_PATTERN_COUNT {
            if self.prepare_modify_tile(x, y) {
                let element = EDITOR_PATTERNS[self.pattern as usize - 1];
                let color = self.color;
                self.set_tile(x, y, Tile { element, color });
            }
        } else if let Some(copied) = self.copied_stat.clone() {
            let prepared = if stat_prepare_at_cursor {
                self.prepare_modify_stat_at(self.cursor_x, self.cursor_y)
            } else {
                self.prepare_modify_stat_at(x, y)
            };
            if prepared {
                let element = self.copied_tile.element;
                let color = self.copied_tile.color;
                add_stat(
                    self.board_mut(),
                    x,
                    y,
                    element,
                    color,
                    copied.cycle,
                    &copied,
                );
            }
        } else if self.prepare_modify_tile(x, y) {
            let tile = self.copied_tile;
            self.set_tile(x, y, tile);
        }
        // `EditorPlaceTile` draws the tile and its neighbors after modifying
        // (`SRC/EDITOR.PAS:243`).
        self.draw_tile_and_neighbors(x, y);
    }

    /// Plots or clears the tile under the cursor, matching the Space/Shift branch
    /// in `EditorLoop` (`SRC/EDITOR.PAS:682-695`).
    pub fn plot_or_clear(&mut self, x: i16, y: i16, moving: bool) {
        let tile = self.tile_at_cursor();
        let place = tile.element == E_EMPTY
            || (is_placeable_on_top(tile.element)
                && self.copied_stat.is_some()
                && self.pattern as usize > EDITOR_PATTERN_COUNT)
            || moving;
        if place {
            self.place_tile(x, y);
        } else if self.prepare_modify_tile(x, y) {
            // `BoardPrepareTileForPlacement` removes the stat and restores its
            // `Under` tile, then `EditorLoop` sets `Element := 0`
            // (`SRC/GAME.PAS:986-1003`, `SRC/EDITOR.PAS:690-694`), so the
            // cleared cell keeps the Under tile's color.
            let color = self.tile(x, y).map(|tile| tile.color).unwrap_or(tile.color);
            self.set_tile(
                x,
                y,
                Tile {
                    element: E_EMPTY,
                    color,
                },
            );
        }
    }

    /// Moves the cursor and paints the previous position in draw mode
    /// (`SRC/EDITOR.PAS:647-648`, `697-714`).
    pub fn move_cursor(&mut self, delta_x: i16, delta_y: i16) {
        if self.draw_mode == DrawMode::DrawingOn {
            self.place_tile(self.cursor_x, self.cursor_y);
        }
        self.cursor_x = (self.cursor_x + delta_x).clamp(1, BOARD_WIDTH as i16);
        self.cursor_y = (self.cursor_y + delta_y).clamp(1, BOARD_HEIGHT as i16);
    }

    pub fn cycle_pattern(&mut self) {
        if (self.pattern as usize) <= EDITOR_PATTERN_COUNT {
            self.pattern += 1;
        } else {
            self.pattern = 1;
        }
        // `P` clears the old marker span with `$1F` (`SRC/EDITOR.PAS:718-724`).
        self.marker_pattern_cleared = true;
    }

    pub fn cycle_color(&mut self) {
        if (self.color & 0x0F) != 0x0F {
            self.color += 1;
        } else {
            self.color = ((self.color / 0x10) * 0x10) + 9;
        }
        // `C` clears the old marker span with `$1F` (`SRC/EDITOR.PAS:725-732`).
        self.marker_color_cleared = true;
    }

    pub fn toggle_draw_mode(&mut self) {
        self.draw_mode = if self.draw_mode == DrawMode::DrawingOff {
            DrawMode::DrawingOn
        } else {
            DrawMode::DrawingOff
        };
    }

    pub fn toggle_text_mode(&mut self) {
        self.draw_mode = if self.draw_mode == DrawMode::TextEntry {
            DrawMode::DrawingOff
        } else {
            DrawMode::TextEntry
        };
    }

    /// Text entry branch of `EditorLoop` (`SRC/EDITOR.PAS:662-680`). Returns
    /// whether the tile accepted the character. The reference sets
    /// `InputDeltaX := 1` only on success (`668-669`); when
    /// `EditorPrepareModifyTile` refuses (`664`), it clears `InputKeyPressed`
    /// but leaves the `InputUpdate` delta, which the movement block applies
    /// (`697-710`). The caller applies that pending delta on `false`.
    pub fn enter_text_char(&mut self, character: char) -> bool {
        let code = character as u32;
        if !(32..128).contains(&code) {
            return false;
        }
        if self.prepare_modify_tile(self.cursor_x, self.cursor_y) {
            let element = (self.color - 9) + E_TEXT_MIN;
            self.set_tile(
                self.cursor_x,
                self.cursor_y,
                Tile {
                    element,
                    color: code as u8,
                },
            );
            // Text entry draws the tile and neighbors after placing
            // (`SRC/EDITOR.PAS:667`).
            self.draw_tile_and_neighbors(self.cursor_x, self.cursor_y);
            self.cursor_x = (self.cursor_x + 1).clamp(1, BOARD_WIDTH as i16);
            true
        } else {
            false
        }
    }

    pub fn text_backspace(&mut self) {
        if self.cursor_x > 1 && self.prepare_modify_tile(self.cursor_x - 1, self.cursor_y) {
            self.cursor_x -= 1;
        }
    }

    pub fn copy_tile_at_cursor(&mut self) {
        self.copied_stat = None;
        self.copied_tile = self.tile_at_cursor();
        // The stat-less `Enter` branch copies only `copiedTile`
        // (`SRC/EDITOR.PAS:913-916`); it leaves `copiedX/Y` unchanged.
    }

    /// `EditorSetAndCopyTile` (`SRC/EDITOR.PAS:187-198`).
    pub fn set_and_copy_tile(&mut self, x: i16, y: i16, element: u8, color: u8) {
        let tile = Tile { element, color };
        self.set_tile(x, y, tile);
        self.copied_tile = tile;
        self.copied_stat = None;
        self.copied_x = x;
        self.copied_y = y;
        // `EditorSetAndCopyTile` draws the tile and its neighbors
        // (`SRC/EDITOR.PAS:197`).
        self.draw_tile_and_neighbors(x, y);
    }

    pub fn copy_stat_at_cursor(&mut self) {
        if let Some(stat_id) = self.stat_at(self.cursor_x, self.cursor_y) {
            self.copy_stat(stat_id);
        }
    }

    /// Copies the stat at `stat_id` and the tile under it, matching
    /// `EditorEditStat`'s accept branch (`SRC/EDITOR.PAS:518-524`). The stat's
    /// own coordinates are used, not the cursor's.
    pub(crate) fn copy_stat(&mut self, stat_id: usize) {
        let Some(stat) = self.board().stats.get(stat_id).cloned() else {
            return;
        };
        let x = stat.x as i16;
        let y = stat.y as i16;
        self.copied_tile = self.tile(x, y).unwrap_or_default();
        self.copied_stat = Some(stat);
        self.copied_x = x;
        self.copied_y = y;
    }

    /// `EditorFloodFill` (`SRC/EDITOR.PAS:588-618`) using the reference's
    /// byte-sized queue and fixed 256-entry arrays. `toFill`/`filled` wrap like
    /// Turbo Pascal bytes; a step guard stops the reference's wraparound loop
    /// from hanging the editor (DIV-130).
    pub fn flood_fill(&mut self, x: i16, y: i16) {
        if !in_bounds(x, y) {
            return;
        }
        let from = self.tile(x, y).unwrap_or_default();
        let mut x = x;
        let mut y = y;
        let mut to_fill: u8 = 1;
        let mut filled: u8 = 0;
        let mut x_position = [0i16; 256];
        let mut y_position = [0i16; 256];
        let mut steps = 0usize;

        while to_fill != filled && steps < FLOOD_FILL_STEP_GUARD {
            steps += 1;
            let tile_at = self.tile(x, y).unwrap_or_default();
            // The reference's copied-stat branch prepares `cursorX/cursorY`
            // (`SRC/EDITOR.PAS:217-222`, `233-235`), so every filled cell
            // targets the cursor tile (DIV-191).
            self.place_tile_with(x, y, true);
            let placed = self.tile(x, y).unwrap_or_default();
            if placed.element != tile_at.element || placed.color != tile_at.color {
                for (dx, dy) in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
                    let nx = x + dx;
                    let ny = y + dy;
                    if !in_bounds(nx, ny) {
                        continue;
                    }
                    let neighbor = self.tile(nx, ny).unwrap_or_default();
                    if neighbor.element == from.element
                        && (from.element == E_EMPTY || neighbor.color == from.color)
                    {
                        x_position[to_fill as usize] = nx;
                        y_position[to_fill as usize] = ny;
                        to_fill = to_fill.wrapping_add(1);
                    }
                }
            }

            filled = filled.wrapping_add(1);
            x = x_position[filled as usize];
            y = y_position[filled as usize];
        }
    }

    pub fn edit_stat_text(&mut self, stat_id: usize, data: Vec<u8>) {
        let dependents: Vec<usize> = self
            .board()
            .stats
            .iter()
            .enumerate()
            .filter(|(index, stat)| *index != stat_id && stat.shared_from == Some(stat_id as u16))
            .map(|(index, _)| index)
            .collect();
        {
            let Some(stat) = self.board_mut().stats.get_mut(stat_id) else {
                return;
            };
            stat.shared_from = None;
            stat.data = data;
            stat.data_pointer = [0; 4];
        }
        for index in dependents {
            if let Some(dependent) = self.board_mut().stats.get_mut(index) {
                dependent.shared_from = None;
            }
        }
        self.was_modified = true;
    }

    pub fn stat_element(&self, stat_id: usize) -> Option<u8> {
        let stat = self.board().stats.get(stat_id)?;
        self.tile(stat.x as i16, stat.y as i16)
            .map(|tile| tile.element)
    }

    pub fn set_stat_p1(&mut self, stat_id: usize, value: u8) {
        let Some(element) = self.stat_element(stat_id) else {
            return;
        };
        if let Some(stat) = self.board_mut().stats.get_mut(stat_id) {
            stat.p1 = value;
            self.settings[element.min(MAX_ELEMENT) as usize].p1 = value;
            self.was_modified = true;
        }
    }

    pub fn set_stat_p2_low(&mut self, stat_id: usize, value: u8) {
        let Some(element) = self.stat_element(stat_id) else {
            return;
        };
        if let Some(stat) = self.board_mut().stats.get_mut(stat_id) {
            stat.p2 = (stat.p2 & 0x80) | (value & 0x7F);
            self.settings[element.min(MAX_ELEMENT) as usize].p2 = stat.p2;
            self.was_modified = true;
        }
    }

    pub fn set_stat_p2_full(&mut self, stat_id: usize, value: u8) {
        let Some(element) = self.stat_element(stat_id) else {
            return;
        };
        if let Some(stat) = self.board_mut().stats.get_mut(stat_id) {
            stat.p2 = value;
            self.settings[element.min(MAX_ELEMENT) as usize].p2 = value;
            self.was_modified = true;
        }
    }

    pub fn set_stat_bullet_type(&mut self, stat_id: usize, bullets: bool) {
        let Some(element) = self.stat_element(stat_id) else {
            return;
        };
        if let Some(stat) = self.board_mut().stats.get_mut(stat_id) {
            stat.p2 = (stat.p2 & 0x7F) | if bullets { 0 } else { 0x80 };
            self.settings[element.min(MAX_ELEMENT) as usize].p2 = stat.p2;
            self.was_modified = true;
        }
    }

    pub fn set_stat_direction(&mut self, stat_id: usize, step_x: i16, step_y: i16) {
        let Some(element) = self.stat_element(stat_id) else {
            return;
        };
        if let Some(stat) = self.board_mut().stats.get_mut(stat_id) {
            stat.step_x = step_x;
            stat.step_y = step_y;
            let setting = &mut self.settings[element.min(MAX_ELEMENT) as usize];
            setting.step_x = step_x;
            setting.step_y = step_y;
            self.was_modified = true;
        }
    }

    /// The read-only `EditorEditStatSettings(false)` pass runs
    /// `SidebarPromptDirection` with `editable = false`. The prompt exits
    /// immediately but still writes the normalized `NeighborDelta` back into the
    /// stat (`SRC/EDITOR.PAS:515`, `SRC/GAME.PAS:542-557`). Unlike the selected
    /// pass, it does not copy into `EditorStatSettings` or set `was_modified`.
    pub(crate) fn normalize_stat_direction(&mut self, stat_id: usize) {
        let Some(stat) = self.board_mut().stats.get_mut(stat_id) else {
            return;
        };
        let (step_x, step_y) = if stat.step_y == -1 {
            (0, -1)
        } else if stat.step_y == 1 {
            (0, 1)
        } else if stat.step_x == -1 {
            (-1, 0)
        } else {
            (1, 0)
        };
        stat.step_x = step_x;
        stat.step_y = step_y;
    }

    pub fn set_stat_board(&mut self, stat_id: usize, board: u8) {
        let Some(element) = self.stat_element(stat_id) else {
            return;
        };
        if let Some(stat) = self.board_mut().stats.get_mut(stat_id) {
            stat.p3 = board;
            self.settings[element.min(MAX_ELEMENT) as usize].p3 = board;
            self.was_modified = true;
        }
    }

    pub fn set_board_name(&mut self, name: &str) {
        self.board_mut().name.assign(name);
        self.was_modified = true;
    }

    pub fn set_board_max_shots(&mut self, value: u8) {
        self.board_mut().info.max_shots = value;
        self.was_modified = true;
    }

    pub fn toggle_board_dark(&mut self) {
        let dark = self.board().info.is_dark;
        self.board_mut().info.is_dark = !dark;
        self.was_modified = true;
    }

    pub fn set_board_neighbor(&mut self, index: usize, board: u8) -> Result<(), EditorError> {
        if index >= 4 {
            return Err(EditorError::InvalidBoardIndex(index));
        }
        self.board_mut().info.neighbor_boards[index] = board;
        self.was_modified = true;
        Ok(())
    }

    /// Sets a neighbor on a specific board, used after appending a new board
    /// while the board-info menu still refers to the source board.
    pub fn set_board_neighbor_on(
        &mut self,
        board_index: usize,
        slot: usize,
        board: u8,
    ) -> Result<(), EditorError> {
        if slot >= 4 {
            return Err(EditorError::InvalidBoardIndex(slot));
        }
        let Some(target) = self.world.boards.get_mut(board_index) else {
            return Err(EditorError::InvalidBoardIndex(board_index));
        };
        target.info.neighbor_boards[slot] = board;
        self.was_modified = true;
        Ok(())
    }

    /// Sets a stat's destination board on a specific board, used after appending
    /// a new board while the stat editor still refers to the source board.
    pub fn set_stat_board_on(&mut self, board_index: usize, stat_id: usize, board: u8) {
        let Some(target) = self.world.boards.get_mut(board_index) else {
            return;
        };
        let Some(stat) = target.stats.get(stat_id) else {
            return;
        };
        let x = stat.x;
        let y = stat.y;
        if x < 1 || y < 1 || x as usize > BOARD_WIDTH || y as usize > BOARD_HEIGHT {
            return;
        }
        let element = target.tiles[(y - 1) as usize][(x - 1) as usize].element;
        target.stats[stat_id].p3 = board;
        self.settings[element.min(MAX_ELEMENT) as usize].p3 = board;
        self.was_modified = true;
    }

    pub fn toggle_board_reenter(&mut self) {
        self.board_mut().info.reenter_when_zapped = !self.board_mut().info.reenter_when_zapped;
        self.was_modified = true;
    }

    /// `EditorEditBoardInfo` row 9 (`SRC/EDITOR.PAS:331-337`). The `wasModified`
    /// flag is set only for Enter on rows 1-8 (`298-299`), so changing the time
    /// limit alone leaves the world unmodified.
    pub fn set_board_time_limit(&mut self, value: i16) {
        self.board_mut().info.time_limit_sec = value;
    }

    /// `BoardChange` (`SRC/GAME.PAS:270-276`) writes `E_PLAYER` with
    /// `ElementDefs[E_PLAYER].Color` (`$1F`, `SRC/ELEMENTS.PAS:1578-1579`) into
    /// the tile at stat 0 on the board being left. The editor calls it from the
    /// `B` branch (`SRC/EDITOR.PAS:787-796`) and on entry when
    /// `World.Info.CurrentBoard <> 0` (`638-639`).
    fn stamp_player_tile(&mut self, board_index: usize) {
        let Some(board) = self.world.boards.get_mut(board_index) else {
            return;
        };
        let Some(stat) = board.stats.first() else {
            return;
        };
        if stat.x < 1 || stat.y < 1 {
            return;
        }
        let x = stat.x as usize;
        let y = stat.y as usize;
        if x > BOARD_WIDTH || y > BOARD_HEIGHT {
            return;
        }
        board.tiles[y - 1][x - 1] = Tile {
            element: E_PLAYER,
            color: element_def(E_PLAYER).color,
        };
    }

    pub fn select_board(&mut self, index: usize) -> Result<(), EditorError> {
        if index >= self.world.boards.len() {
            return Err(EditorError::InvalidBoardIndex(index));
        }
        if let Some(error) = self.world.board_error(index) {
            return Err(EditorError::CorruptBoard {
                index,
                message: error.to_string(),
            });
        }
        // `B` calls `BoardChange(i)` (`SRC/EDITOR.PAS:787-796`), which stamps
        // the player tile on the board being left before `BoardClose`/
        // `BoardOpen` (`SRC/GAME.PAS:270-276`).
        self.stamp_player_tile(self.board_index);
        self.board_index = index;
        self.world.info.current_board = index as i16;
        // `B` calls `BoardChange` and then `EditorDrawRefresh`
        // (`SRC/EDITOR.PAS:787-796`), which advances the visible star colors.
        self.draw_refresh();
        Ok(())
    }

    /// `EditorAppendBoard` (`SRC/EDITOR.PAS:51-69`).
    pub fn append_board(&mut self, title: &str) -> Result<usize, EditorError> {
        if self.world.boards.len() > MAX_BOARD {
            return Err(EditorError::BoardLimit);
        }
        if title.is_empty() {
            return Err(EditorError::EmptyTitle);
        }
        let mut board = board_create();
        board.name = PascalString::new(title);
        let index = self.world.boards.len();
        self.world.boards.push(board);
        self.board_index = index;
        self.world.info.current_board = index as i16;
        // `EditorAppendBoard` does not set `wasModified` (`SRC/EDITOR.PAS:51-69`).
        Ok(index)
    }

    /// `Z` clear board (`SRC/EDITOR.PAS:762-771`):
    /// clears stats and runs `BoardCreate` without modifying `was_modified`.
    pub fn clear_board(&mut self) {
        self.world.clear_raw_board(self.board_index);
        self.world.boards[self.board_index] = board_create();
    }

    /// `N` new world / refused `L` reset (`SRC/GAME.PAS:327-356`,
    /// `SRC/EDITOR.PAS:747-748`, `776-779`): preserves `EditorLoop` locals
    /// (`cursorX/Y`, `cursorPattern`, `cursorColor`, `copied_*`) and
    /// globals (`SavedBoardFileName`, `DebugEnabled`), while `WorldCreate` calls
    /// `InitElementsGame` without re-calling `InitElementsEditor`.
    pub fn new_world_state(&mut self) {
        let saved_board_file_name = std::mem::take(&mut self.saved_board_file_name);
        let debug_enabled = self.debug_enabled;
        let (cursor_x, cursor_y) = (self.cursor_x, self.cursor_y);
        let pattern = self.pattern;
        let color = self.color;
        let copied_tile = self.copied_tile;
        let copied_stat = self.copied_stat.clone();
        let (copied_x, copied_y) = (self.copied_x, self.copied_y);
        *self = Self::new_world();
        self.saved_board_file_name = saved_board_file_name;
        self.debug_enabled = debug_enabled;
        self.cursor_x = cursor_x;
        self.cursor_y = cursor_y;
        self.pattern = pattern;
        self.color = color;
        self.copied_tile = copied_tile;
        self.copied_stat = copied_stat;
        self.copied_x = copied_x;
        self.copied_y = copied_y;
        self.editor_elements_active = false;
    }

    /// Directory used for `.BRD`/`.HLP` files.
    ///
    /// The reference opens these beside the working directory; the port prefers
    /// the loaded world's directory so a game's files travel together. This is
    /// a documented convenience divergence.
    pub(crate) fn asset_dir(&self) -> PathBuf {
        crate::fsutil::asset_directory(self.path.as_deref())
    }

    /// `EditorTransferBoard` and `EditorEditHelpFile` open their `.BRD`/`.HLP`
    /// files relative to the DOS current directory (`SRC/EDITOR.PAS:540`, `567`,
    /// `1021-1037`), not beside the world (DIV-210).
    fn transfer_dir(&self) -> PathBuf {
        self.working_directory
            .clone()
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
    }

    /// Whether the current board record is larger than the reference's
    /// 20,000-byte DOS `TIoTmpBuf` (`SRC/GAMEVARS.PAS:149`). Such a file is
    /// valid for the port but is not safely savable by the original DOS ZZT
    /// (ADR 0037).
    pub fn board_exceeds_dos_buffer(&self) -> bool {
        crate::world::serialize_board_bytes(self.board())
            .map(|bytes| bytes.len() > 20_000)
            .unwrap_or(false)
    }

    /// `EditorTransferBoard` export branch (`SRC/EDITOR.PAS:564-581`).
    ///
    /// Writes a two-byte little-endian length followed by the board record
    /// (`BoardClose`, `SRC/GAME.PAS:152-214`).
    pub fn export_board(&mut self, name: &str) -> Result<PathBuf, EditorError> {
        // `SidebarPromptString` stores the typed name before the export branch
        // runs (`SRC/GAME.PAS:631-645`), so a failed export still remembers it.
        self.saved_board_file_name = name.to_string();
        let directory = self.transfer_dir();
        let file_name = board_file_name(name);
        // DOS `Rewrite` reuses an existing file regardless of case
        // (`SRC/EDITOR.PAS:567-568`); resolve a case variant before writing so a
        // case-sensitive filesystem does not create a second `.BRD`.
        let path = crate::fsutil::resolve_case_insensitive(&directory, &file_name)
            .unwrap_or_else(|| directory.join(&file_name));
        let bytes = crate::world::serialize_board_bytes(self.board())?;
        let length = i16::try_from(bytes.len())
            .map_err(|_| WorldError::BoardTooLarge { len: bytes.len() })?;
        let mut out = Vec::with_capacity(bytes.len() + 2);
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(&bytes);
        crate::fsutil::write_atomic(&path, &out)?;
        Ok(path)
    }

    /// `EditorTransferBoard` import branch (`SRC/EDITOR.PAS:537-562`).
    ///
    /// Replaces the current board and clears all four neighbors, matching the
    /// reference. On a malformed file the board is left untouched (the
    /// reference blanks it); this safer divergence is documented in
    /// `docs/adr/0012-world-editor.md`.
    ///
    /// The reference reads exactly `BoardLen` bytes after the two-byte prefix
    /// (`EDITOR.PAS:546-550`), so the port bounds the read instead of loading
    /// the whole file. Any bad length, short read, or malformed record is a
    /// typed `InvalidBoardFile`.
    pub fn import_board(&mut self, name: &str) -> Result<PathBuf, EditorError> {
        // See `export_board`: the prompt result is stored before validation.
        self.saved_board_file_name = name.to_string();
        let directory = self.transfer_dir();
        let file_name = board_file_name(name);
        let path = crate::fsutil::resolve_case_insensitive(&directory, &file_name)
            .unwrap_or_else(|| directory.join(&file_name));

        let mut file = fs::File::open(&path)?;
        let mut header = [0u8; 2];
        if let Err(error) = file.read_exact(&mut header) {
            return Err(read_error(&path, error));
        }
        let length = i16::from_le_bytes(header);
        if length <= 0 {
            return Err(invalid_board_file(&path));
        }
        let mut data = vec![0u8; length as usize];
        if let Err(error) = file.read_exact(&mut data) {
            return Err(read_error(&path, error));
        }

        let board = crate::world::parse_board_bytes(&data).map_err(|error| {
            EditorError::InvalidBoardFile(format!("{}: {error}", path.display()))
        })?;
        // `MAX_STAT` is the maximum stat index; a board may hold
        // `MAX_STAT + 1` records (including stat 0) (`SRC/GAMEVARS.PAS:30`).
        if board.stats.len() > MAX_STAT + 1 {
            return Err(EditorError::InvalidBoardFile(format!(
                "{}: too many stats ({} > {})",
                path.display(),
                board.stats.len() - 1,
                MAX_STAT
            )));
        }

        self.world.clear_raw_board(self.board_index);
        self.world.boards[self.board_index] = board;
        self.world.boards[self.board_index].info.neighbor_boards = [0; 4];
        // The import branch calls `EditorDrawRefresh` after `BoardOpen`
        // (`SRC/EDITOR.PAS:559`).
        self.draw_refresh();
        // The reference does not set `wasModified` in `EditorTransferBoard`
        // (`EDITOR.PAS:528-586`); the port marks the world modified so a quit
        // prompts to save the imported board.
        self.was_modified = true;
        Ok(path)
    }

    /// `EditorEditHelpFile` (`SRC/EDITOR.PAS:1021-1037`): reads
    /// `*<name>.HLP` case-insensitively, treating a missing file as empty and
    /// truncating each line to `TTextWindowLine`'s 50-byte limit
    /// (`SRC/TXTWIND.PAS:35`, `561-568`).
    pub fn read_help_file(&self, name: &str) -> Result<(PathBuf, Vec<Vec<u8>>), EditorError> {
        let directory = self.transfer_dir();
        let file_name = help_file_name(name);
        let path = crate::fsutil::resolve_case_insensitive(&directory, &file_name)
            .unwrap_or_else(|| directory.join(&file_name));
        let data = match fs::read(&path) {
            Ok(data) => data,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error.into()),
        };
        let lines = text::text_file_lines(&data)
            .into_iter()
            .map(|mut line| {
                line.truncate(crate::textfile::TEXT_WINDOW_LINE_LIMIT);
                line
            })
            .collect();
        Ok((path, lines))
    }

    /// `TextWindowSaveFile` (`SRC/TXTWIND.PAS:600-617`, `35`): writes
    /// every line truncated to 50 bytes with a CRLF terminator.
    pub fn write_help_file(&self, path: &Path, lines: &[Vec<u8>]) -> Result<(), EditorError> {
        let truncated: Vec<Vec<u8>> = lines
            .iter()
            .map(|line| {
                line.iter()
                    .copied()
                    .take(crate::textfile::TEXT_WINDOW_LINE_LIMIT)
                    .collect()
            })
            .collect();
        crate::fsutil::write_atomic(path, &text::lines_to_text_file(&truncated))?;
        Ok(())
    }

    /// `GameDebugPrompt` (`SRC/GAME.PAS:1354-1409`) for the editor's `?` key.
    ///
    /// A leading `+` sets and `-` clears a world flag; the remaining word may
    /// also be a cheat command. The reference only refreshes the sidebar; it
    /// does not report a status message (DIV-070).
    pub fn debug_command(&mut self, input: &str) {
        let parsed = crate::debug::DebugInput::parse(input);
        if let Some(set) = parsed.flag_change {
            if set {
                self.set_flag(&parsed.word);
            } else {
                self.clear_flag(&parsed.word);
            }
        }
        // `DebugEnabled := WorldGetFlagPosition('DEBUG') >= 0` runs after the
        // flag change, even for an empty prompt (`SRC/GAME.PAS:1380`).
        self.debug_enabled = self.flag_set("DEBUG");
        if parsed.word.is_empty() {
            return;
        }
        match parsed.word.as_str() {
            "HEALTH" => {
                // `World.Info.Health := World.Info.Health + 50` in a 16-bit
                // `integer` wraps at 32767 (`SRC/GAME.PAS:1382-1395`).
                self.world.info.health = self.world.info.health.wrapping_add(50);
            }
            "AMMO" => {
                self.world.info.ammo = self.world.info.ammo.wrapping_add(5);
            }
            "KEYS" => {
                self.world.info.keys = [true; 7];
            }
            "TORCHES" => {
                self.world.info.torches = self.world.info.torches.wrapping_add(3);
            }
            "TIME" => {
                self.world.info.board_time_sec = self.world.info.board_time_sec.wrapping_sub(30);
            }
            "GEMS" => {
                self.world.info.gems = self.world.info.gems.wrapping_add(5);
            }
            "DARK" => {
                self.board_mut().info.is_dark = parsed.toggle;
            }
            "ZAP" => {
                self.debug_zap();
            }
            _ => {}
        }
    }

    /// `ZAP` clears the four tiles around stat 0 (`SRC/GAME.PAS:1397-1403`).
    fn debug_zap(&mut self) {
        let Some(player) = self.board().stats.first() else {
            return;
        };
        let (x, y) = (player.x as i16, player.y as i16);
        let neighbors = [(x, y - 1), (x, y + 1), (x - 1, y), (x + 1, y)];
        for (tile_x, tile_y) in neighbors {
            if !in_bounds(tile_x, tile_y) {
                continue;
            }
            if let Some(stat_id) = get_stat_id_at(self.board(), tile_x, tile_y)
                && stat_id != 0
            {
                remove_stat(self.board_mut(), stat_id);
            }
            let row = (tile_y - 1) as usize;
            let column = (tile_x - 1) as usize;
            self.board_mut().tiles[row][column].element = E_EMPTY;
        }
    }

    pub fn flag_set(&self, flag: &str) -> bool {
        self.flag_position(flag).is_some()
    }

    /// `WorldSetFlag` (`SRC/OOP.PAS:314-324`).
    pub fn set_flag(&mut self, flag: &str) {
        if self.flag_set(flag) {
            return;
        }
        let slot = self
            .world
            .info
            .flags
            .iter()
            .position(PascalString::is_empty)
            .unwrap_or(self.world.info.flags.len() - 1);
        // A Turbo Pascal string assignment keeps the slot's fixed-width padding
        // bytes beyond the new length (`SRC/OOP.PAS:314-324`).
        self.world.info.flags[slot].assign(flag);
    }

    /// `WorldClearFlag` (`SRC/OOP.PAS:326-332`).
    pub fn clear_flag(&mut self, flag: &str) {
        if let Some(slot) = self.flag_position(flag) {
            // `WorldClearFlag` also assigns a Turbo Pascal string, preserving
            // the slot's old padding (`SRC/OOP.PAS:326-332`).
            self.world.info.flags[slot].assign("");
        }
    }

    /// `WorldGetFlagPosition` (`SRC/OOP.PAS:303-332`) returns the last match,
    /// which is the slot `WorldClearFlag` clears.
    fn flag_position(&self, flag: &str) -> Option<usize> {
        self.world
            .info
            .flags
            .iter()
            .rposition(|stored| stored.as_bytes() == flag.as_bytes())
    }

    fn set_tile(&mut self, x: i16, y: i16, tile: Tile) {
        if !in_bounds(x, y) {
            return;
        }
        self.board_mut().tiles[(y - 1) as usize][(x - 1) as usize] = tile;
    }
}

pub fn in_bounds(x: i16, y: i16) -> bool {
    x >= 1 && x <= BOARD_WIDTH as i16 && y >= 1 && y <= BOARD_HEIGHT as i16
}

/// Runs `ElementStarDraw`'s stored-color side effect at `(x, y)`
/// (`SRC/ELEMENTS.PAS:669-675`). The reference bumps whatever tile is there,
/// regardless of its element.
fn bump_star_color(board: &mut Board, x: i16, y: i16) {
    if !in_bounds(x, y) {
        return;
    }
    let tile = &mut board.tiles[(y - 1) as usize][(x - 1) as usize];
    tile.color = tile.color.wrapping_add(1);
    if tile.color > 15 {
        tile.color = 9;
    }
}

/// Runs the element draw procedure's stored-tile side effect for one tile
/// (`BoardDrawTile`, `SRC/GAME.PAS:380-382`). Only the star draw proc mutates
/// the board (`ElementStarDraw`, `SRC/ELEMENTS.PAS:669-675`).
fn draw_board_tile(board: &mut Board, x: i16, y: i16) {
    if !in_bounds(x, y) {
        return;
    }
    if board.tiles[(y - 1) as usize][(x - 1) as usize].element == E_STAR {
        bump_star_color(board, x, y);
    }
}

/// `EditorDrawTileAndNeighborsAt` (`SRC/EDITOR.PAS:145-156`): the tile and its
/// four `NeighborDeltaX/Y` neighbors (`SRC/GAME.PAS:97-98`).
fn draw_board_tile_and_neighbors(board: &mut Board, x: i16, y: i16) {
    draw_board_tile(board, x, y);
    for (dx, dy) in [(0, -1), (0, 1), (-1, 0), (1, 0)] {
        if in_bounds(x + dx, y + dy) {
            draw_board_tile(board, x + dx, y + dy);
        }
    }
}

/// `BoardDrawBorder` (`SRC/GAME.PAS:401-414`): top and bottom rows, then left
/// and right columns, so each corner is drawn twice.
fn draw_board_border(board: &mut Board) {
    for x in 1..=BOARD_WIDTH as i16 {
        draw_board_tile(board, x, 1);
        draw_board_tile(board, x, BOARD_HEIGHT as i16);
    }
    for y in 1..=BOARD_HEIGHT as i16 {
        draw_board_tile(board, 1, y);
        draw_board_tile(board, BOARD_WIDTH as i16, y);
    }
}

fn invalid_board_file(path: &Path) -> EditorError {
    EditorError::InvalidBoardFile(path.display().to_string())
}

fn read_error(path: &Path, error: std::io::Error) -> EditorError {
    if error.kind() == std::io::ErrorKind::UnexpectedEof {
        invalid_board_file(path)
    } else {
        EditorError::Io(error)
    }
}

/// Appends `.BRD` unless the name already carries it (the reference prompt only
/// accepts alphanumeric characters, so a typed name is always a bare stem).
fn board_file_name(name: &str) -> String {
    if name.to_ascii_lowercase().ends_with(".brd") {
        name.to_string()
    } else {
        format!("{name}.BRD")
    }
}

/// Appends `.HLP` unless the name already carries it
/// (`TextWindowOpenFile`, `SRC/TXTWIND.PAS:530-533`).
fn help_file_name(name: &str) -> String {
    if name.to_ascii_lowercase().ends_with(".hlp") {
        name.to_string()
    } else {
        format!("{name}.HLP")
    }
}

pub fn world_has_secret(world: &World) -> bool {
    world
        .info
        .flags
        .iter()
        .any(|flag| flag.as_bytes() == b"SECRET")
}

pub fn cannot_edit_reason(world: &World) -> Option<EditorError> {
    if world.info.is_save {
        Some(EditorError::SavedGame)
    } else if world_has_secret(world) {
        Some(EditorError::SecretWorld(
            String::from_utf8_lossy(world.info.name.as_bytes()).into_owned(),
        ))
    } else {
        None
    }
}

/// `GetStatIdAt` (`SRC/GAME.PAS:971-984`).
pub fn get_stat_id_at(board: &Board, x: i16, y: i16) -> Option<usize> {
    board
        .stats
        .iter()
        .position(|stat| stat.x as i16 == x && stat.y as i16 == y)
}

/// `BoardPrepareTileForPlacement` (`SRC/GAME.PAS:986-1004`).
pub fn board_prepare_tile_for_placement(board: &mut Board, x: i16, y: i16) -> bool {
    if !in_bounds(x, y) {
        return false;
    }
    match get_stat_id_at(board, x, y) {
        Some(0) => false,
        Some(stat_id) => {
            remove_stat(board, stat_id);
            true
        }
        None => {
            let row = (y - 1) as usize;
            let column = (x - 1) as usize;
            if !is_placeable_on_top(board.tiles[row][column].element) {
                board.tiles[row][column].element = E_EMPTY;
            }
            true
        }
    }
}

/// `AddStat` (`SRC/GAME.PAS:898-925`).
pub fn add_stat(
    board: &mut Board,
    x: i16,
    y: i16,
    element: u8,
    color: u8,
    cycle: i16,
    template: &Stat,
) -> Option<usize> {
    if !in_bounds(x, y) {
        return None;
    }
    if board.stats.len() > MAX_STAT {
        return None;
    }

    let row = (y - 1) as usize;
    let column = (x - 1) as usize;
    let under = board.tiles[row][column];

    let mut stat = template.clone();
    stat.x = x as u8;
    stat.y = y as u8;
    stat.cycle = cycle;
    stat.under = under;
    stat.data_pos = 0;
    stat.data_pointer = [0; 4];
    stat.shared_from = None;
    board.stats.push(stat);
    let index = board.stats.len() - 1;

    let tile_color = if is_placeable_on_top(under.element) {
        (color & 0x0F) + (under.color & 0x70)
    } else {
        color
    };
    board.tiles[row][column] = Tile {
        element,
        color: tile_color,
    };
    // `AddStat` draws the new tile (`SRC/GAME.PAS:922-923`), which advances a
    // star's stored color (`SRC/ELEMENTS.PAS:669-675`).
    draw_board_tile(board, x, y);
    Some(index)
}

/// `RemoveStat` (`SRC/GAME.PAS:927-969`).
///
/// The editor shifts later stats down and adjusts `Follower`/`Leader` and
/// `shared_from` references to match file-format indices.
pub fn remove_stat(board: &mut Board, stat_id: usize) {
    crate::world::remove_stat(board, stat_id);
}

/// `MoveStat` (`SRC/GAME.PAS:1006-1053`).
pub fn move_stat(board: &mut Board, stat_id: usize, new_x: i16, new_y: i16) -> bool {
    if stat_id >= board.stats.len() || !in_bounds(new_x, new_y) {
        return false;
    }
    let old_x = board.stats[stat_id].x as i16;
    let old_y = board.stats[stat_id].y as i16;
    if !in_bounds(old_x, old_y) {
        return false;
    }

    let old_row = (old_y - 1) as usize;
    let old_column = (old_x - 1) as usize;
    let new_row = (new_y - 1) as usize;
    let new_column = (new_x - 1) as usize;

    let old_tile = board.tiles[old_row][old_column];
    let new_tile = board.tiles[new_row][new_column];
    let under = board.stats[stat_id].under;
    board.stats[stat_id].under = new_tile;

    let new_color = if old_tile.element == E_PLAYER {
        old_tile.color
    } else if new_tile.element == E_EMPTY {
        old_tile.color & 0x0F
    } else {
        (old_tile.color & 0x0F) + (new_tile.color & 0x70)
    };

    board.tiles[new_row][new_column] = Tile {
        element: old_tile.element,
        color: new_color,
    };
    board.tiles[old_row][old_column] = under;
    board.stats[stat_id].x = new_x as u8;
    board.stats[stat_id].y = new_y as u8;
    true
}

/// `StatTemplateDefault` (`SRC/GAME.PAS:102-106`).
pub fn stat_template_default() -> Stat {
    Stat {
        x: 0,
        y: 0,
        step_x: 0,
        step_y: 0,
        cycle: 0,
        p1: 0,
        p2: 0,
        p3: 0,
        follower: -1,
        leader: -1,
        under: Tile::default(),
        data_pointer: [0; 4],
        data_pos: 0,
        data: Vec::new(),
        shared_from: None,
        unk1: [0; 4],
        unk2: [0; 4],
    }
}

/// `BoardCreate` (`SRC/GAME.PAS:278-325`).
pub fn board_create() -> Board {
    let mut tiles = [[Tile {
        element: E_EMPTY,
        color: 0,
    }; BOARD_WIDTH]; BOARD_HEIGHT];
    let border = Tile {
        element: E_NORMAL,
        color: 0x0E,
    };
    tiles[0].fill(border);
    tiles[BOARD_HEIGHT - 1].fill(border);
    for row in &mut tiles {
        row[0] = border;
        row[BOARD_WIDTH - 1] = border;
    }
    let player = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    tiles[BOARD_HEIGHT / 2 - 1][BOARD_WIDTH / 2 - 1] = player;

    Board {
        name: PascalString::new(""),
        tiles,
        info: BoardInfo {
            max_shots: 255,
            is_dark: false,
            is_dark_raw: 0,
            neighbor_boards: [0; 4],
            reenter_when_zapped: false,
            reenter_when_zapped_raw: 0,
            message: PascalString::new(""),
            start_player_x: 30,
            start_player_y: 12,
            time_limit_sec: 0,
            padding: [0; 16],
        },
        stats: vec![Stat {
            x: 30,
            y: 12,
            step_x: 0,
            step_y: 0,
            cycle: 1,
            p1: 0,
            p2: 0,
            p3: 0,
            follower: 0,
            leader: 0,
            under: Tile {
                element: E_EMPTY,
                color: 0,
            },
            data_pointer: [0; 4],
            data_pos: 0,
            data: Vec::new(),
            shared_from: None,
            unk1: [0; 4],
            unk2: [0; 4],
        }],
        trailing: Vec::new(),
    }
}

/// Whether the world is the blank `WorldCreate` state, whose reference
/// `World.BoardCount = 0` makes `EditorLoop` append a board (`SRC/EDITOR.PAS:641-643`).
/// The port keeps the single title board in `boards`, so the blank shape is
/// detected from the `WorldCreate` name/board pair.
fn is_blank_entry_world(world: &World) -> bool {
    // The parser represents reference `World.BoardCount = 0` as one board.
    world.boards.len() == 1
}

/// `WorldCreate` (`SRC/GAME.PAS:327-356`).
pub fn world_create() -> World {
    let mut board = board_create();
    board.name = PascalString::new("Title screen");
    World {
        info: WorldInfo {
            ammo: 0,
            gems: 0,
            keys: [false; 7],
            keys_raw: [0; 7],
            health: 100,
            current_board: 0,
            torches: 0,
            torch_ticks: 0,
            energizer_ticks: 0,
            unk1: 0,
            score: 0,
            name: PascalString::new(""),
            flags: std::array::from_fn(|_| PascalString::new("")),
            board_time_sec: 0,
            board_time_hsec: 0,
            is_save: false,
            is_save_raw: 0,
            padding: [0; 14],
        },
        boards: vec![board],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    }
}

#[cfg(test)]
mod mutation_tests;
#[cfg(test)]
mod tests {
    use super::*;

    fn editor_with_board() -> Editor {
        let mut editor = Editor::new_world();
        editor.clear_board();
        editor
    }

    fn template() -> Stat {
        Stat {
            x: 0,
            y: 0,
            step_x: 0,
            step_y: 0,
            cycle: 3,
            p1: 1,
            p2: 0,
            p3: 0,
            follower: -1,
            leader: -1,
            under: Tile::default(),
            data_pointer: [1, 2, 3, 4],
            data_pos: 7,
            data: b"@end\r".to_vec(),
            shared_from: None,
            unk1: [9; 4],
            unk2: [8; 4],
        }
    }

    // The two-byte `.BRD` length can encode up to `i16::MAX`; the port supports
    // the full format limit instead of the reference's 20,000-byte DOS buffer
    // (`SRC/GAMEVARS.PAS:149`, `SRC/GAME.PAS:152-213`, `SRC/EDITOR.PAS:564-581`,
    // ADR 0037).
    // Port extension: a board over the reference's 20,000-byte DOS save buffer
    // is valid here but not safely savable by the original DOS ZZT (ADR 0037).
    #[test]
    fn board_over_the_dos_buffer_reports_a_warning() {
        let mut editor = editor_with_board();
        let mut stat = template();
        stat.data = vec![0u8; 20_000];
        editor.board_mut().stats.push(stat);

        assert!(editor.board_exceeds_dos_buffer());
    }

    #[test]
    fn board_at_the_dos_buffer_limit_does_not_warn() {
        let mut editor = editor_with_board();
        let base = crate::world::serialize_board_bytes(editor.board())
            .expect("serialize")
            .len();
        assert!(base + 33 < 20_000);
        let mut stat = template();
        stat.data = vec![0u8; 20_000 - base - 33];
        editor.board_mut().stats.push(stat);

        assert_eq!(
            crate::world::serialize_board_bytes(editor.board())
                .expect("serialize")
                .len(),
            20_000
        );
        assert!(!editor.board_exceeds_dos_buffer());
    }

    #[test]
    fn export_rejects_a_board_over_the_format_limit() {
        let mut editor = editor_with_board();
        let mut stat = template();
        stat.data = vec![0u8; crate::world::MAX_BOARD_BYTES];
        editor.board_mut().stats.push(stat);

        assert!(matches!(
            editor.export_board("BIG"),
            Err(EditorError::World(WorldError::BoardTooLarge { len }))
                if len > crate::world::MAX_BOARD_BYTES
        ));
    }

    // Reference: `WorldCreate`/`BoardCreate` (`SRC/GAME.PAS:278-356`) create one
    // board named `Title screen`, fill the border, and put the player at
    // `BOARD_WIDTH div 2`, `BOARD_HEIGHT div 2` (30, 12).
    #[test]
    fn new_world_matches_world_create_defaults() {
        let editor = Editor::new_world();
        assert_eq!(editor.world.boards.len(), 1);
        assert_eq!(editor.world.info.health, 100);
        assert_eq!(editor.world.info.current_board, 0);
        assert!(!editor.world.info.is_save);
        assert_eq!(editor.world.info.name.as_bytes(), b"");
        assert_eq!(editor.board().name.as_bytes(), b"Title screen");
        assert_eq!(editor.board().info.max_shots, 255);
        assert_eq!(editor.board().tiles[0][0].element, E_NORMAL);
        assert_eq!(editor.board().tiles[0][0].color, 0x0E);
        assert_eq!(editor.board().stats[0].x, 30);
        assert_eq!(editor.board().stats[0].y, 12);
        assert_eq!(editor.board().tiles[11][29].element, E_PLAYER);
    }

    // Reference: `EditorPatterns[1..5]` is `E_SOLID`, `E_NORMAL`,
    // `E_BREAKABLE`, `E_EMPTY`, `E_LINE` (`SRC/ELEMENTS.PAS:1945-1949`), and
    // `place_tile` maps the 1-based cursor pattern to that element
    // (`SRC/EDITOR.PAS:228-230`).
    #[test]
    fn placing_each_pattern_uses_the_reference_element() {
        let mut editor = editor_with_board();
        for (index, element) in EDITOR_PATTERNS.iter().enumerate() {
            let x = 5 + index as i16;
            editor.cursor_x = x;
            editor.cursor_y = 5;
            editor.pattern = index as u8 + 1;
            editor.color = 0x0E;
            editor.place_tile(x, 5);
            assert_eq!(
                editor.tile(x, 5),
                Some(Tile {
                    element: *element,
                    color: 0x0E,
                })
            );
        }
    }

    // Reference: SRC/GAME.PAS:898-925 AddStat and 986-1004
    // BoardPrepareTileForPlacement.
    #[test]
    fn placing_a_pattern_replaces_non_top_tiles_and_keeps_top_tiles() {
        let mut editor = editor_with_board();
        editor.cursor_x = 5;
        editor.cursor_y = 5;
        editor.pattern = 1;
        editor.color = 0x0E;
        editor.place_tile(5, 5);
        assert_eq!(
            editor.tile(5, 5),
            Some(Tile {
                element: 21,
                color: 0x0E
            })
        );

        editor.cursor_x = 6;
        editor.cursor_y = 5;
        editor.set_tile_for_test(
            6,
            5,
            Tile {
                element: 19,
                color: 0xF9,
            },
        );
        editor.place_tile(6, 5);
        assert_eq!(
            editor.tile(6, 5),
            Some(Tile {
                element: 21,
                color: 0x0E
            })
        );
    }

    #[test]
    fn copied_stat_adds_a_stat_and_copies_data_without_pointer_bytes() {
        let mut editor = editor_with_board();
        editor.copied_tile = Tile {
            element: 36,
            color: 0x0F,
        };
        editor.copied_stat = Some(template());
        editor.pattern = 6;

        editor.place_tile(4, 4);
        let stats = &editor.board().stats;
        assert_eq!(stats.len(), 2);
        let stat = &stats[1];
        assert_eq!(stat.x, 4);
        assert_eq!(stat.y, 4);
        assert_eq!(stat.cycle, 3);
        assert_eq!(stat.under.element, E_EMPTY);
        assert_eq!(stat.data, b"@end\r");
        assert_eq!(stat.data_pointer, [0; 4]);
        assert_eq!(stat.data_pos, 0);
        assert_eq!(stat.shared_from, None);
        assert_eq!(
            editor.tile(4, 4),
            Some(Tile {
                element: 36,
                color: 0x0F
            })
        );
    }

    #[test]
    fn player_tile_cannot_be_modified() {
        let mut editor = editor_with_board();
        assert!(!editor.prepare_modify_tile(30, 12));
        assert_eq!(
            editor.tile(30, 12),
            Some(Tile {
                element: E_PLAYER,
                color: 0x1F
            })
        );
    }

    #[test]
    fn stat_cap_matches_max_stat() {
        let mut board = board_create();
        while board.stats.len() <= MAX_STAT {
            let mut stat = template();
            stat.data.clear();
            board.stats.push(stat);
        }
        assert_eq!(board.stats.len(), MAX_STAT + 1);
        assert!(add_stat(&mut board, 2, 2, 36, 0x0F, 3, &template()).is_none());
    }

    // Reference: `EditorPrepareModifyStatAtCursor` checks `Board.StatCount <
    // MAX_STAT` before preparing the tile (`SRC/EDITOR.PAS:217-223`).
    #[test]
    fn prepare_modify_stat_at_checks_the_stat_cap() {
        let mut editor = editor_with_board();
        editor.was_modified = false;
        assert!(editor.prepare_modify_stat_at(5, 5));
        assert!(editor.was_modified);

        while editor.board().stats.len() <= MAX_STAT {
            let mut stat = template();
            stat.data.clear();
            editor.board_mut().stats.push(stat);
        }
        assert!(!editor.prepare_modify_stat_at(5, 5));
    }

    // Reference: `EditorSetAndCopyTile` stores the placed tile and clears the
    // copied-stat flag (`SRC/EDITOR.PAS:187-198`).
    #[test]
    fn set_and_copy_tile_replaces_the_copied_state() {
        let mut editor = editor_with_board();
        editor.copied_stat = Some(template());
        editor.copied_x = 1;
        editor.copied_y = 1;

        editor.set_and_copy_tile(3, 4, 36, 0x0F);
        assert_eq!(
            editor.tile(3, 4),
            Some(Tile {
                element: 36,
                color: 0x0F
            })
        );
        assert_eq!(
            editor.copied_tile,
            Tile {
                element: 36,
                color: 0x0F
            }
        );
        assert!(editor.copied_stat.is_none());
        assert_eq!((editor.copied_x, editor.copied_y), (3, 4));
    }

    #[test]
    fn editing_shared_stat_text_detaches_it() {
        let mut editor = editor_with_board();
        let mut source = template();
        source.data = b"old\r".to_vec();
        editor.board_mut().stats.push(source);
        let mut shared = template();
        shared.data = b"old\r".to_vec();
        shared.shared_from = Some(1);
        editor.board_mut().stats.push(shared);

        editor.edit_stat_text(2, b"new\r".to_vec());
        assert_eq!(editor.board().stats[2].shared_from, None);
        assert_eq!(editor.board().stats[2].data, b"new\r");
    }

    #[test]
    fn editing_a_shared_source_detaches_later_dependents() {
        let mut editor = editor_with_board();
        let mut source = template();
        source.data = b"old\r".to_vec();
        editor.board_mut().stats.push(source);
        let mut shared = template();
        shared.data = b"old\r".to_vec();
        shared.shared_from = Some(1);
        editor.board_mut().stats.push(shared);

        editor.edit_stat_text(1, b"new\r".to_vec());
        assert_eq!(editor.board().stats[1].shared_from, None);
        assert_eq!(editor.board().stats[1].data, b"new\r");
        assert_eq!(editor.board().stats[2].shared_from, None);
        assert_eq!(editor.board().stats[2].data, b"old\r");
        assert!(crate::world::serialize_world(&editor.world).is_ok());
    }

    #[test]
    fn board_specific_stat_and_neighbor_edits_do_not_follow_the_selected_board() {
        let mut editor = Editor::new_world();
        editor.append_board("Second").unwrap();
        editor.select_board(0).unwrap();

        editor.set_board_neighbor_on(0, 0, 1).unwrap();
        editor.set_stat_board_on(0, 0, 1);
        assert_eq!(editor.world.boards[0].info.neighbor_boards[0], 1);
        assert_eq!(editor.world.boards[0].stats[0].p3, 1);
        assert_eq!(editor.world.boards[1].info.neighbor_boards[0], 0);
        assert_eq!(editor.world.boards[1].stats[0].p3, 0);
    }

    // Reference: SRC/GAME.PAS:1006-1053 MoveStat swaps Under and preserves
    // background colors.
    #[test]
    fn move_stat_swaps_under_and_preserves_background() {
        let mut board = board_create();
        board.tiles[4][4] = Tile {
            element: E_PLAYER,
            color: 0x1F,
        };
        board.stats[0].x = 5;
        board.stats[0].y = 5;
        board.stats[0].under = Tile {
            element: E_EMPTY,
            color: 0,
        };
        board.tiles[4][3] = Tile {
            element: E_NORMAL,
            color: 0x4E,
        };

        assert!(move_stat(&mut board, 0, 4, 5));
        assert_eq!(
            board.tiles[4][4],
            Tile {
                element: E_EMPTY,
                color: 0
            }
        );
        assert_eq!(
            board.tiles[4][3],
            Tile {
                element: E_PLAYER,
                color: 0x1F
            }
        );
        assert_eq!(board.stats[0].x, 4);
        assert_eq!(board.stats[0].y, 5);
        assert_eq!(
            board.stats[0].under,
            Tile {
                element: E_NORMAL,
                color: 0x4E
            }
        );
    }

    // Reference: `MoveStat` reads `Tiles[X][Y]` even when stat
    // 0 is off-board (`SRC/GAME.PAS:1006-1053`), reading a board-edge tile. The
    // port refuses the move safely (`src/editor/mod.rs:1104-1112`).
    #[test]
    fn move_stat_refuses_an_off_board_stat() {
        let mut board = board_create();
        board.stats[0].x = 0;
        board.stats[0].y = 0;
        assert!(!move_stat(&mut board, 0, 5, 5));
    }

    #[test]
    fn flood_fill_is_bounded_and_matches_color() {
        let mut editor = editor_with_board();
        editor.pattern = 1;
        editor.color = 0x0E;
        editor.flood_fill(5, 5);
        assert_eq!(
            editor.tile(5, 5),
            Some(Tile {
                element: 21,
                color: 0x0E
            })
        );
        assert_eq!(
            editor.tile(2, 2),
            Some(Tile {
                element: 21,
                color: 0x0E
            })
        );
        assert_eq!(
            editor.tile(1, 1),
            Some(Tile {
                element: E_NORMAL,
                color: 0x0E
            })
        );
        assert_eq!(
            editor.tile(30, 12),
            Some(Tile {
                element: E_PLAYER,
                color: 0x1F
            })
        );
    }

    #[test]
    fn flood_fill_handles_more_than_a_byte_queue() {
        let mut editor = editor_with_board();
        for y in 1..=20 {
            for x in 1..=25 {
                editor.set_tile_for_test(
                    x,
                    y,
                    Tile {
                        element: E_NORMAL,
                        color: 0x0E,
                    },
                );
            }
        }
        editor.pattern = 1;
        editor.color = 0x0E;
        editor.flood_fill(1, 1);

        let mut filled = 0;
        for y in 1..=20 {
            for x in 1..=25 {
                if editor.tile(x, y)
                    == Some(Tile {
                        element: 21,
                        color: 0x0E,
                    })
                {
                    filled += 1;
                }
            }
        }
        assert!(filled > 256, "filled only {filled} cells");
    }

    #[test]
    fn empty_flood_fill_ignores_color() {
        let mut editor = editor_with_board();
        editor.set_tile_for_test(
            2,
            2,
            Tile {
                element: E_EMPTY,
                color: 3,
            },
        );
        editor.set_tile_for_test(
            2,
            3,
            Tile {
                element: E_EMPTY,
                color: 4,
            },
        );
        editor.set_tile_for_test(
            2,
            4,
            Tile {
                element: 21,
                color: 0x0E,
            },
        );
        editor.pattern = 2;
        editor.color = 0x0F;
        editor.flood_fill(2, 2);
        assert_eq!(
            editor.tile(2, 2),
            Some(Tile {
                element: 22,
                color: 0x0F
            })
        );
        assert_eq!(
            editor.tile(2, 3),
            Some(Tile {
                element: 22,
                color: 0x0F
            })
        );
        assert_eq!(
            editor.tile(2, 4),
            Some(Tile {
                element: 21,
                color: 0x0E
            })
        );
    }

    #[test]
    fn text_entry_uses_text_elements_and_moves_right() {
        let mut editor = editor_with_board();
        editor.cursor_x = 10;
        editor.cursor_y = 10;
        editor.color = 0x0E;
        editor.enter_text_char('A');
        assert_eq!(
            editor.tile(10, 10),
            Some(Tile {
                element: 52,
                color: b'A'
            })
        );
        assert_eq!(editor.cursor_x, 11);
    }

    #[test]
    fn board_append_and_clear_follow_reference_defaults() {
        let mut editor = Editor::new_world();
        editor.was_modified = false;
        let index = editor.append_board("Second").unwrap();
        assert_eq!(index, 1);
        assert_eq!(editor.board_index, 1);
        assert_eq!(editor.world.info.current_board, 1);
        assert_eq!(editor.board().name.as_bytes(), b"Second");
        assert_eq!(editor.board().stats.len(), 1);
        assert_eq!(editor.board().info.max_shots, 255);
        // Reference: `EditorAppendBoard` does not set `wasModified`
        // (`SRC/EDITOR.PAS:51-69`).
        assert!(!editor.was_modified);
        assert!(matches!(
            editor.append_board(""),
            Err(EditorError::EmptyTitle)
        ));

        editor.clear_board();
        assert_eq!(editor.board().name.as_bytes(), b"");
        assert_eq!(editor.board().stats.len(), 1);
        assert_eq!(editor.board().stats[0].x, 30);
        // `Z` clear board leaves
        // `wasModified` unchanged (`SRC/EDITOR.PAS:762-771`).
        assert!(!editor.was_modified);
    }

    #[test]
    fn board_info_edits_set_modified() {
        let mut editor = Editor::new_world();
        editor.was_modified = false;
        editor.set_board_name("New");
        assert!(editor.was_modified);
        editor.set_board_max_shots(10);
        editor.toggle_board_dark();
        editor.set_board_neighbor(0, 3).unwrap();
        editor.toggle_board_reenter();
        editor.set_board_time_limit(60);
        assert_eq!(editor.board().name.as_bytes(), b"New");
        assert_eq!(editor.board().info.max_shots, 10);
        assert!(editor.board().info.is_dark);
        assert_eq!(editor.board().info.neighbor_boards[0], 3);
        assert!(editor.board().info.reenter_when_zapped);
        assert_eq!(editor.board().info.time_limit_sec, 60);

        // `EditorEditBoardInfo` excludes row 9 (Time limit) from the
        // `wasModified` set (`SRC/EDITOR.PAS:298-299`), so changing only the
        // time limit leaves the world unmodified and `Q` does not ask to save.
        editor.was_modified = false;
        editor.set_board_time_limit(30);
        assert_eq!(editor.board().info.time_limit_sec, 30);
        assert!(
            !editor.was_modified,
            "the time-limit row does not set wasModified"
        );
    }

    #[test]
    fn save_refuses_a_non_regular_target() {
        let mut editor = Editor::new_world();
        let directory = std::env::temp_dir().join(format!(
            "zzt-port-editor-save-{}-directory",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();

        let result = editor.save(&directory);
        assert!(matches!(result, Err(EditorError::Io(_))));
        assert_eq!(editor.path, None);
        let _ = fs::remove_dir_all(&directory);
    }

    #[cfg(unix)]
    #[test]
    fn save_refuses_a_symlink_target() {
        let mut editor = Editor::new_world();
        let directory = std::env::temp_dir().join(format!(
            "zzt-port-editor-save-{}-symlink",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let target = directory.join("target.ZZT");
        let link = directory.join("link.ZZT");
        fs::write(&target, b"keep").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();

        let result = editor.save(&link);
        assert!(matches!(result, Err(EditorError::Io(_))));
        assert_eq!(fs::read(&target).unwrap(), b"keep");
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn saved_games_and_secret_worlds_are_refused() {
        let mut world = world_create();
        world.info.is_save = true;
        assert!(matches!(
            cannot_edit_reason(&world),
            Some(EditorError::SavedGame)
        ));

        world.info.is_save = false;
        world.info.flags[0] = PascalString::new("SECRET");
        assert!(matches!(
            cannot_edit_reason(&world),
            Some(EditorError::SecretWorld(_))
        ));
    }

    // Reference: `EditorLoop`'s `L` branch refuses saved games/SECRET worlds
    // only when `DebugEnabled` is false (`SRC/EDITOR.PAS:736-749`), and the
    // global survives loads (`SRC/ZZT.PAS:167`, `SRC/GAME.PAS:1380`).
    #[test]
    fn debug_flag_allows_loading_saved_games_and_secret_worlds() {
        let directory =
            std::env::temp_dir().join(format!("zzt-port-editor-load-{}-debug", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("SAVED.ZZT");

        let mut world = world_create();
        world.info.is_save = true;
        fs::write(&path, crate::world::serialize_world(&world).unwrap()).unwrap();

        let mut editor = editor_with_board();
        assert!(matches!(editor.load(&path), Err(EditorError::SavedGame)));
        editor.debug_command("+DEBUG");
        assert!(editor.debug_enabled);
        editor.saved_board_file_name = "ARENA".to_string();
        editor
            .load(&path)
            .expect("DEBUG should allow loading a saved game");
        assert_eq!(editor.saved_board_file_name, "ARENA");
        assert!(editor.debug_enabled, "DebugEnabled survives a load");

        world.info.is_save = false;
        world.info.flags[0] = PascalString::new("SECRET");
        fs::write(&path, crate::world::serialize_world(&world).unwrap()).unwrap();
        editor
            .load(&path)
            .expect("DEBUG should survive and allow a SECRET world");
        assert!(editor.debug_enabled);

        let _ = fs::remove_dir_all(&directory);
    }

    // Reference: a world's `DEBUG` flag does not set `DebugEnabled`; only
    // `GameDebugPrompt` does (`SRC/ZZT.PAS:167`, `SRC/GAME.PAS:1380`), and
    // `EditorLoop`'s initial refusal is unconditional (`EDITOR.PAS:621-624`).
    #[test]
    fn world_debug_flag_does_not_enable_the_load_gate_without_the_prompt() {
        let directory = std::env::temp_dir().join(format!(
            "zzt-port-editor-load-{}-world-debug",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let normal_path = directory.join("NORMAL.ZZT");
        let saved_path = directory.join("SAVED.ZZT");

        let mut normal = world_create();
        normal.info.flags[0] = PascalString::new("DEBUG");
        fs::write(
            &normal_path,
            crate::world::serialize_world(&normal).unwrap(),
        )
        .unwrap();
        let mut saved = world_create();
        saved.info.is_save = true;
        fs::write(&saved_path, crate::world::serialize_world(&saved).unwrap()).unwrap();

        let mut editor = Editor::open(&normal_path).unwrap();
        assert!(editor.flag_set("DEBUG"));
        assert!(!editor.debug_enabled);
        assert!(matches!(
            editor.load(&saved_path),
            Err(EditorError::SavedGame)
        ));

        let saved = Editor::open(&saved_path).unwrap();
        assert!(!saved.debug_enabled);
        assert!(saved.notice.is_some(), "Editor::open refuses saved games");

        let _ = fs::remove_dir_all(&directory);
    }

    // Reference: `SavedBoardFileName := 'TEMP'` (`SRC/ZZT.PAS:169`) and the
    // globals survive loads/new worlds (`SRC/GAMEVARS.PAS:159`).
    #[test]
    fn saved_board_file_name_defaults_to_temp_and_survives_new_world() {
        let mut editor = Editor::new_world();
        assert_eq!(editor.saved_board_file_name, "TEMP");
        assert!(!editor.debug_enabled);
        editor.saved_board_file_name = "ARENA".to_string();
        editor.debug_command("+DEBUG");
        editor.new_world_state();
        assert_eq!(editor.saved_board_file_name, "ARENA");
        assert!(editor.debug_enabled);
    }

    impl Editor {
        fn set_tile_for_test(&mut self, x: i16, y: i16, tile: Tile) {
            self.set_tile(x, y, tile);
        }
    }

    // Reference: SRC/GAME.PAS:1354-1409 GameDebugPrompt.
    #[test]
    fn debug_prompt_applies_flags_and_cheats() {
        let mut editor = editor_with_board();

        editor.debug_command("+DEBUG");
        assert!(editor.flag_set("DEBUG"));
        assert!(editor.debug_enabled);

        editor.debug_command("HEALTH");
        assert_eq!(editor.world.info.health, 150);

        // A `+`/`-` prefix also sets/clears a flag while applying the cheat
        // (`GAME.PAS:1369-1378`, `1382-1393`).
        editor.debug_command("+HEALTH");
        assert_eq!(editor.world.info.health, 200);
        assert!(editor.flag_set("HEALTH"));
        editor.debug_command("BOGUS");

        // `World.Info.Health` is a 16-bit `integer`, so HEALTH wraps
        // (DIV-222); the editor path matches the engine.
        editor.world.info.health = 32760;
        editor.debug_command("HEALTH");
        assert_eq!(editor.world.info.health, -32726);

        editor.debug_command("AMMO");
        editor.debug_command("KEYS");
        editor.debug_command("TORCHES");
        editor.debug_command("GEMS");
        assert_eq!(editor.world.info.ammo, 5);
        assert_eq!(editor.world.info.keys, [true; 7]);
        assert_eq!(editor.world.info.torches, 3);
        assert_eq!(editor.world.info.gems, 5);

        editor.world.info.board_time_sec = 10;
        editor.debug_command("TIME");
        assert_eq!(editor.world.info.board_time_sec, -20);

        // `TORCHES`, `TIME`, and `GEMS` also wrap in 16-bit signed arithmetic
        // (`SRC/GAME.PAS:1388-1393`, DIV-222).
        editor.world.info.torches = 32766;
        editor.debug_command("TORCHES");
        assert_eq!(editor.world.info.torches, -32767);
        editor.world.info.board_time_sec = -32760;
        editor.debug_command("TIME");
        assert_eq!(editor.world.info.board_time_sec, 32746);
        editor.world.info.gems = 32765;
        editor.debug_command("GEMS");
        assert_eq!(editor.world.info.gems, -32766);

        editor.debug_command("DARK");
        assert!(editor.board().info.is_dark);
        editor.debug_command("+DARK");
        assert!(editor.board().info.is_dark);
        assert!(editor.flag_set("DARK"));
        editor.debug_command("-DARK");
        assert!(!editor.board().info.is_dark);
        assert!(!editor.flag_set("DARK"));

        editor.debug_command("-DEBUG");
        assert!(!editor.flag_set("DEBUG"));
        assert!(!editor.debug_enabled);

        // An empty prompt still refreshes `DebugEnabled` (`GAME.PAS:1380`).
        editor.set_flag("DEBUG");
        editor.debug_command("");
        assert!(editor.debug_enabled);
    }

    // Reference: `WorldSetFlag`/`WorldClearFlag` run for a leading `+`/`-`
    // even when `Copy(input, 2, ...)` yields an empty name
    // (`SRC/GAME.PAS:1368-1378`). With every flag slot full, `+` overwrites the
    // last slot with the empty name (`SRC/OOP.PAS:314-324`).
    #[test]
    fn debug_prompt_applies_prefix_only_flag_changes() {
        let mut editor = editor_with_board();
        editor.world.info.flags = std::array::from_fn(|_| PascalString::new("F"));

        editor.debug_command("+");
        let last = editor.world.info.flags.len() - 1;
        assert_eq!(editor.world.info.flags[last].as_bytes(), b"");
        assert!(!editor.debug_enabled);

        // The same stale-prefix rule applies to an erased/cancelled prompt
        // (`SRC/GAME.PAS:1360`, `1369-1377`, `600-608`).
        editor.world.info.flags = std::array::from_fn(|_| PascalString::new("F"));
        editor.debug_command(&crate::tui::game_flow::effective_debug_input("", b'+'));
        assert_eq!(editor.world.info.flags[last].as_bytes(), b"");
        // No typing: the empty buffer has no stale `+`, so slot 10 survives.
        editor.world.info.flags[last].assign("F");
        editor.debug_command(&crate::tui::game_flow::effective_debug_input("", 0));
        assert_eq!(editor.world.info.flags[last].as_bytes(), b"F");
    }

    // Reference: SRC/GAME.PAS:1397-1403 clears the four tiles around stat 0.
    #[test]
    fn debug_zap_clears_neighbors_and_removes_their_stats() {
        let mut editor = editor_with_board();
        editor.set_tile_for_test(
            30,
            11,
            Tile {
                element: E_NORMAL,
                color: 0x0E,
            },
        );
        editor.set_tile_for_test(
            29,
            12,
            Tile {
                element: E_NORMAL,
                color: 0x0E,
            },
        );
        let template = template();
        add_stat(editor.board_mut(), 30, 11, 36, 0x0F, 3, &template).unwrap();
        add_stat(editor.board_mut(), 29, 12, 36, 0x0F, 3, &template).unwrap();
        assert_eq!(editor.board().stats.len(), 3);

        editor.debug_command("ZAP");

        assert_eq!(editor.board().tiles[10][29].element, E_EMPTY);
        assert_eq!(editor.board().tiles[11][28].element, E_EMPTY);
        assert_eq!(editor.board().stats.len(), 1);
        assert!(get_stat_id_at(editor.board(), 30, 11).is_none());
        assert!(get_stat_id_at(editor.board(), 29, 12).is_none());
        // The player tile and stat are untouched.
        assert_eq!(editor.board().tiles[11][29].element, E_PLAYER);
        assert_eq!(editor.board().stats[0].x, 30);
        assert_eq!(editor.board().stats[0].y, 12);
    }

    // The port's direct `--edit` path starts on board 0 (DIV-201); the live
    // editor entry keeps the live `CurrentBoard` (`SRC/EDITOR.PAS:636-639`).
    #[test]
    fn editor_entry_starts_on_the_title_board_in_dos() {
        let directory = std::env::temp_dir().join(format!(
            "zzt-port-editor-entry-{}-board",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("TWO.ZZT");

        let mut world = world_create();
        world.boards.push(board_create());
        world.boards[1].name = PascalString::new("Second");
        world.info.current_board = 1;
        fs::write(&path, crate::world::serialize_world(&world).unwrap()).unwrap();

        let editor = Editor::open(&path).unwrap();
        assert_eq!(editor.board_index, 0, "DOS starts on the title board");
        let _ = fs::remove_dir_all(&directory);
    }

    // Reference: `EditorLoop` appends a board when `World.BoardCount = 0`
    // (`SRC/EDITOR.PAS:641-643`, `EditorAppendBoard` at `51-69`), so a blank
    // world gets the "Room's Title:" prompt and starts on the new board.
    #[test]
    fn editor_entry_appends_a_board_to_a_blank_world_in_dos() {
        let directory = std::env::temp_dir().join(format!(
            "zzt-port-editor-entry-{}-append",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("SAVED.ZZT");

        let mut world = world_create();
        world.info.is_save = true;
        fs::write(&path, crate::world::serialize_world(&world).unwrap()).unwrap();

        let editor = Editor::open(&path).unwrap();
        assert_eq!(editor.world.boards.len(), 2, "DOS appends board 1");
        assert_eq!(editor.board_index, 1, "DOS starts on the appended board");
        let _ = fs::remove_dir_all(&directory);
    }

    fn star() -> Tile {
        Tile {
            element: E_STAR,
            color: 0x0F,
        }
    }

    // The deterministic editor draw sites run
    // `ElementStarDraw` and bump the stored color, wrapping `$0F` -> `$09`
    // (`SRC/ELEMENTS.PAS:669-675`). Counts follow the reference draw calls:
    // entry/refresh = `BoardDrawBorder` + `TransitionDrawToBoard`, which draws
    // the border again plus every cell (`SRC/EDITOR.PAS:172-185`,
    // `SRC/GAME.PAS:401-425`); `B` refreshes after `BoardChange`
    // (`SRC/EDITOR.PAS:787-796`); closing Board Info runs only
    // `TransitionDrawToBoard` (`918-921`); `PrepareModifyTile` draws the target
    // twice and each neighbor once (`SRC/GAME.PAS:1002`, `SRC/EDITOR.PAS:214`);
    // `EditorPlaceTile`/text/`SetAndCopy` add one more tile-and-neighbors draw
    // (`243`, `667`, `197`); `AddStat` draws its target once
    // (`SRC/GAME.PAS:922-923`). The idle cursor redraw is excluded (DIV-175).
    #[test]
    fn editor_draw_sites_bump_star_colors_like_the_reference() {
        // Entry and refresh: interior +1, edge +3, corner +5.
        let mut base = editor_with_board();
        base.set_tile(5, 5, star());
        base.set_tile(1, 5, star());
        base.set_tile(1, 1, star());
        let mut editor = Editor::from_world(base.world, None);
        assert_eq!(editor.tile(5, 5).unwrap().color, 0x09);
        assert_eq!(editor.tile(1, 5).unwrap().color, 0x0B);
        assert_eq!(editor.tile(1, 1).unwrap().color, 0x0D);

        editor.draw_refresh();
        assert_eq!(editor.tile(5, 5).unwrap().color, 0x0A);
        assert_eq!(editor.tile(1, 5).unwrap().color, 0x0E);
        assert_eq!(editor.tile(1, 1).unwrap().color, 0x0B);

        // `B` switches boards and refreshes the new board.
        let mut editor = editor_with_board();
        editor.append_board("Second").unwrap();
        editor.set_tile(5, 5, star());
        editor.select_board(0).unwrap();
        editor.select_board(1).unwrap();
        assert_eq!(editor.tile(5, 5).unwrap().color, 0x09);

        // Closing Board Info draws the transition once.
        let mut editor = editor_with_board();
        editor.set_tile(5, 5, star());
        let mut headless = crate::editor::ui::HeadlessEditor::new(editor);
        headless.handle_key(ratatui::crossterm::event::KeyEvent::from(
            ratatui::crossterm::event::KeyCode::Char('I'),
        ));
        assert!(headless.has_modal());
        headless.handle_key(ratatui::crossterm::event::KeyEvent::from(
            ratatui::crossterm::event::KeyCode::Esc,
        ));
        assert!(!headless.has_modal());
        assert_eq!(headless.editor().tile(5, 5).unwrap().color, 0x09);

        // Placing a tile bumps a neighboring star twice: once in
        // `PrepareModifyTile`, once in the post-place draw.
        let mut editor = editor_with_board();
        editor.set_tile(5, 6, star());
        editor.pattern = 2;
        editor.color = 0x0E;
        editor.place_tile(5, 5);
        assert_eq!(editor.tile(5, 6).unwrap().color, 0x0A);

        // Text entry does the same (`SRC/EDITOR.PAS:667`).
        let mut editor = editor_with_board();
        editor.set_tile(5, 6, star());
        editor.cursor_x = 5;
        editor.cursor_y = 5;
        editor.color = 0x0E;
        editor.enter_text_char('A');
        assert_eq!(editor.tile(5, 6).unwrap().color, 0x0A);

        // The F1-F3 `SetAndCopy` site prepares, then draws the copied tile.
        let mut editor = editor_with_board();
        editor.set_tile(5, 6, star());
        assert!(editor.prepare_modify_tile(5, 5));
        editor.set_and_copy_tile(5, 5, E_NORMAL, 0x0E);
        assert_eq!(editor.tile(5, 6).unwrap().color, 0x0A);

        // The F1-F3 `AddStat` site bumps a neighboring star once through
        // `PrepareModifyStatAtCursor`; `AddStat` itself draws only its target.
        let mut editor = editor_with_board();
        editor.set_tile(5, 6, star());
        assert!(editor.prepare_modify_stat_at(5, 5));
        let template = template();
        add_stat(editor.board_mut(), 5, 5, 36, 0x0F, 3, &template).unwrap();
        assert_eq!(editor.tile(5, 6).unwrap().color, 0x09);
    }

    // Reference `DIV-192`: editing, clearing, or importing over a board
    // that had a preserved corrupt `raw_boards[i]` sidecar must invalidate the
    // sidecar so saving writes the edited/imported board instead of silently
    // restoring the stale corrupt bytes.
    #[test]
    fn corrupt_board_sidecar_is_cleared_on_edit_clear_and_import_r14_m6() {
        let dir = std::env::temp_dir().join(format!(
            "zzt-port-editor-corrupt-sidecar-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        let corrupt = vec![0xFF, 0x00, 0x11];

        // 1. In-memory edit via `board_mut` invalidates `raw_boards[0]`.
        let mut world = world_create();
        world.raw_boards = vec![Some(corrupt.clone())];
        world.board_errors = vec![Some(crate::world::WorldError::TooShort {
            expected: 10,
            actual: 3,
        })];
        let mut editor = Editor::from_world(world, None);
        // Opening without edits preserves the corrupt sidecar.
        assert!(editor.world.raw_board(0).is_some());
        editor.set_board_name("Fixed");
        assert!(editor.world.raw_board(0).is_none());
        let saved_path = dir.join("edited.zzt");
        editor.save(&saved_path).expect("save edited world");
        let reparsed =
            crate::world::parse_world(&fs::read(&saved_path).unwrap()).expect("reparse edited");
        assert!(reparsed.board_error(0).is_none());
        assert_eq!(reparsed.boards[0].name.as_bytes(), b"Fixed");

        // 2. `clear_board` invalidates `raw_boards[0]`.
        let mut world2 = world_create();
        world2.raw_boards = vec![Some(corrupt.clone())];
        world2.board_errors = vec![Some(crate::world::WorldError::TooShort {
            expected: 10,
            actual: 3,
        })];
        let mut editor2 = Editor::from_world(world2, None);
        editor2.clear_board();
        assert!(editor2.world.raw_board(0).is_none());
        let cleared_path = dir.join("cleared.zzt");
        editor2.save(&cleared_path).expect("save cleared world");
        let reparsed2 =
            crate::world::parse_world(&fs::read(&cleared_path).unwrap()).expect("reparse cleared");
        assert!(reparsed2.board_error(0).is_none());

        // 3. `import_board` invalidates `raw_boards[0]`.
        let mut donor = Editor::new_world();
        donor.working_directory = Some(dir.clone());
        donor.set_board_name("Imported");
        donor.export_board("DONOR").expect("export .brd");

        let mut world3 = world_create();
        world3.raw_boards = vec![Some(corrupt)];
        world3.board_errors = vec![Some(crate::world::WorldError::TooShort {
            expected: 10,
            actual: 3,
        })];
        let mut editor3 = Editor::from_world(world3, None);
        editor3.working_directory = Some(dir.clone());
        editor3.import_board("DONOR").expect("import .brd");
        assert!(editor3.world.raw_board(0).is_none());
        let imported_path = dir.join("imported.zzt");
        editor3.save(&imported_path).expect("save imported world");
        let reparsed3 = crate::world::parse_world(&fs::read(&imported_path).unwrap())
            .expect("reparse imported");
        assert!(reparsed3.board_error(0).is_none());
        assert_eq!(reparsed3.boards[0].name.as_bytes(), b"Imported");

        let _ = fs::remove_dir_all(&dir);
    }
}
