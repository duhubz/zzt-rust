//! ZZT-OOP tokenizer, parser, and interpreter.
//!
//! The interpreter executes object programs with ZZT 3.2 semantics derived
//! from `reference/reconstruction-of-zzt/SRC/OOP.PAS`. World mutations are
//! routed through [`OopHost`] so the module can be tested without the engine,
//! TUI, or editor.

mod interpreter;
mod parser;
pub(crate) mod tokenizer;

pub use interpreter::{Interpreter, Object, OopHost, RunOutcome, StopReason};
pub use parser::{Label, Program, Statement};
pub use tokenizer::{Cursor, Direction, Item, OopError, ShotKind, StatId, Tile};
