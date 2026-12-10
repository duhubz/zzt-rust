//! Read-only `ZZT.DAT` resource lookup for in-game help files.
//!
//! Reference: `TResourceDataHeader` (`SRC/TXTWIND.PAS:46-50`) and
//! `TextWindowOpenFile` (`SRC/TXTWIND.PAS:518-598`). The header is a raw DOS
//! record: an `i16` entry count, 24 Pascal `string[50]` names, then 24
//! little-endian `i32` file offsets. Each entry is a run of Pascal-string lines
//! terminated by a line containing only `@`; the terminator is kept as an empty
//! line because the reference counts it before clearing it.
//!
//! The port only reads this container. It never writes `ZZT.DAT`.

use std::fs;
use std::path::{Path, PathBuf};

use crate::textfile::split_lines;
use crate::tui::cp437::cp437_char;

/// `MAX_RESOURCE_DATA_FILES` (`SRC/TXTWIND.PAS:33`).
pub(crate) const MAX_RESOURCE_DATA_FILES: usize = 24;

/// A Pascal `string[50]` slot: one length byte plus 50 data bytes.
const NAME_FIELD_SIZE: usize = 51;

/// `SizeOf(TResourceDataHeader)`: `i16` count, 24 names, 24 `i32` offsets.
pub(crate) const HEADER_SIZE: usize =
    2 + MAX_RESOURCE_DATA_FILES * NAME_FIELD_SIZE + MAX_RESOURCE_DATA_FILES * 4;

/// Upper bound on a world-supplied container. The original `ZZT.DAT` is about
/// 90 KiB; a much larger file is rejected before it can exhaust memory.
const MAX_RESOURCE_DATA_SIZE: u64 = 16 * 1024 * 1024;

/// A parsed resource container. Entry names are decoded through CP437 and
/// matched case-insensitively, like `UpCaseString` in the reference.
pub(crate) struct ResourceData {
    data: Vec<u8>,
    entries: Vec<(String, usize)>,
}

impl ResourceData {
    /// Reads and parses a `ZZT.DAT` header. A missing, short, oversized,
    /// non-regular, or empty container is treated as absent; the caller then
    /// falls back to a plain file.
    pub(crate) fn read(path: &Path) -> Option<Self> {
        let metadata = fs::metadata(path).ok()?;
        if !metadata.is_file() || metadata.len() > MAX_RESOURCE_DATA_SIZE {
            return None;
        }
        let data = fs::read(path).ok()?;
        if data.len() < HEADER_SIZE {
            return None;
        }
        let entry_count = i16::from_le_bytes([data[0], data[1]]);
        if entry_count <= 0 {
            return None;
        }
        // The reference loops `1..EntryCount` over a 24-slot array. Clamp so a
        // corrupt count cannot index past the header.
        let count = (entry_count as usize).min(MAX_RESOURCE_DATA_FILES);
        let mut entries = Vec::with_capacity(count);
        for index in 0..count {
            let name_start = 2 + index * NAME_FIELD_SIZE;
            let name_length = usize::from(data[name_start]).min(50);
            let name_bytes = &data[name_start + 1..name_start + 1 + name_length];
            let name: String = name_bytes.iter().map(|&byte| cp437_char(byte)).collect();
            let offset_start =
                2 + MAX_RESOURCE_DATA_FILES * NAME_FIELD_SIZE + index * std::mem::size_of::<u32>();
            let offset = u32::from_le_bytes([
                data[offset_start],
                data[offset_start + 1],
                data[offset_start + 2],
                data[offset_start + 3],
            ]) as usize;
            entries.push((name, offset));
        }
        Some(Self { data, entries })
    }

    /// Returns the decoded lines for `file_name`, or `None` when no entry
    /// matches. Matching is ASCII case-insensitive over CP437-decoded names,
    /// like `UpCaseString`. The reference keeps scanning and the last matching
    /// entry wins (`TXTWIND.PAS:554-559`). A matching entry whose offset cannot
    /// be read yields an empty vector; the reference treats that as zero lines
    /// and does not fall back to a plain file (`TXTWIND.PAS:561-595`).
    pub(crate) fn lines(&self, file_name: &str) -> Option<Vec<Vec<u8>>> {
        let offset = self
            .entries
            .iter()
            .rev()
            .find(|(name, _)| name.eq_ignore_ascii_case(file_name))
            .map(|(_, offset)| *offset)?;
        Some(self.read_entry(offset, true))
    }

