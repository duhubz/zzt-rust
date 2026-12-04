//! Generates the synthetic `TIMER.ZZT` star-timer trace fixture.
//!
//! The world is one board named `TIMER`: border walls, an empty interior, the
//! player stat 0 at `(30,12)`, and a static star stat 1 at `(35,12)` with
//! `P2=20` and cycle 1.
//!
//! `ElementStarTick` decrements the byte `P2` every cycle (`SRC/ELEMENTS.PAS:
//! 677-682`). An odd `P2` redraws the star and advances its tile color; an even
//! `P2` seeks the player, moves one step, and redraws the new tile
//! (`SRC/ELEMENTS.PAS:683-700`). With `P2=20` the tick-1 checkpoint shows the
//! odd-branch draw at `(35,12)` and the tick-2 checkpoint shows the seek move
//! to `(34,12)` with `StepX=-1` and `P2=18`.
//!
//! The world is synthetic (MIT, written for this port) and must never be
//! hand-edited; change this generator and regenerate instead.
//!
//! The Phase 3 B8 trace `timer-star` replays this world from
//! `tests/fixtures/TIMER.ZZT` (committed, unlike the licensed official corpus).
//!
//! Usage:
//!
//! ```text
//! cargo run --example make_timer_world [path]
//! ```
//!
//! The default path is `tests/fixtures/TIMER.ZZT`. The generator writes through
//! `serialize_world`, so the fixture is a canonical new-format world.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use zzt_port::engine::{E_EMPTY, E_NORMAL, E_PLAYER, E_STAR};
use zzt_port::world::{
    BOARD_HEIGHT, BOARD_WIDTH, Board, BoardInfo, PascalString, Stat, Tile, World, WorldInfo,
    serialize_world,
};

const PLAYER_X: u8 = 30;
const PLAYER_Y: u8 = 12;
const STAR_X: u8 = 35;
const STAR_Y: u8 = 12;
/// `ElementStarTick` decrements `P2` each tick; an even value seeks and moves
/// (`SRC/ELEMENTS.PAS:677-700`).
const STAR_P2: u8 = 20;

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

    let bytes = serialize_world(&timer_world())?;
    fs::write(&path, &bytes)?;
    println!("{} ({} bytes)", path.display(), bytes.len());
    Ok(())
}

fn default_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/TIMER.ZZT")
}

fn empty_tile() -> Tile {
    Tile {
        element: E_EMPTY,
        color: 0x0F,
    }
}

fn timer_world() -> World {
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
    tiles[(STAR_Y - 1) as usize][(STAR_X - 1) as usize] = Tile {
        element: E_STAR,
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

    let star = Stat {
        x: STAR_X,
        y: STAR_Y,
        step_x: 0,
        step_y: 0,
        cycle: 1,
        p1: 0,
        p2: STAR_P2,
        p3: 0,
        follower: 0,
        leader: 0,
        // The star sits on the empty interior tile; `BoardOpen` reads the
        // stored `Under` record (`SRC/GAME.PAS:253-256`).
        under: empty_tile(),
        data_pointer: [0; 4],
        data_pos: 0,
        data: Vec::new(),
        shared_from: None,
        unk1: [0; 4],
        unk2: [0; 4],
    };

    let board = Board {
        name: PascalString::new("TIMER"),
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
        stats: vec![player, star],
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
            name: PascalString::new("TIMER"),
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
