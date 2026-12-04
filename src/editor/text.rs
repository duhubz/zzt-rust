//! Editable text window for stat programs and scroll text.
//!
//! Mirrors `TextWindowEdit` in `reference/reconstruction-of-zzt/SRC/TXTWIND.PAS`
//! and `EditorEditStatText` in `SRC/EDITOR.PAS`. Lines are kept as CP437 bytes
//! so unmodified text can round-trip exactly; typing inserts ASCII bytes.

use crossterm::event::KeyCode;

pub const MAX_TEXT_WINDOW_LINES: usize = 1024;
pub const TEXT_WINDOW_WIDTH: usize = 50;
pub const TEXT_WINDOW_HEIGHT: usize = 18;
/// `TextWindowWidth - 8`, the maximum stored line length (`TXTWIND.PAS:488`).
pub const MAX_TEXT_LINE_LEN: usize = TEXT_WINDOW_WIDTH - 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextEditOutcome {
    Pending,
    Done,
}

/// Splits CR-separated stat data into lines (`CopyStatDataToTextWindow`,
/// `SRC/GAME.PAS:873-896`): appends a line on each `\r` (no phantom
/// trailing empty line after the final `\r`), preserves a non-empty trailing
/// unterminated chunk (`DIV-118` safe fallback), truncates each line to 50
/// bytes (`TTextWindowLine = string[50]`, `SRC/TXTWIND.PAS:35`), and caps at
/// `MAX_TEXT_WINDOW_LINES` (`1024`).
pub fn data_to_lines(data: &[u8]) -> Vec<Vec<u8>> {
    let mut lines = Vec::new();
    let mut current = Vec::new();
    for &byte in data {
        if byte == b'\r' {
            if lines.len() < MAX_TEXT_WINDOW_LINES {
                lines.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
        } else if current.len() < crate::textfile::TEXT_WINDOW_LINE_LIMIT {
            current.push(byte);
        }
    }
    if !current.is_empty() && lines.len() < MAX_TEXT_WINDOW_LINES {
        lines.push(current);
    }
    lines
}

/// Rebuilds stat data from lines, appending a CR after every line
/// (`SRC/EDITOR.PAS:373-388`). `TextWindowSaveFile` writes each stored
/// `TTextWindowLine` (`SRC/TXTWIND.PAS:35`, `600-617`), so each line is capped
/// at 50 bytes on save too. The caller is responsible for dropping the trailing
/// empty line produced by `TextWindowEdit` on Escape.
pub fn lines_to_data(lines: &[Vec<u8>]) -> Vec<u8> {
    let mut data = Vec::new();
    for line in lines {
        data.extend(
            line.iter()
                .copied()
                .take(crate::textfile::TEXT_WINDOW_LINE_LIMIT),
        );
        data.push(b'\r');
    }
    data
}

/// Splits a DOS/Unix text file into lines for `TextWindowOpenFile`
/// (`SRC/TXTWIND.PAS:518-598`): CRLF, LF, and lone CR all terminate a line.
/// A trailing terminator does not add an extra empty line.
pub fn text_file_lines(data: &[u8]) -> Vec<Vec<u8>> {
    crate::textfile::split_lines(data)
}

/// Writes lines back as a DOS text file (`TextWindowSaveFile`,
/// `SRC/TXTWIND.PAS:600-617`): every line gets a CRLF terminator.
pub fn lines_to_text_file(lines: &[Vec<u8>]) -> Vec<u8> {
    crate::textfile::join_lines(lines)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextWindow {
    pub lines: Vec<Vec<u8>>,
    pub line_pos: usize,
    pub char_pos: usize,
    pub insert_mode: bool,
}

impl TextWindow {
    pub fn from_data(data: &[u8]) -> Self {
        let mut lines = data_to_lines(data);
        if lines.is_empty() {
            lines.push(Vec::new());
        }
        Self {
            lines,
            line_pos: 0,
            char_pos: 0,
            insert_mode: true,
        }
    }

    pub fn to_data(&self) -> Vec<u8> {
        lines_to_data(&self.lines)
    }

    pub fn current_line(&self) -> &[u8] {
        &self.lines[self.line_pos]
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    pub fn lines_as_strings(&self) -> Vec<String> {
        self.lines
            .iter()
            .map(|line| {
                line.iter()
                    .map(|byte| crate::tui::cp437::cp437_char(*byte))
                    .collect()
            })
            .collect()
    }

    /// Applies one key press. Returns `Done` on Escape.
    ///
    /// Reference: `SRC/TXTWIND.PAS:370-516` `TextWindowEdit`.
    pub fn handle_key(&mut self, code: KeyCode) -> TextEditOutcome {
        match code {
            KeyCode::Esc => {
                if self.lines.last().is_some_and(Vec::is_empty) {
                    self.lines.pop();
                }
                return TextEditOutcome::Done;
            }
            KeyCode::Up => self.move_line(-1),
            KeyCode::Down => self.move_line(1),
            KeyCode::PageUp => self.move_line(-((TEXT_WINDOW_HEIGHT - 4) as isize)),
            KeyCode::PageDown => self.move_line((TEXT_WINDOW_HEIGHT - 4) as isize),
            KeyCode::Right => {
                if self.char_pos >= self.lines[self.line_pos].len() {
                    self.char_pos = 0;
                    self.move_line(1);
                } else {
                    self.char_pos += 1;
                }
            }
            KeyCode::Left => {
                if self.char_pos == 0 {
                    self.char_pos = TEXT_WINDOW_WIDTH - 1;
                    self.move_line(-1);
                } else {
                    self.char_pos -= 1;
                }
            }
            KeyCode::Enter => self.insert_line(),
            KeyCode::Backspace => self.backspace(),
            KeyCode::Delete => self.delete_char(),
            KeyCode::Insert => self.insert_mode = !self.insert_mode,
            _ => {}
        }
        self.clamp_cursor();
        TextEditOutcome::Pending
    }

    /// Handles a control character (Ctrl-Y deletes the current line).
    pub fn handle_ctrl(&mut self, character: char) -> TextEditOutcome {
        if character == 'y' || character == 'Y' {
            self.delete_line();
        }
        self.clamp_cursor();
        TextEditOutcome::Pending
    }

    /// Inserts one printable ASCII byte at the cursor.
    pub fn type_char(&mut self, character: char) -> TextEditOutcome {
        let byte = character as u32;
        if !(32..128).contains(&byte) {
            return TextEditOutcome::Pending;
        }
        let byte = byte as u8;
        if self.char_pos < MAX_TEXT_LINE_LEN {
            let line = &mut self.lines[self.line_pos];
            if self.insert_mode {
                if line.len() < MAX_TEXT_LINE_LEN {
                    line.insert(self.char_pos, byte);
                    self.char_pos += 1;
                }
            } else if self.char_pos < line.len() {
                line[self.char_pos] = byte;
                self.char_pos += 1;
            } else {
                line.push(byte);
                self.char_pos += 1;
            }
        }
        self.clamp_cursor();
        TextEditOutcome::Pending
    }

    fn move_line(&mut self, delta: isize) {
        let line_count = self.lines.len();
        let target = self.line_pos as isize + delta;
        self.line_pos = target.clamp(0, line_count.saturating_sub(1) as isize) as usize;
    }

    fn insert_line(&mut self) {
        if self.lines.len() >= MAX_TEXT_WINDOW_LINES {
            return;
        }
        let line = self.lines[self.line_pos].clone();
        let split = self.char_pos.min(line.len());
        let (left, right) = line.split_at(split);
        self.lines[self.line_pos] = left.to_vec();
        self.lines.insert(self.line_pos + 1, right.to_vec());
        self.line_pos += 1;
        self.char_pos = 0;
    }

    fn backspace(&mut self) {
        if self.char_pos > 0 {
            self.lines[self.line_pos].remove(self.char_pos - 1);
            self.char_pos -= 1;
        } else if self.lines[self.line_pos].is_empty() {
            // Compute the target previous line BEFORE `delete_line()` so
            // deleting an empty last line does not decrement `line_pos` twice
            // (`SRC/TXTWIND.PAS:463-467`).
            let target_line = self.line_pos.saturating_sub(1);
            self.delete_line();
            self.line_pos = target_line;
            self.char_pos = TEXT_WINDOW_WIDTH - 1;
        }
    }

    fn delete_char(&mut self) {
        let line = &mut self.lines[self.line_pos];
        if self.char_pos < line.len() {
            line.remove(self.char_pos);
        }
    }

    fn delete_line(&mut self) {
        if self.lines.len() > 1 {
            self.lines.remove(self.line_pos);
            if self.line_pos >= self.lines.len() {
                self.line_pos = self.lines.len() - 1;
            }
        } else {
            self.lines[0].clear();
        }
    }

    fn clamp_cursor(&mut self) {
        if self.lines.is_empty() {
            self.lines.push(Vec::new());
        }
        if self.line_pos >= self.lines.len() {
            self.line_pos = self.lines.len() - 1;
        }
        let len = self.lines[self.line_pos].len();
        self.char_pos = self.char_pos.min(len);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: SRC/GAME.PAS:873-896 CopyStatDataToTextWindow appends on each
    // CR without adding a phantom trailing empty line.
    #[test]
    fn data_splits_on_carriage_returns() {
        assert_eq!(
            data_to_lines(b"First\rSecond\r"),
            vec![b"First".to_vec(), b"Second".to_vec()]
        );
        assert!(data_to_lines(b"").is_empty());
        // 1025 CRs cap at `MAX_TEXT_WINDOW_LINES` (`1024`).
        let many = vec![b'\r'; MAX_TEXT_WINDOW_LINES + 5];
        assert_eq!(data_to_lines(&many).len(), MAX_TEXT_WINDOW_LINES);
    }

    // Reference: SRC/EDITOR.PAS:373-388 EditorEditStatText writes CR per line.
    #[test]
    fn lines_rebuild_cr_terminated_data() {
        assert_eq!(
            lines_to_data(&[b"First".to_vec(), b"Second".to_vec()]),
            b"First\rSecond\r"
        );
        assert_eq!(
            lines_to_data(&[b"First".to_vec(), Vec::new()]),
            b"First\r\r"
        );
        assert_eq!(lines_to_data(&[Vec::new()]), b"\r");
        assert_eq!(lines_to_data(&[]), b"");
    }

    // `@end\r#end\r` opens as 2 lines (no phantom
    // 3rd empty line) and Down at the end stays on `#end`.
    #[test]
    fn text_round_trips_through_window_edit() {
        let data = b"@end\r#end\r";
        let mut window = TextWindow::from_data(data);
        assert_eq!(window.lines_as_strings(), vec!["@end", "#end"]);
        window.handle_key(KeyCode::Down);
        window.handle_key(KeyCode::Down);
        assert_eq!(window.line_pos, 1);

        let outcome = window.handle_key(KeyCode::Esc);
        assert_eq!(outcome, TextEditOutcome::Done);
        assert_eq!(window.to_data(), data);
    }

    #[test]
    fn empty_data_round_trips_to_empty() {
        let mut window = TextWindow::from_data(b"");
        assert_eq!(window.line_count(), 1);
        window.handle_key(KeyCode::Esc);
        assert_eq!(window.to_data(), Vec::<u8>::new());
    }

    #[test]
    fn text_without_a_trailing_cr_gains_one_when_edited() {
        let mut window = TextWindow::from_data(b"A");
        window.handle_key(KeyCode::Esc);
        assert_eq!(window.to_data(), b"A\r");
    }

    // `A\r\r` opens as `["A", ""]` and Esc drops
    // the one trailing empty line (`SRC/TXTWIND.PAS:505-514`), saving `A\r`.
    #[test]
    fn one_trailing_empty_line_is_dropped_when_editing() {
        let mut window = TextWindow::from_data(b"A\r\r");
        assert_eq!(window.lines_as_strings(), vec!["A", ""]);
        window.handle_key(KeyCode::Esc);
        assert_eq!(window.to_data(), b"A\r");
    }

    #[test]
    fn typing_and_backspace_follow_the_reference_cursor() {
        let mut window = TextWindow::from_data(b"");
        window.type_char('A');
        window.type_char('B');
        window.type_char('C');
        assert_eq!(window.current_line(), b"ABC");
        assert_eq!(window.char_pos, 3);

        window.handle_key(KeyCode::Backspace);
        assert_eq!(window.current_line(), b"AB");

        window.handle_key(KeyCode::Left);
        window.type_char('X');
        assert_eq!(window.current_line(), b"AXB");
    }

    #[test]
    fn enter_splits_a_line_and_ctrl_y_deletes_it() {
        let mut window = TextWindow::from_data(b"ABCD");
        window.char_pos = 2;
        window.handle_key(KeyCode::Enter);
        assert_eq!(window.lines, vec![b"AB".to_vec(), b"CD".to_vec()]);
        assert_eq!(window.line_pos, 1);

        window.handle_ctrl('y');
        assert_eq!(window.lines, vec![b"AB".to_vec()]);
        assert_eq!(window.line_pos, 0);
    }

    // Reference `SRC/TXTWIND.PAS:457-467`
    // Backspace on an empty line (middle or last) deletes the line and lands on
    // the immediately preceding line without double-decrementing `line_pos`.
    #[test]
    fn backspace_on_an_empty_line_moves_to_the_previous_line() {
        let mut window = TextWindow::from_data(b"A\r\rB\r");
        window.line_pos = 1;
        window.char_pos = 0;
        window.handle_key(KeyCode::Backspace);
        assert_eq!(window.lines, vec![b"A".to_vec(), b"B".to_vec()]);
        assert_eq!(window.line_pos, 0);

        // Empty last line `["A", "B", ""]`: Backspace must land on line 2 (`line_pos == 1`),
        // not jump back two lines to line 0.
        let mut last_empty = TextWindow::from_data(b"A\rB\r\r");
        assert_eq!(
            last_empty.lines,
            vec![b"A".to_vec(), b"B".to_vec(), Vec::new()]
        );
        last_empty.line_pos = 2;
        last_empty.char_pos = 0;
        last_empty.handle_key(KeyCode::Backspace);
        assert_eq!(last_empty.lines, vec![b"A".to_vec(), b"B".to_vec()]);
        assert_eq!(last_empty.line_pos, 1);
        assert_eq!(last_empty.char_pos, 1);
    }

    #[test]
    fn lines_are_capped_at_the_reference_width() {
        let mut window = TextWindow::from_data(b"");
        for _ in 0..(MAX_TEXT_LINE_LEN + 10) {
            window.type_char('Z');
        }
        assert_eq!(window.current_line().len(), MAX_TEXT_LINE_LEN);
    }

    // F9. Reference: `CopyStatDataToTextWindow` appends each
    // CR-separated chunk through `TextWindowAppend`, whose parameter is
    // `TTextWindowLine = string[50]` (`SRC/GAME.PAS:873-896`,
    // `SRC/TXTWIND.PAS:35`), so a 60-byte line is cut to 50 on open and save.
    #[test]
    fn stat_data_lines_are_truncated_to_fifty_bytes_in_dos() {
        let lines = data_to_lines(&[b'A'; 60]);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].len(), 50, "TTextWindowLine is string[50]");
        let mut expected = vec![b'A'; 50];
        expected.push(b'\r');
        assert_eq!(lines_to_data(&lines), expected);
    }

    // Reference: SRC/TXTWIND.PAS:518-598 TextWindowOpenFile reads a DOS text
    // file line by line; CRLF, LF, and lone CR all terminate a line.
    #[test]
    fn text_files_split_crlf_lf_and_cr() {
        assert_eq!(
            text_file_lines(b"A\r\nB\nC\rD"),
            vec![b"A".to_vec(), b"B".to_vec(), b"C".to_vec(), b"D".to_vec()]
        );
        assert_eq!(text_file_lines(b"A\r\n"), vec![b"A".to_vec()]);
        assert_eq!(
            text_file_lines(b"A\r\n\r\n"),
            vec![b"A".to_vec(), Vec::new()]
        );
        assert!(text_file_lines(b"").is_empty());
    }

    // Reference: SRC/TXTWIND.PAS:600-617 TextWindowSaveFile writes every line
    // with a CRLF terminator.
    #[test]
    fn text_files_write_crlf_terminators() {
        assert_eq!(
            lines_to_text_file(&[b"A".to_vec(), Vec::new(), b"C".to_vec()]),
            b"A\r\n\r\nC\r\n"
        );
        assert_eq!(lines_to_text_file(&[]), Vec::<u8>::new());
    }
}
