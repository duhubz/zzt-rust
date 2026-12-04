//! Player-facing game-over, pause, end-game prompt, and high-score flow.
//!
//! The state machine is terminal-free so the rules can be tested directly. The
//! terminal loop feeds it key presses and renders the current mode.
//!
//! Reference behavior:
//! - `GamePromptEndPlay` (`SRC/ELEMENTS.PAS:1302-1313`): zero health ends the
//!   play loop; otherwise the game asks `End this game?`.
//! - The game-over branch of `ElementPlayerTick` (`SRC/ELEMENTS.PAS:1340-1346`):
//!   zero health freezes movement and shows ` Game over  -  Press ESCAPE`.
//! - The pause branch of `GamePlayLoop` (`SRC/GAME.PAS:1519-1568`): movement
//!   unpauses; `Esc` asks to end the game.
//! - `HighScoresAdd` (`SRC/EDITOR.PAS:1039-1063`) and `PopupPromptString`
//!   (`SRC/GAME.PAS:1055-1071`).

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::high_scores::{HighScoreList, high_score_path, load_high_scores};
use super::input::{is_text_window_accept, is_text_window_shift_move};
use super::save_game::{DEFAULT_SAVE_NAME, SAVE_EXTENSION, saved_game_path};
use super::text_window::TextWindowAnimator;
use crate::textfile::format_help_line;

/// `PromptString` uses `TextWindowWidth - 16` = 34 columns for the name prompt
/// (`GAME.PAS:1067`, `ZZT.PAS:160`). The on-disk field still holds up to 50.
pub const NAME_INPUT_LIMIT: usize = 34;

/// `SidebarPromptString` calls `PromptString` with width 8 for file names
/// (`GAME.PAS:639`), so the saved-game stem is capped at eight characters.
pub const SAVE_NAME_LIMIT: usize = 8;

/// `HighScoresAdd`'s `PopupPromptString` question (`SRC/EDITOR.PAS:1061`).
pub const NAME_ENTRY_QUESTION: &str = "Congratulations!  Enter your name:";

/// `PromptString(63, 5, $1E, $0F, 11, PROMPT_ANY, input)` in
/// `GameDebugPrompt` (`SRC/GAME.PAS:1364`).
pub const DEBUG_INPUT_LIMIT: usize = 11;

/// The result of one key in the shared debug-prompt buffer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DebugPromptOutcome {
    Pending,
    Accept(String),
    /// Esc clears the buffer and still refreshes `DebugEnabled`
    /// (`SRC/GAME.PAS:1380`).
    Cancel,
}

/// Rebuilds the effective debug command from the accepted buffer and the
/// stale `input[1]` byte. Only `/`-style flag markers matter: an empty buffer
/// with a stale `+`/`-` runs `WorldSetFlag('')`/`WorldClearFlag('')`
/// (`SRC/GAME.PAS:1360`, `1369-1377`). A letter prefix or no typing leaves the
/// reference's command comparisons on the empty string, so it changes nothing.
pub(crate) fn effective_debug_input(input: &str, stale: u8) -> String {
    if input.is_empty() && (stale == b'+' || stale == b'-') {
        (stale as char).to_string()
    } else {
        input.to_string()
    }
}

/// `PromptString` rules for the debug prompt: the first printable key clears the
/// buffer, Backspace/Left deletes, Escape cancels, and Enter accepts
/// (`SRC/GAME.PAS:559-609`). Shared by the in-game `?` prompt and the title
/// `|` prompt (`SRC/ELEMENTS.PAS:1453-1456`, `SRC/GAME.PAS:1670-1671`).
pub(crate) fn debug_prompt_key(
    input: &mut String,
    first_key: &mut bool,
    stale: &mut u8,
    key: KeyEvent,
) -> DebugPromptOutcome {
    let outcome = match key.code {
        KeyCode::Enter => DebugPromptOutcome::Accept(std::mem::take(input)),
        KeyCode::Esc => {
            input.clear();
            // `PromptString` restores `oldBuffer` (`SRC/GAME.PAS:606-608`).
            // `GameDebugPrompt` passes an empty buffer, so Turbo Pascal copies
            // only the length byte and leaves the stale `input[1]` byte in
            // place; a typed `+`/`-` therefore still reaches `1369-1377`.
            DebugPromptOutcome::Cancel
        }
        KeyCode::Backspace | KeyCode::Left => {
            input.pop();
            DebugPromptOutcome::Pending
        }
        KeyCode::Char(character) => {
            let control = key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
            let printable = !control && (32..128).contains(&(character as u32));
            if printable && *first_key && input.len() < DEBUG_INPUT_LIMIT {
                input.clear();
            }
            if printable && input.len() < DEBUG_INPUT_LIMIT {
                // A character appended to an empty buffer is written at
                // position 1, replacing `input[1]`; later characters land
                // after it (`SRC/GAME.PAS:579-590`).
                if input.is_empty() {
                    *stale = character as u32 as u8;
                }
                input.push(character);
            }
            DebugPromptOutcome::Pending
        }
        _ => DebugPromptOutcome::Pending,
    };
    // `firstKeyPress := false` runs after every key (`GAME.PAS:604`).
    *first_key = false;
    outcome
}

/// `TextWindowDraw` draws `TextWindowHeight - 4 + 1` content rows for the
/// reference 18-row help window (`TXTWIND.PAS:201-210`, `ZZT.PAS:160`).
pub const HELP_VISIBLE_LINES: usize = 15;

