//! Generates `CHG.ZZT`, the item-5 probe for `#CHANGE` with a bad second tile.
//!
//! The object first runs `#change water solid`: there is no water, so it
//! changes nothing but leaves `argTile2 = solid` in `OopExecute`'s stack local
//! (`SRC/OOP.PAS:539`). The second line fails the second `OopParseTile`
//! (`:760-762`) and then still runs `argTile2` (`:765-771`); a stale solid
//! turns every empty tile solid.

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
    let bytes = serialize_world(&change_world())?;
    fs::write(&path, &bytes)?;
    println!("{} ({} bytes)", path.display(), bytes.len());
    Ok(())
}

fn default_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("extras/dos-save-check/work/CHG.ZZT")
}

fn change_world() -> World {
    let mut board = board_with_player(1, 1);
    board.name = PascalString::new("CHG");
    let mut object = stat(5, 5, 1, b'A', 0);
    object.data = b"#change water solid\r#change empty notatile\r#end\r".to_vec();
    add_stat(&mut board, 5, 5, E_OBJECT, object);

    let mut info = world_info_with("CHG", 0);
    info.current_board = 1;
    World {
        info,
        boards: vec![empty_board("Title"), board],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    }
}
