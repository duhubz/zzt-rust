use super::*;

// Reference: `TickTimeDuration := TickSpeed * 2` hundredths
// (`SRC/GAME.PAS:1511`, default `TickSpeed = 4`, `SRC/ZZT.PAS:166`), and
// `DisplayMessage` sets `P2 := ticks div (TickTimeDuration + 1)`
// (`SRC/GAME.PAS:1157`).
#[test]
fn set_tick_speed_maps_to_reference_hundredths_and_message_timer() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());

    engine.set_tick_speed(0);
    assert_eq!(engine.state().tick_time_duration, 0);
    engine.set_tick_speed(4);
    assert_eq!(engine.state().tick_time_duration, 8);
    engine.set_tick_speed(8);
    assert_eq!(engine.state().tick_time_duration, 16);
    engine.set_tick_speed(255);
    assert_eq!(engine.state().tick_time_duration, 16);

    engine.set_tick_speed(4);
    engine.state_mut().display_message(200, "Default speed");
    let timer = engine
        .state()
        .board
        .stats
        .iter()
        .find(|stat| stat.x == 0 && stat.y == 0)
        .expect("message timer stat");
    assert_eq!(timer.p2, 22);

    engine.set_tick_speed(0);
    engine.state_mut().display_message(200, "No wait");
    let timer = engine
        .state()
        .board
        .stats
        .iter()
        .find(|stat| stat.x == 0 && stat.y == 0)
        .expect("message timer stat");
    assert_eq!(timer.p2, 200);

    engine.set_tick_speed(8);
    engine.state_mut().display_message(200, "Slowest");
    let timer = engine
        .state()
        .board
        .stats
        .iter()
        .find(|stat| stat.x == 0 && stat.y == 0)
        .expect("message timer stat");
    assert_eq!(timer.p2, 11);
}

// Reference: time-limit damage goes through `DamageStat(0)`, so a
// `ReenterWhenZapped` board also pauses (`SRC/GAME.PAS:1192`). `BoardTimeHsec`
// is the timestamp of the last elapsed check that fired, so priming the runtime
// clock to 99 leaves one hundredth before the next fire (`SRC/SOUNDS.PAS:168-178`).
#[test]
fn advance_board_time_reenter_sets_the_pause_signal() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.info.time_limit_sec = 1;
    board.info.reenter_when_zapped = true;
    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().info.board_time_sec = 1;
    engine.advance_board_time(99);

    engine.advance_board_time(1);

    assert_eq!(engine.info().health, 90);
    assert!(engine.state_mut().take_reentered());
}

// Reference: SRC/ELEMENTS.PAS:1481-1482 only runs the time-limit block when
// `TimeLimitSec > 0` and the player is alive.
#[test]
fn advance_board_time_is_a_no_op_without_a_limit_or_health() {
    let mut engine = timed_engine(0);
    engine.advance_board_time(1_000);
    assert_eq!(engine.info().board_time_sec, 0);
    assert_eq!(engine.info().board_time_hsec, 0);
    assert!(engine.messages().is_empty());
    assert!(engine.sounds().is_empty());

    let mut engine = timed_engine(20);
    engine.state_mut().info.health = 0;
    engine.advance_board_time(1_000);
    assert_eq!(engine.info().board_time_sec, 0);
    assert_eq!(engine.info().board_time_hsec, 0);
    assert!(engine.messages().is_empty());
    assert!(engine.sounds().is_empty());
}

// Reference: the DOS wall clock keeps running while the player is dead or the
// board has no time limit; only the guarded time block checks it
// (`SRC/ELEMENTS.PAS:1481-1483`, `SRC/SOUNDS.PAS:156-182`). The runtime
// stand-in therefore advances before the guard, so the first live check after
// the gap fires once, stores the current timestamp, and drops the excess
// (`SRC/GAME.PAS:1192`, DIV-092, ADR 0056).
#[test]
fn advance_board_time_keeps_death_and_untimed_intervals_for_the_next_live_check() {
    let mut engine = timed_engine(20);
    engine.state_mut().info.health = 0;
    engine.advance_board_time(400);
    assert_eq!(engine.info().board_time_sec, 0);
    assert_eq!(
        engine.info().board_time_hsec,
        0,
        "the dead block does not fire"
    );

    engine.state_mut().info.health = 100;
    engine.advance_board_time(0);
    assert_eq!(engine.info().board_time_sec, 1);
    assert_eq!(
        engine.info().board_time_hsec,
        400,
        "the death interval is kept until revival"
    );

    let mut engine = timed_engine(0);
    engine.advance_board_time(250);
    assert_eq!(engine.info().board_time_sec, 0);
    engine.state_mut().board.info.time_limit_sec = 20;
    engine.advance_board_time(0);
    assert_eq!(engine.info().board_time_sec, 1);
    assert_eq!(
        engine.info().board_time_hsec,
        250,
        "the untimed interval is kept until a limit applies"
    );
}

// Reference: `SoundHasTimeElapsed` stores the current DOS timestamp
// (`sec * 100 + hSec`) back into `BoardTimeHsec` when the elapsed check reaches
// the duration, and fires at most once per call, dropping any excess after a
// long stall (`SRC/SOUNDS.PAS:168-178`, `SRC/ELEMENTS.PAS:1483-1484`). The
// timestamp wraps at one minute.
#[test]
fn advance_board_time_stores_the_dos_timestamp_of_the_last_fire() {
    let mut engine = timed_engine(20);

    engine.advance_board_time(99);
    assert_eq!(engine.info().board_time_sec, 0);
    assert_eq!(engine.info().board_time_hsec, 0, "no fire yet");

    engine.advance_board_time(1);
    assert_eq!(engine.info().board_time_sec, 1);
    assert_eq!(engine.info().board_time_hsec, 100, "timestamp of the fire");

    // At most one second per call; the counter jumps to `now`, so the excess
    // elapsed time is dropped.
    engine.advance_board_time(250);
    assert_eq!(engine.info().board_time_sec, 2);
    assert_eq!(engine.info().board_time_hsec, 350);

    engine.advance_board_time(50);
    assert_eq!(engine.info().board_time_sec, 2);
    assert_eq!(engine.info().board_time_hsec, 350, "50 < 100 since 350");

    // `(now - counter + 6000) mod 6000` makes the timestamp wrap at a minute.
    engine.advance_board_time(5_700);
    assert_eq!(engine.info().board_time_sec, 3);
    assert_eq!(engine.info().board_time_hsec, 100);
}

