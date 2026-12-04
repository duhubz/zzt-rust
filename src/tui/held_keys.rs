//! Held-direction polling for the reference `InputUpdate` cadence (DIV-099).
//!
//! `InputUpdate` drains the BIOS keyboard buffer on every `GamePlayLoop`
//! iteration (`SRC/INPUT.PAS:193-235`), so in DOS a held direction key refills
//! that buffer at the typematic rate: the paused branch sees the movement
//! promptly (`SRC/GAME.PAS:1544-1567`) and the play cycle consumes one key per
//! tick (`1589`). Terminals only deliver autorepeat where the host enables it,
//! so the port uses a terminal capability where one exists and otherwise keeps
//! the portable autorepeat fallback.
//!
//! The row stays `PLATFORM`: the port cannot reproduce the DOS BIOS typematic
//! delay and rate exactly, only the fact that a held direction is seen without
//! waiting for the next terminal-generated repeat event.

use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers, ModifierKeyCode};

use super::input::movement_for_key;

/// Initial hold delay before synthetic direction repeats start, matching the
/// IBM PC/AT BIOS fast typematic delay (`INT 16h AH=03h`, 250 ms).
///
/// Prevents a normal key tap from double-stepping at speeds 1-2 or rocketing
/// across the board when `TickTimeDuration == 0` (speed `0` / `F` and
/// post-death `?` `+health` revival, `SRC/ELEMENTS.PAS:1348`; DIV-099).
pub(crate) const TYPEMATIC_INITIAL_DELAY: Duration = Duration::from_millis(250);

/// Minimum interval between synthetic direction repeats (one PIT tick, ~18.2 Hz).
///
/// Caps synthetic repeats when `TickTimeDuration == 0` so the player stays at a
/// keyboard-repeat cadence instead of loop speed while keeping Speed 1-2 (one
/// PIT tick per cycle) responsive on terminals without OS autorepeat (DIV-099).
pub(crate) const TYPEMATIC_REPEAT_INTERVAL: Duration = Duration::from_millis(55);

/// Which terminal capability supplies held-direction state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeldKeyPolling {
    /// Kitty keyboard protocol `REPORT_EVENT_TYPES`: press/repeat/release
    /// events let the port track a key that is still down.
    EventTypes,
    /// Win32 console key state (`GetAsyncKeyState`), gated on terminal focus.
    ConsoleState,
    /// Portable fallback: only terminal autorepeat events move the player.
    KeyRepeat,
}

/// Chooses the capability. Win32 console state wins when both are available
/// because Windows Terminal does not forward key-up events, so press/release
/// tracking cannot be trusted there; the kitty protocol is next; the portable
/// autorepeat fallback is last.
pub(crate) fn select_polling(event_types: bool, console_state: bool) -> HeldKeyPolling {
    if console_state {
        HeldKeyPolling::ConsoleState
    } else if event_types {
        HeldKeyPolling::EventTypes
    } else {
        HeldKeyPolling::KeyRepeat
    }
}

/// `ZZT_HELD_KEY_POLLING=off` disables both the kitty probe and the Win32
/// key-state poll, falling back to terminal autorepeat. Other values are
/// ignored so capability detection stays automatic. This is a terminal/debug
/// override, not a DOS-faithful mode.
pub(crate) fn polling_override(value: Option<&str>) -> Option<HeldKeyPolling> {
    let value = value?.trim().to_ascii_lowercase();
    match value.as_str() {
        "off" | "keyrepeat" | "key-repeat" | "0" | "false" | "no" | "none" => {
            Some(HeldKeyPolling::KeyRepeat)
        }
        _ => None,
    }
}

/// Probes the running terminal once per session.
pub(crate) fn detect_polling() -> HeldKeyPolling {
    let override_value = std::env::var("ZZT_HELD_KEY_POLLING").ok();
    if let Some(polling) = polling_override(override_value.as_deref()) {
        return polling;
    }
    #[cfg(windows)]
    {
        // The Win32 console always exposes key state; no terminal probe is
        // needed and crossterm's kitty query is a no-op on Windows.
        select_polling(false, true)
    }
    #[cfg(not(windows))]
    {
        // The kitty protocol query is the documented capability check
        // (`ESC [ ? u`). A terminal that answers neither this nor the primary
        // device attributes query costs up to two seconds at startup; set
        // `ZZT_HELD_KEY_POLLING=off` to skip it.
        let event_types = crossterm::terminal::supports_keyboard_enhancement().unwrap_or(false);
        select_polling(event_types, false)
    }
}

