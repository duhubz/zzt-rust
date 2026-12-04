// Reference-cited tests for the conveyor REAL GAP groups in
// `docs/spec/mutation-triage.md`. Expectations come from `ElementConveyorTick`
// (`reference/reconstruction-of-zzt/SRC/ELEMENTS.PAS:447-510`) and its CW/CCW
// callers (`SRC/ELEMENTS.PAS:521-527`, `:538-544`), with the diagonal tables
// `DiagonalDeltaX`/`DiagonalDeltaY` at `SRC/GAME.PAS:95-96`. The element
// metadata is registered at `SRC/ELEMENTS.PAS:1792-1809`; `E_BOULDER` keeps
// the `InitElementDefs` default `Cycle = -1` (`SRC/ELEMENTS.PAS:1532`) and
// `E_PLAYER` has `Cycle = 1` plus
// `Pushable = true` (`SRC/ELEMENTS.PAS:1583`). Every tick is bounded because
// the scan and move loops must terminate at `iMax` (`SRC/ELEMENTS.PAS:476`,
// `:509`).

use zzt_port::engine::{
    E_BEAR, E_BOULDER, E_CONVEYOR_CCW, E_CONVEYOR_CW, E_EMPTY, E_LION, E_PLAYER, E_SOLID, Engine,
};
use zzt_port::world::Board;

mod common;
use common::{add_stat, board_with_player, set_tile, stat, tick_stat_bounded, world_info};

fn add_conveyor(board: &mut Board, x: u8, y: u8, element: u8, cycle: i16) {
    add_stat(board, x, y, element, stat(x, y, cycle, 0, 0));
}

// Reference: `DiagonalDeltaX[7] = -1` (SRC/GAME.PAS:95), so index 7 is the tile
// left of the conveyor. With CW `direction = 1` the move target is
// `(i - direction + 8) mod 8` (SRC/ELEMENTS.PAS:483-484), so index 6 (up-left)
// moves to index 5 (down) and index 7 (left) moves to index 6. The empty tile
// at index 0 rotates into index 7 first, clearing the left tile
// (SRC/ELEMENTS.PAS:481-489).
#[test]
fn conveyor_clockwise_reads_the_left_neighbor() {
    let mut board = board_with_player(1, 1);
    add_conveyor(&mut board, 5, 5, E_CONVEYOR_CW, 3);
    set_tile(&mut board, 4, 4, E_BOULDER, 0x0E);
    set_tile(&mut board, 4, 5, E_BOULDER, 0x0E);
    let engine = Engine::from_board(board, world_info());

    let engine = tick_stat_bounded(engine, 1);

    assert_eq!(engine.tile(5, 4).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(4, 4).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(4, 5).unwrap().element, E_EMPTY);
}

// Reference: for `direction <> 1` the loops start at `iMin = 7` and stop when
// `i = iMax = -1`, visiting indices 7..0 (SRC/ELEMENTS.PAS:460-463, :476,
// :509). Index 0 is the down-left diagonal `(-1, 1)` (SRC/GAME.PAS:95-96), and
// its move target for CCW is `(i + 1) mod 8`, index 1 (down). Index 2 moves to
// index 3 (right), then the empty tile at index 1 rotates into index 2 and
// clears it. Setting `iMax = 1` stops the loop before indices 1 and 0, leaving
// the index-0 boulder in place and the index-2 source uncleared.
#[test]
fn conveyor_counter_clockwise_includes_the_down_left_index() {
    let mut board = board_with_player(1, 1);
    add_conveyor(&mut board, 5, 5, E_CONVEYOR_CCW, 2);
    set_tile(&mut board, 4, 6, E_BOULDER, 0x0E);
    set_tile(&mut board, 6, 6, E_BOULDER, 0x0E);
    let engine = Engine::from_board(board, world_info());

    let engine = tick_stat_bounded(engine, 1);

    assert_eq!(engine.tile(4, 6).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(5, 6).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(6, 6).unwrap().element, E_EMPTY);
}

// Reference: the scan phase sets `canMove := false` for a non-empty,
// non-pushable tile (SRC/ELEMENTS.PAS:470-473). The solid at index 7 (left)
// leaves the scan's final `canMove` false, so the boulder at index 0 (the first
// move-phase tile) is not moved (SRC/ELEMENTS.PAS:481). Replacing `=` with
// `<>` treats every non-empty tile as empty and moves the boulder into the
// solid tile.
#[test]
fn conveyor_scan_stops_on_a_non_pushable_last_tile() {
    let mut board = board_with_player(1, 1);
    add_conveyor(&mut board, 5, 5, E_CONVEYOR_CW, 3);
    set_tile(&mut board, 4, 6, E_BOULDER, 0x0E);
    set_tile(&mut board, 4, 5, E_SOLID, 0x0F);
    let engine = Engine::from_board(board, world_info());

    let engine = tick_stat_bounded(engine, 1);

    assert_eq!(engine.tile(4, 6).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(4, 5).unwrap().element, E_SOLID);
}