// Reference: `SoundHasTimeElapsed` compares `BoardTimeHsec` as a DOS wall-clock
// timestamp, not a sub-second remainder: `hSecsDiff := Word((hSecsTotal -
// counter) + 6000) mod 6000` (`SRC/SOUNDS.PAS:168-173`). A reference-written
// save can carry any `0..=5999` timestamp, so the port keeps its phase instead
// of normalizing it to a remainder (DIV-093, ADR 0055).
#[test]
fn advance_board_time_keeps_a_reference_written_save_timestamp_phase() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.info.time_limit_sec = 20;
    let mut info = empty_info();
    info.board_time_hsec = 4321;
    let mut engine = Engine::from_board(board, info);

    engine.advance_board_time(99);
    assert_eq!(engine.info().board_time_sec, 0);
    assert_eq!(engine.info().board_time_hsec, 4321, "no fire yet");

    engine.advance_board_time(1);
    assert_eq!(engine.info().board_time_sec, 1);
    assert_eq!(engine.info().board_time_hsec, 4421);

    // `(now - counter + 6000) mod 6000` compares across the minute wrap.
    let mut board = board_with_object("@Mover\r#END\r");
    board.info.time_limit_sec = 20;
    let mut info = empty_info();
    info.board_time_hsec = 5950;
    let mut engine = Engine::from_board(board, info);

    engine.advance_board_time(99);
    assert_eq!(engine.info().board_time_sec, 0);
    assert_eq!(engine.info().board_time_hsec, 5950);

    engine.advance_board_time(1);
    assert_eq!(engine.info().board_time_sec, 1);
    assert_eq!(engine.info().board_time_hsec, 50);
}

// Reference: SRC/ELEMENTS.PAS:1485-1487 warns when
// `TimeLimitSec - 10 = BoardTimeSec` and queues priority 3.
#[test]
fn advance_board_time_warns_ten_seconds_before_the_limit() {
    let mut engine = timed_engine(20);
    for _ in 0..9 {
        engine.advance_board_time(100);
    }
    assert_eq!(engine.info().board_time_sec, 9);
    assert!(engine.messages().is_empty());
    assert!(engine.sounds().is_empty());

    engine.advance_board_time(100);
    assert_eq!(engine.info().board_time_sec, 10);
    assert_eq!(engine.messages().len(), 1);
    assert_eq!(engine.messages()[0], "Running out of time!");
    assert_last_sound(&engine, 3, SOUND_TIME_LIMIT_WARNING);

    // The warning is a one-shot second; later seconds stay silent.
    engine.advance_board_time(100);
    assert_eq!(engine.messages().len(), 1);
    assert_eq!(engine.sounds().len(), 1);
}

// Reference: SRC/ELEMENTS.PAS:1488-1489 damages the player after the limit
// through `DamageStat(0)`; non-lethal damage resets the board time
// (`SRC/GAME.PAS:1176`).
#[test]
fn advance_board_time_damages_the_player_past_the_limit() {
    let mut engine = timed_engine(5);
    for _ in 0..6 {
        engine.advance_board_time(100);
    }

    assert_eq!(engine.info().health, 90);
    assert_eq!(engine.info().board_time_sec, 0);
    assert!(engine.messages().iter().any(|message| message == "Ouch!"));
    assert_last_sound(&engine, 4, &[16, 1, 32, 1, 19, 1, 35, 1]);
}

// Reference: SRC/GAME.PAS:1195-1196 queues the death cue when the damage is
// lethal and does not reset `BoardTimeSec` (the reset is inside the
// `Health > 0` branch, SRC/GAME.PAS:1177-1178).
#[test]
fn advance_board_time_lethal_damage_queues_death_without_resetting_time() {
    let mut engine = timed_engine(5);
    engine.state_mut().info.health = 10;
    for _ in 0..5 {
        engine.advance_board_time(100);
    }
    assert_eq!(engine.info().health, 10);
    assert_eq!(engine.info().board_time_sec, 5);
    assert!(engine.messages().is_empty());
    assert!(engine.sounds().is_empty());

    engine.advance_board_time(100);
    assert_eq!(engine.info().health, 0);
    assert_eq!(engine.info().board_time_sec, 6);
    assert!(engine.messages().iter().any(|message| message == "Ouch!"));
    assert_last_sound(&engine, 5, SOUND_PLAYER_DEATH);
}

// Reference: `ElementPlayerTick` sets `GamePaused` on a re-enter and the
// play loop's paused branch skips the remaining stats for that cycle
// (`SRC/GAME.PAS:1519-1568`).
#[test]
fn tick_with_board_time_stops_stats_after_a_reenter() {
    let mut board = board_with_object("#SET TICKED\r#END\r");
    board.info.time_limit_sec = 1;
    board.info.reenter_when_zapped = true;
    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().info.board_time_sec = 1;
    // `BoardTimeHsec` is the timestamp of the last fire; one hundredth of
    // play time is left before the next one (`SRC/SOUNDS.PAS:168-178`).
    engine.advance_board_time(99);

    engine.tick_with_board_time(1).expect("tick");

    assert_eq!(engine.info().health, 90);
    assert!(!engine.flag_set("TICKED"));
    assert!(engine.state_mut().take_reentered());
}

// Reference: `ElementPlayerTick` runs the torch countdown before the
// time-limit block (`SRC/ELEMENTS.PAS:1459-1493`), so the later priority-3
// warning replaces the torch-expiry cue.
#[test]
fn tick_with_board_time_runs_torch_before_the_time_warning() {
    let mut engine = timed_engine(20);
    engine.state_mut().info.torch_ticks = 1;
    engine.state_mut().info.board_time_sec = 9;
    // One hundredth of play time before the next board-clock fire.
    engine.advance_board_time(99);

    engine.tick_with_board_time(1).expect("tick");

    assert_eq!(engine.info().torch_ticks, 0);
    assert_eq!(engine.info().board_time_sec, 10);
    assert_eq!(engine.sounds().len(), 2);
    assert_eq!(engine.sounds()[0].priority, 3);
    assert_eq!(
        engine.sounds()[0].pattern.steps(),
        SoundPattern::from_bytes(&[48, 1, 32, 1, 16, 1]).steps()
    );
    assert_last_sound(&engine, 3, SOUND_TIME_LIMIT_WARNING);
}

// Reference: the tick loop dispatches by tile element (`GAME.PAS:1570-1577`,
// `1587`), so a stat-backed `E_PLAYER` runs `ElementPlayerTick`
// (`ELEMENTS.PAS:1315-1496`). Its movement branch calls
// `MoveStat(0, X + delta, Y + delta)`, moving the real player relative to
// the clone (the observable black hole).
#[test]
fn stat_backed_player_tick_moves_stat_zero_from_the_clone() {
    let mut board = board_with_object("@Mover\r#END\r");
    let clone = add_tile_stat(
        &mut board,
        E_PLAYER,
        0x1F,
        6,
        5,
        Tile {
            element: E_EMPTY,
            color: 0x00,
        },
    );
    let mut engine = Engine::from_board(board, empty_info());
    engine.set_tick_input(TickInput {
        delta_x: 1,
        delta_y: 0,
        ..TickInput::default()
    });

    engine.tick_stat(clone).unwrap();

    assert_eq!(engine.player_position(), (7, 5));
    assert_eq!(engine.state().board.stats[clone].x, 6);
    assert_eq!(engine.state().board.stats[clone].y, 5);
    assert_eq!(engine.tile(1, 1).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_PLAYER);
    assert_eq!(engine.tile(7, 5).unwrap().element, E_PLAYER);
}

