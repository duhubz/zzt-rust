//! Title/monitor menu state machine.
//!
//! The reference shows the monitor screen before play (`GameTitleLoop`,
//! `SRC/GAME.PAS:1610-1686`), lists world and saved-game files with
//! `GameWorldLoad` (`GAME.PAS:829-871`), and offers speed, About, high scores,
//! the editor, and quit. This module keeps those rules terminal-free so they
//! can be tested without a terminal.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::gamepad::{ControllerInfo, ControllerSelection};
use crate::prefs::DisplayPrefs;

use super::config::{ConfigAction, GameConfigScreen};
use super::game_flow::{DebugPromptOutcome, debug_prompt_key};
use super::high_scores::{HighScoreList, high_score_path, load_high_scores};
use super::input::{
    is_control_or_alt_char, is_text_window_accept, is_text_window_print_key,
    is_text_window_shift_move,
};
use super::render::{RenderOptions, VideoMode};
use super::text_window::TextWindowAnimator;

/// The reference `TickSpeed` default (`SRC/ZZT.PAS:166`).
pub const DEFAULT_SPEED: u8 = 4;
/// `SidebarPromptSlider` stores `TickSpeed` as a byte in `0..=8`
/// (`GAME.PAS:458-499`).
pub const MIN_SPEED: u8 = 0;
pub const MAX_SPEED: u8 = 8;
/// Content rows shown by a picker window. The reference text window has 15
/// content rows (`SRC/TXTWIND.PAS:206`).
pub const PICKER_ROWS: usize = crate::tui::text_window::CONTENT_ROWS;
/// `TextWindowSelect` pages by `TextWindowHeight - 4` = 14
/// (`SRC/TXTWIND.PAS:339`, `425`).
pub const PICKER_PAGE: usize = 14;
/// Rows shown by the About window.
pub const ABOUT_ROWS: usize = crate::tui::text_window::CONTENT_ROWS;
/// `TextWindowSelect` pages by `TextWindowHeight - 4` = 14
/// (`SRC/TXTWIND.PAS:339`, `425`).
const TEXT_WINDOW_PAGE: usize = 14;

/// The monitor screen or one of its modal screens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuMode {
    Monitor,
    WorldPicker,
    SavedGamePicker,
    About,
    HighScores,
    Speed,
    Configure,
    QuitPrompt,
    /// The title `|` debug prompt (`SRC/GAME.PAS:1670-1671`).
    DebugPrompt,
    /// A blocking `DisplayIOError` modal (`SRC/GAME.PAS:652-680`).
    IoError,
}

/// An action requested by the menu. The terminal loop owns world loading and
/// terminal handoff, because both replace engine/TUI state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuAction {
    None,
    /// Start play from the engine's current world (`P` on a `.ZZT`).
    PlayCurrent,
    /// Load a `.ZZT` world and start play (`P` on a `.SAV`).

    /// Load a `.SAV` saved game and start play (`R`).
    Restore(PathBuf),
    /// Load a `.ZZT` world and stay in the menu (`W`).
    LoadWorld(PathBuf),
    /// Open the world editor (`E`).
    OpenEditor(Option<PathBuf>),
    /// Apply a title `|` debug command through `Engine::debug_command`.
    Debug(String),
    /// Quit the application (`Q` + `Y`).
    Quit,
}

/// A file listed by the world or saved-game picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuEntry {
    pub path: PathBuf,
    pub label: String,
}

/// The title/monitor menu.
pub struct TitleMenu {
    mode: MenuMode,
    world_path: Option<PathBuf>,
    world_name: String,
    return_board: i16,
    speed: u8,
    editor_enabled: bool,
    notice: Option<String>,
    /// `WorldLoad`'s two-line newer-version notice
    /// (`SRC/GAME.PAS:723-727`); mutually exclusive with `notice`.
    newer_version: bool,
    entries: Vec<MenuEntry>,
    selection: usize,
    scroll: usize,
    /// The 0-based `LinePos` of the About file viewer
    /// (`TextWindowSelect`, `SRC/TXTWIND.PAS:273-368`).
    about_selected: usize,
    /// The 0-based `LinePos` of the high-score viewer (`HighScoresDisplay`
    /// starts at `LinePos = 1`, `SRC/EDITOR.PAS:988-1001`).
    high_score_selected: usize,
    /// The 0-based `LinePos` of `MenuMode::IoError` (`DisplayIOError`,
    /// `SRC/GAME.PAS:658-679`).
    io_error_selected: usize,
    high_scores: HighScoreList,
    high_score_path: Option<PathBuf>,
    /// The session video mode selected by the `Game Configuration` screen
    /// (ADR 0030); defaults to color.
    video_mode: VideoMode,
    /// Accepted graphical display preferences (fullscreen + CRT scanlines,
    /// ADR 0069).
    display_prefs: DisplayPrefs,
    /// Accepted session game-controller selection (ADR 0072).
    controller_selection: ControllerSelection,
    /// Set when the user accepts graphical preferences on the configuration
    /// screen so the TUI loop can persist them to disk.
    display_prefs_save_pending: bool,
    config_screen: GameConfigScreen,
    registered: bool,
    /// About lines loaded when the window opens, like `TextWindowDisplayFile`
    /// reading the resource once (`GAME.PAS:1411-1414`, `TXTWIND.PAS:619-632`).
    about_cache: Option<Vec<String>>,
    /// `LoadedFilename` for the About viewer; `!-file` links replace it and
    /// `Alt-P` derives the print target from it (`TXTWIND.PAS:232-263`,
    /// `542`).
    about_filename: String,
    /// Whether the last selection move landed on a `!` line. `TextWindowSelect`
    /// replaces the title with the link hint only after a move
    /// (`SRC/TXTWIND.PAS:350-358`), not on the initial line.
    about_hint_shown: bool,
    /// The title `|` debug prompt buffer (`GameDebugPrompt`,
    /// `SRC/GAME.PAS:1364`, `1670-1671`).
    debug_input: String,
    debug_first_key: bool,
    /// Stale `input[1]` byte after the length is erased (`SRC/GAME.PAS:1360`).
    debug_stale: u8,
    /// Shared text-window open/close animation (`TEXT_WINDOW_ANIM_SPEED`,
    /// `SRC/TXTWIND.PAS:82`, `108-145`).
    pub(crate) text_animator: RefCell<TextWindowAnimator>,
}

impl TitleMenu {
    pub fn new(
        world_path: Option<&Path>,
        world_name: impl Into<String>,
        return_board: i16,
    ) -> Self {
        let world_name = world_name.into();
        let high_score_path = world_path.map(|path| high_score_path(path, world_name.as_str()));
        let high_scores = load_high_scores(world_path, world_name.as_str(), Path::new("."));
        Self {
            mode: MenuMode::Monitor,
            world_path: world_path.map(Path::to_path_buf),
            world_name,
            return_board,
            speed: DEFAULT_SPEED,
            editor_enabled: true,
            notice: None,
            newer_version: false,
            entries: Vec::new(),
            selection: 0,
            scroll: 0,
            about_selected: 0,
            high_score_selected: 0,
            io_error_selected: 0,
            high_scores,
            high_score_path,
            video_mode: VideoMode::Color,
            display_prefs: DisplayPrefs::default(),
            controller_selection: ControllerSelection::Auto,
            display_prefs_save_pending: false,
            config_screen: GameConfigScreen::default(),
            registered: false,
            about_cache: None,
            about_filename: String::new(),
            about_hint_shown: false,
            debug_input: String::new(),
            debug_first_key: false,
            debug_stale: 0,
            text_animator: RefCell::new(TextWindowAnimator::new()),
        }
    }

    pub fn mode(&self) -> MenuMode {
        self.mode
    }

    pub fn world_name(&self) -> &str {
        &self.world_name
    }

    pub fn world_path(&self) -> Option<&Path> {
        self.world_path.as_deref()
    }

    pub fn return_board(&self) -> i16 {
        self.return_board
    }

    pub fn speed(&self) -> u8 {
        self.speed
    }

    /// Restores the process-global `TickSpeed` (`SRC/ZZT.PAS:166`) after a
    /// TUI/editor handoff (ADR 0064).
    pub fn set_speed(&mut self, speed: u8) {
        self.speed = speed.min(8);
    }

    /// The title debug prompt buffer (`GameDebugPrompt`, `SRC/GAME.PAS:1364`).
    pub fn debug_input(&self) -> &str {
        &self.debug_input
    }

    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    /// The session video mode (ADR 0030). The editor keeps color rendering.
    pub fn video_mode(&self) -> VideoMode {
        self.video_mode
    }

    pub fn set_video_mode(&mut self, video_mode: VideoMode) {
        self.video_mode = video_mode;
    }

    /// Whether `zzt.cfg` supplied a registration name; it selects the reference
    /// `Version  3.2` banner (`SRC/ZZT.PAS:95-98`).
    pub fn set_registered(&mut self, registered: bool) {
        self.registered = registered;
    }

    /// The video mode used by the screen: the pending selection while the
    /// configuration screen is open, otherwise the accepted session mode.
    pub fn display_video_mode(&self) -> VideoMode {
        if self.mode == MenuMode::Configure {
            self.config_screen.video()
        } else {
            self.video_mode
        }
    }

    /// Opens the About file viewer (`GameAboutScreen`, `GAME.PAS:1411-1414`).
    /// `TextWindowDisplayFile` loads the resource once when it opens and only
    /// opens the window when `LineCount > 0` (`TXTWIND.PAS:619-632`); an absent
    /// resource leaves the monitor unchanged (DIV-063).
    pub(crate) fn open_about(&mut self) {
        let Some(lines) = self.load_about_resource() else {
            return;
        };
        self.about_cache = Some(lines);
        self.about_filename = "ABOUT.HLP".to_string();
        self.about_hint_shown = false;
        self.mode = MenuMode::About;
        self.scroll = 0;
        self.about_selected = 0;
    }

    /// Opens the startup `JustStarted` About only when `ABOUT.HLP` has lines,
    /// matching `TextWindowDisplayFile`'s `LineCount > 0` guard
    /// (`SRC/TXTWIND.PAS:626`). Returns whether it opened; an absent resource
    /// leaves the monitor screen unchanged.
    pub(crate) fn open_startup_about(&mut self) -> bool {
        let Some(lines) = self.load_about_resource() else {
            return false;
        };
        self.about_cache = Some(lines);
        self.about_filename = "ABOUT.HLP".to_string();
        self.about_hint_shown = false;
        self.mode = MenuMode::About;
        self.scroll = 0;
        self.about_selected = 0;
        true
    }

    /// Opens the `Game Configuration` screen with the current session mode.
    pub fn open_configure(&mut self) {
        self.config_screen
            .set_controller_selection(self.controller_selection);
        self.config_screen.open(self.registered, self.video_mode);
        self.mode = MenuMode::Configure;
        self.scroll = 0;
        self.notice = None;
    }

    /// Opens the `Game Configuration` screen in graphical window mode,
    /// exposing fullscreen and CRT scanline controls (ADR 0069).
    pub fn open_configure_graphical(&mut self, display: DisplayPrefs) {
        self.display_prefs = display;
        self.config_screen
            .set_controller_selection(self.controller_selection);
        self.config_screen
            .open_graphical(self.registered, self.video_mode, display);
        self.mode = MenuMode::Configure;
        self.scroll = 0;
        self.notice = None;
    }

    /// Accepted game-controller selection (ADR 0072).
    pub fn controller_selection(&self) -> ControllerSelection {
        self.controller_selection
    }

    /// Sets the accepted game-controller selection.
    pub fn set_controller_selection(&mut self, selection: ControllerSelection) {
        self.controller_selection = selection;
        self.config_screen.set_controller_selection(selection);
    }

    /// Refreshes the connected controller list displayed by `Game Configuration`.
    pub fn sync_controllers(&mut self, controllers: Vec<ControllerInfo>) {
        self.config_screen.set_controllers(controllers);
    }

    /// Accepted graphical display preferences.
    pub fn display_prefs(&self) -> DisplayPrefs {
        self.display_prefs
    }

    /// Sets the accepted graphical display preferences.
    pub fn set_display_prefs(&mut self, prefs: DisplayPrefs) {
        self.display_prefs = prefs;
    }

    /// The display preferences currently shown by the window: pending
    /// selections while the configuration screen is open, otherwise accepted
    /// preferences.
    pub fn active_display_prefs(&self) -> DisplayPrefs {
        if self.mode == MenuMode::Configure && self.config_screen.is_graphical() {
            self.config_screen.display_prefs()
        } else {
            self.display_prefs
        }
    }

