//! Reference-cited tests for the pushable-tile recursion chain
//! (`ElementPushablePush`, `SRC/ELEMENTS.PAS:894-917`).

use zzt_port::engine::{E_BOULDER, E_PLAYER, Engine, PlayerMove};
use zzt_port::world::WorldInfo;

mod common;
use common::{add_stat, board_with_player, stat};

fn world_info() -> WorldInfo {
    common::world_info_with("Push Chain", 0)
}

// Reference: `ElementPushablePush` recurses into the forward tile only when it
// is not empty (`SRC/ELEMENTS.PAS:904`), then moves the pushed tile once the
// forward tile is walkable (`:914-915`). Two adjacent boulders therefore move
// as a chain: the rear boulder is pushed into the tile vacated by the front
// boulder, and the player advances into the rear boulder's old tile.
#[test]
fn player_push_moves_two_adjacent_boulders_as_a_chain() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 2, 1, E_BOULDER, stat(2, 1, 0, 0, 0));
    add_stat(&mut board, 3, 1, E_BOULDER, stat(3, 1, 0, 0, 0));
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);

    // The front boulder moves first (3 -> 4), then the rear boulder (2 -> 3),
    // then the player (1 -> 2). The `!= -> ==` mutant never recurses, so the
    // rear boulder stays at (2, 1) and the player is blocked.
    assert_eq!(engine.player_position(), (2, 1));
    assert_eq!(engine.tile(2, 1).unwrap().element, E_PLAYER);
    assert_eq!(engine.tile(3, 1).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(4, 1).unwrap().element, E_BOULDER);
    assert_eq!(engine.object(1).unwrap().x, 3);
    assert_eq!(engine.object(1).unwrap().y, 1);
    assert_eq!(engine.object(2).unwrap().x, 4);
    assert_eq!(engine.object(2).unwrap().y, 1);
}
