//! Terminal frontend: title/monitor menu, 60x25 board rendering, 20-column
//! sidebar, and input.
//!
//! The TUI is a thin adapter over the engine. The title menu owns world/saved
//! game selection, while play mode reads keys, translates them into player
//! movement, advances the engine on a tick, and renders the current board.

pub mod config;
pub(crate) mod cp437;
mod cycle;
mod draw;
pub mod game_flow;
pub(crate) mod held_keys;
pub mod high_scores;
pub mod input;
pub(crate) mod io_error;
pub mod loading;
pub mod menu;
pub mod render;
pub mod save_game;
pub mod text_window;
pub mod transition;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;

use crate::audio::{AudioError, PitchPlayer};
use crate::engine::{Engine, EngineError};
use crate::frontend::{FrontendBackend, FrontendEvent, FrontendSession};
use crate::gamepad::GamepadContext;
use crate::gui::WindowHandle;
use crate::prefs;
use crate::session::SessionState;
use crate::sound::{Sequencer, SoundQueue, SoundQueueOutput, SoundStep};
use crate::timing::{
    BoardClock, PAUSE_BLINK_HUNDREDTHS, PIT_TICK, PIT_TICK_MICROS, TickTimeCounter,
};
use crate::world::{WorldError, parse_world_title_only, parse_world_with_progress};

use self::cp437::cp437_char;
use self::cycle::{
    LoopOptions, PlayContext, buffer_animation_key, consume_buffered_key, cycle_key,
    discard_resize_time, drain_monitor_cues, drain_one_paused_or_modal_key, finish_modal_if_closed,
    finish_title_modal_key, handle_menu_key, handle_monitor_command, handle_play_key,
    handle_text_window_key, held_repeat_allowed, monitor_ticks, note_terminal_event,
    resume_after_text_window, run_paused_cycle_boundary, startup_phase_ready,
    step_play_cycle_with_key, sync_play_state, take_startup_about, ticks_frozen,
};
#[cfg(test)]
use self::cycle::{
    MonitorTransition, apply_clone_movement_blips, apply_loaded_engine, apply_player_key_requests,
    cycle_blocks_tick, cycle_key_at, is_monitor_command_key, monitor_transition, start_play,
};
pub use self::cycle::{apply_play_key, step_dos_tick, step_trace_tick};
pub(crate) use self::draw::draw_too_small;
use self::draw::{DrawFlags, draw};
use self::game_flow::{GameFlow, Mode};
#[cfg(test)]
use self::held_keys::HeldKeyPolling;
use self::held_keys::HeldKeys;
use self::menu::{MenuMode, TitleMenu};
pub use self::render::VideoMode;
use self::render::{BoardSnapshot, RenderOptions, ScreenBuffer};

/// The reference text screen is 80x25; the port renders a 60x25 board plus a
/// 20-column sidebar (`GAME.PAS`, ADR 0007).
pub const MIN_TERMINAL_WIDTH: u16 = 80;
pub const MIN_TERMINAL_HEIGHT: u16 = 25;
/// CGA blink is about 1.875 Hz, so the software approximation toggles every
/// 267 ms (one half of the ~533 ms blink period).
const BLINK_TOGGLE_MS: u64 = 267;

/// Whether the terminal is large enough for the fixed 80x25 layout.
pub(crate) fn terminal_fits(width: u16, height: u16) -> bool {
    width >= MIN_TERMINAL_WIDTH && height >= MIN_TERMINAL_HEIGHT
}

/// `Ctrl-C` is a port convenience for a clean quit; the reference uses `Q`/Esc.
fn is_ctrl_c(key: &KeyEvent) -> bool {
    matches!(key.code, KeyCode::Char('c') | KeyCode::Char('C'))
        && key.modifiers.contains(KeyModifiers::CONTROL)
}

#[derive(Debug, thiserror::Error)]
pub enum TuiError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Engine(#[from] EngineError),
    #[error(transparent)]
    World(#[from] WorldError),
}

/// What the terminal loop wants the caller to do after restoring the terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuiOutcome {
    /// Quit the application (`Quit ZZT?` in the monitor menu).
    Quit,
    /// The startup configuration/About phase ended; the caller loads the
    /// startup world and re-enters the title loop (`SRC/GAME.PAS:1488-1497`).
    StartupReady { video_mode: VideoMode },
    /// Open the editor for this world, then re-enter the menu. The session
    /// video mode is carried across the handoff (ADR 0030), and the
    /// process-global `SoundEnabled` (`SRC/SOUNDS.PAS:35`) carries the `B`
    /// toggle into the editor's `PauseOnError` gate (DIV-034).
    Edit {
        /// The current world path, or `None` for the blank `WorldCreate`
        /// fallback/editor world.
        path: Option<PathBuf>,
        video_mode: VideoMode,
        sound_enabled: bool,
    },
}

/// The current top-level screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Screen {
    Menu,
    Play,
}

/// Session-level TUI options from startup (`zzt.cfg` and the CLI).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionOptions {
    /// Whether `zzt.cfg` allows the editor (`SRC/ZZT.PAS:73-76`).
    pub editor_enabled: bool,
    /// Whether `zzt.cfg` supplied a registration name; it selects the
    /// configuration banner (`SRC/ZZT.PAS:95-98`).
    pub registered: bool,
    /// Open the `Game Configuration` screen before the menu or play
    /// (`--configure`).
    pub configure_first: bool,
    /// Show the reference startup About screen (`JustStarted`,
    /// `SRC/GAME.PAS:1488-1489`) before the first title/monitor frame. The
    /// binary sets this only for the process's first TUI session, so returning
    /// from the editor does not repeat it.
    pub startup_about: bool,
    /// End the startup session after `JustStarted`/About closes so the caller
    /// can load the startup world (`SRC/GAME.PAS:1488-1497`, ADR 0065/DIV-065).
    pub startup_phase: bool,
    /// The session video mode; it survives menu/play transitions and editor
    /// handoffs (ADR 0030).
    pub video_mode: VideoMode,
}

impl Default for SessionOptions {
    fn default() -> Self {
        Self {
            editor_enabled: true,
            registered: false,
            configure_first: false,
            startup_about: false,
            startup_phase: false,
            video_mode: VideoMode::Color,
        }
    }
}

/// Debug-only manual check for the terminal restore path.
///
/// Set `ZZT_FORCE_PANIC=1` in a debug build. The panic fires after the
/// `TerminalGuard` is active and the alternate screen/keyboard flags are set,
/// so `Drop` must restore raw mode, the alternate screen, the cursor, and the
/// kitty/focus flags. Release builds ignore the variable.
pub(crate) fn force_panic_if_requested() {
    #[cfg(debug_assertions)]
    if std::env::var_os("ZZT_FORCE_PANIC").is_some() {
        panic!("forced-panic restore test (ZZT_FORCE_PANIC)");
    }
}

/// Transient play UI state. Engine messages are rendered from
/// `Board.Info.Message` and the message-timer stat, so this only consumes the
/// notification log to keep it bounded.
struct DisplayState;

impl DisplayState {
    fn new() -> Self {
        Self
    }

    fn drain(&mut self, engine: &mut Engine) {
        engine.state_mut().messages.clear();
    }

    fn clear(&mut self) {}
}

/// Pitched output with a permanent terminal-bell fallback for this session.
///
/// With a real device the game's program lives in the `cpal` callback, which
/// advances it on the independent PIT clock. Without a device the same
/// [`Sequencer`] runs in the TUI loop at the same 54.925 ms unit, so `#PLAY`
/// music still keeps its reference tempo (only pitch is lost).
struct PlayAudio {
    player: Option<PitchPlayer>,
    /// Set when initialization, playback, or a stream error forces the bell.
    bell_only: bool,
    /// The reference `SoundTimerHandler` fallback when no device is available.
    bell: Sequencer,
    bell_anchor: Instant,
    bell_paused: bool,
    /// The reference `SoundEnabled` global (`SRC/SOUNDS.PAS:35`).
    enabled: bool,
    /// Generation and priority of the active program so a mid-song `append`
    /// fallback to the bell sequencer preserves `SoundQueue`'s generation
    /// instead of leaving it at `0`.
    current_generation: u32,
    current_priority: i32,
}

impl PlayAudio {
    fn new() -> Self {
        Self::from_result(PitchPlayer::new())
    }

