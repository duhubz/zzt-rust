// Reference-cited tests for the Time loop REAL GAP groups in
// `docs/spec/mutation-triage.md`. The cycle driver combines
// `ElementPlayerTick` (`SRC/ELEMENTS.PAS:1322-1338`, `:1459-1493`) with the
// reference play loop (`SRC/GAME.PAS:1519-1592`): the paused branch skips the
// cycle while `GamePaused` is set (`:1519-1568`), `CurrentTick` advances and
// wraps above 420 (`:1584-1587`), the stat loop dispatches by `Cycle` and
// advances the cursor (`:1570-1577`), and the board clock only advances when
// `SoundHasTimeElapsed(BoardTimeHsec, 100)` is true (`SRC/ELEMENTS.PAS:1481-1483`,
// `SRC/SOUNDS.PAS:156-182`). The clone branches mirror `ElementPlayerTick`
// (`SRC/ELEMENTS.PAS:1322-1405`, ADR 0036 §3).

use zzt_port::engine::{
    E_BEAR, E_BULLET, E_OBJECT, E_PASSAGE, E_PLAYER, Engine, PlayerMove, TickInput,
};
use zzt_port::timing::BoardClock;
use zzt_port::world::{Board, World};

use std::time::{Duration, Instant};

mod common;
use common::{add_stat, board_with_player, empty_board, set_tile, stat, tick_bounded, world_info};

/// The shared `board_with_player` fixture leaves the message-timer element on
/// stat 0's tile; the reference player tile is `E_PLAYER`
/// (`SRC/GAMEVARS.PAS:222`).
fn player_board(x: u8, y: u8) -> Board {
    let mut board = board_with_player(x, y);
    set_tile(&mut board, x, y, E_PLAYER, 0x1F);
    board
}

/// Appends a stat-backed `E_PLAYER` clone with the given tile color.
fn add_player_clone(board: &mut Board, x: u8, y: u8, color: u8) -> usize {
    let clone = board.stats.len();
    board.stats.push(stat(x, y, 1, 2, 0));
    set_tile(board, x, y, E_PLAYER, color);
    clone
}

/// Appends an object running `program` on the given cycle.
fn add_object(board: &mut Board, x: u8, y: u8, cycle: i16, program: &str) -> usize {
    let mut object = stat(x, y, cycle, 2, 0);
    object.data = program.as_bytes().to_vec();
    add_stat(board, x, y, E_OBJECT, object);
    board.stats.len() - 1
}

// Reference: `DamageStat(0)` on a `ReenterWhenZapped` board sets
// `GamePaused := true` (`SRC/GAME.PAS:1192`). During stat 0's cycle,
// `ElementPlayerTick` still runs its Stage D end-blocks (`SRC/ELEMENTS.PAS:1459-1493`),
// then `GamePlayLoop` sees `GamePaused = true` and stops BEFORE stat 1
// (`SRC/GAME.PAS:1519-1578`, ADR 0068, R12-H2). On subsequent paused ticks,
// `CurrentTick` does not advance and no stat ticks.
#[test]
fn tick_pause_guard_runs_stat_zero_stage_d_and_stops_before_later_stats_on_reenter() {
    let mut board = player_board(1, 1);
    board.info.time_limit_sec = 1;
    board.info.reenter_when_zapped = true;
    add_object(&mut board, 5, 5, 1, "#SET TICKED\r#END\r");
    let mut info = world_info();
    info.torch_ticks = 41;
    let mut engine = Engine::from_board(board, info);
    engine.state_mut().info.board_time_sec = 1;
    // Prime the runtime clock so one hundredth of play time remains.
    engine.advance_board_time(99);

    // Time-limit damage during stat 0 re-enters and pauses; stat 0 finishes
    // Stage D (torch 41 -> 40) and stops BEFORE stat 1 (`TICKED` stays false).
    engine.advance_board_time(1);
    assert_eq!(engine.info().health, 90);
    engine.tick().expect("reenter cycle tick");

    assert!(engine.is_paused());
    assert_eq!(
        engine.info().torch_ticks,
        40,
        "stat-0 Stage D must run (R12-H2)"
    );
    assert!(
        !engine.flag_set("TICKED"),
        "later stats must not tick after reenter pause (R12-H2)"
    );

    // A subsequent tick while already paused does not advance `CurrentTick`.
    let paused_tick = engine.state().tick;
    engine.tick().expect("already paused tick");
    assert_eq!(engine.state().tick, paused_tick);
    assert!(!engine.flag_set("TICKED"));
}