// Reference: `ElementPlayerTick` shoots from the ticking stat's `X`/`Y`
// (`ELEMENTS.PAS:1375-1379`), not from stat 0.
#[test]
fn stat_backed_player_tick_shoots_from_its_own_position() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.info.max_shots = 1;
    let clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 6, 5, Tile::default());
    let mut info = empty_info();
    info.ammo = 5;
    let mut engine = Engine::from_board(board, info);
    engine.set_tick_input(TickInput {
        shoot: true,
        direction_x: 1,
        direction_y: 0,
        ..TickInput::default()
    });

    engine.tick_stat(clone).unwrap();

    assert_eq!(engine.player_position(), (1, 1));
    assert_eq!(engine.info().ammo, 4);
    assert_eq!(engine.tile(7, 5).unwrap().element, E_BULLET);
    assert_last_sound(&engine, 2, &[64, 1, 48, 1, 32, 1]);
}

// Reference: `ElementMonitorTick` sets `GamePlayExitRequested` for
// `#27, A, E, H, N, P, Q, R, S, W, |` (`ELEMENTS.PAS:1497-1501`).
#[test]
fn stat_backed_monitor_tick_requests_an_exit_for_reference_keys() {
    let mut board = board_with_object("@Mover\r#END\r");
    let monitor = add_tile_stat(&mut board, E_MONITOR, 0x0F, 6, 5, Tile::default());
    let mut engine = Engine::from_board(board, empty_info());

    for key in [
        27, b'A', b'E', b'H', b'N', b'P', b'Q', b'R', b'S', b'W', b'|',
    ] {
        engine.set_tick_input(TickInput {
            key: Some(key),
            ..TickInput::default()
        });
        engine.tick_stat(monitor).unwrap();
        assert!(
            engine.take_monitor_exit_requested(),
            "key {key} should request an exit"
        );
    }

    engine.set_tick_input(TickInput {
        key: Some(b'X'),
        ..TickInput::default()
    });
    engine.tick_stat(monitor).unwrap();
    assert!(!engine.take_monitor_exit_requested());
}

// Reference: `OopPlaceTile` calls `AddStat` for a cycling target
// (`OOP.PAS:429-435`, `GAME.PAS:898-920`); a `#PUT PLAYER` tile is ticked
// by the stat loop.
#[test]
fn oop_put_player_creates_a_ticked_clone() {
    let board = board_with_object("#PUT E PLAYER\r#END\r");
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    let clone = engine.state().board.stats.len() - 1;
    assert_eq!(engine.tile(6, 5).unwrap().element, E_PLAYER);
    assert_eq!(engine.state().board.stats[clone].cycle, 1);
    engine.set_tick_input(TickInput {
        delta_x: 1,
        delta_y: 0,
        ..TickInput::default()
    });
    engine.tick_stat(clone).unwrap();
    assert_eq!(engine.player_position(), (7, 5));
}

// Reference: `#BECOME PLAYER` reuses the executing slot with the new
// element's cycle (`OOP.PAS:429-435`, `GAME.PAS:898-920`); the tile then
// ticks as a player clone.
#[test]
fn oop_become_player_creates_a_ticked_clone() {
    let board = board_with_object("#BECOME PLAYER\r#END\r");
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(5, 5).unwrap().element, E_PLAYER);
    assert_eq!(engine.state().board.stats[1].cycle, 1);
    engine.set_tick_input(TickInput {
        delta_x: 1,
        delta_y: 0,
        ..TickInput::default()
    });
    engine.tick_stat(1).unwrap();
    assert_eq!(engine.player_position(), (6, 5));
}

// Reference: `#CHANGE <from> PLAYER` places a cycling player tile through
// `OopPlaceTile` (`OOP.PAS:757-771`, `429-435`), which then ticks.
#[test]
fn oop_change_creates_a_ticked_player_clone() {
    let mut board = board_with_object("#CHANGE LION PLAYER\r#END\r");
    add_tile_stat(
        &mut board,
        E_LION,
        0x0C,
        7,
        5,
        Tile {
            element: E_NORMAL,
            color: 0x0E,
        },
    );
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    let clone = engine
        .state()
        .board
        .stats
        .iter()
        .enumerate()
        .find(|(stat_id, stat)| {
            engine
                .tile(stat.x as i16, stat.y as i16)
                .map(|tile| tile.element)
                == Some(E_PLAYER)
                && *stat_id != 0
        })
        .map(|(stat_id, _)| stat_id)
        .expect("a stat-backed player clone");
    engine.set_tick_input(TickInput {
        delta_x: 1,
        delta_y: 0,
        ..TickInput::default()
    });
    engine.tick_stat(clone).unwrap();
    assert_eq!(engine.player_position(), (8, 5));
}

// Reference: `.SAV` stores the live stat records, so a stat-backed player
// tile survives save/load (`GAME.PAS:152-213`).
#[test]
fn snapshot_preserves_a_stat_backed_player_tile() {
    let board = board_with_object("#PUT E PLAYER\r#END\r");
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    let snapshot = engine.snapshot();
    let bytes = serialize_world(&snapshot).expect("serialize");
    let parsed = parse_world(&bytes).expect("parse");
    let reloaded = Engine::new(&parsed).expect("reload");

    assert_eq!(reloaded.tile(6, 5).unwrap().element, E_PLAYER);
    let clone = reloaded.state().board.stats.len() - 1;
    assert_eq!(reloaded.state().board.stats[clone].cycle, 1);
}

// Reference: the board array includes the border row/column
// (`Tiles[0..61][0..26]`, `SRC/GAMEVARS.PAS:132`), so a player clone at the
// outer edge crosses like stat 0 (`SRC/ELEMENTS.PAS:1214-1256`).
#[test]
fn stat_backed_player_clone_crosses_the_outer_board_edge() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.info.neighbor_boards[3] = 1;
    let clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 60, 5, Tile::default());
    let mut neighbor = board_with_object("@Neighbor\r#END\r");
    neighbor.stats[0].x = 1;
    neighbor.stats[0].y = 1;

    let mut engine = Engine::from_board(board, empty_info());
    engine.boards.push(neighbor);
    engine.set_tick_input(TickInput {
        delta_x: 1,
        delta_y: 0,
        ..TickInput::default()
    });
    engine.tick_stat(clone).expect("clone tick");

    assert_eq!(engine.info().current_board, 1);
}