/// Tracks the direction key that is currently held, when the terminal can say.
#[derive(Debug)]
pub(crate) struct HeldKeys {
    polling: HeldKeyPolling,
    /// Direction keys in press order. The port uses the newest held key; the
    /// reference consumes the oldest buffered key and carries the
    /// second-to-last, so simultaneous holds are an approximation (DIV-099
    /// stays `PLATFORM`).
    down: Vec<KeyCode>,
    /// Whether Shift was reported with the most recent movement event (or the
    /// live Win32 state). The kitty protocol reports modifiers with each
    /// press/repeat, so a Shift change while a direction is held is picked up
    /// on the next repeat event where the terminal sends one.
    shift_down: bool,
    /// Direction currently timed for synthetic typematic repeats.
    active_direction: Option<(i16, i16)>,
    /// When the current continuous hold of `active_direction` began.
    hold_started_at: Option<Instant>,
    /// When the last real or synthetic movement event for `active_direction`
    /// occurred, used to cap synthetic repeat cadence.
    last_event_at: Option<Instant>,
}

impl HeldKeys {
    pub(crate) fn new(polling: HeldKeyPolling) -> Self {
        Self {
            polling,
            down: Vec::new(),
            shift_down: false,
            active_direction: None,
            hold_started_at: None,
            last_event_at: None,
        }
    }

    /// Notes a key event at the current instant.
    pub(crate) fn note(&mut self, key: &KeyEvent) {
        self.note_at(key, Instant::now());
    }

    /// Notes a key event at `now`.
    ///
    /// `EventTypes` tracks press/repeat/release and modifier updates;
    /// `ConsoleState` records movement press/repeat timestamps so synthetic
    /// repeats honor the typematic delay and never double-fire on top of real
    /// OS autorepeat events (DIV-099).
    pub(crate) fn note_at(&mut self, key: &KeyEvent, now: Instant) {
        match self.polling {
            HeldKeyPolling::EventTypes => {
                // The kitty protocol can report the Shift key itself as a
                // modifier event. Track its release so `InputUpdate`'s live
                // Shift sample (`SRC/INPUT.PAS:239-242`) sees a tap that ends
                // before the cycle.
                if let KeyCode::Modifier(modifier) = key.code
                    && matches!(
                        modifier,
                        ModifierKeyCode::LeftShift | ModifierKeyCode::RightShift
                    )
                {
                    self.shift_down = !matches!(key.kind, KeyEventKind::Release);
                    return;
                }
                let Some(direction) = movement_for_key(key.code) else {
                    return;
                };
                match key.kind {
                    KeyEventKind::Press | KeyEventKind::Repeat => {
                        let was_active = self.down.last().copied() == Some(key.code);
                        self.down.retain(|code| *code != key.code);
                        self.down.push(key.code);
                        self.shift_down = key.modifiers.contains(KeyModifiers::SHIFT);
                        if !was_active || self.active_direction != Some(direction) {
                            self.active_direction = Some(direction);
                            self.hold_started_at = Some(now);
                        }
                        self.last_event_at = Some(now);
                    }
                    // A release can omit modifiers; keep the last reported
                    // shift state until another movement event updates it.
                    KeyEventKind::Release => {
                        self.down.retain(|code| *code != key.code);
                        match self.down.last().and_then(|code| movement_for_key(*code)) {
                            Some(remaining) => {
                                if self.active_direction != Some(remaining) {
                                    self.active_direction = Some(remaining);
                                    self.hold_started_at = Some(now);
                                    self.last_event_at = Some(now);
                                }
                            }
                            None => self.clear_timing(),
                        }
                    }
                }
            }
            HeldKeyPolling::ConsoleState => {
                let Some(direction) = movement_for_key(key.code) else {
                    return;
                };
                match key.kind {
                    KeyEventKind::Press | KeyEventKind::Repeat => {
                        if self.active_direction != Some(direction) {
                            self.active_direction = Some(direction);
                            self.hold_started_at = Some(now);
                        }
                        self.last_event_at = Some(now);
                    }
                    KeyEventKind::Release => {
                        if self.active_direction == Some(direction) {
                            self.clear_timing();
                        }
                    }
                }
            }
            HeldKeyPolling::KeyRepeat => {}
        }
    }

