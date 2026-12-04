//! Generates `VAL.ZZT`, a DIV-123 probe for Turbo Pascal `Val` overflow.
//!
//! 4 objects each run one `#GIVE` with a value above `i16::MAX`:
//!
//! - `#give gems 65537` → 1.
//! - `#give ammo 70000` → 4464.
//! - `#give score 65538` → 2.
//! - `#give health 12345678` → 100 + 24910 = 25010.
//!
//! The saved counters distinguish wrapping from the port's `-1` no-op.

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
    let bytes = serialize_world(&val_world())?;
    fs::write(&path, &bytes)?;
    println!("{} ({} bytes)", path.display(), bytes.len());
    Ok(())
}

fn default_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("extras/dos-save-check/work/VAL.ZZT")
}

fn val_world() -> World {
    let mut board = board_with_player(1, 1);
    board.name = PascalString::new("VAL");

    for (x, program) in [
        (5u8, b"#give gems 65537\r#end\r".as_slice()),
        (10, b"#give ammo 70000\r#end\r"),
        (15, b"#give score 65538\r#end\r"),
        (20, b"#give health 12345678\r#end\r"),
    ] {
        let mut object = stat(x, 5, 1, b'A', 0);
        object.data = program.to_vec();
        add_stat(&mut board, x, 5, E_OBJECT, object);
    }

    let mut info = world_info_with("VAL", 0);
    info.current_board = 1;
    World {
        info,
        boards: vec![empty_board("Title"), board],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    }
}
