//! Engine-owned OOP text-window state (`OOP.PAS:815-852`, `TXTWIND.PAS`).
//!
//! The interpreter never touches the terminal; it appends text lines through
//! [`crate::oop::OopHost::show_text`] and the engine stores the reference
//! `TTextWindowState` fields that matter to the port. Selection, paging, and
//! link parsing live here so both the TUI and unit tests can use them.

use crate::oop::StatId;

/// `MAX_TEXT_WINDOW_LINES` (`SRC/TXTWIND.PAS:32`).
pub const MAX_TEXT_WINDOW_LINES: usize = 1024;
/// `TTextWindowLine = string[50]` (`SRC/TXTWIND.PAS:35`).
pub const TEXT_WINDOW_LINE_CHARS: usize = 50;

/// A display-ready line: formatted text plus the reference attribute byte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormattedTextLine {
    pub text: String,
    pub attribute: u8,
}

/// A selected `!` link, matching `TextWindowSelect` with
/// `hyperlinkAsSelect = true` (`SRC/TXTWIND.PAS:293-334`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextWindowLink {
    /// `!-file`; `allow_dat` is false when the reference `*` prefix is present.
    File { name: String, allow_dat: bool },
    /// `!label` or `!object:label` sent through `OopSend`.
    Send(String),
}

/// The reference text-window state needed by the port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextWindow {
    pub title: String,
    pub lines: Vec<String>,
    pub source_stat: StatId,
    /// `LinePos` is 1-based in the reference; the port stores it 0-based.
    pub selected: usize,
    pub hyperlink: Option<String>,
    pub loaded_filename: Option<String>,
    pub viewing_file: bool,
    /// `TextWindowSelect` draws the link hint only after the selection moves
    /// onto a `!` line (`SRC/TXTWIND.PAS:350-358`).
    pub hint_shown: bool,
}

impl TextWindow {
    pub fn new(title: impl Into<String>, lines: &[String], source_stat: StatId) -> Self {
        let lines = lines
            .iter()
            .take(MAX_TEXT_WINDOW_LINES)
            .map(|line| truncate_text_line(line))
            .collect();
        Self {
            title: truncate_text_line(&title.into()),
            lines,
            source_stat,
            selected: 0,
            hyperlink: None,
            loaded_filename: None,
            viewing_file: false,
            hint_shown: false,
        }
    }

    pub fn selected_line(&self) -> Option<&str> {
        self.lines.get(self.selected).map(String::as_str)
    }

    pub fn move_selection(&mut self, delta: isize) {
        let previous = self.selected;
        let max = self.lines.len().saturating_sub(1);
        self.selected = (self.selected as isize + delta).clamp(0, max as isize) as usize;
        if self.selected != previous {
            self.hint_shown = self
                .selected_line()
                .is_some_and(|line| line.starts_with('!'));
        }
    }

    /// `TextWindowSelect` pages by `TextWindowHeight - 4` (`TXTWIND.PAS:336-339`).
    pub fn page(&mut self, delta: isize, page_lines: usize) {
        self.move_selection(delta * page_lines.max(1) as isize);
    }

    /// The reference title hint while a `!` line is selected.
    pub fn hint(&self) -> Option<&'static str> {
        if !self.hint_shown {
            return None;
        }
        self.selected_line()
            .filter(|line| line.starts_with('!'))
            .map(|_| "\u{00AB}Press ENTER to select this\u{00BB}")
    }

    /// Parses the selected `!` link, or returns `None` for a plain line.
    pub fn link(&self) -> Option<TextWindowLink> {
        let line = self.selected_line()?;
        let pointer = line.strip_prefix('!')?;
        let pointer = pointer.split(';').next().unwrap_or("");
        if let Some(file) = pointer.strip_prefix('-') {
            let (name, allow_dat) = match file.strip_prefix('*') {
                Some(name) => (name, false),
                None => (file, true),
            };
            Some(TextWindowLink::File {
                name: name.to_string(),
                allow_dat,
            })
        } else {
            Some(TextWindowLink::Send(pointer.to_string()))
        }
    }

    /// Replaces the window contents after `!-file` loads a resource. The
    /// reference `TextWindowOpenFile` calls `TextWindowInitState`, which resets
    /// `LinePos` to the first line (`SRC/TXTWIND.PAS:542`, `93-100`).
    pub fn set_file_lines(&mut self, lines: Vec<String>, loaded_filename: String) {
        self.lines = lines
            .into_iter()
            .take(MAX_TEXT_WINDOW_LINES)
            .map(|line| truncate_text_line(&line))
            .collect();
        self.selected = 0;
        self.loaded_filename = Some(loaded_filename);
        self.viewing_file = true;
        self.hyperlink = None;
        self.hint_shown = false;
    }
}

