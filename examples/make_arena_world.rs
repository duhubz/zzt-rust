//! Generates the synthetic `ARENA.ZZT` combat trace fixture.
//!
//! The world is one board named `ARENA`: border walls, an empty interior, the
//! player stat 0 at `(30,12)`, a lion stat 1 at `(40,12)` with `P1=9` and
//! `Cycle=1`, and a ricochet tile at `(35,10)`. `P1=9` makes
//! `ElementLionTick` always seek the player (`SRC/ELEMENTS.PAS:90-93`), so the
//! lion walks into the player-shot path deterministically; `P1=0` would take
//! `CalcDirectionRnd` and could wander off the bullet row. The world is
//! synthetic (MIT, written for this port) and must never be hand-edited; change
//! this generator and regenerate instead.
//!
//! The Phase 3 B6 traces `combat-player-shot` and `combat-ricochet` replay this
//! world from `tests/fixtures/ARENA.ZZT` (committed, unlike the licensed
//! official corpus). The scenario table's `player` field moves the player to
//! the shot position, so one fixture serves both rows.
//!
//! Usage:
//!
//! ```text
//! cargo run --example make_arena_world [path]
//! ```
//!
//! The default path is `tests/fixtures/ARENA.ZZT`. The generator writes through
//! `serialize_world`, so the fixture is a canonical new-format world.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use zzt_port::engine::{E_EMPTY, E_LION, E_NORMAL, E_PLAYER, E_RICOCHET};
use zzt_port::world::{
    BOARD_HEIGHT, BOARD_WIDTH, Board, BoardInfo, PascalString, Stat, Tile, World, WorldInfo,
    serialize_world,
};

const PLAYER_X: u8 = 30;
const PLAYER_Y: u8 = 12;
const LION_X: u8 = 40;
const LION_Y: u8 = 12;
const LION_P1: u8 = 9;
const RICOCHET_X: u8 = 35;
const RICOCHET_Y: u8 = 10;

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

    let bytes = serialize_world(&arena_world())?;
    fs::write(&path, &bytes)?;
    println!("{} ({} bytes)", path.display(), bytes.len());
    Ok(())
}

fn default_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ARENA.ZZT")
}

fn arena_world() -> World {
    let mut tiles = [[Tile {
        element: E_EMPTY,
        color: 0x0F,
    }; BOARD_WIDTH]; BOARD_HEIGHT];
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
    tiles[(LION_Y - 1) as usize][(LION_X - 1) as usize] = Tile {
        element: E_LION,
        color: 0x0C,
    };
    tiles[(RICOCHET_Y - 1) as usize][(RICOCHET_X - 1) as usize] = Tile {
        element: E_RICOCHET,
        color: 0x0A,
    };

    let board = Board {
        name: PascalString::new("ARENA"),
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
        stats: vec![
            Stat {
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
                under: Tile {
                    element: E_EMPTY,
                    color: 0x0F,
                },
                data_pointer: [0; 4],
                data_pos: 0,
                data: Vec::new(),
                shared_from: None,
                unk1: [0; 4],
                unk2: [0; 4],
            },
            Stat {
                x: LION_X,
                y: LION_Y,
                step_x: 0,
                step_y: 0,
                cycle: 1,
                p1: LION_P1,
                p2: 0,
                p3: 0,
                follower: 0,
                leader: 0,
                under: Tile {
                    element: E_EMPTY,
                    color: 0x0F,
                },
                data_pointer: [0; 4],
                data_pos: 0,
                data: Vec::new(),
                shared_from: None,
                unk1: [0; 4],
                unk2: [0; 4],
            },
        ],
        trailing: Vec::new(),
    };

    World {
        info: WorldInfo {
            ammo: 10,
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
            name: PascalString::new("ARENA"),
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