    /// Like [`ResourceData::lines`], but drops the `@` terminator line instead
    /// of keeping it as a trailing empty line, matching `GamePrintRegisterMessage`
    /// (`SRC/GAME.PAS:1711-1721`).
    pub(crate) fn lines_without_terminator(&self, file_name: &str) -> Option<Vec<Vec<u8>>> {
        let offset = self
            .entries
            .iter()
            .rev()
            .find(|(name, _)| name.eq_ignore_ascii_case(file_name))
            .map(|(_, offset)| *offset)?;
        Some(self.read_entry(offset, false))
    }

    /// Reads Pascal-string lines from `offset` until an `@` terminator or the
    /// end of the container (`SRC/TXTWIND.PAS:570-595`, `SRC/GAME.PAS:1711-1721`).
    /// A truncated final line is kept as far as it was read, matching the
    /// reference's partial `BlockRead` before the `IOResult` check ends the
    /// loop. Only a complete one-byte `@` line terminates the entry; a
    /// truncated multi-byte line that happens to contain `@` is data.
    fn read_entry(&self, mut position: usize, keep_terminator_as_blank: bool) -> Vec<Vec<u8>> {
        if position >= self.data.len() {
            return Vec::new();
        }
        let mut lines = Vec::new();
        loop {
            if position >= self.data.len() {
                break;
            }
            let length = usize::from(self.data[position]);
            position += 1;
            if length == 0 {
                lines.push(Vec::new());
                continue;
            }
            let available = self.data.len() - position;
            let taken = length.min(available);
            let line = &self.data[position..position + taken];
            position += taken;
            if taken == length && line == b"@" {
                if keep_terminator_as_blank {
                    // `TextWindowOpenFile` counts the `@` line before replacing
                    // it with an empty string (`TXTWIND.PAS:583-592`).
                    lines.push(Vec::new());
                }
                break;
            }
            lines.push(line.to_vec());
            if taken < length {
                break;
            }
        }
        lines
    }
}

/// Reads a DOS resource through `ZZT.DAT` first, then as a plain file beside the
/// world (`TextWindowOpenFile`, `TXTWIND.PAS:518-598`). Returns raw CP437 lines.
///
/// The lookup order is the reference DAT-then-plain order over two directories:
/// `ZZT.DAT` is tried beside the world and then in the working directory, then
/// a plain file is tried beside the world and then in the working directory
/// (`TXTWIND.PAS:544-570`, `561-569`; `ResourceDataFileName := 'ZZT.DAT'`,
/// `SRC/ZZT.PAS:151`). The beside-world location stays first as the port's
/// preferred compatibility location (DIV-018/DIV-048, ADR 0059).
///
/// `allow_dat` is false for `*`-prefixed names, which force a plain-file read in
/// the reference (`TXTWIND.PAS:535-540`). A matching container entry is
/// authoritative: an unreadable entry yields no lines and does not fall back to
/// a plain file (`TXTWIND.PAS:561-595`). An absent, empty, or unreadable
/// resource returns `None`. Plain fallback files must be regular files
/// (symlinks to regular files are followed); directories and special files are
/// treated as absent.
pub(crate) fn load_resource(
    world_path: Option<&Path>,
    file_name: &str,
    allow_dat: bool,
) -> Option<Vec<Vec<u8>>> {
    load_resource_in_with_extra(
        world_path,
        Path::new("."),
        crate::fsutil::extra_asset_dirs(),
        file_name,
        allow_dat,
    )
}

/// Like [`load_resource`], but drops the `@` terminator from `ZZT.DAT` entries
/// (`GamePrintRegisterMessage`, `SRC/GAME.PAS:1711-1721`).
pub(crate) fn load_end_message_resource(
    world_path: Option<&Path>,
    file_name: &str,
) -> Option<Vec<Vec<u8>>> {
    load_resource_in_with_terminator(
        world_path,
        Path::new("."),
        crate::fsutil::extra_asset_dirs(),
        file_name,
        true,
        false,
    )
}

/// Testable `load_resource` variant with an injectable working directory (the
/// DOS current-directory stand-in). Production always passes `.`; tests pass a
/// temporary directory so the fallback can be pinned without changing the
/// process working directory.
#[cfg(test)]
pub(crate) fn load_resource_in(
    world_path: Option<&Path>,
    working_directory: &Path,
    file_name: &str,
    allow_dat: bool,
) -> Option<Vec<Vec<u8>>> {
    load_resource_in_with_extra(world_path, working_directory, &[], file_name, allow_dat)
}

/// [`load_resource_in`] with injectable program data directories appended after
/// the beside-world and working-directory locations (DIV-250, ADR 0074).
pub(crate) fn load_resource_in_with_extra(
    world_path: Option<&Path>,
    working_directory: &Path,
    extra: &[PathBuf],
    file_name: &str,
    allow_dat: bool,
) -> Option<Vec<Vec<u8>>> {
    load_resource_in_with_terminator(
        world_path,
        working_directory,
        extra,
        file_name,
        allow_dat,
        true,
    )
}

