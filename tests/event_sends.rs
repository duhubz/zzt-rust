// Reference-cited tests for the event-send REAL GAPs in
// `docs/spec/mutation-triage.md`. Expectations come from `OopSend`
// (`SRC/OOP.PAS:487-515`): a negative stat id marks an in-world event and
// respects the target's self-lock (`P2 <> 0`), while a positive stat id ignores
// it. The callers are `ElementObjectTouch` (`SRC/ELEMENTS.PAS:954-961`), the
// energizer `ALL:ENERGIZE` send (`SRC/ELEMENTS.PAS:723`), the bullet `SHOT`
// send (`SRC/ELEMENTS.PAS:380-385`), and `DrawPlayerSurroundings`' `BOMBED`
// send (`SRC/ELEMENTS.PAS:1279-1282`).

use zzt_port::engine::{E_BOMB, E_BULLET, E_ENERGIZER, E_OBJECT, Engine, PlayerMove};

mod common;
use common::{add_stat, board_with_player, set_tile, stat, world_info};

// Reference: `ElementObjectTouch` calls `OopSend(-statId, 'TOUCH', false)`
// (`SRC/ELEMENTS.PAS:959-960`). The negative id makes `OopSend` respect the
// target's lock, so a stat with `P2 <> 0` does not receive its own `TOUCH`
// label (`SRC/OOP.PAS:497-508`). The program stays silent without the send
// because its sequential path hits `#END`; only `:TOUCH` sets `TOUCHED`.
#[test]
fn touch_send_respects_a_locked_object() {
    let mut board = board_with_player(1, 1);
    let mut object = stat(2, 1, 3, 2, 1);
    object.data = b"@Locked\r#END\r:TOUCH\r#SET TOUCHED\r#END\r".to_vec();
    add_stat(&mut board, 2, 1, E_OBJECT, object);
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    engine.tick_stat(1).expect("object tick");

    assert!(
        !engine.flag_set("TOUCHED"),
        "a locked object must ignore the negative-stat-id TOUCH send"
    );
}

// Reference: `ElementEnergizerTouch` sends `ALL:ENERGIZE` with
// `OopSend(0, 'ALL:ENERGIZE', false)` (`SRC/ELEMENTS.PAS:723`). The `ALL:`
// target searches every stat for the `:ENERGIZE` label, so an unlocked object
// receives it and runs the label on its next tick (`SRC/OOP.PAS:507-513`).
#[test]
fn energizer_sends_all_energize_to_objects() {
    let mut board = board_with_player(1, 1);
    set_tile(&mut board, 2, 1, E_ENERGIZER, 0x0F);
    let mut object = stat(5, 5, 3, 2, 0);
    object.data = b"@Listener\r#END\r:ENERGIZE\r#SET ENERGIZED\r#END\r".to_vec();
    add_stat(&mut board, 5, 5, E_OBJECT, object);
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    engine.tick_stat(1).expect("object tick");

    assert!(
        engine.flag_set("ENERGIZED"),
        "the energizer must deliver ALL:ENERGIZE to an unlocked object"
    );
}

// Reference: a bullet that stops on `E_OBJECT` queues `SHOT` with
// `OopSend(-iStat, 'SHOT', false)` (`SRC/ELEMENTS.PAS:380-385`), which
// respects the target's lock (`SRC/OOP.PAS:497-508`). A locked object must not
// receive the label; the mutant's positive stat id ignores the lock and sets
// `HIT`.
#[test]
fn shot_send_respects_a_locked_object() {
    let mut board = board_with_player(1, 1);
    let mut object = stat(5, 5, 3, 2, 1);
    object.data = b"@Target\r#END\r:SHOT\r#SET HIT\r#END\r".to_vec();
    add_stat(&mut board, 5, 5, E_OBJECT, object);
    let mut bullet = stat(6, 5, 1, 0, 100);
    bullet.step_x = -1;
    add_stat(&mut board, 6, 5, E_BULLET, bullet);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(2).expect("bullet tick");
    engine.tick_stat(1).expect("object tick");

    assert!(
        !engine.flag_set("HIT"),
        "a locked object must ignore the negative-stat-id SHOT send"
    );
}

// Reference: `DrawPlayerSurroundings` queues `BOMBED` for in-radius objects
// (`SRC/ELEMENTS.PAS:1279-1282`), and `OopSend` writes the matched label
// position into the target's `DataPos` (`SRC/OOP.PAS:507-513`). The object's
// program stays silent without the send because its sequential path hits
// `#END`; only `:BOMBED` sets `BOMBED`. A bomb at `P1 = 2` reaches the phase-1
// explosion on its next tick (`SRC/ELEMENTS.PAS:560-566`).
#[test]
fn bombed_send_reaches_an_object() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 5, 5, E_BOMB, stat(5, 5, 6, 2, 0));
    let bomb_id = board.stats.len() - 1;
    let mut object = stat(5, 4, 3, 2, 0);
    object.data = b"@Target\r#END\r:BOMBED\r#SET BOMBED\r#END\r".to_vec();
    add_stat(&mut board, 5, 4, E_OBJECT, object);
    let object_id = board.stats.len() - 1;
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(bomb_id).expect("bomb phase-1 tick");
    engine.tick_stat(object_id).expect("object tick");

    assert!(
        engine.flag_set("BOMBED"),
        "the phase-1 explosion must deliver BOMBED to an in-radius object"
    );
}