    fn bell_only() -> Self {
        Self {
            player: None,
            bell_only: true,
            bell: Sequencer::default(),
            bell_anchor: Instant::now(),
            bell_paused: false,
            enabled: true,
            current_generation: 0,
            current_priority: -1,
        }
    }

    fn from_result(result: Result<PitchPlayer, AudioError>) -> Self {
        let (player, bell_only) = match result {
            Ok(player) => (Some(player), false),
            Err(_) => (None, true),
        };
        Self {
            player,
            bell_only,
            bell: Sequencer::default(),
            bell_anchor: Instant::now(),
            bell_paused: false,
            enabled: true,
            current_generation: 0,
            current_priority: -1,
        }
    }

    fn null() -> Self {
        Self {
            player: Some(PitchPlayer::null()),
            bell_only: false,
            bell: Sequencer::default(),
            bell_anchor: Instant::now(),
            bell_paused: false,
            enabled: true,
            current_generation: 0,
            current_priority: -1,
        }
    }

    /// Switches to the bell fallback after a device or playback failure.
    fn switch_to_bell(&mut self) {
        self.player = None;
        self.bell_only = true;
        self.bell.clear();
        self.bell_anchor = Instant::now();
    }

    /// Plays the direct 110 Hz movement blip (`SRC/ELEMENTS.PAS:1394`). The
    /// blip has no bell fallback; a BEL would be much louder than the reference
    /// click.
    fn play_blip(&mut self) {
        if self.bell_only {
            return;
        }
        let Some(player) = self.player.as_mut() else {
            self.bell_only = true;
            return;
        };
        if player.play_blip().is_err() || player.is_failed() {
            self.switch_to_bell();
        }
    }

    /// Mirrors the reference `SoundEnabled` global.
    fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if let Some(player) = self.player.as_mut() {
            player.set_enabled(enabled);
        }
        if !enabled {
            self.bell.clear();
        }
    }

    fn set_paused(&mut self, paused: bool) {
        if let Some(player) = self.player.as_mut() {
            player.set_paused(paused);
        }
        self.bell_paused = paused;
    }

    /// Silences the direct step and drops it.
    fn clear(&mut self) {
        if let Some(player) = self.player.as_mut() {
            player.clear();
        }
        self.bell.clear();
    }

    /// Advances the bell fallback by the elapsed PIT ticks and returns whether
    /// the terminal bell should ring for a non-rest step.
    fn advance_bell(&mut self, now: Instant) -> bool {
        if !self.enabled {
            self.bell.clear();
            return false;
        }
        if self.bell_paused {
            // Do not accumulate paused time; the fallback resumes at the next
            // PIT unit instead of fast-forwarding through the program.
            self.bell_anchor = now;
            return false;
        }
        if !self.bell_only {
            return false;
        }
        let elapsed = now.saturating_duration_since(self.bell_anchor);
        let units = (elapsed.as_micros() / u128::from(PIT_TICK_MICROS)) as u32;
        if units == 0 {
            return false;
        }
        self.bell_anchor += Duration::from_micros(u64::from(units) * PIT_TICK_MICROS);

        let mut ring = false;
        for _ in 0..units {
            if let Some(step) = self.bell.tick()
                && step.rings_bell()
            {
                ring = true;
            }
        }
        ring
    }

    /// How long the loop may wait before the next bell unit is due. Returns
    /// `Duration::MAX` when the bell fallback is not driving playback.
    fn bell_timeout(&self, now: Instant) -> Duration {
        if !self.bell_only || self.bell_paused || !self.bell.is_playing() {
            return Duration::MAX;
        }
        let elapsed = now.saturating_duration_since(self.bell_anchor);
        PIT_TICK.saturating_sub(elapsed)
    }
}

impl SoundQueueOutput for PlayAudio {
    fn replace(&mut self, generation: u32, priority: i32, steps: &[SoundStep]) {
        self.current_generation = generation;
        self.current_priority = priority;
        if let Some(player) = self.player.as_mut() {
            player.replace(generation, priority, steps);
            if player.is_failed() {
                // Replay the request that triggered the failure on the bell;
                // switching sinks must not lose it.
                self.switch_to_bell();
                self.bell.replace(generation, priority, steps);
                self.bell_anchor = Instant::now();
            }
        } else {
            self.bell.replace(generation, priority, steps);
            self.bell_anchor = Instant::now();
        }
    }

    fn append(&mut self, steps: &[SoundStep]) {
        if let Some(player) = self.player.as_mut() {
            player.append(steps);
            if player.is_failed() {
                // Sync the bell sequencer's generation and anchor when falling
                // back mid-song so `position_for` matches `SoundQueue`.
                self.switch_to_bell();
                self.bell
                    .replace(self.current_generation, self.current_priority, steps);
                self.bell_anchor = Instant::now();
            }
        } else {
            self.bell.append(steps);
        }
    }

    fn clear_program(&mut self) {
        self.current_generation = 0;
        self.current_priority = -1;
        if let Some(player) = self.player.as_mut() {
            player.clear_program();
            if player.is_failed() {
                self.switch_to_bell();
            }
        }
        self.bell.clear();
    }

    fn is_playing(&self) -> bool {
        match self.player.as_ref() {
            Some(player) => player.is_playing(),
            None => self.bell.is_playing(),
        }
    }

    fn position_for(&self, generation: u32) -> usize {
        match self.player.as_ref() {
            Some(player) => player.position_for(generation),
            None => {
                if self.bell.generation() == generation {
                    self.bell.started()
                } else {
                    0
                }
            }
        }
    }
}

/// Display and sound state shared by the play loop and its key handler.
struct PlayUi {
    display: DisplayState,
    sound: SoundQueue,
    audio: PlayAudio,
    /// Whether the real audio device has been opened for this TUI session.
    audio_opened: bool,
    /// Carried from `SessionState` across TUI/editor handoffs so a failed audio
    /// device is probed at most once per process (ADR 0064).
    audio_probe_failed: bool,
    /// True during the pre-`TransitionDrawBoardChange` `JustStarted` startup
    /// phase (`SRC/GAME.PAS:1485-1498`), where the 60x25 board region stays on
    /// `VideoInstall(80, Blue)`'s solid-blue backdrop and sidebar row 5 omits
    /// `Pick a command:`.
    startup_phase: bool,
    /// Whether `drain` consumes `engine.state_mut().sounds`. Production play
    /// drains sounds into `self.sound`; `step_trace_tick` leaves them on the
    /// engine so trace assertions can inspect queued sound requests.
    drain_sounds: bool,
    /// The persistent 80x25 base-screen buffer (ADR 0061, ADR 0062). It is
    /// rebuilt at transitions and receives recorded base-screen writes.
    screen: ScreenBuffer,
    /// The reference text-window region saved at open (`TextWindowDrawOpen`,
    /// `SRC/TXTWIND.PAS:108-127`, save at `114`: rows 3-21 x columns 5-54) and
    /// restored at close (`TextWindowDrawClose`, `129-145`, restore at
    /// `139-142`). The sidebar and message row are outside it (ADR 0062).
    text_window_board: Option<BoardSnapshot>,
}

impl PlayUi {
    #[cfg(test)]
    fn new() -> Self {
        Self::with_audio_probe_failed(false)
    }

    fn with_audio_probe_failed(audio_probe_failed: bool) -> Self {
        Self {
            display: DisplayState::new(),
            sound: SoundQueue::default(),
            // The play loop opens the real device when play starts; unit tests
            // keep this null.
            audio: PlayAudio::null(),
            audio_opened: false,
            audio_probe_failed,
            startup_phase: false,
            drain_sounds: true,
            screen: ScreenBuffer::new(),
            text_window_board: None,
        }
    }

    pub(super) fn from_screen(
        screen: ScreenBuffer,
        text_window_board: Option<BoardSnapshot>,
    ) -> Self {
        let mut ui = Self::with_audio_probe_failed(false);
        ui.drain_sounds = false;
        ui.screen = screen;
        ui.text_window_board = text_window_board;
        ui
    }

    pub(super) fn into_screen(self) -> (ScreenBuffer, Option<BoardSnapshot>) {
        (self.screen, self.text_window_board)
    }

