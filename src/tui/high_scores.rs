//! `.HI` high-score tables.
//!
//! The reference stores a `THighScoreList` as 30 records of a `string[50]`
//! name plus a 16-bit score (`SRC/GAMEVARS.PAS:143-148`). Names are CP437
//! bytes; scores are little-endian. The reader and writer follow
//! `HighScoresLoad`/`HighScoresSave` (`SRC/EDITOR.PAS:938-970`) and the
//! ordering/display rules follow `HighScoresAdd`/`HighScoresInitTextWindow`
//! (`SRC/EDITOR.PAS:972-1063`).

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use super::cp437::{cp437_char, encode_cp437};

/// `HIGH_SCORE_COUNT` (`SRC/GAMEVARS.PAS:37`).
pub const HIGH_SCORE_COUNT: usize = 30;
/// `TString50` payload capacity.
pub const NAME_CAPACITY: usize = 50;
/// A Pascal `string[50]` length byte plus the score (`i16`).
pub const RECORD_SIZE: usize = 1 + NAME_CAPACITY + 2;
/// The full `THighScoreList` on disk.
pub const FILE_SIZE: usize = RECORD_SIZE * HIGH_SCORE_COUNT;

/// `THighScoreEntry` (`SRC/GAMEVARS.PAS:143-146`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighScoreEntry {
    pub name: String,
    pub score: i16,
}

/// `THighScoreList` (`SRC/GAMEVARS.PAS:148`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighScoreList {
    entries: [HighScoreEntry; HIGH_SCORE_COUNT],
}

impl Default for HighScoreList {
    /// `HighScoresLoad` fills a failed load with empty names and score `-1`
    /// (`SRC/EDITOR.PAS:952-956`).
    fn default() -> Self {
        Self {
            entries: std::array::from_fn(|_| HighScoreEntry {
                name: String::new(),
                score: -1,
            }),
        }
    }
}

impl HighScoreList {
    pub fn entries(&self) -> &[HighScoreEntry; HIGH_SCORE_COUNT] {
        &self.entries
    }

    /// Reads a `.HI` file. A missing, short, or otherwise unreadable file
    /// falls back to the reference defaults rather than failing the game.
    pub fn load_or_default(path: &Path) -> Self {
        Self::load(path).unwrap_or_default()
    }

    /// Reads a `.HI` file, surfacing I/O errors. The caller can decide whether
    /// to fall back to defaults. Follows symlinks to regular files (refusing
    /// directories, FIFOs, and devices; writes refuse symlinks via
    /// `fsutil::write_atomic`), and consumes at most `FILE_SIZE` bytes so a
    /// large or special file cannot block or exhaust memory.
    pub fn load(path: &Path) -> io::Result<Self> {
        let metadata = fs::metadata(path)?;
        if !metadata.is_file() {
            return Ok(Self::default());
        }
        let mut bytes = Vec::with_capacity(FILE_SIZE);
        fs::File::open(path)?
            .take(FILE_SIZE as u64)
            .read_to_end(&mut bytes)?;
        Ok(Self::from_bytes(&bytes).unwrap_or_default())
    }

    /// Writes the reference record layout atomically. Refuses symlinks and
    /// non-regular files so a world directory cannot redirect the write
    /// elsewhere; the shared atomic writer creates a sibling temp file and
    /// renames it over the target (DIV-126, an improvement over the reference's
    /// direct `Rewrite`/`Write` at `SRC/EDITOR.PAS:957-968`).
    pub fn save(&self, path: &Path) -> io::Result<()> {
        crate::fsutil::write_atomic(path, &self.to_bytes())
    }

