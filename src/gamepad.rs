//! Cross-platform joystick and gamepad input (`gilrs` + Windows `--tui`
//! XInput fallback, ADR 0072).
//!
//! Reference: `SRC/INPUT.PAS:243-272` maps a 2-axis joystick onto 4-way
//! `InputDeltaX`/`InputDeltaY` movement using dominant-axis selection with a
//! 50% center deadzone (`JoystickXMin/Max div 2`), maps the fire button to
//! `InputShiftPressed` with the `InputShiftAccepted` latch (`TXTWIND.PAS:292`,
//! `EDITOR.PAS:684`), and paces non-tick loops (`35 ms` text windows, `45 ms`
//! speed slider, `70 ms` editor).
//!
//! The port keeps keyboard and controller active simultaneously (keyboard takes
//! precedence when both produce input on the same cycle, matching
//! `INPUT.PAS:239-243`) and extends modern gamepads with couch-playable button
//! bindings across title, play, text windows, configuration, and the editor.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use gilrs::{Axis, Button, Gilrs};

/// Analog stick activation threshold matching `SRC/INPUT.PAS:250-264`
/// (`JoystickXMin/Max div 2`, half deflection from center).
pub const STICK_DEADZONE: f32 = 0.5;

/// Reference joystick scroll delay in `TextWindowSelect` (`SRC/TXTWIND.PAS:360`).
pub const TEXT_WINDOW_REPEAT: Duration = Duration::from_millis(35);

/// Reference joystick repeat delay in `SidebarPromptSlider` (`SRC/GAME.PAS:481`).
pub const SLIDER_REPEAT: Duration = Duration::from_millis(45);

/// Reference joystick cursor delay in `EditorLoop` (`SRC/EDITOR.PAS:712`).
pub const EDITOR_REPEAT: Duration = Duration::from_millis(70);

/// Initial hold delay before repeating in menus/text windows/editor so a quick
/// nudge moves one row/tile instead of jumping two.
pub const MENU_INITIAL_DELAY: Duration = Duration::from_millis(220);

/// Minimum interval between continuous joystick play steps when
/// `TickTimeDuration == 0` (speed `0` / post-death `? +health` revival),
/// matching one 18.2 Hz PIT tick (`DIV-099`).
pub const SPEED_ZERO_PLAY_REPEAT: Duration = Duration::from_millis(55);

/// Opaque session-stable identifier for a connected controller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ControllerId(pub u64);

/// Metadata for one connected controller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControllerInfo {
    pub id: ControllerId,
    pub name: String,
}

/// Which controller (if any) is active alongside the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ControllerSelection {
    /// Automatically follow the first connected controller (hotplug-friendly).
    #[default]
    Auto,
    /// Lock onto a specific connected controller.
    Device(ControllerId),
    /// Ignore all controllers (keyboard only).
    Off,
}

/// Active UI context controlling how couch-playable buttons map to ZZT keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GamepadContext {
    /// Active unpaused play (`ElementPlayerTick`).
    Play,
    /// Paused play (any direction immediately unpauses and moves/shoots).
    Paused,
    /// Scrollable text window, help viewer, About, High Scores, or file picker.
    TextWindow,
    /// Confirmation prompt (`End this game?`, `Quit?`, `Save first?`, etc.).
    YesNoPrompt,
    /// Text input prompt (save filename, debug command, high-score name).
    TextPrompt,
    /// Title-screen game-speed slider (`S`).
    SpeedSlider,
    /// Title / monitor menu.
    TitleMonitor,
    /// `Game Configuration` screen.
    Configure,
    /// Board editor.
    Editor,
}

/// Hardware-independent normalized controller state.
///
/// Axes use ZZT screen coordinates: `+x` is right, `+y` is down.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GamepadSnapshot {
    pub left_x: f32,
    pub left_y: f32,
    pub right_x: f32,
    pub right_y: f32,
    pub dpad_up: bool,
    pub dpad_down: bool,
    pub dpad_left: bool,
    pub dpad_right: bool,
    /// Primary action / shoot (`A` / Cross / Button 1).
    pub south: bool,
    /// Cancel / back (`B` / Circle / Button 2).
    pub east: bool,
    /// Torch / secondary (`X` / Square).
    pub west: bool,
    /// Help / tertiary (`Y` / Triangle).
    pub north: bool,
    /// Pause / Play (`Start` / Options / Menu).
    pub start: bool,
    /// Save / Speed (`Select` / Back / View).
    pub select: bool,
    /// Left shoulder (`LB` / L1).
    pub left_bumper: bool,
    /// Right shoulder (`RB` / R1).
    pub right_bumper: bool,
    /// Right analog trigger (`RT` / R2), acting as an alternate fire button.
    pub right_trigger: bool,
}

impl GamepadSnapshot {
    /// Returns true if the primary fire/accept button (`A` or `RT`) is held.
    pub fn fire_held(&self) -> bool {
        self.south || self.right_trigger
    }

    /// 4-way movement direction from D-pad (priority) or left analog stick
    /// using `SRC/INPUT.PAS:249-265` dominant-axis rules.
    pub fn move_direction(&self) -> Option<(i16, i16)> {
        dpad_direction(
            self.dpad_up,
            self.dpad_down,
            self.dpad_left,
            self.dpad_right,
        )
        .or_else(|| cardinal_direction(self.left_x, self.left_y, STICK_DEADZONE))
    }

    /// 4-way twin-stick shoot direction from the right analog stick.
    pub fn aim_direction(&self) -> Option<(i16, i16)> {
        cardinal_direction(self.right_x, self.right_y, STICK_DEADZONE)
    }
}

/// Converts a 2D analog stick vector (`+x` right, `+y` down) into a 4-way
/// cardinal delta, matching `SRC/INPUT.PAS:249-265`.
pub fn cardinal_direction(x: f32, y: f32, deadzone: f32) -> Option<(i16, i16)> {
    let ax = x.abs();
    let ay = y.abs();
    if ax > ay {
        if x <= -deadzone {
            Some((-1, 0))
        } else if x >= deadzone {
            Some((1, 0))
        } else {
            None
        }
    } else if y <= -deadzone {
        Some((0, -1))
    } else if y >= deadzone {
        Some((0, 1))
    } else {
        None
    }
}

/// Converts digital D-pad switches into a 4-way cardinal delta. Opposing
/// buttons on the same axis cancel out; vertical wins ties cleanly.
pub fn dpad_direction(up: bool, down: bool, left: bool, right: bool) -> Option<(i16, i16)> {
    let dx = i16::from(right) - i16::from(left);
    let dy = i16::from(down) - i16::from(up);
    if dy != 0 {
        Some((0, dy))
    } else if dx != 0 {
        Some((dx, 0))
    } else {
        None
    }
}

fn arrow_key(direction: (i16, i16), shift: bool) -> KeyEvent {
    let code = match direction {
        (0, -1) => KeyCode::Up,
        (0, 1) => KeyCode::Down,
        (-1, 0) => KeyCode::Left,
        (1, 0) => KeyCode::Right,
        _ => KeyCode::Null,
    };
    let modifiers = if shift {
        KeyModifiers::SHIFT
    } else {
        KeyModifiers::NONE
    };
    KeyEvent::new_with_kind(code, modifiers, KeyEventKind::Press)
}