    /// Opens the default audio device once per process, when play starts.
    /// If an earlier probe in this process already failed (carried in
    /// `SessionState`), skips the device probe and selects the bell
    /// fallback directly.
    fn open_audio(&mut self) {
        self.audio_opened = true;
        if self.audio_probe_failed {
            self.audio = PlayAudio::bell_only();
            return;
        }
        self.audio = PlayAudio::new();
        if self.audio.bell_only {
            self.audio_probe_failed = true;
        }
    }

    /// Opens the audio device on the first play tick or monitor cue, not at menu
    /// startup, so a silent menu does not touch the audio backend.
    fn ensure_audio(&mut self) {
        if !self.audio_opened {
            self.open_audio();
        }
    }

    fn audio_probe_failed(&self) -> bool {
        self.audio_probe_failed || self.audio.bell_only
    }

    /// Moves engine messages, texts, and sound requests into the local state.
    /// The reference `SoundQueue` rules are applied immediately; the callback's
    /// PIT clock owns playback timing.
    fn drain(&mut self, engine: &mut Engine) {
        self.display.drain(engine);
        let events = engine.take_screen_events();
        if engine.text_window().is_none() && self.text_window_board.is_some() {
            // `TextWindowDrawClose` restores the saved rows before any
            // post-window draws apply (`SRC/TXTWIND.PAS:129-145`,
            // `SRC/OOP.PAS:844-860`), so restore before applying events if the
            // engine window closed before `sync_text_window` ran.
            self.restore_text_window_board();
        }
        if self.text_window_board.is_some() {
            // The text window owns the screen. The reference restores the rows
            // saved at open when it closes (`SRC/TXTWIND.PAS:139-142`), so a
            // write under the overlay does not reach the screen buffer.
        } else {
            for event in events {
                self.screen.apply(event);
            }
        }
        if self.drain_sounds {
            for request in std::mem::take(&mut engine.state_mut().sounds) {
                self.sound.enqueue(&request, &mut self.audio);
            }
        }
    }

    /// Saves or restores the board behind a text window. `TextWindowDrawOpen`
    /// saves the screen rows before drawing the frame (`SRC/TXTWIND.PAS:108-127`,
    /// save at `114`); `TextWindowDrawClose` restores them (`129-145`, restore at
    /// `139-142`). The port snapshots the reference region and restores it before
    /// the interrupted cycle resumes (ADR 0061, ADR 0062).
    fn sync_text_window(&mut self, engine: &Engine) {
        if engine.text_window().is_some() {
            if self.text_window_board.is_none() {
                self.text_window_board = Some(self.screen.save_board());
            }
        } else {
            self.restore_text_window_board();
        }
    }

    /// Restores the board saved at text-window open and clears the snapshot.
    /// The reference runs this in `TextWindowDrawClose` before `OopSend` and the
    /// `StartParsing` continuation (`SRC/OOP.PAS:844-849`), so a label's draws
    /// land on the restored screen.
    fn restore_text_window_board(&mut self) {
        if let Some(saved) = self.text_window_board.take() {
            self.screen.restore_board(&saved);
        }
    }

    /// Rebuilds the 80x25 base screen from live state, as the reference
    /// redraws a board on load/transition (`SRC/GAME.PAS:401-425`,
    /// `1503-1506`; ADR 0062). The sidebar uses the play layout in play mode
    /// and the monitor layout on the title/monitor screen
    /// (`SRC/GAME.PAS:1420-1482`). Any pending screen writes are dropped: the
    /// rebuild supersedes them.
    /// Redraws only the board cells on an intra-play board change while keeping
    /// the existing sidebar (and any stale trailing `$1E` cells from earlier
    /// `GameUpdateSidebar` writes) intact (`SRC/ELEMENTS.PAS:1250-1253`,
    /// `SRC/GAME.PAS:1318`). Any pending sidebar writes (such as
    /// `BoardEnter`'s `GameUpdateSidebar`) are still applied.
    fn rebuild_board_only(&mut self, engine: &mut Engine, sound_enabled: bool) {
        engine.set_sound_enabled(sound_enabled);
        let events = engine.take_screen_events();
        for event in events {
            if usize::from(event.x) >= render::BOARD_WIDTH {
                self.screen.apply(event);
            }
        }
        self.text_window_board = None;
        self.screen.rebuild_board_from(engine);
    }

    fn rebuild_screen(
        &mut self,
        engine: &mut Engine,
        screen: Screen,
        menu: &TitleMenu,
        sound_enabled: bool,
    ) {
        // Mirror the reference `SoundEnabled` global into the engine so
        // `GameUpdateSidebar` snapshots record the correct sound row
        // (`SRC/SOUNDS.PAS:348`, `SRC/GAME.PAS:1137-1140`).
        engine.set_sound_enabled(sound_enabled);
        engine.state_mut().clear_screen_events();
        self.text_window_board = None;
        match screen {
            Screen::Menu if self.startup_phase => {
                self.screen.rebuild_from_startup(menu);
            }
            Screen::Menu => {
                self.screen
                    .rebuild_from_monitor_with_sound(engine, menu, sound_enabled)
            }
            Screen::Play => self.screen.rebuild_from_with_sound(engine, sound_enabled),
        }
    }

    fn clear(&mut self) {
        self.display.clear();
        self.sound.clear(&mut self.audio);
        self.sound.reset_block_queueing();
        self.audio.clear();
        self.text_window_board = None;
    }
}

/// Runs the terminal frontend directly in play mode. High scores are not
/// persisted because there is no world path; use `run_world` for the menu.
pub fn run(engine: Engine) -> Result<TuiOutcome, TuiError> {
    let mut tick_counter = TickTimeCounter::stale(Instant::now());
    let mut session = SessionState::new(engine);
    run_inner(
        &mut session,
        None,
        false,
        SessionOptions::default(),
        &mut tick_counter,
        None,
    )
}

/// Runs the terminal frontend with the title menu and resolves `<world>.HI`
/// beside `world_path`.
pub fn run_world(engine: Engine, world_path: &Path) -> Result<TuiOutcome, TuiError> {
    let mut tick_counter = TickTimeCounter::stale(Instant::now());
    let mut session = SessionState::new(engine);
    run_inner(
        &mut session,
        Some(world_path),
        true,
        SessionOptions::default(),
        &mut tick_counter,
        None,
    )
}

/// Runs the title menu with the editor option gated by `zzt.cfg`
/// (`EditorEnabled`, `SRC/ZZT.PAS:62-76`).
pub fn run_world_with_editor(
    engine: Engine,
    world_path: &Path,
    editor_enabled: bool,
) -> Result<TuiOutcome, TuiError> {
    run_world_with_options(
        engine,
        world_path,
        SessionOptions {
            editor_enabled,
            ..SessionOptions::default()
        },
    )
}

/// Runs the title menu with startup options; `--configure` starts on the
/// `Game Configuration` screen before the menu (ADR 0030).
pub fn run_world_with_options(
    engine: Engine,
    world_path: &Path,
    options: SessionOptions,
) -> Result<TuiOutcome, TuiError> {
    let mut tick_counter = TickTimeCounter::stale(Instant::now());
    let mut session = SessionState::new(engine);
    run_inner(
        &mut session,
        Some(world_path),
        true,
        options,
        &mut tick_counter,
        None,
    )
}

/// Runs the title menu with startup options on an existing foreground
/// `TickTimeCounter`. The reference keeps one global counter across the play
/// loop, the monitor loop, and `EditorLoop` (`SRC/GAMEVARS.PAS:194`,
/// `SRC/EDITOR.PAS:651`), so the process main loop owns the counter and passes
/// it to every session. See ADR 0054 (amended).
pub fn run_world_with_options_and_counter(
    engine: Engine,
    world_path: &Path,
    options: SessionOptions,
    tick_counter: &mut TickTimeCounter,
) -> Result<TuiOutcome, TuiError> {
    let mut session = SessionState::new(engine);
    run_inner(
        &mut session,
        Some(world_path),
        true,
        options,
        tick_counter,
        None,
    )
}

/// Runs the title menu or direct play on a process session that is carried
/// across every TUI/editor handoff (ADR 0064). `world_path` is `None` when the
/// editor refused the live world and left a blank `WorldCreate` world.
pub fn run_session_with_options_and_counter(
    session: &mut SessionState,
    world_path: Option<&Path>,
    start_in_menu: bool,
    options: SessionOptions,
    tick_counter: &mut TickTimeCounter,
) -> Result<TuiOutcome, TuiError> {
    run_inner(
        session,
        world_path,
        start_in_menu,
        options,
        tick_counter,
        None,
    )
}

