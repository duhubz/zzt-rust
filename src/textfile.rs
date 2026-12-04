//! DOS text-file line handling shared by the editor and in-game help windows.
//!
//! `TextWindowOpenFile`/`TextWindowSaveFile` (`reference/reconstruction-of-zzt/SRC/TXTWIND.PAS:518-617`)
//! treat CRLF, LF, and lone CR as line terminators, stop plain-file reads at
//! Ctrl-Z (`0x1A`), cap lines at 50 bytes (`TTextWindowLine`), and write CRLF.

/// `TTextWindowLine = string[50]` (`TXTWIND.PAS:35`). Help and About lines are
/// truncated to this length like the reference.
pub(crate) const TEXT_WINDOW_LINE_LIMIT: usize = 50;

/// Splits a DOS/Unix text file into lines. A trailing terminator does not add
/// an extra empty line (`TXTWIND.PAS:518-598`). Plain files are read with Turbo
/// Pascal `ReadLn` (`TXTWIND.PAS:561-568`), and DOS text I/O treats Ctrl-Z
/// (`0x1A`) as end of file, so the remaining bytes are ignored. `ZZT.DAT`
/// entries use Pascal-string reads and are not affected (`:570-595`).
pub(crate) fn split_lines(data: &[u8]) -> Vec<Vec<u8>> {
    let mut lines = Vec::new();
    let mut current = Vec::new();
    let mut index = 0;
    while index < data.len() {
        match data[index] {
            b'\r' => {
                lines.push(std::mem::take(&mut current));
                if data.get(index + 1) == Some(&b'\n') {
                    index += 1;
                }
            }
            b'\n' => lines.push(std::mem::take(&mut current)),
            // DOS `ReadLn` sees Ctrl-Z as EOF; keep a partial unterminated line
            // before it, then stop.
            b'\x1A' => {
                if !current.is_empty() {
                    lines.push(std::mem::take(&mut current));
                }
                break;
            }
            byte => current.push(byte),
        }
        index += 1;
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

/// Truncates a help or About line to `TTextWindowLine`'s 50-character limit
/// (`TXTWIND.PAS:35`). Plain-file `ReadLn` truncates to this length; DAT lines
/// are clamped by the port to avoid the reference's buffer overflow.
pub(crate) fn truncate_line(line: &str) -> String {
    line.chars().take(TEXT_WINDOW_LINE_LIMIT).collect()
}

/// Applies `TextWindowDrawLine`'s formatting prefixes (`TXTWIND.PAS:161-187`):
/// `$` marks a heading and is removed; `!`/`:` take the text after the first
/// `;` when one is present. The reference also centers `$` headings and colors
/// links; the port strips the markers but does not center headings.
pub(crate) fn format_help_line(line: &str) -> String {
    match line.chars().next() {
        Some('$') => line.chars().skip(1).collect(),
        Some('!' | ':') => line
            .split_once(';')
            .map(|(_, rest)| rest.to_string())
            .unwrap_or_else(|| line.to_string()),
        _ => line.to_string(),
    }
}

/// Whether a linked help name is a plain file name. DOS `.HLP` names have no
/// directories, and rejecting separators and drive prefixes keeps a
/// world-supplied link inside the asset directory (`DIV-073`).
pub(crate) fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':'])
}

/// DOS 8.3 truncation for an `Assign` filename: an eight-character base and a
/// three-character extension (`SRC/TXTWIND.PAS:561-563`, `DIV-214`).
pub(crate) fn dos_8_3_name(file_name: &str) -> Option<String> {
    let (base, extension) = match file_name.rsplit_once('.') {
        Some((base, extension)) => (base, Some(extension)),
        None => (file_name, None),
    };
    if base.is_empty() {
        return None;
    }
    let base: String = base.chars().take(8).collect();
    Some(match extension {
        Some(extension) => {
            let extension: String = extension.chars().take(3).collect();
            format!("{base}.{extension}")
        }
        None => base,
    })
}

/// Writes lines back as a DOS text file: every line gets a CRLF terminator
/// (`TXTWIND.PAS:600-617`).
pub(crate) fn join_lines(lines: &[Vec<u8>]) -> Vec<u8> {
    let mut data = Vec::new();
    for line in lines {
        data.extend_from_slice(line);
        data.extend_from_slice(b"\r\n");
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: SRC/TXTWIND.PAS:518-598 TextWindowOpenFile reads a DOS text
    // file line by line; CRLF, LF, and lone CR all terminate a line.
    #[test]
    fn text_files_split_crlf_lf_and_cr() {
        assert_eq!(
            split_lines(b"A\r\nB\nC\rD"),
            vec![b"A".to_vec(), b"B".to_vec(), b"C".to_vec(), b"D".to_vec()]
        );
        assert_eq!(split_lines(b"A\r\n"), vec![b"A".to_vec()]);
        assert_eq!(split_lines(b"A\r\n\r\n"), vec![b"A".to_vec(), Vec::new()]);
        assert!(split_lines(b"").is_empty());
    }

    // T3. Reference: `TextWindowOpenFile` reads plain files with
    // Turbo Pascal `ReadLn` (`SRC/TXTWIND.PAS:561-568`); DOS text I/O treats
    // Ctrl-Z (0x1A) as end of file. `ZZT.DAT` entries use Pascal-string reads
    // (`:570-595`) and are not affected.
    #[test]
    fn ctrl_z_ends_a_plain_help_file_in_dos() {
        assert_eq!(split_lines(b"A\r\n\x1A"), vec![b"A".to_vec()]);
    }

    // Reference: `TTextWindowLine = string[50]` (`TXTWIND.PAS:35`); help and
    // About lines are truncated to 50 characters like the reference buffers.
    #[test]
    fn text_window_lines_truncate_to_fifty_characters() {
        assert_eq!(truncate_line(&"A".repeat(60)), "A".repeat(50));
        assert_eq!(truncate_line("short"), "short");
        assert_eq!(truncate_line(&"é".repeat(60)), "é".repeat(50));
    }

    // Reference: SRC/TXTWIND.PAS:600-617 TextWindowSaveFile writes every line
    // with a CRLF terminator.
    #[test]
    fn text_files_write_crlf_terminators() {
        assert_eq!(
            join_lines(&[b"A".to_vec(), Vec::new(), b"C".to_vec()]),
            b"A\r\n\r\nC\r\n"
        );
        assert_eq!(join_lines(&[]), Vec::<u8>::new());
    }
}
