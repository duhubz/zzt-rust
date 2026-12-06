//! Generates `STATLESS.ZZT`, a deterministic probe world exercising every
//! `Board.Stats[-1]` statless-element quirk (DIV-008) against real `ZZT.EXE` 3.2:
//!
//! - Board 1 (`Statless`):
//!   - Player at `(5, 5)`; empty tile at `(6, 5)` so `Right` unpauses cleanly.
//!   - Statless `E_OBJECT` (yellow) at `(5, 6)`:
//!     - Draws CP437 `#0` (blank) from `Board.Stats[-1].P1 = 0`.
//!     - Touching sends `TOUCH` to stat 1 via `OopSend(+1, 'TOUCH', false)`,
//!       bypassing `#LOCK` and adding 7 to score.
//!   - Stat 1 at `(20, 5)`: `@Remote` locks itself on tick 1 and adds 7 score on
//!     `:TOUCH`.
//!   - Statless `E_BOMB` (yellow) at `(6, 6)`:
//!     - Draws CP437 `#11` (`0x0B`) initially.
//!     - Touching writes `Board.Stats[-1].P1 := 9` without redrawing `(6, 6)`
//!       (screen still shows `0x0B`) and without making `(6, 6)` pushable.
//!   - Statless `E_PASSAGE` (purple `0x0D`) at `(6, 4)`:
//!     - Touching reads `Board.Stats[-1].P3 = 0` and teleports to Board 0 at the
//!       matching purple passage `(10, 10)`.
//! - Board 0 (`Title`):
//!   - Matching purple passage at `(10, 10)`.
//!   - Statless `E_OBJECT` at `(12, 10)` and statless `E_BOMB` at `(13, 10)`:
//!     when reached after activating the statless bomb on Board 1, `BoardChange`
//!     redraws them with `Board.Stats[-1].P1 = 9` (CP437 `#9` and `'9'`).
//!
//! Usage:
//!
//! ```text
//! cargo run --example make_statless_world [path]
//! ```

#[path = "../tests/common/mod.rs"]
mod common;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use common::{add_stat, board_with_player, empty_board, set_tile, stat, world_info_with};
use zzt_port::engine::{E_BOMB, E_OBJECT, E_PASSAGE, E_PLAYER};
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
    let bytes = serialize_world(&statless_world())?;
    fs::write(&path, &bytes)?;
    println!("{} ({} bytes)", path.display(), bytes.len());
    Ok(())
}

fn default_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("extras/dos-save-check/work/STATLESS.ZZT")
}

fn statless_world() -> World {
    let mut title = empty_board("Title");
    title.stats[0].x = 2;
    title.stats[0].y = 2;
    set_tile(&mut title, 2, 2, E_PLAYER, 0x1F);
    // Destination for the statless purple passage on Board 1 (`Stats[-1].P3 = 0`).
    set_tile(&mut title, 10, 10, E_PASSAGE, 0x0D);
    // Statless object and bomb redrawn on BoardChange(0) to observe `Stats[-1].P1`.
    set_tile(&mut title, 12, 10, E_OBJECT, 0x0E);
    set_tile(&mut title, 13, 10, E_BOMB, 0x0E);

    let mut board = board_with_player(5, 5);
    board.name = PascalString::new("Statless");

    // Statless object at (5, 6): blank glyph, remote-touches stat 1 through #lock.
    set_tile(&mut board, 5, 6, E_OBJECT, 0x0E);
    // Statless bomb at (6, 6): sets Board.Stats[-1].P1 := 9 without redrawing or pushing.
    set_tile(&mut board, 6, 6, E_BOMB, 0x0E);
    // Statless passage at (6, 4): teleports to board 0 at (10, 10).
    set_tile(&mut board, 6, 4, E_PASSAGE, 0x0D);

    // Stat 1: locks itself on tick 1; receives remote :TOUCH despite #lock.
    let mut remote = stat(20, 5, 1, b'R', 0);
    remote.data = b"@Remote\r#lock\r#end\r:TOUCH\r#give score 7\r#end\r".to_vec();
    add_stat(&mut board, 20, 5, E_OBJECT, remote);

    let mut info = world_info_with("STATLESS", 0);
    info.current_board = 1;
    World {
        info,
        boards: vec![title, board],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    }
}