/// Runs the title menu or direct play inside a native graphical window
/// (ADR 0069), or in the terminal when `window` is `None`.
pub fn run_session_with_window(
    session: &mut SessionState,
    world_path: Option<&Path>,
    start_in_menu: bool,
    options: SessionOptions,
    tick_counter: &mut TickTimeCounter,
    window: Option<&WindowHandle>,
) -> Result<TuiOutcome, TuiError> {
    run_inner(
        session,
        world_path,
        start_in_menu,
        options,
        tick_counter,
        window,
    )
}

/// Runs the terminal frontend directly in play mode (`--play`).
pub fn run_world_playing(engine: Engine, world_path: &Path) -> Result<TuiOutcome, TuiError> {
    let mut tick_counter = TickTimeCounter::stale(Instant::now());
    let mut session = SessionState::new(engine);
    run_inner(
        &mut session,
        Some(world_path),
        false,
        SessionOptions::default(),
        &mut tick_counter,
        None,
    )
}

/// Runs direct play with the editor option gated by `zzt.cfg`; the title menu
/// is still reachable after the game ends.
pub fn run_world_playing_with_editor(
    engine: Engine,
    world_path: &Path,
    editor_enabled: bool,
) -> Result<TuiOutcome, TuiError> {
    run_world_playing_with_options(
        engine,
        world_path,
        SessionOptions {
            editor_enabled,
            ..SessionOptions::default()
        },
    )
}

/// Runs direct play with startup options.
pub fn run_world_playing_with_options(
    engine: Engine,
    world_path: &Path,
    options: SessionOptions,
) -> Result<TuiOutcome, TuiError> {
    let mut tick_counter = TickTimeCounter::stale(Instant::now());
    let mut session = SessionState::new(engine);
    run_inner(
        &mut session,
        Some(world_path),
        false,
        options,
        &mut tick_counter,
        None,
    )
}

/// Runs direct play with startup options on an existing foreground
/// `TickTimeCounter` (ADR 0054, amended).
pub fn run_world_playing_with_options_and_counter(
    engine: Engine,
    world_path: &Path,
    options: SessionOptions,
    tick_counter: &mut TickTimeCounter,
) -> Result<TuiOutcome, TuiError> {
    let mut session = SessionState::new(engine);
    run_inner(
        &mut session,
        Some(world_path),
        false,
        options,
        tick_counter,
        None,
    )
}

/// The initial top-level screen: `--configure` shows the configuration screen
/// before the menu or play (`SRC/ZZT.PAS:154-155`).
fn initial_screen(start_in_menu: bool, configure_first: bool) -> Screen {
    if start_in_menu || configure_first {
        Screen::Menu
    } else {
        Screen::Play
    }
}

/// A direct-play launch (`--play` or a `.SAV`) with `--configure` shows the
/// configuration screen first and then starts play without entering the
/// monitor menu. Menu launches stay in the menu after configuration.
fn configure_then_play(start_in_menu: bool, configure_first: bool) -> bool {
    configure_first && !start_in_menu
}

/// Whether a configure-before-play launch should leave the configuration screen
/// for play after Accept/Cancel. The configuration screen only returns to
/// `Monitor`; other modes must not accidentally start play.
fn start_play_after_configuration(configure_before_play: bool, menu_mode: MenuMode) -> bool {
    configure_before_play && menu_mode == MenuMode::Monitor
}

fn run_inner(
    session: &mut SessionState,
    world_path: Option<&Path>,
    start_in_menu: bool,
    options: SessionOptions,
    tick_counter: &mut TickTimeCounter,
    window: Option<&WindowHandle>,
) -> Result<TuiOutcome, TuiError> {
    let world_name = world_name(session.engine());
    let return_board = session.engine().info().current_board;
    let mut flow = GameFlow::new(
        world_path,
        world_name.clone(),
        session.engine().info().score,
    );
    // `SavedGameFileName` and `SoundEnabled` are process globals
    // (`SRC/ZZT.PAS:168`, `SRC/SOUNDS.PAS:348`), carried by the session.
    flow.set_saved_game_name(session.saved_game_name().to_string());
    flow.set_sound_enabled(session.sound_enabled());
    let mut menu = TitleMenu::new(world_path, world_name, return_board);
    menu.set_speed(session.tick_speed());
    menu.set_editor_enabled(options.editor_enabled);
    menu.set_registered(options.registered);
    menu.set_video_mode(options.video_mode);
    menu.set_controller_selection(session.controller_selection());
    if let Some(handle) = window {
        menu.set_display_prefs(handle.display_prefs());
    }
    let configure_before_play = configure_then_play(start_in_menu, options.configure_first);
    let mut screen = initial_screen(start_in_menu, options.configure_first);
    let mut current_world_path = world_path.map(Path::to_path_buf);
    // The reference `GameTitleLoop` sets `JustStarted` and shows About on the
    // first `GamePlayLoop` entry (`SRC/GAME.PAS:1616`, `1488-1489`). The binary
    // requests it only for the first session; direct-play launches skip the
    // title loop entirely (DIV-064).
    let startup_about = start_in_menu && options.startup_about;

    if screen == Screen::Play {
        // Direct `--play`/`.SAV` launches bypass `start_play`, so apply the
        // reference `TickSpeed * 2` mapping here (`GAME.PAS:1511`) and the
        // `GamePlayLoop` tick randomization (`1515`, DIV-104).
        session.engine_mut().set_tick_speed(menu.speed());
        session.engine_mut().randomize_tick();
        // A directly launched `.SAV` enters paused (`SRC/GAME.PAS:1678-1682`,
        // ADR 0064); the reference `R` path always sets `GamePaused := true`.
        if direct_play_starts_paused(world_path) {
            flow.begin_paused();
            session.engine_mut().begin_paused();
        }
    }

    if screen == Screen::Menu && !configure_before_play && !options.startup_phase {
        session.engine_mut().enter_monitor();
    }
    if options.configure_first {
        // The reference runs `GameConfigure` before `ParseArguments`
        // (`SRC/ZZT.PAS:154-155`); the port exposes it through `--configure`
        // and runs it at startup.
        if let Some(handle) = window {
            menu.open_configure_graphical(handle.display_prefs());
        } else {
            menu.open_configure();
        }
    }

    let (mut frontend, polling) = FrontendSession::open(window, true, true)?;
    frontend.set_controller_selection(session.controller_selection());
    frontend.set_gamepad_config_monochrome(menu.video_mode() == VideoMode::Monochrome);
    if options.configure_first {
        menu.sync_controllers(frontend.connected_controllers());
    }
    let mut held_keys = HeldKeys::new(polling);

    // Debug-only terminal restore check; no-op unless
    // `ZZT_FORCE_PANIC` is set in a debug build.
    force_panic_if_requested();

    let mut audio_probe_failed = session.audio_probe_failed();
    let result = run_loop(
        &mut frontend,
        session.engine_mut(),
        &mut flow,
        &mut menu,
        &mut screen,
        &mut current_world_path,
        LoopOptions {
            configure_before_play,
            startup_about,
            startup_phase: options.startup_phase,
            tick_counter,
            held_keys: &mut held_keys,
            audio_probe_failed: &mut audio_probe_failed,
        },
    );
    session.set_audio_probe_failed(audio_probe_failed);
    session.set_controller_selection(menu.controller_selection());
    if matches!(result, Ok(TuiOutcome::Edit { .. })) {
        session.capture_from_tui(&flow, &menu);
    }

    // Restore terminal state when running in `--tui` mode. Graphical mode keeps
    // the persistent OS window open across handoffs.
    let restore_result = frontend.restore();
    match result {
        Err(error) => Err(error),
        Ok(outcome) => {
            restore_result?;
            Ok(outcome)
        }
    }
}

/// Decodes the world name from the CP437 Pascal string.
fn world_name(engine: &Engine) -> String {
    engine
        .info()
        .name
        .as_bytes()
        .iter()
        .map(|&byte| cp437_char(byte))
        .collect()
}

fn load_engine(path: &Path) -> Result<Engine, TuiError> {
    // Menu loads build `.ZZT` engines without the initial dark-room hint;
    // `BoardEnter`/`begin_play` shows it when play starts (ADR 0063).
    load_engine_with_options(path, |_| {}, false)
}

