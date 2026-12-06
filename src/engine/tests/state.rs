use super::*;

// Reference: the title loop changes to board 0 and replaces stat 0 with
// `E_MONITOR` (`GAME.PAS:1620`, `1500-1502`); leaving restores `E_PLAYER`
// (`GAME.PAS:1604-1605`).
#[test]
fn monitor_mode_switches_to_board_zero_and_restores_the_player_tile() {
    let mut info = empty_info();
    info.current_board = 1;
    let mut title = board_with_object("@Title\r#END\r");
    title.name = PascalString::new("Title");
    let mut play = board_with_object("@Play\r#END\r");
    play.name = PascalString::new("Play");
    let world = World {
        info,
        boards: vec![title, play],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).unwrap();
    assert_eq!(engine.info().current_board, 1);

    assert!(engine.enter_monitor());
    assert!(engine.is_monitor_mode());
    assert_eq!(engine.info().current_board, 0);
    let (x, y) = engine.player_position();
    assert_eq!(engine.tile(x, y).unwrap().element, E_MONITOR);

    // A snapshot taken from the menu must not persist the monitor glyph.
    let snapshot = engine.snapshot();
    let row = (y - 1) as usize;
    let column = (x - 1) as usize;
    assert_eq!(snapshot.boards[0].tiles[row][column].element, E_PLAYER);

    assert!(engine.leave_monitor(1));
    assert!(!engine.is_monitor_mode());
    assert_eq!(engine.info().current_board, 1);
    assert_eq!(engine.tile(1, 1).unwrap().element, E_PLAYER);
}

// Reference: `GameTitleLoop` calls `GamePlayLoop` with `GamePaused = false`
// (`SRC/GAME.PAS:1619-1626`), so board-0 stats tick (`SRC/GAME.PAS:1570-1591`).
// Stat 0 is `E_MONITOR` (`SRC/GAME.PAS:1500-1502`), so `ElementPlayerTick`'s
// torch/energizer/board-time/game-over work does not run
// (`SRC/ELEMENTS.PAS:1459-1493`). ADR 0052.
#[test]
fn monitor_ticks_move_board_zero_stats_without_player_timers() {
    let mut board = board_with_player();
    board.tiles[11][34] = Tile {
        element: E_STAR,
        color: 0x0F,
    };
    let mut star = empty_stat(35, 12);
    star.p2 = 20;
    board.stats.push(star);
    let mut info = empty_info();
    info.health = 0;
    info.torch_ticks = 40;
    info.energizer_ticks = 40;
    let mut engine = Engine::from_board(board, info);
    assert!(engine.enter_monitor());

    engine.tick_monitor().expect("monitor tick");
    engine.tick_monitor().expect("monitor tick");

    let star_positions: Vec<(i16, i16)> = (1..=60)
        .flat_map(|x| (1..=25).map(move |y| (x, y)))
        .filter(|&(x, y)| engine.tile(x, y).map(|tile| tile.element) == Some(E_STAR))
        .collect();
    assert_eq!(star_positions.len(), 1, "the star survives the tick");
    assert_ne!(
        star_positions[0],
        (35, 12),
        "the monitor tick moves the board-0 star"
    );
    assert_eq!(engine.tile(35, 12).expect("vacated tile").element, E_EMPTY);
    assert_eq!(engine.info().torch_ticks, 40);
    assert_eq!(engine.info().energizer_ticks, 40);
    assert!(
        engine.message_state().is_none(),
        "the monitor does not show the player game-over line"
    );
}

