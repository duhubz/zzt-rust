//! Native OS window host (`winit` + `softbuffer`) and `ratatui` backend adapter
//! (ADR 0069).
//!
//! The `winit` event loop runs on the main thread (required on macOS and
//! cleanest across Windows/Linux) while the existing synchronous ZZT session
//! runs on a worker thread. One OS window persists across startup configuration,
//! loading, title/play, the board editor, and the exit message screen.

use std::io;
use std::num::NonZeroU32;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use crossterm::event::{
    KeyCode as CtKeyCode, KeyEvent as CtKeyEvent, KeyEventKind, KeyEventState, KeyModifiers,
    ModifierKeyCode,
};
use ratatui::backend::{Backend, WindowSize};
use ratatui::buffer::Cell;
use ratatui::layout::{Position, Size};
use ratatui::style::{Color, Modifier};
use softbuffer::{Context, Surface};
use winit::application::ApplicationHandler;
use winit::dpi::PhysicalSize;
use winit::event::{ElementState, KeyEvent as WinitKeyEvent, WindowEvent as WinitWindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, KeyCode as WinitKeyCode, ModifiersState, NamedKey, PhysicalKey};
use winit::window::{Fullscreen, Icon, Window, WindowAttributes, WindowId};

use crate::prefs::{self, AspectMode, DisplayPrefs, Scanlines};
use crate::tui::render::{CGA_PALETTE, SCREEN_HEIGHT, SCREEN_WIDTH};

use super::font::{CP437_FONT_8X14, glyph_index_for_char};
use super::renderer::{
    DEFAULT_NATIVE_WINDOW_HEIGHT, DEFAULT_NATIVE_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT,
    DEFAULT_WINDOW_WIDTH, GuiCell, GuiScreen, LOGICAL_HEIGHT, LOGICAL_WIDTH, MIN_WINDOW_HEIGHT,
    MIN_WINDOW_WIDTH, SoftwareRenderer,
};

/// Cursor blink interval for the graphical hardware text cursor (~1.875 Hz).
const CURSOR_BLINK_INTERVAL: Duration = Duration::from_millis(267);

/// Errors initializing or running the native graphical window.
#[derive(Debug, thiserror::Error)]
pub enum WindowError {
    #[error("could not initialize graphical window: {0}")]
    Init(String),
    #[error("graphical event loop failed: {0}")]
    EventLoop(String),
}

/// Events delivered from the native window to the ZZT worker thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowEvent {
    Key(CtKeyEvent),
    FocusGained,
    FocusLost,
    FullscreenChanged(bool),
    CloseRequested,
}

/// Commands sent from the ZZT worker thread to the `winit` event loop.
#[derive(Debug)]
enum HostCommand {
    Redraw,
    SetFullscreen(bool),
    SetAspect(AspectMode),
    Exit,
}

/// Encode `Scanlines` in an `AtomicU8` for lock-free sharing.
fn encode_scanlines(scanlines: Scanlines) -> u8 {
    match scanlines {
        Scanlines::Off => 0,
        Scanlines::Light => 1,
        Scanlines::Strong => 2,
    }
}

fn decode_scanlines(raw: u8) -> Scanlines {
    match raw {
        1 => Scanlines::Light,
        2 => Scanlines::Strong,
        _ => Scanlines::Off,
    }
}

fn encode_aspect(aspect: AspectMode) -> u8 {
    match aspect {
        AspectMode::Crt4x3 => 0,
        AspectMode::Native => 1,
    }
}

fn decode_aspect(raw: u8) -> AspectMode {
    match raw {
        1 => AspectMode::Native,
        _ => AspectMode::Crt4x3,
    }
}

/// Shared synchronization state between the window thread and worker thread.
struct SharedState {
    screen: Mutex<GuiScreen>,
    fullscreen: AtomicBool,
    scanlines: AtomicU8,
    aspect: AtomicU8,
    closed: AtomicBool,
}

/// Worker-thread handle to the persistent OS window.
pub struct WindowHandle {
    shared: Arc<SharedState>,
    proxy: EventLoopProxy<HostCommand>,
    events: mpsc::Receiver<WindowEvent>,
}