/// Loads a `.ZZT` world or `.SAV` saved game, invoking `on_board` once per
/// board before that board is parsed (`WorldLoad`'s `SidebarAnimateLoading`,
/// `SRC/GAME.PAS:743-748`). Startup/direct-play and tests use this wrapper with
/// the initial hint; menu loads use [`load_engine_with_options`] without it.
fn load_engine_with_progress(path: &Path, on_board: impl FnMut(usize)) -> Result<Engine, TuiError> {
    load_engine_with_options(path, on_board, true)
}

/// Loads a startup `.ZZT` title-only (`WorldLoad(..., true)`,
/// `SRC/GAME.PAS:737-752`): only board 0 is read and the engine gets
/// `IsSave = true`/`CurrentBoard = 0`, so the first `P` reloads the full world
/// (`1636-1638`, ADR 0065). A `.SAV` stays a full restore.
fn load_engine_title_only_with_progress(
    path: &Path,
    mut on_board: impl FnMut(usize),
) -> Result<Engine, TuiError> {
    if is_saved_game(path) {
        return load_engine_with_options(path, on_board, false);
    }
    on_board(0);
    let data = fs::read(path)?;
    let world = parse_world_title_only(&data)?;
    Ok(Engine::new_title_only(&world)?)
}

/// Loads a `.ZZT` world or `.SAV` saved game. `show_initial_hint` applies to
/// `.ZZT`; a `.SAV` restore never shows the dark-room hint (ADR 0063).
fn load_engine_with_options(
    path: &Path,
    mut on_board: impl FnMut(usize),
    show_initial_hint: bool,
) -> Result<Engine, TuiError> {
    if is_saved_game(path) {
        return Ok(Engine::load_game_with_progress(path, on_board)?);
    }
    let data = fs::read(path)?;
    let world = parse_world_with_progress(&data, &mut on_board)?;
    if show_initial_hint {
        Ok(Engine::new(&world)?)
    } else {
        Ok(Engine::new_without_initial_hint(&world)?)
    }
}

/// Loads a world or saved game behind the reference loading indicator. Used by
/// startup, menu Play/restore/picker, and editor `L` loads (DIV-109).
fn load_engine_animated(
    terminal: Option<&mut Terminal<FrontendBackend>>,
    path: &Path,
    options: RenderOptions,
) -> Result<Engine, TuiError> {
    match terminal {
        Some(terminal) => loading::run_loading(terminal, options, |on_board| {
            load_engine_with_options(path, |_| on_board(), false)
        }),
        None => load_engine(path),
    }
}

/// Loads a startup world after opening a terminal so the reference
/// `Loading.....` indicator is visible. Startup uses the title-only load
/// (`WorldLoad(..., true)`, `SRC/GAME.PAS:737-752`, ADR 0065); the first `P`
/// reloads the full world.
pub fn load_world_with_indicator(path: &Path, options: RenderOptions) -> Result<Engine, TuiError> {
    load_world_with_indicator_and(path, options, true, None, None)
}

/// Loads a startup world inside the graphical window (ADR 0069), or the
/// terminal when `window` is `None`.
pub fn load_world_in_window(
    path: &Path,
    options: RenderOptions,
    window: Option<&WindowHandle>,
) -> Result<Engine, TuiError> {
    load_world_with_indicator_and(path, options, true, None, window)
}

/// Loads a direct-play world fully behind the reference loading indicator.
/// `--play` is a port extension and bypasses the startup title-only load.
pub fn load_world_full_with_indicator(
    path: &Path,
    options: RenderOptions,
) -> Result<Engine, TuiError> {
    load_world_with_indicator_and(path, options, false, None, None)
}

/// Loads a direct-play world fully inside the graphical window (ADR 0069), or
/// the terminal when `window` is `None`.
pub fn load_world_full_in_window(
    path: &Path,
    options: RenderOptions,
    window: Option<&WindowHandle>,
) -> Result<Engine, TuiError> {
    load_world_full_on_board_in_window(path, options, None, window)
}

/// Loads a direct-play world fully inside the graphical window or terminal,
/// optionally overriding the starting board index before `Engine` construction
/// so the unvisited default board is never touched (`--board <n>`, ADR 0070).
pub fn load_world_full_on_board_in_window(
    path: &Path,
    options: RenderOptions,
    board_override: Option<i16>,
    window: Option<&WindowHandle>,
) -> Result<Engine, TuiError> {
    load_world_with_indicator_and(path, options, false, board_override, window)
}

fn load_world_with_indicator_and(
    path: &Path,
    options: RenderOptions,
    title_only: bool,
    board_override: Option<i16>,
    window: Option<&WindowHandle>,
) -> Result<Engine, TuiError> {
    let (mut frontend, _) = FrontendSession::open(window, false, true)?;
    let result = loading::run_loading(&mut frontend.terminal, options, |on_board| {
        if let Some(board_id) = board_override {
            load_engine_on_board_with_progress(path, board_id, |_| on_board())
        } else if title_only {
            load_engine_title_only_with_progress(path, |_| on_board())
        } else {
            load_engine_with_progress(path, |_| on_board())
        }
    });
    let restore_result = frontend.restore();
    match result {
        Err(error) => Err(error),
        Ok(engine) => {
            restore_result?;
            Ok(engine)
        }
    }
}

fn load_engine_on_board_with_progress(
    path: &Path,
    board_id: i16,
    mut on_board: impl FnMut(usize),
) -> Result<Engine, TuiError> {
    if is_saved_game(path) {
        return Ok(Engine::load_game_on_board_with_progress(
            path, board_id, on_board,
        )?);
    }
    let data = fs::read(path)?;
    let world = parse_world_with_progress(&data, &mut on_board)?;
    Ok(Engine::new_on_board(&world, board_id)?)
}

/// Saved games use the `.SAV` extension (`GameWorldSave`, `SRC/GAME.PAS:815`).
fn is_saved_game(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("sav"))
}

/// A directly launched `.SAV` enters paused (`SRC/GAME.PAS:1678-1682`), like
/// every `R` restore (ADR 0064).
fn direct_play_starts_paused(world_path: Option<&Path>) -> bool {
    world_path.is_some_and(is_saved_game)
}

enum PollResult {
    Key(KeyEvent),
    None,
    CloseRequested,
}

fn gamepad_context(
    screen: Screen,
    flow: &GameFlow,
    menu: &TitleMenu,
    text_open: bool,
) -> GamepadContext {
    if text_open {
        return GamepadContext::TextWindow;
    }
    match screen {
        Screen::Menu => match menu.mode() {
            MenuMode::Monitor => GamepadContext::TitleMonitor,
            MenuMode::Configure => GamepadContext::Configure,
            MenuMode::Speed => GamepadContext::SpeedSlider,
            MenuMode::QuitPrompt => GamepadContext::YesNoPrompt,
            MenuMode::DebugPrompt => GamepadContext::TextPrompt,
            MenuMode::WorldPicker
            | MenuMode::SavedGamePicker
            | MenuMode::About
            | MenuMode::HighScores
            | MenuMode::IoError => GamepadContext::TextWindow,
        },
        Screen::Play => match flow.mode() {
            Mode::Playing | Mode::GameOver => GamepadContext::Play,
            Mode::Paused => GamepadContext::Paused,
            Mode::EndGamePrompt => GamepadContext::YesNoPrompt,
            Mode::HelpWindow | Mode::IoError => GamepadContext::TextWindow,
            Mode::SavePrompt | Mode::DebugPrompt | Mode::NameEntry => GamepadContext::TextPrompt,
        },
    }
}

fn poll_frontend_key(
    frontend: &mut FrontendSession<'_>,
    timeout: Duration,
    gamepad_ctx: Option<GamepadContext>,
    held: &mut HeldKeys,
    menu: &mut TitleMenu,
) -> io::Result<PollResult> {
    let event = match gamepad_ctx {
        Some(ctx) => frontend.poll_event_for(timeout, ctx)?,
        None => frontend.poll_event(timeout)?,
    };
    match event {
        Some(FrontendEvent::Input(event)) => match note_terminal_event(event, held) {
            Some(key) => Ok(PollResult::Key(key)),
            None => Ok(PollResult::None),
        },
        // Bypass `HeldKeys` for gamepad-synthesized keys because gamepads do
        // not emit matching keyboard release events (ADR 0072).
        Some(FrontendEvent::GamepadKey(key)) => Ok(PollResult::Key(key)),
        Some(FrontendEvent::FullscreenChanged(fullscreen)) => {
            menu.sync_fullscreen(fullscreen);
            Ok(PollResult::None)
        }
        Some(FrontendEvent::CloseRequested) => Ok(PollResult::CloseRequested),
        None => Ok(PollResult::None),
    }
}

