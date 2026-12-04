//! Generates the synthetic `CLONE.ZZT` clone torch-expiry fixture.
//!
//! The world is one dark board named `CLONE`: border walls, an empty interior,
//! the player stat 0 at `(30,12)`, and a stat-backed `E_PLAYER` clone stat 1 at
//! `(10,12)`. `TorchTicks` starts at 2.
//!
//! A play cycle ticks stat 0 first, so stat 0 drains `TorchTicks` 2 -> 1 (no
//! expiry), then the clone drains 1 -> 0 and calls
//! `DrawPlayerSurroundings(10, 12, 0)` (`SRC/ELEMENTS.PAS:1459-1464`). The
//! clone's rectangle does not cover the lit ellipse around stat 0, so the buffer
//! keeps stale lit cells around stat 0: the DIV-174 torch residue.
//!
//! The world is synthetic (MIT, written for this port) and must never be
//! hand-edited; change this generator and regenerate instead.
//!
//! Usage:
//!
//! ```text
//! cargo run --example make_clone_world [path]
//! ```
//!
//! The default path is `tests/fixtures/CLONE.ZZT`. The generator writes through
//! `serialize_world`, so the fixture is a canonical new-format world.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use zzt_port::engine::{E_EMPTY, E_NORMAL, E_PLAYER};
use zzt_port::world::{
    BOARD_HEIGHT, BOARD_WIDTH, Board, BoardInfo, PascalString, Stat, Tile, World, WorldInfo,
    serialize_world,
};

const PLAYER_X: u8 = 30;
const PLAYER_Y: u8 = 12;
const CLONE_X: u8 = 10;
const CLONE_Y: u8 = 12;
/// Two player stats tick per cycle: stat 0 drains 2 -> 1 and the clone drains
/// 1 -> 0, so the clone expires the torch (DIV-174).
const TORCH_TICKS: i16 = 2;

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

    let bytes = serialize_world(&clone_world())?;
    fs::write(&path, &bytes)?;
    println!("{} ({} bytes)", path.display(), bytes.len());
    Ok(())
}

fn default_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/CLONE.ZZT")
}

fn empty_tile() -> Tile {
    Tile {
        element: E_EMPTY,
        color: 0x0F,
    }
}

fn player_stat(x: u8, y: u8) -> Stat {
    Stat {
        x,
        y,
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
    }
}

fn clone_world() -> World {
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

    let player_tile = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    tiles[(PLAYER_Y - 1) as usize][(PLAYER_X - 1) as usize] = player_tile;
    tiles[(CLONE_Y - 1) as usize][(CLONE_X - 1) as usize] = player_tile;

    let board = Board {
        name: PascalString::new("CLONE"),
        tiles,
        info: BoardInfo {
            max_shots: 255,
            is_dark: true,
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
        stats: vec![
            player_stat(PLAYER_X, PLAYER_Y),
            player_stat(CLONE_X, CLONE_Y),
        ],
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
            torch_ticks: TORCH_TICKS,
            energizer_ticks: 0,
            unk1: 0,
            score: 0,
            name: PascalString::new("CLONE"),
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