// Reference: `InputDeltaX/Y` are global, and a transporter/passage/edge
// touch zeroes them for every later stat in the cycle
// (`SRC/ELEMENTS.PAS:649-650`, `1090-1095`, `1251-1252`).
#[test]
fn clone_transporter_touch_zeroes_the_input_for_later_clones() {
    let mut board = board_with_object("@Mover\r#END\r");
    // Keep the clone clear of the fixture object at (5, 5) so the
    // transporter acts on the clone, not the overlapping object stat.
    let first = add_tile_stat(&mut board, E_PLAYER, 0x1F, 3, 5, Tile::default());
    let second = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let transporter = add_tile_stat(&mut board, E_TRANSPORTER, 0x0F, 4, 5, Tile::default());
    board.stats[transporter].step_x = 1;
    board.stats[transporter].step_y = 0;

    let mut engine = Engine::from_board(board, empty_info());
    let player = engine.player_position();
    engine.set_tick_input(TickInput {
        delta_x: 1,
        delta_y: 0,
        ..TickInput::default()
    });
    engine.tick_with_board_time(0).expect("tick");

    assert_eq!(engine.player_position(), player);
    assert_eq!(engine.state().board.stats[first].x, 3);
    assert_eq!(engine.state().board.stats[second].x, 10);
    assert_eq!(engine.state().board.stats[second].y, 5);
}

// Reference: `ElementDamagingTouch` passes the touching stat to
// `BoardAttack` (`SRC/ELEMENTS.PAS:80-83`), but `ElementPlayerTick` passes
// 0 for every `E_PLAYER` tick (`SRC/ELEMENTS.PAS:1391-1392`), so a
// stat-backed player clone damages stat 0 rather than itself.
#[test]
fn clone_damaging_touch_damages_the_player_like_the_reference() {
    let mut board = board_with_object("@Mover\r#END\r");
    let clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let _bear = add_tile_stat(&mut board, E_BEAR, 0x0E, 11, 5, Tile::default());
    let mut engine = Engine::from_board(board, empty_info());
    engine.set_tick_input(TickInput {
        delta_x: 1,
        delta_y: 0,
        ..TickInput::default()
    });

    engine.tick_stat(clone).expect("clone tick");

    assert_eq!(engine.info().health, 90);
    assert_eq!(engine.state().board.stats.len(), 4);
    assert!(
        !engine
            .state()
            .board
            .stats
            .iter()
            .any(|stat| stat.cycle == 3 && stat.x == 11 && stat.y == 5),
        "the bear stat should be removed"
    );
    // The clone's post-touch black-hole step moves stat 0 onto the tile
    // (`MoveStat(0, ...)`, `SRC/ELEMENTS.PAS:1390-1396`).
    assert_eq!(engine.tile(11, 5).unwrap().element, E_PLAYER);
    assert_eq!(engine.player_position(), (11, 5));
}

// Reference: `ElementBoardEdgeTouch` changes boards before calling the entry
// tile's `TouchProc` with source stat 0 for every `E_PLAYER` tick
// (`SRC/ELEMENTS.PAS:1238-1242`, `1391-1392`), so a clone crossing into a
// damaging tile damages the player.
#[test]
fn clone_edge_crossing_into_a_damaging_tile_damages_the_player() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.info.neighbor_boards[3] = 1;
    let clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 60, 5, Tile::default());

    let mut neighbor = board_with_object("@Neighbor\r#END\r");
    // The edge entry coordinate is stat 0's position (1, 1), not the
    // clone's; move the neighbor start away and put a bear there.
    neighbor.tiles[0][0] = Tile::default();
    neighbor.stats[0].x = 30;
    neighbor.stats[0].y = 12;
    let bear = add_tile_stat(&mut neighbor, E_BEAR, 0x0E, 1, 1, Tile::default());
    assert_eq!(bear, clone);

    let mut engine = Engine::from_board(board, empty_info());
    engine.boards.push(neighbor);
    engine.set_tick_input(TickInput {
        delta_x: 1,
        delta_y: 0,
        ..TickInput::default()
    });
    engine.tick_stat(clone).expect("clone tick");

    assert_eq!(engine.info().health, 90);
    assert_eq!(engine.info().current_board, 1);
    assert_eq!(engine.state().board.stats.len(), 3);
    assert_eq!(engine.tile(1, 1).unwrap().element, E_EMPTY);
    assert_eq!(engine.player_position(), (1, 1));
}

// Reference: a successful shot clears `InputDeltaX/Y`
// (`SRC/ELEMENTS.PAS:1381-1382`), so later player stats in the same cycle
// see no movement delta.
#[test]
fn successful_clone_shot_clears_the_input_delta() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.info.max_shots = 5;
    let clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 6, 5, Tile::default());
    let mut info = empty_info();
    info.ammo = 5;
    let mut engine = Engine::from_board(board, info);
    let mut input = TickInput {
        shoot: true,
        delta_x: 1,
        delta_y: 0,
        direction_x: 1,
        direction_y: 0,
        ..TickInput::default()
    };

    engine
        .tick_stat_with_input(clone, &mut input)
        .expect("clone tick");

    assert_eq!(engine.info().ammo, 4);
    assert_eq!(input.delta_x, 0);
    assert_eq!(input.delta_y, 0);
}

// Reference: stat 0 also clears `InputDeltaX/Y` after a successful shot
// (`SRC/ELEMENTS.PAS:1381-1382`), so a pending tick delta cannot leak into
// later clone/duplicator ticks.
#[test]
fn successful_player_shot_clears_the_pending_tick_delta() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.info.max_shots = 5;
    let mut info = empty_info();
    info.ammo = 5;
    let mut engine = Engine::from_board(board, info);
    engine.set_tick_input(TickInput {
        shoot: true,
        delta_x: 1,
        delta_y: 0,
        direction_x: 1,
        direction_y: 0,
        ..TickInput::default()
    });

    assert!(engine.shoot_player(1, 0));
    assert_eq!(engine.state().tick_input.delta_x, 0);
    assert_eq!(engine.state().tick_input.delta_y, 0);
}

// Reference: a clone touching a passage sets `GamePaused` and the loop skips
// the remaining stats (`SRC/GAME.PAS:1348`, `1519-1568`).
#[test]
fn clone_passage_teleport_sets_the_pause_signal() {
    let mut board = board_with_object("@Mover\r#END\r");
    add_tile_stat(&mut board, E_PLAYER, 0x1F, 5, 5, Tile::default());
    let passage = add_tile_stat(&mut board, E_PASSAGE, 0x0F, 6, 5, Tile::default());
    board.stats[passage].p3 = 1;

    let mut destination = board_with_object("@Destination\r#END\r");
    add_tile_stat(&mut destination, E_PASSAGE, 0x0F, 30, 20, Tile::default());

    let mut engine = Engine::from_board(board, empty_info());
    engine.boards.push(destination);
    engine.set_tick_input(TickInput {
        delta_x: 1,
        delta_y: 0,
        ..TickInput::default()
    });
    engine.tick_with_board_time(0).expect("tick");

    assert_eq!(engine.info().current_board, 1);
    assert!(engine.state_mut().take_passage_paused());
}

