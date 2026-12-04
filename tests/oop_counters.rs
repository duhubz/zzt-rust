// Reference-cited tests for the OOP counter zero-boundary REAL GAPs in
// `docs/spec/mutation-triage.md`. `#GIVE`/`#TAKE` apply the result only when
// `(counterPtr^ + OopValue) >= 0` (`SRC/OOP.PAS:683-684`), and `#TAKE` negates
// the value first (`:680-681`), so a result of exactly zero is applied.

use zzt_port::engine::{E_OBJECT, Engine};
use zzt_port::world::Board;

mod common;
use common::{add_stat, board_with_player, stat, world_info};

/// A board with the player at `(1, 1)` and one object at `(5, 5)` running
/// `program`.
fn board_with_object(program: &str) -> Board {
    let mut board = board_with_player(1, 1);
    let mut object_stat = stat(5, 5, 1, 2, 0);
    object_stat.data = program.as_bytes().to_vec();
    add_stat(&mut board, 5, 5, E_OBJECT, object_stat);
    board
}

// Reference: `#GIVE` applies the result when `(counter + value) >= 0`
// (`SRC/OOP.PAS:683-684`). `World.Info.Health` is a signed integer
// (`SRC/GAMEVARS.PAS:112`) and the loader keeps a negative header value, so a
// health of `-5` plus `#GIVE HEALTH 5` yields exactly zero, which the reference
// applies. `result < 0 -> ==` and `result < 0 -> <=` both refuse that zero
// result and leave health at `-5`.
#[test]
fn give_applies_a_zero_result_to_a_negative_counter() {
    let mut info = world_info();
    info.health = -5;
    let mut engine = Engine::from_board(board_with_object("#GIVE HEALTH 5\r#END\r"), info);

    engine.tick_stat(1).expect("object tick");

    assert_eq!(engine.info().health, 0);
}

// Reference: `#TAKE` negates the value (`SRC/OOP.PAS:680-681`) and applies the
// result when `(counter + value) >= 0` (`:683-684`). Taking exactly all of a
// counter leaves zero, which the reference applies. `result < 0 -> <=` refuses
// that zero result and leaves health at `100`.
#[test]
fn take_reduces_a_counter_to_zero() {
    let mut info = world_info();
    info.health = 100;
    let mut engine = Engine::from_board(board_with_object("#TAKE HEALTH 100\r#END\r"), info);

    engine.tick_stat(1).expect("object tick");

    assert_eq!(engine.info().health, 0);
}