    /// Notes that a real buffered key was consumed at `now`, refreshing the
    /// repeat interval so a synthetic repeat cannot fire immediately after it.
    pub(crate) fn note_consumed_at(&mut self, key: &KeyEvent, now: Instant) {
        if self.polling == HeldKeyPolling::KeyRepeat {
            return;
        }
        let Some(direction) = movement_for_key(key.code) else {
            return;
        };
        if self.active_direction == Some(direction) {
            self.last_event_at = Some(now);
        }
    }

    fn clear_timing(&mut self) {
        self.active_direction = None;
        self.hold_started_at = None;
        self.last_event_at = None;
    }

    /// The live Shift sample for `InputUpdate` (`SRC/INPUT.PAS:239-242`).
    /// Windows polls the console state; kitty terminals report the modifier
    /// with each movement/repeat event (and the Shift modifier key where the
    /// terminal sends it). The portable autorepeat fallback has no live sample,
    /// so the caller keeps the key event's own modifier.
    pub(crate) fn shift_held(&self) -> Option<bool> {
        match self.polling {
            HeldKeyPolling::ConsoleState => {
                Some(console_shift_modifiers().contains(KeyModifiers::SHIFT))
            }
            HeldKeyPolling::EventTypes => Some(self.shift_down),
            HeldKeyPolling::KeyRepeat => None,
        }
    }

    /// Clears held state. A focus loss can drop the release event, so the loop
    /// calls this rather than leaving a direction stuck (DIV-099).
    pub(crate) fn clear(&mut self) {
        self.down.clear();
        self.shift_down = false;
        self.clear_timing();
    }

    /// The synthetic repeat event for the held direction at the current
    /// instant, if the capability can report one and the typematic gate allows
    /// it.
    pub(crate) fn repeat_event(&mut self) -> Option<KeyEvent> {
        self.repeat_event_at(Instant::now())
    }

    /// The synthetic repeat event for the held direction at `now`.
    ///
    /// The reference sets `InputShiftPressed` from the live shift state whenever
    /// a movement delta is produced (`SRC/INPUT.PAS:239-242`), so a held
    /// Shift+direction keeps shooting instead of walking. Windows polls Shift
    /// live; kitty terminals carry the modifier reported with the movement
    /// event. Control/Alt do not affect the movement mapping.
    ///
    /// Synthetic repeats wait [`TYPEMATIC_INITIAL_DELAY`] after a fresh press
    /// and fire at most once per [`TYPEMATIC_REPEAT_INTERVAL`], so a short tap
    /// moves one tile and `TickTimeDuration == 0` (speed `0` / post-death
    /// `?` `+health` revival) stays controllable instead of firing at loop
    /// speed (DIV-099).
    pub(crate) fn repeat_event_at(&mut self, now: Instant) -> Option<KeyEvent> {
        let polled = match self.polling {
            HeldKeyPolling::EventTypes => {
                let code = *self.down.last()?;
                let direction = movement_for_key(code)?;
                Some((direction, shift_modifier(self.shift_down)))
            }
            HeldKeyPolling::ConsoleState => {
                console_direction().map(|direction| (direction, console_shift_modifiers()))
            }
            HeldKeyPolling::KeyRepeat => return None,
        };
        self.repeat_event_with_polled(polled, now)
    }

    fn repeat_event_with_polled(
        &mut self,
        polled: Option<((i16, i16), KeyModifiers)>,
        now: Instant,
    ) -> Option<KeyEvent> {
        let Some((direction, modifiers)) = polled else {
            self.clear_timing();
            return None;
        };
        if self.active_direction != Some(direction) {
            self.active_direction = Some(direction);
            self.hold_started_at = Some(now);
            self.last_event_at = Some(now);
            return None;
        }
        let hold_elapsed = self
            .hold_started_at
            .is_some_and(|start| now.saturating_duration_since(start) >= TYPEMATIC_INITIAL_DELAY);
        let interval_elapsed = self
            .last_event_at
            .is_none_or(|last| now.saturating_duration_since(last) >= TYPEMATIC_REPEAT_INTERVAL);
        if !hold_elapsed || !interval_elapsed {
            return None;
        }
        self.last_event_at = Some(now);
        let code = match direction {
            (0, -1) => KeyCode::Up,
            (0, 1) => KeyCode::Down,
            (-1, 0) => KeyCode::Left,
            (1, 0) => KeyCode::Right,
            _ => return None,
        };
        Some(KeyEvent::new_with_kind(
            code,
            modifiers,
            KeyEventKind::Repeat,
        ))
    }
}

