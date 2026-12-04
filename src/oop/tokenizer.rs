use thiserror::Error;

pub type StatId = usize;

/// Errors produced while tokenizing or executing a ZZT-OOP program.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum OopError {
    #[error("bad direction: {0}")]
    BadDirection(String),
    #[error("bad object kind: {0}")]
    BadObjectKind(String),
    #[error("bad command: {0}")]
    BadCommand(String),
    #[error("bad #PUT")]
    BadPut,
    #[error("bad #BECOME")]
    BadBecome,
    #[error("bad #CHANGE")]
    BadChange,
    #[error("invalid item: {0}")]
    InvalidItem(String),
    #[error("missing label: {0}")]
    MissingLabel(String),
    #[error("missing object: {0}")]
    MissingObject(String),
    #[error("invalid value: {0}")]
    InvalidValue(i16),
    #[error("program position out of range")]
    PositionOutOfRange,
}

impl OopError {
    /// Returns the reference `OopError` message text (`SRC/OOP.PAS:40-44`,
    /// `179`, `463`, `595`, `739-746`, `759-761`, `806`). Internal port-only
    /// errors keep their typed display text because the reference has no
    /// equivalent.
    pub fn reference_message(&self) -> String {
        match self {
            Self::BadDirection(_) => "Bad direction".to_string(),
            Self::BadObjectKind(_) => "Bad object kind".to_string(),
            Self::BadCommand(text) => format!("Bad command {text}"),
            Self::BadPut => "Bad #PUT".to_string(),
            Self::BadBecome => "Bad #BECOME".to_string(),
            Self::BadChange => "Bad #CHANGE".to_string(),
            other => other.to_string(),
        }
    }
}

/// A movement direction in board coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Direction {
    pub dx: i16,
    pub dy: i16,
}

impl Direction {
    pub const IDLE: Self = Self { dx: 0, dy: 0 };

    pub fn is_idle(self) -> bool {
        self.dx == 0 && self.dy == 0
    }
}

/// A ZZT tile: element ID plus a color byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tile {
    pub element: u8,
    pub color: u8,
}

impl Tile {
    pub const fn new(element: u8, color: u8) -> Self {
        Self { element, color }
    }
}

/// A player counter manipulated by `#GIVE` and `#TAKE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Health,
    Ammo,
    Gems,
    Torches,
    Score,
    Time,
}

impl Item {
    pub fn parse(word: &str) -> Option<Self> {
        match word.to_ascii_uppercase().as_str() {
            "HEALTH" => Some(Self::Health),
            "AMMO" => Some(Self::Ammo),
            "GEMS" => Some(Self::Gems),
            "TORCHES" => Some(Self::Torches),
            "SCORE" => Some(Self::Score),
            "TIME" => Some(Self::Time),
            _ => None,
        }
    }
}

/// The kind of projectile fired by `#SHOOT` or `#THROWSTAR`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotKind {
    Bullet,
    Star,
}

/// Reads one byte from `data` at `pos`, mirroring `OopReadChar`.
///
/// A position at or past the end yields NUL without advancing, so repeated
/// reads at end-of-data keep returning `0`.
pub(crate) fn read_char(data: &[u8], pos: &mut isize) -> u8 {
    if *pos >= 0 && (*pos as usize) < data.len() {
        let ch = data[*pos as usize];
        *pos += 1;
        ch
    } else {
        0
    }
}

/// Reads a ZZT-OOP word, mirroring `OopReadWord`.
///
/// Spaces are skipped, letters are uppercased, and a word may contain
/// `A-Z`, `0-9`, `:` and `_`. A leading digit yields an empty word (numbers
/// are read with [`read_value`]). The cursor backs up one byte before return.
pub(crate) fn read_word(data: &[u8], pos: &mut isize) -> String {
    read_word_with_char(data, pos).0
}

