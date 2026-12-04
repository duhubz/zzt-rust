// Reference-cited tests for the transporter REAL GAP groups in
// `docs/spec/mutation-triage.md`. Expectations come from
// `ElementTransporterMove` (`reference/reconstruction-of-zzt/SRC/ELEMENTS.PAS:596-644`),
// its touch caller `ElementTransporterTouch` (`SRC/ELEMENTS.PAS:646-651`), and
// the pushed-tile caller `ElementPushablePush` (`SRC/ELEMENTS.PAS:902-903`).
// The lookup stat is the transporter one step ahead of the pusher (`:604`) and
// the scan walks toward `E_BOARD_EDGE` (`:611-637`); a found destination moves
// the pusher and queues the transporter cue (`:638-640`), while the `newX = -1`
// sentinel (`:608`, `:628`) means no move and no sound. The scan is bounded
// because the reference always advances by one tile and terminates at the edge
// (`:612-613`).

use zzt_port::engine::{E_BOULDER, E_EMPTY, E_PLAYER, E_SOLID, E_TRANSPORTER, Engine};

mod common;
use common::{add_stat, board_with_player, move_player_bounded, set_tile, stat, world_info};

/// `tests/common::board_with_player` places a message-timer tile at the player
/// position. The reference player tile is `E_PLAYER` (`SRC/GAMEVARS.PAS:222`),
/// which `ElementMove`/`MoveStat` carry when the player is transported
/// (`SRC/ELEMENTS.PAS:882-891`).
fn player_board(x: u8, y: u8) -> zzt_port::world::Board {
    let mut board = board_with_player(x, y);
    set_tile(&mut board, x, y, E_PLAYER, 0x1F);
    board
}

fn add_transporter(board: &mut zzt_port::world::Board, x: u8, y: u8, step_x: i16, step_y: i16) {
    let mut transporter = stat(x, y, 2, 0, 0);
    transporter.step_x = step_x;
    transporter.step_y = step_y;
    add_stat(board, x, y, E_TRANSPORTER, transporter);
}

// Reference: `ElementPushablePush` passes the pushed tile's own coordinates to
// `ElementTransporterMove` (`SRC/ELEMENTS.PAS:902-903`), which resolves the
// transporter at `(x + deltaX, y + deltaY)` (`:604`) and scans from that stat's
// position (`:606-613`). A vertical push up moves the boulder from the tile
// above the player through the transporter to the first walkable tile beyond it
// (`:623-626`), while the transporter stays in place.
#[test]
fn transporter_moves_a_vertically_pushed_boulder_through_the_transporter() {
    let mut board = player_board(10, 12);
    add_stat(&mut board, 10, 11, E_BOULDER, stat(10, 11, 0, 0, 0));
    add_transporter(&mut board, 10, 10, 0, -1);
    let engine = Engine::from_board(board, world_info());

    let (_, engine) = move_player_bounded(engine, 0, -1);

    assert_eq!(engine.player_position(), (10, 11));
    assert_eq!(engine.tile(10, 9).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(10, 10).unwrap().element, E_TRANSPORTER);
    assert_eq!(engine.tile(10, 11).unwrap().element, E_PLAYER);
    assert_eq!(engine.tile(10, 12).unwrap().element, E_EMPTY);
}

// Reference: `ElementTransporterTouch` calls
// `ElementTransporterMove(x - deltaX, y - deltaY, deltaX, deltaY)`
// (`SRC/ELEMENTS.PAS:646-651`), so the lookup is the transporter under the
// player's target tile. With `deltaY = -1` the vertical lookup at `:604` must
// be `y + deltaY`; a vertical player move lands on the first walkable tile past
// the transporter (`:623-626`) and then the touch zeroes the delta (`:649-650`).
#[test]
fn transporter_moves_a_vertical_player_through_the_transporter() {
    let mut board = player_board(10, 11);
    add_transporter(&mut board, 10, 10, 0, -1);
    let engine = Engine::from_board(board, world_info());

    let (_, engine) = move_player_bounded(engine, 0, -1);

    assert_eq!(engine.player_position(), (10, 9));
    assert_eq!(engine.tile(10, 9).unwrap().element, E_PLAYER);
    assert_eq!(engine.tile(10, 10).unwrap().element, E_TRANSPORTER);
    assert_eq!(engine.tile(10, 11).unwrap().element, E_EMPTY);
}