fn shift_modifier(held: bool) -> KeyModifiers {
    if held {
        KeyModifiers::SHIFT
    } else {
        KeyModifiers::NONE
    }
}

// Virtual-key codes from `winuser.h`. The reference maps arrows and keypad
// `8`/`4`/`6`/`2` (`SRC/INPUT.PAS:217-234`).
#[cfg(any(windows, test))]
const VK_SHIFT: i32 = 0x10;
#[cfg(any(windows, test))]
const VK_LEFT: i32 = 0x25;
#[cfg(any(windows, test))]
const VK_UP: i32 = 0x26;
#[cfg(any(windows, test))]
const VK_RIGHT: i32 = 0x27;
#[cfg(any(windows, test))]
const VK_DOWN: i32 = 0x28;
#[cfg(any(windows, test))]
const VK_NUMPAD4: i32 = 0x64;
#[cfg(any(windows, test))]
const VK_NUMPAD6: i32 = 0x66;
#[cfg(any(windows, test))]
const VK_NUMPAD8: i32 = 0x68;
#[cfg(any(windows, test))]
const VK_NUMPAD2: i32 = 0x62;

/// Maps a virtual-key state query to the reference movement delta.
///
/// Windows key state cannot order simultaneous holds, so the port checks the
/// vertical keys before the horizontal ones and takes the first key that is
/// down. The reference consumes keys in buffer order instead, so two
/// perpendicular keys held at once may pick a different axis; that residual
/// difference is part of DIV-099's `PLATFORM` status.
#[cfg(any(windows, test))]
fn direction_from_state(is_down: impl Fn(i32) -> bool) -> Option<(i16, i16)> {
    const KEYS: [(i32, (i16, i16)); 8] = [
        (VK_UP, (0, -1)),
        (VK_NUMPAD8, (0, -1)),
        (VK_DOWN, (0, 1)),
        (VK_NUMPAD2, (0, 1)),
        (VK_LEFT, (-1, 0)),
        (VK_NUMPAD4, (-1, 0)),
        (VK_RIGHT, (1, 0)),
        (VK_NUMPAD6, (1, 0)),
    ];
    KEYS.iter()
        .find(|(virtual_key, _)| is_down(*virtual_key))
        .map(|(_, delta)| *delta)
}

/// `InputUpdate` sets `InputShiftPressed` from the live shift state
/// (`SRC/INPUT.PAS:239-242`), so a held Shift+direction keeps shooting.
#[cfg(any(windows, test))]
fn shift_modifiers(is_down: impl Fn(i32) -> bool) -> KeyModifiers {
    if is_down(VK_SHIFT) {
        KeyModifiers::SHIFT
    } else {
        KeyModifiers::NONE
    }
}

/// Compares a UTF-16 window class name with an ASCII class name. The buffer may
/// carry a trailing NUL or be truncated at the class-name limit.
#[cfg(any(windows, test))]
fn class_name_is(buffer: &[u16], expected: &str) -> bool {
    let length = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    buffer[..length].iter().copied().eq(expected.encode_utf16())
}

#[cfg(windows)]
pub(crate) fn terminal_focused() -> bool {
    console::terminal_focused()
}

#[cfg(windows)]
fn console_direction() -> Option<(i16, i16)> {
    if !console::terminal_focused() {
        // A held arrow key in another window must not move the player.
        return None;
    }
    direction_from_state(console::key_down)
}

#[cfg(not(windows))]
fn console_direction() -> Option<(i16, i16)> {
    None
}

#[cfg(windows)]
fn console_shift_modifiers() -> KeyModifiers {
    shift_modifiers(console::key_down)
}