/// Like [`read_word`], but also returns `OopChar` as `OopReadWord` leaves it:
/// the uppercased byte that ended the word, or 0 at the end of the data
/// (`SRC/OOP.PAS:61-79`).
pub(crate) fn read_word_with_char(data: &[u8], pos: &mut isize) -> (String, u8) {
    let mut word = String::new();
    let mut ch;
    loop {
        ch = read_char(data, pos);
        if ch != b' ' {
            break;
        }
    }
    ch = ch.to_ascii_uppercase();
    if !ch.is_ascii_digit() {
        while ch.is_ascii_uppercase() || ch == b':' || ch.is_ascii_digit() || ch == b'_' {
            if word.len() < 20 {
                word.push(ch as char);
            }
            ch = read_char(data, pos).to_ascii_uppercase();
        }
    }
    if *pos > 0 {
        *pos -= 1;
    }
    (word, ch)
}

/// Turbo Pascal `Val` into a 16-bit `integer`.
///
/// RUNTIME-CONFIRMED with ZZT.EXE 3.2 in DOSBox 0.74 (DIV-123): values up to
/// `i32::MAX` are stored as their low 16 bits (`65537` → 1, `70000` → 4464,
/// `12345678` → 24910); a longer value fails `Val` and leaves a non-positive
/// result (`2147483648` and 20-digit strings add nothing). `ZZT`'s `#GIVE`
/// guard then rejects a negative 16-bit result, so `1234567` (54919 as `i16`
/// = -10617) adds nothing.
pub(crate) fn tp_val_i16(digits: &str) -> Option<i16> {
    let value: u128 = digits.parse().ok()?;
    if value > i32::MAX as u128 {
        None
    } else {
        Some(value as i16)
    }
}

/// Turbo Pascal `Val` into a `byte`: the same `LongInt` accumulator truncated
/// to eight bits (`300` → 44 as observed in the Board Info prompt).
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn tp_val_u8(digits: &str) -> Option<u8> {
    let value: u128 = digits.parse().ok()?;
    if value > i32::MAX as u128 {
        None
    } else {
        Some(value as u8)
    }
}

/// Reads a non-negative decimal value, mirroring `OopReadValue`.
///
/// Returns `-1` when no digits are present. A `Val` failure (a value above
/// `i32::MAX`) is not observable through any command, because every consumer
/// guards `OopValue > 0`; the port keeps `-1`.
pub(crate) fn read_value(data: &[u8], pos: &mut isize) -> i16 {
    read_value_with_char(data, pos).0
}

/// Like [`read_value`], but also returns `OopChar` as `OopReadValue` leaves
/// it: the uppercased byte that ended the value, or 0 at the end of data
/// (`SRC/OOP.PAS:81-105`).
pub(crate) fn read_value_with_char(data: &[u8], pos: &mut isize) -> (i16, u8) {
    let mut digits = String::new();
    let mut ch;
    loop {
        ch = read_char(data, pos);
        if ch != b' ' {
            break;
        }
    }
    ch = ch.to_ascii_uppercase();
    while ch.is_ascii_digit() {
        if digits.len() < 20 {
            digits.push(ch as char);
        }
        ch = read_char(data, pos).to_ascii_uppercase();
    }
    if *pos > 0 {
        *pos -= 1;
    }
    let value = if digits.is_empty() {
        -1
    } else {
        tp_val_i16(&digits).unwrap_or(-1)
    };
    (value, ch)
}

/// Skips to the next CR or NUL, mirroring `OopSkipLine`.
///
/// Returns the terminating byte (`13` or `0`).
pub(crate) fn skip_line(data: &[u8], pos: &mut isize) -> u8 {
    loop {
        let ch = read_char(data, pos);
        if ch == 0 || ch == b'\r' {
            return ch;
        }
    }
}