// Reference: `GamePlayLoop` calls `InputUpdate` at the cycle boundary and runs
// the stat loop from stat 0 (`SRC/GAME.PAS:1580-1591`). In monitor mode stat 0
// is the `E_MONITOR` tile (`1500-1502`), so `ElementMonitorTick` sees the key
// and sets `GamePlayExitRequested` before `GameTitleLoop` handles it
// (`SRC/ELEMENTS.PAS:1497-1501`). The exit stops the rest of the cycle
// (`SRC/GAME.PAS:1580-1592`).
#[test]
fn monitor_tick_stat_zero_sees_the_key_and_stops_the_cycle() {
    let board = board_with_object("@Mover\r#SET TICKED\r#END\r");
    let mut engine = Engine::from_board(board, empty_info());
    assert!(engine.enter_monitor());
    engine.state_mut().tick = 0;

    engine.set_monitor_input(Some(b'Q'));
    engine.tick_monitor().expect("monitor tick");

    assert!(engine.take_monitor_exit_requested());
    assert!(!engine.flag_set("TICKED"), "later stats must not tick");
}

// Reference: `ElementMonitorTick` only exits for
// `#27, A, E, H, N, P, Q, R, S, W, |` (`SRC/ELEMENTS.PAS:1497-1501`); every
// other key still reaches stat 0, and the rest of the cycle ticks
// (`SRC/GAME.PAS:1580-1591`). `?` is the play debug prompt, not a monitor exit.
#[test]
fn monitor_tick_stat_zero_sees_every_key_without_exiting_for_others() {
    for key in *b"?XB" {
        let board = board_with_object("@Mover\r#SET TICKED\r#END\r");
        let mut engine = Engine::from_board(board, empty_info());
        assert!(engine.enter_monitor());
        engine.state_mut().tick = 0;

        engine.set_monitor_input(Some(key));
        engine.tick_monitor().expect("monitor tick");

        assert!(
            !engine.take_monitor_exit_requested(),
            "key {key} is not a monitor exit key"
        );
        assert!(
            engine.flag_set("TICKED"),
            "key {key}: the rest of the cycle ticks"
        );
    }
}

// Reference: `GamePlayExitRequested` exits the play loop immediately
// (`SRC/GAME.PAS:1580-1592`), so later stats in that cycle do not tick.
#[test]
fn monitor_exit_stops_the_rest_of_the_cycle() {
    let mut board = board_with_object("@Mover\r#END\r");
    add_tile_stat(&mut board, E_MONITOR, 0x0F, 5, 5, Tile::default());
    add_object_stat(&mut board, "#SET TICKED\r#END\r", 6, 5);

    let mut engine = Engine::from_board(board, empty_info());
    engine.set_tick_input(TickInput {
        key: Some(b'Q'),
        ..TickInput::default()
    });
    engine.tick_with_board_time(0).expect("tick");

    assert!(engine.take_monitor_exit_requested());
    assert!(!engine.flag_set("TICKED"));
}

// Reference: the re-enter continuation checks `Walkable` only; `E_PLAYER`
// is not walkable (`SRC/ELEMENTS.PAS:1396`, `1522-1584`), so it must not
// step onto a stat-backed player clone.
#[test]
fn reenter_continuation_does_not_step_onto_a_player_clone() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.info.reenter_when_zapped = true;
    board.info.start_player_x = 1;
    board.info.start_player_y = 1;
    board.stats[0].x = 2;
    board.stats[0].y = 2;
    board.tiles[0][0] = Tile::default();
    board.tiles[1][1] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    add_tile_stat(&mut board, E_PLAYER, 0x1F, 2, 1, Tile::default());
    add_tile_stat(&mut board, E_BEAR, 0x0E, 3, 2, Tile::default());

    let mut engine = Engine::from_board(board, empty_info());
    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_eq!(engine.player_position(), (1, 1));
    assert!(engine.state_mut().take_reentered());
}

// Reference: `ElementPlayerTick` toggles the global
// `ElementDefs[E_PLAYER].Character` once per player stat tick
// (`SRC/ELEMENTS.PAS:1322-1326`), so two clones flip it twice per cycle.
#[test]
fn player_character_toggles_once_per_player_stat_tick() {
    let mut board = board_with_object("@Mover\r#END\r");
    let clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());

    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().info.energizer_ticks = 10;

    // Stat 0 + one clone = two toggles per cycle, so the character returns
    // to `#2` every cycle. A stat-0-only implementation would alternate
    // `#1`/`#2` instead.
    engine.tick_with_board_time(0).expect("tick");
    assert_eq!(engine.player_character(), 2);
    assert_eq!(engine.tile(10, 5).unwrap().color, 0x0F);

    engine.tick_with_board_time(0).expect("tick");
    assert_eq!(engine.player_character(), 2);
    assert_eq!(engine.tile(10, 5).unwrap().color, 0x3F);
    assert_eq!(engine.state().board.stats[clone].x, 10);
}

// Reference: `ElementPlayerTick` runs the end-of-tick `TorchTicks` and
// `EnergizerTicks` countdowns inside every `E_PLAYER` stat tick, not just stat
// 0 (`SRC/ELEMENTS.PAS:1315`, `1459-1479`). A stat-backed player clone therefore
// drains the shared countdowns once per clone per cycle. The inventory is
// `docs/spec/div-096-per-clone-inventory.md`.
#[test]
fn player_clone_drains_the_shared_torch_and_energizer_countdowns() {
    let mut board = board_with_object("@Mover\r#END\r");
    let clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().info.torch_ticks = 200;
    engine.state_mut().info.energizer_ticks = 20;

    engine.tick_stat(clone).expect("clone tick");

    // One decrement each; neither hits a cue boundary (199 is not a multiple of
    // 40, 19 is not 10 or 0).
    assert_eq!(engine.info().torch_ticks, 199);
    assert_eq!(engine.info().energizer_ticks, 19);
}

// Reference: the `TorchTicks` block queues priority 3 on expiry
// (`SRC/ELEMENTS.PAS:1461-1464`) and the `EnergizerTicks` block queues priority
// 9 at 10 (`1473-1474`); the torch block runs first (`1459-1479`). Both run for
// a stat-backed player clone.
#[test]
fn player_clone_queues_the_reference_torch_and_energizer_cues() {
    let mut board = board_with_object("@Mover\r#END\r");
    let clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().info.torch_ticks = 1;
    engine.state_mut().info.energizer_ticks = 11;

    engine.tick_stat(clone).expect("clone tick");

    assert_eq!(engine.info().torch_ticks, 0);
    assert_eq!(engine.info().energizer_ticks, 10);
    assert_eq!(
        engine
            .sounds()
            .iter()
            .map(|request| request.priority)
            .collect::<Vec<_>>(),
        vec![3, 9]
    );
    assert_last_sound(
        &engine,
        9,
        &[32, 3, 26, 3, 23, 3, 22, 3, 21, 3, 19, 3, 16, 3],
    );
}

