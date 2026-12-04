//! CP437 character mapping for the DOS-era ZZT tile set.
//!
//! The table lives in the neutral [`crate::cp437`] module so the engine and
//! editor can decode OOP text without depending on the TUI. These re-exports
//! preserve the original `tui::cp437` paths.

pub use crate::cp437::{cp437_char, encode_cp437};