/// Reads the rest of a line, mirroring `OopReadLineToEnd`.
///
/// The first character at the cursor is included. Returns the text and the
/// terminating byte.
pub(crate) fn read_line_to_end(data: &[u8], pos: &mut isize) -> (String, u8) {
    let mut text = String::new();
    let mut ch = read_char(data, pos);
    while ch != 0 && ch != b'\r' {
        text.push(ch as char);
        ch = read_char(data, pos);
    }
    (text, ch)
}

/// Normalizes a tile or color name the way `OopStringToWord` does: keep only
/// ASCII alphanumerics and uppercase them.
pub(crate) fn normalize_tile_name(name: &str) -> String {
    name.chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .map(|ch| ch.to_ascii_uppercase())
        .collect()
}

/// Reads the first ZZT-OOP identifier from `name`, uppercasing it.
///
/// This mirrors calling `OopReadWord` at the start of an object name: spaces
/// are skipped, a leading digit produces an empty identifier, and letters,
/// digits, `:` and `_` are accepted.
pub(crate) fn identifier_word(name: &str) -> String {
    let mut word = String::new();
    let mut started = false;
    for ch in name.chars() {
        if !started {
            if ch == ' ' {
                continue;
            }
            started = true;
            if ch.is_ascii_digit() {
                break;
            }
            if ch.is_ascii_alphanumeric() || ch == ':' || ch == '_' {
                word.push(ch.to_ascii_uppercase());
            } else {
                break;
            }
        } else if ch.is_ascii_alphanumeric() || ch == ':' || ch == '_' {
            if word.len() < 20 {
                word.push(ch.to_ascii_uppercase());
            }
        } else {
            break;
        }
    }
    word
}

/// Compares a raw `OopWord` to an element/color name the way `OopParseTile`
/// does: the left side keeps `:`/`_`, while the right side is passed through
/// `OopStringToWord` (`SRC/OOP.PAS:350-375`).
fn tile_name_matches(word: &str, name: &str) -> bool {
    word.eq_ignore_ascii_case(&normalize_tile_name(name))
}

/// Maps a raw `OopWord` to its ZZT 3.2 element ID.
///
/// Names come from `InitElementDefs` in `SRC/ELEMENTS.PAS`. The empty word maps
/// to `E_BOARD_EDGE`; other elements whose reference `Name` is empty are absent.
/// Punctuation is not stripped from `word`, so `SLIDER_NS` and `SLIDER:NS` are
/// rejected while `SLIDERNS` matches (`SRC/OOP.PAS:350-375`).
pub(crate) fn element_id(word: &str) -> Option<u8> {
    // The reference default element name is empty and `ElementDefs[1]`
    // (board edge) is never assigned a name, so an empty word selects
    // `E_BOARD_EDGE` (`SRC/OOP.PAS:350-375`, `SRC/ELEMENTS.PAS:1538`).
    if word.is_empty() {
        return Some(1);
    }
    const ELEMENTS: &[(&str, u8)] = &[
        ("EMPTY", 0),
        ("MONITOR", 3),
        ("WATER", 19),
        ("FOREST", 20),
        ("PLAYER", 4),
        ("LION", 41),
        ("TIGER", 42),
        ("HEAD", 44),
        ("SEGMENT", 45),
        ("BULLET", 18),
        ("STAR", 15),
        ("KEY", 8),
        ("AMMO", 5),
        ("GEM", 7),
        ("PASSAGE", 11),
        ("DOOR", 9),
        ("SCROLL", 10),
        ("DUPLICATOR", 12),
        ("TORCH", 6),
        ("SPINNINGGUN", 39),
        ("RUFFIAN", 35),
        ("BEAR", 34),
        ("SLIME", 37),
        ("SHARK", 38),
        ("CLOCKWISE", 16),
        ("COUNTER", 17),
        ("SOLID", 21),
        ("NORMAL", 22),
        ("LINE", 31),
        ("RICOCHET", 32),
        ("BREAKABLE", 23),
        ("BOULDER", 24),
        ("SLIDERNS", 25),
        ("SLIDEREW", 26),
        ("TRANSPORTER", 30),
        ("PUSHER", 40),
        ("BOMB", 13),
        ("ENERGIZER", 14),
        ("BLINKWALL", 29),
        ("FAKE", 27),
        ("INVISIBLE", 28),
        ("OBJECT", 36),
    ];
    ELEMENTS
        .iter()
        .find(|(name, _)| tile_name_matches(word, name))
        .map(|(_, id)| *id)
}