fn plain_key(code: KeyCode) -> KeyEvent {
    KeyEvent::new_with_kind(code, KeyModifiers::NONE, KeyEventKind::Press)
}

/// Pure, hardware-free gamepad-to-ZZT state machine.
///
/// Tracks rising edges, the reference `InputShiftAccepted` latch
/// (`SRC/INPUT.PAS:267-272`, `TXTWIND.PAS:292`, `EDITOR.PAS:684`), inter-tick
/// tap latches for play mode, and repeat pacing for non-tick menus/editor.
#[derive(Debug, Default)]
pub struct GamepadMapper {
    prev: GamepadSnapshot,
    /// Reference `InputShiftAccepted` latch: after `A` confirms a window,
    /// prompt, or tile action, keep it latched until physically released so a
    /// held button does not immediately trigger the next screen or shoot.
    shift_accepted: bool,
    /// Brief D-pad/stick tap observed between two play ticks so fast taps at
    /// slower game speeds are never dropped.
    pending_play_move: Option<(i16, i16)>,
    /// Brief right-stick aim tap observed between two play ticks.
    pending_play_aim: Option<(i16, i16)>,
    /// Brief fire tap observed between two play ticks.
    pending_play_fire: bool,
    /// Last time a continuous play-cycle input fired (used to cap speed 0).
    last_play_step: Option<Instant>,
    /// Direction currently held for menu/editor/paused repeat pacing.
    repeat_dir: Option<(i16, i16)>,
    repeat_started: Option<Instant>,
    repeat_last: Option<Instant>,
    last_context: Option<GamepadContext>,
    /// Track whether the config screen's video toggle alternates C/M.
    config_mono_toggle: bool,
}

impl GamepadMapper {
    pub fn new() -> Self {
        Self::default()
    }

    /// Resets transient repeat and pending tap state (for example on focus
    /// loss or controller change) while keeping held buttons latched until
    /// released so regaining focus with a button down does not fire spuriously.
    pub fn clear(&mut self) {
        self.pending_play_move = None;
        self.pending_play_aim = None;
        self.pending_play_fire = false;
        self.repeat_dir = None;
        self.repeat_started = None;
        self.repeat_last = None;
        self.last_play_step = None;
        if self.prev.fire_held() {
            self.shift_accepted = true;
        }
    }

    /// Synchronizes the `X` (Color/Mono toggle) state on the configuration
    /// screen so pressing `X` toggles away from the currently active video mode.
    pub fn set_config_monochrome(&mut self, monochrome: bool) {
        self.config_mono_toggle = monochrome;
    }

    /// Processes a new snapshot in `ctx` at `now` and returns any discrete
    /// events (button presses, menu/editor/paused navigation).
    ///
    /// In `GamepadContext::Play`, movement and shooting are NOT emitted here;
    /// they are latched and consumed at the cycle boundary by
    /// [`Self::poll_play_cycle`] (`SRC/GAME.PAS:1589`).
    pub fn poll_discrete(
        &mut self,
        snap: GamepadSnapshot,
        ctx: GamepadContext,
        now: Instant,
    ) -> Vec<KeyEvent> {
        let mut events = Vec::new();
        let prev = self.prev;

        if self.last_context != Some(ctx) {
            self.last_context = Some(ctx);
            self.repeat_dir = None;
            self.repeat_started = None;
            self.repeat_last = None;
            if ctx != GamepadContext::Play {
                self.pending_play_move = None;
                self.pending_play_aim = None;
                self.pending_play_fire = false;
            }
        }

        // Release the `InputShiftAccepted` latch only when the fire button is
        // physically released (`SRC/INPUT.PAS:267-272`).
        if !snap.fire_held() {
            self.shift_accepted = false;
        }

        let fire_pressed = snap.fire_held() && !prev.fire_held() && !self.shift_accepted;
        let east_pressed = snap.east && !prev.east;
        let west_pressed = snap.west && !prev.west;
        let north_pressed = snap.north && !prev.north;
        let start_pressed = snap.start && !prev.start;
        let select_pressed = snap.select && !prev.select;
        let lb_pressed = snap.left_bumper && !prev.left_bumper;
        let rb_pressed = snap.right_bumper && !prev.right_bumper;

        let move_dir = snap.move_direction();
        let prev_move_dir = prev.move_direction();
        let aim_dir = snap.aim_direction();
        let prev_aim_dir = prev.aim_direction();

        match ctx {
            GamepadContext::Play => {
                // Latch fresh directional/fire taps so slow ZZT speeds never
                // drop a quick nudge between cycles.
                if move_dir.is_some() && move_dir != prev_move_dir {
                    self.pending_play_move = move_dir;
                }
                if aim_dir.is_some() && aim_dir != prev_aim_dir {
                    self.pending_play_aim = aim_dir;
                }
                if fire_pressed {
                    self.pending_play_fire = true;
                }

                // Couch-playable discrete play actions (queued via InputBuffer).
                if east_pressed {
                    events.push(plain_key(KeyCode::Esc));
                }
                if west_pressed || rb_pressed {
                    events.push(plain_key(KeyCode::Char('t')));
                }
                if north_pressed {
                    events.push(plain_key(KeyCode::Char('h')));
                }
                if start_pressed {
                    events.push(plain_key(KeyCode::Char('p')));
                }
                if select_pressed {
                    events.push(plain_key(KeyCode::Char('s')));
                }
                if lb_pressed {
                    events.push(plain_key(KeyCode::Char('b')));
                }
            }
            GamepadContext::Paused => {
                // Pushing any direction while paused immediately unpauses and
                // moves (or shoots if fire is held, `SRC/GAME.PAS:1544-1567`).
                if let Some(dir) = aim_dir {
                    if aim_dir != prev_aim_dir {
                        events.push(arrow_key(dir, true));
                    }
                } else if let Some(dir) = move_dir
                    && move_dir != prev_move_dir
                {
                    let shoot = snap.fire_held() && !self.shift_accepted;
                    events.push(arrow_key(dir, shoot));
                }
                if east_pressed {
                    events.push(plain_key(KeyCode::Esc));
                }
                if lb_pressed {
                    events.push(plain_key(KeyCode::Char('b')));
                }
            }
            GamepadContext::TextWindow => {
                // Vertical navigation paced at the reference 35 ms delay
                // (`SRC/TXTWIND.PAS:360`). Allow right stick scroll too.
                let nav_dir = move_dir
                    .filter(|(_, dy)| *dy != 0)
                    .or_else(|| aim_dir.filter(|(_, dy)| *dy != 0));
                if let Some(dir) = self.pace_direction(nav_dir, TEXT_WINDOW_REPEAT, now) {
                    events.push(arrow_key(dir, false));
                }
                if fire_pressed {
                    self.shift_accepted = true;
                    events.push(plain_key(KeyCode::Enter));
                } else if start_pressed {
                    events.push(plain_key(KeyCode::Enter));
                }
                if east_pressed {
                    events.push(plain_key(KeyCode::Esc));
                }
                if lb_pressed {
                    events.push(plain_key(KeyCode::PageUp));
                }
                if rb_pressed {
                    events.push(plain_key(KeyCode::PageDown));
                }
            }
            GamepadContext::YesNoPrompt => {
                if fire_pressed {
                    self.shift_accepted = true;
                    events.push(plain_key(KeyCode::Char('y')));
                } else if start_pressed {
                    events.push(plain_key(KeyCode::Char('y')));
                }
                if east_pressed {
                    events.push(plain_key(KeyCode::Char('n')));
                }
            }
            GamepadContext::TextPrompt => {
                if fire_pressed {
                    self.shift_accepted = true;
                    events.push(plain_key(KeyCode::Enter));
                } else if start_pressed {
                    events.push(plain_key(KeyCode::Enter));
                }
                if east_pressed {
                    events.push(plain_key(KeyCode::Esc));
                }
            }
            GamepadContext::SpeedSlider => {
                // Horizontal slider paced at the reference 45 ms delay
                // (`SRC/GAME.PAS:481`).
                let horiz = move_dir.filter(|(dx, _)| *dx != 0);
                if let Some(dir) = self.pace_direction(horiz, SLIDER_REPEAT, now) {
                    events.push(arrow_key(dir, false));
                }
                if fire_pressed {
                    self.shift_accepted = true;
                    events.push(plain_key(KeyCode::Enter));
                } else if start_pressed {
                    events.push(plain_key(KeyCode::Enter));
                }
                if east_pressed {
                    events.push(plain_key(KeyCode::Esc));
                }
            }
            GamepadContext::TitleMonitor => {
                if fire_pressed {
                    self.shift_accepted = true;
                    events.push(plain_key(KeyCode::Char('p')));
                } else if start_pressed {
                    events.push(plain_key(KeyCode::Char('p')));
                }
                if east_pressed {
                    events.push(plain_key(KeyCode::Esc));
                }
                if west_pressed {
                    events.push(plain_key(KeyCode::Char('w')));
                }
                if north_pressed {
                    events.push(plain_key(KeyCode::Char('r')));
                }
                if select_pressed {
                    events.push(plain_key(KeyCode::Char('s')));
                }
                if lb_pressed {
                    events.push(plain_key(KeyCode::Char('h')));
                }
                if rb_pressed {
                    events.push(plain_key(KeyCode::Char('a')));
                }
            }
            GamepadContext::Configure => {
                if fire_pressed {
                    self.shift_accepted = true;
                    events.push(plain_key(KeyCode::Enter));
                } else if start_pressed {
                    events.push(plain_key(KeyCode::Enter));
                }
                if east_pressed {
                    events.push(plain_key(KeyCode::Esc));
                }
                if west_pressed {
                    self.config_mono_toggle = !self.config_mono_toggle;
                    events.push(plain_key(KeyCode::Char(if self.config_mono_toggle {
                        'm'
                    } else {
                        'c'
                    })));
                }
                if north_pressed {
                    events.push(plain_key(KeyCode::Char('j')));
                }
                if lb_pressed {
                    events.push(plain_key(KeyCode::Char('a')));
                }
                if rb_pressed {
                    events.push(plain_key(KeyCode::Char('s')));
                }
            }
            GamepadContext::Editor => {
                // Editor cursor movement paced at the reference 70 ms delay
                // (`SRC/EDITOR.PAS:712`); holding fire while moving paints
                // tiles (`Shift+arrow`, `EDITOR.PAS:683-714`) and movement
                // clears `InputShiftAccepted` (`713`).
                if let Some(dir) = self.pace_direction(move_dir, EDITOR_REPEAT, now) {
                    let paint = snap.fire_held() && !self.shift_accepted;
                    self.shift_accepted = false;
                    events.push(arrow_key(dir, paint));
                } else if fire_pressed {
                    self.shift_accepted = true;
                    events.push(plain_key(KeyCode::Char(' ')));
                }
                if east_pressed {
                    events.push(plain_key(KeyCode::Esc));
                }
                if west_pressed {
                    events.push(plain_key(KeyCode::Tab));
                }
                if north_pressed {
                    events.push(plain_key(KeyCode::Char('h')));
                }
                if start_pressed {
                    events.push(plain_key(KeyCode::Enter));
                }
                if select_pressed {
                    events.push(plain_key(KeyCode::Char('s')));
                }
                if lb_pressed {
                    events.push(plain_key(KeyCode::Char('p')));
                }
                if rb_pressed {
                    events.push(plain_key(KeyCode::Char('c')));
                }
            }
        }

        self.prev = snap;
        events
    }