fn sync_graphical_config(frontend: &mut FrontendSession<'_>, menu: &mut TitleMenu) {
    // Apply only the *accepted* controller selection so cycling through `Off`
    // or another device on `Game Configuration` from a gamepad never locks out
    // the active controller before the user commits with Enter/A (ADR 0072).
    frontend.set_controller_selection(menu.controller_selection());
    // Sync against the pending displayed video mode so pressing `X` on the
    // configuration screen toggles cleanly between Color and Monochrome.
    frontend.set_gamepad_config_monochrome(menu.display_video_mode() == VideoMode::Monochrome);
    if !frontend.is_graphical() {
        return;
    }
    frontend.apply_display_prefs(menu.active_display_prefs());
    if let Some(saved) = menu.take_display_prefs_save() {
        let _ = prefs::save(saved);
    }
}

fn run_loop(
    frontend: &mut FrontendSession<'_>,
    engine: &mut Engine,
    flow: &mut GameFlow,
    menu: &mut TitleMenu,
    screen: &mut Screen,
    world_path: &mut Option<PathBuf>,
    mut options: LoopOptions<'_>,
) -> Result<TuiOutcome, TuiError> {
    let mut ui = PlayUi::with_audio_probe_failed(*options.audio_probe_failed);
    let ctx = PlayContext {
        engine,
        flow,
        menu,
        screen,
        ui: &mut ui,
    };
    let outcome = run_loop_with_ui(frontend, ctx, world_path, &mut options);
    *options.audio_probe_failed = ui.audio_probe_failed();
    outcome
}

