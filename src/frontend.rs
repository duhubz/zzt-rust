//! Unified display/input frontend abstracting the terminal (`crossterm`) and
//! native graphical window (`winit` + `softbuffer`) backends (ADR 0069).

use std::io::{self, Stdout, Write};
use std::time::Duration;

use crossterm::cursor::{Hide, Show};
use crossterm::event::{
    self, DisableFocusChange, EnableFocusChange, Event, KeyEvent, KeyboardEnhancementFlags,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::{Backend, CrosstermBackend, WindowSize};
use ratatui::buffer::Cell;
use ratatui::layout::{Position, Size};

use crate::gamepad::{ControllerInfo, ControllerSelection, GamepadContext, GamepadHost};
use crate::gui::{WindowBackend, WindowEvent, WindowHandle};
use crate::prefs::{DisplayPrefs, Scanlines};
use crate::tui::held_keys::{self, HeldKeyPolling};

/// Maximum wait interval while a controller is active so gamepad buttons and
/// sticks respond within one ~60 Hz frame.
const GAMEPAD_POLL_CAP: Duration = Duration::from_millis(16);

/// `ratatui` backend backed by either the system terminal or the graphical window.
pub enum FrontendBackend {
    Terminal(CrosstermBackend<Stdout>),
    Window(WindowBackend),
}

impl Backend for FrontendBackend {
    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        match self {
            Self::Terminal(backend) => backend.draw(content),
            Self::Window(backend) => backend.draw(content),
        }
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        match self {
            Self::Terminal(backend) => backend.hide_cursor(),
            Self::Window(backend) => backend.hide_cursor(),
        }
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        match self {
            Self::Terminal(backend) => backend.show_cursor(),
            Self::Window(backend) => backend.show_cursor(),
        }
    }

    fn get_cursor_position(&mut self) -> io::Result<Position> {
        match self {
            Self::Terminal(backend) => backend.get_cursor_position(),
            Self::Window(backend) => backend.get_cursor_position(),
        }
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        match self {
            Self::Terminal(backend) => backend.set_cursor_position(position),
            Self::Window(backend) => backend.set_cursor_position(position),
        }
    }

    fn clear(&mut self) -> io::Result<()> {
        match self {
            Self::Terminal(backend) => backend.clear(),
            Self::Window(backend) => backend.clear(),
        }
    }

    fn size(&self) -> io::Result<Size> {
        match self {
            Self::Terminal(backend) => backend.size(),
            Self::Window(backend) => backend.size(),
        }
    }

    fn window_size(&mut self) -> io::Result<WindowSize> {
        match self {
            Self::Terminal(backend) => backend.window_size(),
            Self::Window(backend) => backend.window_size(),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Terminal(backend) => Backend::flush(backend),
            Self::Window(backend) => Backend::flush(backend),
        }
    }
}

/// Normalized input/window events consumed by the TUI and editor loops.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrontendEvent {
    Input(Event),
    /// Synthetic key synthesized from a game controller (ADR 0072). Kept
    /// separate from [`Self::Input`] so gamepad presses do not stick inside
    /// `HeldKeys` (which expects matching keyboard press/release pairs).
    GamepadKey(KeyEvent),
    FullscreenChanged(bool),
    CloseRequested,
}

/// Restores the terminal if a TUI/editor session exits early or panics.
struct TerminalGuard {
    active: bool,
    focus_reporting: bool,
    key_enhancement: bool,
}

impl TerminalGuard {
    fn restore(&mut self) -> io::Result<()> {
        if !self.active {
            return Ok(());
        }
        self.pop_key_reporting();
        let result = restore_terminal();
        if result.is_ok() {
            self.active = false;
        }
        result
    }

    fn pop_key_reporting(&mut self) {
        if self.focus_reporting && execute!(io::stdout(), DisableFocusChange).is_ok() {
            self.focus_reporting = false;
        }
        if self.key_enhancement && execute!(io::stdout(), PopKeyboardEnhancementFlags).is_ok() {
            self.key_enhancement = false;
        }
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        if self.active {
            self.pop_key_reporting();
            let _ = restore_terminal();
        }
    }
}

/// Best-effort terminal restoration: raw mode, alternate screen, and cursor are
/// attempted independently so one failure does not skip the others.
fn restore_terminal() -> io::Result<()> {
    let mut first_error = None;
    if let Err(error) = disable_raw_mode() {
        first_error = Some(error);
    }
    if let Err(error) = execute!(io::stdout(), LeaveAlternateScreen, Show)
        && first_error.is_none()
    {
        first_error = Some(error);
    }
    match first_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// Active rendering & input session for either the terminal or the graphical window.
pub struct FrontendSession<'a> {
    pub terminal: Terminal<FrontendBackend>,
    guard: Option<TerminalGuard>,
    window: Option<&'a WindowHandle>,
    gamepad: GamepadHost,
}

