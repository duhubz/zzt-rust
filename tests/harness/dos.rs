//! DOS oracle capture loading and static-cell comparison (VG-001 Phase 2).
//!
//! The DOS driver writes raw 80x25 `(character, attribute)` dumps from
//! `B800:0000`. This module loads them and compares only the cells that are
//! stable across two DOS captures; animated or timer-driven cells are reported
//! as observations rather than divergences. See `docs/adr/0048-dos-oracle-automation.md`.

#![allow(dead_code)]

use std::fs;
use std::path::Path;

use super::snapshot::{Cell, Region, Screen};

/// Loads one raw DOS text-buffer dump (`4000` bytes: 80x25x2).
pub fn load_capture(path: &Path) -> Result<Screen, String> {
    let bytes = fs::read(path)
        .map_err(|error| format!("cannot read DOS capture {}: {error}", path.display()))?;
    Screen::from_bytes(&bytes)
        .map_err(|error| format!("bad DOS capture {}: {error}", path.display()))
}

/// One static-cell mismatch between the port and the DOS capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellDifference {
    pub x: usize,
    pub y: usize,
    pub port: Cell,
    pub dos: Cell,
}

impl CellDifference {
    pub fn describe(self) -> String {
        format!(
            "({}, {}) port=({:02X},{:02X}) dos=({:02X},{:02X})",
            self.x,
            self.y,
            self.port.character,
            self.port.attribute,
            self.dos.character,
            self.dos.attribute
        )
    }
}

/// Comparison result for one screen region.
#[derive(Debug, Clone, Default)]
pub struct RegionComparison {
    pub total_cells: usize,
    pub skipped_cells: usize,
    pub static_cells: usize,
    pub dynamic_cells: usize,
    pub compared_cells: usize,
    pub mismatches: Vec<CellDifference>,
}

impl RegionComparison {
    pub fn has_mismatch(&self) -> bool {
        !self.mismatches.is_empty()
    }
}

/// Compares the port screen with the first DOS capture, restricted to cells
/// that are identical in both DOS captures. Cells listed in `skip` are ignored
/// (for example the transient `Pausing...` status row).
pub fn compare_static(
    port: &Screen,
    dos_a: &Screen,
    dos_b: &Screen,
    region: Region,
    skip: &[(usize, usize)],
) -> RegionComparison {
    let (top, bottom, left, right) = region.bounds();
    let mut comparison = RegionComparison::default();
    for y in top..=bottom {
        for x in left..=right {
            comparison.total_cells += 1;
            if skip.contains(&(x, y)) {
                comparison.skipped_cells += 1;
                continue;
            }
            let first = dos_a.rows[y][x];
            let second = dos_b.rows[y][x];
            if first != second {
                comparison.dynamic_cells += 1;
                continue;
            }
            comparison.static_cells += 1;
            comparison.compared_cells += 1;
            let port_cell = port.rows[y][x];
            if port_cell != first {
                comparison.mismatches.push(CellDifference {
                    x,
                    y,
                    port: port_cell,
                    dos: first,
                });
            }
        }
    }
    comparison
}

/// Normalizes a DOS or port capture before comparison.
///
/// - CP437 NUL (`0x00`) and no-break space (`0xFF`) are blank glyphs; the port
///   writes an ordinary space (`0x20`).
/// - The DOS attribute blink/high-intensity bit (`0x80`) has no terminal
///   equivalent (DIV-102/DIV-117); mask it on both sides.
pub fn normalize_capture(screen: &mut Screen) {
    for row in &mut screen.rows {
        for cell in row {
            if cell.character == 0x00 || cell.character == 0xFF {
                cell.character = b' ';
            }
            cell.attribute &= 0x7F;
        }
    }
}

/// Normalizes the timer-colored message text on the bottom board row.
///
/// `ElementMessageTimerTick` writes the message with
/// `9 + (P2 mod 7)` (`SRC/ELEMENTS.PAS:67`), so the attribute changes every
/// tick; the text and position are stable. Normalize printable ASCII message
/// cells to `$09` and leave the CP437 border glyphs untouched.
pub fn normalize_message_row(screen: &mut Screen) {
    for cell in &mut screen.rows[super::snapshot::SCREEN_HEIGHT - 1] {
        if (0x20..=0x7E).contains(&cell.character) {
            cell.attribute = 0x09;
        }
    }
}