// Reference: the scan advances `iy := iy + deltaY` (`SRC/ELEMENTS.PAS:613`).
// A blocked first tile sets `newX := -1` (`:628`), but an opposing transporter
// whose step is `-deltaX`/`-deltaY` re-enables the search (`:631-635`). For a
// vertical transport the second transporter must face back with `StepY = 1`,
// and the walk then finds the empty tile at `(10, 7)`.
#[test]
fn transporter_chains_through_a_vertically_opposed_transporter() {
    let mut board = player_board(10, 11);
    add_transporter(&mut board, 10, 10, 0, -1);
    set_tile(&mut board, 10, 9, E_SOLID, 0x0E);
    add_transporter(&mut board, 10, 8, 0, 1);
    let engine = Engine::from_board(board, world_info());

    let (_, engine) = move_player_bounded(engine, 0, -1);

    assert_eq!(engine.player_position(), (10, 7));
    assert_eq!(engine.tile(10, 7).unwrap().element, E_PLAYER);
    assert_eq!(engine.tile(10, 9).unwrap().element, E_SOLID);
    assert_eq!(engine.tile(10, 8).unwrap().element, E_TRANSPORTER);
}

// Reference: `newX := -1` means "no valid destination" (`SRC/ELEMENTS.PAS:608`,
// `:628`), and `SoundQueue` runs only when `newX <> -1` (`:638-640`). When the
// first tile past the transporter is `E_BOARD_EDGE` (`:615-616`), the scan
// stops before the destination branch, so the initial `newX` sentinel is never
// overwritten; the player stays put and no transporter cue is queued.
#[test]
fn transporter_queues_no_sound_when_the_first_tile_is_the_board_edge() {
    let mut board = player_board(10, 2);
    add_transporter(&mut board, 10, 1, 0, -1);
    let engine = Engine::from_board(board, world_info());

    let (_, engine) = move_player_bounded(engine, 0, -1);

    assert_eq!(engine.player_position(), (10, 2));
    assert!(engine.sounds().is_empty());
}

// Reference: a blocked non-edge tile also sets `newX := -1` (`:620-629`) and
// leaves the sentinel in place when no later walkable or opposing transporter
// appears, so no transporter cue is queued (`:638-640`).
#[test]
fn transporter_queues_no_sound_when_no_destination_is_found() {
    let mut board = player_board(10, 11);
    add_transporter(&mut board, 10, 10, 0, -1);
    set_tile(&mut board, 10, 9, E_SOLID, 0x0E);
    let engine = Engine::from_board(board, world_info());

    let (_, engine) = move_player_bounded(engine, 0, -1);

    assert_eq!(engine.player_position(), (10, 11));
    assert!(engine.sounds().is_empty());
}

// Reference: the scan advances `ix := ix + deltaX` (`SRC/ELEMENTS.PAS:612`) and
// terminates at `E_BOARD_EDGE` (`:615-616`). A horizontal player move through a
// transporter with `StepX = 1` lands on the empty tile one step past it
// (`:623-626`, `:639`). The bounded helper turns the unchanged-coordinate
// mutant into a caught failure instead of a suite timeout.
#[test]
fn transporter_moves_a_horizontal_player_through_the_transporter() {
    let mut board = player_board(10, 10);
    add_transporter(&mut board, 11, 10, 1, 0);
    let engine = Engine::from_board(board, world_info());

    let (_, engine) = move_player_bounded(engine, 1, 0);

    assert_eq!(engine.player_position(), (12, 10));
    assert_eq!(engine.tile(12, 10).unwrap().element, E_PLAYER);
    assert_eq!(engine.tile(11, 10).unwrap().element, E_TRANSPORTER);
}
