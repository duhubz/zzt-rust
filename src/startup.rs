//! Startup configuration and default-world resolution.
//!
//! Reference: `GameConfigure` reads `zzt.cfg` before the title loop
//! (`SRC/ZZT.PAS:55-127`), `StartupWorldFileName` defaults to `TOWN`
//! (`SRC/ZZT.PAS:150`), and `WorldLoad` appends `.ZZT` (`SRC/GAME.PAS:711`,
//! `1493`). A leading `*` on the configured world name disables the editor
//! (`SRC/ZZT.PAS:73-76`). The port resolves the name case-insensitively beside
//! the working directory (or beside a path-bearing configured name), since DOS
//! filenames are case-insensitive while modern filesystems are not.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The reference startup world (`SRC/ZZT.PAS:150`).
pub const DEFAULT_WORLD: &str = "TOWN";
/// The reference configuration filename (`SRC/ZZT.PAS:67`).
pub const CONFIG_FILE: &str = "zzt.cfg";

/// Values read from `zzt.cfg`, with reference defaults when it is absent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupConfig {
    /// The configured startup world stem. Defaults to `TOWN`.
    pub world: String,
    /// The registration name from the second line, if any. The reference uses
    /// it only for the version banner (`SRC/ZZT.PAS:95-98`).
    pub registration: Option<String>,
    /// False when the configured world name starts with `*`
    /// (`SRC/ZZT.PAS:73-76`).
    pub editor_enabled: bool,
}

impl Default for StartupConfig {
    fn default() -> Self {
        Self {
            world: DEFAULT_WORLD.to_string(),
            registration: None,
            editor_enabled: true,
        }
    }
}

/// Errors resolving the configured startup world.
#[derive(Debug, thiserror::Error)]
pub enum StartupError {
    #[error("could not read the working directory {dir}: {source}")]
    ReadDir {
        dir: String,
        #[source]
        source: io::Error,
    },
    #[error(
        "startup world {name}.ZZT was not found in {dir}; pass a world path or create the file"
    )]
    WorldNotFound { name: String, dir: String },
}

/// Reads `zzt.cfg` from `dir`, ignoring an absent or unreadable file like the
/// reference `IOResult` check (`SRC/ZZT.PAS:69-72`).
///
/// The first line is the startup world (a leading `*` disables the editor) and
/// the second is the registration name. CRLF, LF, and CR line endings are
/// accepted; surrounding ASCII whitespace is trimmed for robustness (the
/// reference keeps trailing bytes verbatim).
pub fn load(dir: &Path) -> StartupConfig {
    let Some(path) = find_config(dir) else {
        return StartupConfig::default();
    };
    let Ok(bytes) = fs::read(path) else {
        return StartupConfig::default();
    };

    let text = String::from_utf8_lossy(&bytes)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    // A UTF-8 BOM is not part of the DOS config; strip it before parsing.
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut lines = text.split('\n');

    let mut world = trim_ascii(lines.next().unwrap_or_default()).to_string();
    let registration = lines
        .next()
        .map(trim_ascii)
        .filter(|line| !line.is_empty())
        .map(str::to_string);

    let mut editor_enabled = true;
    if let Some(stripped) = world.strip_prefix('*') {
        editor_enabled = false;
        world = trim_ascii(stripped).to_string();
    }

    if world.is_empty() {
        world = DEFAULT_WORLD.to_string();
    }

    StartupConfig {
        world,
        registration,
        editor_enabled,
    }
}

/// Resolves the configured world to an existing `.ZZT` path.
///
/// The reference appends `.ZZT` to the configured name and loads it relative to
/// the working directory (`WorldLoad`, `SRC/GAME.PAS:711`), so a path-bearing
/// value resolves beside that path. The append is unconditional: a `zzt.cfg`
/// containing `TOWN.ZZT` resolves `TOWN.ZZT.ZZT`, not `TOWN.ZZT` (DIV-059). The
/// stem and extension are matched case-insensitively, since DOS filenames were
/// case-insensitive and modern filesystems are not.
pub fn resolve_world(dir: &Path, config: &StartupConfig) -> Result<PathBuf, StartupError> {
    resolve_named_world(dir, &config.world)
}

