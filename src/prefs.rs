//! Local display preferences for the graphical window frontend (ADR 0069).
//!
//! Stores user display choices (`fullscreen`, `scanlines`) in a small
//! `key=value` file under the platform's standard user config directory,
//! independent of the DOS `zzt.cfg` file (which keeps its exact two-line DOS
//! format).

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::fsutil::write_atomic;

/// Environment variable override for the preferences file path (portable
/// setups and tests).
pub const PREFS_PATH_ENV: &str = "ZZT_PREFS_PATH";

/// CRT horizontal scanline filter intensity for the graphical window frontend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scanlines {
    #[default]
    Off,
    Light,
    Strong,
}

impl Scanlines {
    /// Cycles `Off -> Light -> Strong -> Off`.
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::Light,
            Self::Light => Self::Strong,
            Self::Strong => Self::Off,
        }
    }

    /// Human-readable label shown in the `Game Configuration` screen.
    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Light => "Light",
            Self::Strong => "Strong",
        }
    }

    /// Lowercase token written to the preferences file and accepted by `--scanlines`.
    pub fn as_config_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Light => "light",
            Self::Strong => "strong",
        }
    }

    /// Parses a scanline setting case-insensitively.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" | "none" | "0" | "false" => Some(Self::Off),
            "light" | "subtle" | "1" => Some(Self::Light),
            "strong" | "heavy" | "2" => Some(Self::Strong),
            _ => None,
        }
    }
}

/// Aspect ratio mode for the graphical window frontend (ADR 0069).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AspectMode {
    /// Classic 4:3 CRT monitor proportions (stretches 640x350 vertically to 4:3).
    #[default]
    Crt4x3,
    /// Native 640x350 square-pixel proportions (exact 2x at 1280x700, 3x at
    /// 1920x1050, 4x at 2560x1400, 6x at 3840x2100).
    Native,
}

impl AspectMode {
    /// Toggles `Crt4x3 <-> Native`.
    pub fn toggle(self) -> Self {
        match self {
            Self::Crt4x3 => Self::Native,
            Self::Native => Self::Crt4x3,
        }
    }

    /// Human-readable label shown on the `Game Configuration` screen.
    pub fn label(self) -> &'static str {
        match self {
            Self::Crt4x3 => "4:3 CRT",
            Self::Native => "Native (640x350)",
        }
    }

    /// Lowercase token written to `prefs.ini` and accepted by `--aspect`.
    pub fn as_config_str(self) -> &'static str {
        match self {
            Self::Crt4x3 => "crt",
            Self::Native => "native",
        }
    }

    /// Parses an aspect ratio mode case-insensitively.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "crt" | "4:3" | "4x3" => Some(Self::Crt4x3),
            "native" | "1:1" | "square" | "640x350" => Some(Self::Native),
            _ => None,
        }
    }
}

/// Persisted graphical display preferences.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DisplayPrefs {
    pub fullscreen: bool,
    pub scanlines: Scanlines,
    pub aspect: AspectMode,
}

/// Resolves the default user preferences file path for the current platform.
pub fn prefs_path() -> Option<PathBuf> {
    if let Some(override_path) = env::var_os(PREFS_PATH_ENV)
        && !override_path.is_empty()
    {
        return Some(PathBuf::from(override_path));
    }

    #[cfg(windows)]
    {
        if let Some(appdata) = env::var_os("APPDATA")
            && !appdata.is_empty()
        {
            return Some(PathBuf::from(appdata).join("zzt-port").join("prefs.ini"));
        }
        if let Some(profile) = env::var_os("USERPROFILE")
            && !profile.is_empty()
        {
            return Some(PathBuf::from(profile).join(".zzt-port").join("prefs.ini"));
        }
        None
    }

    #[cfg(target_os = "macos")]
    {
        let home = env::var_os("HOME").filter(|value| !value.is_empty())?;
        Some(
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("zzt-port")
                .join("prefs.ini"),
        )
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = env::var_os("XDG_CONFIG_HOME")
            && !xdg.is_empty()
        {
            return Some(PathBuf::from(xdg).join("zzt-port").join("prefs.ini"));
        }
        let home = env::var_os("HOME").filter(|value| !value.is_empty())?;
        Some(
            PathBuf::from(home)
                .join(".config")
                .join("zzt-port")
                .join("prefs.ini"),
        )
    }

    #[cfg(not(any(windows, unix)))]
    {
        None
    }
}

/// Loads preferences from the default platform path, falling back to defaults
/// if absent or unreadable.
pub fn load() -> DisplayPrefs {
    let Some(path) = prefs_path() else {
        return DisplayPrefs::default();
    };
    load_from(&path)
}