    /// Consumes one cycle-boundary movement/shoot input for active play
    /// (`SRC/GAME.PAS:1589`, `SRC/INPUT.PAS:243-272`).
    ///
    /// Call only when the keyboard did not already supply input for this cycle
    /// so keyboard always takes precedence (`SRC/INPUT.PAS:239-243`).
    pub fn poll_play_cycle(
        &mut self,
        snap: GamepadSnapshot,
        tick_time_duration: i16,
        now: Instant,
    ) -> Option<KeyEvent> {
        if !snap.fire_held() {
            self.shift_accepted = false;
        }

        let latched_aim = self.pending_play_aim.take();
        let latched_move = self.pending_play_move.take();
        let latched_fire = std::mem::take(&mut self.pending_play_fire);

        let is_fresh_tap = latched_aim.is_some() || latched_move.is_some() || latched_fire;

        // When `TickTimeDuration == 0` (speed `0` or post-death `? +health`
        // revival), cap continuous held-stick input to one PIT tick (~55 ms)
        // so the player moves at a controllable pace instead of loop speed.
        if tick_time_duration == 0
            && !is_fresh_tap
            && let Some(last) = self.last_play_step
            && now.saturating_duration_since(last) < SPEED_ZERO_PLAY_REPEAT
        {
            return None;
        }

        // 1. Right stick: twin-stick shooting (`Shift + direction`).
        if let Some(dir) = latched_aim.or_else(|| snap.aim_direction()) {
            self.last_play_step = Some(now);
            return Some(arrow_key(dir, true));
        }

        let move_dir = latched_move.or_else(|| snap.move_direction());
        let fire_active = latched_fire || (snap.fire_held() && !self.shift_accepted);

        // 2. Classic ZZT joystick: fire + direction shoots in that direction;
        //    fire centered shoots in last facing direction (`Space`);
        //    direction alone walks (`SRC/ELEMENTS.PAS:1351-1404`).
        let result = match (move_dir, fire_active) {
            (Some(dir), true) => Some(arrow_key(dir, true)),
            (None, true) => Some(plain_key(KeyCode::Char(' '))),
            (Some(dir), false) => Some(arrow_key(dir, false)),
            (None, false) => None,
        };

        if result.is_some() {
            self.last_play_step = Some(now);
        } else {
            self.last_play_step = None;
        }
        result
    }