    /// Decodes the reference record layout. Files shorter than
    /// `FILE_SIZE` are rejected; trailing bytes are ignored, matching a
    /// successful `Read` of the full list.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < FILE_SIZE {
            return None;
        }
        let mut list = Self::default();
        for (index, entry) in list.entries.iter_mut().enumerate() {
            let base = index * RECORD_SIZE;
            let length = (bytes[base] as usize).min(NAME_CAPACITY);
            let name_bytes = &bytes[base + 1..base + 1 + length];
            entry.name = name_bytes.iter().map(|&byte| cp437_char(byte)).collect();
            let score_offset = base + 1 + NAME_CAPACITY;
            entry.score = i16::from_le_bytes([bytes[score_offset], bytes[score_offset + 1]]);
        }
        Some(list)
    }

    /// Encodes the reference record layout: 30 records of a CP437 Pascal
    /// `string[50]` and a little-endian `i16`.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(FILE_SIZE);
        for entry in &self.entries {
            let name = encode_cp437(&entry.name);
            let length = name.len().min(NAME_CAPACITY);
            bytes.push(length as u8);
            bytes.extend_from_slice(&name[..length]);
            bytes.resize(bytes.len() + NAME_CAPACITY - length, 0);
            bytes.extend_from_slice(&entry.score.to_le_bytes());
        }
        bytes
    }

    /// `HighScoresAdd` qualifies a score when it is positive and lands in the
    /// table (`SRC/EDITOR.PAS:1046-1048`).
    pub fn qualifies(&self, score: i16) -> bool {
        self.rank_for(score).is_some()
    }

    /// Returns the table position a score would occupy, or `None` when the
    /// score is non-positive or the table is full.
    pub fn rank_for(&self, score: i16) -> Option<usize> {
        if score <= 0 {
            return None;
        }
        self.insert_position(score)
    }

    /// Inserts `score` with `name` and returns the new rank. Equal scores go
    /// before older equal scores, matching the reference's `<` scan and
    /// downward shift (`SRC/EDITOR.PAS:1046-1053`).
    pub fn insert(&mut self, score: i16, name: &str) -> Option<usize> {
        let position = self.rank_for(score)?;
        for index in (position..HIGH_SCORE_COUNT - 1).rev() {
            self.entries[index + 1] = self.entries[index].clone();
        }
        self.entries[position] = HighScoreEntry {
            name: name.chars().take(NAME_CAPACITY).collect(),
            score,
        };
        Some(position)
    }

    fn insert_position(&self, score: i16) -> Option<usize> {
        let mut position = 0;
        while position < HIGH_SCORE_COUNT && score < self.entries[position].score {
            position += 1;
        }
        (position < HIGH_SCORE_COUNT).then_some(position)
    }

    /// Returns a copy of the display table with `score` inserted at its rank
    /// under `placeholder`, used by the name-entry window before the final
    /// name is committed (`SRC/EDITOR.PAS:1049-1061`).
    pub fn preview_lines(&self, score: i16, placeholder: &str) -> Vec<String> {
        let mut preview = self.clone();
        preview.insert(score, placeholder);
        preview.display_lines()
    }

    /// `HighScoresInitTextWindow` (`SRC/EDITOR.PAS:972-986`): a header, a
    /// dashed separator, and only entries with a non-empty name. Scores are
    /// right-aligned in five columns.
    pub fn display_lines(&self) -> Vec<String> {
        let mut lines = vec![
            "Score  Name".to_string(),
            "-----  ----------------------------------".to_string(),
        ];
        for entry in &self.entries {
            if !entry.name.is_empty() {
                lines.push(format!("{:>5}  {}", entry.score, entry.name));
            }
        }
        lines
    }
}

/// Resolves `<world name>.HI` beside the loaded world. The reference builds
/// the name from `World.Info.Name` in the current directory
/// (`SRC/EDITOR.PAS:942`); resolving beside the world file avoids writing into
/// an unrelated working directory. Only characters that are unsafe in a path
/// component are replaced, ordinary punctuation and CP437-derived Unicode are
/// preserved, and Windows device names are prefixed.
pub fn high_score_path(world_path: &Path, world_name: &str) -> PathBuf {
    let fallback = world_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("ZZT");
    let candidate = if world_name.is_empty() {
        fallback
    } else {
        world_name
    };
    let mut stem: String = candidate
        .chars()
        .map(|character| {
            if character.is_control()
                || matches!(
                    character,
                    '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
                )
            {
                '_'
            } else {
                character
            }
        })
        .collect();
    stem = stem.trim().trim_end_matches([' ', '.']).to_string();
    if stem.is_empty() {
        stem = "ZZT".to_string();
    }
    if is_reserved_windows_name(&stem) {
        stem = format!("_{stem}");
    }
    world_path.with_file_name(format!("{stem}.HI"))
}

/// Ordered `<world name>.HI` load candidates: beside the world first, then the
/// DOS working-directory stand-in. The reference builds the name from
/// `World.Info.Name` and reads it from the current directory
/// (`SRC/EDITOR.PAS:943`); the port keeps the beside-world copy first and falls
/// back to the working directory (DIV-049, ADR 0060).
pub fn high_score_load_paths(
    world_path: &Path,
    world_name: &str,
    working_directory: &Path,
) -> Vec<PathBuf> {
    let beside = high_score_path(world_path, world_name);
    let beside_directory = beside
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if beside_directory == working_directory {
        return vec![beside];
    }
    let Some(file_name) = beside.file_name().map(PathBuf::from) else {
        return vec![beside];
    };
    vec![beside, working_directory.join(file_name)]
}

