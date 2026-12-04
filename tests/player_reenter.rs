//! Reference-cited tests for the player re-enter continuation gate and
//! coordinate (`docs/spec/mutation-triage.md`). Expectations come from
//! `ElementPlayerTick` (`SRC/ELEMENTS.PAS:1387-1401`) and `DamageStat`
//! (`SRC/GAME.PAS:1179-1192`).

use zzt_port::engine::{E_BEAR, E_EMPTY, E_FAKE, E_PASSAGE, E_PLAYER, Engine, PlayerMove};
use zzt_port::world::Tile;

mod common;
use common::{add_stat, board_with_player, set_tile, stat, world_info};

// Reference: when the player moves into a damaging tile and the board sets
// `ReenterWhenZapped`, `DamageStat` clears the old tile, moves stat 0's `X`/`Y`
// to `StartPlayerX`/`StartPlayerY` without writing `E_PLAYER` at start
// (`SRC/GAME.PAS:1179-1192`, R12-M1), and sets `GamePaused`.
// The same `ElementPlayerTick` movement branch then retries the original input
// delta when `(InputDeltaX <> 0) or (InputDeltaY <> 0)`
// (`SRC/ELEMENTS.PAS:1393`) and calls `MoveStat(0, X + InputDeltaX, Y + InputDeltaY)`
// (`:1400`), copying the start tile's real element (`E_EMPTY`) to `(5, 6)`.
#[test]
fn reenter_continues_a_vertical_move_from_the_start() {
    let mut board = board_with_player(1, 1);
    board.info.reenter_when_zapped = true;
    board.info.start_player_x = 5;
    board.info.start_player_y = 5;
    add_stat(&mut board, 1, 2, E_BEAR, stat(1, 2, 3, 8, 0));
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(0, 1), PlayerMove::Moved);
    assert_eq!(engine.info().health, 90);
    assert_eq!(engine.player_position(), (5, 6));
    assert_eq!(engine.tile(5, 6).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
}

// Reference: `SRC/GAME.PAS:1182-1192`, `1548-1559` (R12-M1): when zapped by a
// monster on a board with `ReenterWhenZapped`, DOS leaves a passage (or empty)
// start tile intact, and the first unpause move takes the raw branch without
// planting stat 0's old `Under` (`E_FAKE`) at `StartPlayer`.
#[test]
fn reenter_preserves_passage_start_and_unpauses_via_raw_branch_r12_m1() {
    let mut board = board_with_player(2, 5);
    board.info.reenter_when_zapped = true;
    board.info.start_player_x = 10;
    board.info.start_player_y = 5;
    // Player currently stands on `E_FAKE` under-tile.
    board.stats[0].under = Tile {
        element: E_FAKE,
        color: 0x0E,
    };
    // Start cell holds a passage tile (e.g., after passage entry).
    set_tile(&mut board, 10, 5, E_PASSAGE, 0x2F);
    // Bear at (3, 5) attacks player on tick.
    add_stat(&mut board, 3, 5, E_BEAR, stat(3, 5, 1, 8, 0));

    let mut engine = Engine::from_board(board, world_info());
    engine.tick().expect("bear attack tick");
    assert_eq!(engine.player_position(), (10, 5));
    assert_eq!(
        engine.tile(10, 5).unwrap().element,
        E_PASSAGE,
        "re-enter must not overwrite passage start tile with E_PLAYER (R12-M1)"
    );
    assert_eq!(engine.tile(2, 5).unwrap().element, E_EMPTY);

    // Unpause move east takes raw branch: leaves E_PASSAGE intact (does NOT
    // plant old Under E_FAKE at (10, 5)) and writes E_PLAYER at (11, 5).
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.player_position(), (11, 5));
    assert_eq!(engine.tile(10, 5).unwrap().element, E_PASSAGE);
    assert_eq!(engine.tile(11, 5).unwrap().element, E_PLAYER);
}

// Reference: `SRC/ELEMENTS.PAS:1475-1478` (R12-L8b): energizer expiry writes
// `ElementDefs[E_PLAYER].Color` (`$1F`) onto `Board.Tiles[X][Y]` without
// checking `Element = E_PLAYER` (e.g. when stat 0 sits on a destination
// passage tile).
#[test]
fn energizer_expiry_recolors_non_player_tile_under_stat_zero_r12_l8b() {
    let mut board = board_with_player(5, 5);
    // Stat 0 sits on a green passage tile (`0x2F`), as after passage teleport.
    set_tile(&mut board, 5, 5, E_PASSAGE, 0x2F);
    let mut info = world_info();
    info.energizer_ticks = 1;
    let mut engine = Engine::from_board(board, info);

    engine.tick().expect("energizer expiry tick");
    assert_eq!(engine.info().energizer_ticks, 0);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_PASSAGE);
    assert_eq!(
        engine.tile(5, 5).unwrap().color,
        0x1F,
        "energizer expiry must recolor the tile at stat 0's X/Y to 0x1F even when not E_PLAYER (R12-L8b)"
    );
}