    /// Synchronizes fullscreen state when the global `Alt+Enter` shortcut
    /// fires.
    pub fn sync_fullscreen(&mut self, fullscreen: bool) {
        self.display_prefs.fullscreen = fullscreen;
        if self.mode == MenuMode::Configure {
            self.config_screen.sync_fullscreen(fullscreen);
        }
    }

    /// Takes a pending preferences save emitted when the user accepts the
    /// graphical configuration screen.
    pub(crate) fn take_display_prefs_save(&mut self) -> Option<DisplayPrefs> {
        if self.display_prefs_save_pending {
            self.display_prefs_save_pending = false;
            Some(self.display_prefs)
        } else {
            None
        }
    }

    pub fn config_lines(&self) -> Vec<ratatui::text::Line<'static>> {
        self.config_screen
            .lines(RenderOptions::detected(self.config_screen.video()))
    }

    pub fn entries(&self) -> &[MenuEntry] {
        &self.entries
    }

    pub fn selection(&self) -> usize {
        self.selection
    }

    pub fn scroll(&self) -> usize {
        self.scroll
    }

    /// The 0-based About `LinePos` for the file-viewer window.
    pub fn about_selected(&self) -> usize {
        self.about_selected
    }

    /// The 0-based high-score `LinePos` for the file-viewer window
    /// (`HighScoresDisplay(1)` starts at 1, `SRC/EDITOR.PAS:988-1001`).
    pub fn high_score_selected(&self) -> usize {
        self.high_score_selected
    }

    /// The reference `TickTimeDuration` for the selected speed:
    /// `TickSpeed * 2` hundredths (`GAME.PAS:1511`). The slider's `0..=8` maps
    /// to `0..=16` hundredths; speed `0` is the uncapped loop. `timing`'s
    /// `TickTimeCounter` quantizes this to PIT ticks.
    pub fn cycle_hundredths(&self) -> i16 {
        i16::from(self.speed) * 2
    }

    /// `E` is shown whenever `zzt.cfg` enables the editor (`EditorEnabled`,
    /// `SRC/ZZT.PAS:62-76`). A saved game or `SECRET` world is handled by
    /// `EditorLoop`'s live `IsSave`/`SECRET` gate, which silently opens a blank
    /// world (`SRC/EDITOR.PAS:621-624`); the menu does not refuse it.
    pub fn can_edit(&self) -> bool {
        self.editor_enabled
    }

    /// Applies the `EditorEnabled` flag read from `zzt.cfg`
    /// (`SRC/ZZT.PAS:73-76`).
    pub fn set_editor_enabled(&mut self, enabled: bool) {
        self.editor_enabled = enabled;
    }

    /// Updates the menu after a world or saved game is loaded.
    pub fn set_world(
        &mut self,
        world_path: Option<&Path>,
        world_name: impl Into<String>,
        return_board: i16,
    ) {
        self.world_path = world_path.map(Path::to_path_buf);
        self.world_name = world_name.into();
        self.high_score_path = self
            .world_path
            .as_deref()
            .map(|path| high_score_path(path, self.world_name.as_str()));
        self.reload_high_scores();
        self.return_board = return_board;
        self.mode = MenuMode::Monitor;
        self.notice = None;
        self.newer_version = false;
        self.about_cache = None;
        self.about_filename.clear();
        self.about_hint_shown = false;
        self.entries.clear();
        self.selection = 0;
        self.scroll = 0;
        self.about_selected = 0;
        self.high_score_selected = 0;
    }

    /// Returns to the monitor screen after play ends or a modal closes.
    pub fn return_to_monitor(&mut self) {
        self.mode = MenuMode::Monitor;
        self.notice = None;
        self.newer_version = false;
        self.scroll = 0;
        self.about_selected = 0;
        self.high_score_selected = 0;
        self.about_cache = None;
        self.about_filename.clear();
        self.about_hint_shown = false;
    }

    pub fn note_error(&mut self, message: impl Into<String>) {
        self.notice = Some(display_text(&message.into()));
        self.newer_version = false;
    }

    /// `WorldLoad` writes `You need a newer` / ` version of ZZT!` for a header
    /// word below -1 (`SRC/GAME.PAS:723-727`).
    pub fn show_newer_version(&mut self) {
        self.notice = None;
        self.newer_version = true;
        self.mode = MenuMode::Monitor;
    }

    pub fn newer_version(&self) -> bool {
        self.newer_version
    }

    /// Opens the blocking `DisplayIOError` modal (`SRC/GAME.PAS:652-680`).
    pub fn show_io_error(&mut self) {
        self.notice = None;
        self.newer_version = false;
        self.io_error_selected = 0;
        self.mode = MenuMode::IoError;
    }

    pub(crate) fn io_error_selected(&self) -> usize {
        self.io_error_selected
    }

    pub fn reload_high_scores(&mut self) {
        self.high_scores = load_high_scores(
            self.world_path.as_deref(),
            self.world_name.as_str(),
            Path::new("."),
        );
    }

    pub fn high_score_lines(&self) -> Vec<String> {
        self.high_scores.display_lines()
    }

    /// The formatted About lines used by the legacy scroll-only callers.
    pub fn about_lines(&self) -> Vec<String> {
        self.about_window_lines()
            .into_iter()
            .map(|line| crate::textfile::format_help_line(&line))
            .collect()
    }

    /// The raw `ABOUT.HLP` lines, before `TextWindowDrawLine` applies its
    /// `$`/`!`/`:` formatting. The file-viewer window needs these so headings
    /// stay centered and colored (`SRC/TXTWIND.PAS:161-187`). An absent
    /// resource yields an empty list; `open_about` refuses to open the window.
    pub fn about_window_lines(&self) -> Vec<String> {
        if let Some(cached) = &self.about_cache {
            return cached.clone();
        }
        self.load_about_resource().unwrap_or_default()
    }

    /// The About window title. `TextWindowSelect` replaces it with the
    /// `«Press ENTER for more info»` hint after the selection moves onto a `!`
    /// line (`SRC/TXTWIND.PAS:350-358`); moving off restores `TextWindowDraw`'s
    /// title.
    pub fn about_window_title(&self) -> &str {
        if self.about_hint_shown
            && self
                .about_window_lines()
                .get(self.about_selected)
                .is_some_and(|line| line.starts_with('!'))
        {
            "\u{00AB}Press ENTER for more info\u{00BB}"
        } else {
            "About ZZT..."
        }
    }

    /// Loads `ABOUT.HLP` when present, or `None` when the resource is absent or
    /// empty. `TextWindowOpenFile` tries `ZZT.DAT` first and then a plain file
    /// (`TXTWIND.PAS:518-598`); the cache holds raw, truncated lines and
    /// formatting is applied at draw time.
    fn load_about_resource(&self) -> Option<Vec<String>> {
        let lines = crate::zztdat::load_resource(self.world_path.as_deref(), "ABOUT.HLP", true)?;
        let lines: Vec<String> = crate::zztdat::decode_lines(lines)
            .into_iter()
            .map(|line| {
                // `TTextWindowLine = string[50]` (`TXTWIND.PAS:35`); truncate
                // before formatting so markers count toward the limit like the
                // reference read buffer.
                display_text(&crate::textfile::truncate_line(&line))
            })
            .collect();
        (!lines.is_empty()).then_some(lines)
    }

    /// The complete picker list. The last entry is always `Exit`
    /// (`GAME.PAS:855`). The reference text window draws the selection with
    /// `»`/`«` arrows (`TXTWIND.PAS:652-654`).
    pub fn picker_all_lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self
            .entries
            .iter()
            .map(|entry| entry.label.clone())
            .collect();
        lines.push("Exit".to_string());
        lines
    }

    pub fn picker_title(&self) -> &'static str {
        match self.mode {
            MenuMode::SavedGamePicker => "Saved Games",
            _ => "ZZT Worlds",
        }
    }

    pub fn about_display_lines(&self) -> Vec<String> {
        let lines = self.about_lines();
        if lines.len() <= ABOUT_ROWS {
            return lines;
        }
        let top = self
            .about_selected
            .saturating_sub(ABOUT_ROWS / 2)
            .min(lines.len() - ABOUT_ROWS);
        lines[top..top + ABOUT_ROWS].to_vec()
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> MenuAction {
        // `InputUpdate` maps only the key byte (`SRC/INPUT.PAS:217-234`), so
        // Ctrl/Alt+letter is not the title command. `TextWindowSelect` handles
        // `Alt-P` in the About and high-score file viewers (`TXTWIND.PAS:340-341`).
        let alt_print = is_text_window_print_key(key)
            && matches!(self.mode, MenuMode::About | MenuMode::HighScores);
        if is_control_or_alt_char(key) && !alt_print {
            return MenuAction::None;
        }
        match self.mode {
            MenuMode::Monitor => self.handle_monitor(key),
            MenuMode::WorldPicker | MenuMode::SavedGamePicker => self.handle_picker(key),
            MenuMode::About => self.handle_about(key),
            MenuMode::HighScores => self.handle_high_scores(key),
            MenuMode::Speed => self.handle_speed(key),
            MenuMode::Configure => self.handle_configure(key),
            MenuMode::QuitPrompt => self.handle_quit_prompt(key),
            MenuMode::DebugPrompt => self.handle_debug_prompt(key),
            MenuMode::IoError => {
                if crate::tui::io_error::handle_key(&mut self.io_error_selected, key) {
                    self.mode = MenuMode::Monitor;
                }
                MenuAction::None
            }
        }
    }

    fn handle_monitor(&mut self, key: KeyEvent) -> MenuAction {
        self.newer_version = false;
        match key.code {
            KeyCode::Char('w') | KeyCode::Char('W') => {
                self.open_picker(MenuMode::WorldPicker);
                MenuAction::None
            }
            KeyCode::Char('p') | KeyCode::Char('P') => self.play(),
            KeyCode::Char('r') | KeyCode::Char('R') => {
                self.open_picker(MenuMode::SavedGamePicker);
                MenuAction::None
            }
            KeyCode::Char('s') | KeyCode::Char('S') => {
                self.mode = MenuMode::Speed;
                self.scroll = 0;
                MenuAction::None
            }
            KeyCode::Char('a') | KeyCode::Char('A') => {
                self.open_about();
                MenuAction::None
            }
            KeyCode::Char('h') | KeyCode::Char('H') => {
                self.reload_high_scores();
                // `HighScoresDisplay` only opens the window when
                // `state.LineCount > 2` (`SRC/EDITOR.PAS:988-1001`).
                if self.high_score_lines().len() > 2 {
                    self.high_score_selected = 0;
                    self.mode = MenuMode::HighScores;
                    self.scroll = 0;
                }
                MenuAction::None
            }
            KeyCode::Char('e') | KeyCode::Char('E') => self.edit(),
            KeyCode::Char('|') => {
                // `GameTitleLoop` calls `GameDebugPrompt` (`GAME.PAS:1670-1671`).
                self.open_debug_prompt();
                MenuAction::None
            }
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('Q') => {
                self.mode = MenuMode::QuitPrompt;
                self.scroll = 0;
                MenuAction::None
            }
            _ => MenuAction::None,
        }
    }

    /// `P` starts play (`GAME.PAS:1635-1646`). The caller applies the live
    /// `IsSave`/`DebugEnabled` reload gate and resolves `<World.Info.Name>.ZZT`
    /// from the current path; a blank `WorldCreate` world also plays live.
    fn play(&mut self) -> MenuAction {
        MenuAction::PlayCurrent
    }

    /// `E` opens `EditorLoop` (`GAME.PAS:1650-1654`); the command is hidden when
    /// `zzt.cfg` disables the editor (`GAME.PAS:1478-1481`). Saved games are not
    /// refused here: `EditorLoop` sees the live `IsSave`/`SECRET` flag and
    /// silently opens a blank world (`SRC/EDITOR.PAS:621-624`).
    fn edit(&mut self) -> MenuAction {
        if !self.editor_enabled {
            self.note_error("The editor is disabled");
            return MenuAction::None;
        }
        MenuAction::OpenEditor(self.world_path.clone())
    }

    fn open_picker(&mut self, mode: MenuMode) {
        self.entries = match mode {
            MenuMode::SavedGamePicker => {
                saved_game_entries(self.world_path.as_deref(), Path::new("."))
            }
            _ => list_files(&self.directory(), "zzt"),
        };
        self.selection = 0;
        self.scroll = 0;
        self.notice = None;
        self.mode = mode;
    }

    fn directory(&self) -> PathBuf {
        self.world_path
            .as_deref()
            .and_then(Path::parent)
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf()
    }

    /// `TextWindowSelect` navigation (`SRC/TXTWIND.PAS`); the final `Exit`
    /// entry is selection index `entries.len()`.
    fn handle_picker(&mut self, key: KeyEvent) -> MenuAction {
        let line_count = self.entries.len() + 1;
        match key.code {
            KeyCode::Esc => {
                self.return_to_monitor();
                return MenuAction::None;
            }
            // `TextWindowSelect` accepts on Enter or Shift (`TXTWIND.PAS:291`,
            // `362`); a picker accepts the selected entry unless Esc rejected it
            // (`GAME.PAS:861-868`).
            _ if is_text_window_accept(key) => return self.accept_picker(),
            // `TextWindowSelect` applies `InputDeltaY` first, then exits on
            // `InputShiftPressed` (`SRC/TXTWIND.PAS:288-290`, `362`), so
            // Shift+Up/Down moves and accepts the new row.
            KeyCode::Up | KeyCode::Char('8') => {
                self.selection = self.selection.saturating_sub(1);
                if is_text_window_shift_move(key) {
                    return self.accept_picker();
                }
            }
            KeyCode::Down | KeyCode::Char('2') => {
                self.selection = (self.selection + 1).min(line_count - 1);
                if is_text_window_shift_move(key) {
                    return self.accept_picker();
                }
            }
            KeyCode::PageUp => self.selection = self.selection.saturating_sub(PICKER_PAGE),
            KeyCode::PageDown => {
                self.selection = (self.selection + PICKER_PAGE).min(line_count - 1);
            }
            KeyCode::Home => self.selection = 0,
            KeyCode::End => self.selection = line_count - 1,
            _ => {}
        }
        self.ensure_selection_visible();
        MenuAction::None
    }

    /// `TextWindowSelect` accept path for a picker: Enter, Shift+Left/Right, or
    /// Shift+Up/Down after the selection moved (`SRC/TXTWIND.PAS:288-291`,
    /// `362`). The final `Exit` entry returns to the monitor with no action.
    fn accept_picker(&mut self) -> MenuAction {
        let action = if self.selection < self.entries.len() {
            let path = self.entries[self.selection].path.clone();
            match self.mode {
                MenuMode::SavedGamePicker => MenuAction::Restore(path),
                _ => MenuAction::LoadWorld(path),
            }
        } else {
            MenuAction::None
        };
        self.return_to_monitor();
        self.ensure_selection_visible();
        action
    }

    fn ensure_selection_visible(&mut self) {
        let line_count = self.entries.len() + 1;
        let max_scroll = line_count.saturating_sub(PICKER_ROWS);
        if self.selection < self.scroll {
            self.scroll = self.selection;
        } else if self.selection >= self.scroll + PICKER_ROWS {
            self.scroll = self.selection + 1 - PICKER_ROWS;
        }
        self.scroll = self.scroll.min(max_scroll);
    }

    /// Opens the title `|` debug prompt with the same eleven-column buffer as
    /// `GameDebugPrompt` (`SRC/GAME.PAS:1364`, `1670-1671`).
    fn open_debug_prompt(&mut self) {
        self.debug_input.clear();
        self.debug_first_key = true;
        self.debug_stale = 0;
        self.mode = MenuMode::DebugPrompt;
        self.scroll = 0;
        self.notice = None;
    }

    /// `PromptString` rules shared with the in-game `?` prompt. Esc returns an
    /// empty command so the engine still refreshes `DebugEnabled`
    /// (`SRC/GAME.PAS:1380`).
    fn handle_debug_prompt(&mut self, key: KeyEvent) -> MenuAction {
        match debug_prompt_key(
            &mut self.debug_input,
            &mut self.debug_first_key,
            &mut self.debug_stale,
            key,
        ) {
            DebugPromptOutcome::Accept(input) => {
                self.mode = MenuMode::Monitor;
                MenuAction::Debug(crate::tui::game_flow::effective_debug_input(
                    &input,
                    self.debug_stale,
                ))
            }
            DebugPromptOutcome::Cancel => {
                self.mode = MenuMode::Monitor;
                MenuAction::Debug(crate::tui::game_flow::effective_debug_input(
                    "",
                    self.debug_stale,
                ))
            }
            DebugPromptOutcome::Pending => MenuAction::None,
        }
    }

    /// `SidebarPromptSlider` (`SRC/GAME.PAS:458-499`): `1`-`9` set the value,
    /// Left/Right move by one, and the loop exits on Enter, Esc, or
    /// `InputShiftPressed` (`494`). `InputShiftPressed` is set only when a
    /// movement delta exists (`SRC/INPUT.PAS:239-242`), so Shift+Left/Right (or
    /// keypad `4`/`6`) moves and exits, Shift+Up/Down (or keypad `8`/`2`) exits
    /// without changing the value, and Shift+letter does nothing.
    fn handle_speed(&mut self, key: KeyEvent) -> MenuAction {
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        match key.code {
            KeyCode::Char(character @ '1'..='9') => {
                self.speed = character as u8 - b'1';
            }
            KeyCode::Left => self.speed = self.speed.saturating_sub(1),
            KeyCode::Right => self.speed = (self.speed + 1).min(MAX_SPEED),
            KeyCode::Enter | KeyCode::Esc => {
                self.mode = MenuMode::Monitor;
                self.scroll = 0;
                return MenuAction::None;
            }
            _ => {}
        }
        // A Shifted movement key sets `InputShiftPressed` and exits after the
        // value change (`SRC/GAME.PAS:483-496`). A Shifted letter does not.
        if shift && super::input::movement_for_key(key.code).is_some() {
            self.mode = MenuMode::Monitor;
            self.scroll = 0;
        }
        MenuAction::None
    }

    /// `VideoConfigure` selection (`SRC/VIDEO.PAS:316-338`); Enter accepts and
    /// Esc restores the mode from before the screen opened.
    fn handle_configure(&mut self, key: KeyEvent) -> MenuAction {
        match self.config_screen.handle_key(key) {
            ConfigAction::Accept => {
                self.video_mode = self.config_screen.video();
                self.controller_selection = self.config_screen.controller_selection();
                if self.config_screen.is_graphical() {
                    self.display_prefs = self.config_screen.display_prefs();
                    self.display_prefs_save_pending = true;
                }
                self.mode = MenuMode::Monitor;
                self.scroll = 0;
            }
            ConfigAction::Cancel => {
                self.controller_selection = self.config_screen.controller_selection();
                if self.config_screen.is_graphical() {
                    self.display_prefs = self.config_screen.display_prefs();
                }
                self.mode = MenuMode::Monitor;
                self.scroll = 0;
            }
            ConfigAction::None => {}
        }
        MenuAction::None
    }

    /// `TextWindowDisplayFile` uses `TextWindowSelect(state, false, true)`
    /// (`SRC/TXTWIND.PAS:619-632`): Up/Down move one line, PageUp/PageDown move
    /// by `TextWindowHeight - 4` = 14, Esc rejects, Enter or Shift accepts, and
    /// Alt-P prints the loaded file. On a selected `!` line, accept opens a
    /// linked file or jumps to a `:label`; a plain line closes the window
    /// (`TXTWIND.PAS:291-334`, `340-341`, `362`). The port keeps Home/End as
    /// conveniences (DIV-050).
    fn handle_about(&mut self, key: KeyEvent) -> MenuAction {
        let last = self.about_window_lines().len().saturating_sub(1);
        match key.code {
            KeyCode::Esc => self.close_about(),
            _ if is_text_window_accept(key) => {
                if !self.activate_about_line() {
                    self.close_about();
                }
            }
            _ if is_text_window_print_key(key) => {
                let _ = self.print_about();
            }
            // `InputUpdate` maps keypad `8`/`2` to the same vertical delta as the
            // arrow keys (`SRC/INPUT.PAS:218-233`). `TextWindowSelect` applies
            // the delta and then exits on `InputShiftPressed`, so Shift+Up/Down
            // moves and closes (`SRC/TXTWIND.PAS:288-290`, `362`).
            KeyCode::Up | KeyCode::Char('8') => {
                self.move_about_selection(self.about_selected.saturating_sub(1));
                if is_text_window_shift_move(key) {
                    self.close_about();
                }
            }
            KeyCode::Down | KeyCode::Char('2') => {
                self.move_about_selection((self.about_selected + 1).min(last));
                if is_text_window_shift_move(key) {
                    self.close_about();
                }
            }
            KeyCode::PageUp => {
                self.move_about_selection(self.about_selected.saturating_sub(TEXT_WINDOW_PAGE));
            }
            KeyCode::PageDown => {
                self.move_about_selection((self.about_selected + TEXT_WINDOW_PAGE).min(last));
            }
            KeyCode::Home => self.move_about_selection(0),
            KeyCode::End => self.move_about_selection(last),
            _ => {}
        }
        MenuAction::None
    }

    /// Applies a selection move. `TextWindowSelect` redraws the title and the
    /// link hint only when `newLinePos <> LinePos` (`SRC/TXTWIND.PAS:350-358`),
    /// so a clamped Up/Down at the first/last row must not reveal the hint.
    fn move_about_selection(&mut self, selection: usize) {
        if selection == self.about_selected {
            return;
        }
        self.about_selected = selection;
        self.update_about_hint();
    }

    /// `TextWindowSelect` redraws the window title after a selection change and
    /// then draws the link hint when the new line starts with `!`
    /// (`SRC/TXTWIND.PAS:350-358`). The initial line never shows the hint.
    fn update_about_hint(&mut self) {
        self.about_hint_shown = self
            .about_window_lines()
            .get(self.about_selected)
            .is_some_and(|line| line.starts_with('!'));
    }

    fn close_about(&mut self) {
        self.mode = MenuMode::Monitor;
        self.scroll = 0;
        self.about_selected = 0;
        self.about_cache = None;
        self.about_filename.clear();
        self.about_hint_shown = false;
    }

    /// Writes the loaded About text to `<stem>.TXT` beside the world, like the
    /// help viewer's `Alt-P` (`TextWindowPrint`, `SRC/TXTWIND.PAS:232-263`,
    /// `340-341`). The reference writes to the DOS `Lst` device; the port
    /// writes a UTF-8 file (DIV-050).
    fn print_about(&self) -> Result<PathBuf, String> {
        let lines = self.about_window_lines();
        if lines.is_empty() {
            return Err("No About text to print".to_string());
        }
        let stem = self
            .about_filename
            .rsplit_once('.')
            .map(|(stem, _)| stem)
            .filter(|stem| !stem.is_empty())
            .unwrap_or(&self.about_filename);
        let stem = if stem.is_empty() { "ABOUT" } else { stem };
        let directory = crate::fsutil::asset_directory(self.world_path.as_deref());
        let path = directory.join(format!("{stem}.TXT"));
        if crate::tui::game_flow::print_target_is_source(&path, &self.about_filename) {
            return Err(format!("Refusing to overwrite {}", path.display()));
        }
        let text = crate::tui::game_flow::format_print_text(&lines);
        crate::fsutil::write_atomic(&path, text.as_bytes()).map_err(|error| error.to_string())?;
        Ok(path)
    }

    /// Follows the selected `!` line in the About file viewer. Returns whether
    /// the window stays open: a linked file or a matching `:label` keeps it
    /// open; a plain line or a missing file closes it
    /// (`TXTWIND.PAS:293-334`).
    fn activate_about_line(&mut self) -> bool {
        let lines = self.about_window_lines();
        let Some(line) = lines.get(self.about_selected) else {
            return false;
        };
        let Some(pointer) = line.strip_prefix('!') else {
            return false;
        };
        let pointer = pointer.split(';').next().unwrap_or("");
        if let Some(file) = pointer.strip_prefix('-') {
            let Some((raw_lines, loaded_name)) =
                crate::zztdat::load_linked_help_file(self.world_path.as_deref(), file)
            else {
                // `TextWindowSelect` exits when the opened file has no lines
                // (`TXTWIND.PAS:304-305`).
                return false;
            };
            let lines: Vec<String> = raw_lines
                .into_iter()
                .map(|line| display_text(&line))
                .collect();
            if lines.is_empty() {
                return false;
            }
            // `TextWindowOpenFile` resets `LinePos` to the first line and
            // updates `LoadedFilename` (`TXTWIND.PAS:542`, `93-100`). A file
            // link replaces the viewer contents in place; it does not run
            // `TextWindowDrawClose`/`DrawOpen` (`SRC/TXTWIND.PAS:300-312`).
            self.about_cache = Some(lines);
            self.about_filename = loaded_name;
            self.about_selected = 0;
            self.about_hint_shown = false;
            self.text_animator.borrow_mut().replace_in_place();
            return true;
        }
        if let Some(index) = crate::engine::find_label_line(&lines, pointer) {
            // A successful `:label` match moves `LinePos` and redraws the title
            // and hint (`TXTWIND.PAS:325-358`); a match on the current line does
            // not redraw.
            self.move_about_selection(index);
            // A successful `:label` match clears `InputKeyPressed`, so the
            // selection loop continues (`TXTWIND.PAS:325-328`).
            true
        } else {
            // A missing label leaves Enter set, so the loop exits and the
            // viewer closes (`TXTWIND.PAS:318-334`, `362`).
            false
        }
    }

    /// `HighScoresDisplay` uses `TextWindowSelect` (`SRC/EDITOR.PAS:988-1001`,
    /// `SRC/TXTWIND.PAS:273-368`), which moves `LinePos` with Up/Down (or
    /// keypad `8`/`2`) and pages by `TextWindowHeight - 4` = 14
    /// (`SRC/TXTWIND.PAS:336-348`). The port keeps Home/End as conveniences and
    /// closes on Esc, Enter, or Shift+Left/Right; `Q` is not a close key
    /// (DIV-047).
    fn handle_high_scores(&mut self, key: KeyEvent) -> MenuAction {
        let last = self.high_score_lines().len().saturating_sub(1);
        match key.code {
            KeyCode::Esc => {
                self.mode = MenuMode::Monitor;
                self.scroll = 0;
                self.high_score_selected = 0;
            }
            _ if is_text_window_accept(key) => {
                self.mode = MenuMode::Monitor;
                self.scroll = 0;
                self.high_score_selected = 0;
            }
            _ if is_text_window_print_key(key) => {
                let _ = self.print_high_scores();
            }
            KeyCode::Up | KeyCode::Char('8') => {
                self.high_score_selected = self.high_score_selected.saturating_sub(1);
                if is_text_window_shift_move(key) {
                    self.mode = MenuMode::Monitor;
                    self.scroll = 0;
                    self.high_score_selected = 0;
                }
            }
            KeyCode::Down | KeyCode::Char('2') => {
                self.high_score_selected = (self.high_score_selected + 1).min(last);
                if is_text_window_shift_move(key) {
                    self.mode = MenuMode::Monitor;
                    self.scroll = 0;
                    self.high_score_selected = 0;
                }
            }
            KeyCode::PageUp => {
                self.high_score_selected =
                    self.high_score_selected.saturating_sub(TEXT_WINDOW_PAGE);
            }
            KeyCode::PageDown => {
                self.high_score_selected = (self.high_score_selected + TEXT_WINDOW_PAGE).min(last);
            }
            KeyCode::Home => self.high_score_selected = 0,
            KeyCode::End => self.high_score_selected = last,
            _ => {}
        }
        MenuAction::None
    }

    /// `SidebarPromptYesNo` (`GAME.PAS:611-629`): only `Y`, `N`, and Esc are
    /// accepted.
    fn handle_quit_prompt(&mut self, key: KeyEvent) -> MenuAction {
        match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') => MenuAction::Quit,
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                self.mode = MenuMode::Monitor;
                self.scroll = 0;
                MenuAction::None
            }
            _ => MenuAction::None,
        }
    }

    /// Writes the high-score table to `<world name>.TXT` beside the world for
    /// `Alt-P` (`TextWindowPrint`, `SRC/TXTWIND.PAS:232-263`, `340-341`). The
    /// reference writes to the DOS `Lst` device and the table has no
    /// `LoadedFilename`, so the port derives the stem from the world name
    /// (DIV-050).
    fn print_high_scores(&self) -> Result<PathBuf, String> {
        let lines = self.high_score_lines();
        let stem = self
            .world_path
            .as_deref()
            .map(|path| high_score_path(path, self.world_name.as_str()))
            .and_then(|path| {
                path.file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
            })
            .filter(|stem| !stem.is_empty())
            .unwrap_or_else(|| "ZZT".to_string());
        let directory = crate::fsutil::asset_directory(self.world_path.as_deref());
        let path = directory.join(format!("{stem}.TXT"));
        let text = crate::tui::game_flow::format_print_text(&lines);
        crate::fsutil::write_atomic(&path, text.as_bytes()).map_err(|error| error.to_string())?;
        Ok(path)
    }
}

