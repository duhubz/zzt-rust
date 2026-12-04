//! Keyboard-to-movement translation for the terminal frontend.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// The DOS BIOS keyboard buffer at `0040:001E` holds 15 scan codes (a 16-slot
/// ring with head/tail); `InputUpdate` drains it into a Pascal string and then
/// keeps at most one carried key (`SRC/INPUT.PAS:203-215`). Cap the port's
/// buffer at the same size so a held key cannot grow it without bound while a
/// tick is pending. A full BIOS buffer beeps and drops the key; the port drops
/// silently (DIV-216).
pub(crate) const INPUT_BUFFER_LIMIT: usize = 15;

/// The reference `InputKeyBuffer` across game ticks (`SRC/INPUT.PAS:203-215`).
///
/// `InputUpdate` reads every pending key into the buffer, consumes the first
/// one, and then replaces the buffer with `Copy(buffer, Length - 1, 1)`. In
/// Turbo Pascal that is the second-to-last key of the original buffer (or the
/// just-consumed first key when exactly two keys were pending), so at most one
/// key carries into the next tick.
#[derive(Debug, Default)]
pub(crate) struct InputBuffer {
    keys: Vec<KeyEvent>,
    /// The latest Shift sample. `InputUpdate` reads `KeysShiftHeld` when it
    /// consumes the key (`SRC/INPUT.PAS:239-242`), not when the key was
    /// pressed, so the buffer carries the live state into `update`.
    shift_down: bool,
}

impl InputBuffer {
    /// Appends a key event, dropping it when the BIOS-sized buffer is full.
    pub(crate) fn push(&mut self, key: KeyEvent) {
        if self.keys.len() < INPUT_BUFFER_LIMIT {
            self.shift_down = key.modifiers.contains(KeyModifiers::SHIFT);
            self.keys.push(key);
        }
    }

    /// Updates the carried Shift sample without adding a key.
    pub(crate) fn set_shift(&mut self, shift: bool) {
        self.shift_down = shift;
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.keys.len()
    }

    /// One `InputUpdate`: returns the first key and keeps the reference's
    /// carried-over key, if any (`SRC/INPUT.PAS:210-215`). The returned key's
    /// Shift bit is replaced by the buffer's live sample, matching
    /// `KeysUpdateModifiers` at consumption (`239-242`).
    pub(crate) fn update(&mut self) -> Option<KeyEvent> {
        if self.keys.is_empty() {
            return None;
        }

        let mut first = self.keys[0];
        first.modifiers.remove(KeyModifiers::SHIFT);
        if self.shift_down {
            first.modifiers.insert(KeyModifiers::SHIFT);
        }
        if self.keys.len() == 1 {
            self.keys.clear();
            return Some(first);
        }

        // `Copy(InputKeyBuffer, Length(InputKeyBuffer) - 1, 1)` is the
        // 0-based `len - 2` entry of the original buffer.
        let carried = self.keys[self.keys.len() - 2];
        self.keys.clear();
        self.keys.push(carried);
        Some(first)
    }
}

/// `TextWindowSelect` leaves its loop on Enter, or on `InputShiftPressed`
/// (`SRC/TXTWIND.PAS:291`, `362`). `InputUpdate` only sets `InputShiftPressed`
/// when a movement key produced a delta (`SRC/INPUT.PAS:239-242`), and the
/// select loop checks `InputDeltaY` before Shift (`TXTWIND.PAS:289-290`). So
/// Shift+Left/Right (or keypad `4`/`6`) accepts; Shift+Up/Down (or keypad
/// `8`/`2`) moves the selection and then exits; Shift+PageUp/PageDown pages;
/// Shift+letters do nothing.
pub(crate) fn is_text_window_accept(key: KeyEvent) -> bool {
    matches!(key.code, KeyCode::Enter)
        || (key.modifiers.contains(KeyModifiers::SHIFT)
            && matches!(
                key.code,
                KeyCode::Left | KeyCode::Right | KeyCode::Char('4') | KeyCode::Char('6')
            ))
}

/// Whether the key is a Shift+vertical-movement key. `TextWindowSelect`
/// applies `InputDeltaY` first, then its `until` exits on
/// `InputShiftPressed` (`SRC/TXTWIND.PAS:288-290`, `362`), so Shift+Up/Down
/// moves and closes in one pass.
pub(crate) fn is_text_window_shift_move(key: KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::SHIFT)
        && matches!(
            key.code,
            KeyCode::Up | KeyCode::Down | KeyCode::Char('8') | KeyCode::Char('2')
        )
}