/// Resolves `<stem>.ZZT` case-insensitively without stripping another
/// extension. `resolve_world` appends `.ZZT` to the configured name; the CLI
/// path uses it after `ParseArguments`' single three-character strip
/// (`SRC/ZZT.PAS:47-50`, `SRC/GAME.PAS:711`), so `DEMO.ZZT.ZZT` resolves
/// `DEMO.ZZT.ZZT` rather than `DEMO.ZZT`.
pub fn resolve_named_world(dir: &Path, stem: &str) -> Result<PathBuf, StartupError> {
    let configured = Path::new(stem);
    let file_name = configured
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(stem);
    let search_dir = match configured.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            if parent.is_absolute() {
                parent.to_path_buf()
            } else {
                dir.join(parent)
            }
        }
        _ => dir.to_path_buf(),
    };

    let entries = fs::read_dir(&search_dir).map_err(|source| StartupError::ReadDir {
        dir: display_path(&search_dir),
        source,
    })?;

    let target = format!("{file_name}.ZZT");
    let mut matches: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.eq_ignore_ascii_case(&target))
        })
        .collect();
    matches.sort();

    matches
        .into_iter()
        .next()
        .ok_or_else(|| StartupError::WorldNotFound {
            name: display_text(file_name),
            dir: display_path(&search_dir),
        })
}

/// Finds `zzt.cfg` case-insensitively, since DOS filenames were
/// case-insensitive (`SRC/ZZT.PAS:67`).
fn find_config(dir: &Path) -> Option<PathBuf> {
    let mut matches: Vec<PathBuf> = fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.eq_ignore_ascii_case(CONFIG_FILE))
        })
        .collect();
    matches.sort();
    matches.into_iter().next()
}

/// Trims the ASCII whitespace a DOS config file may carry around a line.
fn trim_ascii(value: &str) -> &str {
    value.trim_matches(|character: char| character.is_ascii_whitespace())
}

/// Sanitizes a path for an error message before it reaches the terminal.
fn display_path(path: &Path) -> String {
    display_text(&path.to_string_lossy())
}

