//! Reference board-change transition (`TransitionDrawBoardChange`,
//! `SRC/GAME.PAS:1301-1305`).
//!
//! `GenerateTransitionTable` builds every 60x25 board cell and shuffles it
//! (`SRC/GAME.PAS:125-145`). `TransitionDrawToFill(#219, $05)` writes the fill
//! in that order, then `TransitionDrawToBoard` redraws the border and the
//! shuffled cells (`SRC/GAME.PAS:358-364`, `416-425`). The terminal has no
//! per-cell timing, so the port shows the completed fill for one frame.

use ratatui::text::{Line, Span};

use crate::tui::cp437::cp437_char;
use crate::tui::render::{BOARD_HEIGHT, BOARD_WIDTH, RenderOptions, dos_style};

/// `TransitionDrawToFill(#219, $05)` (`SRC/GAME.PAS:1303`).
pub const FILL_CHARACTER: u8 = 219;
pub const FILL_ATTRIBUTE: u8 = 0x05;

/// A shuffled list of every board cell, 1-based, matching
/// `GenerateTransitionTable`'s forward `1..=1500` random-index swap
/// (`SRC/GAME.PAS:125-145`).
pub fn transition_table(seed: u64) -> Vec<(u8, u8)> {
    let mut table = Vec::with_capacity(BOARD_WIDTH * BOARD_HEIGHT);
    for y in 1..=BOARD_HEIGHT as u8 {
        for x in 1..=BOARD_WIDTH as u8 {
            table.push((x, y));
        }
    }
    let len = table.len();
    let mut state = seed;
    for index in 0..len {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let swap = ((state >> 33) as usize) % len;
        table.swap(index, swap);
    }
    table
}

/// The fully filled board shown during a board change.
pub fn fill_lines(options: RenderOptions) -> Vec<Line<'static>> {
    let span = Span::styled(
        cp437_char(FILL_CHARACTER).to_string(),
        dos_style(options, FILL_ATTRIBUTE),
    );
    (0..BOARD_HEIGHT)
        .map(|_| Line::from(vec![span.clone(); BOARD_WIDTH]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    // Reference: `GenerateTransitionTable` contains every board cell exactly
    // once (`SRC/GAME.PAS:130-136`).
    #[test]
    fn transition_table_contains_every_cell_once() {
        let table = transition_table(7);
        assert_eq!(table.len(), BOARD_WIDTH * BOARD_HEIGHT);
        let unique: HashSet<_> = table.iter().copied().collect();
        assert_eq!(unique.len(), table.len());
        for y in 1..=BOARD_HEIGHT as u8 {
            for x in 1..=BOARD_WIDTH as u8 {
                assert!(unique.contains(&(x, y)));
            }
        }
    }

    // Reference: the shuffle is randomized (`SRC/GAME.PAS:138-144`). The port
    // uses a deterministic LCG so tests and renders are reproducible.
    #[test]
    fn transition_table_is_deterministic_per_seed() {
        assert_eq!(transition_table(7), transition_table(7));
        assert_ne!(transition_table(7), transition_table(8));
        assert_ne!(transition_table(7), transition_table(0));
    }

    // Reference: `GenerateTransitionTable` shuffles forward across `1..=1500`
    // swapping each slot with a random index across the full table
    // (`SRC/GAME.PAS:138-145`).
    #[test]
    fn transition_table_uses_forward_full_range_swap_r11_12a() {
        let mut expected = Vec::with_capacity(BOARD_WIDTH * BOARD_HEIGHT);
        for y in 1..=BOARD_HEIGHT as u8 {
            for x in 1..=BOARD_WIDTH as u8 {
                expected.push((x, y));
            }
        }
        let len = expected.len();
        let mut state = 42u64;
        for index in 0..len {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let swap = ((state >> 33) as usize) % len;
            expected.swap(index, swap);
        }
        assert_eq!(transition_table(42), expected);
    }

    // Reference: the fill uses `#219` in `$05` (`SRC/GAME.PAS:1303`).
    #[test]
    fn fill_lines_use_the_reference_character_and_color() {
        let lines = fill_lines(RenderOptions::default());
        assert_eq!(lines.len(), BOARD_HEIGHT);
        assert_eq!(lines[0].spans.len(), BOARD_WIDTH);
        assert_eq!(
            lines[0].spans[0].content.as_ref(),
            cp437_char(219).to_string()
        );
        assert_eq!(
            lines[0].spans[0].style,
            dos_style(RenderOptions::default(), 0x05)
        );
    }
}