/// Maps an arrow key or keypad `8`/`4`/`6`/`2` to a single-tile movement delta.
/// The reference `InputUpdate` maps only those keys (`SRC/INPUT.PAS:217-234`);
/// WASD is not a movement binding.
pub fn movement_for_key(code: KeyCode) -> Option<(i16, i16)> {
    match code {
        KeyCode::Up | KeyCode::Char('8') => Some((0, -1)),
        KeyCode::Down | KeyCode::Char('2') => Some((0, 1)),
        KeyCode::Left | KeyCode::Char('4') => Some((-1, 0)),
        KeyCode::Right | KeyCode::Char('6') => Some((1, 0)),
        _ => None,
    }
}

/// Returns whether the key is the reference `T` torch action.
pub fn is_torch_key(code: KeyCode) -> bool {
    matches!(code, KeyCode::Char('t') | KeyCode::Char('T'))
}

/// Whether Ctrl/Alt turns a printable key into a control or extended byte.
/// `InputUpdate` maps only the key byte (`SRC/INPUT.PAS:217-234`): Ctrl+S is
/// `#19`, and Alt+letter is an extended `#0`+scan-code key. Neither is the
/// letter command.
pub(crate) fn is_control_or_alt_char(key: KeyEvent) -> bool {
    key.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        && matches!(key.code, KeyCode::Char(_))
}

/// `TextWindowSelect` handles `Alt-P` printing in every text window
/// (`SRC/TXTWIND.PAS:340-341`). The reference's `InputUpdate` maps it to
/// `KEY_ALT_P`, not a letter byte, so callers must let it through the
/// Ctrl/Alt+letter guard for a file viewer.
pub(crate) fn is_text_window_print_key(key: KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::ALT)
        && matches!(key.code, KeyCode::Char('p') | KeyCode::Char('P'))
}