// Reference: `BoardPassageTeleport` sets `GamePaused := true`
// (`SRC/GAME.PAS:1348`): stat 0 finishes Stage D (`SRC/ELEMENTS.PAS:1459-1493`)
// and `GamePlayLoop` stops BEFORE stat 1 on the destination board (R12-H2).
#[test]
fn tick_pause_guard_runs_stat_zero_stage_d_and_stops_before_destination_stats_on_passage() {
    let mut board = player_board(5, 5);
    let mut passage = stat(6, 5, 1, 0, 0);
    passage.p3 = 1;
    add_stat(&mut board, 6, 5, E_PASSAGE, passage);

    let mut destination = empty_board("Destination");
    set_tile(&mut destination, 30, 20, E_PASSAGE, 0x0F);
    add_object(&mut destination, 5, 5, 1, "#SET DEST_TICKED\r#END\r");

    let mut info = world_info();
    info.energizer_ticks = 20;
    let world = World {
        info,
        boards: vec![board, destination],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).expect("world");

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().current_board, 1);

    engine.tick().expect("passage cycle tick");
    assert!(engine.is_paused());
    assert_eq!(
        engine.info().energizer_ticks,
        19,
        "stat-0 Stage D must run on the passage cycle (R12-H2)"
    );
    assert!(
        !engine.flag_set("DEST_TICKED"),
        "destination board stat 1 must stay frozen on passage pause (R12-H2)"
    );

    // Subsequent paused tick does not advance `CurrentTick`.
    let paused_tick = engine.state().tick;
    engine.tick().expect("already paused tick");
    assert_eq!(engine.state().tick, paused_tick);
    assert!(!engine.flag_set("DEST_TICKED"));
}

// Reference: the board clock advances only through the guarded time block in
// `ElementPlayerTick` (`SRC/ELEMENTS.PAS:1481-1483`), but `SoundHasTimeElapsed`
// reads the DOS wall clock (`SRC/SOUNDS.PAS:156-182`), which keeps running while
// paused, in a modal, or dead. The first live check after the gap fires once,
// stores the current timestamp, and drops the excess (`SRC/SOUNDS.PAS:168-178`);
// a `ReenterWhenZapped` damage pause sets `GamePaused` (`SRC/GAME.PAS:1192`), so
// paused time is on the clock too. This probe drives a timed board through the
// TUI's clock sequence with injected instants (DIV-092, ADR 0056).
#[test]
fn timed_board_probe_counts_frozen_gaps_once_and_keeps_death_time() {
    let mut board = player_board(1, 1);
    board.info.time_limit_sec = 5;
    let mut engine = Engine::from_board(board, world_info());
    let base = Instant::now();
    let mut clock = BoardClock::new(base);

    engine.advance_board_time(clock.take_hsecs(base));
    engine.tick().expect("first cycle");
    assert_eq!(engine.info().board_time_sec, 0);

    // A paused/modal gap: the play loop skips cycles, then the next live cycle
    // counts the elapsed wall time once and stores the current timestamp.
    engine.advance_board_time(clock.take_hsecs(base + Duration::from_secs(2)));
    engine.tick().expect("resume cycle");
    assert_eq!(engine.info().board_time_sec, 1);
    assert_eq!(engine.info().board_time_hsec, 200);

    // Death: the game-over loop keeps ticking (`TickTimeDuration = 0`,
    // `SRC/ELEMENTS.PAS:1348`) and the runtime clock keeps advancing, but the
    // guarded block does not fire.
    engine.state_mut().info.health = 0;
    for step in 1..=30u64 {
        let now = base + Duration::from_secs(2) + Duration::from_millis(100 * step);
        engine.advance_board_time(clock.take_hsecs(now));
        engine.tick().expect("dead cycle");
    }
    assert_eq!(engine.info().board_time_sec, 1);
    assert_eq!(engine.info().board_time_hsec, 200);

    // Revival keeps the death interval: the first live check fires once.
    engine.state_mut().info.health = 100;
    let now = base + Duration::from_secs(5) + Duration::from_millis(10);
    engine.advance_board_time(clock.take_hsecs(now));
    engine.tick().expect("revival cycle");
    assert_eq!(engine.info().board_time_sec, 2);
    assert_eq!(engine.info().board_time_hsec, 501);
}

// Reference: `CurrentTick` increments once per completed cycle and wraps to 1
// only when it exceeds 420 (`SRC/GAME.PAS:1584-1587`), so 420 is a valid cycle
// and 421 never is. A bounded pair of ticks pins the increment, the wrap
// boundary, and the whole-cycle body (which must advance the counter).
#[test]
fn tick_increments_and_wraps_the_cycle_counter_at_420() {
    let mut engine = Engine::from_board(player_board(1, 1), world_info());
    engine.state_mut().tick = 419;

    engine.tick().expect("first tick");
    assert_eq!(engine.state().tick, 420);

    engine.tick().expect("second tick");
    assert_eq!(engine.state().tick, 1);
}

