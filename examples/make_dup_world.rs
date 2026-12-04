//! Generates the synthetic `DUP.ZZT` duplicator trace fixture.
//!
//! The world is one board named `DUP`: border walls, an empty interior, the
//! player stat 0 at `(30,12)`, a duplicator stat 1 at `(20,12)` with
//! `StepX=1`/`StepY=0`/`P2=8`, and a stationary `@copy` object stat 2 at
//! `(21,12)`. The duplicator duplicates the object into the empty tile behind
//! it at `(19,12)`.
//!
//! `ElementDuplicatorTick` advances `P1` while `P1 <= 4`, then on the next tick
//! duplicates the front stat and resets `P1`; it recomputes
//! `Cycle := (9 - P2) * 3` every tick (`SRC/ELEMENTS.PAS:963-1008`). With
//! `P2=8` the cycle is 3, so the animation ticks at 1, 4, 7, 10, 13 and the
//! copy is added at tick 16. `AddStat` copies the live source stat, resets
//! `DataPos := 0`, and copies the program bytes (`SRC/GAME.PAS:898-925`). The
//! copied object is appended to the stat array and ticked in the same cycle,
//! running its `#end` label.
//!
//! The world is synthetic (MIT, written for this port) and must never be
//! hand-edited; change this generator and regenerate instead.
//!
//! The Phase 3 B7 trace `stat-duplicator` replays this world from
//! `tests/fixtures/DUP.ZZT` (committed, unlike the licensed official corpus).
//!
//! Usage:
//!
//! ```text
//! cargo run --example make_dup_world [path]
//! ```
//!
//! The default path is `tests/fixtures/DUP.ZZT`. The generator writes through
//! `serialize_world`, so the fixture is a canonical new-format world.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use zzt_port::engine::{E_DUPLICATOR, E_EMPTY, E_NORMAL, E_OBJECT, E_PLAYER};
use zzt_port::world::{
    BOARD_HEIGHT, BOARD_WIDTH, Board, BoardInfo, PascalString, Stat, Tile, World, WorldInfo,
    serialize_world,
};

const PLAYER_X: u8 = 30;
const PLAYER_Y: u8 = 12;
const DUPLICATOR_X: u8 = 20;
const DUPLICATOR_Y: u8 = 12;
/// `Cycle := (9 - P2) * 3` (`SRC/ELEMENTS.PAS:1006`), so `P2=8` gives cycle 3
/// and the copy appears at tick 16.
const DUPLICATOR_P2: u8 = 8;
const SOURCE_X: u8 = 21;
const SOURCE_Y: u8 = 12;
/// The source object's program: its `@` name line, then `#end`.
const SOURCE_PROGRAM: &[u8] = b"@copy\r#end\r";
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

    let bytes = serialize_world(&dup_world())?;
    fs::write(&path, &bytes)?;
    println!("{} ({} bytes)", path.display(), bytes.len());
    Ok(())
}

fn default_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/DUP.ZZT")
}

fn empty_tile() -> Tile {
    Tile {
        element: E_EMPTY,
        color: 0x0F,
    }
}

fn dup_world() -> World {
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
    tiles[(DUPLICATOR_Y - 1) as usize][(DUPLICATOR_X - 1) as usize] = Tile {
        element: E_DUPLICATOR,
        color: 0x0F,
    };
    tiles[(SOURCE_Y - 1) as usize][(SOURCE_X - 1) as usize] = Tile {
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

    let duplicator = Stat {
        x: DUPLICATOR_X,
        y: DUPLICATOR_Y,
        step_x: 1,
        step_y: 0,
        cycle: 1,
        p1: 0,
        p2: DUPLICATOR_P2,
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

    let source = Stat {
        x: SOURCE_X,
        y: SOURCE_Y,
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
        data: SOURCE_PROGRAM.to_vec(),
        shared_from: None,
        unk1: [0; 4],
        unk2: [0; 4],
    };

    let board = Board {
        name: PascalString::new("DUP"),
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
        stats: vec![player, duplicator, source],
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
            name: PascalString::new("DUP"),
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