// Reference: Town's board 0 is the "Introduction Screen"; `GameTitleLoop` ticks
// its cycle-3 centipede/bomb stats (`SRC/GAME.PAS:1619-1626`, `1570-1591`).
// Local-only because `test-worlds/` is licensed material.
#[test]
#[ignore = "local-only: requires test-worlds/TOWN.ZZT"]
fn town_title_board_stats_move_in_monitor_mode() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("test-worlds/TOWN.ZZT");
    let data = std::fs::read(&path).expect("read TOWN.ZZT");
    let world = parse_world(&data).expect("parse TOWN.ZZT");
    let mut engine = Engine::new(&world).expect("build engine");
    assert!(engine.enter_monitor());
    let before: Vec<(u8, u8)> = engine
        .state()
        .board
        .stats
        .iter()
        .skip(1)
        .map(|stat| (stat.x, stat.y))
        .collect();

    for _ in 0..6 {
        engine.tick_monitor().expect("monitor tick");
    }

    let after: Vec<(u8, u8)> = engine
        .state()
        .board
        .stats
        .iter()
        .skip(1)
        .map(|stat| (stat.x, stat.y))
        .collect();
    assert_ne!(before, after, "Town title-board stats should move");
}

// Reference: a title stat's multi-line text opens `TextWindowSelect` inside
// the stat tick (`SRC/OOP.PAS:831-845`); closing it resumes the remaining stats
// in the same cycle (`SRC/GAME.PAS:1570-1591`).
#[test]
fn tick_monitor_resumes_the_cycle_after_a_title_text_window() {
    let mut board = board_with_object("@obj\rLine one\rLine two\r#end\r");
    add_object_stat(&mut board, "@later\r#end\r", 10, 10);
    let mut engine = Engine::from_board(board, empty_info());
    assert!(engine.enter_monitor());
    // The test controls the cycle phase; `enter_monitor` randomizes it like
    // `GamePlayLoop` (`SRC/GAME.PAS:1515`, DIV-104).
    engine.state_mut().tick = 0;

    engine.tick_monitor().expect("monitor tick");
    assert!(engine.text_window().is_some());
    assert!(engine.cycle_resume_pending());
    assert_eq!(engine.state().tick, 1);

    engine.close_text_window();
    engine.tick_monitor().expect("resume the monitor cycle");
    assert!(!engine.cycle_resume_pending());
    assert!(engine.text_window().is_none());
    assert_eq!(
        engine.state().tick,
        1,
        "the resume must not advance the tick counter"
    );
}

// Reference: `GamePlayLoop` calls `DisplayMessage(0, '')` on every entry
// (`SRC/GAME.PAS:1504`), including after a title modal; the port clears the
// message and applies the removed timer's stat shift before the next cycle.
#[test]
fn clear_message_removes_the_title_message_and_timer() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    assert!(engine.enter_monitor());
    engine.state.display_message(200, "Title");
    engine.tick_monitor().expect("monitor tick");
    assert!(engine.message_state().is_some());

    engine.clear_message();
    assert!(engine.message_state().is_none());
    assert!(engine.state.stat_at(0, 0).is_none());
    assert_eq!(engine.state().board.stats.len(), engine.objects().len());
}

// Reference: each `GamePlayLoop` entry reasserts the monitor tile under stat 0
// and clears the message line (`SRC/GAME.PAS:1500-1506`); the port does the same
// when a title modal returns to the monitor.
#[test]
fn refresh_monitor_restores_the_monitor_tile_and_clears_the_message() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    engine.seed_rng(12345);
    assert!(engine.enter_monitor());
    // `enter_monitor` consumes the first `Random(100)`; the test controls the
    // cycle phase for the `tick_monitor` assertion.
    engine.state_mut().tick = 0;
    let (x, y) = engine.player_position();
    engine.state_mut().board.tiles[(y - 1) as usize][(x - 1) as usize] = Tile::default();
    engine.state.display_message(200, "Title");
    engine.tick_monitor().expect("monitor tick");
    assert!(engine.message_state().is_some());
    assert_eq!(engine.state().tick, 1);

    engine.refresh_monitor();
    assert_eq!(engine.tile(x, y).expect("stat-0 tile").element, E_MONITOR);
    assert!(engine.message_state().is_none());
    // Reference: each `GamePlayLoop` entry runs `CurrentTick := Random(100)`
    // (`SRC/GAME.PAS:1515`); seed 12345's second `Random(100)` is 63 (computed
    // independently from the TP 5.5 LCG, not with `Rng`).
    assert_eq!(engine.state().tick, 63);
    assert_eq!(engine.state().board.stats.len(), engine.objects().len());
}