impl<'a> FrontendSession<'a> {
    /// Opens either the graphical window (when `window` is `Some`) or the
    /// terminal alternate screen (when `window` is `None`).
    ///
    /// When `probe_held_keys` is true in terminal mode, probes the terminal
    /// for held-direction support (kitty protocol / Win32 console state).
    pub(crate) fn open(
        window: Option<&'a WindowHandle>,
        probe_held_keys: bool,
        hide_cursor: bool,
    ) -> io::Result<(Self, HeldKeyPolling)> {
        if let Some(handle) = window {
            let terminal = Terminal::new(FrontendBackend::Window(handle.backend()))?;
            // Native OS window delivers press/repeat/release + focus loss directly.
            return Ok((
                Self {
                    terminal,
                    guard: None,
                    window: Some(handle),
                    gamepad: GamepadHost::new(true),
                },
                HeldKeyPolling::EventTypes,
            ));
        }

        enable_raw_mode()?;
        let mut guard = TerminalGuard {
            active: true,
            focus_reporting: false,
            key_enhancement: false,
        };
        let mut stdout = io::stdout();
        if hide_cursor {
            execute!(stdout, EnterAlternateScreen, Hide)?;
        } else {
            execute!(stdout, EnterAlternateScreen)?;
        }
        let backend = FrontendBackend::Terminal(CrosstermBackend::new(stdout));
        let terminal = Terminal::new(backend)?;

        let mut polling = if probe_held_keys {
            held_keys::detect_polling()
        } else {
            HeldKeyPolling::KeyRepeat
        };
        if probe_held_keys && polling == HeldKeyPolling::EventTypes {
            if execute!(
                io::stdout(),
                PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::REPORT_EVENT_TYPES)
            )
            .is_ok()
            {
                guard.key_enhancement = true;
            } else {
                polling = HeldKeyPolling::KeyRepeat;
            }
        }
        // Request focus-change events on non-Windows terminals so gamepad
        // polling and held-key tracking pause whenever the terminal loses
        // focus (even without Kitty keyboard enhancement or in the editor).
        #[cfg(not(windows))]
        if execute!(io::stdout(), EnableFocusChange).is_ok() {
            guard.focus_reporting = true;
        }
        #[cfg(windows)]
        if guard.key_enhancement && execute!(io::stdout(), EnableFocusChange).is_ok() {
            guard.focus_reporting = true;
        }

