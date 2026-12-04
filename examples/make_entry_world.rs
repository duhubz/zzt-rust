//! Generates the synthetic `ENTRY.ZZT` positive-score name-entry fixture.
//!
//! The world is one board named `ENTRY`: border walls, an empty interior, the
//! player stat 0 at `(30,12)`, and an object stat 1 at `(30,11)` whose `:touch`
//! label runs `#give score 500` and `#endgame` (`SRC/OOP.PAS:655-689`,
//! `695-697`). The route unpauses by moving right, steps back, and touches the
//! object from below.
//!
//! A positive score is required for the reference name-entry prompt:
//! `HighScoresAdd` only opens the `TextWindowSelect` preview and
//! `PopupPromptString` when `score > 0` (`SRC/EDITOR.PAS:1039-1067`). The
//! game-over line appears on the player's next tick after `#endgame` sets
//! health to zero (`SRC/ELEMENTS.PAS:1340-1347`), and Esc exits the play loop
//! through `GamePromptEndPlay` (`SRC/ELEMENTS.PAS:1302-1306`).
//!
//! The world is synthetic (MIT, written for this port) and must never be
//! hand-edited; change this generator and regenerate instead.
//!
//! Usage:
//!
//! ```text
//! cargo run --example make_entry_world [path]
//! ```
//!
//! The default path is `tests/fixtures/ENTRY.ZZT`. The generator writes through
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
const PLAYER_Y: u8 = 12;
const OBJECT_X: u8 = 30;
const OBJECT_Y: u8 = 11;
/// `#GIVE SCORE` adds to `World.Info.Score` (`SRC/OOP.PAS:655-689`); a
/// positive total is required for `HighScoresAdd` (`SRC/EDITOR.PAS:1048`).
const SCORE: i16 = 500;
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

    let bytes = serialize_world(&entry_world())?;
    fs::write(&path, &bytes)?;
    println!("{} ({} bytes)", path.display(), bytes.len());
    Ok(())
}

fn default_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ENTRY.ZZT")
}

fn empty_tile() -> Tile {
    Tile {
        element: E_EMPTY,
        color: 0x0F,
    }
}

fn object_program() -> Vec<u8> {
    format!("@score\r:touch\r#give score {SCORE}\r#endgame\r").into_bytes()
}

fn entry_world() -> World {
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
        data: object_program(),
        shared_from: None,
        unk1: [0; 4],
        unk2: [0; 4],
    };

    let board = Board {
        name: PascalString::new("ENTRY"),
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
            name: PascalString::new("ENTRY"),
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