// A direct-play `--configure` launch never enters monitor mode; the refresh
// helper must not write the monitor glyph into a play board.
#[test]
fn refresh_monitor_ignores_a_non_monitor_engine() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    let (x, y) = engine.player_position();

    engine.refresh_monitor();
    assert_eq!(engine.tile(x, y).expect("stat-0 tile").element, E_PLAYER);
    assert!(!engine.is_monitor_mode());
}

// Reference: `GamePlayLoop` restores stat 0's player tile on every exit,
// including a command key that opens a title modal (`SRC/GAME.PAS:1604-1605`);
// the same exit runs `SoundClearQueue` (`1594`) and resets
// `SoundBlockQueueing` (`1607`). Monitor mode stays set so the TUI can reassert
// the monitor tile on return.
#[test]
fn suspend_monitor_restores_the_player_tile_without_leaving_monitor_mode() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    assert!(engine.enter_monitor());
    let (x, y) = engine.player_position();

    // Stage a title cue and the death block the monitor loop must clear on exit.
    engine.state_mut().queue_sound(2, &[48, 2]);
    engine.state_mut().sound_block_queueing = true;
    assert_eq!(engine.state().sounds.len(), 1);

    engine.suspend_monitor();
    assert_eq!(engine.tile(x, y).expect("stat-0 tile").element, E_PLAYER);
    assert!(engine.is_monitor_mode());
    assert!(
        engine.state().sounds.is_empty(),
        "the monitor exit clears the queued title cue (`SRC/GAME.PAS:1594`)"
    );
    assert!(
        !engine.state().sound_block_queueing,
        "the monitor exit resets `SoundBlockQueueing` (`SRC/GAME.PAS:1607`)"
    );

    engine.refresh_monitor();
    assert_eq!(engine.tile(x, y).expect("stat-0 tile").element, E_MONITOR);
}

// Reference: `OopExecute` turns one text line into `DisplayMessage(200, ...)`
// and a multi-line block into a blocking `TextWindowSelect`
// (`SRC/OOP.PAS:831-853`). CODERED1's title board does both: it types the
// "CODE RED" banner on the bottom row, then sends `:credits` to open the
// credits text window. Local-only because `test-worlds/` is licensed material.
#[test]
#[ignore = "local-only: requires test-worlds/CODERED1.ZZT"]
fn codered_title_board_shows_the_message_and_credits_window() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("test-worlds/CODERED1.ZZT");
    let data = std::fs::read(&path).expect("read CODERED1.ZZT");
    let world = parse_world(&data).expect("parse CODERED1.ZZT");
    let mut engine = Engine::new(&world).expect("build engine");
    assert!(engine.enter_monitor());

    engine.tick_monitor().expect("monitor tick");
    let (message, _) = engine.message_state().expect("title message line");
    assert_eq!(
        message, "C",
        "the first title text line is shown as a message"
    );

    let mut window = None;
    for _ in 0..200 {
        engine.tick_monitor().expect("monitor tick");
        if let Some(open) = engine.text_window() {
            window = Some((open.title.clone(), open.lines.clone()));
            break;
        }
    }
    let (title, lines) = window.expect("CODERED1 credits text window");
    assert!(title.contains("CODE RED"), "window title: {title}");
    assert!(
        lines.iter().any(|line| line.contains("THE COOKIE FACTORY")),
        "credits window content: {lines:?}"
    );
}

