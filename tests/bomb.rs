// Reference-cited tests for the bomb phase predicates and countdown parity in
// `docs/spec/mutation-triage.md`. Expectations come from `ElementBombTick`
// (`SRC/ELEMENTS.PAS:555-580`): the fuse counts down to zero, the phase-2
// branch runs only at `P1 = 0` (`:567-571`), and the countdown cue is chosen by
// `(P1 mod 2) = 0` (`:573-576`).

use zzt_port::engine::{E_BOMB, E_EMPTY, Engine};
use zzt_port::sound::SoundRequest;

mod common;
use common::{add_stat, board_with_player, stat, world_info};

// Reference: `ElementBombTick` decrements `P1` (`SRC/ELEMENTS.PAS:561`) and
// only removes the bomb when the new `P1` is zero (`:567-571`); every later
// countdown tick takes the parity branch at `:572-577`. A bomb starting at
// `P1 = 3` therefore remains on its tile through `P1 = 2` and `P1 = 1`, then
// explodes and is removed at `P1 = 0`. The `== -> !=` mutant on the phase-2
// gate removes the bomb on the first countdown tick instead.
#[test]
fn bomb_remains_until_the_countdown_reaches_zero() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 20, 10, E_BOMB, stat(20, 10, 6, 3, 0));
    let bomb_id = board.stats.len() - 1;
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(bomb_id).expect("bomb countdown tick");
    assert_eq!(
        engine.tile(20, 10).expect("bomb tile").element,
        E_BOMB,
        "the bomb must survive a countdown tick at P1 = 2"
    );
    assert_eq!(engine.board().stats[bomb_id].p1, 2);

    engine.tick_stat(bomb_id).expect("bomb fuse tick");
    assert_eq!(
        engine.tile(20, 10).expect("bomb tile").element,
        E_BOMB,
        "the bomb must survive the fuse tick at P1 = 1"
    );
    assert_eq!(engine.board().stats[bomb_id].p1, 1);

    engine.tick_stat(bomb_id).expect("bomb explosion tick");
    assert_eq!(
        engine.tile(20, 10).expect("exploded bomb tile").element,
        E_EMPTY,
        "the reference removes the bomb and draws phase 2 at P1 = 0"
    );
    assert_eq!(
        engine.board().stats.len(),
        1,
        "RemoveStat must drop the bomb stat at P1 = 0"
    );
}

// Reference: the countdown cue is `#248#1` when `(P1 mod 2) = 0`
// (`SRC/ELEMENTS.PAS:573-574`). A bomb starting at `P1 = 3` reaches `P1 = 2`
// after one tick. Both the `& -> |`/`& -> ^` and the `== -> !=` mutants fall
// through to the odd cue at `:576` instead.
#[test]
fn bomb_countdown_plays_the_even_cue() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 20, 10, E_BOMB, stat(20, 10, 6, 3, 0));
    let bomb_id = board.stats.len() - 1;
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(bomb_id).expect("bomb countdown tick");

    assert_eq!(
        engine.sounds(),
        &[SoundRequest::from_bytes(1, &[248, 1])],
        "an even P1 must queue the reference even countdown cue"
    );
}

// Reference: the countdown cue is `#245#1` when `(P1 mod 2) <> 0`
// (`SRC/ELEMENTS.PAS:575-576`). A bomb starting at `P1 = 4` reaches `P1 = 3`
// after one tick. The `== -> !=` mutant plays the even cue instead.
#[test]
fn bomb_countdown_plays_the_odd_cue() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 20, 10, E_BOMB, stat(20, 10, 6, 4, 0));
    let bomb_id = board.stats.len() - 1;
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(bomb_id).expect("bomb countdown tick");

    assert_eq!(
        engine.sounds(),
        &[SoundRequest::from_bytes(1, &[245, 1])],
        "an odd P1 must queue the reference odd countdown cue"
    );
}