// Reference: the energizer expiry writes `Board.Tiles[X][Y].Color` for the
// ticking stat (`SRC/ELEMENTS.PAS:1476-1477`), so a player clone restores its
// own tile rather than stat 0's.
#[test]
fn player_clone_energizer_expiry_resets_its_own_tile() {
    let mut board = board_with_object("@Mover\r#END\r");
    let clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    board.tiles[0][0].color = 0x3F;
    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().info.energizer_ticks = 1;

    engine.tick_stat(clone).expect("clone tick");

    assert_eq!(engine.info().energizer_ticks, 0);
    assert_eq!(
        engine.tile(10, 5).unwrap().color,
        element_def(E_PLAYER).color
    );
    // Stat 0 did not tick, so its energized color is untouched.
    assert_eq!(engine.tile(1, 1).unwrap().color, 0x3F);
}

// Reference: the health-zero branch does not return; the same
// `ElementPlayerTick` call still reaches the countdowns (`SRC/ELEMENTS.PAS:1340-1350`,
// `1459-1479`). The death tick drains the counters even though
// `SoundBlockQueueing` drops its cues (`SRC/SOUNDS.PAS:62`).
#[test]
fn player_clone_drains_the_countdowns_on_a_health_zero_tick() {
    let mut board = board_with_object("@Mover\r#END\r");
    let clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let mut info = empty_info();
    info.health = 0;
    let mut engine = Engine::from_board(board, info);
    engine.state_mut().info.torch_ticks = 200;
    engine.state_mut().info.energizer_ticks = 20;

    engine.tick_stat(clone).expect("clone tick");

    assert_eq!(engine.info().torch_ticks, 199);
    assert_eq!(engine.info().energizer_ticks, 19);
    assert!(engine.state().sound_block_queueing);
    assert!(engine.sounds().is_empty());
}

// Reference: the 40-tick torch boundary calls `GameUpdateSidebar`
// (`SRC/ELEMENTS.PAS:1466-1467`) inside every `ElementPlayerTick`, so a clone
// tick refreshes a stale `#ENDGAME` sidebar health just like stat 0.
#[test]
fn player_clone_torch_boundary_refreshes_the_sidebar() {
    let mut board = board_with_object("@Mover\r#END\r");
    let clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let mut engine = Engine::from_board(board, empty_info());
    // Seed the buffer with the pre-death health, then zero health without a
    // sidebar write, like `#ENDGAME` (`SRC/OOP.PAS:695-697`).
    let mut screen = crate::tui::render::ScreenBuffer::rebuild(&engine);
    engine.state_mut().clear_screen_events();
    engine.state_mut().info.health = 0;
    engine.state_mut().info.torch_ticks = 41;
    assert_eq!(sidebar_health_text(&screen), ['1', '0', '0', ' ']);

    engine.tick_stat(clone).expect("clone tick");

    assert_eq!(engine.info().torch_ticks, 40);
    apply_screen_events(&mut engine, &mut screen);
    assert_eq!(sidebar_health_text(&screen), ['0', ' ', '0', ' ']);
}

#[test]
fn snapshot_preserves_world_and_board_trailing_bytes() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.trailing = b"board-tail".to_vec();
    let world = World {
        info: empty_info(),
        boards: vec![board],
        trailing: b"world-tail".to_vec(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let engine = Engine::new(&world).expect("engine from world");

    let snapshot = engine.snapshot();
    assert_eq!(snapshot.trailing, b"world-tail");
    assert_eq!(snapshot.boards[0].trailing, b"board-tail");

    let bytes = serialize_world(&snapshot).expect("serialize snapshot");
    let parsed = parse_world(&bytes).expect("parse snapshot");
    assert_eq!(parsed.trailing, b"world-tail");
    assert_eq!(parsed.boards[0].trailing, b"board-tail");
}

// A `from_board` caller can pass an inconsistent current-board index; the
// snapshot clamps it to board 0 so the saved file stays loadable.
#[test]
fn snapshot_clamps_an_out_of_range_current_board_to_zero() {
    let mut info = empty_info();
    info.current_board = 3;
    let engine = Engine::from_board(board_with_object("@Mover\r#END\r"), info);

    let snapshot = engine.snapshot();
    assert_eq!(snapshot.info.current_board, 0);
    assert_eq!(snapshot.boards[0], engine.board().clone());
}

// Reference: `ElementPlayerTick` runs the key `case` for every player stat
// after the movement branch (`SRC/ELEMENTS.PAS:1407-1456`). `T` consumes a
// torch only while `TorchTicks <= 0` (`1409-1429`), so the first clone lights
// it and the next clone sees a burning torch; the end-of-tick countdowns still
// run for both (`1459-1479`).
#[test]
fn player_clone_key_t_uses_one_torch_for_the_cycle() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.info.is_dark = true;
    let _first = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let _second = add_tile_stat(&mut board, E_PLAYER, 0x1F, 12, 5, Tile::default());
    let mut info = empty_info();
    info.torches = 2;
    let mut engine = Engine::from_board(board, info);
    engine.set_tick_input(TickInput {
        key: Some(b'T'),
        ..TickInput::default()
    });

    engine.tick_with_board_time(0).expect("tick");

    assert_eq!(engine.info().torches, 1);
    // The first clone sets 200 and both clones drain the shared countdown.
    assert_eq!(engine.info().torch_ticks, TORCH_DURATION - 2);
}

// Reference: the `T` branch (`SRC/ELEMENTS.PAS:1407-1430`) has no health
// guard, and the health-zero branch (`1340-1349`) does not return, so a dead
// player stat can still light a torch.
#[test]
fn player_clone_key_t_lights_a_torch_while_dead() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.info.is_dark = true;
    let clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let mut info = empty_info();
    info.health = 0;
    info.torches = 1;
    let mut engine = Engine::from_board(board, info);
    engine.set_tick_input(TickInput {
        key: Some(b'T'),
        ..TickInput::default()
    });

    engine.tick_stat(clone).expect("clone tick");

    assert_eq!(engine.info().torches, 0);
    assert_eq!(engine.info().torch_ticks, TORCH_DURATION - 1);
}

// Reference: `B` toggles `SoundEnabled`, clears the queue, and rewrites
// `InputKeyPressed := ' '` (`SRC/ELEMENTS.PAS:1441-1446`). The next player stat
// in the cycle sees Space and takes the shoot branch (`1351-1385`), so the
// toggle happens once and the clone fires.
#[test]
fn player_clone_key_b_rewrites_to_space_and_the_next_clone_shoots() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.info.max_shots = 5;
    let first = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let second = add_tile_stat(&mut board, E_PLAYER, 0x1F, 12, 5, Tile::default());
    let mut info = empty_info();
    info.ammo = 5;
    let mut engine = Engine::from_board(board, info);
    let mut input = TickInput {
        key: Some(b'B'),
        direction_x: 1,
        ..TickInput::default()
    };

    engine
        .tick_stat_with_input(first, &mut input)
        .expect("first clone tick");

    assert_eq!(
        engine.take_player_key_requests(),
        vec![PlayerKeyRequest::ToggleSound]
    );
    assert_eq!(input.key, Some(b' '));
    assert_eq!(engine.info().ammo, 5);

    engine
        .tick_stat_with_input(second, &mut input)
        .expect("second clone tick");

    assert_eq!(engine.info().ammo, 4);
    assert_eq!(engine.tile(13, 5).unwrap().element, E_BULLET);
    assert!(engine.take_player_key_requests().is_empty());
}