// Reference: the time block runs only when
// `SoundHasTimeElapsed(BoardTimeHsec, 100)` is true (`SRC/ELEMENTS.PAS:1481-1483`,
// `SRC/SOUNDS.PAS:156-182`); a cycle with no elapsed hundredths must not touch
// `BoardTimeSec`. `BoardTimeHsec` is the DOS timestamp of the last fire
// (`SRC/SOUNDS.PAS:168-178`), so a reference-written save can load any
// `0..=5999` value; the no-clock tick must leave it untouched.
#[test]
fn tick_does_not_advance_the_board_clock_without_elapsed_hundredths() {
    let mut board = player_board(1, 1);
    board.info.time_limit_sec = 20;
    let mut engine = Engine::from_board(board, world_info());
    engine.state_mut().info.board_time_sec = 0;
    engine.state_mut().info.board_time_hsec = 150;

    engine.tick().expect("no-clock tick");

    assert_eq!(engine.info().board_time_sec, 0);
    assert_eq!(engine.info().board_time_hsec, 150);
}

// Reference: the stat loop advances `CurrentStatTicked` by one after each stat
// whether or not its `Cycle` matched, and exits when it reaches `StatCount`
// (`SRC/GAME.PAS:1570-1577`). A matching stat must advance past its slot, and
// a later non-matching stat must not re-tick the earlier one. The bounded
// helper turns a cursor mutation that loops forever into a test failure.
#[test]
fn tick_advances_past_a_matching_stat_and_terminates() {
    let mut board = player_board(1, 1);
    add_object(&mut board, 5, 5, 1, "#SET FIRST\r#END\r");
    add_object(&mut board, 8, 8, 3, "#SET SECOND\r#END\r");
    let engine = Engine::from_board(board, world_info());

    let engine = tick_bounded(engine);

    assert_eq!(engine.state().tick, 1);
    assert!(engine.flag_set("FIRST"), "the matching stat must tick");
    assert!(
        !engine.flag_set("SECOND"),
        "stat 2 with cycle 3 does not match tick 1 (1 % 3 != 2 % 3)"
    );
}

// Reference: the play loop stops ticking further stats once `GamePaused` is set
// mid-cycle (`SRC/GAME.PAS:1519-1568`). A bear attacking the player on a
// `ReenterWhenZapped` board sets `reentered` (`SRC/GAME.PAS:1192`), so the
// object that shifts into the bear's slot must not run in the same cycle.
#[test]
fn reenter_during_the_cycle_stops_later_stats() {
    let mut board = player_board(1, 1);
    board.info.reenter_when_zapped = true;
    let mut bear = stat(2, 1, 1, 8, 0);
    bear.step_x = -1;
    add_stat(&mut board, 2, 1, E_BEAR, bear);
    add_object(&mut board, 3, 1, 1, "#SET TICKED\r#END\r");

    let mut engine = Engine::from_board(board, world_info());
    engine.tick().expect("tick");

    assert_eq!(engine.info().health, 90);
    assert!(
        !engine.flag_set("TICKED"),
        "a stat after the mid-cycle pause must not tick"
    );
}

// Reference: `BoardPassageTeleport` sets `GamePaused` mid-cycle
// (`SRC/GAME.PAS:1348`), so the play loop stops before the remaining stats
// (`:1519-1568`). The destination board's object at stat 2 must not run in the
// same cycle.
#[test]
fn passage_pause_during_the_cycle_stops_later_stats() {
    let mut board = player_board(5, 5);
    add_player_clone(&mut board, 5, 5, 0x1F);
    let mut passage = stat(6, 5, 1, 0, 0);
    passage.p3 = 1;
    add_stat(&mut board, 6, 5, E_PASSAGE, passage);

    let mut destination = empty_board("Destination");
    set_tile(&mut destination, 30, 20, E_PASSAGE, 0x0F);
    destination.stats.push(stat(30, 20, 1, 0, 0));
    add_object(&mut destination, 10, 10, 1, "#SET TICKED\r#END\r");

    let world = World {
        info: world_info(),
        boards: vec![board, destination],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).expect("world");
    engine.set_tick_input(TickInput {
        delta_x: 1,
        delta_y: 0,
        ..TickInput::default()
    });

    engine.tick().expect("tick");

    assert_eq!(engine.info().current_board, 1);
    assert!(
        !engine.flag_set("TICKED"),
        "a stat after the mid-cycle passage pause must not tick"
    );
}