/// Loads preferences from `path`, ignoring missing/unreadable files or
/// unrecognized entries.
pub fn load_from(path: &Path) -> DisplayPrefs {
    let Ok(bytes) = fs::read(path) else {
        return DisplayPrefs::default();
    };
    let text = String::from_utf8_lossy(&bytes);
    parse_prefs(&text)
}

/// Parses a `key=value` preferences document.
pub fn parse_prefs(text: &str) -> DisplayPrefs {
    let mut prefs = DisplayPrefs::default();
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        let value = value.trim();
        match key.as_str() {
            "fullscreen" => {
                if let Some(flag) = parse_bool(value) {
                    prefs.fullscreen = flag;
                }
            }
            "scanlines" => {
                if let Some(mode) = Scanlines::parse(value) {
                    prefs.scanlines = mode;
                }
            }
            "aspect" => {
                if let Some(mode) = AspectMode::parse(value) {
                    prefs.aspect = mode;
                }
            }
            _ => {}
        }
    }
    prefs
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// Formats `prefs` into the canonical on-disk text representation.
pub fn format_prefs(prefs: DisplayPrefs) -> String {
    format!(
        "# zzt-port display preferences\nfullscreen={}\nscanlines={}\naspect={}\n",
        prefs.fullscreen,
        prefs.scanlines.as_config_str(),
        prefs.aspect.as_config_str(),
    )
}

/// Saves `prefs` to the default platform path. Best-effort callers may ignore
/// I/O errors so read-only environments never interrupt gameplay.
pub fn save(prefs: DisplayPrefs) -> io::Result<()> {
    let Some(path) = prefs_path() else {
        return Ok(());
    };
    save_to(&path, prefs)
}

/// Atomically writes `prefs` to `path`, creating parent directories as needed.
pub fn save_to(path: &Path, prefs: DisplayPrefs) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    write_atomic(path, format_prefs(prefs).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("zzt-port-prefs-{}-{name}", std::process::id()))
    }

    #[test]
    fn scanlines_cycles_through_off_light_strong() {
        assert_eq!(Scanlines::Off.next(), Scanlines::Light);
        assert_eq!(Scanlines::Light.next(), Scanlines::Strong);
        assert_eq!(Scanlines::Strong.next(), Scanlines::Off);
    }

    #[test]
    fn scanlines_parses_case_insensitively() {
        assert_eq!(Scanlines::parse("off"), Some(Scanlines::Off));
        assert_eq!(Scanlines::parse("LIGHT"), Some(Scanlines::Light));
        assert_eq!(Scanlines::parse(" Strong "), Some(Scanlines::Strong));
        assert_eq!(Scanlines::parse("bogus"), None);
    }

    #[test]
    fn parse_prefs_handles_comments_whitespace_bom_and_invalid_values() {
        let text = "\u{feff}# comment\r\n; another\r\n  fullscreen = true \r\nscanlines = Strong\r\naspect = native\r\nunknown = 123\r\nmalformed_line\r\n";
        let prefs = parse_prefs(text);
        assert!(prefs.fullscreen);
        assert_eq!(prefs.scanlines, Scanlines::Strong);
        assert_eq!(prefs.aspect, AspectMode::Native);

        let fallback = parse_prefs("fullscreen=maybe\nscanlines=extreme\naspect=wide\n");
        assert_eq!(fallback, DisplayPrefs::default());
    }

    #[test]
    fn aspect_mode_toggles_and_parses() {
        assert_eq!(AspectMode::Crt4x3.toggle(), AspectMode::Native);
        assert_eq!(AspectMode::Native.toggle(), AspectMode::Crt4x3);
        assert_eq!(AspectMode::parse("crt"), Some(AspectMode::Crt4x3));
        assert_eq!(AspectMode::parse("4:3"), Some(AspectMode::Crt4x3));
        assert_eq!(AspectMode::parse("native"), Some(AspectMode::Native));
        assert_eq!(AspectMode::parse("640x350"), Some(AspectMode::Native));
        assert_eq!(AspectMode::parse("bogus"), None);
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = temp_path("roundtrip");
        let _ = fs::remove_dir_all(&dir);
        let file = dir.join("nested").join("prefs.ini");
        let saved = DisplayPrefs {
            fullscreen: true,
            scanlines: Scanlines::Light,
            aspect: AspectMode::Native,
        };
        save_to(&file, saved).expect("save prefs");
        assert_eq!(load_from(&file), saved);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_file_returns_defaults() {
        let missing = temp_path("does-not-exist.ini");
        let _ = fs::remove_file(&missing);
        assert_eq!(load_from(&missing), DisplayPrefs::default());
    }
}
