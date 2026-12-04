//! Reference exit messages and the registered-version banner.
//!
//! Reference: `GamePrintRegisterMessage` (`SRC/GAME.PAS:1688-1736`) picks
//! `END1.MSG`..`END4.MSG` at random from `ZZT.DAT` and waits for a key; the
//! registered path prints `Registered version -- Thank you for playing ZZT.`
//! (`SRC/ZZT.PAS:186-192`). The port resolves the container beside the world and
//! falls back to a plain `END*.MSG` there, like the other DOS asset lookups.

use std::path::Path;

use crate::zztdat::{decode_lines, load_end_message_resource};

/// The resource names selected by `Chr(49 + Random(4))` (`GAME.PAS:1699`).
pub const END_MESSAGES: [&str; 4] = ["END1.MSG", "END2.MSG", "END3.MSG", "END4.MSG"];

/// Maps a random value to an `ENDn.MSG` name. The reference uses `Random(4)`,
/// which yields `0..=3`; modulo keeps a caller-supplied seed in range.
pub fn end_message_name(random: u32) -> &'static str {
    END_MESSAGES[(random % END_MESSAGES.len() as u32) as usize]
}

/// Loads an exit message through `ZZT.DAT` first, then a plain file beside the
/// world. Lines are CP437-decoded and control characters are replaced so a
/// world-supplied message cannot inject terminal escapes.
pub fn load_end_message(world_path: Option<&Path>, name: &str) -> Option<Vec<String>> {
    // `GamePrintRegisterMessage` loops `until s = '@'` and prints only
    // `s <> '@'` (`SRC/GAME.PAS:1711-1721`), so the `@` terminator is
    // dropped instead of becoming a trailing blank line.
    let lines = load_end_message_resource(world_path, name)?;
    Some(
        decode_lines(lines)
            .into_iter()
            .map(|line| sanitize(&line))
            .collect(),
    )
}

/// The reference registered-version banner (`SRC/ZZT.PAS:186-192`).
pub fn registered_exit_lines() -> Vec<String> {
    vec![
        String::new(),
        "  Registered version -- Thank you for playing ZZT.".to_string(),
        String::new(),
    ]
}

fn sanitize(value: &str) -> String {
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
    use crate::zztdat::{HEADER_SIZE, MAX_RESOURCE_DATA_FILES};
    use std::fs;

    fn build_dat(name: &str, lines: &[&[u8]]) -> Vec<u8> {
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
        data
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let directory =
            std::env::temp_dir().join(format!("zzt-port-exit-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        directory
    }

    // Reference: `s := 'END' + Chr(49 + Random(4)) + '.MSG'`
    // (`GAME.PAS:1699`).
    #[test]
    fn selects_end1_through_end4() {
        assert_eq!(end_message_name(0), "END1.MSG");
        assert_eq!(end_message_name(1), "END2.MSG");
        assert_eq!(end_message_name(2), "END3.MSG");
        assert_eq!(end_message_name(3), "END4.MSG");
        assert_eq!(end_message_name(4), "END1.MSG");
        assert_eq!(end_message_name(u32::MAX), "END4.MSG");
    }

    // Reference `GamePrintRegisterMessage` scans
    // the resource header for the selected name and drops the `@` terminator
    // instead of printing it as an extra blank line (`GAME.PAS:1703-1723`).
    #[test]
    fn loads_an_end_message_from_the_container() {
        let directory = temp_dir("dat");
        fs::write(
            directory.join("ZZT.DAT"),
            build_dat("END2.MSG", &[b"Thanks for playing ZZT!", b""]),
        )
        .unwrap();
        let world = directory.join("DEMO.ZZT");

        assert_eq!(
            load_end_message(Some(&world), "END2.MSG"),
            Some(vec!["Thanks for playing ZZT!".to_string(), String::new()])
        );
        assert_eq!(load_end_message(Some(&world), "END1.MSG"), None);

        let _ = fs::remove_dir_all(&directory);
    }

    // The port extension: a plain `END*.MSG` beside the world is read when the
    // container is absent (`TXTWIND.PAS:518-598` asset resolution).
    #[test]
    fn falls_back_to_a_plain_end_message() {
        let directory = temp_dir("plain");
        fs::write(directory.join("END3.MSG"), b"Plain message\r\n").unwrap();
        let world = directory.join("DEMO.ZZT");

        assert_eq!(
            load_end_message(Some(&world), "END3.MSG"),
            Some(vec!["Plain message".to_string()])
        );

        let _ = fs::remove_dir_all(&directory);
    }

    // Reference: `GamePrintRegisterMessage` reads CP437 Pascal-string lines
    // (`GAME.PAS:1711-1721`). CP437 decoding maps control bytes to printable
    // glyphs, so an ESC byte cannot reach the terminal as a control sequence.
    #[test]
    fn cp437_decoding_prevents_terminal_escapes() {
        let directory = temp_dir("control");
        fs::write(
            directory.join("ZZT.DAT"),
            build_dat("END1.MSG", &[b"safe\x1b[31mtext"]),
        )
        .unwrap();
        let world = directory.join("DEMO.ZZT");

        assert_eq!(
            load_end_message(Some(&world), "END1.MSG"),
            Some(vec!["safe←[31mtext".to_string()])
        );

        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn sanitize_replaces_decoded_control_characters() {
        assert_eq!(sanitize("safe\u{1b}[31mtext"), "safe?[31mtext");
    }

    // Reference: a registered `zzt.cfg` prints this banner instead of an END
    // message (`ZZT.PAS:186-192`).
    #[test]
    fn registered_exit_lines_match_the_reference_banner() {
        assert_eq!(
            registered_exit_lines(),
            vec![
                String::new(),
                "  Registered version -- Thank you for playing ZZT.".to_string(),
                String::new()
            ]
        );
    }
}
