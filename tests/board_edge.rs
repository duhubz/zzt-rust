//! Board-edge direction selection and cross-axis entry coordinates.
//!
//! Reference: `ElementBoardEdgeTouch` (`SRC/ELEMENTS.PAS:1214-1258`). The
//! neighbor is chosen from the player's delta: `deltaY = -1` -> neighbor 0,
//! `deltaY = 1` -> neighbor 1, `deltaX = -1` -> neighbor 2, otherwise neighbor
//! 3 (`:1222-1233`). A vertical delta keeps `entryX` at stat 0's X and sets
//! `entryY` to `BOARD_HEIGHT` for an up move or `1` for a down move
//! (`:1220-1227`). The player then moves onto the walkable entry tile
//! (`:1244-1253`).

use zzt_port::engine::{E_BOARD_EDGE, E_EMPTY, E_PLAYER, E_SCROLL, Engine, PlayerMove};
use zzt_port::world::{Board, Stat, Tile, World};

mod common;
use common::{empty_board, set_tile, world_info};

fn player_board(x: u8, y: u8) -> Board {
    let mut board = empty_board("First");
    board.stats[0].x = x;
    board.stats[0].y = y;
    set_tile(&mut board, x, y, E_PLAYER, 0x1F);
    board
}

fn neighbor_board(name: &str) -> Board {
    let mut board = empty_board(name);
    board.stats[0].x = 5;
    board.stats[0].y = 5;
    set_tile(&mut board, 5, 5, E_PLAYER, 0x1F);
    board
}

// Reference: an up move selects neighbor 0 and enters at
// `(Board.Stats[0].X, BOARD_HEIGHT)` (`SRC/ELEMENTS.PAS:1222-1224`). The
// player's column (30) is deliberately not the left/right fallback (1) so the
// cross-axis `entryX` branch is observable.
#[test]
fn vertical_up_board_edge_uses_neighbor_zero_and_keeps_the_player_column() {
    let mut first = player_board(30, 1);
    first.info.neighbor_boards[0] = 1;
    first.info.neighbor_boards[1] = 2;

    let world = World {
        info: world_info(),
        boards: vec![first, neighbor_board("Up"), neighbor_board("Down")],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).unwrap();

    assert_eq!(engine.move_player(0, -1), PlayerMove::Moved);
    assert_eq!(engine.info().current_board, 1);
    assert_eq!(engine.player_position(), (30, 25));
    assert_eq!(engine.tile(30, 25).unwrap().element, E_PLAYER);
    assert_eq!(engine.board().name.as_bytes(), b"Up");
}

// Reference: a down move selects neighbor 1 and enters at
// `(Board.Stats[0].X, 1)` (`SRC/ELEMENTS.PAS:1225-1227`). The player's column
// (30) pins the `deltaY` branch that keeps `entryX` instead of the fallback 1.
#[test]
fn vertical_down_board_edge_uses_neighbor_one_and_keeps_the_player_column() {
    let mut first = player_board(30, 25);
    first.info.neighbor_boards[0] = 1;
    first.info.neighbor_boards[1] = 2;

    let world = World {
        info: world_info(),
        boards: vec![first, neighbor_board("Up"), neighbor_board("Down")],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).unwrap();

    assert_eq!(engine.move_player(0, 1), PlayerMove::Moved);
    assert_eq!(engine.info().current_board, 2);
    assert_eq!(engine.player_position(), (30, 1));
    assert_eq!(engine.tile(30, 1).unwrap().element, E_PLAYER);
    assert_eq!(engine.board().name.as_bytes(), b"Down");
}