// Reference: the energized color/glyph branch runs only while
// `World.Info.EnergizerTicks > 0`; at zero the `else if` resets the tile color
// to `$1F` and the global character to `#2` (`SRC/ELEMENTS.PAS:1322-1338`). A
// zero-countdown clone tick must not toggle the glyph.
#[test]
fn clone_without_energizer_keeps_the_default_glyph() {
    let mut board = player_board(1, 1);
    let clone = add_player_clone(&mut board, 5, 5, 0x1F);
    let mut engine = Engine::from_board(board, world_info());
    engine.state_mut().info.energizer_ticks = 0;
    engine.state_mut().player_character = 2;

    engine.tick_stat(clone).expect("clone tick");

    assert_eq!(engine.player_character(), 2);
    assert_eq!(engine.tile(5, 5).expect("clone tile").color, 0x1F);
}

// Reference: the reset predicate is
// `(Color <> $1F) or (ElementDefs[E_PLAYER].Character <> #2)`
// (`SRC/ELEMENTS.PAS:1334-1336`). A non-default clone color alone must reset
// both fields.
#[test]
fn clone_resets_a_non_default_color() {
    let mut board = player_board(1, 1);
    let clone = add_player_clone(&mut board, 5, 5, 0x0F);
    let mut engine = Engine::from_board(board, world_info());
    engine.state_mut().info.energizer_ticks = 0;
    engine.state_mut().player_character = 2;

    engine.tick_stat(clone).expect("clone tick");

    assert_eq!(engine.player_character(), 2);
    assert_eq!(engine.tile(5, 5).expect("clone tile").color, 0x1F);
}

// Reference: a non-default global character alone must reset both fields
// (`SRC/ELEMENTS.PAS:1334-1336`).
#[test]
fn clone_resets_a_non_default_glyph() {
    let mut board = player_board(1, 1);
    let clone = add_player_clone(&mut board, 5, 5, 0x1F);
    let mut engine = Engine::from_board(board, world_info());
    engine.state_mut().info.energizer_ticks = 0;
    engine.state_mut().player_character = 1;

    engine.tick_stat(clone).expect("clone tick");

    assert_eq!(engine.player_character(), 2);
    assert_eq!(engine.tile(5, 5).expect("clone tile").color, 0x1F);
}

// Reference: `ElementPlayerTick` shoots when
// `(PlayerDirX <> 0) or (PlayerDirY <> 0)` (`SRC/ELEMENTS.PAS:1357`) and
// `BoardShoot` places the bullet one step along the direction (`:1248-1249`).
// A vertical shot must fire above the clone and consume ammo.
#[test]
fn clone_shoots_vertically() {
    let mut board = player_board(1, 1);
    board.info.max_shots = 1;
    let clone = add_player_clone(&mut board, 5, 5, 0x1F);
    let mut info = world_info();
    info.ammo = 5;
    let mut engine = Engine::from_board(board, info);
    engine.set_tick_input(TickInput {
        shoot: true,
        direction_x: 0,
        direction_y: -1,
        ..TickInput::default()
    });

    engine.tick_stat(clone).expect("clone tick");

    assert_eq!(engine.info().ammo, 4);
    assert_eq!(engine.tile(5, 4).expect("bullet tile").element, E_BULLET);
}

// Reference: `ElementPlayerTick` proceeds when
// `(InputDeltaX <> 0) or (InputDeltaY <> 0)` and touches
// `X + InputDeltaX`, `Y + InputDeltaY` (`SRC/ELEMENTS.PAS:1387-1391`); the
// clone's step then runs `MoveStat(0, ...)` (`:1390-1396`). A pure downward
// move must touch and move to the next row.
#[test]
fn clone_moves_down_one_row() {
    let mut board = player_board(1, 1);
    let clone = add_player_clone(&mut board, 5, 5, 0x1F);
    let mut engine = Engine::from_board(board, world_info());
    engine.set_tick_input(TickInput {
        delta_x: 0,
        delta_y: 1,
        ..TickInput::default()
    });

    engine.tick_stat(clone).expect("clone tick");

    assert_eq!(engine.player_position(), (5, 6));
    assert_eq!(engine.tile(5, 6).expect("target tile").element, E_PLAYER);
}

// Reference: the same movement branch uses `Y + InputDeltaY`
// (`SRC/ELEMENTS.PAS:1391`); a pure upward move must target the row above.
#[test]
fn clone_moves_up_one_row() {
    let mut board = player_board(1, 1);
    let clone = add_player_clone(&mut board, 5, 5, 0x1F);
    let mut engine = Engine::from_board(board, world_info());
    engine.set_tick_input(TickInput {
        delta_x: 0,
        delta_y: -1,
        ..TickInput::default()
    });

    engine.tick_stat(clone).expect("clone tick");

    assert_eq!(engine.player_position(), (5, 4));
    assert_eq!(engine.tile(5, 4).expect("target tile").element, E_PLAYER);
}