impl WindowHandle {
    /// Creates a `ratatui` backend targeting the shared 80x25 graphical screen.
    pub fn backend(&self) -> WindowBackend {
        let screen = self
            .shared
            .screen
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default();
        WindowBackend {
            local: screen,
            cursor_pos: Position::new(0, 0),
            cursor_visible: false,
            shared: Arc::clone(&self.shared),
            proxy: self.proxy.clone(),
        }
    }

    /// Waits up to `timeout` for the next window event.
    pub fn poll_event(&self, timeout: Duration) -> Option<WindowEvent> {
        if timeout.is_zero() {
            self.events.try_recv().ok()
        } else {
            self.events.recv_timeout(timeout).ok()
        }
    }

    /// Blocks until the next window event arrives (or returns `None` if the
    /// window has closed).
    pub fn wait_event(&self) -> Option<WindowEvent> {
        self.events.recv().ok()
    }

    /// Returns whether the window close button was pressed.
    pub fn is_closed(&self) -> bool {
        self.shared.closed.load(Ordering::Acquire)
    }

    /// Current fullscreen state.
    pub fn is_fullscreen(&self) -> bool {
        self.shared.fullscreen.load(Ordering::Acquire)
    }

    /// Current CRT scanline setting.
    pub fn scanlines(&self) -> Scanlines {
        decode_scanlines(self.shared.scanlines.load(Ordering::Acquire))
    }

    /// Current aspect ratio setting.
    pub fn aspect(&self) -> AspectMode {
        decode_aspect(self.shared.aspect.load(Ordering::Acquire))
    }

    /// Current display preferences snapshot.
    pub fn display_prefs(&self) -> DisplayPrefs {
        DisplayPrefs {
            fullscreen: self.is_fullscreen(),
            scanlines: self.scanlines(),
            aspect: self.aspect(),
        }
    }

    /// Requests a live windowed/fullscreen switch on the OS window.
    pub fn set_fullscreen(&self, fullscreen: bool) {
        self.shared.fullscreen.store(fullscreen, Ordering::Release);
        let _ = self
            .proxy
            .send_event(HostCommand::SetFullscreen(fullscreen));
    }

    /// Requests a live CRT scanline mode update on the OS window.
    pub fn set_scanlines(&self, scanlines: Scanlines) {
        self.shared
            .scanlines
            .store(encode_scanlines(scanlines), Ordering::Release);
        let _ = self.proxy.send_event(HostCommand::Redraw);
    }

    /// Requests a live aspect ratio update on the OS window.
    pub fn set_aspect(&self, aspect: AspectMode) {
        self.shared
            .aspect
            .store(encode_aspect(aspect), Ordering::Release);
        let _ = self.proxy.send_event(HostCommand::SetAspect(aspect));
    }

    /// Tells the event loop to close the window and exit.
    pub fn request_exit(&self) {
        let _ = self.proxy.send_event(HostCommand::Exit);
    }
}

/// `ratatui::backend::Backend` rendering to the 80x25 graphical framebuffer.
pub struct WindowBackend {
    local: GuiScreen,
    cursor_pos: Position,
    cursor_visible: bool,
    shared: Arc<SharedState>,
    proxy: EventLoopProxy<HostCommand>,
}

impl Backend for WindowBackend {
    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        for (x, y, cell) in content {
            self.local.set_cell(x, y, ratatui_cell_to_gui(cell));
        }
        Ok(())
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        self.cursor_visible = false;
        self.local.set_cursor(None);
        Ok(())
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        self.cursor_visible = true;
        self.local
            .set_cursor(Some((self.cursor_pos.x, self.cursor_pos.y)));
        Ok(())
    }

    fn get_cursor_position(&mut self) -> io::Result<Position> {
        Ok(self.cursor_pos)
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        let pos = position.into();
        self.cursor_pos = pos;
        if self.cursor_visible {
            self.local.set_cursor(Some((pos.x, pos.y)));
        }
        Ok(())
    }

    fn clear(&mut self) -> io::Result<()> {
        self.local.clear();
        Ok(())
    }

    fn size(&self) -> io::Result<Size> {
        Ok(Size::new(SCREEN_WIDTH as u16, SCREEN_HEIGHT as u16))
    }

    fn window_size(&mut self) -> io::Result<WindowSize> {
        Ok(WindowSize {
            columns_rows: Size::new(SCREEN_WIDTH as u16, SCREEN_HEIGHT as u16),
            pixels: Size::new(LOGICAL_WIDTH as u16, LOGICAL_HEIGHT as u16),
        })
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Ok(mut guard) = self.shared.screen.lock() {
            *guard = self.local.clone();
        }
        let _ = self.proxy.send_event(HostCommand::Redraw);
        Ok(())
    }
}

