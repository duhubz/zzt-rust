// Reference-cited tests for the duplicator back-tile predicate, push direction,
// and source gate in `docs/spec/mutation-triage.md`. Expectations come from
// `ElementDuplicatorTick` (`SRC/ELEMENTS.PAS:963-1008`): the back tile is pushed
// with `-StepX, -StepY` when it is not empty (`:977-978`), and the copy is made
// only when `GetStatIdAt` returns `sourceStatId > 0` (`:981-994`). A source id
// of 0 is the player and is skipped.

use zzt_port::engine::{E_BOARD_EDGE, E_BOULDER, E_DUPLICATOR, E_EMPTY, E_PLAYER, E_SOLID, Engine};
use zzt_port::world::{Board, World};

mod common;
use common::{add_stat, board_with_player, empty_board, set_tile, stat, world_info};

/// `board_with_player` leaves element `2` (the message timer) on the player's
/// tile; the reference player tile is `E_PLAYER` (`SRC/GAMEVARS.PAS:222`), which
/// the duplicator's source gate inspects.
fn player_board(x: u8, y: u8) -> Board {
    let mut board = board_with_player(x, y);
    set_tile(&mut board, x, y, E_PLAYER, 0x1F);
    board
}

// Reference: when the back tile is not empty, `ElementDuplicatorTick` pushes it
// with `-StepX, -StepY` (`SRC/ELEMENTS.PAS:977-978`) before the copy gate at
// `:980`. A right-facing duplicator at (5, 5) pushes the boulder at its back tile
// (4, 5) one tile further left to (3, 5), which empties the back tile so the
// front wall is copied into it (`:984-993`). `!= -> ==` drops the push, and
// deleting the `-` on `StepX` pushes the boulder into the duplicator's own tile
// instead, so both leave the boulder at (4, 5) and skip the copy.
#[test]
fn duplicator_pushes_a_horizontal_back_tile_before_copying() {
    let mut board = board_with_player(1, 1);
    // The front tile has no stat, so the copy takes the tile branch at
    // `SRC/ELEMENTS.PAS:990-994`.
    set_tile(&mut board, 6, 5, E_SOLID, 0x07);
    add_stat(&mut board, 4, 5, E_BOULDER, stat(4, 5, 0, 0, 0));
    let mut duplicator = stat(5, 5, 1, 5, 0);
    duplicator.step_x = 1;
    add_stat(&mut board, 5, 5, E_DUPLICATOR, duplicator);
    let duplicator_id = board.stats.len() - 1;
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(duplicator_id).expect("duplicator tick");

    assert_eq!(
        engine.tile(3, 5).expect("pushed boulder").element,
        E_BOULDER,
        "the back boulder must be pushed away from the duplicator"
    );
    assert_eq!(
        engine.tile(4, 5).expect("copied back tile").element,
        E_SOLID,
        "the emptied back tile must receive the front wall"
    );
    assert_eq!(
        engine.tile(5, 5).expect("duplicator tile").element,
        E_DUPLICATOR
    );
}

// Reference: the push uses `-StepY` (`SRC/ELEMENTS.PAS:978`). An up-facing
// duplicator at (5, 5) has its back tile at (5, 6); the boulder there is pushed
// one row down to (5, 7), and the front wall at (5, 4) is then copied into the
// emptied back tile (`:984-993`). Deleting the `-` pushes the boulder up into
// the duplicator's own tile, so it stays at (5, 6) and no copy happens.
#[test]
fn duplicator_pushes_a_vertical_back_tile_before_copying() {
    let mut board = board_with_player(1, 1);
    set_tile(&mut board, 5, 4, E_SOLID, 0x07);
    add_stat(&mut board, 5, 6, E_BOULDER, stat(5, 6, 0, 0, 0));
    let mut duplicator = stat(5, 5, 1, 5, 0);
    duplicator.step_y = -1;
    add_stat(&mut board, 5, 5, E_DUPLICATOR, duplicator);
    let duplicator_id = board.stats.len() - 1;
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(duplicator_id).expect("duplicator tick");

    assert_eq!(
        engine.tile(5, 7).expect("pushed boulder").element,
        E_BOULDER,
        "the back boulder must be pushed in the -StepY direction"
    );
    assert_eq!(
        engine.tile(5, 6).expect("copied back tile").element,
        E_SOLID,
        "the emptied back tile must receive the front wall"
    );
}