// Reference: `GamePlayLoop` sets `CurrentTick := Random(100)` on every entry
// (`SRC/GAME.PAS:1515`), so play start reseeds the cycle phase instead of
// leaking the title-board phase (DIV-104, ADR 0052 amendment). The expected
// values are computed independently from the TP 5.5 LCG, not with `Rng`.
#[test]
fn begin_play_randomizes_the_tick_phase_from_the_rng() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    engine.seed_rng(12345);
    assert!(engine.enter_monitor());
    assert_eq!(engine.state().tick, 54, "first Random(100) for seed 12345");
    engine.tick_monitor().expect("monitor tick");
    engine.tick_monitor().expect("monitor tick");
    assert_eq!(engine.state().tick, 56);

    engine.begin_play();
    assert_eq!(engine.state().tick, 63, "second Random(100) for seed 12345");
}

// Reference: `GameTitleLoop` passes `boardChanged` to `GamePlayLoop`, which
// runs `TransitionDrawBoardChange` (`SRC/GAME.PAS:1508-1509`); the draw procs
// advance a loaded star (`SRC/ELEMENTS.PAS:669-675`). DIV-162.
#[test]
fn enter_monitor_advances_a_loaded_star_once() {
    let mut board = board_with_player();
    board.tiles[11][34] = Tile {
        element: E_STAR,
        color: 0x0F,
    };
    let mut star = empty_stat(35, 12);
    star.p2 = 20;
    board.stats.push(star);
    let mut engine = Engine::from_board(board, empty_info());
    assert!(engine.enter_monitor());
    assert_eq!(
        engine.tile(35, 12).expect("star tile").color,
        0x09,
        "the monitor transition draw advances the loaded star color once"
    );
}

// Reference: `BoardChange` restores the player tile before `BoardClose`
// (`GAME.PAS:270-276`), so damage colors do not persist.
#[test]
fn board_change_restores_the_player_color_before_saving() {
    let mut info = empty_info();
    info.current_board = 1;
    let mut title = board_with_object("@Title\r#END\r");
    title.name = PascalString::new("Title");
    let mut play = board_with_object("@Play\r#END\r");
    play.name = PascalString::new("Play");
    let world = World {
        info,
        boards: vec![title, play],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).unwrap();
    engine.state_mut().board.tiles[0][0].color = 0x7F;

    assert!(engine.enter_monitor());
    let snapshot = engine.snapshot();
    assert_eq!(snapshot.boards[1].tiles[0][0].element, E_PLAYER);
    assert_eq!(
        snapshot.boards[1].tiles[0][0].color,
        element_def(E_PLAYER).color
    );
}

// Reference: `ElementPlayerTick` sets the player tile color to `$0F` on odd
// ticks and `(((CurrentTick mod 7) + 1) * 16) + $0F` on even ticks
// (`SRC/ELEMENTS.PAS:1322-1338`).
#[test]
fn energized_player_color_follows_the_reference_formula() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    engine.state_mut().info.energizer_ticks = 30;

    let expected = [
        (1, 0x0F),
        (2, 0x3F),
        (3, 0x0F),
        (4, 0x5F),
        (6, 0x7F),
        (7, 0x0F),
        (8, 0x2F),
        (14, 0x1F),
    ];
    for (tick, color) in expected {
        while engine.state().tick != tick {
            engine.tick().unwrap();
        }
        assert_eq!(engine.tile(1, 1).unwrap().color, color, "tick {tick}");
    }
}

#[test]
fn energized_color_does_not_change_non_player_tiles() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    engine.state_mut().info.energizer_ticks = 10;
    engine.state_mut().board.tiles[4][4].color = 0x07;

    engine.tick().unwrap();
    assert_eq!(engine.tile(5, 5).unwrap().color, 0x07);
}