    fn pace_direction(
        &mut self,
        dir: Option<(i16, i16)>,
        repeat_interval: Duration,
        now: Instant,
    ) -> Option<(i16, i16)> {
        let Some(dir) = dir else {
            self.repeat_dir = None;
            self.repeat_started = None;
            self.repeat_last = None;
            return None;
        };
        if self.repeat_dir != Some(dir) {
            self.repeat_dir = Some(dir);
            self.repeat_started = Some(now);
            self.repeat_last = Some(now);
            return Some(dir);
        }
        let started = self.repeat_started.unwrap_or(now);
        let last = self.repeat_last.unwrap_or(now);
        if now.saturating_duration_since(started) >= MENU_INITIAL_DELAY
            && now.saturating_duration_since(last) >= repeat_interval
        {
            self.repeat_last = Some(now);
            Some(dir)
        } else {
            None
        }
    }
}

/// Label displayed on the `Game Configuration` screen when no controller is
/// plugged in.
pub const NO_CONTROLLER_LABEL: &str = "None Available";

/// Label displayed on the `Game Configuration` screen when controllers are
/// explicitly disabled.
pub const CONTROLLER_OFF_LABEL: &str = "Off (Keyboard only)";

/// Resolves the human-readable controller status label and active ID for the
/// current connected list and selection.
pub fn resolve_controller_label(
    connected: &[ControllerInfo],
    selection: ControllerSelection,
) -> String {
    if connected.is_empty() {
        return NO_CONTROLLER_LABEL.to_string();
    }
    match selection {
        ControllerSelection::Off => CONTROLLER_OFF_LABEL.to_string(),
        ControllerSelection::Device(id) => {
            if let Some(info) = connected.iter().find(|c| c.id == id) {
                info.name.clone()
            } else {
                connected[0].name.clone()
            }
        }
        ControllerSelection::Auto => connected[0].name.clone(),
    }
}

/// Computes the next [`ControllerSelection`] when the user presses `J` on
/// `Game Configuration`.
///
/// Cycles through every connected controller in order, then `Off`, then back
/// to the first controller. With zero controllers connected, keeps `Auto`.
pub fn next_controller_selection(
    connected: &[ControllerInfo],
    current: ControllerSelection,
) -> ControllerSelection {
    if connected.is_empty() {
        return ControllerSelection::Auto;
    }
    match current {
        ControllerSelection::Auto => {
            if connected.len() > 1 {
                ControllerSelection::Device(connected[1].id)
            } else {
                ControllerSelection::Off
            }
        }
        ControllerSelection::Device(id) => {
            if let Some(pos) = connected.iter().position(|c| c.id == id) {
                if pos + 1 < connected.len() {
                    ControllerSelection::Device(connected[pos + 1].id)
                } else {
                    ControllerSelection::Off
                }
            } else {
                ControllerSelection::Device(connected[0].id)
            }
        }
        ControllerSelection::Off => ControllerSelection::Device(connected[0].id),
    }
}

/// Selects the active controller ID from `connected` given `selection`.
pub fn active_controller_id(
    connected: &[ControllerInfo],
    selection: ControllerSelection,
) -> Option<ControllerId> {
    if connected.is_empty() {
        return None;
    }
    match selection {
        ControllerSelection::Off => None,
        ControllerSelection::Auto => Some(connected[0].id),
        ControllerSelection::Device(id) => {
            if connected.iter().any(|c| c.id == id) {
                Some(id)
            } else {
                Some(connected[0].id)
            }
        }
    }
}

/// Platform backend holding either `gilrs` (Windows GUI / Linux / macOS) or
/// the Windows `--tui` dynamic XInput poller.
enum Backend {
    Gilrs(Box<Gilrs>),
    #[cfg(windows)]
    WindowsXInput(xinput::XInputReader),
    Unavailable,
}

/// Live desktop gamepad host owned by [`crate::frontend::FrontendSession`].
pub struct GamepadHost {
    backend: Backend,
    mapper: GamepadMapper,
    selection: ControllerSelection,
    focused: bool,
    queued: VecDeque<KeyEvent>,
    #[cfg(windows)]
    is_terminal: bool,
}

impl GamepadHost {
    /// Initializes the best controller backend for the active frontend.
    ///
    /// - Linux / macOS: `gilrs` (`evdev` / `IOKit`) for both GUI and `--tui`.
    /// - Windows GUI: `gilrs` (Windows Gaming Input: covers XInput +
    ///   DirectInput/HID), falling back to dynamic `XInputGetState` if WGI
    ///   initialization fails.
    /// - Windows `--tui`: dynamic `XInputGetState` (WGI requires a focused GUI
    ///   window and drops input in console-only sessions).
    pub fn new(is_graphical: bool) -> Self {
        #[cfg(windows)]
        let backend = if is_graphical {
            match Gilrs::new() {
                Ok(gilrs) => Backend::Gilrs(Box::new(gilrs)),
                Err(_) => match xinput::XInputReader::load() {
                    Some(reader) => Backend::WindowsXInput(reader),
                    None => Backend::Unavailable,
                },
            }
        } else {
            match xinput::XInputReader::load() {
                Some(reader) => Backend::WindowsXInput(reader),
                None => Backend::Unavailable,
            }
        };

        #[cfg(not(windows))]
        let backend = {
            let _ = is_graphical;
            match Gilrs::new() {
                Ok(gilrs) => Backend::Gilrs(Box::new(gilrs)),
                Err(_) => Backend::Unavailable,
            }
        };

        Self {
            backend,
            mapper: GamepadMapper::new(),
            selection: ControllerSelection::Auto,
            focused: true,
            queued: VecDeque::new(),
            #[cfg(windows)]
            is_terminal: !is_graphical,
        }
    }

    /// Updates focus state (GUI focus events). When unfocused, controller
    /// input is ignored and repeat state is cleared.
    pub fn set_focused(&mut self, focused: bool) {
        if self.focused != focused {
            self.focused = focused;
            if !focused {
                self.mapper.clear();
                self.queued.clear();
            }
        }
    }

    pub fn selection(&self) -> ControllerSelection {
        self.selection
    }

    pub fn set_selection(&mut self, selection: ControllerSelection) {
        if self.selection != selection {
            self.selection = selection;
            self.mapper.clear();
            self.queued.clear();
        }
    }

    pub fn set_config_monochrome(&mut self, monochrome: bool) {
        self.mapper.set_config_monochrome(monochrome);
    }

    /// Pumps backend events and returns all currently connected controllers.
    pub fn connected_controllers(&mut self) -> Vec<ControllerInfo> {
        match &mut self.backend {
            Backend::Gilrs(gilrs) => {
                while gilrs.next_event().is_some() {}
                let mut list: Vec<ControllerInfo> = gilrs
                    .gamepads()
                    .filter(|(_, gp)| gp.is_connected())
                    .map(|(id, gp)| ControllerInfo {
                        id: ControllerId(usize::from(id) as u64),
                        name: clean_controller_name(gp.name()),
                    })
                    .collect();
                list.sort_by_key(|info| info.id.0);
                list
            }
            #[cfg(windows)]
            Backend::WindowsXInput(reader) => reader.connected_controllers(),
            Backend::Unavailable => Vec::new(),
        }
    }

    /// True if an enabled controller is currently connected.
    pub fn is_active(&mut self) -> bool {
        let connected = self.connected_controllers();
        active_controller_id(&connected, self.selection).is_some()
    }