/// `HighScoresLoad` (`SRC/EDITOR.PAS:938-954`) reads `<World.Info.Name>.HI`
/// from the DOS current directory. The port loads beside the world first, then
/// the working directory. A candidate that exists but cannot be read yields the
/// reference default table instead of falling through, matching the reference's
/// single `IOResult` check (`SRC/EDITOR.PAS:945-954`; DIV-049, ADR 0060).
pub fn load_high_scores(
    world_path: Option<&Path>,
    world_name: &str,
    working_directory: &Path,
) -> HighScoreList {
    let Some(world_path) = world_path else {
        return HighScoreList::default();
    };
    for path in high_score_load_paths(world_path, world_name, working_directory) {
        if fs::symlink_metadata(&path).is_ok() {
            return HighScoreList::load_or_default(&path);
        }
    }
    HighScoreList::default()
}

fn is_reserved_windows_name(stem: &str) -> bool {
    let upper = stem.to_ascii_uppercase();
    let base = upper.split('.').next().unwrap_or(upper.as_str());
    matches!(base, "CON" | "PRN" | "AUX" | "NUL")
        || (base.len() == 4
            && (base.starts_with("COM") || base.starts_with("LPT"))
            && base.as_bytes()[3].is_ascii_digit()
            && base.as_bytes()[3] != b'0')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "zzt-port-high-scores-{}-{name}.HI",
            std::process::id()
        ))
    }

    // Reference: SRC/GAMEVARS.PAS:143-148 THighScoreEntry is a string[50] plus
    // an integer, so one record is 53 bytes and the list is 1590 bytes.
    #[test]
    fn record_and_file_sizes_match_the_reference_layout() {
        assert_eq!(RECORD_SIZE, 53);
        assert_eq!(FILE_SIZE, 1590);
        let bytes = HighScoreList::default().to_bytes();
        assert_eq!(bytes.len(), FILE_SIZE);
        assert_eq!(bytes[0], 0);
        assert_eq!(&bytes[51..53], &(-1i16).to_le_bytes());
    }

    // Reference: SRC/EDITOR.PAS:952-956 failed loads leave empty names and -1.
    #[test]
    fn defaults_use_empty_names_and_minus_one_scores() {
        let list = HighScoreList::default();
        assert_eq!(list.entries().len(), HIGH_SCORE_COUNT);
        assert!(
            list.entries()
                .iter()
                .all(|entry| entry.name.is_empty() && entry.score == -1)
        );
        assert!(list.display_lines().len() == 2);
    }

    #[test]
    fn byte_round_trip_preserves_cp437_names_and_scores() {
        let mut list = HighScoreList::default();
        list.insert(1234, "JOHN SMITH");
        list.insert(999, "CAFÉ");
        let bytes = list.to_bytes();
        let decoded = HighScoreList::from_bytes(&bytes).expect("full record");
        assert_eq!(decoded, list);
        assert_eq!(decoded.entries()[0].name, "JOHN SMITH");
        assert_eq!(decoded.entries()[0].score, 1234);
        assert_eq!(decoded.entries()[1].name, "CAFÉ");
    }

    #[test]
    fn cp437_encoding_uses_the_canonical_space_byte() {
        assert_eq!(encode_cp437("A B"), vec![b'A', 0x20, b'B']);
        let mut list = HighScoreList::default();
        list.insert(10, "A B");
        let bytes = list.to_bytes();
        assert_eq!(&bytes[1..4], b"A B");
    }

    #[test]
    fn short_or_corrupt_files_fall_back_to_defaults() {
        assert!(HighScoreList::from_bytes(&[0; 52]).is_none());
        let path = temp_path("missing");
        let _ = fs::remove_file(&path);
        assert_eq!(
            HighScoreList::load_or_default(&path),
            HighScoreList::default()
        );

        fs::write(&path, [0; 10]).expect("write short file");
        assert_eq!(
            HighScoreList::load_or_default(&path),
            HighScoreList::default()
        );
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn oversized_files_use_only_the_first_record_set() {
        let path = temp_path("oversized");
        let mut bytes = HighScoreList::default().to_bytes();
        bytes.extend_from_slice(&[0xAA; 200]);
        fs::write(&path, bytes).expect("write oversized file");
        assert_eq!(
            HighScoreList::load(&path).expect("load"),
            HighScoreList::default()
        );
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn non_regular_files_fall_back_to_defaults() {
        let path = temp_path("directory");
        let _ = fs::remove_file(&path);
        let _ = fs::remove_dir(&path);
        fs::create_dir(&path).expect("create directory");
        assert_eq!(
            HighScoreList::load_or_default(&path),
            HighScoreList::default()
        );
        let _ = fs::remove_dir(&path);
    }

    // Reference: SRC/EDITOR.PAS:1046-1053 scans while score < entry.score,
    // then shifts later entries down.
    #[test]
    fn insertion_is_descending_and_equal_scores_go_first() {
        let mut list = HighScoreList::default();
        assert_eq!(list.insert(100, "A"), Some(0));
        assert_eq!(list.insert(300, "B"), Some(0));
        assert_eq!(list.insert(100, "C"), Some(1));
        assert_eq!(list.insert(50, "D"), Some(3));
        assert_eq!(
            list.entries()[..4],
            [
                HighScoreEntry {
                    name: "B".to_string(),
                    score: 300
                },
                HighScoreEntry {
                    name: "C".to_string(),
                    score: 100
                },
                HighScoreEntry {
                    name: "A".to_string(),
                    score: 100
                },
                HighScoreEntry {
                    name: "D".to_string(),
                    score: 50
                },
            ]
        );
    }

    #[test]
    fn non_positive_scores_and_a_full_table_are_rejected() {
        let mut list = HighScoreList::default();
        assert_eq!(list.insert(0, "ZERO"), None);
        assert_eq!(list.insert(-5, "NEG"), None);
        for score in (2..=HIGH_SCORE_COUNT as i16 + 1).rev() {
            assert!(list.insert(score, "FULL").is_some());
        }
        assert!(!list.qualifies(1));
        assert_eq!(list.insert(1, "EXTRA"), None);
    }

    #[test]
    fn display_lines_hide_unnamed_entries_and_align_scores() {
        let mut list = HighScoreList::default();
        list.insert(7, "SEVEN");
        let lines = list.display_lines();
        assert_eq!(lines[0], "Score  Name");
        assert_eq!(lines[1], "-----  ----------------------------------");
        assert_eq!(lines[2], "    7  SEVEN");
        assert_eq!(lines.len(), 3);
    }

    #[test]
    fn save_and_load_round_trip_through_a_file() {
        let path = temp_path("roundtrip");
        let mut list = HighScoreList::default();
        list.insert(42, "PLAYER");
        list.save(&path).expect("save");
        let loaded = HighScoreList::load(&path).expect("load");
        assert_eq!(loaded, list);
        let _ = fs::remove_file(&path);
    }

    // DIV-126: the shared atomic writer replaces the reference's direct
    // `Rewrite`/`Write` (`SRC/EDITOR.PAS:957-968`).
    #[test]
    fn save_writes_the_exact_reference_size() {
        let path = temp_path("exact-size");
        HighScoreList::default().save(&path).expect("save");
        assert_eq!(fs::metadata(&path).unwrap().len() as usize, FILE_SIZE);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn save_refuses_a_non_regular_target() {
        let path = temp_path("save-directory");
        let _ = fs::remove_file(&path);
        fs::create_dir(&path).expect("create directory");
        assert!(HighScoreList::default().save(&path).is_err());
        let _ = fs::remove_dir(&path);
    }

    #[cfg(unix)]
    #[test]
    fn save_refuses_a_symlink_target() {
        use std::os::unix::fs::symlink;

        let directory = temp_path("save-symlink-dir");
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("create directory");
        let target = directory.join("target.HI");
        let link = directory.join("link.HI");
        fs::write(&target, b"keep").expect("write target");
        symlink(&target, &link).expect("create symlink");

        assert!(HighScoreList::default().save(&link).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"keep");
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn insert_caps_names_at_the_field_capacity() {
        let mut list = HighScoreList::default();
        list.insert(1, &"X".repeat(NAME_CAPACITY + 10));
        assert_eq!(list.entries()[0].name.len(), NAME_CAPACITY);
    }

    // Reference: a `string[50]` length byte above 50 makes later reads index
    // past the record with range checking off; the port clamps it safely.
    #[test]
    fn corrupt_name_lengths_are_clamped_to_the_field() {
        let mut bytes = HighScoreList::default().to_bytes();
        bytes[0] = 200;
        for byte in &mut bytes[1..1 + NAME_CAPACITY] {
            *byte = b'X';
        }
        let decoded = HighScoreList::from_bytes(&bytes).expect("full record");
        assert_eq!(decoded.entries()[0].name.len(), NAME_CAPACITY);
        assert_eq!(decoded.entries()[0].name, "X".repeat(NAME_CAPACITY));
    }

    #[test]
    fn preview_lines_include_the_pending_entry() {
        let mut list = HighScoreList::default();
        list.insert(100, "OLD");
        let lines = list.preview_lines(200, "-- You! --");
        assert!(lines[2].contains("-- You! --"));
        assert!(lines[3].contains("OLD"));
        assert_eq!(list.entries()[0].name, "OLD");
    }

    #[test]
    fn high_score_path_sits_beside_the_world_and_sanitizes_the_name() {
        let path = high_score_path(Path::new("worlds/DEMO.ZZT"), "DEMO");
        assert_eq!(path, Path::new("worlds/DEMO.HI"));

        let path = high_score_path(Path::new("worlds/DEMO.ZZT"), "");
        assert_eq!(path, Path::new("worlds/DEMO.HI"));

        let path = high_score_path(Path::new("worlds/DEMO.ZZT"), "../EVIL");
        assert_eq!(path, Path::new("worlds/.._EVIL.HI"));

        let path = high_score_path(Path::new("worlds/DEMO.ZZT"), "V1.2");
        assert_eq!(path, Path::new("worlds/V1.2.HI"));

        let path = high_score_path(Path::new("worlds/DEMO.ZZT"), "ZZT'S WORLD");
        assert_eq!(path, Path::new("worlds/ZZT'S WORLD.HI"));

        let path = high_score_path(Path::new("worlds/DEMO.ZZT"), "CON");
        assert_eq!(path, Path::new("worlds/_CON.HI"));

        let path = high_score_path(Path::new("worlds/DEMO.ZZT"), "COM1");
        assert_eq!(path, Path::new("worlds/_COM1.HI"));

        let path = high_score_path(Path::new("worlds/DEMO.ZZT"), "COM1.txt");
        assert_eq!(path, Path::new("worlds/_COM1.txt.HI"));

        let path = high_score_path(Path::new("worlds/DEMO.ZZT"), "CON.foo");
        assert_eq!(path, Path::new("worlds/_CON.foo.HI"));

        let path = high_score_path(Path::new("worlds/DEMO.ZZT"), "  ");
        assert_eq!(path, Path::new("worlds/ZZT.HI"));
    }

    // Reference: `HighScoresLoad` assigns `World.Info.Name + '.HI'` and reads it
    // from the DOS current directory (`SRC/EDITOR.PAS:943-954`). The port keeps
    // the beside-world copy first and falls back to the working directory
    // (DIV-049, ADR 0060).
    #[test]
    fn high_score_load_paths_prefer_the_world_then_the_working_directory() {
        assert_eq!(
            high_score_load_paths(Path::new("worlds/DEMO.ZZT"), "DEMO", Path::new("run")),
            vec![
                PathBuf::from("worlds/DEMO.HI"),
                PathBuf::from("run/DEMO.HI")
            ]
        );

        // A world that already lives in the working directory is searched once.
        assert_eq!(
            high_score_load_paths(Path::new("DEMO.ZZT"), "DEMO", Path::new(".")),
            vec![PathBuf::from("DEMO.HI")]
        );
    }

    // Reference: `HighScoresLoad` reads `<World.Info.Name>.HI` from the DOS
    // current directory and resets the table when `IOResult` reports a failure
    // (`SRC/EDITOR.PAS:943-954`). The port tries beside the world first, then
    // the working directory, and a present-but-unreadable beside-world file
    // stays authoritative (DIV-049, ADR 0060).
    #[test]
    fn load_high_scores_prefers_the_world_then_falls_back_to_the_working_directory() {
        let root = std::env::temp_dir().join(format!(
            "zzt-port-high-scores-{}-fallback",
            std::process::id()
        ));
        let beside = root.join("worlds");
        let working = root.join("run");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&beside).unwrap();
        fs::create_dir_all(&working).unwrap();
        let world = beside.join("DEMO.ZZT");

        let mut working_list = HighScoreList::default();
        working_list.insert(100, "WORKING");
        working_list.save(&working.join("DEMO.HI")).unwrap();
        assert_eq!(
            load_high_scores(Some(&world), "DEMO", &working).entries()[0].name,
            "WORKING"
        );

        // The beside-world copy wins over the working-directory copy.
        let mut beside_list = HighScoreList::default();
        beside_list.insert(200, "BESIDE");
        beside_list.save(&beside.join("DEMO.HI")).unwrap();
        assert_eq!(
            load_high_scores(Some(&world), "DEMO", &working).entries()[0].name,
            "BESIDE"
        );

        // A present but unreadable beside-world file resets the table instead of
        // falling through to a valid working-directory copy.
        fs::write(beside.join("DEMO.HI"), [0; 10]).unwrap();
        assert_eq!(
            load_high_scores(Some(&world), "DEMO", &working),
            HighScoreList::default()
        );

        let _ = fs::remove_dir_all(&root);
    }
}