// Reference: the color/glyph branch runs before the movement touch and the
// end-of-tick energizer countdown (`SRC/ELEMENTS.PAS:1322-1338`,
// `1459-1478`), so touching an energizer does not flash on the touch tick.
#[test]
fn energizer_touch_does_not_flash_on_the_touch_tick() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[0][1] = Tile {
        element: E_ENERGIZER,
        color: 0x0F,
    };
    let mut engine = Engine::from_board(board, empty_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.player_character(), 2);
    engine.tick().unwrap();
    assert_eq!(engine.player_character(), 2);
    assert_eq!(
        engine.tile(2, 1).unwrap().color,
        element_def(E_PLAYER).color
    );

    engine.tick().unwrap();
    assert_eq!(engine.player_character(), 1);
}

// Reference: on the expiry tick the color branch still sees the energizer
// and toggles the glyph; the countdown then restores the color, and the next
// tick restores the glyph (`SRC/ELEMENTS.PAS:1322-1338`, `1470-1478`).
#[test]
fn energizer_expiry_keeps_the_glyph_for_one_tick() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    engine.state_mut().info.energizer_ticks = 1;

    engine.tick().unwrap();
    assert_eq!(engine.info().energizer_ticks, 0);
    assert_eq!(engine.player_character(), 1);
    assert_eq!(
        engine.tile(1, 1).unwrap().color,
        element_def(E_PLAYER).color
    );

    engine.tick().unwrap();
    assert_eq!(engine.player_character(), 2);
}

#[test]
fn object_tick_executes_and_applies_walk_step() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#WALK E\r#END\r"), empty_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.object(1).unwrap().x, 6);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_OBJECT);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.object(1).unwrap().x, 7);
}

#[test]
fn blocked_step_sends_thud_and_sets_flag_next_tick() {
    let mut board = board_with_object("@Thudder\r#WALK E\r#END\r:THUD\r#SET HIT\r#END\r");
    board.tiles[4][5] = Tile {
        element: E_SOLID,
        color: 0x07,
    };
    let mut engine = Engine::from_board(board, empty_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.object(1).unwrap().x, 5);
    assert!(!engine.flag_set("HIT"));

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.object(1).unwrap().x, 5);
    assert!(engine.flag_set("HIT"));
}

#[test]
fn tick_runs_flags_and_player_counters() {
    let mut info = empty_info();
    info.ammo = 1;
    let mut engine = Engine::from_board(
        board_with_object(
            "@Giver\r#SET FOUND\r#GIVE GEMS 5\r#GIVE AMMO 3\r#TAKE AMMO 2\r#TAKE HEALTH 40\r#END\r",
        ),
        info,
    );

    let outcomes = engine.tick().unwrap();
    assert_eq!(outcomes.len(), 1);
    assert!(engine.flag_set("FOUND"));
    assert_eq!(engine.info().gems, 5);
    assert_eq!(engine.info().ammo, 2);
    assert_eq!(engine.info().health, 60);
}

// Reference: `ElementConveyorTick` clears only the target element before
// `MoveStat`, so the target's original color becomes the stat's `Under`
// (`SRC/ELEMENTS.PAS:485-491`).
#[test]
fn conveyor_under_keeps_the_target_tiles_color() {
    let mut board = board_with_player();
    board.tiles[4][4] = Tile {
        element: E_CONVEYOR_CW,
        color: 0x0F,
    };
    let mut conveyor = empty_stat(5, 5);
    conveyor.cycle = 3;
    board.stats.push(conveyor);
    board.tiles[5][5] = Tile {
        element: E_LION,
        color: 0x0F,
    };
    let mut lion = empty_stat(6, 6);
    lion.cycle = 2;
    board.stats.push(lion);
    // The target (5,6) is empty but carries a distinct background color.
    board.tiles[5][4] = Tile {
        element: E_EMPTY,
        color: 0x0E,
    };
    let mut engine = Engine::from_board(board, empty_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.state().board.stats[2].x, 5);
    assert_eq!(engine.state().board.stats[2].y, 6);
    assert_eq!(
        engine.state().board.stats[2].under,
        Tile {
            element: E_EMPTY,
            color: 0x0E,
        }
    );

    engine.state_mut().remove_stat_tile(2);
    assert_eq!(
        engine.tile(5, 6).unwrap(),
        Tile {
            element: E_EMPTY,
            color: 0x0E,
        }
    );
}

