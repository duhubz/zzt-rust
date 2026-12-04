// Reference-cited tests for the stopped-object execution gate REAL GAP in
// `docs/spec/mutation-triage.md`. Expectations come from `ElementObjectTick`
// (`reference/reconstruction-of-zzt/SRC/ELEMENTS.PAS:932-947`), which runs
// `OopExecute` only when `DataPos >= 0` (`:937`), and `#END`, which sets
// `position := -1` (`SRC/OOP.PAS:692-694`).

use zzt_port::engine::{E_OBJECT, Engine};

mod common;
use common::{add_stat, board_with_player, stat};

// Reference: `#END` stops the object (`position := -1`,
// SRC/OOP.PAS:692-694), and a later `ElementObjectTick` skips `OopExecute`
// because `DataPos >= 0` is false (SRC/ELEMENTS.PAS:937). The second tick must
// therefore report no run outcome, and the object's position must stay -1.
#[test]
fn stopped_object_does_not_execute_on_a_later_tick() {
    let mut board = board_with_player(1, 1);
    let mut object = stat(5, 5, 1, 2, 0);
    object.data = b"@Stopped\r#END\r:START\rStarted\r#END\r".to_vec();
    add_stat(&mut board, 5, 5, E_OBJECT, object);
    let mut engine = Engine::from_board(board, common::world_info());

    let first = engine.tick_stat(1).unwrap();
    assert!(first.is_some(), "the first tick should run to #END");
    assert_eq!(engine.object(1).unwrap().position, -1);

    let second = engine.tick_stat(1).unwrap();
    assert!(
        second.is_none(),
        "a stopped object must not execute on a later tick"
    );
    assert_eq!(engine.object(1).unwrap().position, -1);
}
