//! Generates the synthetic `TEXTID.ZZT` differential trace fixture.
//!
//! The world is one board named `TEXTID`: border walls, an empty interior, the
//! player stat 0 at `(30,11)`, a row of out-of-range text tiles at row 5, and a
//! `@music` object stat 2 at `(30,10)` whose `:touch` label runs
//! `#play t0923s09230i0303`.
//!
//! The text tiles use element `246`, which is outside the reference
//! `ElementDefs` table (`MAX_ELEMENT = 53`, `SRC/GAMEVARS.PAS:31`) but still
//! takes the `BoardDrawTile` text branch: every ID `>= E_TEXT_MIN` draws the
//! tile color byte as the character and derives the background from the ID
//! (`SRC/GAME.PAS:383-392`). Element `246` produces
//! `(((246 - 47) + 1) * 16) + $F`, which truncates to `$8F`; the terminal
//! renderer drops the blink bit and compares `$0F` after normalization.
//!
//! The `#play` pattern contains a duration division that truncates to `0`: the
//! reference stores the parsed duration in a byte counter
//! (`SRC/SOUNDS.PAS:196-212`, `326`), so the emitted zero-duration step wraps
//! to `255` and lasts 256 PIT ticks. The fixture is the differential companion
//! to the unit tests for DIV-169 and DIV-170.
//!
//! The world is synthetic (MIT, written for this port) and must never be
//! hand-edited; change this generator and regenerate instead.
//!
//! The trace `textid-play` replays this world from `tests/fixtures/TEXTID.ZZT`
//! (committed, unlike the licensed official corpus).
//!
//! Usage:
//!
//! ```text
//! cargo run --example make_textid_world [path]
//! ```
//!
//! The default path is `tests/fixtures/TEXTID.ZZT`. The generator writes through
//! `serialize_world`, so the fixture is a canonical new-format world.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use zzt_port::engine::{E_EMPTY, E_NORMAL, E_OBJECT, E_PLAYER};
use zzt_port::world::{
    BOARD_HEIGHT, BOARD_WIDTH, Board, BoardInfo, PascalString, Stat, Tile, World, WorldInfo,
    serialize_world,
};

const PLAYER_X: u8 = 30;
const PLAYER_Y: u8 = 11;
const OBJECT_X: u8 = 30;
const OBJECT_Y: u8 = 10;
/// Element IDs above `MAX_ELEMENT` are outside `ElementDefs` but still use the
/// `BoardDrawTile` text branch (`SRC/GAME.PAS:383-392`).
const TEXT_246: u8 = 246;
/// The text row spells `KRYPTONITE`; each color byte is the character to draw.
const TEXT_ROW_Y: u8 = 5;
const TEXT_ROW_X: u8 = 10;
const TEXT_ROW: &[u8] = b"KRYPTONITE";
/// The object's `:touch` label queues the corpus pattern from `CODERED3.ZZT`
/// board 17 stat 5; two `3` duration divisions truncate to zero.
const MUSIC_PROGRAM: &[u8] = b"@music\r:touch\r#play t0923s09230i0303\r#end\r";
/// Objects draw with `P1` as their character (`SRC/ELEMENTS.PAS:948-951`).
const OBJECT_CHARACTER: u8 = 2;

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

    let bytes = serialize_world(&textid_world())?;
    fs::write(&path, &bytes)?;
    println!("{} ({} bytes)", path.display(), bytes.len());
    Ok(())
}

fn default_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/TEXTID.ZZT")
}

fn empty_tile() -> Tile {
    Tile {
        element: E_EMPTY,
        color: 0x0F,
    }
}

fn textid_world() -> World {
    let mut tiles = [[empty_tile(); BOARD_WIDTH]; BOARD_HEIGHT];
    let wall = Tile {
        element: E_NORMAL,
        color: 0x0E,
    };
    tiles[0].fill(wall);
    tiles[BOARD_HEIGHT - 1].fill(wall);
    for row in &mut tiles {
        row[0] = wall;
        row[BOARD_WIDTH - 1] = wall;
    }

    tiles[(PLAYER_Y - 1) as usize][(PLAYER_X - 1) as usize] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    tiles[(OBJECT_Y - 1) as usize][(OBJECT_X - 1) as usize] = Tile {
        element: E_OBJECT,
        color: 0x0F,
    };

    for (offset, character) in TEXT_ROW.iter().enumerate() {
        let x = (TEXT_ROW_X - 1) as usize + offset;
        tiles[(TEXT_ROW_Y - 1) as usize][x] = Tile {
            element: TEXT_246,
            color: *character,
        };
    }

    let player = Stat {
        x: PLAYER_X,
        y: PLAYER_Y,
        step_x: 0,
        step_y: 0,
        cycle: 1,
        p1: 2,
        p2: 0,
        p3: 0,
        follower: 0,
        leader: 0,
        under: empty_tile(),
        data_pointer: [0; 4],
        data_pos: 0,
        data: Vec::new(),
        shared_from: None,
        unk1: [0; 4],
        unk2: [0; 4],
    };

    let object = Stat {
        x: OBJECT_X,
        y: OBJECT_Y,
        step_x: 0,
        step_y: 0,
        cycle: 1,
        p1: OBJECT_CHARACTER,
        p2: 0,
        p3: 0,
        follower: 0,
        leader: 0,
        under: empty_tile(),
        data_pointer: [0; 4],
        data_pos: 0,
        data: MUSIC_PROGRAM.to_vec(),
        shared_from: None,
        unk1: [0; 4],
        unk2: [0; 4],
    };

    let board = Board {
        name: PascalString::new("TEXTID"),
        tiles,
        info: BoardInfo {
            max_shots: 255,
            is_dark: false,
            is_dark_raw: 0,
            neighbor_boards: [0; 4],
            reenter_when_zapped: false,
            reenter_when_zapped_raw: 0,
            message: PascalString::new(""),
            start_player_x: PLAYER_X,
            start_player_y: PLAYER_Y,
            time_limit_sec: 0,
            padding: [0; 16],
        },
        stats: vec![player, object],
        trailing: Vec::new(),
    };

    World {
        info: WorldInfo {
            ammo: 0,
            gems: 0,
            keys: [false; 7],
            keys_raw: [0; 7],
            health: 100,
            current_board: 0,
            torches: 0,
            torch_ticks: 0,
            energizer_ticks: 0,
            unk1: 0,
            score: 0,
            name: PascalString::new("TEXTID"),
            flags: std::array::from_fn(|_| PascalString::new("")),
            board_time_sec: 0,
            board_time_hsec: 0,
            is_save: false,
            is_save_raw: 0,
            padding: [0; 14],
        },
        boards: vec![board],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    }
}
