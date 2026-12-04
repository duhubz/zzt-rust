//! Generates `B5.ZZT`, the Round 0 B5 world used by the real-DOS save check
//! (`extras/dos-save-check/`).
//!
//! Board 1 holds three objects whose programs differ only in the movement
//! prefix that reaches a bad direction (`SRC/OOP.PAS:571-596`):
//!
//! - `/baddir\r#set after\r` keeps `OopChar = #13` after `OopReadWord`, so the
//!   `repeatInsNextTick` exit rewinds to `lastPosition` and the line errors
//!   again every tick (`:823-829`).
//! - `?baddir\r#set after\r` clears no rewind flag, so the next read at `-1`
//!   sees `#0` and the program stops (`:817-818`).
//! - `/baddir` ends at the end of the data, so `OopChar = #0` overrides the
//!   rewind and the program stops (`:828-829`).
//!
//! The saved `DataPos` after two ticks settles the claim: the `/`-with-CR
//! object stays at `0`, the other two at `-1`.
//!
//! Usage:
//!
//! ```text
//! cargo run --example make_b5_world [path]
//! ```
//!
//! The default path is `extras/dos-save-check/work/B5.ZZT`.

#[path = "../tests/common/mod.rs"]
mod common;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use common::{add_stat, board_with_player, empty_board, stat, world_info_with};
use zzt_port::engine::E_OBJECT;
use zzt_port::world::{PascalString, World, serialize_world};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(default_path);
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let bytes = serialize_world(&b5_world())?;
    fs::write(&path, &bytes)?;
    println!("{} ({} bytes)", path.display(), bytes.len());
    Ok(())
}

fn default_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("extras/dos-save-check/work/B5.ZZT")
}

fn b5_world() -> World {
    let mut board = board_with_player(1, 1);
    board.name = PascalString::new("B5");

    let mut slash = stat(5, 5, 1, b'A', 0);
    slash.data = b"/baddir\r#set after\r".to_vec();
    add_stat(&mut board, 5, 5, E_OBJECT, slash);

    let mut question = stat(10, 5, 1, b'B', 0);
    question.data = b"?baddir\r#set after\r".to_vec();
    add_stat(&mut board, 10, 5, E_OBJECT, question);

    let mut eof = stat(15, 5, 1, b'C', 0);
    eof.data = b"/baddir".to_vec();
    add_stat(&mut board, 15, 5, E_OBJECT, eof);

    let mut info = world_info_with("B5", 0);
    info.current_board = 1;
    World {
        info,
        boards: vec![empty_board("Title"), board],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    }
}