// Reference: `ElementStarDraw` increments the tile color on every draw and
// wraps `> $0F` to `$09` (`SRC/ELEMENTS.PAS:669-675`); the odd-`P2` branch
// draws the star (`:697`).
#[test]
fn star_color_advances_on_the_odd_p2_draw_and_wraps() {
    let mut board = board_with_player();
    board.tiles[4][4] = Tile {
        element: E_STAR,
        color: 0x0F,
    };
    let mut star = empty_stat(5, 5);
    star.p2 = 4;
    board.stats.push(star);
    let mut engine = Engine::from_board(board, empty_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.state().board.stats[1].p2, 3);
    assert_eq!(engine.tile(5, 5).unwrap().color, 9);
}

// Reference: `MoveStat` redraws the new tile (`SRC/GAME.PAS:1034`), which
// runs `ElementStarDraw` and advances the star color
// (`SRC/ELEMENTS.PAS:669-675`).
#[test]
fn star_color_advances_after_a_move() {
    let mut board = board_with_player();
    // Align the star with the player horizontally so `CalcDirectionSeek`
    // deterministically moves it left regardless of the RNG.
    board.tiles[0][4] = Tile {
        element: E_STAR,
        color: 0x0A,
    };
    let mut star = empty_stat(5, 1);
    star.p2 = 3;
    board.stats.push(star);
    let mut engine = Engine::from_board(board, empty_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(4, 1).unwrap().element, E_STAR);
    assert_eq!(engine.tile(4, 1).unwrap().color, 0x0B);
    assert_eq!(engine.tile(5, 1).unwrap().element, E_EMPTY);
}

// Reference: `TransitionDrawToBoard` draws the border and then every transition
// cell (`SRC/GAME.PAS:416-425`); `ElementStarDraw` advances the tile color on
// each visible draw (`SRC/ELEMENTS.PAS:669-675`). The first
// `GamePlayLoop(true)` calls `TransitionDrawBoardChange` after `BoardEnter`
// (`SRC/GAME.PAS:1508-1509`), so a loaded interior star starts one draw step
// into the color cycle. DIV-162.
#[test]
fn begin_play_advances_a_loaded_star_once() {
    let mut board = board_with_player();
    board.tiles[4][4] = Tile {
        element: E_STAR,
        color: 0x0F,
    };
    let mut star = empty_stat(5, 5);
    star.p2 = 20;
    board.stats.push(star);
    let mut engine = Engine::from_board(board, empty_info());

    engine.begin_play();
    assert_eq!(
        engine.tile(5, 5).unwrap().color,
        0x09,
        "the transition draw advances the loaded star color once"
    );
}

// Reference: `BoardDrawTile` skips hidden tiles in a dark room
// (`SRC/GAME.PAS:371-376`), so `TransitionDrawToBoard` does not run the star
// draw proc for them. DIV-162.
#[test]
fn begin_play_does_not_advance_a_star_hidden_by_darkness() {
    let mut board = board_with_player();
    board.info.is_dark = true;
    board.tiles[4][4] = Tile {
        element: E_STAR,
        color: 0x0F,
    };
    let mut star = empty_stat(5, 5);
    star.p2 = 20;
    board.stats.push(star);
    let mut engine = Engine::from_board(board, empty_info());

    engine.begin_play();
    assert_eq!(
        engine.tile(5, 5).unwrap().color,
        0x0F,
        "a star hidden by darkness is not drawn"
    );
}