fn ratatui_cell_to_gui(cell: &Cell) -> GuiCell {
    let ch = cell.symbol().chars().next().unwrap_or(' ');
    let glyph = glyph_index_for_char(ch);
    let fg = color_to_rgb(cell.fg, (170, 170, 170));
    let bg = color_to_rgb(cell.bg, (0, 0, 0));
    let blink = cell.modifier.contains(Modifier::SLOW_BLINK)
        || cell.modifier.contains(Modifier::RAPID_BLINK);
    if cell.modifier.contains(Modifier::REVERSED) {
        GuiCell {
            glyph,
            fg: bg,
            bg: fg,
            blink,
        }
    } else {
        GuiCell {
            glyph,
            fg,
            bg,
            blink,
        }
    }
}

fn color_to_rgb(color: Color, default: (u8, u8, u8)) -> (u8, u8, u8) {
    match color {
        Color::Rgb(r, g, b) => (r, g, b),
        Color::Reset => default,
        Color::Black => CGA_PALETTE[0],
        Color::Blue => CGA_PALETTE[1],
        Color::Green => CGA_PALETTE[2],
        Color::Cyan => CGA_PALETTE[3],
        Color::Red => CGA_PALETTE[4],
        Color::Magenta => CGA_PALETTE[5],
        Color::Yellow => CGA_PALETTE[6],
        Color::Gray => CGA_PALETTE[7],
        Color::DarkGray => CGA_PALETTE[8],
        Color::LightBlue => CGA_PALETTE[9],
        Color::LightGreen => CGA_PALETTE[10],
        Color::LightCyan => CGA_PALETTE[11],
        Color::LightRed => CGA_PALETTE[12],
        Color::LightMagenta => CGA_PALETTE[13],
        Color::LightYellow => CGA_PALETTE[14],
        Color::White => CGA_PALETTE[15],
        Color::Indexed(idx) => CGA_PALETTE[(idx & 0x0F) as usize],
    }
}

/// Runs `worker` on a background thread while driving the native `winit` +
/// `softbuffer` window on the main thread.
pub fn run_with_window<F, R>(initial_prefs: DisplayPrefs, worker: F) -> Result<R, WindowError>
where
    F: FnOnce(WindowHandle) -> R + Send + 'static,
    R: Send + 'static,
{
    let event_loop = EventLoop::<HostCommand>::with_user_event()
        .build()
        .map_err(|err| WindowError::Init(err.to_string()))?;
    let proxy = event_loop.create_proxy();

    let shared = Arc::new(SharedState {
        screen: Mutex::new(GuiScreen::new()),
        fullscreen: AtomicBool::new(initial_prefs.fullscreen),
        scanlines: AtomicU8::new(encode_scanlines(initial_prefs.scanlines)),
        aspect: AtomicU8::new(encode_aspect(initial_prefs.aspect)),
        closed: AtomicBool::new(false),
    });

    let (event_tx, event_rx) = mpsc::channel();
    let handle = WindowHandle {
        shared: Arc::clone(&shared),
        proxy: proxy.clone(),
        events: event_rx,
    };

    let worker_proxy = proxy;
    let join_handle = thread::spawn(move || {
        let outcome = panic::catch_unwind(AssertUnwindSafe(move || worker(handle)));
        let _ = worker_proxy.send_event(HostCommand::Exit);
        outcome
    });

    let mut app = WindowApp {
        shared,
        event_tx,
        window: None,
        surface: None,
        renderer: SoftwareRenderer::new(),
        modifiers: ModifiersState::empty(),
        blink_on: true,
        next_blink: Instant::now() + CURSOR_BLINK_INTERVAL,
        worker_exited: false,
        init_error: None,
    };

    let loop_result = event_loop
        .run_app(&mut app)
        .map_err(|err| WindowError::EventLoop(err.to_string()));

    // Ensure the worker stops if the event loop exited early.
    app.shared.closed.store(true, Ordering::Release);
    let _ = app.event_tx.send(WindowEvent::CloseRequested);
    drop(app.event_tx);

    let worker_outcome = join_handle.join();
    if let Some(error) = app.init_error {
        return Err(error);
    }
    loop_result?;

    match worker_outcome {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(payload)) => panic::resume_unwind(payload),
        Err(payload) => panic::resume_unwind(payload),
    }
}