// Reference: `Q`/`#27` calls `GamePromptEndPlay`, which clears
// `InputKeyPressed := #0` (`SRC/ELEMENTS.PAS:1302-1313`, `1431-1433`), so only
// the first player stat in the cycle requests the prompt.
#[test]
fn player_clone_key_q_requests_end_play_once() {
    let mut board = board_with_object("@Mover\r#END\r");
    let _first = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let _second = add_tile_stat(&mut board, E_PLAYER, 0x1F, 12, 5, Tile::default());
    let mut engine = Engine::from_board(board, empty_info());
    engine.set_tick_input(TickInput {
        key: Some(b'Q'),
        ..TickInput::default()
    });

    engine.tick_with_board_time(0).expect("tick");

    assert_eq!(
        engine.take_player_key_requests(),
        vec![PlayerKeyRequest::EndPlay]
    );
}

// Reference: `Esc` (`#27`) is the other `GamePromptEndPlay` key
// (`SRC/ELEMENTS.PAS:1431-1433`).
#[test]
fn player_clone_key_escape_requests_end_play() {
    let mut board = board_with_object("@Mover\r#END\r");
    let clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let mut engine = Engine::from_board(board, empty_info());
    engine.set_tick_input(TickInput {
        key: Some(27),
        ..TickInput::default()
    });

    engine.tick_stat(clone).expect("clone tick");

    assert_eq!(
        engine.take_player_key_requests(),
        vec![PlayerKeyRequest::EndPlay]
    );
}

// Reference: `S` calls `GameWorldSave('Save game:', ...)` from the player key
// `case` (`SRC/ELEMENTS.PAS:1434-1436`); the port opens its one-shot save
// prompt after the cycle.
#[test]
fn player_clone_key_s_requests_the_save_prompt_once() {
    let mut board = board_with_object("@Mover\r#END\r");
    let _first = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let _second = add_tile_stat(&mut board, E_PLAYER, 0x1F, 12, 5, Tile::default());
    let mut engine = Engine::from_board(board, empty_info());
    engine.set_tick_input(TickInput {
        key: Some(b'S'),
        ..TickInput::default()
    });

    engine.tick_with_board_time(0).expect("tick");

    assert_eq!(
        engine.take_player_key_requests(),
        vec![PlayerKeyRequest::Save]
    );
}

// Reference: `P` sets `GamePaused := true` only while healthy
// (`SRC/ELEMENTS.PAS:1437-1440`), and `GamePlayLoop` checks `GamePaused` before
// every stat (`SRC/GAME.PAS:1519-1576`): the first healthy player clone
// pauses the cycle and stops BEFORE the second clone can tick.
#[test]
fn player_clone_key_p_requests_pause_only_while_healthy() {
    let mut board = board_with_object("@Mover\r#END\r");
    let _first = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let _second = add_tile_stat(&mut board, E_PLAYER, 0x1F, 12, 5, Tile::default());
    let mut engine = Engine::from_board(board, empty_info());
    engine.set_tick_input(TickInput {
        key: Some(b'P'),
        ..TickInput::default()
    });

    engine.tick_with_board_time(0).expect("tick");

    assert!(engine.is_paused());
    assert_eq!(
        engine.take_player_key_requests(),
        vec![PlayerKeyRequest::Pause]
    );

    let mut board = board_with_object("@Mover\r#END\r");
    let _clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let mut info = empty_info();
    info.health = 0;
    let mut engine = Engine::from_board(board, info);
    engine.set_tick_input(TickInput {
        key: Some(b'P'),
        ..TickInput::default()
    });

    engine.tick_with_board_time(0).expect("tick");

    assert!(engine.take_player_key_requests().is_empty());
}

// Reference: `H` displays `GAME.HLP` with the `Playing ZZT` title and `F`
// displays `ORDER.HLP` (`SRC/ELEMENTS.PAS:1447-1452`); the text window blocks
// until it closes, so only the first player stat requests it.
#[test]
fn player_clone_keys_h_and_f_request_the_reference_help_files() {
    for (key, expected) in [
        (b'H', PlayerKeyRequest::Help(PlayerHelpFile::Game)),
        (b'F', PlayerKeyRequest::Help(PlayerHelpFile::Order)),
    ] {
        let mut board = board_with_object("@Mover\r#END\r");
        let _first = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
        let _second = add_tile_stat(&mut board, E_PLAYER, 0x1F, 12, 5, Tile::default());
        let mut engine = Engine::from_board(board, empty_info());
        engine.set_tick_input(TickInput {
            key: Some(key),
            ..TickInput::default()
        });

        engine.tick_with_board_time(0).expect("tick");

        assert_eq!(engine.take_player_key_requests(), vec![expected]);
    }
}

// Reference: `?` runs `GameDebugPrompt`, then `InputKeyPressed := #0`
// (`SRC/ELEMENTS.PAS:1453-1456`), so the prompt opens once per cycle.
#[test]
fn player_clone_key_question_requests_the_debug_prompt_once() {
    let mut board = board_with_object("@Mover\r#END\r");
    let _first = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let _second = add_tile_stat(&mut board, E_PLAYER, 0x1F, 12, 5, Tile::default());
    let mut engine = Engine::from_board(board, empty_info());
    engine.set_tick_input(TickInput {
        key: Some(b'?'),
        ..TickInput::default()
    });

    engine.tick_with_board_time(0).expect("tick");

    assert_eq!(
        engine.take_player_key_requests(),
        vec![PlayerKeyRequest::DebugPrompt]
    );
}

// Reference: the key `case` only matches `T`, `#27`/`Q`, `S`, `P`, `B`, `H`,
// `F`, and `?` (`SRC/ELEMENTS.PAS:1407-1456`).
#[test]
fn player_clone_key_case_ignores_other_keys() {
    let mut board = board_with_object("@Mover\r#END\r");
    let clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let mut engine = Engine::from_board(board, empty_info());
    engine.set_tick_input(TickInput {
        key: Some(b'X'),
        ..TickInput::default()
    });

    engine.tick_stat(clone).expect("clone tick");

    assert!(engine.take_player_key_requests().is_empty());
}

