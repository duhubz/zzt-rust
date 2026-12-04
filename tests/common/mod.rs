//! Shared fixtures for integration tests.

#![allow(dead_code)]

use zzt_port::engine::{Engine, PlayerMove};
use zzt_port::world::{
    BOARD_HEIGHT, BOARD_WIDTH, Board, BoardInfo, PascalString, Stat, Tile, WorldInfo,
};

pub fn world_info() -> WorldInfo {
    world_info_with("Test", 0)
}

pub fn world_info_with(name: &str, ammo: i16) -> WorldInfo {
    WorldInfo {
        ammo,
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
        name: PascalString::new(name),
        flags: std::array::from_fn(|_| PascalString::new("")),
        board_time_sec: 0,
        board_time_hsec: 0,
        is_save: false,
        is_save_raw: 0,
        padding: [0; 14],
    }
}

pub fn stat(x: u8, y: u8, cycle: i16, p1: u8, p2: u8) -> Stat {
    Stat {
        x,
        y,
        step_x: 0,
        step_y: 0,
        cycle,
        p1,
        p2,
        p3: 0,
        follower: -1,
        leader: -1,
        under: Tile::default(),
        data_pointer: [0; 4],
        data_pos: 0,
        data: Vec::new(),
        shared_from: None,
        unk1: [0; 4],
        unk2: [0; 4],
    }
}

pub fn empty_board(name: &str) -> Board {
    Board {
        name: PascalString::new(name),
        tiles: [[Tile::default(); BOARD_WIDTH]; BOARD_HEIGHT],
        info: BoardInfo {
            max_shots: 0,
            is_dark: false,
            is_dark_raw: 0,
            neighbor_boards: [0; 4],
            reenter_when_zapped: false,
            reenter_when_zapped_raw: 0,
            message: PascalString::new(""),
            start_player_x: 1,
            start_player_y: 1,
            time_limit_sec: 0,
            padding: [0; 16],
        },
        stats: vec![stat(1, 1, 1, 2, 0)],
        trailing: Vec::new(),
    }
}

pub fn set_tile(board: &mut Board, x: u8, y: u8, element: u8, color: u8) {
    board.tiles[(y - 1) as usize][(x - 1) as usize] = Tile { element, color };
}

pub fn board_with_player(x: u8, y: u8) -> Board {
    let mut board = empty_board("Test");
    board.stats[0].x = x;
    board.stats[0].y = y;
    set_tile(&mut board, x, y, 4, 0x1F);
    board
}

pub fn add_stat(board: &mut Board, x: u8, y: u8, element: u8, stat: Stat) {
    set_tile(board, x, y, element, 0x0F);
    board.stats.push(stat);
}

/// Runs one player move on a worker thread and fails if it does not finish.
/// Reference movement terminates; a mutant that loops forever is turned into a
/// test-process failure so the mutation run records it as caught instead of
/// hanging past its timeout.
pub fn move_player_bounded(mut engine: Engine, delta_x: i16, delta_y: i16) -> (PlayerMove, Engine) {
    let (sender, receiver) = std::sync::mpsc::channel();
    let _worker = std::thread::spawn(move || {
        let outcome = engine.move_player(delta_x, delta_y);
        let _ = sender.send((outcome, engine));
    });
    match receiver.recv_timeout(std::time::Duration::from_secs(2)) {
        Ok(result) => result,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            // A hung move cannot be joined, and a leaked spinning thread would
            // keep the test process alive past the mutation-run timeout. Exit
            // the process with a failure so the hang is recorded as caught.
            eprintln!("move_player did not terminate");
            std::process::exit(1);
        }
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            panic!("move_player panicked on the worker thread");
        }
    }
}

/// Runs one full engine tick on a worker thread and fails if it does not
/// finish. Reference cycle loops terminate; a mutant that loops forever is
/// turned into a test-process failure so the mutation run records it as caught
/// instead of hanging past its timeout.
pub fn tick_bounded(mut engine: Engine) -> Engine {
    let (sender, receiver) = std::sync::mpsc::channel();
    let _worker = std::thread::spawn(move || {
        let result = engine.tick();
        let _ = sender.send((result.is_ok(), engine));
    });
    match receiver.recv_timeout(std::time::Duration::from_secs(5)) {
        Ok((ok, engine)) => {
            assert!(ok, "tick returned an error");
            engine
        }
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            // A hung tick cannot be joined, and a leaked spinning thread would
            // keep the test process alive past the mutation-run timeout. Exit
            // the process with a failure so the hang is recorded as caught.
            eprintln!("tick did not terminate");
            std::process::exit(1);
        }
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            panic!("tick panicked on the worker thread");
        }
    }
}

/// Runs one stat tick on a worker thread and fails if it does not finish.
/// Reference ticks used by the mutation tests always terminate; a mutant that
/// loops forever is turned into a test-process failure so the mutation run
/// records it as caught instead of hanging past its timeout.
pub fn tick_stat_bounded(mut engine: Engine, stat_id: usize) -> Engine {
    let (sender, receiver) = std::sync::mpsc::channel();
    let _worker = std::thread::spawn(move || {
        let result = engine.tick_stat(stat_id);
        let _ = sender.send((result.is_ok(), engine));
    });
    match receiver.recv_timeout(std::time::Duration::from_secs(5)) {
        Ok((ok, engine)) => {
            assert!(ok, "tick_stat returned an error");
            engine
        }
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            // A hung tick cannot be joined, and a leaked spinning thread would
            // keep the test process alive past the mutation-run timeout. Exit
            // the process with a failure so the hang is recorded as caught.
            eprintln!("tick_stat did not terminate");
            std::process::exit(1);
        }
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            panic!("tick_stat panicked on the worker thread");
        }
    }
}