    /// Polls hardware state for `ctx` and pops the next discrete event, if any.
    pub fn poll_discrete(&mut self, ctx: GamepadContext) -> Option<KeyEvent> {
        if !self.is_input_focused() {
            self.drain_unfocused();
            return None;
        }
        if let Some(event) = self.queued.pop_front() {
            return Some(event);
        }
        let snap = self.read_active_snapshot()?;
        let events = self.mapper.poll_discrete(snap, ctx, Instant::now());
        self.queued.extend(events);
        self.queued.pop_front()
    }

    /// Consumes one cycle-boundary movement/shoot input for active play.
    pub fn poll_play_cycle(&mut self, tick_time_duration: i16) -> Option<KeyEvent> {
        if !self.is_input_focused() {
            self.drain_unfocused();
            return None;
        }
        let snap = self.read_active_snapshot()?;
        // Also capture any discrete edge presses so `poll_play_cycle` sees
        // up-to-date state even on ticks where `poll_discrete` did not run.
        let events = self
            .mapper
            .poll_discrete(snap, GamepadContext::Play, Instant::now());
        self.queued.extend(events);
        self.mapper
            .poll_play_cycle(snap, tick_time_duration, Instant::now())
    }

    fn is_input_focused(&self) -> bool {
        #[cfg(windows)]
        {
            self.focused && (!self.is_terminal || crate::tui::held_keys::terminal_focused())
        }
        #[cfg(not(windows))]
        {
            self.focused
        }
    }

    fn drain_unfocused(&mut self) {
        self.mapper.clear();
        self.queued.clear();
        if let Backend::Gilrs(gilrs) = &mut self.backend {
            while gilrs.next_event().is_some() {}
        }
    }

    fn read_active_snapshot(&mut self) -> Option<GamepadSnapshot> {
        let connected = self.connected_controllers();
        let active_id = active_controller_id(&connected, self.selection)?;
        match &self.backend {
            Backend::Gilrs(gilrs) => {
                let (_, gp) = gilrs
                    .gamepads()
                    .find(|(id, gp)| gp.is_connected() && usize::from(*id) as u64 == active_id.0)?;
                Some(snapshot_from_gilrs(gp))
            }
            #[cfg(windows)]
            Backend::WindowsXInput(reader) => reader.snapshot(active_id),
            Backend::Unavailable => None,
        }
    }
}

fn clean_controller_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "Game Controller".to_string()
    } else {
        trimmed.to_string()
    }
}

fn snapshot_from_gilrs(gp: gilrs::Gamepad<'_>) -> GamepadSnapshot {
    // In `gilrs`, Y axes are positive UP; invert to ZZT screen coordinates
    // where +Y is DOWN.
    let dpad_ax = gp.value(Axis::DPadX);
    let dpad_ay = gp.value(Axis::DPadY);
    GamepadSnapshot {
        left_x: gp.value(Axis::LeftStickX),
        left_y: -gp.value(Axis::LeftStickY),
        right_x: gp.value(Axis::RightStickX),
        right_y: -gp.value(Axis::RightStickY),
        dpad_up: gp.is_pressed(Button::DPadUp) || dpad_ay >= STICK_DEADZONE,
        dpad_down: gp.is_pressed(Button::DPadDown) || dpad_ay <= -STICK_DEADZONE,
        dpad_left: gp.is_pressed(Button::DPadLeft) || dpad_ax <= -STICK_DEADZONE,
        dpad_right: gp.is_pressed(Button::DPadRight) || dpad_ax >= STICK_DEADZONE,
        south: gp.is_pressed(Button::South),
        east: gp.is_pressed(Button::East),
        west: gp.is_pressed(Button::West),
        north: gp.is_pressed(Button::North),
        start: gp.is_pressed(Button::Start),
        select: gp.is_pressed(Button::Select),
        left_bumper: gp.is_pressed(Button::LeftTrigger),
        right_bumper: gp.is_pressed(Button::RightTrigger),
        right_trigger: gp.is_pressed(Button::RightTrigger2),
    }
}

/// Converts raw Windows `XINPUT_GAMEPAD` fields into a normalized
/// [`GamepadSnapshot`]. Compiled on all targets in tests so the bitmasks and
/// axis signs are verified on Linux/macOS CI too.
#[cfg(any(windows, test))]
pub(crate) fn snapshot_from_xinput_raw(
    buttons: u16,
    right_trigger: u8,
    thumb_lx: i16,
    thumb_ly: i16,
    thumb_rx: i16,
    thumb_ry: i16,
) -> GamepadSnapshot {
    const XINPUT_DPAD_UP: u16 = 0x0001;
    const XINPUT_DPAD_DOWN: u16 = 0x0002;
    const XINPUT_DPAD_LEFT: u16 = 0x0004;
    const XINPUT_DPAD_RIGHT: u16 = 0x0008;
    const XINPUT_START: u16 = 0x0010;
    const XINPUT_BACK: u16 = 0x0020;
    const XINPUT_LEFT_SHOULDER: u16 = 0x0100;
    const XINPUT_RIGHT_SHOULDER: u16 = 0x0200;
    const XINPUT_A: u16 = 0x1000;
    const XINPUT_B: u16 = 0x2000;
    const XINPUT_X: u16 = 0x4000;
    const XINPUT_Y: u16 = 0x8000;

    fn norm(v: i16) -> f32 {
        (f32::from(v) / 32767.0).clamp(-1.0, 1.0)
    }

    GamepadSnapshot {
        left_x: norm(thumb_lx),
        left_y: -norm(thumb_ly),
        right_x: norm(thumb_rx),
        right_y: -norm(thumb_ry),
        dpad_up: (buttons & XINPUT_DPAD_UP) != 0,
        dpad_down: (buttons & XINPUT_DPAD_DOWN) != 0,
        dpad_left: (buttons & XINPUT_DPAD_LEFT) != 0,
        dpad_right: (buttons & XINPUT_DPAD_RIGHT) != 0,
        south: (buttons & XINPUT_A) != 0,
        east: (buttons & XINPUT_B) != 0,
        west: (buttons & XINPUT_X) != 0,
        north: (buttons & XINPUT_Y) != 0,
        start: (buttons & XINPUT_START) != 0,
        select: (buttons & XINPUT_BACK) != 0,
        left_bumper: (buttons & XINPUT_LEFT_SHOULDER) != 0,
        right_bumper: (buttons & XINPUT_RIGHT_SHOULDER) != 0,
        right_trigger: right_trigger > 128,
    }
}

#[cfg(windows)]
mod xinput {
    use std::ffi::{c_char, c_void};

    use super::{ControllerId, ControllerInfo, GamepadSnapshot, snapshot_from_xinput_raw};

    const ERROR_SUCCESS: u32 = 0;
    const XUSER_MAX_COUNT: u32 = 4;
    /// Restrict DLL lookup to `%SystemRoot%\System32` to prevent DLL
    /// search-order hijacking from world or executable directories.
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

    #[repr(C)]
    #[derive(Default)]
    struct XInputGamepad {
        w_buttons: u16,
        b_left_trigger: u8,
        b_right_trigger: u8,
        s_thumb_lx: i16,
        s_thumb_ly: i16,
        s_thumb_rx: i16,
        s_thumb_ry: i16,
    }