fn load_resource_in_with_terminator(
    world_path: Option<&Path>,
    working_directory: &Path,
    extra: &[PathBuf],
    file_name: &str,
    allow_dat: bool,
    keep_terminator_as_blank: bool,
) -> Option<Vec<Vec<u8>>> {
    let directories = crate::fsutil::asset_directories_with(world_path, working_directory, extra);

    if allow_dat {
        for directory in &directories {
            if let Some(path) = crate::fsutil::resolve_case_insensitive(directory, "ZZT.DAT")
                && let Some(resource) = ResourceData::read(&path)
                && let Some(lines) = if keep_terminator_as_blank {
                    resource.lines(file_name)
                } else {
                    resource.lines_without_terminator(file_name)
                }
            {
                return (!lines.is_empty()).then_some(lines);
            }
        }
    }

    for directory in &directories {
        let path = crate::fsutil::resolve_case_insensitive(directory, file_name)
            .unwrap_or_else(|| directory.join(file_name));
        // Plain resources must be regular files; a directory, FIFO, or device is
        // treated as absent so a world-supplied resource cannot block the reader.
        let is_file = fs::metadata(&path)
            .map(|metadata| metadata.is_file())
            .unwrap_or(false);
        if !is_file {
            continue;
        }
        let Ok(data) = fs::read(&path) else {
            continue;
        };
        let lines = split_lines(&data);
        // An existing plain file beside the world is authoritative even when
        // empty — do not fall through to the working-directory copy.
        return (!lines.is_empty()).then_some(lines);
    }
    None
}

/// Whether an exact resource name exists, even when its content is empty. The
/// 8.3 fallback in `GameFlow::load_linked_file` uses this to avoid opening a
/// different file when the exact name is present but empty.
pub(crate) fn resource_exists(
    world_path: Option<&Path>,
    working_directory: &Path,
    extra: &[PathBuf],
    file_name: &str,
    allow_dat: bool,
) -> bool {
    let directories = crate::fsutil::asset_directories_with(world_path, working_directory, extra);

    if allow_dat {
        for directory in &directories {
            if let Some(path) = crate::fsutil::resolve_case_insensitive(directory, "ZZT.DAT")
                && let Some(resource) = ResourceData::read(&path)
                && resource.lines(file_name).is_some()
            {
                return true;
            }
        }
    }

    directories
        .iter()
        .any(|directory| crate::fsutil::resolve_case_insensitive(directory, file_name).is_some())
}

/// Shared `TextWindowOpenFile` loader (`SRC/TXTWIND.PAS:518-598`, `DIV-073`,
/// `DIV-214`) used by OOP windows, `H`/`F`, About, editor
/// `H` help, and board-list `!-` links:
/// 1. Strips leading `*` to bypass `ZZT.DAT` and read a plain file only.
/// 2. Enforces `is_plain_file_name` (`DIV-073`).
/// 3. Appends `.HLP` when no dot is present.
/// 4. Tries the exact name first; if absent (not empty), falls back to the DOS
///    8.3 truncated base (`DIV-214`).
/// 5. Decodes CP437 and truncates every line to 50 characters.
pub(crate) fn load_linked_help_file(
    world_path: Option<&Path>,
    raw_name: &str,
) -> Option<(Vec<String>, String)> {
    let (name, allow_dat) = match raw_name.strip_prefix('*') {
        Some(stripped) => (stripped, false),
        None => (raw_name, true),
    };
    load_linked_help_file_with_dat(world_path, name, allow_dat)
}

/// Like [`load_linked_help_file`], with an explicit `allow_dat` flag (when the
/// caller has already stripped `*`).
pub(crate) fn load_linked_help_file_with_dat(
    world_path: Option<&Path>,
    name: &str,
    allow_dat: bool,
) -> Option<(Vec<String>, String)> {
    load_linked_help_file_with_dat_in(
        world_path,
        crate::fsutil::extra_asset_dirs(),
        name,
        allow_dat,
    )
}

fn load_linked_help_file_with_dat_in(
    world_path: Option<&Path>,
    extra: &[PathBuf],
    name: &str,
    allow_dat: bool,
) -> Option<(Vec<String>, String)> {
    if !crate::textfile::is_plain_file_name(name) {
        return None;
    }
    let mut file_name = name.to_string();
    if !file_name.contains('.') {
        file_name.push_str(".HLP");
    }
    let load_decoded = |target: &str| {
        let raw =
            load_resource_in_with_extra(world_path, Path::new("."), extra, target, allow_dat)?;
        let lines: Vec<String> = decode_lines(raw)
            .into_iter()
            .map(|line| crate::textfile::truncate_line(&line))
            .collect();
        Some((lines, target.to_ascii_uppercase()))
    };
    if let Some(result) = load_decoded(&file_name) {
        return Some(result);
    }
    // Keep exact-name lookup authoritative when the file exists but is empty.
    if resource_exists(world_path, Path::new("."), extra, &file_name, allow_dat) {
        return None;
    }
    let truncated = crate::textfile::dos_8_3_name(&file_name)?;
    if truncated.eq_ignore_ascii_case(&file_name) {
        return None;
    }
    load_decoded(&truncated)
}