/// Maps a raw `OopWord` to the ZZT-OOP color byte used by `OopParseTile`.
///
/// `ColorNames` in `SRC/ELEMENTS.PAS` is 1-based, so Blue is `9` through
/// White as `15`. The left side keeps punctuation, so `BLUE` matches while a
/// punctuated spelling does not (`SRC/OOP.PAS:350-375`).
pub(crate) fn color_value(word: &str) -> Option<u8> {
    for (name, value) in [
        ("BLUE", 9),
        ("GREEN", 10),
        ("CYAN", 11),
        ("RED", 12),
        ("PURPLE", 13),
        ("YELLOW", 14),
        ("WHITE", 15),
    ] {
        if tile_name_matches(word, name) {
            return Some(value);
        }
    }
    None
}

/// A cursor over ZZT-OOP source bytes with the reference reader semantics.
#[derive(Debug, Clone)]
pub struct Cursor<'a> {
    data: &'a [u8],
    pos: isize,
}

impl<'a> Cursor<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn with_position(data: &'a [u8], pos: isize) -> Self {
        Self { data, pos }
    }

    pub fn position(&self) -> isize {
        self.pos
    }

    pub fn set_position(&mut self, pos: isize) {
        self.pos = pos;
    }

    pub fn read_char(&mut self) -> u8 {
        read_char(self.data, &mut self.pos)
    }

    pub fn read_word(&mut self) -> String {
        read_word(self.data, &mut self.pos)
    }

    pub fn read_value(&mut self) -> i16 {
        read_value(self.data, &mut self.pos)
    }

    pub fn skip_line(&mut self) -> u8 {
        skip_line(self.data, &mut self.pos)
    }

    pub fn read_line_to_end(&mut self) -> String {
        read_line_to_end(self.data, &mut self.pos).0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_char_returns_nul_past_end_without_advancing() {
        let data = b"ab";
        let mut pos = 0;
        assert_eq!(read_char(data, &mut pos), b'a');
        assert_eq!(read_char(data, &mut pos), b'b');
        assert_eq!(read_char(data, &mut pos), 0);
        assert_eq!(pos, 2);
        assert_eq!(read_char(data, &mut pos), 0);
        assert_eq!(pos, 2);
    }

    #[test]
    fn read_word_skips_spaces_and_uppercases() {
        let data = b"  hello_world:2 rest";
        let mut pos = 0;
        assert_eq!(read_word(data, &mut pos), "HELLO_WORLD:2");
        assert_eq!(pos, 15);
    }

    #[test]
    fn read_word_rejects_leading_digits() {
        let data = b"12ABC";
        let mut pos = 0;
        assert_eq!(read_word(data, &mut pos), "");
        assert_eq!(pos, 0);
    }

    #[test]
    fn read_word_stops_at_punctuation() {
        let data = b"GO N";
        let mut pos = 0;
        assert_eq!(read_word(data, &mut pos), "GO");
        assert_eq!(read_word(data, &mut pos), "N");
    }

    #[test]
    fn read_value_reads_digits_and_defaults_to_minus_one() {
        let mut pos = 0;
        assert_eq!(read_value(b"  123 rest", &mut pos), 123);
        let mut pos = 0;
        assert_eq!(read_value(b"abc", &mut pos), -1);
        let mut pos = 0;
        assert_eq!(read_value(b"", &mut pos), -1);
    }

    // Reference `OopReadValue` uses `Val` on a `string[20]`; a value outside
    // the signed-16-bit range leaves `OopValue` unusable. The port maps that to
    // `-1` so command validation treats it as absent (DIV-123).
    #[test]
    fn read_value_rejects_overflowing_digits() {
        let mut pos = 0;
        // RUNTIME-CONFIRMED (DIV-123): TP Val stores the low 16 bits.
        assert_eq!(read_value(b"99999999999999999999", &mut pos), -1);
        let mut pos = 0;
        assert_eq!(read_value(b"2147483648", &mut pos), -1);
        let mut pos = 0;
        assert_eq!(read_value(b"32768", &mut pos), -32768);
        let mut pos = 0;
        assert_eq!(read_value(b"65537", &mut pos), 1);
        let mut pos = 0;
        assert_eq!(read_value(b"12345678", &mut pos), 24910);
        let mut pos = 0;
        assert_eq!(read_value(b"1234567", &mut pos), -10617);
        let mut pos = 0;
        assert_eq!(read_value(b"32767", &mut pos), 32767);
    }

    #[test]
    fn skip_line_stops_at_cr_or_nul() {
        let mut pos = 0;
        assert_eq!(skip_line(b"hello\rnext", &mut pos), b'\r');
        assert_eq!(pos, 6);
        let mut pos = 0;
        assert_eq!(skip_line(b"hello", &mut pos), 0);
        assert_eq!(pos, 5);
    }

    #[test]
    fn read_line_to_end_includes_first_char() {
        let mut pos = 0;
        let (text, term) = read_line_to_end(b"hello\rnext", &mut pos);
        assert_eq!(text, "hello");
        assert_eq!(term, b'\r');
        assert_eq!(pos, 6);
    }

    // Reference: `OopError` displays `ERR: ` plus one of these strings
    // (`SRC/OOP.PAS:40-44`, `179`, `463`, `595`, `739-746`, `759-761`, `806`).
    #[test]
    fn oop_errors_use_the_reference_wording() {
        assert_eq!(
            OopError::BadDirection("X".to_string()).reference_message(),
            "Bad direction"
        );
        assert_eq!(
            OopError::BadObjectKind("NOTATILE".to_string()).reference_message(),
            "Bad object kind"
        );
        assert_eq!(OopError::BadBecome.reference_message(), "Bad #BECOME");
        assert_eq!(OopError::BadPut.reference_message(), "Bad #PUT");
        assert_eq!(OopError::BadChange.reference_message(), "Bad #CHANGE");
        assert_eq!(
            OopError::BadCommand("BOGUS".to_string()).reference_message(),
            "Bad command BOGUS"
        );
    }

    #[test]
    fn identifiers_and_tile_names_are_normalized() {
        assert_eq!(identifier_word(" My Object"), "MY");
        assert_eq!(identifier_word("2Fast"), "");
        assert_eq!(normalize_tile_name("Slider (EW)"), "SLIDEREW");
        // `OopParseTile` compares the raw word to the normalized name, so the
        // punctuation-free spelling matches but `_`/`:` forms do not
        // (`SRC/OOP.PAS:350-375`).
        assert_eq!(element_id("SPINNINGGUN"), Some(39));
        assert_eq!(element_id("SLIDERNS"), Some(25));
        assert_eq!(element_id("SLIDER_NS"), None);
        assert_eq!(element_id("SLIDER:NS"), None);
        // `SPINNING` is only the first word of the reference name
        // `Spinning gun`; the raw word must be `SPINNINGGUN`.
        assert_eq!(element_id("SPINNING"), None);
        assert_eq!(element_id("NoSuchThing"), None);
        // Reference: the default element name is empty and `ElementDefs[1]`
        // (board edge) has no name, so an empty word selects `E_BOARD_EDGE`
        // (`SRC/OOP.PAS:350-375`, `SRC/ELEMENTS.PAS:1538`).
        assert_eq!(element_id(""), Some(1));
        assert_eq!(element_id(":"), None);
        assert_eq!(color_value("RED"), Some(12));
        assert_eq!(color_value("orange"), None);
    }
}