// Reference: a pushable tile leaves `canMove` unchanged in the scan phase
// (SRC/ELEMENTS.PAS:470-473). The last CW scan index is 7 (left); with a boulder
// there the scan's final value stays true from the empty tile at index 6, so
// the move loop starts unblocked and the boulder at index 0 moves to index 7
// (SRC/ELEMENTS.PAS:483-484). The empty tile at index 1 then rotates into index
// 0 and clears the source there (SRC/ELEMENTS.PAS:481-489); index 7 is already
// empty from the index-0 rotation. Deleting the negation in the pushable test
// clears `canMove` at the last scan tile and leaves the index-0 boulder in
// place.
#[test]
fn conveyor_scan_leaves_a_pushable_last_tile_unblocked() {
    let mut board = board_with_player(1, 1);
    add_conveyor(&mut board, 5, 5, E_CONVEYOR_CW, 3);
    set_tile(&mut board, 4, 6, E_BOULDER, 0x0E);
    set_tile(&mut board, 4, 5, E_BOULDER, 0x0E);
    let engine = Engine::from_board(board, world_info());

    let engine = tick_stat_bounded(engine, 1);

    assert_eq!(engine.tile(4, 6).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(4, 5).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(4, 4).unwrap().element, E_BOULDER);
}

// Reference: the `Cycle > -1` branch calls `MoveStat` (SRC/ELEMENTS.PAS:485-491).
// The player is pushable with `Cycle = 1` (SRC/ELEMENTS.PAS:1583), so a player
// on index 5 rides the CW conveyor to index 4 (up-right). Empty tiles are also
// pushable (SRC/ELEMENTS.PAS:1551), so the move loop stays unblocked through
// index 5. Changing the threshold to `> 1` takes the copy-only branch and
// leaves the player stat behind.
#[test]
fn conveyor_moves_a_cycle_one_stat() {
    let mut board = board_with_player(5, 4);
    // The fixture places a message-timer tile at the player position; replace
    // it so the conveyor sees an `E_PLAYER` tile (SRC/ELEMENTS.PAS:485-491).
    set_tile(&mut board, 5, 4, E_PLAYER, 0x1F);
    add_conveyor(&mut board, 5, 5, E_CONVEYOR_CW, 3);
    set_tile(&mut board, 4, 6, E_BOULDER, 0x0E);
    let engine = Engine::from_board(board, world_info());

    let engine = tick_stat_bounded(engine, 1);

    assert_eq!(engine.player_position(), (6, 4));
    assert_eq!(engine.tile(6, 4).unwrap().element, E_PLAYER);
    assert_eq!(engine.tile(5, 4).unwrap().element, E_EMPTY);
}

// Reference: after moving the tile at index `i`, the source element is cleared
// only when `tiles[(i + direction + 8) mod 8]` is not pushable
// (SRC/ELEMENTS.PAS:496-499). With boulders at indices 0, 1, and 2 and a solid
// at index 3, the source at index 2 is cleared because index 3 is not pushable;
// the boulders at indices 0 and 1 keep their sources because indices 1 and 2
// are pushable. Index 7 receives the index-0 boulder. The `mod 8`, `+`, and
// negation mutants probe index 1, 7, or 2 instead and keep the index-2 boulder.
#[test]
fn conveyor_clears_the_source_only_when_the_next_tile_is_not_pushable() {
    let mut board = board_with_player(1, 1);
    add_conveyor(&mut board, 5, 5, E_CONVEYOR_CW, 3);
    set_tile(&mut board, 4, 6, E_BOULDER, 0x0E);
    set_tile(&mut board, 5, 6, E_BOULDER, 0x0E);
    set_tile(&mut board, 6, 6, E_BOULDER, 0x0E);
    set_tile(&mut board, 6, 5, E_SOLID, 0x0F);
    let engine = Engine::from_board(board, world_info());

    let engine = tick_stat_bounded(engine, 1);

    assert_eq!(engine.tile(4, 5).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(4, 6).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(5, 6).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(6, 6).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_SOLID);
}