#[cfg(not(windows))]
fn console_shift_modifiers() -> KeyModifiers {
    KeyModifiers::NONE
}

#[cfg(windows)]
mod console {
    use std::ffi::c_void;

    // `GetAsyncKeyState` reports the current virtual-key state; bit 15 is set
    // while the key is down. The focus gate keeps a held key in another window
    // from moving the player.
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetAsyncKeyState(virtual_key: i32) -> i16;
        fn GetForegroundWindow() -> *mut c_void;
        fn GetClassNameW(window: *mut c_void, class: *mut u16, max_count: i32) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetConsoleWindow() -> *mut c_void;
    }

    /// Windows Terminal hosts the console in a hidden pseudoconsole window, so
    /// `GetConsoleWindow` cannot be compared with the foreground window there.
    /// Accept the terminal host's window class instead. Another Windows Terminal
    /// window or tab shares that class, so the gate cannot distinguish it from
    /// this session's terminal; a held key there still qualifies (DIV-099
    /// `PLATFORM` best effort).
    const TERMINAL_HOST_CLASS: &str = "CASCADIA_HOSTING_WINDOW_CLASS";

    pub(super) fn key_down(virtual_key: i32) -> bool {
        // SAFETY: `GetAsyncKeyState` accepts any virtual-key code and has no
        // preconditions.
        unsafe { (GetAsyncKeyState(virtual_key) as u16) & 0x8000 != 0 }
    }

    pub(super) fn terminal_focused() -> bool {
        // SAFETY: the Win32 calls take plain handles and a caller-owned buffer;
        // the buffer is sized for the class-name limit.
        unsafe {
            let foreground = GetForegroundWindow();
            if foreground.is_null() {
                return false;
            }
            let console = GetConsoleWindow();
            if !console.is_null() && foreground == console {
                return true;
            }
            let mut buffer = [0u16; 256];
            let length = GetClassNameW(foreground, buffer.as_mut_ptr(), buffer.len() as i32);
            if length <= 0 {
                return false;
            }
            super::class_name_is(&buffer[..length as usize], TERMINAL_HOST_CLASS)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode, kind: KeyEventKind) -> KeyEvent {
        KeyEvent::new_with_kind(code, KeyModifiers::NONE, kind)
    }

    fn shifted(code: KeyCode, kind: KeyEventKind) -> KeyEvent {
        KeyEvent::new_with_kind(code, KeyModifiers::SHIFT, kind)
    }

    fn code_of(event: Option<KeyEvent>) -> Option<KeyCode> {
        event.map(|event| event.code)
    }

    // Reference: `InputUpdate` drains the BIOS buffer on every loop iteration
    // and maps arrows/keypad `8`/`4`/`6`/`2` (`SRC/INPUT.PAS:203-234`); the
    // paused branch polls it every iteration (`SRC/GAME.PAS:1544-1567`).
    #[test]
    fn event_types_track_the_newest_held_direction() {
        let mut held = HeldKeys::new(HeldKeyPolling::EventTypes);
        let t0 = Instant::now();
        assert_eq!(held.repeat_event_at(t0), None);

        held.note_at(&key(KeyCode::Right, KeyEventKind::Press), t0);
        let t1 = t0 + TYPEMATIC_INITIAL_DELAY;
        assert_eq!(code_of(held.repeat_event_at(t1)), Some(KeyCode::Right));

        // Repeat keeps the key held; a newer press becomes the active one.
        let t2 = t1 + TYPEMATIC_REPEAT_INTERVAL;
        held.note_at(&key(KeyCode::Right, KeyEventKind::Repeat), t2);
        held.note_at(&key(KeyCode::Up, KeyEventKind::Press), t2);
        let t3 = t2 + TYPEMATIC_INITIAL_DELAY;
        assert_eq!(code_of(held.repeat_event_at(t3)), Some(KeyCode::Up));

        // Release clears only the released key.
        held.note_at(&key(KeyCode::Up, KeyEventKind::Release), t3);
        let t4 = t3 + TYPEMATIC_INITIAL_DELAY;
        assert_eq!(code_of(held.repeat_event_at(t4)), Some(KeyCode::Right));
        held.note_at(&key(KeyCode::Right, KeyEventKind::Release), t4);
        assert_eq!(held.repeat_event_at(t4 + TYPEMATIC_INITIAL_DELAY), None);
    }

    // Reference: `InputUpdate` sets `InputShiftPressed` from the live shift
    // state whenever a movement delta exists (`SRC/INPUT.PAS:239-242`), so a
    // held Shift+direction shoots instead of walking
    // (`SRC/ELEMENTS.PAS:1351-1355`). The kitty path carries the modifier
    // reported with the movement event and refreshes it on each repeat.
    #[test]
    fn held_shift_is_carried_on_the_synthetic_repeat() {
        let mut held = HeldKeys::new(HeldKeyPolling::EventTypes);
        let t0 = Instant::now();
        held.note_at(&shifted(KeyCode::Left, KeyEventKind::Press), t0);
        let t1 = t0 + TYPEMATIC_INITIAL_DELAY;
        let repeat = held.repeat_event_at(t1).expect("held key");
        assert_eq!(repeat.code, KeyCode::Left);
        assert_eq!(repeat.modifiers, KeyModifiers::SHIFT);

        // Shift released mid-hold: the next repeat (no Shift) updates it.
        held.note_at(&key(KeyCode::Left, KeyEventKind::Repeat), t1);
        let t2 = t1 + TYPEMATIC_REPEAT_INTERVAL;
        assert_eq!(
            held.repeat_event_at(t2).map(|event| event.modifiers),
            Some(KeyModifiers::NONE)
        );

        // Shift pressed mid-hold: the next repeat (with Shift) updates it.
        held.note_at(&shifted(KeyCode::Left, KeyEventKind::Repeat), t2);
        let t3 = t2 + TYPEMATIC_REPEAT_INTERVAL;
        assert_eq!(
            held.repeat_event_at(t3).map(|event| event.modifiers),
            Some(KeyModifiers::SHIFT)
        );

        // Other modifiers do not affect the movement mapping.
        held.note_at(
            &KeyEvent::new_with_kind(
                KeyCode::Left,
                KeyModifiers::CONTROL | KeyModifiers::ALT,
                KeyEventKind::Press,
            ),
            t3,
        );
        let t4 = t3 + TYPEMATIC_REPEAT_INTERVAL;
        assert_eq!(
            held.repeat_event_at(t4).map(|event| event.modifiers),
            Some(KeyModifiers::NONE)
        );
    }

    // A focus loss can drop the release event; the loop clears the tracker so
    // the direction cannot stick (DIV-099).
    #[test]
    fn clear_drops_the_held_direction() {
        let mut held = HeldKeys::new(HeldKeyPolling::EventTypes);
        let t0 = Instant::now();
        held.note_at(&key(KeyCode::Down, KeyEventKind::Press), t0);
        let t1 = t0 + TYPEMATIC_INITIAL_DELAY;
        assert!(held.repeat_event_at(t1).is_some());
        held.clear();
        assert_eq!(held.repeat_event_at(t1 + TYPEMATIC_INITIAL_DELAY), None);
    }

    // Reference: a repeat is another movement key for `InputUpdate`
    // (`SRC/INPUT.PAS:217-234`), so the synthetic event carries `Repeat`.
    // Keypad `6` and Right produce the same delta, so the port normalizes the
    // synthetic event to the arrow key.
    #[test]
    fn synthetic_repeat_carries_the_repeat_kind() {
        let mut held = HeldKeys::new(HeldKeyPolling::EventTypes);
        let t0 = Instant::now();
        held.note_at(&key(KeyCode::Char('6'), KeyEventKind::Press), t0);
        let repeat = held
            .repeat_event_at(t0 + TYPEMATIC_INITIAL_DELAY)
            .expect("held key");
        assert_eq!(repeat.code, KeyCode::Right);
        assert_eq!(repeat.kind, KeyEventKind::Repeat);
        assert_eq!(repeat.modifiers, KeyModifiers::NONE);
    }

    #[test]
    fn non_movement_keys_are_not_tracked() {
        let mut held = HeldKeys::new(HeldKeyPolling::EventTypes);
        let t0 = Instant::now();
        held.note_at(&key(KeyCode::Char('t'), KeyEventKind::Press), t0);
        held.note_at(&key(KeyCode::Char(' '), KeyEventKind::Press), t0);
        held.note_at(&key(KeyCode::Esc, KeyEventKind::Press), t0);
        assert_eq!(held.repeat_event_at(t0 + TYPEMATIC_INITIAL_DELAY), None);
    }

    // The portable fallback never synthesizes: without press/release events or
    // console state the port waits for the terminal's own autorepeat.
    #[test]
    fn portable_fallback_never_synthesizes() {
        let mut held = HeldKeys::new(HeldKeyPolling::KeyRepeat);
        let t0 = Instant::now();
        held.note_at(&key(KeyCode::Right, KeyEventKind::Press), t0);
        assert_eq!(held.repeat_event_at(t0 + TYPEMATIC_INITIAL_DELAY), None);
    }

    // DIV-099 / ADR 0057: when `TickTimeDuration == 0` (speed 0 `F` or after
    // dying and reviving with `?` `+health`, `SRC/ELEMENTS.PAS:1348`), the loop
    // runs uncapped. Synthetic repeats must respect the typematic initial delay
    // and repeat interval so a brief tap moves one tile and sustained holds
    // stay at keyboard-repeat cadence instead of loop speed.
    #[test]
    fn typematic_gate_prevents_runaway_repeats_in_uncapped_loop() {
        let mut held = HeldKeys::new(HeldKeyPolling::EventTypes);
        let t0 = Instant::now();
        held.note_at(&key(KeyCode::Right, KeyEventKind::Press), t0);

        // Simulate 1 ms uncapped loop iterations during a 100 ms tap: zero
        // synthetic repeats may fire before `TYPEMATIC_INITIAL_DELAY`.
        for ms in 1..250 {
            assert_eq!(
                held.repeat_event_at(t0 + Duration::from_millis(ms)),
                None,
                "synthetic repeat must wait for initial delay (ms={ms})"
            );
        }

        // At 250 ms the first synthetic repeat fires; subsequent 1 ms polls
        // stay quiet until `TYPEMATIC_REPEAT_INTERVAL` elapses.
        let t_first = t0 + TYPEMATIC_INITIAL_DELAY;
        assert_eq!(code_of(held.repeat_event_at(t_first)), Some(KeyCode::Right));
        for ms in 1..55 {
            assert_eq!(
                held.repeat_event_at(t_first + Duration::from_millis(ms)),
                None,
                "synthetic repeat must respect repeat interval (ms={ms})"
            );
        }
        let t_second = t_first + TYPEMATIC_REPEAT_INTERVAL;
        assert_eq!(
            code_of(held.repeat_event_at(t_second)),
            Some(KeyCode::Right)
        );
    }

    // Real OS autorepeat events refresh `last_event_at` so synthetic repeats do
    // not double-fire on top of terminal/console autorepeat.
    #[test]
    fn real_autorepeat_resets_synthetic_repeat_interval() {
        let mut held = HeldKeys::new(HeldKeyPolling::ConsoleState);
        let t0 = Instant::now();
        let right = key(KeyCode::Right, KeyEventKind::Press);
        let polled = Some(((1, 0), KeyModifiers::NONE));

        held.note_at(&right, t0);
        // After 250 ms, simulate OS autorepeat every 33 ms (~30 Hz): each real
        // key resets the synthetic interval, so `repeat_event_with_polled` stays
        // quiet in between.
        let mut now = t0 + TYPEMATIC_INITIAL_DELAY;
        for _ in 0..5 {
            held.note_consumed_at(&right, now);
            assert_eq!(
                held.repeat_event_with_polled(polled, now + Duration::from_millis(20)),
                None
            );
            now += Duration::from_millis(33);
        }

        // Releasing the key (polled == None) clears hold state, so the next tap
        // gets a fresh initial delay.
        assert_eq!(held.repeat_event_with_polled(None, now), None);
        let t_next = now + Duration::from_millis(10);
        held.note_at(&right, t_next);
        assert_eq!(
            held.repeat_event_with_polled(polled, t_next + Duration::from_millis(80)),
            None
        );
        assert_eq!(
            code_of(held.repeat_event_with_polled(polled, t_next + TYPEMATIC_INITIAL_DELAY)),
            Some(KeyCode::Right)
        );
    }

    // ADR 0057: Win32 console state wins when both capabilities are available
    // because Windows Terminal does not forward key-up events; the kitty
    // protocol is next; the portable autorepeat fallback is last.
    #[test]
    fn polling_selection_prefers_console_state_then_event_types() {
        assert_eq!(select_polling(true, true), HeldKeyPolling::ConsoleState);
        assert_eq!(select_polling(true, false), HeldKeyPolling::EventTypes);
        assert_eq!(select_polling(false, true), HeldKeyPolling::ConsoleState);
        assert_eq!(select_polling(false, false), HeldKeyPolling::KeyRepeat);
    }

    // Platform gate: the Win32 console always exposes key state, so a Windows
    // session selects it without a terminal probe (DIV-099 capability matrix).
    // `detect_polling()` reads the `ZZT_HELD_KEY_POLLING` override, so this pins
    // the platform default through `select_polling`.
    #[cfg(windows)]
    #[test]
    fn windows_selects_console_key_state_without_a_terminal_probe() {
        assert_eq!(select_polling(false, true), HeldKeyPolling::ConsoleState);
    }

    // ADR 0057: `ZZT_HELD_KEY_POLLING=off` skips the kitty probe and the Win32
    // key-state poll, falling back to terminal autorepeat. Other values keep
    // automatic capability detection.
    #[test]
    fn polling_override_disables_the_capability() {
        assert_eq!(polling_override(None), None);
        for value in [
            "off",
            "keyrepeat",
            "key-repeat",
            "0",
            "false",
            "no",
            "none",
            " OFF ",
        ] {
            assert_eq!(
                polling_override(Some(value)),
                Some(HeldKeyPolling::KeyRepeat),
                "value {value:?}"
            );
        }
        for value in ["auto", "kitty", "eventtypes", "", "on", "1", "true"] {
            assert_eq!(polling_override(Some(value)), None, "value {value:?}");
        }
    }

    // Reference: arrows and keypad `8`/`4`/`6`/`2` are the movement keys
    // (`SRC/INPUT.PAS:217-234`). VK codes are from `winuser.h`.
    #[test]
    fn console_state_maps_the_reference_arrow_and_keypad_vk_codes() {
        assert_eq!(direction_from_state(|vk| vk == VK_UP), Some((0, -1)));
        assert_eq!(direction_from_state(|vk| vk == VK_DOWN), Some((0, 1)));
        assert_eq!(direction_from_state(|vk| vk == VK_LEFT), Some((-1, 0)));
        assert_eq!(direction_from_state(|vk| vk == VK_RIGHT), Some((1, 0)));
        assert_eq!(direction_from_state(|vk| vk == VK_NUMPAD8), Some((0, -1)));
        assert_eq!(direction_from_state(|vk| vk == VK_NUMPAD2), Some((0, 1)));
        assert_eq!(direction_from_state(|vk| vk == VK_NUMPAD4), Some((-1, 0)));
        assert_eq!(direction_from_state(|vk| vk == VK_NUMPAD6), Some((1, 0)));
        assert_eq!(direction_from_state(|_| false), None);
        // Simultaneous holds fall back to the documented vertical-first order.
        assert_eq!(
            direction_from_state(|vk| vk == VK_RIGHT || vk == VK_UP),
            Some((0, -1))
        );
    }

    // Reference: the live shift state becomes `InputShiftPressed`
    // (`SRC/INPUT.PAS:239-242`); VK_SHIFT covers both shift keys.
    #[test]
    fn console_state_maps_the_live_shift_modifier() {
        assert_eq!(shift_modifiers(|vk| vk == VK_SHIFT), KeyModifiers::SHIFT);
        assert_eq!(shift_modifiers(|vk| vk == VK_RIGHT), KeyModifiers::NONE);
    }

    #[test]
    fn terminal_host_class_comparison_matches_utf16_names() {
        let mut class: Vec<u16> = "CASCADIA_HOSTING_WINDOW_CLASS".encode_utf16().collect();
        class.push(0);
        assert!(class_name_is(&class, "CASCADIA_HOSTING_WINDOW_CLASS"));
        assert!(!class_name_is(&class, "ConsoleWindowClass"));
        let console: Vec<u16> = "ConsoleWindowClass".encode_utf16().collect();
        assert!(class_name_is(&console, "ConsoleWindowClass"));
        assert!(class_name_is(&[], ""));
    }
}
