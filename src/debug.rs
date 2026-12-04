//! Shared parsing for the reference `GameDebugPrompt` (`SRC/GAME.PAS:1354-1409`).
//!
//! The editor and the play loop both bind `?` to the same command prompt
//! (`SRC/EDITOR.PAS:798-801`, `SRC/ELEMENTS.PAS:1453-1456`), so the input rules
//! live here and each frontend applies the command to its own state.

/// The parsed form of a debug-prompt entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DebugInput {
    /// The upper-cased command word with a leading `+`/`-` removed.
    pub word: String,
    /// `Some(true)` for `+flag`, `Some(false)` for `-flag`.
    pub flag_change: Option<bool>,
    /// The reference `toggle` value: true unless the input starts with `-`.
    pub toggle: bool,
}

impl DebugInput {
    /// Upper-cases the input, strips a leading `+`/`-` flag marker, and records
    /// the reference `toggle` (`SRC/GAME.PAS:1367-1376`).
    ///
    /// `PromptString` restores the old buffer on Esc and backspace deletes the
    /// last character (`SRC/GAME.PAS:600-608`), so a typed `+` that is erased
    /// leaves an empty length while the stale `input[1]` byte keeps the `+`
    /// (`:1360`, `1369-1377`). The callers pass that stale byte as a one-byte
    /// input, so an empty string with no typing does not change a flag.
    pub fn parse(input: &str) -> Self {
        let mut word = input.to_ascii_uppercase();
        let mut toggle = true;
        let mut flag_change = None;
        if let Some(rest) = word.strip_prefix('+') {
            word = rest.to_string();
            flag_change = Some(true);
        } else if let Some(rest) = word.strip_prefix('-') {
            word = rest.to_string();
            flag_change = Some(false);
            toggle = false;
        }
        Self {
            word,
            flag_change,
            toggle,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: SRC/GAME.PAS:1367-1376 upper-cases input and treats a leading
    // `-` as a flag clear and `DARK` toggle.
    #[test]
    fn parse_upper_cases_and_records_flag_prefixes() {
        assert_eq!(
            DebugInput::parse("+debug"),
            DebugInput {
                word: "DEBUG".to_string(),
                flag_change: Some(true),
                toggle: true,
            }
        );
        assert_eq!(
            DebugInput::parse("-dark"),
            DebugInput {
                word: "DARK".to_string(),
                flag_change: Some(false),
                toggle: false,
            }
        );
        assert_eq!(
            DebugInput::parse("health"),
            DebugInput {
                word: "HEALTH".to_string(),
                flag_change: None,
                toggle: true,
            }
        );
    }

    // Reference: an empty accepted debug buffer keeps the stale `+` in
    // `input[1]` after a typed `+` is erased or cancelled, so it still runs
    // `WorldSetFlag('')` (`SRC/GAME.PAS:1360`, `1369-1377`, `600-608`).
    #[test]
    fn parse_handles_empty_and_prefix_only_input() {
        assert_eq!(
            DebugInput::parse(""),
            DebugInput {
                word: String::new(),
                flag_change: None,
                toggle: true,
            }
        );
        assert_eq!(
            DebugInput::parse("+"),
            DebugInput {
                word: String::new(),
                flag_change: Some(true),
                toggle: true,
            }
        );
        assert_eq!(
            DebugInput::parse("-"),
            DebugInput {
                word: String::new(),
                flag_change: Some(false),
                toggle: false,
            }
        );
    }
}