    #[repr(C)]
    #[derive(Default)]
    struct XInputState {
        dw_packet_number: u32,
        gamepad: XInputGamepad,
    }

    type XInputGetStateFn = unsafe extern "system" fn(u32, *mut XInputState) -> u32;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExA(name: *const c_char, file: *mut c_void, flags: u32) -> *mut c_void;
        fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
        fn FreeLibrary(module: *mut c_void) -> i32;
    }

    pub(super) struct XInputReader {
        module: *mut c_void,
        get_state: XInputGetStateFn,
    }

    impl XInputReader {
        pub(super) fn load() -> Option<Self> {
            const DLLS: [&[u8]; 3] = [b"xinput1_4.dll\0", b"xinput1_3.dll\0", b"xinput9_1_0.dll\0"];
            for dll in DLLS {
                // SAFETY: `dll` is a static NUL-terminated ASCII string and
                // `LOAD_LIBRARY_SEARCH_SYSTEM32` restricts loading to System32.
                let module = unsafe {
                    LoadLibraryExA(
                        dll.as_ptr().cast(),
                        std::ptr::null_mut(),
                        LOAD_LIBRARY_SEARCH_SYSTEM32,
                    )
                };
                if module.is_null() {
                    continue;
                }
                // SAFETY: `module` is a valid HMODULE and symbol is NUL-terminated.
                let proc = unsafe { GetProcAddress(module, c"XInputGetState".as_ptr()) };
                if proc.is_null() {
                    // SAFETY: releasing our own loaded module.
                    unsafe {
                        FreeLibrary(module);
                    }
                    continue;
                }
                // SAFETY: `XInputGetState` matches the documented Win32 signature.
                let get_state: XInputGetStateFn = unsafe { std::mem::transmute(proc) };
                return Some(Self { module, get_state });
            }
            None
        }

        pub(super) fn connected_controllers(&self) -> Vec<ControllerInfo> {
            let mut list = Vec::new();
            for index in 0..XUSER_MAX_COUNT {
                let mut state = XInputState::default();
                // SAFETY: `state` is valid writable memory for `XInputGetState`.
                let status = unsafe { (self.get_state)(index, &mut state) };
                if status == ERROR_SUCCESS {
                    list.push(ControllerInfo {
                        id: ControllerId(u64::from(index)),
                        name: format!("XInput Controller {}", index + 1),
                    });
                }
            }
            list
        }

        pub(super) fn snapshot(&self, id: ControllerId) -> Option<GamepadSnapshot> {
            let index = u32::try_from(id.0).ok()?;
            if index >= XUSER_MAX_COUNT {
                return None;
            }
            let mut state = XInputState::default();
            // SAFETY: `state` is valid writable memory for `XInputGetState`.
            let status = unsafe { (self.get_state)(index, &mut state) };
            if status != ERROR_SUCCESS {
                return None;
            }
            let g = state.gamepad;
            Some(snapshot_from_xinput_raw(
                g.w_buttons,
                g.b_right_trigger,
                g.s_thumb_lx,
                g.s_thumb_ly,
                g.s_thumb_rx,
                g.s_thumb_ry,
            ))
        }
    }

    impl Drop for XInputReader {
        fn drop(&mut self) {
            if !self.module.is_null() {
                // SAFETY: releasing the DLL handle acquired in `load`.
                unsafe {
                    FreeLibrary(self.module);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(id: u64, name: &str) -> ControllerInfo {
        ControllerInfo {
            id: ControllerId(id),
            name: name.to_string(),
        }
    }

    // Reference: `SRC/INPUT.PAS:249-265` selects the dominant axis with a 50%
    // deflection threshold (`JoystickXMin/Max div 2`).
    #[test]
    fn cardinal_direction_uses_dominant_axis_and_deadzone() {
        assert_eq!(cardinal_direction(0.0, 0.0, STICK_DEADZONE), None);
        assert_eq!(cardinal_direction(0.49, 0.49, STICK_DEADZONE), None);
        assert_eq!(cardinal_direction(0.6, 0.2, STICK_DEADZONE), Some((1, 0)));
        assert_eq!(cardinal_direction(-0.6, 0.2, STICK_DEADZONE), Some((-1, 0)));
        assert_eq!(cardinal_direction(0.2, -0.6, STICK_DEADZONE), Some((0, -1)));
        assert_eq!(cardinal_direction(0.2, 0.6, STICK_DEADZONE), Some((0, 1)));
        // Exact tie favors vertical, matching `Abs(joyX) > Abs(joyY)` in `INPUT.PAS:249`.
        assert_eq!(cardinal_direction(0.7, 0.7, STICK_DEADZONE), Some((0, 1)));
    }

    // Reference: `SRC/INPUT.PAS:243-272` and `SRC/ELEMENTS.PAS:1351-1404`:
    // direction alone walks, fire+direction shoots in that direction, and fire
    // alone shoots in the last facing direction (`Space`).
    #[test]
    fn play_cycle_maps_walk_fire_direction_centered_fire_and_twin_stick() {
        let mut mapper = GamepadMapper::new();
        let t0 = Instant::now();

        // Walk right
        let walk = GamepadSnapshot {
            dpad_right: true,
            ..Default::default()
        };
        let key = mapper.poll_play_cycle(walk, 8, t0).expect("walk event");
        assert_eq!(key.code, KeyCode::Right);
        assert_eq!(key.modifiers, KeyModifiers::NONE);

        // Hold A + Up -> shoot Up (`Shift+Up`)
        let shoot_dir = GamepadSnapshot {
            left_y: -0.9,
            south: true,
            ..Default::default()
        };
        let key = mapper
            .poll_play_cycle(shoot_dir, 8, t0)
            .expect("shoot-dir event");
        assert_eq!(key.code, KeyCode::Up);
        assert_eq!(key.modifiers, KeyModifiers::SHIFT);

        // Centered A -> shoot in last facing direction (`Space`)
        let shoot_last = GamepadSnapshot {
            south: true,
            ..Default::default()
        };
        let key = mapper
            .poll_play_cycle(shoot_last, 8, t0)
            .expect("centered fire event");
        assert_eq!(key.code, KeyCode::Char(' '));
        assert_eq!(key.modifiers, KeyModifiers::NONE);

        // Right stick -> twin-stick shoot Left (`Shift+Left`) without holding A
        let twin_stick = GamepadSnapshot {
            dpad_right: true,
            right_x: -0.9,
            ..Default::default()
        };
        let key = mapper
            .poll_play_cycle(twin_stick, 8, t0)
            .expect("twin-stick event");
        assert_eq!(key.code, KeyCode::Left);
        assert_eq!(key.modifiers, KeyModifiers::SHIFT);
    }

    // Reference: `SRC/INPUT.PAS:267-272` and `SRC/TXTWIND.PAS:291-292`:
    // `InputShiftAccepted` latches when `A` accepts a text window so holding
    // `A` across the transition does not immediately fire a shot on return to
    // play until the button is released.
    #[test]
    fn shift_accepted_latch_prevents_bleed_from_text_window_into_play() {
        let mut mapper = GamepadMapper::new();
        let t0 = Instant::now();
        let a_held = GamepadSnapshot {
            south: true,
            ..Default::default()
        };

        // Press A inside text window -> Enter, latches shift_accepted.
        let events = mapper.poll_discrete(a_held, GamepadContext::TextWindow, t0);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].code, KeyCode::Enter);

        // Returning to play with A still held must NOT shoot.
        assert_eq!(mapper.poll_play_cycle(a_held, 8, t0), None);

        // Releasing A clears the latch; pressing again shoots.
        let released = GamepadSnapshot::default();
        assert_eq!(mapper.poll_play_cycle(released, 8, t0), None);
        let shot = mapper
            .poll_play_cycle(a_held, 8, t0)
            .expect("shot after release");
        assert_eq!(shot.code, KeyCode::Char(' '));
    }

    // Brief taps observed between slow ticks are latched so they are consumed
    // at the next `GamePlayLoop` cycle boundary (`SRC/GAME.PAS:1589`).
    #[test]
    fn play_mode_latches_brief_taps_between_slow_ticks() {
        let mut mapper = GamepadMapper::new();
        let t0 = Instant::now();

        let tap_down = GamepadSnapshot {
            dpad_down: true,
            ..Default::default()
        };
        assert!(
            mapper
                .poll_discrete(tap_down, GamepadContext::Play, t0)
                .is_empty()
        );
        // Released before the cycle fires.
        let idle = GamepadSnapshot::default();
        assert!(
            mapper
                .poll_discrete(idle, GamepadContext::Play, t0)
                .is_empty()
        );

        let consumed = mapper
            .poll_play_cycle(idle, 16, t0)
            .expect("latched tap consumed");
        assert_eq!(consumed.code, KeyCode::Down);
        assert_eq!(mapper.poll_play_cycle(idle, 16, t0), None);
    }

    // DIV-099 / ADR 0072: at speed 0 (`TickTimeDuration == 0`), continuous
    // held stick steps are paced to one PIT tick (~55 ms).
    #[test]
    fn speed_zero_paces_continuous_stick_input() {
        let mut mapper = GamepadMapper::new();
        let t0 = Instant::now();
        let right = GamepadSnapshot {
            dpad_right: true,
            ..Default::default()
        };

        assert!(mapper.poll_play_cycle(right, 0, t0).is_some());
        assert_eq!(
            mapper.poll_play_cycle(right, 0, t0 + Duration::from_millis(20)),
            None
        );
        assert!(
            mapper
                .poll_play_cycle(right, 0, t0 + SPEED_ZERO_PLAY_REPEAT)
                .is_some()
        );
    }

    // Reference: `SRC/TXTWIND.PAS:359-361` paces joystick scrolling at 35 ms;
    // couch bindings map B->Esc and LB/RB->PageUp/PageDown.
    #[test]
    fn text_window_paces_scroll_and_maps_couch_buttons() {
        let mut mapper = GamepadMapper::new();
        let t0 = Instant::now();

        let down = GamepadSnapshot {
            dpad_down: true,
            ..Default::default()
        };
        let ev = mapper.poll_discrete(down, GamepadContext::TextWindow, t0);
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].code, KeyCode::Down);

        // Before initial delay -> no repeat.
        assert!(
            mapper
                .poll_discrete(
                    down,
                    GamepadContext::TextWindow,
                    t0 + Duration::from_millis(100)
                )
                .is_empty()
        );
        // After initial delay -> repeats at 35 ms cadence.
        let t1 = t0 + MENU_INITIAL_DELAY;
        let ev = mapper.poll_discrete(down, GamepadContext::TextWindow, t1);
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].code, KeyCode::Down);
        assert!(
            mapper
                .poll_discrete(
                    down,
                    GamepadContext::TextWindow,
                    t1 + Duration::from_millis(20)
                )
                .is_empty()
        );
        let ev = mapper.poll_discrete(down, GamepadContext::TextWindow, t1 + TEXT_WINDOW_REPEAT);
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].code, KeyCode::Down);

        // LB/RB -> PageUp/PageDown, B -> Esc.
        let buttons = GamepadSnapshot {
            left_bumper: true,
            right_bumper: true,
            east: true,
            ..Default::default()
        };
        let ev = mapper.poll_discrete(buttons, GamepadContext::TextWindow, t1 + TEXT_WINDOW_REPEAT);
        let codes: Vec<KeyCode> = ev.into_iter().map(|k| k.code).collect();
        assert!(codes.contains(&KeyCode::Esc));
        assert!(codes.contains(&KeyCode::PageUp));
        assert!(codes.contains(&KeyCode::PageDown));
    }

    // ADR 0072: couch-playable discrete bindings across play, title, prompts,
    // config, and editor.
    #[test]
    fn couch_bindings_cover_play_title_prompts_config_and_editor() {
        let mut mapper = GamepadMapper::new();
        let t0 = Instant::now();

        // Play discrete actions: X=T, Y=H, Start=P, Select=S, LB=B, B=Esc.
        let all = GamepadSnapshot {
            east: true,
            west: true,
            north: true,
            start: true,
            select: true,
            left_bumper: true,
            ..Default::default()
        };
        let codes: Vec<KeyCode> = mapper
            .poll_discrete(all, GamepadContext::Play, t0)
            .into_iter()
            .map(|k| k.code)
            .collect();
        assert_eq!(
            codes,
            vec![
                KeyCode::Esc,
                KeyCode::Char('t'),
                KeyCode::Char('h'),
                KeyCode::Char('p'),
                KeyCode::Char('s'),
                KeyCode::Char('b'),
            ]
        );
        // Holding them does not re-fire.
        assert!(
            mapper
                .poll_discrete(all, GamepadContext::Play, t0 + Duration::from_millis(10))
                .is_empty()
        );

        // Release, then YesNo prompt: A->y, B->n.
        mapper.poll_discrete(GamepadSnapshot::default(), GamepadContext::YesNoPrompt, t0);
        let ev = mapper.poll_discrete(
            GamepadSnapshot {
                south: true,
                ..Default::default()
            },
            GamepadContext::YesNoPrompt,
            t0,
        );
        assert_eq!(ev[0].code, KeyCode::Char('y'));
        let ev = mapper.poll_discrete(
            GamepadSnapshot {
                east: true,
                ..Default::default()
            },
            GamepadContext::YesNoPrompt,
            t0,
        );
        assert_eq!(ev[0].code, KeyCode::Char('n'));

        // Title monitor: Start->p, X->w, Y->r, Select->s, LB->h, RB->a.
        mapper.poll_discrete(GamepadSnapshot::default(), GamepadContext::TitleMonitor, t0);
        let title_codes: Vec<KeyCode> = mapper
            .poll_discrete(
                GamepadSnapshot {
                    start: true,
                    west: true,
                    north: true,
                    select: true,
                    left_bumper: true,
                    right_bumper: true,
                    ..Default::default()
                },
                GamepadContext::TitleMonitor,
                t0,
            )
            .into_iter()
            .map(|k| k.code)
            .collect();
        assert_eq!(
            title_codes,
            vec![
                KeyCode::Char('p'),
                KeyCode::Char('w'),
                KeyCode::Char('r'),
                KeyCode::Char('s'),
                KeyCode::Char('h'),
                KeyCode::Char('a'),
            ]
        );
    }

    // ADR 0072: controller cycling on `Game Configuration` shows
    // "None Available" when empty and cycles connected controllers + Off.
    #[test]
    fn controller_selection_cycles_and_formats_labels() {
        assert_eq!(
            resolve_controller_label(&[], ControllerSelection::Auto),
            NO_CONTROLLER_LABEL
        );
        assert_eq!(
            next_controller_selection(&[], ControllerSelection::Auto),
            ControllerSelection::Auto
        );

        let one = vec![info(1, "Xbox Controller")];
        assert_eq!(
            resolve_controller_label(&one, ControllerSelection::Auto),
            "Xbox Controller"
        );
        let next = next_controller_selection(&one, ControllerSelection::Auto);
        assert_eq!(next, ControllerSelection::Off);
        assert_eq!(resolve_controller_label(&one, next), CONTROLLER_OFF_LABEL);
        assert_eq!(
            next_controller_selection(&one, next),
            ControllerSelection::Device(ControllerId(1))
        );

        let two = vec![info(1, "Xbox Controller"), info(2, "Retro Stick")];
        let s1 = next_controller_selection(&two, ControllerSelection::Auto);
        assert_eq!(s1, ControllerSelection::Device(ControllerId(2)));
        assert_eq!(resolve_controller_label(&two, s1), "Retro Stick");
        let s2 = next_controller_selection(&two, s1);
        assert_eq!(s2, ControllerSelection::Off);
        let s3 = next_controller_selection(&two, s2);
        assert_eq!(s3, ControllerSelection::Device(ControllerId(1)));
        assert_eq!(resolve_controller_label(&two, s3), "Xbox Controller");
    }

    // ADR 0072: Windows `--tui` XInput fallback decodes `XINPUT_GAMEPAD`
    // bitmasks and inverts Y thumbstick axes to ZZT screen coordinates.
    #[test]
    fn xinput_raw_mapping_inverts_y_and_decodes_buttons() {
        let snap = snapshot_from_xinput_raw(
            0x0001 | 0x1000 | 0x0010 | 0x0200, // DPadUp + A + Start + RB
            200,                               // RT pressed
            32767,                             // LX right
            32767,                             // LY up -> screen -1.0
            -32768,                            // RX left
            -32768,                            // RY down -> screen +1.0
        );
        assert!(snap.dpad_up);
        assert!(snap.south);
        assert!(snap.start);
        assert!(snap.right_bumper);
        assert!(snap.right_trigger);
        assert!(!snap.east);
        assert!(snap.left_x > 0.99);
        assert!(snap.left_y < -0.99);
        assert!(snap.right_x < -0.99);
        assert!(snap.right_y > 0.99);
    }

    // ADR 0072 / Reference `SRC/GAME.PAS:480-496`, `1544-1567`,
    // `SRC/EDITOR.PAS:683-714`: verify Configure X toggle, Editor drag-paint
    // and stationary Space, Paused unpause, SpeedSlider pacing, and TextPrompt.
    #[test]
    fn configure_editor_paused_slider_and_text_prompt_bindings() {
        let mut mapper = GamepadMapper::new();
        let t0 = Instant::now();

        // Configure: X toggles monochrome/color alternating 'm'/'c', Y cycles J.
        mapper.set_config_monochrome(false);
        let ev = mapper.poll_discrete(
            GamepadSnapshot {
                west: true,
                north: true,
                left_bumper: true,
                right_bumper: true,
                ..Default::default()
            },
            GamepadContext::Configure,
            t0,
        );
        let codes: Vec<KeyCode> = ev.into_iter().map(|k| k.code).collect();
        assert_eq!(
            codes,
            vec![
                KeyCode::Char('m'),
                KeyCode::Char('j'),
                KeyCode::Char('a'),
                KeyCode::Char('s'),
            ]
        );
        mapper.poll_discrete(GamepadSnapshot::default(), GamepadContext::Configure, t0);
        let ev = mapper.poll_discrete(
            GamepadSnapshot {
                west: true,
                ..Default::default()
            },
            GamepadContext::Configure,
            t0,
        );
        assert_eq!(ev[0].code, KeyCode::Char('c'));

        // Paused: pushing right stick unpauses with Shift+arrow; pushing D-pad unpauses.
        mapper.poll_discrete(GamepadSnapshot::default(), GamepadContext::Paused, t0);
        let ev = mapper.poll_discrete(
            GamepadSnapshot {
                right_x: 0.9,
                ..Default::default()
            },
            GamepadContext::Paused,
            t0,
        );
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].code, KeyCode::Right);
        assert_eq!(ev[0].modifiers, KeyModifiers::SHIFT);

        // SpeedSlider: Left/Right paced at 45 ms, B -> Esc.
        mapper.poll_discrete(GamepadSnapshot::default(), GamepadContext::SpeedSlider, t0);
        let left = GamepadSnapshot {
            dpad_left: true,
            ..Default::default()
        };
        assert_eq!(
            mapper.poll_discrete(left, GamepadContext::SpeedSlider, t0)[0].code,
            KeyCode::Left
        );
        let t1 = t0 + MENU_INITIAL_DELAY;
        assert_eq!(
            mapper.poll_discrete(left, GamepadContext::SpeedSlider, t1)[0].code,
            KeyCode::Left
        );
        assert!(
            mapper
                .poll_discrete(
                    left,
                    GamepadContext::SpeedSlider,
                    t1 + Duration::from_millis(20)
                )
                .is_empty()
        );
        assert_eq!(
            mapper.poll_discrete(left, GamepadContext::SpeedSlider, t1 + SLIDER_REPEAT)[0].code,
            KeyCode::Left
        );

        // TextPrompt: only Start/A (Enter) and B (Esc); X/Y do not inject chars.
        mapper.poll_discrete(GamepadSnapshot::default(), GamepadContext::TextPrompt, t0);
        let ev = mapper.poll_discrete(
            GamepadSnapshot {
                west: true,
                north: true,
                east: true,
                ..Default::default()
            },
            GamepadContext::TextPrompt,
            t0,
        );
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].code, KeyCode::Esc);

        // Editor: stationary A -> Space (latched), then moving with A held
        // releases latch on first move and drag-paints with Shift+arrow (`EDITOR.PAS:683-714`).
        mapper.poll_discrete(GamepadSnapshot::default(), GamepadContext::Editor, t0);
        let ev = mapper.poll_discrete(
            GamepadSnapshot {
                south: true,
                ..Default::default()
            },
            GamepadContext::Editor,
            t0,
        );
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].code, KeyCode::Char(' '));

        // Move right while still holding A: first move clears shift_accepted,
        // subsequent paced move paints with Shift+Right.
        let drag = GamepadSnapshot {
            south: true,
            dpad_right: true,
            ..Default::default()
        };
        let ev = mapper.poll_discrete(drag, GamepadContext::Editor, t0);
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].code, KeyCode::Right);
        assert_eq!(ev[0].modifiers, KeyModifiers::NONE);

        let ev = mapper.poll_discrete(drag, GamepadContext::Editor, t0 + MENU_INITIAL_DELAY);
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].code, KeyCode::Right);
        assert_eq!(ev[0].modifiers, KeyModifiers::SHIFT);
    }
}