/// `TextWindowSelect`'s `:label` search (`SRC/TXTWIND.PAS:317-331`): find the
/// first line whose prefix matches `label` case-insensitively. The reference
/// prepends `:` to the pointer and compares the characters with `UpCase`.
pub(crate) fn find_label_line(lines: &[String], label: &str) -> Option<usize> {
    let needle = format!(":{label}");
    lines.iter().position(|line| {
        line.len() >= needle.len()
            && line.is_char_boundary(needle.len())
            && line[..needle.len()].eq_ignore_ascii_case(&needle)
    })
}

/// Truncates a text line to `TTextWindowLine`'s 50-character limit.
pub fn truncate_text_line(line: &str) -> String {
    line.chars().take(TEXT_WINDOW_LINE_CHARS).collect()
}

/// Applies `TextWindowDrawLine`'s formatting (`SRC/TXTWIND.PAS:147-210`):
/// `$` headings are centered, `!` lines draw a `#16` marker and their
/// post-`;` text, `:` lines draw their post-`;` text, and other lines are
/// indented. `inner_width` is the text-window's inner column count.
pub fn format_text_line(line: &str, inner_width: usize) -> FormattedTextLine {
    let line = truncate_text_line(line);
    if let Some(rest) = line.strip_prefix('$') {
        let padding = inner_width.saturating_sub(rest.chars().count()) / 2;
        return FormattedTextLine {
            text: format!("{}{}", " ".repeat(padding), rest),
            attribute: 0x1F,
        };
    }
    if let Some(rest) = line.strip_prefix('!') {
        let text = rest.split_once(';').map(|(_, text)| text).unwrap_or(rest);
        // Reference `TextWindowDrawLine` writes the marker at `textX + 2` and
        // the text at `textX + 5` (`TXTWIND.PAS:161-187`); the window content
        // starts at `X + 4`, i.e. three columns inside the inner area.
        return FormattedTextLine {
            text: format!("     \u{25BA}  {text}"),
            attribute: 0x1F,
        };
    }
    if let Some(rest) = line.strip_prefix(':') {
        let text = rest.split_once(';').map(|(_, text)| text).unwrap_or(rest);
        return FormattedTextLine {
            text: format!("   {text}"),
            attribute: 0x1F,
        };
    }
    FormattedTextLine {
        text: format!("   {line}"),
        attribute: 0x1E,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: `TTextWindowLine = string[50]` (`TXTWIND.PAS:35`).
    #[test]
    fn truncates_lines_to_fifty_characters() {
        let line = "A".repeat(80);
        assert_eq!(truncate_text_line(&line).chars().count(), 50);
    }

    // Reference: `MAX_TEXT_WINDOW_LINES = 1024` (`TXTWIND.PAS:32`).
    #[test]
    fn caps_the_window_at_1024_lines() {
        let lines = vec!["line".to_string(); 1100];
        let window = TextWindow::new("Title", &lines, 1);
        assert_eq!(window.lines.len(), MAX_TEXT_WINDOW_LINES);
    }

    // Reference: `TextWindowDrawLine` centers `$` headings (`TXTWIND.PAS:161-187`).
    #[test]
    fn centers_dollar_headings() {
        let formatted = format_text_line("$Hello", 21);
        assert_eq!(formatted.attribute, 0x1F);
        assert_eq!(formatted.text, "        Hello");
    }

    // Reference: `!` draws the `#16` marker then the post-`;` text
    // (`TXTWIND.PAS:161-187`).
    #[test]
    fn formats_bang_links() {
        let formatted = format_text_line("!DOOR;Open the door", 40);
        assert_eq!(formatted.attribute, 0x1F);
        assert_eq!(formatted.text, "     \u{25BA}  Open the door");
    }

    // Reference: `:` draws the post-`;` text in `$1F` (`TXTWIND.PAS:161-187`).
    #[test]
    fn formats_colon_lines() {
        let formatted = format_text_line(":LABEL;Label text", 40);
        assert_eq!(formatted.attribute, 0x1F);
        assert_eq!(formatted.text, "   Label text");
    }

    // Reference: other lines are indented and drawn in `$1E`
    // (`TXTWIND.PAS:161-187`).
    #[test]
    fn formats_plain_lines() {
        let formatted = format_text_line("Plain text", 40);
        assert_eq!(formatted.attribute, 0x1E);
        assert_eq!(formatted.text, "   Plain text");
    }

    // Reference: the hint is drawn only after the selection moves onto a `!`
    // line (`TXTWIND.PAS:350-358`); the initial `TextWindowDraw` keeps the title.
    #[test]
    fn link_hint_waits_for_a_selection_move() {
        let mut window =
            TextWindow::new("Title", &["plain".to_string(), "!DOOR;open".to_string()], 1);
        assert_eq!(window.hint(), None);
        window.move_selection(0);
        assert_eq!(window.hint(), None);
        window.move_selection(1);
        assert_eq!(
            window.hint(),
            Some("\u{00AB}Press ENTER to select this\u{00BB}")
        );
        window.move_selection(-1);
        assert_eq!(window.hint(), None);
    }

    // Reference: `TextWindowSelect` clamps `LinePos` and shows the hint while a
    // `!` line is selected (`TXTWIND.PAS:273-368`).
    #[test]
    fn selection_clamps_and_hints_links() {
        let mut window = TextWindow::new("T", &["plain".to_string(), "!DOOR;open".to_string()], 1);
        assert_eq!(window.hint(), None);
        window.move_selection(1);
        assert_eq!(
            window.hint(),
            Some("\u{00AB}Press ENTER to select this\u{00BB}")
        );
        window.move_selection(1);
        assert_eq!(window.selected, 1);
        window.move_selection(-9);
        assert_eq!(window.selected, 0);
        window.page(1, 14);
        assert_eq!(window.selected, 1);
    }

    // Reference: `TextWindowSelect` parses `!-file`, `!-*file`, `!label`, and
    // `!object:label` pointers (`TXTWIND.PAS:293-334`, `OOP.PAS:487-515`).
    #[test]
    fn parses_link_pointers() {
        let mut window = TextWindow::new(
            "T",
            &[
                "!-HELP;file".to_string(),
                "!-*HELP;plain file".to_string(),
                "!DOOR;label".to_string(),
                "!ROOM:OPEN;object label".to_string(),
            ],
            1,
        );
        assert_eq!(
            window.link(),
            Some(TextWindowLink::File {
                name: "HELP".to_string(),
                allow_dat: true
            })
        );
        window.move_selection(1);
        assert_eq!(
            window.link(),
            Some(TextWindowLink::File {
                name: "HELP".to_string(),
                allow_dat: false
            })
        );
        window.move_selection(1);
        assert_eq!(
            window.link(),
            Some(TextWindowLink::Send("DOOR".to_string()))
        );
        window.move_selection(1);
        assert_eq!(
            window.link(),
            Some(TextWindowLink::Send("ROOM:OPEN".to_string()))
        );
    }

    // Reference: `TextWindowSelect` prepends `:` to a non-file pointer and finds
    // the first case-insensitive prefix match (`TXTWIND.PAS:317-331`).
    #[test]
    fn finds_labels_case_insensitively_by_prefix() {
        let lines = vec![
            "Plain".to_string(),
            ":topic;Topic text".to_string(),
            ":TOPIC2;Second".to_string(),
        ];
        assert_eq!(find_label_line(&lines, "topic"), Some(1));
        assert_eq!(find_label_line(&lines, "Topic2"), Some(2));
        assert_eq!(find_label_line(&lines, "missing"), None);
        // A prefix that is longer than the line cannot match.
        assert_eq!(find_label_line(&["plain".to_string()], "label"), None);
        // An empty pointer searches for `:`, matching the reference's `':' +
        // pointerStr` (`TXTWIND.PAS:317`).
        assert_eq!(find_label_line(&lines, ""), Some(1));
    }

    // Reference: `TextWindowOpenFile` resets `LinePos` to the first line
    // (`TXTWIND.PAS:542`, `93-100`).
    #[test]
    fn file_load_resets_selection_and_marks_viewing() {
        let mut window = TextWindow::new("T", &["!-FILE;open".to_string()], 1);
        window.set_file_lines(
            vec!["one".to_string(), "two".to_string()],
            "FILE.HLP".to_string(),
        );
        assert_eq!(window.selected, 0);
        assert_eq!(window.loaded_filename.as_deref(), Some("FILE.HLP"));
        assert!(window.viewing_file);
    }
}