/// Decodes raw CP437 resource lines into strings.
pub(crate) fn decode_lines(lines: Vec<Vec<u8>>) -> Vec<String> {
    lines
        .into_iter()
        .map(|line| line.iter().map(|&byte| cp437_char(byte)).collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a canonical `ZZT.DAT` with `(name, lines)` entries.
    fn build_dat(entries: &[(&str, &[&[u8]])]) -> Vec<u8> {
        let raw: Vec<(&[u8], &[&[u8]])> = entries
            .iter()
            .map(|(name, lines)| (name.as_bytes(), *lines))
            .collect();
        build_dat_raw(&raw)
    }

    /// Builds a canonical `ZZT.DAT` with raw CP437 name bytes.
    fn build_dat_raw(entries: &[(&[u8], &[&[u8]])]) -> Vec<u8> {
        let mut data = vec![0u8; HEADER_SIZE];
        data[0..2].copy_from_slice(&(entries.len() as i16).to_le_bytes());
        let mut offset = HEADER_SIZE;
        for (index, (name, lines)) in entries.iter().enumerate() {
            let name_start = 2 + index * NAME_FIELD_SIZE;
            data[name_start] = name.len() as u8;
            data[name_start + 1..name_start + 1 + name.len()].copy_from_slice(name);
            let offset_start = 2 + MAX_RESOURCE_DATA_FILES * NAME_FIELD_SIZE + index * 4;
            data[offset_start..offset_start + 4].copy_from_slice(&(offset as u32).to_le_bytes());

            let mut entry = Vec::new();
            for line in *lines {
                entry.push(line.len() as u8);
                entry.extend_from_slice(line);
            }
            entry.push(1);
            entry.push(b'@');
            data.extend_from_slice(&entry);
            offset += entry.len();
        }
        data
    }

    fn write_dat(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let directory =
            std::env::temp_dir().join(format!("zzt-port-zztdat-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("ZZT.DAT");
        fs::write(&path, bytes).unwrap();
        path
    }

    // Reference: `TResourceDataHeader` is an i16 count, 24 string[50] names,
    // and 24 longint offsets (`TXTWIND.PAS:46-50`); `TextWindowOpenFile`
    // matches names case-insensitively (`TXTWIND.PAS:554-559`).
    #[test]
    fn finds_entries_case_insensitively() {
        let path = write_dat(
            "lookup",
            &build_dat(&[
                ("GAME.HLP", &[b"Playing ZZT", b"Second line"]),
                ("ORDER.HLP", &[b"Order form"]),
            ]),
        );
        let resource = ResourceData::read(&path).expect("parse");

        assert_eq!(
            resource.lines("game.hlp"),
            Some(vec![
                b"Playing ZZT".to_vec(),
                b"Second line".to_vec(),
                Vec::new()
            ])
        );
        assert_eq!(
            resource.lines("ORDER.HLP"),
            Some(vec![b"Order form".to_vec(), Vec::new()])
        );
        assert_eq!(resource.lines("MISSING.HLP"), None);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    // Reference: names are Pascal strings of CP437 bytes compared after
    // `UpCaseString` (`TXTWIND.PAS:554-559`), so a high-byte name such as
    // `café.HLP` must match after CP437 decoding.
    #[test]
    fn matches_cp437_entry_names() {
        let path = write_dat("cp437", &build_dat_raw(&[(b"caf\x82.HLP", &[b"text"])]));
        let resource = ResourceData::read(&path).expect("parse");
        assert_eq!(
            resource.lines("café.HLP"),
            Some(vec![b"text".to_vec(), Vec::new()])
        );
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    // Reference: the lookup loop does not break on the first match, so the last
    // duplicate entry wins (`TXTWIND.PAS:554-559`).
    #[test]
    fn the_last_duplicate_entry_wins() {
        let path = write_dat(
            "duplicate",
            &build_dat(&[("GAME.HLP", &[b"first"]), ("GAME.HLP", &[b"last"])]),
        );
        let resource = ResourceData::read(&path).expect("parse");
        assert_eq!(
            resource.lines("GAME.HLP"),
            Some(vec![b"last".to_vec(), Vec::new()])
        );
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    // Reference: the `@` terminator is counted and cleared, so it stays as a
    // trailing empty line (`TXTWIND.PAS:583-592`).
    #[test]
    fn terminator_becomes_a_trailing_empty_line() {
        let path = write_dat("terminator", &build_dat(&[("GAME.HLP", &[b"only"])]));
        let resource = ResourceData::read(&path).expect("parse");
        assert_eq!(
            resource.lines("GAME.HLP"),
            Some(vec![b"only".to_vec(), Vec::new()])
        );
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    // Reference: a zero-length Pascal string is an empty line and does not
    // consume more bytes (`TXTWIND.PAS:582-585`).
    #[test]
    fn preserves_empty_lines_and_high_bytes() {
        let path = write_dat(
            "content",
            &build_dat(&[("GAME.HLP", &[b"", &[0xB1, b'x'], b"$Heading"])]),
        );
        let resource = ResourceData::read(&path).expect("parse");
        assert_eq!(
            resource.lines("GAME.HLP"),
            Some(vec![
                Vec::new(),
                vec![0xB1, b'x'],
                b"$Heading".to_vec(),
                Vec::new()
            ])
        );
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn short_or_empty_headers_are_ignored() {
        let path = write_dat("short", &[0, 1, b'X']);
        assert!(ResourceData::read(&path).is_none());
        let _ = fs::remove_dir_all(path.parent().unwrap());

        let path = write_dat("zero", &build_dat(&[]));
        assert!(ResourceData::read(&path).is_none());
        let _ = fs::remove_dir_all(path.parent().unwrap());

        let path = write_dat("negative", &{
            let mut data = build_dat(&[]);
            data[0..2].copy_from_slice(&(-1i16).to_le_bytes());
            data
        });
        assert!(ResourceData::read(&path).is_none());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    // A world-supplied container must not exhaust memory or block on a special
    // file; only a regular file within the size cap is read.
    #[test]
    fn oversized_or_non_regular_containers_are_ignored() {
        let directory =
            std::env::temp_dir().join(format!("zzt-port-zztdat-{}-limits", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();

        let oversized = directory.join("ZZT.DAT");
        let file = fs::File::create(&oversized).unwrap();
        file.set_len(MAX_RESOURCE_DATA_SIZE + 1).unwrap();
        drop(file);
        assert!(ResourceData::read(&oversized).is_none());
        fs::remove_file(&oversized).unwrap();

        fs::create_dir(&oversized).unwrap();
        assert!(ResourceData::read(&oversized).is_none());

        let _ = fs::remove_dir_all(&directory);
    }

    // The reference loops `1..EntryCount` over a fixed 24-slot array; clamping
    // keeps a corrupt count from reading past the header.
    #[test]
    fn clamps_an_oversized_entry_count() {
        let mut data = build_dat(&[("GAME.HLP", &[b"text"])]);
        data[0..2].copy_from_slice(&99i16.to_le_bytes());
        let path = write_dat("oversized", &data);
        let resource = ResourceData::read(&path).expect("parse");
        assert_eq!(resource.entries.len(), MAX_RESOURCE_DATA_FILES);
        assert_eq!(
            resource.lines("GAME.HLP"),
            Some(vec![b"text".to_vec(), Vec::new()])
        );
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    // Reference: `TResourceDataHeader.Name` is a `string[50]`
    // (`TXTWIND.PAS:46-50`); a corrupt length byte is clamped so it cannot read
    // past the fixed header.
    #[test]
    fn clamps_an_oversized_name_length() {
        let mut data = build_dat(&[("GAME.HLP", &[b"text"])]);
        data[2] = 200;
        let path = write_dat("name-length", &data);
        let resource = ResourceData::read(&path).expect("parse");
        assert_eq!(resource.entries[0].0.chars().count(), 50);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    // The container is read-only; parsing and lookup must not rewrite it.
    #[test]
    fn reading_a_container_does_not_modify_it() {
        let path = write_dat("immutable", &build_dat(&[("GAME.HLP", &[b"text"])]));
        let before = fs::read(&path).unwrap();
        let resource = ResourceData::read(&path).expect("parse");
        let _ = resource.lines("GAME.HLP");
        assert_eq!(fs::read(&path).unwrap(), before);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    // Reference: a matching entry whose seek fails leaves `LineCount = 0`;
    // `TextWindowOpenFile` does not fall back to a plain file after a match
    // (`TXTWIND.PAS:561-595`).
    #[test]
    fn an_out_of_range_offset_has_no_lines() {
        let mut data = build_dat(&[("GAME.HLP", &[b"text"])]);
        let offset_start = 2 + MAX_RESOURCE_DATA_FILES * NAME_FIELD_SIZE;
        data[offset_start..offset_start + 4].copy_from_slice(&(u32::MAX).to_le_bytes());
        let path = write_dat("offset", &data);
        let resource = ResourceData::read(&path).expect("parse");
        assert_eq!(resource.lines("GAME.HLP"), Some(Vec::new()));
        assert_eq!(resource.lines("MISSING.HLP"), None);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    // Reference: `BlockRead` may return a short line and then `IOResult` ends
    // the loop; the bytes already read stay in the line.
    #[test]
    fn a_truncated_final_line_is_kept_as_read() {
        let mut data = build_dat(&[("GAME.HLP", &[b"text"])]);
        let offset_start = 2 + MAX_RESOURCE_DATA_FILES * NAME_FIELD_SIZE;
        let offset = u32::from_le_bytes(data[offset_start..offset_start + 4].try_into().unwrap());
        data.truncate(offset as usize + 1 + 2);
        data[offset as usize] = 5;
        let path = write_dat("truncated", &data);
        let resource = ResourceData::read(&path).expect("parse");
        assert_eq!(
            resource.lines("GAME.HLP"),
            Some(vec![data[offset as usize + 1..].to_vec()])
        );
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    // Reference: the `@` check compares the whole declared-length string, so a
    // truncated multi-byte line containing `@` is data, not a terminator.
    #[test]
    fn a_truncated_at_byte_is_not_a_terminator() {
        let mut data = build_dat(&[("GAME.HLP", &[b"text"])]);
        let offset_start = 2 + MAX_RESOURCE_DATA_FILES * NAME_FIELD_SIZE;
        let offset = u32::from_le_bytes(data[offset_start..offset_start + 4].try_into().unwrap());
        data.truncate(offset as usize + 2);
        data[offset as usize] = 2;
        data[offset as usize + 1] = b'@';
        let path = write_dat("truncated-at", &data);
        let resource = ResourceData::read(&path).expect("parse");
        assert_eq!(resource.lines("GAME.HLP"), Some(vec![b"@".to_vec()]));
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    // Reference: `TextWindowOpenFile` reads `ZZT.DAT` first (`TXTWIND.PAS:544-570`)
    // and then `Assign(tf, filename)`, which resolves the bare name against the
    // DOS current directory (`561-569`); `ResourceDataFileName` is the bare
    // `'ZZT.DAT'` (`SRC/ZZT.PAS:151`). The port keeps the beside-world location
    // first, then falls back to the working directory (DIV-018/DIV-048, ADR 0059).
    #[test]
    fn load_resource_falls_back_to_the_working_directory() {
        let root =
            std::env::temp_dir().join(format!("zzt-port-zztdat-{}-fallback", std::process::id()));
        let beside = root.join("worlds");
        let working = root.join("run");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&beside).unwrap();
        fs::create_dir_all(&working).unwrap();
        let world = beside.join("DEMO.ZZT");

        // A plain file in the working directory is reachable when the world
        // directory has nothing.
        fs::write(working.join("ABOUT.HLP"), b"from working\r\n").unwrap();
        assert_eq!(
            load_resource_in(Some(&world), &working, "ABOUT.HLP", true),
            Some(vec![b"from working".to_vec()])
        );

        // The beside-world plain file wins over the working-directory copy.
        fs::write(beside.join("ABOUT.HLP"), b"beside\r\n").unwrap();
        assert_eq!(
            load_resource_in(Some(&world), &working, "ABOUT.HLP", true),
            Some(vec![b"beside".to_vec()])
        );

        // A container in the working directory wins over both plain files
        // because the reference reads `ZZT.DAT` before `Assign(tf, filename)`.
        fs::write(
            working.join("ZZT.DAT"),
            build_dat(&[("ABOUT.HLP", &[b"from working container"])]),
        )
        .unwrap();
        assert_eq!(
            load_resource_in(Some(&world), &working, "ABOUT.HLP", true),
            Some(vec![b"from working container".to_vec(), Vec::new()])
        );

        // A beside-world container wins over the working-directory container.
        fs::write(
            beside.join("ZZT.DAT"),
            build_dat(&[("ABOUT.HLP", &[b"from beside container"])]),
        )
        .unwrap();
        assert_eq!(
            load_resource_in(Some(&world), &working, "ABOUT.HLP", true),
            Some(vec![b"from beside container".to_vec(), Vec::new()])
        );

        // A beside-world container without the entry falls through to the
        // working-directory container (the reference scans for a name match).
        fs::write(
            beside.join("ZZT.DAT"),
            build_dat(&[("OTHER.HLP", &[b"other"])]),
        )
        .unwrap();
        assert_eq!(
            load_resource_in(Some(&world), &working, "ABOUT.HLP", true),
            Some(vec![b"from working container".to_vec(), Vec::new()])
        );

        // A `*` prefix forces the plain read (`TXTWIND.PAS:535-540`), so both
        // containers are skipped and the beside-world plain file is used.
        assert_eq!(
            load_resource_in(Some(&world), &working, "ABOUT.HLP", false),
            Some(vec![b"beside".to_vec()])
        );

        // Without a beside-world plain file, the `*` plain read falls back to
        // the working directory too.
        fs::remove_file(beside.join("ABOUT.HLP")).unwrap();
        assert_eq!(
            load_resource_in(Some(&world), &working, "ABOUT.HLP", false),
            Some(vec![b"from working".to_vec()])
        );

        let _ = fs::remove_dir_all(&root);
    }

    // Reference: once an entry matches, the container is authoritative for that
    // name even when the entry cannot be read; the loader does not fall back to
    // a plain file (`TXTWIND.PAS:561-595`). The fallback directories do not
    // change that rule.
    #[test]
    fn a_matching_but_unreadable_beside_world_entry_does_not_fall_back_to_the_working_directory() {
        let root = std::env::temp_dir().join(format!(
            "zzt-port-zztdat-{}-fallback-authoritative",
            std::process::id()
        ));
        let beside = root.join("worlds");
        let working = root.join("run");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&beside).unwrap();
        fs::create_dir_all(&working).unwrap();
        let world = beside.join("DEMO.ZZT");

        fs::write(working.join("ABOUT.HLP"), b"from working\r\n").unwrap();
        let mut data = build_dat(&[("ABOUT.HLP", &[b"container"])]);
        let offset_start = 2 + MAX_RESOURCE_DATA_FILES * NAME_FIELD_SIZE;
        data[offset_start..offset_start + 4].copy_from_slice(&(u32::MAX).to_le_bytes());
        fs::write(beside.join("ZZT.DAT"), data).unwrap();

        assert_eq!(
            load_resource_in(Some(&world), &working, "ABOUT.HLP", true),
            None
        );

        let _ = fs::remove_dir_all(&root);
    }

    // Reference: `TextWindowOpenFile` tries `ZZT.DAT` first and then a plain
    // file beside the world; a `*` prefix forces the plain-file read
    // (`TXTWIND.PAS:518-598`).
    #[test]
    fn load_resource_prefers_dat_then_falls_back_to_a_plain_file() {
        let directory =
            std::env::temp_dir().join(format!("zzt-port-zztdat-{}-load", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let world = directory.join("DEMO.ZZT");

        fs::write(directory.join("ABOUT.HLP"), b"plain\r\n").unwrap();
        assert_eq!(
            load_resource(Some(&world), "ABOUT.HLP", true),
            Some(vec![b"plain".to_vec()])
        );

        fs::write(
            directory.join("ZZT.DAT"),
            build_dat(&[("ABOUT.HLP", &[b"from container"])]),
        )
        .unwrap();
        assert_eq!(
            load_resource(Some(&world), "ABOUT.HLP", true),
            Some(vec![b"from container".to_vec(), Vec::new()])
        );
        assert_eq!(
            load_resource(Some(&world), "ABOUT.HLP", false),
            Some(vec![b"plain".to_vec()])
        );
        assert_eq!(load_resource(Some(&world), "MISSING.HLP", true), None);

        let _ = fs::remove_dir_all(&directory);
    }

    // Reference: once an entry matches, an unreadable offset yields zero lines
    // and the loader does not fall back to a plain file (`TXTWIND.PAS:561-595`).
    #[test]
    fn a_matching_but_unreadable_entry_does_not_fall_back() {
        let directory =
            std::env::temp_dir().join(format!("zzt-port-zztdat-{}-unreadable", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let world = directory.join("DEMO.ZZT");
        fs::write(directory.join("ABOUT.HLP"), b"plain\r\n").unwrap();

        let mut data = build_dat(&[("ABOUT.HLP", &[b"container"])]);
        let offset_start = 2 + MAX_RESOURCE_DATA_FILES * NAME_FIELD_SIZE;
        data[offset_start..offset_start + 4].copy_from_slice(&(u32::MAX).to_le_bytes());
        fs::write(directory.join("ZZT.DAT"), data).unwrap();

        assert_eq!(load_resource(Some(&world), "ABOUT.HLP", true), None);

        let _ = fs::remove_dir_all(&directory);
    }

    // A plain fallback must be a regular file; empty files and directories are
    // treated as absent instead of being read or blocking.
    #[test]
    fn load_resource_ignores_empty_and_non_regular_plain_files() {
        let directory = std::env::temp_dir().join(format!(
            "zzt-port-zztdat-{}-plain-limits",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let world = directory.join("DEMO.ZZT");

        fs::write(directory.join("ABOUT.HLP"), b"").unwrap();
        assert_eq!(load_resource(Some(&world), "ABOUT.HLP", true), None);

        fs::remove_file(directory.join("ABOUT.HLP")).unwrap();
        fs::create_dir(directory.join("ABOUT.HLP")).unwrap();
        assert_eq!(load_resource(Some(&world), "ABOUT.HLP", true), None);

        let _ = fs::remove_dir_all(&directory);
    }

    // Reference: an existing empty plain file beside the world is
    // authoritative and must NOT fall through to a non-empty file in the
    // working directory.
    #[test]
    fn empty_beside_world_plain_file_does_not_fall_through_to_cwd_r14_l8b() {
        let root = std::env::temp_dir().join(format!(
            "zzt-port-zztdat-{}-empty-no-fallthrough",
            std::process::id()
        ));
        let world_dir = root.join("world");
        let cwd_dir = root.join("cwd");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&world_dir).unwrap();
        fs::create_dir_all(&cwd_dir).unwrap();
        let world = world_dir.join("DEMO.ZZT");

        fs::write(world_dir.join("ABOUT.HLP"), b"").unwrap();
        fs::write(cwd_dir.join("ABOUT.HLP"), b"From cwd\r\n").unwrap();

        assert_eq!(
            load_resource_in(Some(&world), &cwd_dir, "ABOUT.HLP", false),
            None,
            "empty beside-world file must not fall through to cwd (R14-L8b)"
        );

        let _ = fs::remove_dir_all(&root);
    }

    // DIV-250 / ADR 0074: a packaged world may live outside the install
    // directory, so help resources resolve from the program data directory after
    // the beside-world and working-directory locations.
    #[test]
    fn help_resolves_from_program_data_dir_when_the_world_is_elsewhere() {
        let root = std::env::temp_dir().join(format!(
            "zzt-port-zztdat-{}-program-data",
            std::process::id()
        ));
        let world_dir = root.join("worlds");
        let data_dir = root.join("share/zzt-rust");
        let working = root.join("run");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&world_dir).unwrap();
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&working).unwrap();
        let world = world_dir.join("CITY.ZZT");
        fs::write(
            data_dir.join("ZZT.DAT"),
            build_dat(&[("ABOUT.HLP", &[b"from program data"])]),
        )
        .unwrap();

        assert_eq!(
            load_resource_in_with_extra(
                Some(&world),
                &working,
                std::slice::from_ref(&data_dir),
                "ABOUT.HLP",
                true
            ),
            Some(vec![b"from program data".to_vec(), Vec::new()])
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn local_zzt_dat_beside_the_world_beats_the_program_data_dir() {
        let root = std::env::temp_dir().join(format!(
            "zzt-port-zztdat-{}-program-data-precedence",
            std::process::id()
        ));
        let world_dir = root.join("worlds");
        let data_dir = root.join("share/zzt-rust");
        let working = root.join("run");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&world_dir).unwrap();
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&working).unwrap();
        let world = world_dir.join("CITY.ZZT");
        fs::write(
            world_dir.join("ZZT.DAT"),
            build_dat(&[("ABOUT.HLP", &[b"beside the world"])]),
        )
        .unwrap();
        fs::write(
            data_dir.join("ZZT.DAT"),
            build_dat(&[("ABOUT.HLP", &[b"from program data"])]),
        )
        .unwrap();

        assert_eq!(
            load_resource_in_with_extra(
                Some(&world),
                &working,
                std::slice::from_ref(&data_dir),
                "ABOUT.HLP",
                true
            ),
            Some(vec![b"beside the world".to_vec(), Vec::new()])
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn plain_help_falls_back_to_the_program_data_dir() {
        let root = std::env::temp_dir().join(format!(
            "zzt-port-zztdat-{}-program-data-plain",
            std::process::id()
        ));
        let world_dir = root.join("worlds");
        let data_dir = root.join("share/zzt-rust");
        let working = root.join("run");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&world_dir).unwrap();
        fs::create_dir_all(&data_dir).unwrap();
        fs::create_dir_all(&working).unwrap();
        let world = world_dir.join("CITY.ZZT");
        fs::write(data_dir.join("ABOUT.HLP"), b"plain from program data\r\n").unwrap();

        assert_eq!(
            load_resource_in_with_extra(
                Some(&world),
                &working,
                std::slice::from_ref(&data_dir),
                "ABOUT.HLP",
                true
            ),
            Some(vec![b"plain from program data".to_vec()])
        );

        let _ = fs::remove_dir_all(&root);
    }
}
