use super::*;

// Reference: `GamePlayLoop` gates every stat, including
// stat 0, on `Cycle` (`SRC/GAME.PAS:1570-1573`); a player with Cycle 2 ticks
// every other cycle, so its torch countdown also halves. `tick_with_board_time`
// now gates the stat-0 color/torch/energizer/time work on
// `CurrentTick mod stats[0].Cycle == 0`.
#[test]
fn the_player_ticks_only_on_its_cycle_in_dos() {
    let mut board = board_with_player();
    board.stats[0].cycle = 2;
    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().info.torch_ticks = 10;
    // Start on an odd tick so the next cycle (tick 2) is stat 0's matching
    // cycle; the following tick 3 must not tick stat 0.
    engine.state_mut().tick = 1;

    engine.tick_with_board_time(0).expect("first tick");
    engine.tick_with_board_time(0).expect("second tick");

    assert_eq!(
        engine.state().info.torch_ticks,
        9,
        "DOS ticks stat 0 only on CurrentTick mod Cycle == 0"
    );
}