/// `TextWindowSelect` pages by `TextWindowHeight - 4` (`TXTWIND.PAS:336-339`).
const HELP_PAGE_LINES: usize = 14;

/// The reference help files displayed by `H` and `F`
/// (`SRC/ELEMENTS.PAS:1447-1452`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HelpFile {
    Game,
    Order,
}

impl HelpFile {
    fn file_name(self) -> &'static str {
        match self {
            Self::Game => "GAME.HLP",
            Self::Order => "ORDER.HLP",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Game => "Playing ZZT",
            Self::Order => "Order form",
        }
    }
}

impl From<crate::engine::PlayerHelpFile> for HelpFile {
    fn from(file: crate::engine::PlayerHelpFile) -> Self {
        match file {
            crate::engine::PlayerHelpFile::Game => Self::Game,
            crate::engine::PlayerHelpFile::Order => Self::Order,
        }
    }
}

/// The current frontend mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Playing,
    Paused,
    EndGamePrompt,
    GameOver,
    NameEntry,
    SavePrompt,
    DebugPrompt,
    HelpWindow,
    /// `DisplayIOError` modal (`SRC/GAME.PAS:652-680`); Enter/Esc closes it.
    IoError,
}

/// An engine action requested by a key press.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlowAction {
    None,
    Move(i16, i16),
    /// Space shoots in the last movement direction.
    Shoot,
    /// Shift+direction shoots in that direction (`SRC/ELEMENTS.PAS:1351-1355`).
    ShootDir(i16, i16),
    Torch,
    /// Ends the play session and returns to the title/monitor menu.
    EndGame,
    Save,
    /// Runs the in-game debug command through `Engine::debug_command`.
    Debug(String),
    /// `B` toggled `SoundEnabled`; the caller clears the engine's sound queue.
    ToggleSound,
}

pub struct GameFlow {
    mode: Mode,
    return_mode: Mode,
    high_scores: HighScoreList,
    high_score_path: Option<PathBuf>,
    world_path: Option<PathBuf>,
    world_name: String,
    score: i16,
    /// Whether `World.Info.Health <= 0`, kept orthogonal to `Mode::Paused` so
    /// restoring a zero-health `.SAV` stays in `Mode::Paused`.
    dead: bool,
    name: String,
    save_error: Option<String>,
    /// A transient one-line I/O notice shown in the sidebar while playing
    /// (`DisplayIOError` is a modal in the reference; DIV-228).
    io_notice: Option<String>,
    /// The mode a save/help/debug modal returns to. Opening one from
    /// `GameOver` returns there, so the zero-health key case does not drop the
    /// game-over message for a frame.
    modal_return: Mode,
    save_name: String,
    saved_game_name: String,
    save_first_key: bool,
    debug_input: String,
    debug_first_key: bool,
    /// `input[1]` after `PromptString` erased the length: the first byte typed
    /// into this prompt (0 when none), which `GameDebugPrompt` still tests for
    /// `+`/`-` (`SRC/GAME.PAS:1360`, `1369-1377`).
    debug_stale: u8,
    sound_enabled: bool,
    help_title: String,
    help_filename: String,
    help_lines: Vec<String>,
    help_selected: usize,
    /// `LinePos` (0-based) for `Mode::IoError` (`DisplayIOError`,
    /// `SRC/GAME.PAS:658-679`).
    io_error_selected: usize,
    /// Whether the last selection move landed on a `!` link
    /// (`TextWindowSelect`, `SRC/TXTWIND.PAS:350-358`). The hint is not shown
    /// merely because the initial selection is a link.
    help_hint_shown: bool,
    /// Shared text-window open/close animation (`TEXT_WINDOW_ANIM_SPEED`,
    /// `SRC/TXTWIND.PAS:82`, `108-145`).
    pub(crate) text_animator: RefCell<TextWindowAnimator>,
}

impl GameFlow {
    pub fn new(world_path: Option<&Path>, world_name: impl Into<String>, score: i16) -> Self {
        let world_name = world_name.into();
        let high_score_path = world_path.map(|path| high_score_path(path, world_name.as_str()));
        let high_scores = load_high_scores(world_path, world_name.as_str(), Path::new("."));
        Self {
            mode: Mode::Playing,
            return_mode: Mode::Playing,
            high_scores,
            high_score_path,
            world_path: world_path.map(Path::to_path_buf),
            world_name,
            score,
            dead: false,
            name: String::new(),
            save_error: None,
            io_notice: None,
            modal_return: Mode::Playing,
            save_name: String::new(),
            saved_game_name: DEFAULT_SAVE_NAME.to_string(),
            save_first_key: false,
            debug_input: String::new(),
            debug_first_key: false,
            debug_stale: 0,
            // `SoundEnabled := true` at startup (`SOUNDS.PAS:348`).
            sound_enabled: true,
            help_title: String::new(),
            help_filename: String::new(),
            help_lines: Vec::new(),
            help_selected: 0,
            io_error_selected: 0,
            help_hint_shown: false,
            text_animator: RefCell::new(TextWindowAnimator::new()),
        }
    }

    /// Updates the world context used by title text-window file links when the
    /// menu loads a different world without starting play. The reference reads
    /// `TextWindowOpenFile` relative to the current world/process directory
    /// (`SRC/TXTWIND.PAS:518-598`).
    pub(crate) fn set_world(
        &mut self,
        world_path: Option<&Path>,
        world_name: impl Into<String>,
        score: i16,
    ) {
        self.world_name = world_name.into();
        self.score = score;
        self.world_path = world_path.map(Path::to_path_buf);
        self.high_score_path =
            world_path.map(|path| high_score_path(path, self.world_name.as_str()));
        self.high_scores = load_high_scores(
            self.world_path.as_deref(),
            self.world_name.as_str(),
            Path::new("."),
        );
    }