fn run_loop_with_ui(
    frontend: &mut FrontendSession<'_>,
    ctx: PlayContext<'_>,
    world_path: &mut Option<PathBuf>,
    options: &mut LoopOptions<'_>,
) -> Result<TuiOutcome, TuiError> {
    let PlayContext {
        engine,
        flow,
        menu,
        screen,
        ui,
    } = ctx;
    // The reference's one foreground `TickTimeCounter`
    // (`SRC/GAMEVARS.PAS:194`) drives the play/monitor cycle
    // (`SoundHasTimeElapsed(TickTimeCounter, TickTimeDuration)`,
    // `SRC/GAME.PAS:1582`) and the paused blink (`1520`). The process main loop
    // owns it and passes the same counter into `EditorLoop`
    // (`SRC/EDITOR.PAS:651`), so the editor handoff keeps the phase; it is never
    // reset on mode changes. A zero-initialized global is stale, so a fresh
    // session's first cycle fires immediately.
    let mut board_time_clock = BoardClock::new(Instant::now());
    ui.startup_phase = options.startup_phase;
    // Initialize the 80x25 base-screen buffer from the loaded board, or the
    // `VideoInstall(80, Blue)` solid-blue startup backdrop during `JustStarted`
    // (`SRC/ZZT.PAS:158, 164`, `SRC/GAME.PAS:1485-1489`, ADR 0062).
    ui.rebuild_screen(engine, *screen, menu, flow.sound_enabled());
    let mut last_direction: Option<(i16, i16)> = None;
    let mut previous_mode = flow.mode();
    // The reference `$9E` blink attribute has no ratatui equivalent; toggle
    // the prompt underscore on a fixed cadence instead.
    let mut blink_on = true;
    let mut blink_anchor = Instant::now();
    // `SoundHasTimeElapsed(TickTimeCounter, 25)` is 25 hundredths
    // (`SRC/GAME.PAS:1519-1533`), five PIT ticks (~274.6 ms) under the ADR 0053
    // quantization (`SRC/SOUNDS.PAS:156-182`). The reference's `pauseBlink` is
    // an uninitialized local (`1419`); the port starts visible.
    let mut pause_blink = true;
    let mut last_board = engine.info().current_board;
    let mut last_screen = *screen;
    // One global `InputBuffer` (Pascal `InputKeyBuffer`, `SRC/INPUT.PAS:203-215`,
    // ADR 0068) shared across play, monitor, modals, and text windows
    // without clearing on screen/modal/window transitions.
    let mut input_buffer = input::InputBuffer::default();
    let mut startup_about_opened = false;

    loop {
        if frontend.is_window_closed() {
            ui.clear();
            return Ok(TuiOutcome::Quit);
        }
        if *screen == Screen::Menu && menu.mode() == MenuMode::Configure {
            menu.sync_controllers(frontend.connected_controllers());
        }
        // The reference consumes at most one `InputUpdate` key per iteration
        // (`SRC/INPUT.PAS:203-215`). Track whether one was already consumed so
        // a held-direction repeat cannot move twice in the same iteration
        // (DIV-099).
        let mut key_consumed = false;
        // `GameTitleLoop` shows the startup About screen on its first
        // `GamePlayLoop` entry (`SRC/GAME.PAS:1616`, `1488-1489`). The reference
        // runs `GameConfigure` before the title loop (`SRC/ZZT.PAS:154-155`), so
        // wait for the configuration screen to close first.
        if take_startup_about(options, *screen, menu.mode()) {
            // `GameTitleLoop` shows `JustStarted` over the `VideoInstall(80, Blue)`
            // solid-blue backdrop and sidebar before loading the startup world
            // (`SRC/ZZT.PAS:158, 164`, `SRC/GAME.PAS:1485-1497`).
            startup_about_opened = options.startup_phase;
            menu.open_startup_about();
        }
        if startup_phase_ready(startup_about_opened, menu.mode()) {
            return Ok(TuiOutcome::StartupReady {
                video_mode: menu.video_mode(),
            });
        }
        if *screen == Screen::Play {
            ui.ensure_audio();
            sync_play_state(engine, flow, ui);
        }
        // A text window saves the board behind it when it opens and restores it
        // when it closes (`TextWindowDrawOpen`/`TextWindowDrawClose`,
        // `SRC/TXTWIND.PAS:108-145`; ADR 0061).
        ui.sync_text_window(engine);
        // `SoundEnabled` is a program-lifetime global (`SRC/SOUNDS.PAS:348`);
        // apply it to the monitor screen as well as play.
        ui.audio.set_enabled(flow.sound_enabled());
        // Resize events are consumed by the polls below; re-querying the size
        // each iteration picks up the new dimensions and redraws the overlay or
        // the normal UI.
        let size = frontend.terminal.size()?;
        let too_small = !terminal_fits(size.width, size.height);
        let text_open = engine.text_window().is_some();
        let monitor_active = monitor_ticks(*screen, menu, engine);
        // Engine ticks freeze for paused/modal/text-window states; the
        // reference PIT sound clock keeps running through all of them. Only the
        // port-only too-small overlay freezes output.
        let frozen = too_small || ticks_frozen(*screen, flow, text_open, monitor_active);
        ui.audio.set_paused(too_small);
        if too_small {
            // The port-only overlay freezes the game; do not charge the resize
            // to the board clock (ADR 0056).
            discard_resize_time(&mut board_time_clock);
        }
        if ui.audio.advance_bell(Instant::now()) {
            frontend.ring_bell()?;
        }
        if blink_anchor.elapsed() >= Duration::from_millis(BLINK_TOGGLE_MS) {
            blink_on = !blink_on;
            blink_anchor = Instant::now();
        }
        let pause_phase = if *screen == Screen::Play && flow.mode() == Mode::Paused {
            // The paused branch shares the counter with the play cycle, so a
            // pause toggle shifts the next cycle boundary (`GAME.PAS:1519-1533`).
            if options
                .tick_counter
                .has_elapsed(PAUSE_BLINK_HUNDREDTHS, Instant::now())
            {
                pause_blink = !pause_blink;
            }
            Some(pause_blink)
        } else {
            pause_blink = true;
            None
        };
        // `TransitionDrawBoardChange` fills the board then redraws it
        // (`SRC/GAME.PAS:1301-1305`). The terminal shows the fill for one frame.
        let entered_play = *screen == Screen::Play && last_screen != Screen::Play;
        let board_changed = engine.info().current_board != last_board;
        let transition_fill = board_changed || entered_play;
        last_board = engine.info().current_board;
        last_screen = *screen;
        if transition_fill {
            if *screen == Screen::Play && !entered_play {
                // Intra-play board change (`TransitionDrawBoardChange` +
                // `BoardEnter`) redraws only the board and applies sidebar
                // value updates without wiping stale `$1E` cells.
                ui.rebuild_board_only(engine, flow.sound_enabled());
            } else {
                // A play start, menu return, or load redraws every cell; rebuild
                // the 80x25 base screen from live state (ADR 0062).
                ui.rebuild_screen(engine, *screen, menu, flow.sound_enabled());
            }
        }
        frontend.terminal.draw(|frame| {
            draw(
                frame,
                engine,
                &mut ui.screen,
                flow,
                menu,
                *screen,
                DrawFlags {
                    blink_on,
                    pause_blink: pause_phase,
                    transition_fill,
                },
            )
        })?;
        if transition_fill {
            // Immediately draw the post-transition board frame without waiting
            // in `event::poll(timeout)` (`SRC/GAME.PAS:1301-1305`,
            // DIV-107).
            frontend.terminal.draw(|frame| {
                draw(
                    frame,
                    engine,
                    &mut ui.screen,
                    flow,
                    menu,
                    *screen,
                    DrawFlags {
                        blink_on,
                        pause_blink: pause_phase,
                        transition_fill: false,
                    },
                )
            })?;
        }

        // `TextWindowDrawOpen`/`DrawClose` block input until the reference
        // reveal finishes (`SRC/TXTWIND.PAS:108-145`).
        let text_animating = match *screen {
            Screen::Menu => menu.text_animator.borrow().is_animating(Instant::now()),
            Screen::Play => flow.text_animator.borrow().is_animating(Instant::now()),
        };
        if text_animating {
            engine.clear_tick_input();
            match poll_frontend_key(
                frontend,
                Duration::from_millis(16),
                None,
                options.held_keys,
                menu,
            )? {
                PollResult::CloseRequested => {
                    ui.clear();
                    return Ok(TuiOutcome::Quit);
                }
                PollResult::Key(key) => {
                    if is_ctrl_c(&key) {
                        return Ok(TuiOutcome::Quit);
                    }
                    // `TextWindowDrawOpen`/`DrawClose` only `Delay`; keys stay in
                    // the single global BIOS buffer for the next `InputUpdate`
                    // (`SRC/INPUT.PAS:210-215`).
                    buffer_animation_key(key, &mut input_buffer);
                    if let Some(shift) = options.held_keys.shift_held() {
                        input_buffer.set_shift(shift);
                    }
                }
                PollResult::None => {}
            }
            continue;
        }

        if too_small {
            // The overlay is the only visible UI; keep the game clock and audio
            // frozen until a resize makes the layout usable again. Ctrl-C still
            // exits cleanly.
            engine.clear_tick_input();
            match poll_frontend_key(
                frontend,
                Duration::from_millis(100),
                None,
                options.held_keys,
                menu,
            )? {
                PollResult::CloseRequested => {
                    ui.clear();
                    return Ok(TuiOutcome::Quit);
                }
                PollResult::Key(key) if is_ctrl_c(&key) => {
                    return Ok(TuiOutcome::Quit);
                }
                PollResult::Key(_) | PollResult::None => {}
            }
            continue;
        }

        if text_open {
            engine.clear_tick_input();
            // `TextWindowSelect` calls `InputUpdate` in its loop, so a key
            // carried from the play tick is consumed as window input instead of
            // reaching the board after the window closes.
            if let Some(key) = consume_buffered_key(&mut input_buffer, options.held_keys) {
                if is_ctrl_c(&key) {
                    return Ok(TuiOutcome::Quit);
                }
                handle_text_window_key(key, engine, flow, menu, *screen, ui);
                resume_after_text_window(engine, flow, menu, screen, &mut last_direction, ui)?;
                continue;
            }

            let bell_timeout = ui.audio.bell_timeout(Instant::now());
            match poll_frontend_key(
                frontend,
                Duration::from_millis(100).min(bell_timeout),
                Some(GamepadContext::TextWindow),
                options.held_keys,
                menu,
            )? {
                PollResult::CloseRequested => {
                    ui.clear();
                    return Ok(TuiOutcome::Quit);
                }
                PollResult::Key(key) => {
                    if is_ctrl_c(&key) {
                        return Ok(TuiOutcome::Quit);
                    }
                    handle_text_window_key(key, engine, flow, menu, *screen, ui);
                    resume_after_text_window(engine, flow, menu, screen, &mut last_direction, ui)?;
                }
                PollResult::None => {}
            }
            continue;
        }

        // The reference `GamePaused` and modal branches call `InputUpdate`
        // once per loop iteration (`SRC/GAME.PAS:1534`), whereas active
        // play (including zero-health unpaused play) consumes keys only
        // at the cycle boundary (`1589`).
        if *screen == Screen::Play && !flow.tick_allowed() && !input_buffer.is_empty() {
            let hsecs = if engine.has_modal_resume() {
                board_time_clock.take_hsecs(Instant::now())
            } else {
                0
            };
            let mut ctx = PlayContext {
                engine,
                flow,
                menu,
                screen,
                ui,
            };
            if drain_one_paused_or_modal_key(
                &mut input_buffer,
                options.held_keys,
                &mut ctx,
                &mut last_direction,
                hsecs,
            )? {
                key_consumed = true;
            }
            if flow.mode() != previous_mode {
                previous_mode = flow.mode();
            }
        }

        // Non-monitor menu screens, paused/modal play, and frozen states do not
        // tick, so wait for input instead of polling a zero timeout in a busy
        // loop. The DOS wall clock keeps running through them
        // (`SRC/SOUNDS.PAS:156-182`), so the next play cycle counts the gap
        // instead of resetting the board clock (DIV-092, ADR 0056).
        if frozen || *screen == Screen::Menu {
            // The menu never uses tick input; clear it so a stale play delta
            // cannot reach a stat clone.
            engine.clear_tick_input();
        }
        let now = Instant::now();
        let timeout = if monitor_active {
            options.tick_counter.remaining(menu.cycle_hundredths(), now)
        } else if *screen == Screen::Play && flow.mode() == Mode::Paused {
            // The paused branch still polls input every iteration
            // (`SRC/GAME.PAS:1534`), so wake for a key, the paused-start cycle
            // boundary (`1580-1590`), or the next blink.
            let blink_wait = options.tick_counter.remaining(PAUSE_BLINK_HUNDREDTHS, now);
            let wait = if engine.paused_cycle_boundary_due() {
                blink_wait.min(
                    options
                        .tick_counter
                        .remaining(engine.state().tick_time_duration, now),
                )
            } else {
                blink_wait
            };
            wait.min(Duration::from_millis(100))
        } else if frozen {
            Duration::from_millis(100)
        } else {
            options
                .tick_counter
                .remaining(engine.state().tick_time_duration, now)
        };
        // The bell fallback needs to wake for each 54.925 ms PIT unit.
        let timeout = timeout.min(ui.audio.bell_timeout(Instant::now()));
        // Read at most one event per iteration like `InputUpdate`
        // (`SRC/INPUT.PAS:203-215`). Skip polling if a buffered paused/
        // modal key was already consumed in this iteration.
        let polled_key = if key_consumed {
            None
        } else if *screen == Screen::Menu && !monitor_active && !input_buffer.is_empty() {
            consume_buffered_key(&mut input_buffer, options.held_keys)
        } else {
            let ctx = gamepad_context(*screen, flow, menu, text_open);
            match poll_frontend_key(frontend, timeout, Some(ctx), options.held_keys, menu)? {
                PollResult::CloseRequested => {
                    ui.clear();
                    return Ok(TuiOutcome::Quit);
                }
                PollResult::Key(key) => Some(key),
                PollResult::None => None,
            }
        };
        if let Some(key) = polled_key {
            key_consumed = true;
            if is_ctrl_c(&key) {
                return Ok(TuiOutcome::Quit);
            }
            let was_monitor = *screen == Screen::Menu
                && menu.mode() == MenuMode::Monitor
                && engine.is_monitor_mode();
            match *screen {
                Screen::Menu => {
                    if was_monitor {
                        // `GamePlayLoop` reads keys only at the cycle boundary
                        // (`InputUpdate`, `SRC/GAME.PAS:1589`). Buffer into the
                        // single global `InputBuffer` so stat 0's
                        // `ElementMonitorTick` sees it before the title loop
                        // handles it (`SRC/ELEMENTS.PAS:1497-1501`).
                        input_buffer.push(key);
                    } else if let Some(outcome) = handle_menu_key(
                        Some(&mut frontend.terminal),
                        key,
                        engine,
                        flow,
                        menu,
                        screen,
                        world_path,
                    ) {
                        sync_graphical_config(frontend, menu);
                        // A modal/picker key leaves the monitor loop, which
                        // restores the player tile and clears the sound queue
                        // (`SRC/GAME.PAS:1594`, `1604-1605`).
                        engine.suspend_monitor();
                        ui.clear();
                        return Ok(outcome);
                    } else {
                        sync_graphical_config(frontend, menu);
                        // A modal closing back to the monitor re-enters
                        // `GamePlayLoop`, which reasserts the monitor tile and
                        // clears the message (`SRC/GAME.PAS:1504`).
                        finish_title_modal_key(engine, flow, menu, *screen, ui);
                    }
                }
                Screen::Play => {
                    if flow.tick_allowed() {
                        // `InputUpdate` is called at the cycle boundary, not
                        // per key event, in both live and zero-health unpaused
                        // play (`SRC/GAME.PAS:1589`).
                        input_buffer.push(key);
                    } else {
                        handle_play_key(key, engine, flow, menu, screen, ui, &mut last_direction);
                        let hsecs = if *screen == Screen::Play
                            && flow.tick_allowed()
                            && engine.has_modal_resume()
                        {
                            board_time_clock.take_hsecs(Instant::now())
                        } else {
                            0
                        };
                        finish_modal_if_closed(
                            engine,
                            flow,
                            menu,
                            screen,
                            ui,
                            &mut last_direction,
                            hsecs,
                        )?;
                    }
                }
            }
            if flow.mode() != previous_mode {
                previous_mode = flow.mode();
            }
            if *screen == Screen::Play {
                // Entering play from the menu keeps the reference
                // `PlayerDirX/Y` global (`SRC/GAMEVARS.PAS:151`); a loaded
                // engine carried it in `apply_loaded_engine`.
                last_direction = engine.player_dir();
            }
            if start_play_after_configuration(options.configure_before_play, menu.mode()) {
                // `--configure` on a direct-play launch (`.SAV` or `--play`)
                // shows the screen first, then resumes play without entering
                // the monitor menu (ADR 0030).
                *screen = Screen::Play;
                options.configure_before_play = false;
                engine.set_tick_speed(menu.speed());
                // `GamePlayLoop` entry randomizes `CurrentTick`
                // (`SRC/GAME.PAS:1515`, DIV-104).
                engine.randomize_tick();
                if direct_play_starts_paused(world_path.as_deref()) {
                    // A `.SAV` restore enters paused (`SRC/GAME.PAS:1678-1682`,
                    // ADR 0064).
                    flow.begin_paused();
                    engine.begin_paused();
                }
            }
        }

        // DIV-099: the paused branch calls `InputUpdate` every loop iteration
        // (`SRC/GAME.PAS:1534`, `1544-1567`). Where the terminal exposes key
        // state, feed the held direction as a repeat once the poll found no real
        // key. The reference consumes one key per iteration, so it is applied
        // directly instead of buffered; a buffered key, a text window, or any
        // other modal keeps its own path.
        if *screen == Screen::Play
            && held_repeat_allowed(
                flow.mode(),
                engine.text_window().is_some(),
                key_consumed,
                input_buffer.is_empty(),
            )
            && let Some(key) = options.held_keys.repeat_event()
        {
            key_consumed = true;
            handle_play_key(key, engine, flow, menu, screen, ui, &mut last_direction);
            if flow.mode() != previous_mode {
                previous_mode = flow.mode();
            }
        }

        if *screen == Screen::Play && flow.mode() == Mode::Paused && engine.text_window().is_none()
        {
            // `GamePlayLoop` runs the cycle-boundary `InputUpdate` when
            // `CurrentStatTicked > Board.StatCount` and `TickTimeDuration` has
            // elapsed, including once at a paused start (`SRC/GAME.PAS:1580-1590`,
            // DIV-218).
            run_paused_cycle_boundary(
                options.tick_counter,
                engine,
                &mut input_buffer,
                Instant::now(),
            );
        }

        // `GameTitleLoop` runs `GamePlayLoop` with `GamePaused = false` while
        // the monitor is shown (`SRC/GAME.PAS:1619-1626`), so board-0 stats
        // tick at `TickSpeed * 2` (`1511`, `1518-1591`). Recompute the mode
        // after the key because a modal or play start must stop the tick.
        let monitor_now = monitor_ticks(*screen, menu, engine);
        let now = Instant::now();
        if monitor_now && options.tick_counter.is_due(menu.cycle_hundredths(), now) {
            options.tick_counter.fire(now);
            // `GamePlayLoop` sets `TickTimeDuration := TickSpeed * 2` at entry
            // (`SRC/GAME.PAS:1511`). Keep the engine's message timer in sync
            // with the speed slider before a title stat can call
            // `DisplayMessage`.
            engine.set_tick_speed(menu.speed());
            // One `InputUpdate` per cycle (`SRC/GAME.PAS:1589`); stat 0's
            // `ElementMonitorTick` sees the key before the title loop handles
            // it (`SRC/ELEMENTS.PAS:1497-1501`).
            let monitor_key = consume_buffered_key(&mut input_buffer, options.held_keys);
            engine.set_monitor_input(monitor_key.and_then(input::key_byte));
            engine.tick_monitor()?;
            if engine.take_monitor_exit_requested() {
                // `GamePlayLoop` exits, then `GameTitleLoop` handles the key
                // (`SRC/GAME.PAS:1594-1605`, `1628-1676`). A non-command key
                // never reaches this branch; the monitor stat ignores it.
                if let Some(key) = monitor_key
                    && let Some(outcome) = handle_monitor_command(
                        Some(&mut frontend.terminal),
                        key,
                        PlayContext {
                            engine,
                            flow,
                            menu,
                            screen,
                            ui,
                        },
                        world_path,
                    )
                {
                    return Ok(outcome);
                }
            }
            drain_monitor_cues(ui, engine, flow.sound_enabled());
        }

        // `GamePlayLoop` collects input at the cycle boundary, then ticks stat 0
        // and the remaining stats (`SRC/GAME.PAS:1580-1591`). `TickTimeDuration`
        // is in hundredths and quantizes to PIT ticks (`SRC/GAME.PAS:1511`,
        // `SRC/SOUNDS.PAS:156-182`); a duration of 0 is the uncapped game-over
        // loop (`SRC/ELEMENTS.PAS:1348`).
        let play_due = options
            .tick_counter
            .is_due(engine.state().tick_time_duration, Instant::now());
        if *screen == Screen::Play
            && flow.tick_allowed()
            && play_due
            && engine.text_window().is_none()
        {
            // Fire at the cycle boundary before input, like
            // `SoundHasTimeElapsed` in `GamePlayLoop` (`SRC/GAME.PAS:1582-1590`).
            options.tick_counter.fire(Instant::now());
            // One `InputUpdate` per cycle (`SRC/GAME.PAS:1589`).
            // DIV-099: a held direction supplies the cycle's key when the
            // terminal exposes key state and no key was already consumed in this
            // iteration (for example by the paused branch). A buffered real key
            // is consumed first, so a terminal that already autorepeats does not
            // double-move.
            let key = cycle_key(&mut input_buffer, options.held_keys, key_consumed).or_else(|| {
                if key_consumed {
                    None
                } else {
                    frontend.poll_gamepad_play_cycle(engine.state().tick_time_duration)
                }
            });
            let hsecs = board_time_clock.take_hsecs(Instant::now());
            step_play_cycle_with_key(
                key,
                hsecs,
                &mut PlayContext {
                    engine,
                    flow,
                    menu,
                    screen,
                    ui,
                },
                &mut last_direction,
            )?;
            if flow.mode() != previous_mode {
                previous_mode = flow.mode();
            }
        }
    }
}

#[cfg(test)]
mod tests;
