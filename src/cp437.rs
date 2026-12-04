//! CP437 byte-to-glyph mapping shared by the engine, editor, and TUI.
//!
//! ZZT stores text and tile characters as CP437 bytes. The port keeps OOP text
//! byte-preserving internally (`raw_string`) and decodes through this table only
//! at display boundaries (`decode_cp437`, `decode_raw`), matching
//! `TextWindowDrawLine`'s DOS screen writes (`SRC/TXTWIND.PAS:147-199`) and
//! `OopReadLineToEnd`'s raw bytes (`SRC/OOP.PAS:474-485`).

pub const CP437: [char; 256] = [
    ' ', '☺', '☻', '♥', '♦', '♣', '♠', '•', '◘', '○', '◙', '♂', '♀', '♪', '♫', '☼', '►', '◄', '↕',
    '‼', '¶', '§', '▬', '↨', '↑', '↓', '→', '←', '∟', '↔', '▲', '▼', ' ', '!', '"', '#', '$', '%',
    '&', '\'', '(', ')', '*', '+', ',', '-', '.', '/', '0', '1', '2', '3', '4', '5', '6', '7', '8',
    '9', ':', ';', '<', '=', '>', '?', '@', 'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K',
    'L', 'M', 'N', 'O', 'P', 'Q', 'R', 'S', 'T', 'U', 'V', 'W', 'X', 'Y', 'Z', '[', '\\', ']', '^',
    '_', '`', 'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i', 'j', 'k', 'l', 'm', 'n', 'o', 'p', 'q',
    'r', 's', 't', 'u', 'v', 'w', 'x', 'y', 'z', '{', '|', '}', '~', '⌂', 'Ç', 'ü', 'é', 'â', 'ä',
    'à', 'å', 'ç', 'ê', 'ë', 'è', 'ï', 'î', 'ì', 'Ä', 'Å', 'É', 'æ', 'Æ', 'ô', 'ö', 'ò', 'û', 'ù',
    'ÿ', 'Ö', 'Ü', '¢', '£', '¥', '₧', 'ƒ', 'á', 'í', 'ó', 'ú', 'ñ', 'Ñ', 'ª', 'º', '¿', '⌐', '¬',
    '½', '¼', '¡', '«', '»', '░', '▒', '▓', '│', '┤', '╡', '╢', '╖', '╕', '╣', '║', '╗', '╝', '╜',
    '╛', '┐', '└', '┴', '┬', '├', '─', '┼', '╞', '╟', '╚', '╔', '╩', '╦', '╠', '═', '╬', '╧', '╨',
    '╤', '╥', '╙', '╘', '╒', '╓', '╫', '╪', '┘', '┌', '█', '▄', '▌', '▐', '▀', 'α', 'ß', 'Γ', 'π',
    'Σ', 'σ', 'µ', 'τ', 'Φ', 'Θ', 'Ω', 'δ', '∞', 'φ', 'ε', '∩', '≡', '±', '≥', '≤', '⌠', '⌡', '÷',
    '≈', '°', '∙', '·', '√', 'ⁿ', '²', '■', '\u{00A0}',
];

pub fn cp437_char(byte: u8) -> char {
    CP437[byte as usize]
}

/// Decodes raw CP437 bytes to display glyphs, one byte per character.
pub fn decode_cp437(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| cp437_char(byte)).collect()
}

/// Keeps OOP program bytes lossless in a `String`: each byte becomes the
/// matching Latin-1 code point. This is a representation detail, not a display
/// decode; callers must use [`decode_raw`] at the terminal/text-window boundary.
pub fn raw_string(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| byte as char).collect()
}

/// Decodes a byte-preserving [`raw_string`] value to CP437 display glyphs.
/// Characters above `0xFF` are not produced by OOP program bytes and are kept
/// as-is.
pub fn decode_raw(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            let code = character as u32;
            if code <= 0xFF {
                cp437_char(code as u8)
            } else {
                character
            }
        })
        .collect()
}

/// Encodes a Unicode string into CP437 bytes. Space uses its canonical CP437
/// byte `0x20` rather than the table's index-0 blank; characters outside the
/// CP437 table become `?`.
pub fn encode_cp437(value: &str) -> Vec<u8> {
    value
        .chars()
        .map(|character| {
            if character == ' ' {
                return 0x20;
            }
            CP437
                .iter()
                .position(|&mapped| mapped == character)
                .map(|index| index as u8)
                .unwrap_or(b'?')
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_ascii_and_block_glyphs() {
        assert_eq!(cp437_char(b'A'), 'A');
        assert_eq!(cp437_char(176), '░');
        assert_eq!(cp437_char(219), '█');
        assert_eq!(cp437_char(2), '☻');
    }

    // Reference: `OopReadLineToEnd` keeps raw bytes and `TextWindowDrawLine`
    // writes them to the DOS screen, which interprets CP437
    // (`SRC/OOP.PAS:474-485`, `SRC/TXTWIND.PAS:147-199`).
    #[test]
    fn raw_bytes_decode_to_cp437_only_at_the_display_boundary() {
        let raw = raw_string(&[0xB0, 0xB1, 0xDB]);
        assert_eq!(
            raw.chars().map(|ch| ch as u32).collect::<Vec<_>>(),
            vec![0xB0, 0xB1, 0xDB]
        );
        assert_eq!(decode_raw(&raw), "░▒█");
        assert_eq!(decode_cp437(&[0xB0, 0xB1, 0xDB]), "░▒█");
        assert_eq!(encode_cp437("░▒█"), vec![0xB0, 0xB1, 0xDB]);
    }

    // IBM CP437 0xFF is NBSP (`U+00A0`), which renders identically as a blank
    // cell while round-tripping `decode_cp437` <-> `encode_cp437` losslessly.
    #[test]
    fn cp437_ff_maps_to_nbsp_and_round_trips_r11_13() {
        assert_eq!(cp437_char(0xFF), '\u{00A0}');
        assert_eq!(encode_cp437("\u{00A0}"), vec![0xFF]);
        assert_eq!(encode_cp437(" "), vec![0x20]);
        let raw = raw_string(&[b'A', 0xFF, b'B']);
        let decoded = decode_raw(&raw);
        assert_eq!(decoded, "A\u{00A0}B");
        assert_eq!(encode_cp437(&decoded), vec![b'A', 0xFF, b'B']);
    }
}