/// Builds the skip list for the sidebar status row (row 5). The reference
/// writes `Pausing...` there while the first play screen is paused
/// (`SRC/GAME.PAS:1536`); the port's tick-0 snapshot is not paused.
pub fn sidebar_status_skip() -> Vec<(usize, usize)> {
    (super::snapshot::BOARD_WIDTH..super::snapshot::SCREEN_WIDTH)
        .map(|x| (x, 5))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen_with(cells: &[(usize, usize, u8, u8)]) -> Screen {
        let mut screen = Screen::default();
        for &(x, y, character, attribute) in cells {
            screen.set_raw(x, y, character, attribute);
        }
        screen
    }

    #[test]
    fn load_capture_rejects_a_short_dump() {
        let directory = std::env::temp_dir().join(format!(
            "zzt-port-dos-capture-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("short.bin");
        std::fs::write(&path, [0u8; 10]).unwrap();
        assert!(load_capture(&path).is_err());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn static_cells_exclude_dynamic_cells_and_report_mismatches() {
        let port = screen_with(&[(0, 0, b'A', 0x1F), (1, 0, b'B', 0x1F)]);
        let dos_a = screen_with(&[(0, 0, b'A', 0x1F), (1, 0, b'B', 0x1F)]);
        let dos_b = screen_with(&[(0, 0, b'A', 0x1F), (1, 0, b'C', 0x1F)]);
        let comparison = compare_static(&port, &dos_a, &dos_b, Region::Board, &[]);
        assert_eq!(comparison.dynamic_cells, 1);
        assert!(comparison.mismatches.is_empty());

        let port = screen_with(&[(0, 0, b'X', 0x1F), (1, 0, b'B', 0x1F)]);
        let comparison = compare_static(&port, &dos_a, &dos_b, Region::Board, &[]);
        assert_eq!(comparison.mismatches.len(), 1);
        assert_eq!(
            comparison.mismatches[0].describe(),
            "(0, 0) port=(58,1F) dos=(41,1F)"
        );
    }

    #[test]
    fn skipped_cells_are_not_compared() {
        let port = screen_with(&[(60, 5, b'X', 0x1F)]);
        let dos_a = screen_with(&[(60, 5, b'P', 0x1F)]);
        let dos_b = screen_with(&[(60, 5, b'P', 0x1F)]);
        let comparison = compare_static(
            &port,
            &dos_a,
            &dos_b,
            Region::Sidebar,
            &sidebar_status_skip(),
        );
        assert_eq!(comparison.skipped_cells, 20);
        assert!(comparison.mismatches.is_empty());
    }

    #[test]
    fn normalize_capture_maps_blank_glyphs_and_masks_the_blink_bit() {
        let mut screen = screen_with(&[(0, 0, 0x00, 0xFF), (1, 0, 0xFF, 0x80), (2, 0, b'A', 0x1F)]);
        normalize_capture(&mut screen);
        assert_eq!(screen.rows[0][0].character, b' ');
        assert_eq!(screen.rows[0][0].attribute, 0x7F);
        assert_eq!(screen.rows[0][1].character, b' ');
        assert_eq!(screen.rows[0][1].attribute, 0x00);
        assert_eq!(screen.rows[0][2].character, b'A');
        assert_eq!(screen.rows[0][2].attribute, 0x1F);
    }

    // Reference: `ElementMessageTimerTick` writes `9 + (P2 mod 7)` on row 24
    // (`SRC/ELEMENTS.PAS:67`), so message text attributes change every tick;
    // the text and position are static. Border glyphs stay non-ASCII.
    #[test]
    fn normalize_message_row_fixes_ascii_attributes_only() {
        let mut screen = screen_with(&[
            (0, 24, b'A', 0x0B),
            (1, 24, b' ', 0x0C),
            (2, 24, 0xCD, 0x0F),
            (3, 23, b'B', 0x0E),
        ]);
        normalize_message_row(&mut screen);
        assert_eq!(screen.rows[24][0].attribute, 0x09);
        assert_eq!(screen.rows[24][1].attribute, 0x09);
        assert_eq!(screen.rows[24][2].attribute, 0x0F);
        assert_eq!(screen.rows[23][3].attribute, 0x0E);
    }
}