struct WindowApp {
    shared: Arc<SharedState>,
    event_tx: mpsc::Sender<WindowEvent>,
    window: Option<Arc<Window>>,
    surface: Option<Surface<Arc<Window>, Arc<Window>>>,
    renderer: SoftwareRenderer,
    modifiers: ModifiersState,
    blink_on: bool,
    next_blink: Instant,
    worker_exited: bool,
    init_error: Option<WindowError>,
}

/// Selects a crisp physical-pixel inner window size for `aspect` given an
/// optional monitor physical resolution `(width, height)`.
///
/// - 1080p / 1440p monitors: `1280x960` (`4:3 CRT`, exact 2x horizontal) or
///   `1280x700` (`Native`, exact 2x both axes).
/// - 4K+ monitors (`>= 3200x1800`): `1920x1440` (`4:3 CRT`, exact 3x horizontal)
///   or `2560x1400` (`Native`, exact 4x both axes).
/// - Smaller displays: largest matching aspect ratio fitting inside available
///   desktop space, floored at `MIN_WINDOW_WIDTH x MIN_WINDOW_HEIGHT`.
pub(crate) fn preferred_window_size(monitor: Option<(u32, u32)>, aspect: AspectMode) -> (u32, u32) {
    let (default_w, default_h, aspect_w, aspect_h): (u32, u32, u64, u64) = match aspect {
        AspectMode::Crt4x3 => (DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT, 4, 3),
        AspectMode::Native => (
            DEFAULT_NATIVE_WINDOW_WIDTH,
            DEFAULT_NATIVE_WINDOW_HEIGHT,
            LOGICAL_WIDTH as u64,
            LOGICAL_HEIGHT as u64,
        ),
    };

    let Some((mon_w, mon_h)) = monitor else {
        return (default_w, default_h);
    };

    // Reserve modest space for OS window chrome and taskbar (~32px horizontal,
    // ~100px vertical) so 1280x960 fits cleanly on 1920x1080 displays.
    let avail_w = mon_w.saturating_sub(32);
    let avail_h = mon_h.saturating_sub(100);

    // On 4K+ monitors, step up to a larger exact-integer-width preset so the
    // initial window feels proportional on high-DPI displays.
    if mon_w >= 3200 && mon_h >= 1800 {
        let hi_presets: &[(u32, u32)] = match aspect {
            AspectMode::Crt4x3 => &[(1920, 1440), (default_w, default_h)],
            AspectMode::Native => &[(2560, 1400), (1920, 1050), (default_w, default_h)],
        };
        for &(w, h) in hi_presets {
            if w <= avail_w && h <= avail_h {
                return (w, h);
            }
        }
    }

    if default_w <= avail_w && default_h <= avail_h {
        return (default_w, default_h);
    }

    if avail_w >= MIN_WINDOW_WIDTH && avail_h >= MIN_WINDOW_HEIGHT {
        let cap_w = default_w.min(avail_w);
        let cap_h = default_h.min(avail_h);
        let (w, h) = if u64::from(cap_w) * aspect_h >= u64::from(cap_h) * aspect_w {
            (((u64::from(cap_h) * aspect_w) / aspect_h) as u32, cap_h)
        } else {
            (cap_w, ((u64::from(cap_w) * aspect_h) / aspect_w) as u32)
        };
        return (w.max(MIN_WINDOW_WIDTH), h.max(MIN_WINDOW_HEIGHT));
    }

    (default_w, default_h)
}

impl WindowApp {
    fn compute_initial_size(event_loop: &ActiveEventLoop, aspect: AspectMode) -> PhysicalSize<u32> {
        let monitor = event_loop
            .primary_monitor()
            .or_else(|| event_loop.available_monitors().next())
            .map(|m| (m.size().width, m.size().height));
        let (w, h) = preferred_window_size(monitor, aspect);
        PhysicalSize::new(w, h)
    }