    pub(crate) fn io_error_selected(&self) -> usize {
        self.io_error_selected
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Starts a menu-selected game paused. The reference sets
    /// `GamePaused := true` before entering `GamePlayLoop` after `P`/`R`
    /// (`SRC/GAME.PAS:1680-1682`); a successful move unpauses.
    pub fn begin_paused(&mut self) {
        self.mode = Mode::Paused;
    }

    /// Opens `GamePromptEndPlay` for a stat-backed player clone's `Q`/`Esc` key
    /// case (`SRC/ELEMENTS.PAS:1431-1433`, `1302-1313`). The reference exits
    /// immediately at zero health; the port's game-over mode owns that exit, so
    /// this only opens the prompt from live play.
    pub(crate) fn request_end_play(&mut self) {
        if self.mode == Mode::Playing {
            self.return_mode = Mode::Playing;
            self.mode = Mode::EndGamePrompt;
        }
    }

    /// Toggles the reference `SoundEnabled` global for the `B` key
    /// (`SRC/ELEMENTS.PAS:1441-1446`).
    pub(crate) fn toggle_sound(&mut self) {
        self.sound_enabled = !self.sound_enabled;
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn high_scores(&self) -> &HighScoreList {
        &self.high_scores
    }

    pub fn world_name(&self) -> &str {
        &self.world_name
    }

    pub fn save_error(&self) -> Option<&str> {
        self.save_error.as_deref()
    }

    /// Takes the recorded I/O error for the menu's one-line notice. The
    /// reference shows a modal `DisplayIOError` window (`SRC/GAME.PAS:652-680`);
    /// the port's presentation is documented as DIV-228.
    pub(crate) fn take_save_error(&mut self) -> Option<String> {
        self.save_error.take()
    }

    /// The saved-game name buffer shown by the save prompt.
    pub fn save_name(&self) -> &str {
        &self.save_name
    }

    /// The saved-game line shown by the prompt, with the reference extension.
    pub fn save_input_line(&self) -> String {
        format!("{}{}", self.save_name, SAVE_EXTENSION)
    }

    /// The resolved `<name>.SAV` beside the loaded world, if there is one.
    pub fn save_path(&self) -> Option<PathBuf> {
        self.world_path
            .as_deref()
            .map(|path| saved_game_path(path, self.save_name.as_str()))
    }

    /// The in-game debug prompt buffer (`GameDebugPrompt`, `GAME.PAS:1364`).
    pub fn debug_input(&self) -> &str {
        &self.debug_input
    }

    /// Whether `B` has sound enabled (`SoundEnabled`, `GAME.PAS:1137-1140`).
    pub fn sound_enabled(&self) -> bool {
        self.sound_enabled
    }

    /// The reference process-global `SavedGameFileName` (`SRC/ZZT.PAS:168`),
    /// which persists across games in one session (ADR 0064).
    pub fn saved_game_name(&self) -> &str {
        &self.saved_game_name
    }

    pub fn set_saved_game_name(&mut self, name: impl Into<String>) {
        self.saved_game_name = name.into();
    }

    /// The fixed title of the open help/order window.
    pub fn help_title(&self) -> &str {
        &self.help_title
    }

    /// The title drawn above the help window. `TextWindowSelect` replaces the
    /// file title with a link hint only after the selection moves onto a `!`
    /// line (`SRC/TXTWIND.PAS:350-358`).
    pub fn help_window_title(&self) -> &str {
        if self.help_hint_shown
            && self
                .help_lines
                .get(self.help_selected)
                .is_some_and(|line| line.starts_with('!'))
        {
            "«Press ENTER for more info»"
        } else {
            &self.help_title
        }
    }

    /// The complete raw help lines, without marker formatting. The renderer
    /// applies `TextWindowDrawLine`'s centering, colors, and 15-row viewport.
    pub fn help_window_all_lines(&self) -> Vec<String> {
        self.help_lines.clone()
    }

    /// The formatted help lines currently visible, starting at the first
    /// visible line.
    pub fn help_window_lines(&self) -> Vec<String> {
        self.help_lines
            .iter()
            .skip(self.help_window_start())
            .take(HELP_VISIBLE_LINES)
            .map(|line| format_help_line(line))
            .collect()
    }

    /// The first help line currently shown.
    pub fn help_scroll(&self) -> usize {
        self.help_window_start()
    }

    /// The selected help line (`LinePos` in `TextWindowSelect`).
    pub fn help_selected(&self) -> usize {
        self.help_selected
    }

    /// The selected line's offset inside the visible window, for drawing the
    /// reference `»`/`«` brackets (`TXTWIND.PAS:653-654`).
    pub fn help_selected_offset(&self) -> Option<usize> {
        if self.help_selected >= self.help_lines.len() {
            return None;
        }
        let offset = self.help_selected.checked_sub(self.help_window_start())?;
        (offset < HELP_VISIBLE_LINES).then_some(offset)
    }

    /// The first visible line. The window keeps the selection visible and
    /// clamps so the last line sits at the bottom.
    fn help_window_start(&self) -> usize {
        let line_count = self.help_lines.len();
        if line_count <= HELP_VISIBLE_LINES {
            return 0;
        }
        self.help_selected
            .saturating_sub(HELP_VISIBLE_LINES / 2)
            .min(line_count - HELP_VISIBLE_LINES)
    }

    /// Opens `GAME.HLP` or `ORDER.HLP` through `ZZT.DAT` first, then beside the
    /// loaded world (`TextWindowDisplayFile`, `TXTWIND.PAS:619-632`). A missing
    /// or empty file leaves the current mode unchanged, matching the reference's
    /// silent `LineCount = 0` branch.
    pub(crate) fn open_help(&mut self, help: HelpFile) {
        let Some((lines, filename)) = self.load_help_file(help.file_name(), true) else {
            return;
        };
        if matches!(self.mode, Mode::Playing | Mode::GameOver) {
            self.modal_return = self.mode;
        }
        self.help_title = help.title().to_string();
        self.help_filename = filename;
        self.help_lines = lines;
        self.help_selected = 0;
        self.help_hint_shown = false;
        self.mode = Mode::HelpWindow;
    }

    /// Reads a help file through `ZZT.DAT` first, then beside the world
    /// (`TextWindowOpenFile`, `TXTWIND.PAS:518-598`). Returns the raw
    /// CP437-decoded lines and the uppercased loaded file name used by printing
    /// (`LoadedFilename`). `allow_dat` is false for `*`-prefixed names, which
    /// force a plain-file read in the reference (`TXTWIND.PAS:535-540`).
    fn load_help_file(&self, file_name: &str, allow_dat: bool) -> Option<(Vec<String>, String)> {
        let loaded_name = file_name.to_ascii_uppercase();
        let lines = crate::zztdat::load_resource(self.world_path.as_deref(), file_name, allow_dat)?;
        let lines = truncate_help_lines(crate::zztdat::decode_lines(lines));
        Some((lines, loaded_name))
    }

    /// Resolves an OOP `!-file` link the same way the help viewer does
    /// (`TextWindowOpenFile`, `SRC/TXTWIND.PAS:518-598`): a plain file name
    /// only, `.HLP` appended when there is no dot, `ZZT.DAT` first unless the
    /// `*` prefix forces a plain read.
    /// Resolves an in-game `!-file` link through the shared DAT-then-plain
    /// loader. Public for the differential trace replay, which follows the same
    /// key mapping as the terminal frontend.
    #[doc(hidden)]
    pub fn load_linked_file(&self, name: &str, allow_dat: bool) -> Option<(Vec<String>, String)> {
        crate::zztdat::load_linked_help_file_with_dat(self.world_path.as_deref(), name, allow_dat)
    }

    pub(crate) fn set_sound_enabled(&mut self, enabled: bool) {
        self.sound_enabled = enabled;
    }

    /// The high-score table with the pending name-entry score shown under the
    /// `-- You! --` placeholder, matching `HighScoresAdd` (`EDITOR.PAS:1049`).
    pub fn preview_lines(&self) -> Vec<String> {
        self.high_scores.preview_lines(self.score, "-- You! --")
    }

    /// The centered preview line for the name-entry window. `HighScoresAdd`
    /// sets `textWindow.LinePos := listPos` (`SRC/EDITOR.PAS:1055`), the
    /// 1-based rank rather than the pending entry's display line;
    /// `TextWindowDraw` centers that line and draws `$1C` arrows on it
    /// (`SRC/TXTWIND.PAS:147-157`, `201-210`). The port's `selected` is a
    /// 0-based line index, so the 1-based `listPos` maps to `rank`.
    pub fn preview_selected(&self) -> Option<usize> {
        self.high_scores.rank_for(self.score)
    }

    /// `HighScoresAdd` titles the preview `'New high score for ' +
    /// World.Info.Name` (`SRC/EDITOR.PAS:1056`).
    pub fn name_entry_title(&self) -> String {
        let name = if self.world_name().is_empty() {
            "Untitled"
        } else {
            self.world_name()
        };
        format!("New high score for {name}")
    }

    pub fn high_score_lines(&self) -> Vec<String> {
        self.high_scores.display_lines()
    }

    /// The sidebar status line while paused (`GAME.PAS:1533`) or a transient
    /// I/O notice after a failed save. The reference shows no save notice
    /// (`SRC/GAME.PAS:815-826`) and a modal `DisplayIOError` on failure
    /// (`652-680`); the port's one-line presentation is DIV-228.
    pub fn status(&self) -> Option<&str> {
        if self.mode == Mode::Paused {
            Some("Pausing...")
        } else if matches!(self.mode, Mode::Playing | Mode::GameOver) {
            self.io_notice.as_deref()
        } else {
            None
        }
    }

    /// The persistent game-over message (`ELEMENTS.PAS:1345`).
    pub fn game_over_message(&self) -> Option<&'static str> {
        (self.mode == Mode::GameOver).then_some(" Game over  -  Press ESCAPE")
    }

    /// The engine ticks while playing and while the game-over board is shown;
    /// pause and every modal freeze it.
    pub fn tick_allowed(&self) -> bool {
        matches!(self.mode, Mode::Playing | Mode::GameOver)
    }

    /// Records zero health and refreshes the score. In DOS (`SRC/GAME.PAS:1519-1568`,
    /// `1678-1682`), `GamePaused` takes precedence over `ElementPlayerTick`,
    /// so a zero-health `.SAV` restore stays in `Mode::Paused` showing `Pausing...`
    /// until a walkable move unpauses or `Esc` exits through `HighScoresAdd`.
    pub fn note_game_over(&mut self, score: i16) {
        self.score = score;
        self.dead = true;
        if self.mode == Mode::Playing {
            self.mode = Mode::GameOver;
        }
    }

    /// Returns to play when a tick heals the player after a non-programmatic
    /// death (`ELEMENTS.PAS:1340-1350` re-checks health every tick).
    pub fn note_revived(&mut self) {
        self.dead = false;
        if self.mode == Mode::GameOver {
            self.mode = Mode::Playing;
        }
    }

    /// Keeps the game paused when a paused movement is blocked or a touch
    /// consumes the input delta, matching the reference's walkable-only unpause
    /// (`GAME.PAS:1544-1567`). When unpausing at zero health, enters
    /// `Mode::GameOver` so the next cycle runs zero-health `ElementPlayerTick`.
    pub fn note_move_result(&mut self, moved: bool) {
        if moved && self.mode == Mode::Paused {
            self.mode = if self.dead {
                Mode::GameOver
            } else {
                Mode::Playing
            };
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent, last_direction: Option<(i16, i16)>) -> FlowAction {
        match self.mode {
            Mode::Playing => self.handle_playing(key, last_direction),
            Mode::Paused => self.handle_paused(key.code),
            Mode::EndGamePrompt => self.handle_end_game_prompt(key.code),
            Mode::GameOver => self.handle_game_over(key, last_direction),
            Mode::NameEntry => self.handle_name_entry(key),
            Mode::SavePrompt => self.handle_save_prompt(key),
            Mode::DebugPrompt => self.handle_debug_prompt(key),
            Mode::HelpWindow => self.handle_help_window(key),
            Mode::IoError => {
                if crate::tui::io_error::handle_key(&mut self.io_error_selected, key) {
                    self.mode = self.modal_return;
                }
                FlowAction::None
            }
        }
    }

    fn handle_playing(&mut self, key: KeyEvent, last_direction: Option<(i16, i16)>) -> FlowAction {
        self.handle_play_key(key, last_direction, false)
    }

    /// The zero-health branch of `ElementPlayerTick` zeroes the movement delta
    /// and clears `InputShiftPressed` but still runs the key `case`
    /// (`SRC/ELEMENTS.PAS:1340-1349`, `1407-1456`): a dead player can still
    /// shoot with Space, use `T`/`S`/`B`/`H`/`F`/`?`, and exit with Esc/Q. `P`
    /// is ignored because its branch checks health.
    fn handle_game_over(
        &mut self,
        key: KeyEvent,
        last_direction: Option<(i16, i16)>,
    ) -> FlowAction {
        self.handle_play_key(key, last_direction, true)
    }

    fn handle_play_key(
        &mut self,
        key: KeyEvent,
        last_direction: Option<(i16, i16)>,
        game_over: bool,
    ) -> FlowAction {
        let code = key.code;
        // A transient I/O notice lasts until the next play key
        // (`DisplayIOError` returns to the play loop, DIV-228).
        self.io_notice = None;
        // Reference: the `S` branch of `ElementPlayerTick` saves the game
        // (`ELEMENTS.PAS:1435`) after `UpCase(InputKeyPressed)`
        // (`ELEMENTS.PAS:1407`), so both cases save.
        if matches!(code, KeyCode::Char('s') | KeyCode::Char('S')) {
            self.open_save_prompt();
            return FlowAction::None;
        }
        if !game_over {
            // `ElementPlayerTick` updates `PlayerDirX/Y` from the input delta
            // and shoots when Shift is held (`SRC/ELEMENTS.PAS:1351-1355`).
            if key.modifiers.contains(KeyModifiers::SHIFT)
                && let Some((delta_x, delta_y)) = super::input::movement_for_key(code)
            {
                return FlowAction::ShootDir(delta_x, delta_y);
            }
            if let Some((delta_x, delta_y)) = super::input::movement_for_key(code) {
                return FlowAction::Move(delta_x, delta_y);
            }
        }
        if code == KeyCode::Char(' ') && last_direction.is_some() {
            return FlowAction::Shoot;
        }
        if super::input::is_torch_key(code) {
            return FlowAction::Torch;
        }
        // `B` toggles `SoundEnabled` and clears the queue (`ELEMENTS.PAS:1441-1446`).
        if matches!(code, KeyCode::Char('b') | KeyCode::Char('B')) {
            self.toggle_sound();
            return FlowAction::ToggleSound;
        }
        // `H`/`F` display `GAME.HLP`/`ORDER.HLP` (`ELEMENTS.PAS:1447-1452`).
        if matches!(code, KeyCode::Char('h') | KeyCode::Char('H')) {
            self.open_help(HelpFile::Game);
            return FlowAction::None;
        }
        if matches!(code, KeyCode::Char('f') | KeyCode::Char('F')) {
            self.open_help(HelpFile::Order);
            return FlowAction::None;
        }
        // `?` opens `GameDebugPrompt` from `ElementPlayerTick`
        // (`SRC/ELEMENTS.PAS:1453-1456`).
        if code == KeyCode::Char('?') {
            self.open_debug_prompt();
            return FlowAction::None;
        }
        if game_over {
            // `GamePromptEndPlay` exits immediately at zero health
            // (`SRC/ELEMENTS.PAS:1302-1306`); `GamePlayLoop` then runs
            // `HighScoresAdd` and returns to the title (`SRC/GAME.PAS:1596-1599`).
            return if matches!(code, KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('Q')) {
                self.finish_game_over()
            } else {
                FlowAction::None
            };
        }
        match code {
            // `P` pauses only while healthy (`ELEMENTS.PAS:1437-1440`).
            KeyCode::Char('p') | KeyCode::Char('P') => {
                self.mode = Mode::Paused;
                FlowAction::None
            }
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('Q') => {
                self.request_end_play();
                FlowAction::None
            }
            _ => FlowAction::None,
        }
    }

    fn handle_paused(&mut self, code: KeyCode) -> FlowAction {
        if let Some((delta_x, delta_y)) = super::input::movement_for_key(code) {
            // The reference only unpauses inside the walkable branch
            // (`GAME.PAS:1544-1567`); the TUI reports the result back through
            // `note_move_result`.
            return FlowAction::Move(delta_x, delta_y);
        }
        // The paused branch accepts only Esc (`GAME.PAS:1536-1537`); `Q` is not
        // a command key there. At zero health, `GamePromptEndPlay` exits
        // immediately (`SRC/ELEMENTS.PAS:1302-1306`) and runs
        // `HighScoresAdd` (`SRC/GAME.PAS:1596-1599`).
        if code == KeyCode::Esc {
            if self.dead {
                return self.finish_game_over();
            }
            self.return_mode = Mode::Paused;
            self.mode = Mode::EndGamePrompt;
        }
        FlowAction::None
    }

    fn handle_end_game_prompt(&mut self, code: KeyCode) -> FlowAction {
        match code {
            KeyCode::Char('y') | KeyCode::Char('Y') => FlowAction::EndGame,
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                self.mode = self.return_mode;
                FlowAction::None
            }
            _ => FlowAction::None,
        }
    }

    /// `GamePlayLoop` calls `HighScoresAdd(World.Info.Score)` when the
    /// zero-health loop exits (`SRC/GAME.PAS:1596-1599`). `HighScoresAdd` prompts
    /// for a name only for a positive score that lands in the table and does
    /// nothing otherwise (`SRC/EDITOR.PAS:1039-1069`), so a non-qualifying score
    /// returns straight to the title.
    pub(crate) fn finish_game_over(&mut self) -> FlowAction {
        if self.high_scores.qualifies(self.score) {
            self.name.clear();
            self.mode = Mode::NameEntry;
            FlowAction::None
        } else {
            FlowAction::EndGame
        }
    }

    fn handle_name_entry(&mut self, key: KeyEvent) -> FlowAction {
        match key.code {
            KeyCode::Enter => {
                self.commit_name();
                FlowAction::EndGame
            }
            // `PopupPromptString` clears the buffer, so a cancelled prompt
            // stores an empty name (`GAME.PAS:1066-1067`).
            KeyCode::Esc => {
                self.name.clear();
                self.commit_name();
                FlowAction::EndGame
            }
            // `PromptString` deletes on both Backspace and Left
            // (`SRC/GAME.PAS:600-601`, `1067`).
            KeyCode::Backspace | KeyCode::Left => {
                self.name.pop();
                FlowAction::None
            }
            KeyCode::Char(character) => {
                let control = key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
                if !control
                    && (32..128).contains(&(character as u32))
                    && self.name.len() < NAME_INPUT_LIMIT
                {
                    self.name.push(character);
                }
                FlowAction::None
            }
            _ => FlowAction::None,
        }
    }

    /// Opens the save prompt with the remembered name, like `GameWorldSave`
    /// (`GAME.PAS:815-827`) prompting with `SavedGameFileName`
    /// (`SavedGameFileName := 'SAVED'`, `ZZT.PAS:168`).
    pub(crate) fn open_save_prompt(&mut self) {
        if matches!(self.mode, Mode::Playing | Mode::GameOver) {
            self.modal_return = self.mode;
        }
        self.save_name = self.saved_game_name.clone();
        self.save_first_key = true;
        self.save_error = None;
        self.mode = Mode::SavePrompt;
    }

    /// Mirrors `PromptString`/`SidebarPromptString` (`GAME.PAS:559-644`):
    /// `PROMPT_ALPHANUM` accepts `A-Z`, `0-9`, and `-` and upper-cases letters;
    /// the first printable key clears the default buffer, even when the filter
    /// rejects it; Backspace/Left deletes; Escape restores the old buffer;
    /// Enter with an empty buffer does not save.
    fn handle_save_prompt(&mut self, key: KeyEvent) -> FlowAction {
        let action = match key.code {
            KeyCode::Enter => {
                // `GameWorldSave` passes `SavedGameFileName` as a `var`
                // parameter to `SidebarPromptString` (`SRC/GAME.PAS:815-826`),
                // so accepting remembers the typed name even if the
                // subsequent `WorldSave` fails.
                if self.save_name.is_empty() {
                    self.close_save_prompt();
                    FlowAction::None
                } else {
                    self.saved_game_name = self.save_name.clone();
                    FlowAction::Save
                }
            }
            KeyCode::Esc => {
                self.save_name = self.saved_game_name.clone();
                self.close_save_prompt();
                FlowAction::None
            }
            KeyCode::Backspace | KeyCode::Left => {
                self.save_name.pop();
                FlowAction::None
            }
            KeyCode::Char(character) => {
                let control = key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
                let code = character as u32;
                let printable = !control && (32..128).contains(&code);
                if printable && self.save_name.len() < SAVE_NAME_LIMIT {
                    // `PromptString` clears the buffer on the first printable
                    // key before applying the mode filter (`GAME.PAS:579-581`).
                    if self.save_first_key {
                        self.save_name.clear();
                    }
                    let upper = character.to_ascii_uppercase();
                    let accepted =
                        upper.is_ascii_uppercase() || upper.is_ascii_digit() || upper == '-';
                    if accepted {
                        self.save_name.push(upper);
                    }
                }
                FlowAction::None
            }
            _ => FlowAction::None,
        };
        // `firstKeyPress := false` runs after every key (`GAME.PAS:604`).
        self.save_first_key = false;
        action
    }

    /// Opens `GameDebugPrompt` with an empty buffer and an eleven-column
    /// any-character prompt (`SRC/GAME.PAS:1364`).
    pub(crate) fn open_debug_prompt(&mut self) {
        if matches!(self.mode, Mode::Playing | Mode::GameOver) {
            self.modal_return = self.mode;
        }
        self.debug_input.clear();
        self.debug_first_key = true;
        self.debug_stale = 0;
        self.mode = Mode::DebugPrompt;
    }

    /// `PromptString` rules for the debug prompt: the first printable key
    /// clears the buffer, Backspace/Left deletes, Escape cancels, and Enter
    /// accepts (`SRC/GAME.PAS:559-609`). The reference upper-cases the input
    /// inside `GameDebugPrompt` (`SRC/GAME.PAS:1367-1368`), so the engine does
    /// that when it applies the command.
    fn handle_debug_prompt(&mut self, key: KeyEvent) -> FlowAction {
        match debug_prompt_key(
            &mut self.debug_input,
            &mut self.debug_first_key,
            &mut self.debug_stale,
            key,
        ) {
            DebugPromptOutcome::Accept(input) => {
                self.mode = self.modal_return;
                FlowAction::Debug(effective_debug_input(&input, self.debug_stale))
            }
            DebugPromptOutcome::Cancel => {
                self.mode = self.modal_return;
                // `GameDebugPrompt` queues its completion cue after the prompt
                // regardless of input, including a cancelled prompt
                // (`SRC/GAME.PAS:1405`).
                FlowAction::Debug(effective_debug_input("", self.debug_stale))
            }
            DebugPromptOutcome::Pending => FlowAction::None,
        }
    }

    /// `TextWindowSelect` navigation for a help file (`SRC/TXTWIND.PAS:273-368`):
    /// arrows move the selected line, PageUp/PageDown move by
    /// `TextWindowHeight - 4`, Enter activates a `!` link (or closes the window
    /// on a plain line), Escape closes, and `Alt-P` prints
    /// (`TXTWIND.PAS:340-341`).
    fn handle_help_window(&mut self, key: KeyEvent) -> FlowAction {
        let previous_selected = self.help_selected;
        let mut opened_file = false;
        let max_selected = self.help_lines.len().saturating_sub(1);
        match key.code {
            KeyCode::Esc => self.mode = self.modal_return,
            // `TextWindowSelect` accepts on Enter or Shift+Left/Right
            // (`TXTWIND.PAS:291`, `362`; `INPUT.PAS:239-242`); Shift+Up/Down
            // still moves because the reference checks the delta first
            // (`TXTWIND.PAS:289-290`).
            _ if is_text_window_accept(key) => opened_file = self.activate_help_line(),
            // `InputUpdate` maps keypad `8`/`2` to the same vertical delta as the
            // arrow keys (`SRC/INPUT.PAS:218-233`).
            KeyCode::Up | KeyCode::Char('8') => {
                self.help_selected = self.help_selected.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('2') => {
                self.help_selected = (self.help_selected + 1).min(max_selected);
            }
            KeyCode::PageUp => {
                self.help_selected = self.help_selected.saturating_sub(HELP_PAGE_LINES);
            }
            KeyCode::PageDown => {
                self.help_selected = (self.help_selected + HELP_PAGE_LINES).min(max_selected);
            }
            KeyCode::Char('p') | KeyCode::Char('P')
                if key.modifiers.contains(KeyModifiers::ALT) =>
            {
                let _ = self.print_help();
            }
            _ => {}
        }
        // `TextWindowSelect` evaluates `InputDeltaY` first, then exits on
        // `InputShiftPressed` (`SRC/TXTWIND.PAS:288-291`, `362`).
        if is_text_window_shift_move(key) {
            self.mode = self.modal_return;
        }
        // `TextWindowSelect` redraws the title only when the selection changes;
        // the hint appears when the new line is a `!` link
        // (`SRC/TXTWIND.PAS:350-358`).
        if self.mode == Mode::HelpWindow && !opened_file && self.help_selected != previous_selected
        {
            self.help_hint_shown = self
                .help_lines
                .get(self.help_selected)
                .is_some_and(|line| line.starts_with('!'));
        }
        FlowAction::None
    }

    /// Follows the `!` link on the selected line (`TXTWIND.PAS:293-334`). A
    /// `-file` pointer opens another `.HLP` file; a plain pointer jumps to the
    /// first matching `:label`. Enter on a non-link closes the window.
    fn activate_help_line(&mut self) -> bool {
        let Some(line) = self.help_lines.get(self.help_selected) else {
            self.mode = self.modal_return;
            return false;
        };
        let Some(pointer) = line.strip_prefix('!') else {
            self.mode = self.modal_return;
            return false;
        };
        let pointer = pointer.split(';').next().unwrap_or("");
        // An empty pointer falls into the label branch as `:`, matching the
        // reference's empty `pointerStr` (`TXTWIND.PAS:293-334`).

        if let Some(pointer) = pointer.strip_prefix('-') {
            match crate::zztdat::load_linked_help_file(self.world_path.as_deref(), pointer) {
                Some((lines, filename)) => {
                    self.help_lines = lines;
                    self.help_filename = filename;
                    // `TextWindowOpenFile` calls `TextWindowInitState`, which
                    // resets `LinePos` to the first line (`TXTWIND.PAS:542`,
                    // `93-100`); the reference keeps that position after the
                    // link opens. The new file title is shown without a hint.
                    self.help_selected = 0;
                    self.help_hint_shown = false;
                    // A file link replaces the viewer contents in place; it does
                    // not run `TextWindowDrawClose`/`DrawOpen`
                    // (`SRC/TXTWIND.PAS:300-312`).
                    self.text_animator.borrow_mut().replace_in_place();
                }
                // `TextWindowOpenFile` plus the `LineCount = 0` exit in
                // `TextWindowSelect` closes the window.
                None => self.mode = self.modal_return,
            }
            return true;
        }

        match crate::engine::find_label_line(&self.help_lines, pointer) {
            Some(index) => self.help_selected = index,
            None => self.mode = self.modal_return,
        }
        false
    }

    /// Writes the current help file to `<stem>.TXT` beside the world using
    /// `TextWindowPrint`'s formatting (`TXTWIND.PAS:232-263`). The reference
    /// writes to the DOS printer device (`Lst`); the port uses a file.
    fn print_help(&self) -> Result<PathBuf, String> {
        let directory = crate::fsutil::asset_directory(self.world_path.as_deref());
        let stem = self
            .help_filename
            .rsplit_once('.')
            .map(|(stem, _)| stem)
            .filter(|stem| !stem.is_empty())
            .unwrap_or(&self.help_filename);
        let path = directory.join(format!("{stem}.TXT"));
        if print_target_is_source(&path, &self.help_filename) {
            return Err(format!("Refusing to overwrite {}", path.display()));
        }
        let text = format_print_text(&self.help_lines);
        crate::fsutil::write_atomic(&path, text.as_bytes()).map_err(|error| error.to_string())?;
        Ok(path)
    }

    fn close_save_prompt(&mut self) {
        self.save_first_key = false;
        self.save_error = None;
        self.mode = self.modal_return;
    }

    /// Reports the result of the terminal loop's `Engine::save_game` call.
    /// `GameWorldSave` shows no notice and returns to the play loop after a
    /// successful write (`SRC/GAME.PAS:815-826`); a write error calls
    /// `DisplayIOError` and then resumes play after the modal closes
    /// (`652-680`).
    pub fn note_save_result(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => {
                self.saved_game_name = self.save_name.clone();
                self.save_error = None;
                self.io_notice = None;
                self.mode = self.modal_return;
            }
            Err(_) => {
                // `WorldSave` calls `DisplayIOError` and then resumes play
                // (`SRC/GAME.PAS:763-801`, `652-680`). The modal is fixed text;
                // the port's error string has no DOS `IOResult` equivalent.
                self.save_error = None;
                self.io_notice = None;
                self.io_error_selected = 0;
                self.mode = Mode::IoError;
            }
        }
    }

    fn commit_name(&mut self) {
        if self
            .high_scores
            .insert(self.score, self.name.as_str())
            .is_some()
            && let Some(path) = &self.high_score_path
            && let Err(error) = self.high_scores.save(path)
        {
            // `HighScoresSave` calls `DisplayIOError` on a write failure
            // (`SRC/EDITOR.PAS:957-970`, `SRC/GAME.PAS:652-680`). The port
            // records the error for the menu's one-line notice instead of the
            // reference modal window (DIV-228).
            self.save_error = Some(format!("Could not save high scores: {error}"));
        }
    }
}

/// Whether a print target would overwrite the loaded viewer file. The
/// reference prints to the DOS `Lst` device, so no file is replaced; the port
/// refuses a self-overwrite so a `!-*FILE.TXT` link cannot destroy the world
/// asset (DIV-050).
pub(crate) fn print_target_is_source(target: &Path, loaded_filename: &str) -> bool {
    !loaded_filename.is_empty()
        && target
            .file_name()
            .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(loaded_filename))
}

