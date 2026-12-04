//! `BoardOpen` out-of-range clamp.
//!
//! Reference: `BoardOpen` clamps `boardId > World.BoardCount` to
//! `World.Info.CurrentBoard` and reopens that board (`SRC/GAME.PAS:222-223`).
//! `ElementBoardEdgeTouch` passes the neighbor id to `BoardChange`
//! (`SRC/ELEMENTS.PAS:1235-1236`), and `BoardPassageTeleport` passes the
//! passage stat's `P3` (`SRC/GAME.PAS:1331`). A malformed id therefore saves and
//! reopens the current board rather than refusing the transition.

use zzt_port::engine::{E_PASSAGE, E_PLAYER, Engine, PlayerMove};
use zzt_port::world::{Board, World};

mod common;
use common::{add_stat, empty_board, set_tile, stat, world_info};

fn player_board(name: &str, x: u8, y: u8) -> Board {
    let mut board = empty_board(name);
    board.stats[0].x = x;
    board.stats[0].y = y;
    set_tile(&mut board, x, y, E_PLAYER, 0x1F);
    board
}

// Reference: `BoardChange(Board.Info.NeighborBoards[neighborId])` reaches
// `BoardOpen`, which clamps the id to `World.Info.CurrentBoard` when it exceeds
// `World.BoardCount` (`SRC/ELEMENTS.PAS:1235-1236`, `SRC/GAME.PAS:222-223`).
// The reopened current board's entry tile is walkable, so the player steps onto
// it and the move succeeds (`SRC/ELEMENTS.PAS:1244-1253`).
#[test]
fn board_edge_out_of_range_neighbor_reopens_the_current_board() {
    let mut first = player_board("First", 30, 25);
    first.info.neighbor_boards[1] = 200;

    let world = World {
        info: world_info(),
        boards: vec![first, player_board("Second", 5, 5)],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).unwrap();

    assert_eq!(engine.move_player(0, 1), PlayerMove::Moved);
    assert_eq!(engine.info().current_board, 0);
    assert_eq!(engine.board().name.as_bytes(), b"First");
    assert_eq!(engine.player_position(), (30, 1));
    assert_eq!(engine.tile(30, 1).unwrap().element, E_PLAYER);
}

// Reference: `BoardPassageTeleport` calls
// `BoardChange(Board.Stats[GetStatIdAt(x, y)].P3)` (`SRC/GAME.PAS:1331`); an
// out-of-range `P3` is clamped to the current board by `BoardOpen`
// (`SRC/GAME.PAS:222-223`). The teleport then searches the reopened board for a
// passage of the same color and moves stat 0 onto it (`SRC/GAME.PAS:1333-1346`).
#[test]
fn passage_out_of_range_target_reopens_the_current_board() {
    let mut first = player_board("First", 4, 5);
    let mut passage = stat(5, 5, 0, 2, 0);
    passage.p3 = 200;
    add_stat(&mut first, 5, 5, E_PASSAGE, passage);

    let world = World {
        info: world_info(),
        boards: vec![first, player_board("Second", 10, 10)],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).unwrap();

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().current_board, 0);
    assert_eq!(engine.board().name.as_bytes(), b"First");
    assert_eq!(engine.player_position(), (5, 5));
}