// Reference: `ElementPlayerTick` ends with the time block
// (`SRC/ELEMENTS.PAS:1481-1493`), so every player stat runs it.
// `SoundHasTimeElapsed` compares the DOS wall clock with `BoardTimeHsec` and
// fires once per hundredth (`SRC/SOUNDS.PAS:156-182`); priming the runtime
// clock to the fire threshold makes a single clone tick advance
// `BoardTimeSec`.
#[test]
fn player_clone_runs_the_time_block_when_the_clock_has_elapsed() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.info.time_limit_sec = 30;
    let clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().board_clock_hsec = 100;
    assert_eq!(engine.info().board_time_hsec, 0);

    engine.tick_stat(clone).expect("clone tick");

    assert_eq!(engine.info().board_time_sec, 1);
    assert_eq!(
        engine.info().board_time_hsec,
        100,
        "the time block stores the timestamp of the fire"
    );
}

// Reference: past `TimeLimitSec`, the time block calls `DamageStat(0)`
// (`SRC/ELEMENTS.PAS:1488-1489`); `DamageStat` subtracts 10 health and resets
// `BoardTimeSec` after non-lethal damage (`SRC/GAME.PAS:1168-1196`). A clone's
// time block therefore damages the real player.
#[test]
fn player_clone_time_block_damages_stat_zero_past_the_limit() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.info.time_limit_sec = 1;
    let clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().info.board_time_sec = 1;
    engine.state_mut().board_clock_hsec = 100;

    engine.tick_stat(clone).expect("clone tick");

    assert_eq!(engine.info().health, 90);
    assert_eq!(engine.info().board_time_sec, 0);
}

// Reference: the movement branch writes `PlayerDirX/Y := InputDeltaX/Y` before
// the touch (`SRC/ELEMENTS.PAS:1388-1389`). `PlayerDirX/Y` is the shared
// process global (`SRC/GAMEVARS.PAS:151`), so a clone move updates it.
#[test]
fn player_clone_movement_writes_the_shared_player_direction() {
    let mut board = board_with_object("@Mover\r#END\r");
    let clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let mut engine = Engine::from_board(board, empty_info());
    assert_eq!(engine.player_dir(), None);

    engine.set_tick_input(TickInput {
        delta_x: 0,
        delta_y: 1,
        ..TickInput::default()
    });
    engine.tick_stat(clone).expect("clone tick");

    assert_eq!(engine.player_dir(), Some((0, 1)));
}

// Reference: `PlayerDirX/Y` is shared by every player stat tick
// (`SRC/GAMEVARS.PAS:151`, `SRC/ELEMENTS.PAS:1351-1357`, `1388-1389`). The
// first clone moves right and writes the direction; the second clone has the
// Space key and no delta, so it must shoot right using that shared value.
#[test]
fn player_clone_space_shot_uses_the_shared_direction_from_an_earlier_clone() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.info.max_shots = 5;
    let first = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let second = add_tile_stat(&mut board, E_PLAYER, 0x1F, 12, 5, Tile::default());
    let mut info = empty_info();
    info.ammo = 5;
    let mut engine = Engine::from_board(board, info);
    let mut input = TickInput {
        delta_x: 1,
        ..TickInput::default()
    };

    engine
        .tick_stat_with_input(first, &mut input)
        .expect("first clone tick");
    assert_eq!(engine.player_dir(), Some((1, 0)));

    input.delta_x = 0;
    input.key = Some(b' ');
    engine
        .tick_stat_with_input(second, &mut input)
        .expect("second clone tick");

    assert_eq!(engine.info().ammo, 4);
    assert_eq!(engine.tile(13, 5).unwrap().element, E_BULLET);
}

// Reference: the health-zero branch does not return; the same tick still runs
// the shoot branch (`SRC/ELEMENTS.PAS:1340-1350`, `1351-1385`). A Space key with
// a stored `PlayerDirX/Y` still fires while dead, and the shot branch has no
// health guard.
#[test]
fn dead_player_clone_still_takes_the_space_shoot_branch() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.info.max_shots = 5;
    let clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let mut info = empty_info();
    info.health = 0;
    info.ammo = 5;
    let mut engine = Engine::from_board(board, info);
    engine.set_tick_input(TickInput {
        key: Some(b' '),
        direction_x: 1,
        ..TickInput::default()
    });

    engine.tick_stat(clone).expect("clone tick");

    assert_eq!(engine.info().ammo, 4);
    assert_eq!(engine.tile(11, 5).unwrap().element, E_BULLET);
    assert!(engine.state().sound_block_queueing);
    assert!(engine.sounds().is_empty());
}

// Reference: the movement branch plays the direct `Sound(110)` blip whenever
// the touch leaves the delta intact, before the walkability check
// (`SRC/ELEMENTS.PAS:1393-1403`), so a walkable and a blocked move both click.
#[test]
fn player_clone_requests_a_movement_blip_for_walkable_and_blocked_moves() {
    let mut board = board_with_object("@Mover\r#END\r");
    let clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    let mut engine = Engine::from_board(board, empty_info());
    engine.set_tick_input(TickInput {
        delta_x: 1,
        ..TickInput::default()
    });

    engine.tick_stat(clone).expect("walkable clone tick");
    assert_eq!(engine.take_movement_blips(), 1);

    // A solid tile leaves the delta intact, so the blip still plays.
    engine.state_mut().board.tiles[4][11] = Tile {
        element: E_SOLID,
        color: 0x07,
    };
    engine.set_tick_input(TickInput {
        delta_x: 1,
        ..TickInput::default()
    });
    engine.tick_stat(clone).expect("blocked clone tick");
    assert_eq!(engine.take_movement_blips(), 1);
}

// Reference: `SoundQueue` sets `SoundIsPlaying`, and the direct blip is gated
// by `not SoundIsPlaying` (`SRC/SOUNDS.PAS:60-79`,
// `SRC/ELEMENTS.PAS:1393-1403`). A gem touch queues a sound and leaves the
// delta intact (`SRC/ELEMENTS.PAS:1082`), so the clone's blip is suppressed.
#[test]
fn player_clone_movement_blip_is_suppressed_while_a_queued_sound_plays() {
    let mut board = board_with_object("@Mover\r#END\r");
    let clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    board.tiles[4][10] = Tile {
        element: E_GEM,
        color: 0x0F,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.set_tick_input(TickInput {
        delta_x: 1,
        ..TickInput::default()
    });

    engine.tick_stat(clone).expect("clone tick");

    assert_eq!(engine.info().gems, 1);
    assert!(!engine.sounds().is_empty());
    assert_eq!(engine.take_movement_blips(), 0);
}

// Reference: a touch that zeroes the input delta skips the blip
// (`SRC/ELEMENTS.PAS:1393-1403`; `ElementTransporterTouch` clears the delta at
// `649-650`).
#[test]
fn player_clone_movement_blip_is_skipped_for_a_cancelled_delta() {
    let mut board = board_with_object("@Mover\r#END\r");
    let clone = add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 5, Tile::default());
    board.tiles[4][10] = Tile {
        element: E_TRANSPORTER,
        color: 0x0F,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.set_tick_input(TickInput {
        delta_x: 1,
        ..TickInput::default()
    });

    engine.tick_stat(clone).expect("clone tick");

    assert_eq!(engine.take_movement_blips(), 0);
}