/// Maps a key to the reference `InputKeyPressed` byte (`SRC/INPUT.PAS:217-234`,
/// `SRC/ELEMENTS.PAS:1407`). Letters are uppercased like `UpCase`; arrow and
/// function keys do not produce a byte. Ctrl+letter produces the BIOS control
/// byte (`Ctrl+S` = `#19`); Alt+letter is an extended key and has no byte in
/// the port's one-byte model. Only the ASCII/control subset used by the
/// reference play loop is returned.
pub fn key_byte(key: KeyEvent) -> Option<u8> {
    if key.modifiers.contains(KeyModifiers::CONTROL)
        && let KeyCode::Char(character) = key.code
    {
        let lower = character.to_ascii_lowercase();
        if lower.is_ascii_lowercase() {
            return Some((lower as u8) - b'a' + 1);
        }
    }
    if key.modifiers.contains(KeyModifiers::ALT) {
        // Alt+letter reaches `InputKeyPressed` as `#0` plus a scan code, not
        // the letter. The port has no extended-byte model, so no command byte.
        return None;
    }
    match key.code {
        KeyCode::Char(character) if character.is_ascii() => {
            Some((character as u8).to_ascii_uppercase())
        }
        KeyCode::Esc => Some(27),
        KeyCode::Enter => Some(13),
        KeyCode::Backspace => Some(8),
        KeyCode::Tab => Some(9),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: `TextWindowSelect` accepts on Enter, or on Shift when a
    // horizontal movement key set `InputShiftPressed` (`TXTWIND.PAS:291`,
    // `362`; `INPUT.PAS:239-242`). The select loop checks `InputDeltaY` first,
    // so Shift+Up/Down moves and then exits (`TXTWIND.PAS:288-290`, `362`).
    #[test]
    fn text_window_accept_matches_enter_and_horizontal_shift() {
        let plain = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let shift = |code| KeyEvent::new(code, KeyModifiers::SHIFT);
        assert!(is_text_window_accept(plain(KeyCode::Enter)));
        assert!(is_text_window_accept(shift(KeyCode::Enter)));
        assert!(is_text_window_accept(shift(KeyCode::Left)));
        assert!(is_text_window_accept(shift(KeyCode::Right)));
        assert!(is_text_window_accept(shift(KeyCode::Char('4'))));
        assert!(is_text_window_accept(shift(KeyCode::Char('6'))));
        assert!(!is_text_window_accept(shift(KeyCode::Up)));
        assert!(!is_text_window_accept(shift(KeyCode::Down)));
        assert!(!is_text_window_accept(shift(KeyCode::PageUp)));
        assert!(!is_text_window_accept(shift(KeyCode::PageDown)));
        assert!(!is_text_window_accept(shift(KeyCode::Char('x'))));
        assert!(!is_text_window_accept(plain(KeyCode::Char('x'))));
        assert!(!is_text_window_accept(plain(KeyCode::Left)));
        assert!(!is_text_window_accept(plain(KeyCode::Esc)));
        assert!(is_text_window_shift_move(shift(KeyCode::Up)));
        assert!(is_text_window_shift_move(shift(KeyCode::Down)));
        assert!(is_text_window_shift_move(shift(KeyCode::Char('8'))));
        assert!(is_text_window_shift_move(shift(KeyCode::Char('2'))));
        assert!(!is_text_window_shift_move(plain(KeyCode::Up)));
        assert!(!is_text_window_shift_move(shift(KeyCode::Left)));
        assert!(!is_text_window_shift_move(shift(KeyCode::PageUp)));
        assert!(!is_text_window_shift_move(shift(KeyCode::Char('x'))));
    }

    // Reference: `InputUpdate` maps arrows and keypad `8`/`4`/`6`/`2`
    // (`SRC/INPUT.PAS:217-234`).
    #[test]
    fn maps_arrows_and_keypad_digits() {
        assert_eq!(movement_for_key(KeyCode::Up), Some((0, -1)));
        assert_eq!(movement_for_key(KeyCode::Down), Some((0, 1)));
        assert_eq!(movement_for_key(KeyCode::Left), Some((-1, 0)));
        assert_eq!(movement_for_key(KeyCode::Right), Some((1, 0)));
        assert_eq!(movement_for_key(KeyCode::Char('8')), Some((0, -1)));
        assert_eq!(movement_for_key(KeyCode::Char('2')), Some((0, 1)));
        assert_eq!(movement_for_key(KeyCode::Char('4')), Some((-1, 0)));
        assert_eq!(movement_for_key(KeyCode::Char('6')), Some((1, 0)));
        assert_eq!(movement_for_key(KeyCode::Char('q')), None);
    }

    // Milestone 28: WASD is no longer a movement binding.
    #[test]
    fn wasd_is_not_a_movement_binding() {
        assert_eq!(movement_for_key(KeyCode::Char('w')), None);
        assert_eq!(movement_for_key(KeyCode::Char('a')), None);
        assert_eq!(movement_for_key(KeyCode::Char('s')), None);
        assert_eq!(movement_for_key(KeyCode::Char('d')), None);
        assert_eq!(movement_for_key(KeyCode::Char('W')), None);
        assert_eq!(movement_for_key(KeyCode::Char('A')), None);
        assert_eq!(movement_for_key(KeyCode::Char('S')), None);
        assert_eq!(movement_for_key(KeyCode::Char('D')), None);
    }

    #[test]
    fn maps_torch_key() {
        assert!(is_torch_key(KeyCode::Char('t')));
        assert!(is_torch_key(KeyCode::Char('T')));
        assert!(!is_torch_key(KeyCode::Char('w')));
        assert!(!is_torch_key(KeyCode::Char(' ')));
    }

    // Reference: `InputUpdate` consumes the first buffered key and keeps
    // `Copy(buffer, Length - 1, 1)`, i.e. the second-to-last original entry
    // (`SRC/INPUT.PAS:210-215`).
    #[test]
    fn input_buffer_consumes_one_key_per_update() {
        let right = KeyEvent::new(KeyCode::Right, KeyModifiers::NONE);
        let up = KeyEvent::new(KeyCode::Up, KeyModifiers::NONE);
        let down = KeyEvent::new(KeyCode::Down, KeyModifiers::NONE);
        let mut buffer = InputBuffer::default();

        buffer.push(right);
        buffer.push(up);
        buffer.push(down);
        // Three keys: consume `Right`, keep the second-to-last `Up`.
        assert_eq!(buffer.update(), Some(right));
        assert!(!buffer.is_empty());
        assert_eq!(buffer.update(), Some(up));
        assert!(buffer.is_empty());
        assert_eq!(buffer.update(), None);

        // Two keys: consume the first, keep a copy of it.
        buffer.push(right);
        buffer.push(up);
        assert_eq!(buffer.update(), Some(right));
        assert_eq!(buffer.update(), Some(right));
        assert!(buffer.is_empty());
    }

    // Reference: the BIOS buffer is small, so a held key cannot grow the port's
    // buffer indefinitely while a tick is pending.
    #[test]
    fn input_buffer_caps_at_the_bios_size() {
        let mut buffer = InputBuffer::default();
        for _ in 0..(INPUT_BUFFER_LIMIT + 4) {
            buffer.push(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        }
        assert_eq!(buffer.len(), INPUT_BUFFER_LIMIT);

        // One update consumes the first key and carries the second-to-last;
        // the reference drops the rest rather than replaying the whole buffer.
        assert!(buffer.update().is_some());
        assert_eq!(buffer.len(), 1);
        assert!(buffer.update().is_some());
        assert!(buffer.is_empty());
    }

    // The BIOS keyboard buffer holds 15 scan codes.
    #[test]
    fn input_buffer_holds_fifteen_keys_in_dos() {
        let mut buffer = InputBuffer::default();
        for _ in 0..15 {
            buffer.push(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        }
        buffer.push(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        assert_eq!(
            buffer.len(),
            15,
            "the BIOS keyboard buffer holds 15 scan codes"
        );
    }

    // Reference: `InputKeyPressed` is compared with `UpCase`
    // (`SRC/ELEMENTS.PAS:1407`); the monitor key set includes `#27` and `|`
    // (`SRC/ELEMENTS.PAS:1497-1501`).
    #[test]
    fn maps_key_bytes_for_the_tick_input() {
        let plain = |code| KeyEvent::new(code, KeyModifiers::NONE);
        assert_eq!(key_byte(plain(KeyCode::Char('a'))), Some(b'A'));
        assert_eq!(key_byte(plain(KeyCode::Char('Q'))), Some(b'Q'));
        assert_eq!(key_byte(plain(KeyCode::Char('|'))), Some(b'|'));
        assert_eq!(key_byte(plain(KeyCode::Char(' '))), Some(b' '));
        assert_eq!(key_byte(plain(KeyCode::Esc)), Some(27));
        assert_eq!(key_byte(plain(KeyCode::Up)), None);
        assert_eq!(key_byte(plain(KeyCode::F(1))), None);
    }

    // Reference: `InputUpdate` maps only the key byte (`SRC/INPUT.PAS:217-234`).
    // Ctrl+letter arrives as a BIOS control byte (`Ctrl+S` = `#19`), and
    // Alt+letter is an extended `#0`+scan-code key, not the letter command.
    #[test]
    fn control_and_alt_letters_are_not_the_letter_command() {
        let with = |code, modifiers| KeyEvent::new(code, modifiers);
        assert_eq!(
            key_byte(with(KeyCode::Char('s'), KeyModifiers::CONTROL)),
            Some(19)
        );
        assert_eq!(
            key_byte(with(KeyCode::Char('a'), KeyModifiers::CONTROL)),
            Some(1)
        );
        assert_eq!(
            key_byte(with(KeyCode::Char('b'), KeyModifiers::CONTROL)),
            Some(2)
        );
        assert_eq!(
            key_byte(with(KeyCode::Char('S'), KeyModifiers::CONTROL)),
            Some(19)
        );
        assert_eq!(key_byte(with(KeyCode::Char('s'), KeyModifiers::ALT)), None);
        assert_eq!(
            key_byte(with(KeyCode::Char('s'), KeyModifiers::SHIFT)),
            Some(b'S')
        );
        assert!(is_control_or_alt_char(with(
            KeyCode::Char('s'),
            KeyModifiers::CONTROL
        )));
        assert!(is_control_or_alt_char(with(
            KeyCode::Char('s'),
            KeyModifiers::ALT
        )));
        assert!(!is_control_or_alt_char(with(
            KeyCode::Char('s'),
            KeyModifiers::SHIFT
        )));
        assert!(!is_control_or_alt_char(with(
            KeyCode::Right,
            KeyModifiers::CONTROL
        )));
    }

    // Reference: `InputUpdate` samples the live Shift state when it consumes
    // the key (`SRC/INPUT.PAS:239-242`), so a Shift+arrow press buffered before
    // the cycle walks if Shift was released before the tick.
    #[test]
    fn buffered_key_uses_the_live_shift_sample() {
        let mut buffer = InputBuffer::default();
        buffer.push(KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT));
        buffer.set_shift(false);
        let key = buffer.update().expect("buffered key");
        assert_eq!(key.code, KeyCode::Right);
        assert!(!key.modifiers.contains(KeyModifiers::SHIFT));

        buffer.push(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        buffer.set_shift(true);
        let key = buffer.update().expect("buffered key");
        assert!(key.modifiers.contains(KeyModifiers::SHIFT));
    }
}
