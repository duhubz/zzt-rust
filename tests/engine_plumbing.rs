//! Reference-cited tests for the engine plumbing accessor REAL GAP in
//! `docs/spec/mutation-triage.md`. Expectations come from the reference touch
//! procs zeroing the global `InputDeltaX/Y`
//! (`SRC/ELEMENTS.PAS:649-650`, `1090-1095`, `1251-1252`), `DamageStat` setting
//! `GamePaused` on a `ReenterWhenZapped` board (`SRC/GAME.PAS:1180-1192`),
//! `BoardPassageTeleport` setting `GamePaused` (`SRC/GAME.PAS:1348`), and the
//! object program/data living in the stat record (`SRC/GAME.PAS:192-208`,
//! `SRC/ELEMENTS.PAS:932-947`).

use zzt_port::engine::{E_BEAR, E_OBJECT, E_PASSAGE, E_PLAYER, Engine, PlayerMove, TickInput};
use zzt_port::world::World;

mod common;
use common::{add_stat, board_with_player, empty_board, set_tile, stat, world_info};

// Reference: a touch proc cancels the player's move by zeroing the global
// `InputDeltaX/Y` (`SRC/ELEMENTS.PAS:649-650` transporter, `:1090-1095`
// passage, `:1251-1252` board edge). The play loop runs the remaining stats in
// the same cycle (`SRC/GAME.PAS:1570-1577`), so a later stat-backed `E_PLAYER`
// clone must see the cancelled delta. The port models the zeroing with
// `Engine::cancel_tick_delta`; a clone ticked after it must not move the real
// player. A no-op accessor leaves the original `(1, 0)` delta and the clone
// moves stat 0 to `(6, 5)` (`SRC/ELEMENTS.PAS:1390-1396`).
#[test]
fn cancel_tick_delta_prevents_a_later_clone_from_seeing_the_move() {
    let mut board = board_with_player(1, 1);
    // The shared fixture leaves the message-timer element on stat 0's tile; the
    // reference player tile is `E_PLAYER` (`SRC/GAMEVARS.PAS:222`).
    set_tile(&mut board, 1, 1, E_PLAYER, 0x1F);
    add_stat(&mut board, 5, 5, E_PLAYER, stat(5, 5, 1, 2, 0));
    let mut engine = Engine::from_board(board, world_info());

    engine.set_tick_input(TickInput {
        delta_x: 1,
        delta_y: 0,
        ..TickInput::default()
    });
    engine.cancel_tick_delta();

    engine.tick_stat(1).expect("clone tick");
    assert_eq!(engine.player_position(), (1, 1));
    assert_eq!(engine.tile(1, 1).unwrap().element, E_PLAYER);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_PLAYER);
}

// Reference: `DamageStat` on a `ReenterWhenZapped` board teleports the player
// to `StartPlayerX`/`StartPlayerY` and sets `GamePaused` (`SRC/GAME.PAS:1180-1192`).
// The play loop consumes that pause as a one-shot signal (`:1519-1568`); the
// port models it with `reentered`, so the first `take_reentered` reports the
// signal and clears it. The `false` replacement never reports the pause.
#[test]
fn take_reentered_returns_the_signal_once() {
    let mut board = board_with_player(1, 1);
    board.info.reenter_when_zapped = true;
    board.info.start_player_x = 5;
    board.info.start_player_y = 5;
    add_stat(&mut board, 1, 2, E_BEAR, stat(1, 2, 3, 8, 0));
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(0, 1), PlayerMove::Moved);
    assert_eq!(engine.info().health, 90);

    assert!(
        engine.take_reentered(),
        "the re-enter pause must be reported"
    );
    assert!(
        !engine.take_reentered(),
        "the one-shot re-enter pause must be cleared"
    );
}

// Reference: `BoardPassageTeleport` sets `GamePaused := true`
// (`SRC/GAME.PAS:1348`), and the play loop consumes the pause after the move
// (`:1519-1568`). The port models the passage pause with `passage_paused`; the
// first `take_passage_paused` reports it and clears it. The `false` replacement
// never reports the pause.
#[test]
fn take_passage_paused_returns_the_signal_once() {
    let mut board = board_with_player(5, 5);
    let mut passage = stat(6, 5, 1, 0, 0);
    passage.p3 = 1;
    add_stat(&mut board, 6, 5, E_PASSAGE, passage);

    let mut destination = empty_board("Destination");
    set_tile(&mut destination, 30, 20, E_PASSAGE, 0x0F);

    let world = World {
        info: world_info(),
        boards: vec![board, destination],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).expect("world");

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().current_board, 1);

    assert!(
        engine.take_passage_paused(),
        "the passage pause must be reported"
    );
    assert!(
        !engine.take_passage_paused(),
        "the one-shot passage pause must be cleared"
    );
}

// Reference: an object's program and position live in its stat record
// (`SRC/GAME.PAS:192-208`); `ElementObjectTick` executes from `Data`/`DataPos`
// (`SRC/ELEMENTS.PAS:932-947`). The port's runtime `Object` mirrors that record,
// so `object_mut` must expose the object for a valid stat id and let a caller
// mutate the runtime state observed by `object`. The `None` replacement hides
// every object and fails the lookup; an out-of-range id stays `None`.
#[test]
fn object_mut_exposes_the_runtime_object_for_a_valid_stat() {
    let mut board = board_with_player(1, 1);
    let mut object = stat(5, 5, 1, 2, 0);
    object.data = b"@Thing\r#END\r".to_vec();
    add_stat(&mut board, 5, 5, E_OBJECT, object);
    let mut engine = Engine::from_board(board, world_info());

    {
        let object = engine.object_mut(1).expect("stat 1 is an object");
        object.x = 7;
        object.y = 8;
        object.position = 3;
    }

    let object = engine.object(1).expect("stat 1 is an object");
    assert_eq!((object.x, object.y), (7, 8));
    assert_eq!(object.position, 3);
    assert!(
        engine.object_mut(2).is_none(),
        "an out-of-range stat id has no object"
    );
}