// Reference: the move phase repeats the `canMove` update
// (SRC/ELEMENTS.PAS:503-506). A solid at index 0 clears `canMove`, so the
// boulders at indices 1 and 2 are not moved. Replacing `=` with `<>` treats
// the non-empty boulder at index 1 as empty, re-enables movement, and moves the
// index-2 boulder into index 1, clearing its source.
#[test]
fn conveyor_move_phase_does_not_move_past_a_wall() {
    let mut board = board_with_player(1, 1);
    add_conveyor(&mut board, 5, 5, E_CONVEYOR_CW, 3);
    set_tile(&mut board, 4, 6, E_SOLID, 0x0F);
    set_tile(&mut board, 5, 6, E_BOULDER, 0x0E);
    set_tile(&mut board, 6, 6, E_BOULDER, 0x0E);
    let engine = Engine::from_board(board, world_info());

    let engine = tick_stat_bounded(engine, 1);

    assert_eq!(engine.tile(4, 6).unwrap().element, E_SOLID);
    assert_eq!(engine.tile(5, 6).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(6, 6).unwrap().element, E_BOULDER);
}

// Reference: `ElementConveyorTick` calls `MoveStat` for a pushable whose
// element default cycle is not -1, but for a cycle-less pushable it moves only
// the tile (`SRC/ELEMENTS.PAS:485-495`). A bear at the northeast ring index (4)
// moves to east (3) with its stat; a boulder at north (5) moves its tile to
// northeast (4) while its stat stays at north. This is the conveyor
// stat-dissociation bug the wiki `Conveyor` page describes (the more severe
// "stat swap" needs stacked stats).
#[test]
fn conveyor_moves_stat_backed_pushables_and_leaves_cycleless_stats_behind() {
    let mut board = board_with_player(10, 10);
    add_conveyor(&mut board, 5, 5, E_CONVEYOR_CW, 3);
    let bear = stat(6, 4, 1, 7, 0);
    add_stat(&mut board, 6, 4, E_BEAR, bear);
    // A cycle-less boulder normally has no stat; the explicit stat lets the
    // test prove the conveyor's tile branch leaves it behind.
    let boulder = stat(5, 4, 1, 3, 0);
    add_stat(&mut board, 5, 4, E_BOULDER, boulder);
    let engine = Engine::from_board(board, world_info());

    let engine = tick_stat_bounded(engine, 1);

    assert_eq!(engine.tile(6, 5).unwrap().element, E_BEAR);
    assert_eq!(engine.tile(6, 4).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(5, 4).unwrap().element, E_EMPTY);
    let bear_stat = engine
        .board()
        .stats
        .iter()
        .find(|stat| stat.x == 6 && stat.y == 5)
        .expect("bear stat at east");
    assert_eq!(bear_stat.p1, 7, "the stat-backed bear moves with its tile");
    // `E_BOULDER` keeps the `InitElementDefs` cycle -1 default
    // (`SRC/ELEMENTS.PAS:1532`), so the tile branch
    // moves the tile but leaves the boulder's stat at its old position.
    let boulder_stat = engine
        .board()
        .stats
        .iter()
        .find(|stat| stat.x == 5 && stat.y == 4)
        .expect("the cycle-less boulder stat stays at north");
    assert_eq!(boulder_stat.p1, 3, "the boulder stat is dissociated");
    assert!(
        engine
            .board()
            .stats
            .iter()
            .all(|stat| !(stat.x == 6 && stat.y == 4)),
        "the moved boulder tile has no stat"
    );
}

// Round 0 audit A3. Reference: for a cycling pushable, `ElementConveyorTick`
// saves the live source tile, writes the first-pass snapshot back to the source,
// clears the target element, runs `MoveStat`, then restores the saved source tile
// (`SRC/ELEMENTS.PAS:485-491`). The snapshot write matters when an earlier slot
// already overwrote the source cell: a boulder at ring slot 0 moves to slot 7
// before the lion at slot 7 is processed, so the lion must still move as a lion.
// The port skips the snapshot write (`src/engine/mod.rs:2952-2974`), so
// `move_stat` copies the live boulder into slot 6 and the lion becomes a boulder.
#[test]
fn conveyor_clockwise_moves_the_lion_as_a_lion_after_a_slot0_boulder() {
    let mut board = board_with_player(10, 10);
    add_conveyor(&mut board, 5, 5, E_CONVEYOR_CW, 1);
    // Ring slot 0 (down-left) holds a cycle-less boulder; ring slot 7 (left)
    // holds a cycle-2 lion. CW moves slot 0 to slot 7 and slot 7 to slot 6.
    set_tile(&mut board, 4, 6, E_BOULDER, 0x0E);
    let lion = stat(4, 5, 2, 0, 0);
    add_stat(&mut board, 4, 5, E_LION, lion);
    let engine = Engine::from_board(board, world_info());

    let engine = tick_stat_bounded(engine, 1);

    let lion_stat = engine
        .board()
        .stats
        .iter()
        .find(|stat| stat.x == 4 && stat.y == 4)
        .expect("the lion stat moves to ring slot 6");
    assert_eq!(lion_stat.cycle, 2);

    assert_eq!(engine.tile(4, 4).unwrap().element, E_LION);
    assert_eq!(engine.tile(4, 5).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(4, 6).unwrap().element, E_EMPTY);
}