/// `GameWorldLoad` lists `*<extension>` in the world directory and appends
/// `Exit` (`GAME.PAS:844-855`). Entries are sorted for deterministic tests; DOS
/// `FindFirst` uses directory order.
pub(crate) fn list_files(directory: &Path, extension: &str) -> Vec<MenuEntry> {
    let mut entries = Vec::new();
    let Ok(read_dir) = fs::read_dir(directory) else {
        return entries;
    };
    for entry in read_dir.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_extension) = path.extension().and_then(|value| value.to_str()) else {
            continue;
        };
        if !file_extension.eq_ignore_ascii_case(extension) {
            continue;
        }
        let stem = path
            .file_stem()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_uppercase();
        let label = display_text(&world_description(&stem).unwrap_or(stem));
        entries.push(MenuEntry { path, label });
    }
    entries.sort_by(|left, right| {
        left.label
            .to_ascii_lowercase()
            .cmp(&right.label.to_ascii_lowercase())
            .then_with(|| left.path.cmp(&right.path))
    });
    entries
}

/// Lists `*.SAV` saved games beside the world first, then in the working
/// directory. Reference `GameWorldLoad('.SAV')` scans `*.SAV` in the DOS
/// current directory (`SRC/GAME.PAS:844-855`, `1659-1665`); the port keeps the
/// beside-world listing first and falls back to the working directory when it
/// has no saved games (DIV-049, ADR 0060).
pub(crate) fn saved_game_entries(
    world_path: Option<&Path>,
    working_directory: &Path,
) -> Vec<MenuEntry> {
    for directory in crate::fsutil::asset_directories(world_path, working_directory) {
        let entries = list_files(&directory, "sav");
        if !entries.is_empty() {
            return entries;
        }
    }
    Vec::new()
}