// Reference: `ElementEnergizerTouch` queues the six-block sweep at
// priority 9 (`SRC/ELEMENTS.PAS:704-710`).
#[test]
fn energizer_touch_queues_reference_sound() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[0][1] = Tile {
        element: E_ENERGIZER,
        color: 0x05,
    };
    let mut engine = Engine::from_board(board, empty_info());
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);

    let mut expected = vec![32, 3, 35, 3, 36, 3, 37, 3, 53, 3, 37, 3, 35, 3, 32, 3];
    for _ in 0..6 {
        expected.extend_from_slice(&[48, 3, 35, 3, 36, 3, 37, 3, 53, 3, 37, 3, 35, 3, 32, 3]);
    }
    assert_last_sound(&engine, 9, &expected);
}

// ADR 0070: `Engine::select_board` jumps directly to a valid board, runs
// `BoardEnter` (showing the dark-room hint on a dark target board), and
// returns typed errors for out-of-range or corrupt boards.
#[test]
fn select_board_switches_board_and_rejects_out_of_range_or_corrupt() {
    let board0 = board_with_player();
    let mut board1 = board_with_player();
    board1.name = PascalString::new("Dark Vault");
    board1.info.is_dark = true;
    let board2 = board_with_player();

    let mut world = World::new(empty_info(), vec![board0, board1, board2], Vec::new());
    world.board_errors[2] = Some(WorldError::EmptyBoardStats);
    let mut engine = Engine::new(&world).expect("create engine");

    engine.select_board(1).expect("select dark board 1");
    assert_eq!(engine.info().current_board, 1);
    assert_eq!(engine.board().name.as_bytes(), b"Dark Vault");
    assert!(
        engine
            .messages()
            .iter()
            .any(|msg| msg.contains("Room is dark")),
        "BoardEnter should show the dark-room hint on board 1"
    );

    assert!(matches!(
        engine.select_board(-1),
        Err(EngineError::BoardOutOfRange {
            index: -1,
            count: 3
        })
    ));
    assert!(matches!(
        engine.select_board(3),
        Err(EngineError::BoardOutOfRange { index: 3, count: 3 })
    ));
    assert!(matches!(
        engine.select_board(2),
        Err(EngineError::World(WorldError::EmptyBoardStats))
    ));
    // Rejected switches leave the active board intact.
    assert_eq!(engine.info().current_board, 1);
}

// ADR 0070: `Engine::new_on_board` opens the requested board directly without
// consuming the one-shot dark-room hint on an unvisited dark default board,
// and succeeds even when the world's stored default board is corrupt.
#[test]
fn new_on_board_opens_target_directly_without_touching_default_board() {
    let mut dark_default = board_with_player();
    dark_default.info.is_dark = true;
    let mut dark_target = board_with_player();
    dark_target.name = PascalString::new("Target Dark");
    dark_target.info.is_dark = true;
    let lit_target = board_with_player();

    let mut info = empty_info();
    info.current_board = 0;
    let world = World::new(
        info,
        vec![dark_default, dark_target, lit_target],
        Vec::new(),
    );

    // Opening lit board 2 must not leak board 0's dark-room hint.
    let lit_engine = Engine::new_on_board(&world, 2).expect("open lit board 2");
    assert_eq!(lit_engine.info().current_board, 2);
    assert!(
        lit_engine.messages().is_empty(),
        "unvisited dark board 0 must not emit its dark-room hint"
    );

    // Opening dark board 1 still shows the dark-room hint on board 1.
    let dark_engine = Engine::new_on_board(&world, 1).expect("open dark board 1");
    assert_eq!(dark_engine.info().current_board, 1);
    assert!(
        dark_engine
            .messages()
            .iter()
            .any(|msg| msg.contains("Room is dark")),
        "target dark board 1 should still show its own dark-room hint"
    );

    // Even if board 0 is corrupt, opening valid board 2 succeeds.
    let mut corrupt_world = world;
    corrupt_world.board_errors[0] = Some(WorldError::EmptyBoardStats);
    let recovered = Engine::new_on_board(&corrupt_world, 2).expect("bypass corrupt board 0");
    assert_eq!(recovered.info().current_board, 2);
}