    fn apply_fullscreen(&self, fullscreen: bool) {
        if let Some(window) = self.window.as_ref() {
            let mode = fullscreen.then_some(Fullscreen::Borderless(None));
            window.set_fullscreen(mode);
            window.request_redraw();
        }
    }

    fn toggle_fullscreen(&mut self) {
        let next = !self.shared.fullscreen.load(Ordering::Acquire);
        self.shared.fullscreen.store(next, Ordering::Release);
        self.apply_fullscreen(next);
        let prefs = DisplayPrefs {
            fullscreen: next,
            scanlines: decode_scanlines(self.shared.scanlines.load(Ordering::Acquire)),
            aspect: decode_aspect(self.shared.aspect.load(Ordering::Acquire)),
        };
        let _ = prefs::save(prefs);
        let _ = self.event_tx.send(WindowEvent::FullscreenChanged(next));
    }

    fn has_blinking_content(&self) -> bool {
        if let Ok(screen) = self.shared.screen.lock() {
            if screen.cursor().is_some() {
                return true;
            }
            for y in 0..SCREEN_HEIGHT as u16 {
                for x in 0..SCREEN_WIDTH as u16 {
                    if screen.cell(x, y).is_some_and(|cell| cell.blink) {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn redraw(&mut self) {
        let (Some(window), Some(surface)) = (self.window.as_ref(), self.surface.as_mut()) else {
            return;
        };
        let PhysicalSize { width, height } = window.inner_size();
        let (Some(nz_w), Some(nz_h)) = (NonZeroU32::new(width), NonZeroU32::new(height)) else {
            return;
        };
        if surface.resize(nz_w, nz_h).is_err() {
            return;
        }
        let Ok(mut buffer) = surface.buffer_mut() else {
            return;
        };
        let screen = match self.shared.screen.lock() {
            Ok(guard) => guard.clone(),
            Err(_) => return,
        };
        let scanlines = decode_scanlines(self.shared.scanlines.load(Ordering::Acquire));
        let aspect = decode_aspect(self.shared.aspect.load(Ordering::Acquire));
        self.renderer.rasterize(&screen, self.blink_on);
        self.renderer
            .present_with_aspect(&mut buffer, width, height, scanlines, aspect);
        let _ = buffer.present();
    }
}

impl ApplicationHandler<HostCommand> for WindowApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let aspect = decode_aspect(self.shared.aspect.load(Ordering::Acquire));
        let initial_size = Self::compute_initial_size(event_loop, aspect);
        let fullscreen = self.shared.fullscreen.load(Ordering::Acquire);
        let mut attrs = WindowAttributes::default()
            .with_title("ZZT")
            .with_window_icon(player_window_icon())
            .with_inner_size(initial_size)
            .with_min_inner_size(PhysicalSize::new(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT));
        if fullscreen {
            attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        let window = match event_loop.create_window(attrs) {
            Ok(window) => Arc::new(window),
            Err(err) => {
                self.init_error =
                    Some(WindowError::Init(format!("could not create window: {err}")));
                event_loop.exit();
                return;
            }
        };
        let context = match Context::new(Arc::clone(&window)) {
            Ok(context) => context,
            Err(err) => {
                self.init_error = Some(WindowError::Init(format!(
                    "could not initialize graphics context: {err}"
                )));
                event_loop.exit();
                return;
            }
        };
        let surface = match Surface::new(&context, Arc::clone(&window)) {
            Ok(surface) => surface,
            Err(err) => {
                self.init_error = Some(WindowError::Init(format!(
                    "could not initialize graphics surface: {err}"
                )));
                event_loop.exit();
                return;
            }
        };
        self.surface = Some(surface);
        window.request_redraw();
        self.window = Some(window);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: HostCommand) {
        match event {
            HostCommand::Redraw => {
                if let Some(window) = self.window.as_ref() {
                    window.request_redraw();
                }
            }
            HostCommand::SetFullscreen(fullscreen) => {
                self.apply_fullscreen(fullscreen);
            }
            HostCommand::SetAspect(aspect) => {
                if let Some(window) = self.window.as_ref() {
                    if window.fullscreen().is_none() && !window.is_maximized() {
                        let monitor = window
                            .current_monitor()
                            .or_else(|| event_loop.primary_monitor())
                            .map(|m| (m.size().width, m.size().height));
                        let (w, h) = preferred_window_size(monitor, aspect);
                        let _ = window.request_inner_size(PhysicalSize::new(w, h));
                    }
                    window.request_redraw();
                }
            }
            HostCommand::Exit => {
                self.worker_exited = true;
                event_loop.exit();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WinitWindowEvent,
    ) {
        match event {
            WinitWindowEvent::CloseRequested => {
                self.shared.closed.store(true, Ordering::Release);
                let _ = self.event_tx.send(WindowEvent::CloseRequested);
                if self.worker_exited {
                    event_loop.exit();
                }
            }
            WinitWindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
            }
            WinitWindowEvent::Focused(true) => {
                let _ = self.event_tx.send(WindowEvent::FocusGained);
            }
            WinitWindowEvent::Focused(false) => {
                self.modifiers = ModifiersState::empty();
                let _ = self.event_tx.send(WindowEvent::FocusLost);
            }
            WinitWindowEvent::Resized(_) | WinitWindowEvent::ScaleFactorChanged { .. } => {
                if let Some(window) = self.window.as_ref() {
                    window.request_redraw();
                }
            }
            WinitWindowEvent::RedrawRequested => {
                self.redraw();
            }
            WinitWindowEvent::KeyboardInput {
                event: key_event, ..
            } => {
                // Global `Alt+Enter` fullscreen toggle (ignored on release and
                // repeat, and never forwarded into ZZT's input buffer).
                if is_alt_enter(&key_event, self.modifiers) {
                    if key_event.state == ElementState::Pressed && !key_event.repeat {
                        self.toggle_fullscreen();
                    }
                    return;
                }
                if let Some(ct_key) = map_winit_key(&key_event, self.modifiers) {
                    let _ = self.event_tx.send(WindowEvent::Key(ct_key));
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.worker_exited {
            event_loop.exit();
            return;
        }
        if self.has_blinking_content() {
            let now = Instant::now();
            if now >= self.next_blink {
                self.blink_on = !self.blink_on;
                self.next_blink = now + CURSOR_BLINK_INTERVAL;
                if let Some(window) = self.window.as_ref() {
                    window.request_redraw();
                }
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(self.next_blink));
        } else {
            self.blink_on = true;
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

fn is_alt_enter(event: &WinitKeyEvent, modifiers: ModifiersState) -> bool {
    modifiers.alt_key()
        && !modifiers.control_key()
        && !modifiers.super_key()
        && (matches!(event.logical_key, Key::Named(NamedKey::Enter))
            || matches!(
                event.physical_key,
                PhysicalKey::Code(WinitKeyCode::Enter | WinitKeyCode::NumpadEnter)
            ))
}

/// Converts a `winit` keyboard event + modifier state into the equivalent
/// `crossterm::event::KeyEvent` expected by ZZT's TUI and editor loops.
pub(crate) fn map_winit_key(
    event: &WinitKeyEvent,
    modifiers: ModifiersState,
) -> Option<CtKeyEvent> {
    let kind = match event.state {
        ElementState::Pressed if event.repeat => KeyEventKind::Repeat,
        ElementState::Pressed => KeyEventKind::Press,
        ElementState::Released => KeyEventKind::Release,
    };

    let mut ct_mods = KeyModifiers::NONE;
    if modifiers.shift_key() {
        ct_mods |= KeyModifiers::SHIFT;
    }
    if modifiers.control_key() {
        ct_mods |= KeyModifiers::CONTROL;
    }
    if modifiers.alt_key() {
        ct_mods |= KeyModifiers::ALT;
    }

    // Track Shift press/release as modifier key events so `HeldKeys` updates
    // live Shift state even while a direction key is held.
    if let PhysicalKey::Code(physical) = event.physical_key {
        match physical {
            WinitKeyCode::ShiftLeft => {
                return Some(CtKeyEvent {
                    code: CtKeyCode::Modifier(ModifierKeyCode::LeftShift),
                    modifiers: ct_mods,
                    kind,
                    state: KeyEventState::NONE,
                });
            }
            WinitKeyCode::ShiftRight => {
                return Some(CtKeyEvent {
                    code: CtKeyCode::Modifier(ModifierKeyCode::RightShift),
                    modifiers: ct_mods,
                    kind,
                    state: KeyEventState::NONE,
                });
            }
            _ => {}
        }
    }

    // On macOS/some layouts, `Alt+<letter>` or `Ctrl+<letter>` may alter
    // `logical_key` (e.g. Option+P -> 'π', Ctrl+C -> '\x03'). Recover the
    // base ASCII letter from the physical key when pure Ctrl or pure Alt is
    // held (skipping Ctrl+Alt / AltGr so European symbols keep their character).
    if (modifiers.alt_key() ^ modifiers.control_key())
        && let PhysicalKey::Code(physical) = event.physical_key
        && let Some(ch) = physical_ascii_letter(physical)
    {
        let ch = if modifiers.shift_key() {
            ch.to_ascii_uppercase()
        } else {
            ch
        };
        return Some(CtKeyEvent {
            code: CtKeyCode::Char(ch),
            modifiers: ct_mods,
            kind,
            state: KeyEventState::NONE,
        });
    }

    let code = match &event.logical_key {
        Key::Named(named) => match named {
            NamedKey::Enter => CtKeyCode::Enter,
            NamedKey::Escape => CtKeyCode::Esc,
            NamedKey::Backspace => CtKeyCode::Backspace,
            NamedKey::Tab => CtKeyCode::Tab,
            NamedKey::Space => CtKeyCode::Char(' '),
            NamedKey::ArrowUp => CtKeyCode::Up,
            NamedKey::ArrowDown => CtKeyCode::Down,
            NamedKey::ArrowLeft => CtKeyCode::Left,
            NamedKey::ArrowRight => CtKeyCode::Right,
            NamedKey::PageUp => CtKeyCode::PageUp,
            NamedKey::PageDown => CtKeyCode::PageDown,
            NamedKey::Home => CtKeyCode::Home,
            NamedKey::End => CtKeyCode::End,
            NamedKey::Insert => CtKeyCode::Insert,
            NamedKey::Delete => CtKeyCode::Delete,
            NamedKey::F1 => CtKeyCode::F(1),
            NamedKey::F2 => CtKeyCode::F(2),
            NamedKey::F3 => CtKeyCode::F(3),
            NamedKey::F4 => CtKeyCode::F(4),
            NamedKey::F5 => CtKeyCode::F(5),
            NamedKey::F6 => CtKeyCode::F(6),
            NamedKey::F7 => CtKeyCode::F(7),
            NamedKey::F8 => CtKeyCode::F(8),
            NamedKey::F9 => CtKeyCode::F(9),
            NamedKey::F10 => CtKeyCode::F(10),
            NamedKey::F11 => CtKeyCode::F(11),
            NamedKey::F12 => CtKeyCode::F(12),
            _ => return None,
        },
        Key::Character(text) => {
            let mut chars = text.chars();
            let ch = chars.next()?;
            if chars.next().is_some() {
                return None;
            }
            CtKeyCode::Char(ch)
        }
        _ => return None,
    };

    Some(CtKeyEvent {
        code,
        modifiers: ct_mods,
        kind,
        state: KeyEventState::NONE,
    })
}

/// Renders the authentic ZZT Player Character (white CP437 `0x02` smiley on
/// IBM CGA dark blue `#0000AA`) as a 64x64 RGBA bitmap for the native OS
/// window/taskbar icon.
fn player_icon_rgba_64() -> Vec<u8> {
    const SIZE: usize = 64;
    const SCALE: usize = 6; // 8*6 = 48 wide, 9*6 = 54 tall
    const OX: usize = (SIZE - 8 * SCALE) / 2; // 8
    const OY: usize = (SIZE - 9 * SCALE) / 2; // 5
    const BG: [u8; 4] = [0x00, 0x00, 0xAA, 0xFF];
    const FG: [u8; 4] = [0xFF, 0xFF, 0xFF, 0xFF];

    let glyph = &CP437_FONT_8X14[0x02];
    let mut rgba = Vec::with_capacity(SIZE * SIZE * 4);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let fg = if (OX..OX + 8 * SCALE).contains(&x) && (OY..OY + 9 * SCALE).contains(&y) {
                let gx = (x - OX) / SCALE;
                let gy = (y - OY) / SCALE;
                let row_bits = glyph[2 + gy];
                ((row_bits >> (7 - gx)) & 1) != 0
            } else {
                false
            };
            rgba.extend_from_slice(if fg { &FG } else { &BG });
        }
    }
    rgba
}

fn player_window_icon() -> Option<Icon> {
    Icon::from_rgba(player_icon_rgba_64(), 64, 64).ok()
}

fn physical_ascii_letter(code: WinitKeyCode) -> Option<char> {
    match code {
        WinitKeyCode::KeyA => Some('a'),
        WinitKeyCode::KeyB => Some('b'),
        WinitKeyCode::KeyC => Some('c'),
        WinitKeyCode::KeyD => Some('d'),
        WinitKeyCode::KeyE => Some('e'),
        WinitKeyCode::KeyF => Some('f'),
        WinitKeyCode::KeyG => Some('g'),
        WinitKeyCode::KeyH => Some('h'),
        WinitKeyCode::KeyI => Some('i'),
        WinitKeyCode::KeyJ => Some('j'),
        WinitKeyCode::KeyK => Some('k'),
        WinitKeyCode::KeyL => Some('l'),
        WinitKeyCode::KeyM => Some('m'),
        WinitKeyCode::KeyN => Some('n'),
        WinitKeyCode::KeyO => Some('o'),
        WinitKeyCode::KeyP => Some('p'),
        WinitKeyCode::KeyQ => Some('q'),
        WinitKeyCode::KeyR => Some('r'),
        WinitKeyCode::KeyS => Some('s'),
        WinitKeyCode::KeyT => Some('t'),
        WinitKeyCode::KeyU => Some('u'),
        WinitKeyCode::KeyV => Some('v'),
        WinitKeyCode::KeyW => Some('w'),
        WinitKeyCode::KeyX => Some('x'),
        WinitKeyCode::KeyY => Some('y'),
        WinitKeyCode::KeyZ => Some('z'),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferred_window_size_picks_exact_multiples_for_1080p_1440p_and_4k() {
        // 1080p and 1440p use exact 2x horizontal (1280x960) and 2x Native (1280x700).
        assert_eq!(
            preferred_window_size(Some((1920, 1080)), AspectMode::Crt4x3),
            (1280, 960)
        );
        assert_eq!(
            preferred_window_size(Some((1920, 1080)), AspectMode::Native),
            (1280, 700)
        );
        assert_eq!(
            preferred_window_size(Some((2560, 1440)), AspectMode::Crt4x3),
            (1280, 960)
        );
        assert_eq!(
            preferred_window_size(Some((2560, 1440)), AspectMode::Native),
            (1280, 700)
        );

        // 4K steps up to exact 3x horizontal (1920x1440) and exact 4x Native (2560x1400).
        assert_eq!(
            preferred_window_size(Some((3840, 2160)), AspectMode::Crt4x3),
            (1920, 1440)
        );
        assert_eq!(
            preferred_window_size(Some((3840, 2160)), AspectMode::Native),
            (2560, 1400)
        );

        // Smaller 1366x768 laptop fits inside available height cleanly.
        let (w, h) = preferred_window_size(Some((1366, 768)), AspectMode::Crt4x3);
        assert!(w <= 1334 && h <= 668);
        assert!(w >= MIN_WINDOW_WIDTH && h >= MIN_WINDOW_HEIGHT);
    }

    // ADR 0069 / DIV-248: native window icon renders the authentic ZZT Player
    // Character (white CP437 0x02 on IBM CGA dark blue #0000AA).
    #[test]
    fn player_window_icon_renders_white_smiley_on_cga_blue() {
        let rgba = player_icon_rgba_64();
        assert_eq!(rgba.len(), 64 * 64 * 4);
        let px = |x: usize, y: usize| {
            let i = (y * 64 + x) * 4;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        // Corner background is CGA dark blue (#0000AA).
        assert_eq!(px(0, 0), [0x00, 0x00, 0xAA, 0xFF]);
        // Center of the face (gx=4, gy=3 -> x=32, y=23) is white (#FFFFFF).
        assert_eq!(px(32, 23), [0xFF, 0xFF, 0xFF, 0xFF]);
        // Left eye (gx=2, gy=2 -> x=20, y=17) and right eye (gx=5, gy=2 -> x=38, y=17) are blue.
        assert_eq!(px(20, 17), [0x00, 0x00, 0xAA, 0xFF]);
        assert_eq!(px(38, 17), [0x00, 0x00, 0xAA, 0xFF]);
        assert!(player_window_icon().is_some());
    }
}