// Reference: `sourceStatId := GetStatIdAt(X + StepX, Y + StepY)` and the copy is
// made only `if sourceStatId > 0` (`SRC/ELEMENTS.PAS:981-982`). A source id of 0
// is the player stat (`SRC/GAME.PAS:971-984`), so the reference leaves the empty
// back tile untouched and copies nothing. `> -> >=` duplicates the player stat
// onto the back tile, changing its element to `E_PLAYER` and appending a stat.
#[test]
fn duplicator_does_not_copy_the_player_stat() {
    let mut board = player_board(6, 5);
    let mut duplicator = stat(5, 5, 1, 5, 0);
    duplicator.step_x = 1;
    add_stat(&mut board, 5, 5, E_DUPLICATOR, duplicator);
    let duplicator_id = board.stats.len() - 1;
    let mut engine = Engine::from_board(board, world_info());
    let stats_before = engine.board().stats.len();

    engine.tick_stat(duplicator_id).expect("duplicator tick");

    assert_eq!(
        engine.tile(4, 5).expect("back tile").element,
        E_EMPTY,
        "a player source id of 0 must not be copied onto the back tile"
    );
    assert_eq!(
        engine.board().stats.len(),
        stats_before,
        "no stat may be appended for a source id of 0"
    );
    assert_eq!(engine.player_position(), (6, 5));
    assert_eq!(engine.tile(6, 5).expect("player tile").element, E_PLAYER);
}

// Reference: `ElementDuplicatorTick` ends with
// `Cycle := (9 - P2) * 3` inside `with Board.Stats[statId] do`
// (`SRC/ELEMENTS.PAS:1006`). After `BoardChange` the same stat index is
// updated on the resulting board, so a player-front `E_BOARD_EDGE` touch that
// changes boards must recompute the duplicator stat's `Cycle` from the new
// board's `P2`. The port repeats the write in the board-edge branch
// (`src/engine/mod.rs:4133`). A `P2` of 4 yields `(9 - 4) * 3 = 15`; the
// `- -> +`, `* -> +`, and `* -> /` mutants yield 39, 8, and 1.
#[test]
fn duplicator_board_edge_touch_recomputes_the_cycle_from_p2() {
    let mut first = player_board(5, 3);
    let mut duplicator = stat(5, 4, 1, 5, 0);
    duplicator.step_y = 1;
    add_stat(&mut first, 5, 4, E_DUPLICATOR, duplicator);
    // The duplicator's front tile is in-grid; a copied border tile can put an
    // `E_BOARD_EDGE` here without leaving the board (`SRC/ELEMENTS.PAS:990-994`).
    set_tile(&mut first, 5, 5, E_BOARD_EDGE, 0x00);
    // A zero input delta defaults to neighbor 3 with entry `(1, Y)`
    // (`SRC/ELEMENTS.PAS:1222-1234`).
    first.info.neighbor_boards[3] = 1;

    let mut second = empty_board("Second");
    set_tile(&mut second, 1, 1, E_PLAYER, 0x1F);
    // The reference's `with Board.Stats[statId]` targets the same index after
    // the board change (`SRC/ELEMENTS.PAS:1002-1006`), so stat 1 must exist on
    // the new board with the `P2` the reset reads.
    add_stat(&mut second, 2, 2, E_SOLID, stat(2, 2, 1, 0, 4));

    let world = World {
        info: world_info(),
        boards: vec![first, second],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).expect("world");

    engine.tick_stat(1).expect("duplicator tick");

    assert_eq!(engine.info().current_board, 1);
    assert_eq!(
        engine.board().stats[1].cycle,
        (9 - 4) * 3,
        "the board-edge branch must recompute Cycle from the new board's P2"
    );
    assert_eq!(engine.board().stats[1].p1, 0);
    assert_eq!(engine.objects()[1].cycle, (9 - 4) * 3);
}

// Reference: `ElementDuplicatorTick` ends with
// `Cycle := (9 - P2) * 3` inside `with Board.Stats[statId] do`
// (`SRC/ELEMENTS.PAS:1006`), and the stat loop dispatches every stat by its
// `Cycle` (`SRC/GAME.PAS:1572`). The port keeps a runtime-object mirror, so the
// duplicator's new `Cycle` must be copied into the mirror before the next
// dispatch. A `P2` of 4 yields `(9 - 4) * 3 = 15`; if the mirror is left stale
// it still carries the pre-tick cycle and dispatches the duplicator on the old
// cycle.
#[test]
fn duplicator_tick_syncs_the_new_cycle_to_the_runtime_object() {
    let mut board = board_with_player(1, 1);
    // `P1 = 0` skips the touch branch (`SRC/ELEMENTS.PAS:967`), so only the
    // unconditional `Cycle` write at `:1006` changes the stat.
    let mut duplicator = stat(5, 5, 1, 0, 4);
    duplicator.step_x = 1;
    add_stat(&mut board, 5, 5, E_DUPLICATOR, duplicator);
    let duplicator_id = board.stats.len() - 1;
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.objects()[duplicator_id].cycle, 1);

    engine.tick_stat(duplicator_id).expect("duplicator tick");

    assert_eq!(engine.board().stats[duplicator_id].cycle, (9 - 4) * 3);
    assert_eq!(
        engine.objects()[duplicator_id].cycle,
        (9 - 4) * 3,
        "the runtime-object mirror must copy the duplicator's new Cycle"
    );
}