/// The reference world descriptions (`WorldFileDescValues`, `SRC/ZZT.PAS:130-144`).
pub(crate) fn world_description(stem: &str) -> Option<String> {
    let description = match stem {
        "TOWN" => "TOWN       The Town of ZZT",
        "DEMO" => "DEMO       Demo of the ZZT World Editor",
        "CAVES" => "CAVES      The Caves of ZZT",
        "DUNGEONS" => "DUNGEONS   The Dungeons of ZZT",
        "CITY" => "CITY       Underground City of ZZT",
        "BEST" => "BEST       The Best of ZZT",
        "TOUR" => "TOUR       Guided Tour ZZT's Other Worlds",
        _ => return None,
    };
    Some(description.to_string())
}

/// Resolves `<World.Info.Name>.ZZT` beside a saved game, then in the working
/// directory, reusing the `.HI` path sanitization so a world name cannot escape
/// its directory. Reference `P` on a saved game reloads
/// `WorldLoad(World.Info.Name, '.ZZT')` from the DOS current directory
/// (`SRC/GAME.PAS:1636-1637`, `711`); the port keeps the beside-saved-game
/// location first (DIV-049, ADR 0060). The extension match is case-insensitive
/// because `GameWorldLoad` accepts `.ZZT`/`.zzt` (`GAME.PAS:844-855`) and Linux
/// filesystems are case-sensitive.
pub(crate) fn world_zzt_path(
    saved_game_path: &Path,
    world_name: &str,
    working_directory: &Path,
) -> Option<PathBuf> {
    let expected = high_score_path(saved_game_path, world_name);
    let stem = expected
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    for directory in crate::fsutil::asset_directories(Some(saved_game_path), working_directory) {
        if let Some(path) = find_world_in_directory(&directory, stem) {
            return Some(path);
        }
    }
    None
}

fn find_world_in_directory(directory: &Path, stem: &str) -> Option<PathBuf> {
    let mut matches = Vec::new();
    let Ok(read_dir) = fs::read_dir(directory) else {
        return None;
    };
    for entry in read_dir.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(extension) = path.extension().and_then(|value| value.to_str()) else {
            continue;
        };
        if !extension.eq_ignore_ascii_case("zzt") {
            continue;
        }
        let Some(file_stem) = path.file_stem().and_then(|value| value.to_str()) else {
            continue;
        };
        if file_stem.eq_ignore_ascii_case(stem) {
            matches.push(path);
        }
    }
    matches.sort();
    let exact = matches
        .iter()
        .find(|path| {
            path.file_stem()
                .and_then(|value| value.to_str())
                .is_some_and(|value| value == stem)
        })
        .cloned();
    exact.or_else(|| matches.into_iter().next())
}