/// Truncates decoded help lines to `TTextWindowLine`'s `string[50]` limit
/// (`TXTWIND.PAS:35`). CP437 decoding maps one byte to one character, so this
/// matches the reference's byte-length truncation.
fn truncate_help_lines(lines: Vec<String>) -> Vec<String> {
    lines
        .into_iter()
        .map(|line| crate::textfile::truncate_line(&line))
        .collect()
}

/// Formats help text for `Alt-P` (`TextWindowPrint`, `TXTWIND.PAS:232-263`):
/// `$` headings are centered within 80 columns, `!`/`:` lines keep only the text
/// after the first `;`, and other lines get a ten-space indent. The reference
/// appends the `OrderPrintId` registration line for `ORDER.HLP`; the port does
/// not retain that string.
pub(crate) fn format_print_text(lines: &[String]) -> String {
    let mut output = String::new();
    for line in lines {
        let formatted = if line.is_empty() {
            String::new()
        } else {
            match line.chars().next() {
                Some('$') => {
                    let text = line.chars().skip(1).collect::<String>();
                    let padding = 80usize.saturating_sub(text.chars().count()) / 2;
                    format!("{}{}", " ".repeat(padding), text)
                }
                Some('!' | ':') => line
                    .split_once(';')
                    .map(|(_, rest)| rest.to_string())
                    .unwrap_or_default(),
                _ => format!("          {line}"),
            }
        };
        output.push_str(&formatted);
        output.push_str("\r\n");
    }
    // The reference ends the printout with a form feed (`TXTWIND.PAS:261`).
    output.push('\x0C');
    output
}

#[cfg(test)]
mod tests;