/// Replaces control characters before a config-derived name reaches the
/// terminal, so a crafted `zzt.cfg` cannot inject escape sequences.
fn display_text(value: &str) -> String {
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

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "zzt-port-startup-unit-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    // Reference: `StartupWorldFileName := 'TOWN'` and `EditorEnabled := true`
    // with no `zzt.cfg` (`SRC/ZZT.PAS:62`, `150`).
    #[test]
    fn missing_config_uses_reference_defaults() {
        let dir = temp_dir("missing");
        let config = load(&dir);
        assert_eq!(config.world, "TOWN");
        assert_eq!(config.registration, None);
        assert!(config.editor_enabled);
    }

    // Reference: `Readln(cfgFile, ConfigWorldFile)` and
    // `Readln(cfgFile, ConfigRegistration)` (`SRC/ZZT.PAS:70-71`).
    #[test]
    fn config_reads_world_and_registration() {
        let dir = temp_dir("fields");
        fs::write(dir.join("zzt.cfg"), "CAVES\r\nAda Lovelace\r\n").expect("write config");
        let config = load(&dir);
        assert_eq!(config.world, "CAVES");
        assert_eq!(config.registration.as_deref(), Some("Ada Lovelace"));
        assert!(config.editor_enabled);
    }

    // Reference: DOS resolves `zzt.cfg` case-insensitively
    // (`SRC/ZZT.PAS:67`).
    #[test]
    fn config_filename_is_case_insensitive() {
        let dir = temp_dir("case");
        fs::write(dir.join("ZZT.CFG"), "DEMO\n").expect("write config");
        assert_eq!(load(&dir).world, "DEMO");
    }

    #[test]
    fn a_utf8_bom_is_stripped() {
        let dir = temp_dir("bom");
        fs::write(dir.join("zzt.cfg"), "\u{feff}CAVES\n").expect("write config");
        assert_eq!(load(&dir).world, "CAVES");
    }

    // Reference: a leading `*` disables the editor and is stripped
    // (`SRC/ZZT.PAS:73-76`).
    #[test]
    fn leading_star_disables_the_editor() {
        let dir = temp_dir("star");
        fs::write(dir.join("zzt.cfg"), "*TOWN\n").expect("write config");
        let config = load(&dir);
        assert_eq!(config.world, "TOWN");
        assert!(!config.editor_enabled);
    }

    #[test]
    fn empty_world_line_falls_back_to_town() {
        let dir = temp_dir("empty");
        fs::write(dir.join("zzt.cfg"), "\r\nRegistered User\r\n").expect("write config");
        let config = load(&dir);
        assert_eq!(config.world, "TOWN");
        assert_eq!(config.registration.as_deref(), Some("Registered User"));
    }

    #[test]
    fn cr_only_line_endings_are_accepted() {
        let dir = temp_dir("cr");
        fs::write(dir.join("zzt.cfg"), "CITY\rSomeone\r").expect("write config");
        let config = load(&dir);
        assert_eq!(config.world, "CITY");
        assert_eq!(config.registration.as_deref(), Some("Someone"));
    }

    #[test]
    fn resolve_matches_the_world_case_insensitively() {
        let dir = temp_dir("resolve");
        fs::write(dir.join("town.zzt"), b"").expect("write world");
        fs::write(dir.join("OTHER.ZZT"), b"").expect("write other world");
        let config = StartupConfig::default();
        assert_eq!(
            resolve_world(&dir, &config).expect("resolve"),
            dir.join("town.zzt")
        );
    }

    // Reference: `WorldLoad` appends `.ZZT` unconditionally
    // (`SRC/GAME.PAS:711`), so a configured `DEMO.ZZT` resolves
    // `DEMO.ZZT.ZZT` (DIV-059).
    #[test]
    fn resolve_appends_zzt_even_when_the_configured_name_has_it() {
        let dir = temp_dir("extension");
        fs::write(dir.join("DEMO.ZZT"), b"").expect("write DEMO.ZZT");
        fs::write(dir.join("DEMO.ZZT.ZZT"), b"").expect("write DEMO.ZZT.ZZT");
        let config = StartupConfig {
            world: "DEMO.ZZT".to_string(),
            ..StartupConfig::default()
        };
        assert_eq!(
            resolve_world(&dir, &config).expect("resolve"),
            dir.join("DEMO.ZZT.ZZT")
        );

        // The un-appended `DEMO.ZZT` alone is not a startup match.
        let only = temp_dir("extension-only");
        fs::write(only.join("DEMO.ZZT"), b"").expect("write DEMO.ZZT");
        assert!(resolve_world(&only, &config).is_err());
    }

    // Reference: `WorldLoad` concatenates the configured name and `.ZZT`
    // (`SRC/GAME.PAS:711`), so a configured subdirectory resolves inside it.
    #[test]
    fn resolve_honors_a_path_bearing_configured_world() {
        let dir = temp_dir("path");
        fs::create_dir_all(dir.join("WORLDS")).expect("create subdir");
        fs::write(dir.join("WORLDS/TOWN.ZZT"), b"").expect("write world");
        let config = StartupConfig {
            world: "WORLDS/TOWN".to_string(),
            ..StartupConfig::default()
        };
        assert_eq!(
            resolve_world(&dir, &config).expect("resolve"),
            dir.join("WORLDS/TOWN.ZZT")
        );
    }

    #[test]
    fn resolve_preserves_the_parent_and_appends_zzt() {
        let dir = temp_dir("path-extension");
        fs::create_dir_all(dir.join("WORLDS")).expect("create subdir");
        fs::write(dir.join("WORLDS/TOWN.ZZT.ZZT"), b"").expect("write world");
        let config = StartupConfig {
            world: "WORLDS/TOWN.ZZT".to_string(),
            ..StartupConfig::default()
        };
        assert_eq!(
            resolve_world(&dir, &config).expect("resolve"),
            dir.join("WORLDS/TOWN.ZZT.ZZT")
        );
    }

    #[test]
    fn resolve_reports_a_missing_world() {
        let dir = temp_dir("not-found");
        let config = StartupConfig::default();
        let error = resolve_world(&dir, &config).expect_err("world should be missing");
        assert!(matches!(
            error,
            StartupError::WorldNotFound { ref name, .. } if name == "TOWN"
        ));
    }

    #[test]
    fn missing_world_error_sanitizes_control_characters() {
        let dir = temp_dir("control");
        let config = StartupConfig {
            world: "TOWN\u{1b}[2J".to_string(),
            ..StartupConfig::default()
        };
        let error = resolve_world(&dir, &config).expect_err("world should be missing");
        let message = error.to_string();
        assert!(!message.contains('\u{1b}'));
        assert!(message.contains("TOWN?[2J"));
    }

    #[test]
    fn path_bearing_world_errors_sanitize_the_directory() {
        let dir = temp_dir("control-dir");
        let config = StartupConfig {
            world: "BAD\u{1b}[2J/TOWN".to_string(),
            ..StartupConfig::default()
        };
        let error = resolve_world(&dir, &config).expect_err("parent directory is absent");
        let message = error.to_string();
        assert!(!message.contains('\u{1b}'));
        assert!(message.contains("BAD?[2J"));
    }

    #[cfg(unix)]
    #[test]
    fn world_not_found_sanitizes_the_directory() {
        let dir = temp_dir("control-world-dir");
        fs::create_dir_all(dir.join("BAD\u{1b}[2J")).expect("create control directory");
        let config = StartupConfig {
            world: "BAD\u{1b}[2J/TOWN".to_string(),
            ..StartupConfig::default()
        };
        let error = resolve_world(&dir, &config).expect_err("world should be missing");
        let message = error.to_string();
        assert!(!message.contains('\u{1b}'));
        assert!(message.contains("BAD?[2J"));
    }
}