        Ok((
            Self {
                terminal,
                guard: Some(guard),
                window: None,
                gamepad: GamepadHost::new(false),
            },
            polling,
        ))
    }

    /// True when running inside the native graphical window.
    pub fn is_graphical(&self) -> bool {
        self.window.is_some()
    }

    /// True when the graphical window has already received a close request.
    pub fn is_window_closed(&self) -> bool {
        self.window.is_some_and(WindowHandle::is_closed)
    }

    /// Waits up to `timeout` for the next input or window event (without
    /// polling gamepads), updating focus state for any focus events seen.
    pub fn poll_event(&mut self, timeout: Duration) -> io::Result<Option<FrontendEvent>> {
        let event = self.poll_raw_event(timeout)?;
        if let Some(ref ev) = event {
            self.note_focus_event(ev);
        }
        Ok(event)
    }

    fn poll_raw_event(&self, timeout: Duration) -> io::Result<Option<FrontendEvent>> {
        if let Some(handle) = self.window {
            if handle.is_closed() {
                return Ok(Some(FrontendEvent::CloseRequested));
            }
            return Ok(handle.poll_event(timeout).map(|event| match event {
                WindowEvent::Key(key) => FrontendEvent::Input(Event::Key(key)),
                WindowEvent::FocusGained => FrontendEvent::Input(Event::FocusGained),
                WindowEvent::FocusLost => FrontendEvent::Input(Event::FocusLost),
                WindowEvent::FullscreenChanged(fullscreen) => {
                    FrontendEvent::FullscreenChanged(fullscreen)
                }
                WindowEvent::CloseRequested => FrontendEvent::CloseRequested,
            }));
        }

        if event::poll(timeout)? {
            Ok(Some(FrontendEvent::Input(event::read()?)))
        } else {
            Ok(None)
        }
    }

    /// Waits up to `timeout` for the next keyboard, window, or gamepad event
    /// for `ctx` (ADR 0072). Keyboard events always take precedence over
    /// simultaneous gamepad input (`SRC/INPUT.PAS:239-243`).
    pub fn poll_event_for(
        &mut self,
        timeout: Duration,
        ctx: GamepadContext,
    ) -> io::Result<Option<FrontendEvent>> {
        // Check keyboard/window without blocking first so keyboard input wins
        // over simultaneous controller input.
        if let Some(event) = self.poll_event(Duration::ZERO)? {
            return Ok(Some(event));
        }

        // Emit any ready discrete gamepad event immediately.
        if let Some(key) = self.gamepad.poll_discrete(ctx) {
            return Ok(Some(FrontendEvent::GamepadKey(key)));
        }

        // Cap the wait timeout while a controller is active so gamepad actions
        // respond within one ~60 Hz frame without busy-spinning when no
        // controller is attached.
        let wait = if self.gamepad.is_active() {
            timeout.min(GAMEPAD_POLL_CAP)
        } else {
            timeout
        };
        if let Some(event) = self.poll_event(wait)? {
            return Ok(Some(event));
        }

        if let Some(key) = self.gamepad.poll_discrete(ctx) {
            return Ok(Some(FrontendEvent::GamepadKey(key)));
        }

        Ok(None)
    }

    fn note_focus_event(&mut self, event: &FrontendEvent) {
        match event {
            FrontendEvent::Input(Event::FocusLost) => self.gamepad.set_focused(false),
            FrontendEvent::Input(Event::FocusGained) => self.gamepad.set_focused(true),
            _ => {}
        }
    }

    /// Samples one cycle-boundary movement/shoot input from the active
    /// controller during unpaused play (`SRC/GAME.PAS:1589`).
    pub fn poll_gamepad_play_cycle(&mut self, tick_time_duration: i16) -> Option<KeyEvent> {
        self.gamepad.poll_play_cycle(tick_time_duration)
    }

    /// Returns the currently connected controllers (pumping hotplug events).
    pub fn connected_controllers(&mut self) -> Vec<ControllerInfo> {
        self.gamepad.connected_controllers()
    }

    /// Currently selected controller mode.
    pub fn controller_selection(&self) -> ControllerSelection {
        self.gamepad.selection()
    }

    /// Applies the active controller selection (`Auto`, specific `Device`, or
    /// `Off`).
    pub fn set_controller_selection(&mut self, selection: ControllerSelection) {
        self.gamepad.set_selection(selection);
    }

    /// Keeps the `Game Configuration` screen's `X` Color/Monochrome toggle in
    /// sync with the displayed video mode.
    pub fn set_gamepad_config_monochrome(&mut self, monochrome: bool) {
        self.gamepad.set_config_monochrome(monochrome);
    }

    /// Rings the terminal bell when running in terminal mode without pitched
    /// audio. Graphical mode skips BEL because there is no terminal console.
    pub fn ring_bell(&mut self) -> io::Result<()> {
        if let FrontendBackend::Terminal(backend) = self.terminal.backend_mut() {
            Write::write_all(backend, b"\x07")?;
            Write::flush(backend)?;
        }
        Ok(())
    }

    /// Current graphical display preferences, or defaults in terminal mode.
    pub fn display_prefs(&self) -> DisplayPrefs {
        self.window
            .map(WindowHandle::display_prefs)
            .unwrap_or_default()
    }

    /// Applies fullscreen state to the graphical window (no-op in terminal mode).
    pub fn set_fullscreen(&self, fullscreen: bool) {
        if let Some(handle) = self.window {
            handle.set_fullscreen(fullscreen);
        }
    }

    /// Applies CRT scanline preset to the graphical window (no-op in terminal mode).
    pub fn set_scanlines(&self, scanlines: Scanlines) {
        if let Some(handle) = self.window {
            handle.set_scanlines(scanlines);
        }
    }

    /// Applies fullscreen, scanline, and aspect-ratio settings to the graphical window.
    pub fn apply_display_prefs(&self, prefs: DisplayPrefs) {
        if let Some(handle) = self.window {
            if handle.is_fullscreen() != prefs.fullscreen {
                handle.set_fullscreen(prefs.fullscreen);
            }
            if handle.scanlines() != prefs.scanlines {
                handle.set_scanlines(prefs.scanlines);
            }
            if handle.aspect() != prefs.aspect {
                handle.set_aspect(prefs.aspect);
            }
        }
    }

    /// Restores terminal state when leaving a terminal session. Graphical mode
    /// keeps the persistent OS window open across TUI/editor handoffs.
    pub fn restore(&mut self) -> io::Result<()> {
        if let Some(guard) = self.guard.as_mut() {
            guard.restore()
        } else {
            Ok(())
        }
    }
}
