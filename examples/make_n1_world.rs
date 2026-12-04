//! Generates `N1.ZZT`, the Round 1 N1 world used by the real-DOS save check
//! (`extras/dos-save-check/`).
//!
//! Board 1 is the exact fixture of
//! `tests/round1_quirks.rs::a_link_removing_an_earlier_stat_ends_the_shifted_walker`,
//! built with the same `tests/common` helpers. The only change is that the two
//! objects get visible glyphs (`T` and `W`), which their programs don't use.
//! Board 0 is an empty title board.
//!
//! The helper `board_with_player` stores element 2 under stat 0. DOS replaces
//! it with `E_PLAYER` when `P` runs `BoardChange` (`SRC/GAME.PAS:270-276`,
//! `1643`), so this world also exercises that reset.
//!
//! Usage:
//!
//! ```text
//! cargo run --example make_n1_world [path]
//! ```
//!
//! The default path is `extras/dos-save-check/work/N1.ZZT`.

#[path = "../tests/common/mod.rs"]
mod common;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use common::{add_stat, board_with_player, empty_board, stat, world_info_with};
use zzt_port::engine::{E_LION, E_OBJECT};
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
    let bytes = serialize_world(&n1_world())?;
    fs::write(&path, &bytes)?;
    println!("{} ({} bytes)", path.display(), bytes.len());
    Ok(())
}

fn default_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("extras/dos-save-check/work/N1.ZZT")
}

fn n1_world() -> World {
    let mut board = board_with_player(1, 1);
    // Keep the fixture's element 2 under stat 0 so the title `P` `BoardChange`
    // reset is exercised; `board_with_player` now writes the real player tile.
    common::set_tile(&mut board, 1, 1, 2, 0x1F);
    board.name = PascalString::new("N1");
    add_stat(&mut board, 10, 10, E_LION, stat(10, 10, 0, 0, 0));
    let mut talker = stat(20, 5, 1, b'T', 0);
    talker.data =
        b"@Talker\rHi\rThere\r!kill;Kill\r#end\r:kill\r#change lion empty\r#end\r".to_vec();
    add_stat(&mut board, 20, 5, E_OBJECT, talker);
    let mut walker = stat(20, 6, 1, b'W', 0);
    walker.data = b"#walk e\r#end\r".to_vec();
    add_stat(&mut board, 20, 6, E_OBJECT, walker);

    let mut info = world_info_with("N1", 0);
    info.current_board = 1;
    World {
        info,
        boards: vec![empty_board("Title"), board],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    }
}