/// Replaces terminal control characters before a filename or error reaches the
/// sidebar/text window; Unix filenames can contain ESC and other control bytes.
fn display_text(value: &str) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zzt-port-menu-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn menu_with_files(name: &str) -> (TitleMenu, PathBuf) {
        let dir = temp_dir(name);
        fs::write(dir.join("DEMO.ZZT"), b"placeholder").expect("write DEMO");
        fs::write(dir.join("TOWN.ZZT"), b"placeholder").expect("write TOWN");
        fs::write(dir.join("RUN1.SAV"), b"placeholder").expect("write save");
        fs::write(dir.join("NOTES.TXT"), b"placeholder").expect("write notes");
        let world = dir.join("DEMO.ZZT");
        let menu = TitleMenu::new(Some(&world), "DEMO", 0);
        (menu, dir)
    }

    /// Builds a synthetic `ZZT.DAT` with one entry, matching the reference
    /// `TResourceDataHeader` layout (`TXTWIND.PAS:46-50`).
    fn write_zztdat(dir: &Path, name: &str, lines: &[&[u8]]) {
        use crate::zztdat::{HEADER_SIZE, MAX_RESOURCE_DATA_FILES};

        let mut data = vec![0u8; HEADER_SIZE];
        data[0..2].copy_from_slice(&1i16.to_le_bytes());
        data[2] = name.len() as u8;
        data[3..3 + name.len()].copy_from_slice(name.as_bytes());
        let offset_start = 2 + MAX_RESOURCE_DATA_FILES * 51;
        data[offset_start..offset_start + 4].copy_from_slice(&(HEADER_SIZE as u32).to_le_bytes());

        let mut entry = Vec::new();
        for line in lines {
            entry.push(line.len() as u8);
            entry.extend_from_slice(line);
        }
        entry.push(1);
        entry.push(b'@');
        data.extend_from_slice(&entry);
        fs::write(dir.join("ZZT.DAT"), data).expect("write ZZT.DAT");
    }

    // Reference: GameAboutScreen displays `ABOUT.HLP` through
    // `TextWindowDisplayFile` (`GAME.PAS:1411-1414`), which reads a plain file
    // when the container has no entry (`TXTWIND.PAS:518-598`).
    #[test]
    fn about_reads_a_plain_help_file_beside_the_world() {
        let (menu, dir) = menu_with_files("about-plain");
        fs::write(dir.join("ABOUT.HLP"), b"About from a plain file\r\n").expect("write ABOUT");

        assert_eq!(menu.about_lines(), vec!["About from a plain file"]);

        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: `TextWindowOpenFile` checks `ZZT.DAT` before a plain file
    // (`TXTWIND.PAS:544-570`).
    #[test]
    fn about_prefers_zzt_dat_over_a_plain_help_file() {
        let (menu, dir) = menu_with_files("about-dat");
        fs::write(dir.join("ABOUT.HLP"), b"plain\r\n").expect("write ABOUT");
        write_zztdat(&dir, "ABOUT.HLP", &[b"$About ZZT", b"From ZZT.DAT"]);

        assert_eq!(
            menu.about_lines(),
            vec![
                "About ZZT".to_string(),
                "From ZZT.DAT".to_string(),
                String::new()
            ]
        );

        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: `TextWindowDisplayFile` opens the window only when
    // `LineCount > 0` (`SRC/TXTWIND.PAS:619-632`); an absent `ABOUT.HLP` leaves
    // the monitor unchanged (DIV-063).
    #[test]
    fn about_does_not_open_when_the_resource_is_missing() {
        let (mut menu, dir) = menu_with_files("about-missing");
        assert!(menu.about_window_lines().is_empty());
        menu.handle_key(key(KeyCode::Char('a')));
        assert_eq!(menu.mode(), MenuMode::Monitor);
        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: `TextWindowOpenFile` reads a plain file into `TTextWindowLine`
    // (`string[50]`, `TXTWIND.PAS:35`), so a long About line is truncated.
    #[test]
    fn about_lines_truncate_to_fifty_characters() {
        let (menu, dir) = menu_with_files("about-truncate");
        fs::write(dir.join("ABOUT.HLP"), format!("{}\r\n", "A".repeat(60))).expect("write ABOUT");

        assert_eq!(menu.about_lines(), vec!["A".repeat(50)]);

        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: `TextWindowDisplayFile` only draws when `LineCount > 0`
    // (`TXTWIND.PAS:619-632`); an empty or non-regular resource leaves the
    // monitor unchanged (DIV-063).
    #[test]
    fn about_does_not_open_when_the_resource_is_empty_or_non_regular() {
        let (mut menu, dir) = menu_with_files("about-empty");
        fs::write(dir.join("ABOUT.HLP"), b"").expect("write empty ABOUT");
        menu.handle_key(key(KeyCode::Char('a')));
        assert_eq!(menu.mode(), MenuMode::Monitor);

        fs::remove_file(dir.join("ABOUT.HLP")).expect("remove ABOUT");
        fs::create_dir(dir.join("ABOUT.HLP")).expect("create ABOUT directory");
        menu.handle_key(key(KeyCode::Char('a')));
        assert_eq!(menu.mode(), MenuMode::Monitor);

        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: `TextWindowDisplayFile` loads the resource once when the
    // window opens (`TXTWIND.PAS:619-632`); scrolling does not re-read it.
    #[test]
    fn about_window_caches_the_resource_until_it_closes() {
        let (mut menu, dir) = menu_with_files("about-cache");
        fs::write(dir.join("ABOUT.HLP"), b"First\r\n").expect("write ABOUT");
        menu.handle_key(key(KeyCode::Char('a')));
        assert_eq!(menu.about_display_lines(), vec!["First"]);

        fs::write(dir.join("ABOUT.HLP"), b"Second\r\n").expect("rewrite ABOUT");
        assert_eq!(menu.about_display_lines(), vec!["First"]);

        // Closing clears the cache, so a direct read sees the new resource.
        menu.handle_key(key(KeyCode::Esc));
        assert_eq!(menu.about_lines(), vec!["Second"]);

        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: `TTextWindowLine` truncates the raw `string[50]` before
    // `TextWindowDrawLine` strips a `$` heading (`TXTWIND.PAS:35`, `161-187`).
    #[test]
    fn about_truncation_counts_formatting_markers() {
        let (menu, dir) = menu_with_files("about-truncate-heading");
        fs::write(dir.join("ABOUT.HLP"), format!("${}\r\n", "A".repeat(55))).expect("write ABOUT");

        assert_eq!(menu.about_lines(), vec!["A".repeat(49)]);

        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: DAT lines are read into `TTextWindowLine` (`string[50]`,
    // `TXTWIND.PAS:35`); the port clamps an oversized entry line.
    #[test]
    fn about_truncates_long_dat_lines() {
        let (menu, dir) = menu_with_files("about-dat-long");
        let line = vec![b'A'; 60];
        write_zztdat(&dir, "ABOUT.HLP", &[line.as_slice()]);

        assert_eq!(menu.about_lines(), vec!["A".repeat(50), String::new()]);

        let _ = fs::remove_dir_all(&dir);
    }

    // Loading another world clears the cached About text.
    #[test]
    fn about_cache_is_cleared_when_the_world_changes() {
        let (mut menu, dir) = menu_with_files("about-world-change");
        fs::write(dir.join("ABOUT.HLP"), b"First\r\n").expect("write ABOUT");
        menu.handle_key(key(KeyCode::Char('a')));
        assert_eq!(menu.about_display_lines(), vec!["First"]);

        menu.set_world(Some(&dir.join("TOWN.ZZT")), "TOWN", 0);
        assert_eq!(menu.mode(), MenuMode::Monitor);
        fs::write(dir.join("ABOUT.HLP"), b"Second\r\n").expect("rewrite ABOUT");
        assert_eq!(menu.about_lines(), vec!["Second"]);

        let _ = fs::remove_dir_all(&dir);
    }

    // Returning to the monitor also drops the cached About text.
    #[test]
    fn return_to_monitor_clears_the_about_cache() {
        let (mut menu, dir) = menu_with_files("about-return");
        fs::write(dir.join("ABOUT.HLP"), b"First\r\n").expect("write ABOUT");
        menu.handle_key(key(KeyCode::Char('a')));
        assert_eq!(menu.about_display_lines(), vec!["First"]);

        menu.return_to_monitor();
        fs::write(dir.join("ABOUT.HLP"), b"Second\r\n").expect("rewrite ABOUT");
        assert_eq!(menu.about_lines(), vec!["Second"]);

        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: GameTitleLoop's `W` branch loads `GameWorldLoad('.ZZT')`
    // (GAME.PAS:1629-1634, 829-871).
    #[test]
    fn world_picker_lists_zzt_files_with_descriptions_and_exit() {
        let (mut menu, dir) = menu_with_files("worlds");
        assert_eq!(menu.handle_key(key(KeyCode::Char('W'))), MenuAction::None);
        assert_eq!(menu.mode(), MenuMode::WorldPicker);
        let labels: Vec<_> = menu
            .entries()
            .iter()
            .map(|entry| entry.label.as_str())
            .collect();
        assert_eq!(
            labels,
            vec![
                "DEMO       Demo of the ZZT World Editor",
                "TOWN       The Town of ZZT"
            ]
        );
        assert_eq!(menu.picker_all_lines().last().unwrap(), "Exit");
        assert!(!labels.iter().any(|label| label.contains("NOTES")));

        // Navigation clamps at the Exit entry.
        menu.handle_key(key(KeyCode::End));
        assert_eq!(menu.selection(), 2);
        assert_eq!(menu.picker_all_lines().last().unwrap(), "Exit");
        menu.handle_key(key(KeyCode::Home));
        assert_eq!(menu.selection(), 0);
        assert_eq!(
            menu.picker_all_lines()[0],
            "DEMO       Demo of the ZZT World Editor"
        );
        assert_eq!(menu.handle_key(key(KeyCode::Esc)), MenuAction::None);
        assert_eq!(menu.mode(), MenuMode::Monitor);
        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: `R` loads `GameWorldLoad('.SAV')` (GAME.PAS:1659-1665).
    #[test]
    fn saved_game_picker_lists_sav_files_and_returns_a_restore_action() {
        let (mut menu, dir) = menu_with_files("saves");
        menu.handle_key(key(KeyCode::Char('r')));
        assert_eq!(menu.mode(), MenuMode::SavedGamePicker);
        assert_eq!(menu.picker_title(), "Saved Games");
        assert_eq!(menu.entries().len(), 1);
        assert_eq!(menu.entries()[0].path, dir.join("RUN1.SAV"));
        assert_eq!(
            menu.handle_key(key(KeyCode::Enter)),
            MenuAction::Restore(dir.join("RUN1.SAV"))
        );
        assert_eq!(menu.mode(), MenuMode::Monitor);
        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: `GameWorldLoad('.SAV')` scans `*.SAV` in the DOS current
    // directory (`SRC/GAME.PAS:844-855`, `1659-1665`). The port lists beside the
    // world first, then falls back to the working directory (DIV-049, ADR 0060).
    #[test]
    fn saved_game_picker_falls_back_to_the_working_directory() {
        let root = temp_dir("sav-fallback");
        let beside = root.join("worlds");
        let working = root.join("run");
        fs::create_dir_all(&beside).expect("create world dir");
        fs::create_dir_all(&working).expect("create working dir");
        let world = beside.join("DEMO.ZZT");

        fs::write(working.join("RUN1.SAV"), b"placeholder").expect("write working save");
        let entries = saved_game_entries(Some(&world), &working);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, working.join("RUN1.SAV"));

        // A beside-world saved game wins over the working-directory copy.
        fs::write(beside.join("LOCAL.SAV"), b"placeholder").expect("write beside save");
        let entries = saved_game_entries(Some(&world), &working);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, beside.join("LOCAL.SAV"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn selecting_exit_cancels_the_picker() {
        let (mut menu, dir) = menu_with_files("exit");
        menu.handle_key(key(KeyCode::Char('w')));
        menu.handle_key(key(KeyCode::End));
        assert_eq!(menu.selection(), 2);
        assert_eq!(menu.handle_key(key(KeyCode::Enter)), MenuAction::None);
        assert_eq!(menu.mode(), MenuMode::Monitor);
        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: P starts play; a saved game reloads the world `.ZZT` first
    // (GAME.PAS:1635-1646).
    #[test]
    fn play_uses_the_current_world_or_reloads_the_world_for_a_saved_game() {
        let (mut menu, dir) = menu_with_files("play");
        assert_eq!(
            menu.handle_key(key(KeyCode::Char('p'))),
            MenuAction::PlayCurrent
        );
        menu.set_world(Some(&dir.join("RUN1.SAV")), "DEMO", 0);
        assert_eq!(
            menu.handle_key(key(KeyCode::Char('P'))),
            MenuAction::PlayCurrent
        );
        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: `P` on a saved game reloads `WorldLoad(World.Info.Name,
    // '.ZZT')` from the DOS current directory (`SRC/GAME.PAS:1636-1637`, `711`).
    // The port resolves beside the saved game first, then the working directory
    // (DIV-049, ADR 0060).
    #[test]
    fn saved_game_world_resolution_falls_back_to_the_working_directory() {
        let root = temp_dir("sav-world-fallback");
        let beside = root.join("saves");
        let working = root.join("run");
        fs::create_dir_all(&beside).expect("create saves dir");
        fs::create_dir_all(&working).expect("create working dir");
        let saved = beside.join("RUN1.SAV");
        fs::write(&saved, b"placeholder").expect("write save");
        fs::write(working.join("DEMO.ZZT"), b"placeholder").expect("write working world");

        assert_eq!(
            world_zzt_path(&saved, "DEMO", &working),
            Some(working.join("DEMO.ZZT"))
        );

        // A beside-saved-game world wins over the working-directory copy.
        fs::write(beside.join("DEMO.ZZT"), b"placeholder").expect("write beside world");
        assert_eq!(
            world_zzt_path(&saved, "DEMO", &working),
            Some(beside.join("DEMO.ZZT"))
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn play_on_the_blank_world_create_fallback_starts_play() {
        // `None` is the loaded blank `WorldCreate` world, not "no world".
        let mut menu = TitleMenu::new(None, "Untitled", 0);
        assert_eq!(
            menu.handle_key(key(KeyCode::Char('p'))),
            MenuAction::PlayCurrent
        );
        assert_eq!(menu.notice(), None);
    }

    // Reference: SidebarPromptSlider stores TickSpeed 0..=8 and uses `1`..`9`
    // plus left/right (GAME.PAS:458-499); `TickTimeDuration := TickSpeed * 2`
    // hundredths (GAME.PAS:1511).
    #[test]
    fn speed_slider_clamps_and_maps_to_the_tick_duration() {
        let mut menu = TitleMenu::new(None, "Untitled", 0);
        assert_eq!(menu.speed(), DEFAULT_SPEED);
        assert_eq!(menu.cycle_hundredths(), 8);
        menu.handle_key(key(KeyCode::Char('s')));
        assert_eq!(menu.mode(), MenuMode::Speed);
        menu.handle_key(key(KeyCode::Char('9')));
        assert_eq!(menu.speed(), MAX_SPEED);
        assert_eq!(menu.cycle_hundredths(), 16);
        menu.handle_key(key(KeyCode::Right));
        assert_eq!(menu.speed(), MAX_SPEED);
        menu.handle_key(key(KeyCode::Left));
        assert_eq!(menu.speed(), 7);
        menu.handle_key(key(KeyCode::Char('1')));
        assert_eq!(menu.speed(), MIN_SPEED);
        assert_eq!(menu.cycle_hundredths(), 0);
        menu.handle_key(key(KeyCode::Left));
        assert_eq!(menu.speed(), MIN_SPEED);
        menu.handle_key(key(KeyCode::Enter));
        assert_eq!(menu.mode(), MenuMode::Monitor);
    }

    // Reference: the title loop's `'|'` branch calls `GameDebugPrompt`
    // (`GAME.PAS:1670-1671`) with an eleven-column `PromptString`
    // (`GAME.PAS:1364`).
    #[test]
    fn title_bar_opens_the_debug_prompt_and_accepts_a_command() {
        let mut menu = TitleMenu::new(None, "Untitled", 0);
        assert_eq!(menu.handle_key(key(KeyCode::Char('|'))), MenuAction::None);
        assert_eq!(menu.mode(), MenuMode::DebugPrompt);
        for character in "health".chars() {
            menu.handle_key(key(KeyCode::Char(character)));
        }
        assert_eq!(menu.debug_input(), "health");
        menu.handle_key(key(KeyCode::Backspace));
        assert_eq!(menu.debug_input(), "healt");
        menu.handle_key(key(KeyCode::Char('h')));
        assert_eq!(
            menu.handle_key(key(KeyCode::Enter)),
            MenuAction::Debug("health".to_string())
        );
        assert_eq!(menu.mode(), MenuMode::Monitor);
    }

    // Esc clears the buffer but still returns an empty command so the engine
    // refreshes `DebugEnabled` (`GAME.PAS:1380`).
    #[test]
    fn title_debug_prompt_escape_cancels_with_an_empty_command() {
        let mut menu = TitleMenu::new(None, "Untitled", 0);
        menu.handle_key(key(KeyCode::Char('|')));
        menu.handle_key(key(KeyCode::Char('x')));
        assert_eq!(
            menu.handle_key(key(KeyCode::Esc)),
            MenuAction::Debug(String::new())
        );
        assert_eq!(menu.mode(), MenuMode::Monitor);
        assert!(menu.debug_input().is_empty());
    }

    // Reference: `DisplayIOError` runs `TextWindowSelect(textWindow, false, false)`
    // (`SRC/GAME.PAS:652-680`, `SRC/TXTWIND.PAS:273-368`): Up/Down/PageUp/PageDown
    // scroll `LinePos`, and Enter, Esc, or Shift+movement closes it.
    #[test]
    fn display_io_error_modal_closes_on_enter_or_escape() {
        let mut menu = TitleMenu::new(None, "Untitled", 0);
        menu.show_io_error();
        assert_eq!(menu.mode(), MenuMode::IoError);
        assert_eq!(menu.io_error_selected(), 0);
        let view = crate::tui::io_error::view(menu.io_error_selected());
        assert_eq!(view.selected, Some(0));
        assert_eq!(view.start, None);

        menu.handle_key(key(KeyCode::Down));
        assert_eq!(menu.io_error_selected(), 1);
        assert_eq!(menu.mode(), MenuMode::IoError);

        menu.handle_key(key(KeyCode::PageDown));
        assert_eq!(
            menu.io_error_selected(),
            crate::tui::io_error::LINE_COUNT - 1
        );
        assert_eq!(menu.mode(), MenuMode::IoError);

        menu.handle_key(key(KeyCode::Right));
        assert_eq!(menu.mode(), MenuMode::IoError);
        menu.handle_key(key(KeyCode::Enter));
        assert_eq!(menu.mode(), MenuMode::Monitor);

        menu.show_io_error();
        assert_eq!(menu.io_error_selected(), 0);
        menu.handle_key(key(KeyCode::Esc));
        assert_eq!(menu.mode(), MenuMode::Monitor);

        menu.show_io_error();
        menu.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT));
        assert_eq!(menu.mode(), MenuMode::Monitor);

        menu.show_io_error();
        menu.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::SHIFT));
        assert_eq!(menu.mode(), MenuMode::Monitor);
    }

    // Reference: `WorldLoad` writes the two-line newer-version notice for a
    // header word below -1 (`SRC/GAME.PAS:723-727`).
    #[test]
    fn newer_version_notice_uses_the_reference_rows_and_text() {
        let mut menu = TitleMenu::new(None, "Untitled", 0);
        assert_eq!(menu.mode(), MenuMode::Monitor);
        menu.show_newer_version();
        assert_eq!(menu.mode(), MenuMode::Monitor);
        assert!(menu.newer_version());
        assert_eq!(menu.notice(), None);

        let (row, column, lines) =
            crate::tui::render::menu_notice_overlay(&menu, Default::default())
                .expect("newer-version overlay");
        assert_eq!((row, column), (5, 3));
        let text: Vec<String> = lines
            .iter()
            .map(|line| {
                line.spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect();
        assert_eq!(text, ["You need a newer", " version of ZZT!"]);
        assert_eq!(lines[0].width(), 16, "writes only columns 63..78");
        assert_eq!(lines[1].width(), 16, "writes only columns 63..78");

        // Any monitor command clears the transient notice.
        menu.handle_key(key(KeyCode::Char('s')));
        assert!(!menu.newer_version());
    }

    // Reference: SidebarPromptYesNo accepts only Y/N/Esc (GAME.PAS:611-629).
    #[test]
    fn quit_prompt_requires_y_and_cancels_on_n_or_escape() {
        let mut menu = TitleMenu::new(None, "Untitled", 0);
        menu.handle_key(key(KeyCode::Char('q')));
        assert_eq!(menu.mode(), MenuMode::QuitPrompt);
        menu.handle_key(key(KeyCode::Char('x')));
        assert_eq!(menu.mode(), MenuMode::QuitPrompt);
        assert_eq!(menu.handle_key(key(KeyCode::Char('n'))), MenuAction::None);
        assert_eq!(menu.mode(), MenuMode::Monitor);
        menu.handle_key(key(KeyCode::Esc));
        assert_eq!(menu.handle_key(key(KeyCode::Char('y'))), MenuAction::Quit);
    }

    #[test]
    fn about_and_high_scores_open_scroll_and_close() {
        let (mut menu, dir) = menu_with_files("display");
        fs::write(dir.join("ABOUT.HLP"), b"About text\r\n").expect("write ABOUT");
        // Reference: `HighScoresDisplay` only opens the window when
        // `LineCount > 2` (`SRC/EDITOR.PAS:988-1001`), so an empty table keeps
        // the monitor screen.
        menu.handle_key(key(KeyCode::Char('h')));
        assert_eq!(menu.mode(), MenuMode::Monitor);

        let mut list = HighScoreList::default();
        list.insert(100, "ALPHA");
        list.save(&dir.join("DEMO.HI")).expect("write high scores");
        menu.reload_high_scores();

        menu.handle_key(key(KeyCode::Char('a')));
        assert_eq!(menu.mode(), MenuMode::About);
        assert!(!menu.about_display_lines().is_empty());
        menu.handle_key(key(KeyCode::Esc));
        assert_eq!(menu.mode(), MenuMode::Monitor);

        menu.handle_key(key(KeyCode::Char('h')));
        assert_eq!(menu.mode(), MenuMode::HighScores);
        assert!(!menu.high_score_lines().is_empty());
        menu.handle_key(key(KeyCode::End));
        // `Q` is not a reference close key for `HighScoresDisplay` (DIV-047).
        menu.handle_key(key(KeyCode::Char('q')));
        assert_eq!(menu.mode(), MenuMode::HighScores);
        menu.handle_key(key(KeyCode::Enter));
        assert_eq!(menu.mode(), MenuMode::Monitor);
        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: `TextWindowSelect` replaces the file-viewer title with
    // `«Press ENTER for more info»` only after the selection moves onto a `!`
    // line; moving off restores `TextWindowDraw`'s title
    // (`SRC/TXTWIND.PAS:350-358`).
    #[test]
    fn about_title_shows_the_link_hint_only_after_a_move() {
        let (mut menu, dir) = menu_with_files("about-hint");
        fs::write(dir.join("ABOUT.HLP"), b"intro\r\n!TOPIC;More\r\nplain\r\n")
            .expect("write ABOUT");
        menu.handle_key(key(KeyCode::Char('a')));
        assert_eq!(menu.about_window_title(), "About ZZT...");

        menu.handle_key(key(KeyCode::Down));
        assert_eq!(
            menu.about_window_title(),
            "\u{00AB}Press ENTER for more info\u{00BB}"
        );

        menu.handle_key(key(KeyCode::Down));
        assert_eq!(menu.about_window_title(), "About ZZT...");

        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: the hint is not drawn for the initial line even when it is a
    // `!` link; `TextWindowDrawOpen`/`TextWindowDraw` draw the real title and
    // only a selection change draws the hint (`SRC/TXTWIND.PAS:285`, `350-358`).
    #[test]
    fn about_initial_link_row_keeps_the_real_title() {
        let (mut menu, dir) = menu_with_files("about-initial-link");
        fs::write(dir.join("ABOUT.HLP"), b"!TOPIC;More\r\n:TOPIC;Topic\r\n").expect("write ABOUT");
        menu.handle_key(key(KeyCode::Char('a')));
        assert_eq!(menu.about_window_title(), "About ZZT...");
        menu.handle_key(key(KeyCode::Down));
        menu.handle_key(key(KeyCode::Up));
        assert_eq!(
            menu.about_window_title(),
            "\u{00AB}Press ENTER for more info\u{00BB}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: a clamped Up/Down does not change `LinePos`, so
    // `TextWindowSelect` does not redraw the title or show the hint
    // (`SRC/TXTWIND.PAS:350-358`).
    #[test]
    fn about_clamped_move_does_not_show_the_hint() {
        let (mut menu, dir) = menu_with_files("about-hint-clamp");
        fs::write(dir.join("ABOUT.HLP"), b"!TOPIC;More\r\nplain\r\n").expect("write ABOUT");
        menu.handle_key(key(KeyCode::Char('a')));
        assert_eq!(menu.about_window_title(), "About ZZT...");
        menu.handle_key(key(KeyCode::Up));
        assert_eq!(menu.about_window_title(), "About ZZT...");
        menu.handle_key(key(KeyCode::Down));
        assert_eq!(menu.about_window_title(), "About ZZT...");
        menu.handle_key(key(KeyCode::Up));
        assert_eq!(
            menu.about_window_title(),
            "\u{00AB}Press ENTER for more info\u{00BB}"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: `TextWindowSelect` handles `Alt-P` with `TextWindowPrint` in
    // the About file viewer (`SRC/TXTWIND.PAS:232-263`, `340-341`). The port
    // writes `<stem>.TXT` beside the world instead of the DOS printer
    // (DIV-050).
    #[test]
    fn alt_p_prints_the_about_file_beside_the_world() {
        let (mut menu, dir) = menu_with_files("about-print");
        fs::write(dir.join("ABOUT.HLP"), b"$About\r\nplain\r\n").expect("write ABOUT");
        menu.handle_key(key(KeyCode::Char('a')));
        menu.handle_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::ALT));
        assert_eq!(menu.mode(), MenuMode::About);

        let printed = fs::read(dir.join("ABOUT.TXT")).expect("read printout");
        let expected = format!(
            "{}{heading}\r\n          plain\r\n\x0C",
            " ".repeat((80 - "About".len()) / 2),
            heading = "About"
        );
        assert_eq!(printed, expected.into_bytes());
        let _ = fs::remove_dir_all(&dir);
    }

    // Safety (DIV-050): the reference prints to the DOS `Lst` device; the port
    // writes `<stem>.TXT`, so a `!-*FILE.TXT` link must not overwrite the loaded
    // world asset with its own printout.
    #[test]
    fn alt_p_refuses_to_overwrite_the_loaded_file() {
        let (mut menu, dir) = menu_with_files("about-print-guard");
        fs::write(dir.join("NOTES.TXT"), b"keep\r\n").expect("write NOTES");
        fs::write(dir.join("ABOUT.HLP"), b"!-*NOTES.TXT;Notes\r\n").expect("write ABOUT");
        menu.handle_key(key(KeyCode::Char('a')));
        menu.handle_key(key(KeyCode::Enter));
        assert_eq!(menu.about_window_lines(), vec!["keep"]);
        menu.handle_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::ALT));
        assert_eq!(menu.mode(), MenuMode::About);
        assert_eq!(fs::read(dir.join("NOTES.TXT")).unwrap(), b"keep\r\n");
        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: `HighScoresDisplay` also runs `TextWindowSelect`, so `Alt-P`
    // prints the table (`SRC/EDITOR.PAS:988-1001`, `TXTWIND.PAS:340-341`). The
    // table has no `LoadedFilename`, so the port uses `<world name>.TXT`
    // (DIV-050).
    #[test]
    fn alt_p_prints_the_high_score_table() {
        let (mut menu, dir) = menu_with_files("high-score-print");
        let mut list = HighScoreList::default();
        list.insert(100, "ALPHA");
        list.save(&dir.join("DEMO.HI")).expect("write high scores");
        menu.reload_high_scores();
        menu.handle_key(key(KeyCode::Char('h')));
        menu.handle_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::ALT));
        assert_eq!(menu.mode(), MenuMode::HighScores);

        let printed = fs::read(dir.join("DEMO.TXT")).expect("read printout");
        let expected = "          Score  Name\r\n          -----  ----------------------------------\r\n            100  ALPHA\r\n\x0C";
        assert_eq!(printed, expected.as_bytes());
        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: `HighScoresDisplay(1)` opens the table with
    // `TextWindowSelect(state, false, true)` (`SRC/EDITOR.PAS:988-1001`), so
    // `LinePos = 1` centers the `Score  Name` header on grid row 10 (screen row
    // 13), the selected row carries the `$1C` arrows, and the file-viewer hints
    // occupy grid rows 5-6 (screen rows 8-9). `HighScoresInitTextWindow`
    // appends a header, a separator, and named entries (`:972-986`).
    #[test]
    fn high_score_window_uses_the_reference_file_viewer_layout() {
        let (mut menu, dir) = menu_with_files("high-score-layout");
        let mut list = HighScoreList::default();
        list.insert(5000, "ALPHA");
        list.insert(4000, "BRAVO");
        list.save(&dir.join("DEMO.HI")).expect("write high scores");

        menu.handle_key(key(KeyCode::Char('h')));
        assert_eq!(menu.mode(), MenuMode::HighScores);
        assert_eq!(menu.high_score_selected(), 0);
        assert_eq!(
            menu.high_score_lines(),
            vec![
                "Score  Name",
                "-----  ----------------------------------",
                " 5000  ALPHA",
                " 4000  BRAVO",
            ]
        );

        let lines = menu.high_score_lines();
        let view = crate::tui::text_window::View {
            title: "High scores for DEMO",
            lines: &lines,
            selected: Some(menu.high_score_selected()),
            start: None,
            viewing_file: true,
            without_formatting: false,
        };
        let rendered = crate::tui::text_window::render(&view, None);
        // Grid row 5 (screen row 8) holds the first viewer hint; row 6 (screen
        // row 9) holds the second (`SRC/TXTWIND.PAS:191-197`).
        assert_eq!(rendered.cells[5][2].0, ' ');
        assert_eq!(rendered.cells[6][2].0, ' ');
        let first_row: String = rendered.cells[5].iter().map(|cell| cell.0).collect();
        let second_row: String = rendered.cells[6].iter().map(|cell| cell.0).collect();
        assert!(first_row.contains("to view text,"));
        assert!(second_row.contains("to print."));
        // The selected header is centered on grid row 10 (`LinePos = 1`).
        let header_row: String = rendered.cells[10].iter().map(|cell| cell.0).collect();
        assert!(header_row.contains("Score  Name"));
        // `TextWindowStrInnerArrows` puts `#175`/`#174` at the row edges
        // (`SRC/TXTWIND.PAS:652-654`).
        assert_eq!(rendered.cells[10][2].0, crate::tui::cp437::cp437_char(175));
        assert_eq!(rendered.cells[10][46].0, crate::tui::cp437::cp437_char(174));

        // `TextWindowSelect` moves `LinePos` with Up/Down and clamps to the
        // line count (`SRC/TXTWIND.PAS:289-348`).
        menu.handle_key(key(KeyCode::Down));
        assert_eq!(menu.high_score_selected(), 1);
        menu.handle_key(key(KeyCode::End));
        assert_eq!(menu.high_score_selected(), 3);
        menu.handle_key(key(KeyCode::Down));
        assert_eq!(menu.high_score_selected(), 3);
        menu.handle_key(key(KeyCode::Home));
        assert_eq!(menu.high_score_selected(), 0);
        menu.handle_key(key(KeyCode::Esc));
        assert_eq!(menu.mode(), MenuMode::Monitor);
        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: E opens EditorLoop (GAME.PAS:1650-1654); a saved game reaches
    // the editor, whose live IsSave gate opens a blank world (EDITOR.PAS:621-624).
    #[test]
    fn editor_action_is_available_for_worlds_and_saved_games() {
        let (mut menu, dir) = menu_with_files("edit");
        assert_eq!(
            menu.handle_key(key(KeyCode::Char('e'))),
            MenuAction::OpenEditor(Some(dir.join("DEMO.ZZT")))
        );
        menu.set_world(Some(&dir.join("RUN1.SAV")), "DEMO", 0);
        assert!(menu.can_edit());
        assert_eq!(
            menu.handle_key(key(KeyCode::Char('E'))),
            MenuAction::OpenEditor(Some(dir.join("RUN1.SAV")))
        );
        assert_eq!(menu.notice(), None);
        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: `zzt.cfg`'s leading `*` sets `EditorEnabled := false` and hides
    // the Board Editor command (`ZZT.PAS:73-76`, `GAME.PAS:1478-1481`).
    #[test]
    fn config_can_disable_the_editor_command() {
        let (mut menu, dir) = menu_with_files("editor-disabled");
        menu.set_editor_enabled(false);
        assert!(!menu.can_edit());
        assert_eq!(menu.handle_key(key(KeyCode::Char('e'))), MenuAction::None);
        assert_eq!(menu.notice(), Some("The editor is disabled"));
        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: GameWorldLoad accepts `* .ZZT` case-insensitively on DOS; the
    // port must also find a lowercase `.zzt` on case-sensitive filesystems
    // (GAME.PAS:844-855).
    #[test]
    fn saved_game_play_finds_a_case_different_world_file() {
        let dir = temp_dir("case-world");
        fs::write(dir.join("demo.zzt"), b"placeholder").expect("write lowercase world");
        let saved = dir.join("RUN1.SAV");
        fs::write(&saved, b"placeholder").expect("write save");
        assert_eq!(
            world_zzt_path(&saved, "DEMO", Path::new(".")),
            Some(dir.join("demo.zzt"))
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn picker_pages_by_fourteen_rows_and_scrolls_to_the_selection() {
        let dir = temp_dir("paging");
        for index in 0..20 {
            fs::write(dir.join(format!("W{index:02}.ZZT")), b"placeholder").expect("write world");
        }
        let mut menu = TitleMenu::new(Some(&dir.join("W00.ZZT")), "W00", 0);
        menu.handle_key(key(KeyCode::Char('w')));
        assert_eq!(menu.entries().len(), 20);
        assert_eq!(menu.picker_all_lines().len(), 21);
        menu.handle_key(key(KeyCode::PageDown));
        assert_eq!(menu.selection(), PICKER_PAGE);
        menu.handle_key(key(KeyCode::PageUp));
        assert_eq!(menu.selection(), 0);
        menu.handle_key(key(KeyCode::End));
        assert_eq!(menu.selection(), 20);
        assert_eq!(menu.scroll(), 6);
        assert_eq!(menu.picker_all_lines()[5], "W05");
        assert_eq!(menu.picker_all_lines().last().unwrap(), "Exit");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn notices_sanitize_terminal_control_characters() {
        let mut menu = TitleMenu::new(None, "Untitled", 0);
        menu.note_error("bad\u{1b}path");
        assert_eq!(menu.notice(), Some("bad?path"));
        assert_eq!(display_text("a\u{1b}b"), "a?b");
    }

    // Reference: `TextWindowSelect` exits on Esc, Enter, or Shift
    // (`TXTWIND.PAS:291`, `362`); a plain line closes the file viewer.
    #[test]
    fn about_closes_on_escape_enter_or_shift() {
        let (mut menu, dir) = menu_with_files("about-close");
        fs::write(dir.join("ABOUT.HLP"), b"plain\r\nsecond\r\n").expect("write ABOUT");
        menu.handle_key(key(KeyCode::Char('a')));
        menu.handle_key(key(KeyCode::Char('x')));
        assert_eq!(menu.mode(), MenuMode::About);
        menu.handle_key(key(KeyCode::Esc));
        assert_eq!(menu.mode(), MenuMode::Monitor);
        menu.handle_key(key(KeyCode::Char('a')));
        menu.handle_key(key(KeyCode::Enter));
        assert_eq!(menu.mode(), MenuMode::Monitor);
        menu.handle_key(key(KeyCode::Char('a')));
        // `InputShiftPressed` is set by a horizontal movement key
        // (`INPUT.PAS:239-242`), so Shift+Left accepts (`TXTWIND.PAS:291`).
        menu.handle_key(KeyEvent::new(KeyCode::Left, KeyModifiers::SHIFT));
        assert_eq!(menu.mode(), MenuMode::Monitor);
        // Shift+Down applies the vertical delta first, then exits on
        // `InputShiftPressed` (`TXTWIND.PAS:288-290`, `362`).
        menu.handle_key(key(KeyCode::Char('a')));
        menu.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::SHIFT));
        assert_eq!(menu.mode(), MenuMode::Monitor);
        // Shift+letter does not set `InputShiftPressed`, so it is a no-op.
        menu.handle_key(key(KeyCode::Char('a')));
        menu.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::SHIFT));
        assert_eq!(menu.mode(), MenuMode::About);
        menu.handle_key(key(KeyCode::Esc));
        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: `TextWindowDisplayFile` loads the resource when the viewer
    // opens (`TXTWIND.PAS:619-632`); the startup `JustStarted` path uses the
    // same state as the `A` command (`GAME.PAS:1488-1489`, `1647-1649`).
    #[test]
    fn open_about_loads_the_resource_and_enters_the_viewer() {
        let (mut menu, dir) = menu_with_files("open-about");
        fs::write(dir.join("ABOUT.HLP"), b"Startup text\r\n").expect("write ABOUT");
        menu.open_about();
        assert_eq!(menu.mode(), MenuMode::About);
        assert_eq!(menu.about_window_lines(), vec!["Startup text"]);
        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: `TextWindowDisplayFile` only opens the viewer when the loaded
    // file has lines (`TXTWIND.PAS:626`), so an absent `ABOUT.HLP` skips the
    // startup screen instead of showing the port's `A`-command fallback
    // (DIV-063).
    #[test]
    fn startup_about_skips_when_the_resource_is_absent() {
        let (mut menu, dir) = menu_with_files("startup-about-missing");
        assert!(!menu.open_startup_about());
        assert_eq!(menu.mode(), MenuMode::Monitor);
        assert_eq!(menu.notice(), None);
        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: `TextWindowDisplayFile` opens the viewer only when the loaded
    // file has lines (`TXTWIND.PAS:626`).
    #[test]
    fn startup_about_opens_when_the_resource_has_lines() {
        let (mut menu, dir) = menu_with_files("startup-about-present");
        fs::write(dir.join("ABOUT.HLP"), b"Startup text\r\n").expect("write ABOUT");
        assert!(menu.open_startup_about());
        assert_eq!(menu.mode(), MenuMode::About);
        assert_eq!(menu.about_window_lines(), vec!["Startup text"]);
        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: `TextWindowSelect` with `hyperlinkAsSelect = false` prepends
    // `:` to a non-file pointer and jumps to the first matching label instead
    // of closing the viewer (`TXTWIND.PAS:313-334`).
    #[test]
    fn about_link_jumps_to_a_label_and_keeps_the_window_open() {
        let (mut menu, dir) = menu_with_files("about-label");
        fs::write(
            dir.join("ABOUT.HLP"),
            b"intro\r\n!TOPIC;More\r\n:TOPIC;Topic text\r\nend\r\n",
        )
        .expect("write ABOUT");
        menu.handle_key(key(KeyCode::Char('a')));
        menu.handle_key(key(KeyCode::Down));
        assert_eq!(menu.about_selected(), 1);
        menu.handle_key(key(KeyCode::Enter));
        assert_eq!(menu.mode(), MenuMode::About);
        assert_eq!(menu.about_selected(), 2);
        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: a missing `:label` leaves Enter set, so `TextWindowSelect`
    // exits and the file viewer closes (`TXTWIND.PAS:318-334`, `362`).
    #[test]
    fn about_missing_link_label_closes_the_viewer() {
        let (mut menu, dir) = menu_with_files("about-label-missing");
        fs::write(dir.join("ABOUT.HLP"), b"!NOPE;Missing\r\n").expect("write ABOUT");
        menu.handle_key(key(KeyCode::Char('a')));
        menu.handle_key(key(KeyCode::Enter));
        assert_eq!(menu.mode(), MenuMode::Monitor);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Reference: a `!-file` line calls `TextWindowOpenFile`, which appends
    // `.HLP` when the name has no dot and keeps the viewer open
    // (`TXTWIND.PAS:293-312`, `530-540`).
    #[test]
    fn about_file_link_opens_a_linked_help_file() {
        let (mut menu, dir) = menu_with_files("about-file-link");
        fs::write(dir.join("ABOUT.HLP"), b"!-EXTRA;More\r\n").expect("write ABOUT");
        fs::write(dir.join("EXTRA.HLP"), b"Linked text\r\n").expect("write EXTRA");
        menu.handle_key(key(KeyCode::Char('a')));
        assert_eq!(menu.about_window_lines(), vec!["!-EXTRA;More"]);
        menu.handle_key(key(KeyCode::Enter));
        assert_eq!(menu.mode(), MenuMode::About);
        assert_eq!(menu.about_window_lines(), vec!["Linked text"]);
        let _ = fs::remove_dir_all(&dir);
    }

    // Security: a world-supplied `!-file` link must stay inside the asset
    // directory, like the help-file path (`GameFlow::activate_help_line`; ADR
    // 0021). The outside target exists, so only the plain-name guard can close
    // the viewer.
    #[test]
    fn about_file_link_rejects_a_path() {
        let (mut menu, dir) = menu_with_files("about-file-path");
        let secret_name = format!("zzt-port-about-secret-{}", std::process::id());
        let secret_path = dir.parent().expect("temp parent").join(&secret_name);
        fs::write(&secret_path, b"SECRET\r\n").expect("write secret");
        let link = format!("!-../{secret_name};Escape");
        fs::write(dir.join("ABOUT.HLP"), format!("{link}\r\n")).expect("write ABOUT");

        menu.handle_key(key(KeyCode::Char('a')));
        menu.handle_key(key(KeyCode::Enter));
        assert_eq!(menu.mode(), MenuMode::Monitor);
        // Reloading the source file proves the secret was not cached.
        assert_eq!(menu.about_window_lines(), vec![link]);

        let _ = fs::remove_file(&secret_path);
        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: `TextWindowSelect` accepts the picker's selected entry on
    // Enter or Shift (`TXTWIND.PAS:291`, `362`; `GAME.PAS:861-868`).
    #[test]
    fn picker_accepts_the_selected_entry_on_shift() {
        let (mut menu, dir) = menu_with_files("picker-shift");
        menu.handle_key(key(KeyCode::Char('w')));
        assert_eq!(menu.mode(), MenuMode::WorldPicker);
        let action = menu.handle_key(KeyEvent::new(KeyCode::Left, KeyModifiers::SHIFT));
        assert!(matches!(action, MenuAction::LoadWorld(_)));
        assert_eq!(menu.mode(), MenuMode::Monitor);
        let _ = fs::remove_dir_all(&dir);
    }

    // (same mechanism as ). Reference: Shift+Down
    // applies the vertical delta and then exits on `InputShiftPressed`
    // (`SRC/TXTWIND.PAS:288-290`, `362`), so the W picker loads the entry it
    // moved to.
    #[test]
    fn shift_down_in_the_world_picker_loads_the_second_entry_in_dos() {
        let (mut menu, dir) = menu_with_files("picker-shift-down");
        menu.handle_key(key(KeyCode::Char('w')));
        assert_eq!(menu.mode(), MenuMode::WorldPicker);
        let action = menu.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::SHIFT));
        assert!(
            matches!(action, MenuAction::LoadWorld(path) if path == dir.join("TOWN.ZZT")),
            "DOS loads the entry the Shift+Down moved to"
        );
        assert_eq!(menu.mode(), MenuMode::Monitor);
        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: `GameAboutScreen` uses `TextWindowDisplayFile`
    // (`SRC/GAME.PAS:1411-1414`), which opens `TextWindowSelect(state, false,
    // true)` with `LinePos = 1` (`SRC/TXTWIND.PAS:619-632`, `285`). The first
    // content line is centered at grid row 10 (screen row 13), and the
    // viewing-file hints occupy grid rows 5-6 (screen rows 8-9).
    #[test]
    fn about_window_uses_the_reference_file_viewer_layout() {
        let (mut menu, dir) = menu_with_files("about-layout");
        fs::write(dir.join("ABOUT.HLP"), b"$Heading\r\nplain line\r\n").expect("write ABOUT");
        menu.handle_key(key(KeyCode::Char('a')));
        assert_eq!(menu.mode(), MenuMode::About);
        assert_eq!(menu.about_selected(), 0);
        assert_eq!(menu.about_window_lines(), vec!["$Heading", "plain line"]);

        let lines = menu.about_window_lines();
        let view = crate::tui::text_window::View {
            title: "About ZZT...",
            lines: &lines,
            selected: Some(menu.about_selected()),
            start: None,
            viewing_file: true,
            without_formatting: false,
        };
        let rendered = crate::tui::text_window::render(&view, None);

        // Title row and separator.
        assert_eq!(rendered.cells[1][19].0, 'A');
        assert_eq!(rendered.cells[2][1].0, '╞');

        // `viewingFile` hint rows at grid rows 5/6.
        assert_eq!(rendered.cells[5][5].0, 'U');
        assert_eq!(rendered.cells[6][14].0, 'A');

        // The first content line (`$Heading`) is centered at grid row 10.
        assert_eq!(rendered.cells[10][21].0, 'H');
        assert_eq!(rendered.cells[10][21].1, 0x1F);
        // The second plain line starts at grid column 4 on row 11.
        assert_eq!(rendered.cells[11][4].0, 'p');

        let _ = fs::remove_dir_all(&dir);
    }

    // Reference: `TextWindowSelect` moves `LinePos` by one on Up/Down and by
    // `TextWindowHeight - 4` = 14 on PageUp/PageDown (`SRC/TXTWIND.PAS:285-362`).
    #[test]
    fn about_selection_moves_like_text_window_select() {
        let (mut menu, dir) = menu_with_files("about-selection");
        let mut lines = String::new();
        for index in 0..20 {
            lines.push_str(&format!("Line {index:02}\r\n"));
        }
        fs::write(dir.join("ABOUT.HLP"), lines.as_bytes()).expect("write ABOUT");
        menu.handle_key(key(KeyCode::Char('a')));
        assert_eq!(menu.about_selected(), 0);
        menu.handle_key(key(KeyCode::Down));
        assert_eq!(menu.about_selected(), 1);
        menu.handle_key(key(KeyCode::PageDown));
        assert_eq!(menu.about_selected(), 15);
        menu.handle_key(key(KeyCode::End));
        assert_eq!(menu.about_selected(), 19);
        menu.handle_key(key(KeyCode::Home));
        assert_eq!(menu.about_selected(), 0);
        menu.handle_key(key(KeyCode::PageUp));
        assert_eq!(menu.about_selected(), 0);
        menu.handle_key(key(KeyCode::Up));
        assert_eq!(menu.about_selected(), 0);
        menu.handle_key(key(KeyCode::Esc));
        assert_eq!(menu.mode(), MenuMode::Monitor);
        assert_eq!(menu.about_selected(), 0);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn set_world_resets_the_menu_and_loads_high_scores() {
        let (mut menu, dir) = menu_with_files("set-world");
        menu.handle_key(key(KeyCode::Char('w')));
        assert_eq!(menu.mode(), MenuMode::WorldPicker);
        menu.set_world(Some(&dir.join("TOWN.ZZT")), "TOWN", 3);
        assert_eq!(menu.mode(), MenuMode::Monitor);
        assert_eq!(menu.world_name(), "TOWN");
        assert_eq!(menu.return_board(), 3);
        assert!(menu.entries().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    // The reference title menu has no `C` command; the port exposes the
    // configuration screen only through `--configure` (`SRC/ZZT.PAS:154-155`).
    #[test]
    fn c_does_not_open_the_configuration_screen() {
        let mut menu = TitleMenu::new(None, "Untitled", 0);
        assert_eq!(menu.video_mode(), VideoMode::Color);
        assert_eq!(menu.handle_key(key(KeyCode::Char('c'))), MenuAction::None);
        assert_eq!(menu.mode(), MenuMode::Monitor);
        menu.open_configure();
        assert_eq!(menu.mode(), MenuMode::Configure);
        assert!(
            menu.config_lines()[1]
                .spans
                .iter()
                .any(|span| span.content.contains("<=-  ZZT  -=>"))
        );
    }

    // ADR 0030: the selection updates immediately; Enter accepts and keeps the
    // mode for the rest of the TUI session.
    #[test]
    fn configuration_accepts_the_selected_video_mode() {
        let mut menu = TitleMenu::new(None, "Untitled", 0);
        menu.open_configure();
        menu.handle_key(key(KeyCode::Char('m')));
        assert_eq!(menu.mode(), MenuMode::Configure);
        menu.handle_key(key(KeyCode::Enter));
        assert_eq!(menu.mode(), MenuMode::Monitor);
        assert_eq!(menu.video_mode(), VideoMode::Monochrome);

        // The accepted mode survives a monitor return and reopens selected.
        menu.return_to_monitor();
        menu.open_configure();
        assert!(
            menu.config_lines()[11]
                .spans
                .iter()
                .any(|span| span.content.contains("Monochrome"))
        );
        menu.handle_key(key(KeyCode::Esc));
        assert_eq!(menu.mode(), MenuMode::Monitor);
        assert_eq!(menu.video_mode(), VideoMode::Monochrome);
    }

    // ADR 0030: Escape restores the previous session mode.
    #[test]
    fn configuration_escape_restores_the_previous_mode() {
        let mut menu = TitleMenu::new(None, "Untitled", 0);
        menu.set_video_mode(VideoMode::Monochrome);
        menu.open_configure();
        menu.handle_key(key(KeyCode::Char('c')));
        assert!(
            menu.config_lines()[11]
                .spans
                .iter()
                .any(|span| span.content.contains("Color"))
        );
        menu.handle_key(key(KeyCode::Esc));
        assert_eq!(menu.mode(), MenuMode::Monitor);
        assert_eq!(menu.video_mode(), VideoMode::Monochrome);
    }

    // ADR 0030: the pending selection drives the screen (including the
    // too-small overlay) before Enter accepts it.
    #[test]
    fn configuration_pending_mode_drives_the_display() {
        let mut menu = TitleMenu::new(None, "Untitled", 0);
        menu.open_configure();
        assert_eq!(menu.display_video_mode(), VideoMode::Color);
        menu.handle_key(key(KeyCode::Char('m')));
        assert_eq!(menu.display_video_mode(), VideoMode::Monochrome);
        menu.handle_key(key(KeyCode::Esc));
        assert_eq!(menu.display_video_mode(), VideoMode::Color);
        assert_eq!(menu.video_mode(), VideoMode::Color);
    }

    // Reference: the registration name selects `Version  3.2` instead of
    // `Shareware version 3.2` (`SRC/ZZT.PAS:95-98`).
    #[test]
    fn configuration_banner_uses_the_registration_status() {
        let mut menu = TitleMenu::new(None, "Untitled", 0);
        menu.set_registered(true);
        menu.open_configure();
        assert!(
            menu.config_lines()[2]
                .spans
                .iter()
                .any(|span| span.content.contains("Version  3.2"))
        );
        assert!(
            !menu.config_lines()[2]
                .spans
                .iter()
                .any(|span| span.content.contains("Shareware"))
        );
    }

    // Reference: `SidebarPromptSlider` exits on Enter, Esc, or Shift
    // (`SRC/GAME.PAS:458-499`, Shift at `494`).
    #[test]
    fn shift_closes_the_speed_slider_in_dos() {
        let mut menu = TitleMenu::new(None, "Untitled", 0);
        menu.handle_key(key(KeyCode::Char('s')));
        assert_eq!(menu.mode(), MenuMode::Speed);
        menu.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT));
        assert_eq!(menu.mode(), MenuMode::Monitor);
    }

    // Reference: `SidebarPromptSlider` moves the value with `InputDeltaX`
    // before the Shift exit; Shift+Left decrements and closes, and Shift+letter
    // does not set `InputShiftPressed` (`SRC/GAME.PAS:483-494`,
    // `SRC/INPUT.PAS:239-242`).
    #[test]
    fn shift_left_decrements_and_closes_the_speed_slider() {
        let mut menu = TitleMenu::new(None, "Untitled", 0);
        menu.handle_key(key(KeyCode::Char('s')));
        let before = menu.speed();
        menu.handle_key(KeyEvent::new(KeyCode::Left, KeyModifiers::SHIFT));
        assert_eq!(menu.mode(), MenuMode::Monitor);
        assert_eq!(menu.speed(), before.saturating_sub(1));
    }

    #[test]
    fn shift_letter_does_not_close_the_speed_slider() {
        let mut menu = TitleMenu::new(None, "Untitled", 0);
        menu.handle_key(key(KeyCode::Char('s')));
        // A Shifted letter does not produce a movement delta, so
        // `InputShiftPressed` stays false (`SRC/INPUT.PAS:239-242`).
        menu.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::SHIFT));
        assert_eq!(menu.mode(), MenuMode::Speed);
    }

    // Reference: keypad `8` is both the digit value and an Up movement key
    // (`SRC/INPUT.PAS:218-233`). `SidebarPromptSlider` sets the value first and
    // then exits on `InputShiftPressed` (`SRC/GAME.PAS:483-494`).
    #[test]
    fn shift_keypad_eight_sets_the_speed_and_closes() {
        let mut menu = TitleMenu::new(None, "Untitled", 0);
        menu.handle_key(key(KeyCode::Char('s')));
        menu.handle_key(KeyEvent::new(KeyCode::Char('8'), KeyModifiers::SHIFT));
        assert_eq!(menu.mode(), MenuMode::Monitor);
        assert_eq!(menu.speed(), 7);
    }

    // Reference: `E` after a restore enters `EditorLoop`, which sees the live
    // `IsSave` and silently opens a blank world (`SRC/EDITOR.PAS:621-624`).
    // The "Can not edit" message belongs only to the editor's `L` path
    // (`EDITOR.PAS:735-749`).
    #[test]
    fn e_after_a_restored_saved_game_opens_a_blank_editor_in_dos() {
        let (mut menu, dir) = menu_with_files("edit-after-restore");
        menu.set_world(Some(&dir.join("RUN1.SAV")), "DEMO", 0);
        assert!(matches!(
            menu.handle_key(key(KeyCode::Char('e'))),
            MenuAction::OpenEditor(_)
        ));
        assert_ne!(menu.notice(), Some("Can not edit a saved game"));
        let _ = fs::remove_dir_all(&dir);
    }
}
