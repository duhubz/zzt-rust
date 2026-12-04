use super::*;
use crate::oop::OopHost;
use crate::sound::{SoundPattern, SoundStep};
use crate::world::{
    BOARD_HEIGHT, BOARD_WIDTH, BoardInfo, PascalString, Stat, Tile, parse_world, serialize_world,
};

// Build the expected steps in the test, not through `SoundPattern::from_bytes`
// (the production constructor the engine uses), so a conversion bug is caught.
fn assert_last_sound(engine: &Engine, priority: i32, bytes: &[u8]) {
    assert_eq!(
        bytes.len() % 2,
        0,
        "sound bytes must be tone/duration pairs"
    );
    let request = engine.sounds().last().expect("a sound was queued");
    assert_eq!(request.priority, priority);
    let expected: Vec<SoundStep> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| SoundStep {
            tone: pair[0],
            duration: pair[1],
        })
        .collect();
    assert_eq!(request.pattern.steps(), expected.as_slice());
}

/// Applies the engine's pending screen writes to a base-screen buffer.
fn apply_screen_events(engine: &mut Engine, screen: &mut crate::tui::render::ScreenBuffer) {
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
}

/// The four-cell health value at sidebar `(72, 7)` (`SRC/GAME.PAS:1105-1109`).
/// The reference writes only `Str(Health) + ' '`, so the trailing cells keep
/// their previous glyphs (ADR 0062).
fn sidebar_health_text(screen: &crate::tui::render::ScreenBuffer) -> Vec<char> {
    (0..4)
        .map(|offset| {
            crate::cp437::cp437_char(
                screen
                    .cell(72 + offset as u16, 7)
                    .expect("health cell")
                    .glyph,
            )
        })
        .collect()
}

fn empty_info() -> WorldInfo {
    WorldInfo {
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
        name: PascalString::new("Test"),
        flags: std::array::from_fn(|_| PascalString::new("")),
        board_time_sec: 0,
        board_time_hsec: 0,
        is_save: false,
        is_save_raw: 0,
        padding: [0; 14],
    }
}

fn empty_stat(x: u8, y: u8) -> Stat {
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
        under: Tile::default(),
        data_pointer: [0; 4],
        data_pos: 0,
        data: Vec::new(),
        shared_from: None,
        unk1: [0; 4],
        unk2: [0; 4],
    }
}

fn board_with_player() -> Board {
    let mut board = Board {
        name: PascalString::new("Test"),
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
        stats: vec![empty_stat(1, 1)],
        trailing: Vec::new(),
    };
    board.tiles[0][0] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    board
}

fn board_with_object(program: &str) -> Board {
    let mut board = Board {
        name: PascalString::new("Test"),
        tiles: [[Tile::default(); BOARD_WIDTH]; BOARD_HEIGHT],
        info: BoardInfo {
            max_shots: 0,
            is_dark: false,
            is_dark_raw: 0,
            neighbor_boards: [0; 4],
            reenter_when_zapped: false,
            reenter_when_zapped_raw: 0,
            message: PascalString::new(""),
            start_player_x: 30,
            start_player_y: 12,
            time_limit_sec: 0,
            padding: [0; 16],
        },
        stats: vec![empty_stat(1, 1), empty_stat(5, 5)],
        trailing: Vec::new(),
    };
    board.tiles[0][0] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    board.tiles[4][4] = Tile {
        element: E_OBJECT,
        color: 0x0F,
    };
    board.stats[1].data = program.as_bytes().to_vec();
    board
}

fn add_object_stat(board: &mut Board, program: &str, x: u8, y: u8) -> StatId {
    let stat_id = board.stats.len();
    let mut stat = empty_stat(x, y);
    stat.data = program.as_bytes().to_vec();
    board.stats.push(stat);
    board.tiles[(y - 1) as usize][(x - 1) as usize] = Tile {
        element: E_OBJECT,
        color: 0x0F,
    };
    stat_id
}

fn add_tile_stat(board: &mut Board, element: u8, color: u8, x: u8, y: u8, under: Tile) -> StatId {
    let stat_id = board.stats.len();
    let mut stat = empty_stat(x, y);
    stat.cycle = element_cycle(element);
    stat.p1 = element_def(element).character;
    stat.under = under;
    board.stats.push(stat);
    board.tiles[(y - 1) as usize][(x - 1) as usize] = Tile { element, color };
    stat_id
}

/// A board-0 border-facing duplicator at `(60, 5)` with the player behind at
/// `(59, 5)` and a right neighbor (or no neighbor when `neighbor == 0`). The
/// neighbor's entry tile at `(1, 5)` is `entry`.
fn border_duplicator_engine(neighbor: u8, entry: Tile) -> Engine {
    let mut first = board_with_object("@Source\r#END\r");
    first.stats.truncate(1);
    first.tiles[4][4] = Tile::default();
    first.tiles[0][0] = Tile::default();
    first.stats[0].x = 59;
    first.stats[0].y = 5;
    first.tiles[4][58] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    first.info.neighbor_boards[3] = neighbor;
    let mut duplicator = empty_stat(60, 5);
    duplicator.cycle = 1;
    duplicator.p1 = 5;
    duplicator.step_x = 1;
    first.stats.push(duplicator);
    first.tiles[4][59] = Tile {
        element: E_DUPLICATOR,
        color: 0x0F,
    };

    let mut second = board_with_object("@Second\r#END\r");
    second.stats.truncate(1);
    second.tiles[4][4] = Tile::default();
    second.tiles[0][0] = Tile::default();
    second.stats[0].x = 1;
    second.stats[0].y = 5;
    second.tiles[4][0] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    if entry.element != E_PLAYER {
        second.tiles[4][0] = entry;
    }
    // The reference's `with Board.Stats[statId] do` still targets this index
    // after `BoardChange`, so the duplicator mutates the neighbor's stat.
    let mut neighbor_stat = empty_stat(10, 10);
    neighbor_stat.cycle = 1;
    neighbor_stat.p2 = 1;
    second.stats.push(neighbor_stat);

    let mut engine = Engine::from_board(first, empty_info());
    engine.boards.push(second);
    engine
}

fn timed_engine(time_limit_sec: i16) -> Engine {
    let mut board = board_with_object("@Mover\r#END\r");
    board.info.time_limit_sec = time_limit_sec;
    Engine::from_board(board, empty_info())
}

mod draw_sites;
mod misc;
mod movement;
mod oop_tiles;
mod rng;
mod round9;
mod screen_buffer;
mod sidebar;
mod snapshots;
mod sound_debug;
mod stat_lifecycle;
mod state;
mod time_clones;