// Reference: `SRC/ELEMENTS.PAS:1021-1040`, `1239-1256` (R12-M2): when a
// neighbor board's edge-entry tile holds a multi-line scroll, the neighbor
// board stays active while the window is open, `!link` resolves on the
// neighbor board, closing removes the scroll on the neighbor board, and the
// player enters at `(entryX, entryY)`.
#[test]
fn board_edge_entry_multiline_scroll_stays_on_neighbor_and_enters_on_close_r12_m2() {
    let mut first = player_board(60, 10);
    first.info.neighbor_boards[3] = 1; // east -> board 1

    let mut second = neighbor_board("East");
    set_tile(&mut second, 1, 10, E_SCROLL, 0x0F);
    second.stats.push(Stat {
        x: 1,
        y: 10,
        step_x: 0,
        step_y: 0,
        cycle: 1,
        p1: 0,
        p2: 0,
        p3: 0,
        follower: -1,
        leader: -1,
        under: Tile {
            element: E_EMPTY,
            color: 0,
        },
        data_pointer: [0; 4],
        data_pos: 0,
        data: b"Welcome!\r!go;Continue\r#end\r:go\r#set entered_east\r".to_vec(),
        shared_from: None,
        unk1: [0; 4],
        unk2: [0; 4],
    });

    let world = World {
        info: world_info(),
        boards: vec![first, second],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).unwrap();

    // Stepping east opens the scroll window ON board 1 (do NOT bounce back to board 0).
    let _ = engine.move_player(1, 0);
    assert_eq!(
        engine.info().current_board,
        1,
        "neighbor board must remain active while entry-tile scroll window is open (R12-M2)"
    );
    assert!(engine.text_window().is_some());

    // Activating the `!go` link resolves on board 1, removes the scroll, and enters `(1, 10)`.
    assert!(engine.send_text_window_link("go"));
    assert!(engine.text_window().is_none());
    assert!(engine.flag_set("ENTERED_EAST"));
    assert_eq!(engine.info().current_board, 1);
    assert_eq!(engine.player_position(), (1, 10));
    assert_eq!(engine.tile(1, 10).unwrap().element, E_PLAYER);
    assert_eq!(
        engine.board().stats.len(),
        1,
        "entry scroll must be removed on neighbor board"
    );
}

// Reference: `SRC/ELEMENTS.PAS:1239-1256` (R12-L8a, DIV-246): an interior
// `E_BOARD_EDGE` at a neighbor board's entry tile recursively chains to the
// next neighbor, while cyclic interior edges terminate safely at the hop cap.
#[test]
fn interior_board_edge_chains_a_to_b_to_c_and_guards_cycles_r12_l8a() {
    // Chain: A (east -> B) -> B has interior E_BOARD_EDGE at (1, 10) and east -> C -> C walkable.
    let mut a = player_board(60, 10);
    a.info.neighbor_boards[3] = 1;
    let mut b = neighbor_board("B");
    b.info.neighbor_boards[3] = 2;
    set_tile(&mut b, 1, 10, E_BOARD_EDGE, 0x00);
    let c = neighbor_board("C");

    let world = World {
        info: world_info(),
        boards: vec![a, b, c],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).unwrap();
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().current_board, 2);
    assert_eq!(engine.board().name.as_bytes(), b"C");
    assert_eq!(engine.player_position(), (1, 10));

    // Cycle: Start (east -> Loop1), Loop1 (east -> Loop2), Loop2 (east -> Loop1)
    // with interior E_BOARD_EDGE on both entry tiles terminates safely (DIV-246).
    let mut start = player_board(60, 10);
    start.info.neighbor_boards[3] = 1;
    let mut loop1 = neighbor_board("Loop1");
    loop1.info.neighbor_boards[3] = 2;
    set_tile(&mut loop1, 1, 10, E_BOARD_EDGE, 0x00);
    set_tile(&mut loop1, 1, 5, E_BOARD_EDGE, 0x00);
    let mut loop2 = neighbor_board("Loop2");
    loop2.info.neighbor_boards[3] = 1;
    set_tile(&mut loop2, 1, 5, E_BOARD_EDGE, 0x00);
    set_tile(&mut loop2, 1, 10, E_BOARD_EDGE, 0x00);

    let cyclic_world = World {
        info: world_info(),
        boards: vec![start, loop1, loop2],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&cyclic_world).unwrap();
    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_eq!(
        engine.info().current_board,
        0,
        "cyclic interior E_BOARD_EDGE chain must terminate safely and revert to start board (DIV-246)"
    );
}
