//! Focused draw-site tests for the Phase 2 board draw log (ADR 0061).
//!
//! Each test pins a `BoardDrawTile`/`DrawPlayerSurroundings` call from the
//! reference inventory in `docs/adr/0061-dos-style-board-screen-buffer.md` to the event the
//! engine records at that site. Expectations are literal glyph/attribute pairs
//! from the reference tables, not values re-derived with `board_cell`.

use super::*;

fn events_at(engine: &mut Engine, x: i16, y: i16) -> Vec<CellAppearance> {
    let screen_x = (x - 1) as u8;
    let screen_y = (y - 1) as u8;
    engine
        .take_screen_events()
        .into_iter()
        .filter(|event| event.x == screen_x && event.y == screen_y)
        .map(|event| event.appearance)
        .collect()
}

// Reference: `ElementStarTick` draws the star on the odd-`P2` branch and the
// draw proc advances the tile color (`SRC/ELEMENTS.PAS:669-675`, `697`).
#[test]
fn star_draw_records_the_advanced_color() {
    let mut board = board_with_player();
    let mut star = empty_stat(3, 3);
    star.cycle = 1;
    star.p2 = 2;
    star.p1 = 0;
    board.stats.push(star);
    board.tiles[2][2] = Tile {
        element: E_STAR,
        color: 0x09,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.state.tick = 0;

    engine.tick_stat(1).unwrap();

    // `CurrentTick mod 4` is 0, so the star glyph is 179; `$09 + 1` is `$0A`.
    assert_eq!(
        events_at(&mut engine, 3, 3),
        vec![CellAppearance {
            glyph: 179,
            attribute: 0x0A,
            text: false,
            text_white: false,
        }]
    );
}

// Reference: `ElementBlinkWallTick` clears a matching ray cell and draws it
// (`SRC/ELEMENTS.PAS:821-825`).
#[test]
fn blink_wall_retraction_records_the_cleared_ray() {
    let mut board = board_with_player();
    let mut wall = empty_stat(5, 5);
    wall.cycle = 1;
    wall.step_x = 1;
    wall.p2 = 1;
    wall.p3 = 1;
    board.stats.push(wall);
    board.tiles[4][4] = Tile {
        element: E_BLINK_WALL,
        color: 0x0F,
    };
    board.tiles[4][5] = Tile {
        element: E_BLINK_RAY_EW,
        color: 0x0F,
    };
    let mut engine = Engine::from_board(board, empty_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(
        events_at(&mut engine, 6, 5),
        vec![CellAppearance::blank()],
        "the retracted ray cell is drawn as empty"
    );
}

// Reference: `ElementBombTick` draws the bomb after decrementing `P1`, then
// draws the fuse rectangle (`SRC/ELEMENTS.PAS:560-566`, `1298`).
#[test]
fn bomb_fuse_records_the_bomb_and_its_rectangle() {
    let mut board = board_with_player();
    let mut bomb = empty_stat(4, 4);
    bomb.cycle = 1;
    bomb.p1 = 2;
    board.stats.push(bomb);
    board.tiles[3][3] = Tile {
        element: E_BOMB,
        color: 0x0F,
    };
    let mut engine = Engine::from_board(board, empty_info());

    engine.tick_stat(1).unwrap();

    let events = engine.take_screen_events();
    // `P1 = 1` draws glyph 11 (`SRC/ELEMENTS.PAS:548-552`).
    assert!(
        events
            .iter()
            .any(|event| event.x == 3 && event.y == 3 && event.appearance.glyph == 11),
        "the bomb cell is drawn with the fuse glyph"
    );
    assert!(
        events.iter().any(|event| event.x == 3 && event.y == 2),
        "the phase-1 rectangle draws the cell above the bomb"
    );
}

// Reference: `#CHAR` writes `P1` and draws the object's cell
// (`SRC/OOP.PAS:781-786`).
#[test]
fn object_char_records_the_new_glyph() {
    let mut engine = Engine::from_board(board_with_object("#CHAR 65\r#END\r"), empty_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(
        events_at(&mut engine, 5, 5),
        vec![CellAppearance {
            glyph: b'A',
            attribute: 0x0F,
            text: false,
            text_white: false,
        }]
    );
}

// Reference: `ElementTransporterTick` only redraws the transporter
// (`SRC/ELEMENTS.PAS:653-657`); the glyph comes from the live stat/cycle.
#[test]
fn transporter_tick_records_the_animated_cell() {
    let mut board = board_with_player();
    let mut transporter = empty_stat(4, 4);
    transporter.cycle = 1;
    transporter.step_x = 1;
    board.stats.push(transporter);
    board.tiles[3][3] = Tile {
        element: E_TRANSPORTER,
        color: 0x0F,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.state.tick = 0;

    engine.tick_stat(1).unwrap();

    // `(StepX * 2 + 2 + offset) mod 8` with offset 0 is index 4 of the EW table,
    // which is `)` (`SRC/ELEMENTS.PAS:659-666`).
    assert_eq!(
        events_at(&mut engine, 4, 4),
        vec![CellAppearance {
            glyph: b')',
            attribute: 0x0F,
            text: false,
            text_white: false,
        }]
    );
}

// Reference: `ElementScrollTick` advances the scroll color and draws the cell
// (`SRC/ELEMENTS.PAS:1013-1017`).
#[test]
fn scroll_tick_records_the_color_advance() {
    let mut board = board_with_player();
    let mut scroll = empty_stat(3, 3);
    scroll.cycle = 1;
    board.stats.push(scroll);
    board.tiles[2][2] = Tile {
        element: E_SCROLL,
        color: 0x09,
    };
    let mut engine = Engine::from_board(board, empty_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(
        events_at(&mut engine, 3, 3),
        vec![CellAppearance {
            glyph: element_def(E_SCROLL).character,
            attribute: 0x0A,
            text: false,
            text_white: false,
        }]
    );
}

// Reference: `GameDebugPrompt` runs `TransitionDrawToBoard` for `DARK`, which
// draws the border and every board cell (`SRC/GAME.PAS:1394-1396`, `416-425`).
#[test]
fn debug_dark_records_the_full_transition_draw() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());

    engine.debug_command("DARK");

    let events = engine.take_screen_events();
    // `DARK` calls `TransitionDrawToBoard` only, not
    // `TransitionDrawBoardChange` (`SRC/GAME.PAS:1394-1396`): `BoardDrawBorder`
    // draws 170 cells (the four corners are drawn twice), then the transition
    // table draws all 1500 cells. The prompt also records its post-close sidebar
    // refresh (`SRC/GAME.PAS:1406-1408`), so count only the board-region draws.
    let board_events: Vec<_> = events
        .iter()
        .filter(|event| (event.x as usize) < BOARD_WIDTH && (event.y as usize) < BOARD_HEIGHT)
        .collect();
    assert_eq!(
        board_events.len(),
        2 * (BOARD_WIDTH + BOARD_HEIGHT) + BOARD_WIDTH * BOARD_HEIGHT
    );
    assert!(events.iter().any(|event| event.x == 0 && event.y == 0));
    assert!(
        events
            .iter()
            .any(|event| event.x == (BOARD_WIDTH - 1) as u8 && event.y == (BOARD_HEIGHT - 1) as u8)
    );
}

// Reference: `ZAP` damages and clears the four tiles around stat 0 and draws
// each one (`SRC/GAME.PAS:1397-1403`).
#[test]
fn debug_zap_records_each_zapped_cell() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());

    engine.debug_command("ZAP");

    let events = engine.take_screen_events();
    // Stat 0 is at `(1, 1)`, so `(1, 0)` and `(0, 1)` are off-board; the two
    // in-board neighbors are drawn.
    assert!(events.iter().any(|event| event.x == 0 && event.y == 1));
    assert!(events.iter().any(|event| event.x == 1 && event.y == 0));
}

// Reference: the `T` branch calls `DrawPlayerSurroundings(X, Y, 0)` after
// lighting a torch (`SRC/ELEMENTS.PAS:1409-1415`).
#[test]
fn torch_use_records_the_stat_zero_rectangle() {
    let mut board = board_with_player();
    board.info.is_dark = true;
    let mut info = empty_info();
    info.torches = 1;
    let mut engine = Engine::from_board(board, info);

    assert!(engine.use_torch());

    let events = engine.take_screen_events();
    // The `T` branch also records the sidebar refresh
    // (`SRC/ELEMENTS.PAS:1409-1416`); filter to the board rectangle.
    let board_events: Vec<_> = events
        .iter()
        .filter(|event| (event.x as usize) < BOARD_WIDTH && (event.y as usize) < BOARD_HEIGHT)
        .collect();
    assert!(
        board_events
            .iter()
            .any(|event| event.x == 0 && event.y == 0)
    );
    assert!(
        board_events
            .iter()
            .all(|event| (0..BOARD_WIDTH as u8).contains(&event.x)
                && (0..BOARD_HEIGHT as u8).contains(&event.y)),
        "the rectangle is clipped to the board"
    );
}

// Reference: a stat-backed player's `T` branch uses its own `X`/`Y`
// (`SRC/ELEMENTS.PAS:1407-1415`), so a clone lights only its rectangle.
#[test]
fn clone_torch_use_records_only_the_clone_rectangle() {
    let mut board = board_with_player();
    board.info.is_dark = true;
    add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 10, Tile::default());
    let mut info = empty_info();
    info.torches = 1;
    let mut engine = Engine::from_board(board, info);
    engine.set_tick_input(TickInput {
        key: Some(b'T'),
        ..TickInput::default()
    });

    engine.tick_stat(1).unwrap();

    let events = engine.take_screen_events();
    assert!(
        events.iter().any(|event| event.x == 9 && event.y == 9),
        "the clone's center is drawn"
    );
    assert!(
        !events.iter().any(|event| event.x == 0 && event.y == 0),
        "stat 0's rectangle is not drawn by the clone"
    );
}

// Reference: `DamageStat(0)` re-enters the player and draws the vacated cell
// plus both surroundings rectangles (`SRC/GAME.PAS:1183-1190`).
#[test]
fn reenter_records_the_old_and_new_surroundings() {
    let mut board = board_with_player();
    board.info.reenter_when_zapped = true;
    board.info.start_player_x = 1;
    board.info.start_player_y = 2;
    board.stats[0].x = 2;
    board.stats[0].y = 1;
    board.tiles[0][0] = Tile::default();
    board.tiles[0][1] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    let mut engine = Engine::from_board(board, empty_info());

    engine.state.damage_player();

    let events = engine.take_screen_events();
    assert!(
        events
            .iter()
            .any(|event| event.x == 1 && event.y == 0 && event.appearance.glyph == b' '),
        "the vacated player cell is drawn"
    );
    assert!(
        events.iter().any(|event| event.x == 0 && event.y == 1),
        "the destination rectangle is drawn"
    );
}

// Reference: the paused raw move draws the old cell, the new cell, and both
// surroundings rectangles (`SRC/GAME.PAS:1551-1558`).
#[test]
fn paused_raw_move_records_the_old_and_new_cells() {
    let mut board = board_with_player();
    // Stat 0 is not standing on an `E_PLAYER` tile, like a passage landing.
    board.tiles[0][0] = Tile {
        element: E_PASSAGE,
        color: 0x0F,
    };
    board.stats[0].x = 2;
    board.stats[0].y = 2;
    board.tiles[1][1] = Tile::default();
    let mut engine = Engine::from_board(board, empty_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);

    let events = engine.take_screen_events();
    assert!(
        events.iter().any(|event| event.x == 1 && event.y == 1),
        "the old cell is drawn"
    );
    assert!(
        events
            .iter()
            .any(|event| event.x == 2 && event.y == 1 && event.appearance.glyph == 2),
        "the new player cell is drawn"
    );
}

// Reference: `GamePlayLoop` entry on the monitor runs
// `TransitionDrawBoardChange` and draws every cell (`SRC/GAME.PAS:1508-1509`,
// `416-425`).
#[test]
fn monitor_enter_records_the_transition_board() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());

    assert!(engine.enter_monitor());

    let events = engine.take_screen_events();
    // The monitor entry also records `Pick a command:` on row 5
    // (`SRC/GAME.PAS:1503-1506`), so count only the board-region draws.
    // `TransitionDrawBoardChange` fills all 1500 cells, then the border and the
    // full board draw follow (`1301-1305`, `416-425`).
    let board_events: Vec<_> = events
        .iter()
        .filter(|event| (event.x as usize) < BOARD_WIDTH && (event.y as usize) < BOARD_HEIGHT)
        .collect();
    assert_eq!(
        board_events.len(),
        BOARD_WIDTH * BOARD_HEIGHT + 2 * (BOARD_WIDTH + BOARD_HEIGHT) + BOARD_WIDTH * BOARD_HEIGHT
    );
    assert!(events.iter().any(|event| event.x == 0
        && event.y == 0
        && event.appearance.glyph == element_def(E_MONITOR).character));
}

// Reference: `ElementPlayerTick` draws the ticking stat's cell on energizer
// expiry (`SRC/ELEMENTS.PAS:1475-1477`).
#[test]
fn energizer_expiry_records_the_ticking_stat_cell() {
    let mut board = board_with_player();
    board.tiles[0][0] = Tile {
        element: E_PLAYER,
        color: 0x0F,
    };
    let mut info = empty_info();
    info.energizer_ticks = 1;
    let mut engine = Engine::from_board(board, info);

    engine.tick_with_board_time(0).unwrap();

    let events = engine.take_screen_events();
    assert!(
        events
            .iter()
            .any(|event| event.x == 0 && event.y == 0 && event.appearance.attribute == 0x1F),
        "the expired energizer restores and draws the player color"
    );
}

// Reference: `OopPlaceTile` draws the placed cell (`SRC/OOP.PAS:438`), here
// through `#PUT E EMPTY` (`SRC/OOP.PAS:750-756`).
#[test]
fn oop_place_tile_records_the_placed_cell() {
    let mut board = board_with_object("#PUT E EMPTY\r#END\r");
    board.tiles[4][5] = Tile {
        element: E_NORMAL,
        color: 0x1E,
    };
    let mut engine = Engine::from_board(board, empty_info());

    engine.tick_stat(1).unwrap();

    let events = engine.take_screen_events();
    assert!(
        events.iter().any(|event| event.x == 5
            && event.y == 4
            && event.appearance == CellAppearance::blank()),
        "the placed empty cell is drawn"
    );
}

// Reference `SRC/GAME.PAS:401-414`, `1153`, `SRC/ELEMENTS.PAS:72`, `669-675`
// (DIV-111): `BoardDrawBorder` called by `DisplayMessage` (when replacing
// an active timer) and `ElementMessageTimerTick` (on expiry) draws every border
// tile via `BoardDrawTile`, advancing visible border stars once and corner stars
// twice.
#[test]
fn border_star_advances_on_message_create_and_expire_r11_9a() {
    let mut board = board_with_player();
    // Interior top-border star at (10, 1) with color 9, and corner star at (60, 1) with color 9.
    board.tiles[0][9] = Tile {
        element: E_STAR,
        color: 9,
    };
    board.tiles[0][59] = Tile {
        element: E_STAR,
        color: 9,
    };
    let mut engine = Engine::from_board(board, empty_info());

    // First message: no prior `(0, 0)` timer -> `BoardDrawBorder` does not run.
    engine.state_mut().display_message(20, "First");
    assert_eq!(engine.tile(10, 1).unwrap().color, 9);
    assert_eq!(engine.tile(60, 1).unwrap().color, 9);

    // Replacing an active message calls `BoardDrawBorder`: border star bumps +1,
    // corner star bumps +2 (`SRC/GAME.PAS:401-414`, `1151-1154`).
    engine.state_mut().display_message(1, "Second");
    assert_eq!(engine.tile(10, 1).unwrap().color, 10);
    assert_eq!(engine.tile(60, 1).unwrap().color, 11);

    // Expiring the timer (`P2 = 1`) calls `BoardDrawBorder` again (`SRC/ELEMENTS.PAS:72`).
    let timer_id = engine.state().stat_at(0, 0).expect("timer stat");
    engine.state_mut().board.stats[timer_id].p2 = 1;
    engine.state_mut().tick_message_timer();
    assert_eq!(engine.tile(10, 1).unwrap().color, 11);
    assert_eq!(engine.tile(60, 1).unwrap().color, 13);
}

// Reference: `BoardDrawTile` skips `DrawProc` for tiles hidden on a dark board
// (`SRC/GAME.PAS:371-376`), so `ElementStarDraw` does not advance the color of
// a star spawned or ticked outside torch light (`SRC/GAME.PAS:922-923`,
// `SRC/ELEMENTS.PAS:669-698`). Worlds rely on this to detect darkness.
#[test]
fn dark_room_star_does_not_advance_color_on_spawn_or_tick() {
    let mut board = board_with_player();
    board.info.is_dark = true;
    let mut thrower = empty_stat(10, 1);
    thrower.data = b"#throwstar w\r#end\r".to_vec();
    board.tiles[0][9] = Tile {
        element: E_OBJECT,
        color: 0x0F,
    };
    board.stats.push(thrower);
    let mut engine = Engine::from_board(board, empty_info());

    // Tick 1: object throws a star west to (9, 1). `AddStat`'s `BoardDrawTile`
    // skips `ElementStarDraw` because the room is dark.
    engine.tick_stat(1).unwrap();
    let star_id = engine
        .state()
        .stat_at(9, 1)
        .expect("thrown star stat at (9, 1)");
    assert_eq!(engine.tile(9, 1).unwrap().element, E_STAR);
    assert_eq!(
        engine.tile(9, 1).unwrap().color,
        0x0F,
        "AddStat's BoardDrawTile must not cycle a hidden star"
    );

    // Odd P2 tick (`100 -> 99`) calls `BoardDrawTile(X, Y)` without moving.
    engine.tick_stat(star_id).unwrap();
    assert_eq!(engine.tile(9, 1).unwrap().color, 0x0F);

    // Even P2 tick (`99 -> 98`) moves left toward stat 0 via `MoveStat`.
    engine.tick_stat(star_id).unwrap();
    assert_eq!(engine.tile(8, 1).unwrap().element, E_STAR);
    assert_eq!(
        engine.tile(8, 1).unwrap().color,
        0x0F,
        "MoveStat's BoardDrawTile must not cycle a hidden star"
    );
}

// Reference: `DrawPlayerSurroundings` (`SRC/ELEMENTS.PAS:1298`) and
// `MoveStat`'s dark-room torch boundary loop (`SRC/GAME.PAS:1037-1050`) call
// `BoardDrawTile`, so a statless star cycles its color whenever torch light
// reveals it, while staying unchanged while hidden (`SRC/GAME.PAS:371-376`).
#[test]
fn statless_star_advances_color_when_revealed_by_torch_in_dark_room() {
    let mut board = board_with_player();
    board.info.is_dark = true;
    board.stats[0].x = 10;
    board.stats[0].y = 10;
    board.tiles[0][0] = Tile::default();
    board.tiles[9][9] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    // Near statless star at (12, 10): inside torch ellipse from (10, 10)
    // (`2^2 + 0 = 4 < 50`).
    board.tiles[9][11] = Tile {
        element: E_STAR,
        color: 0x09,
    };
    // Far statless star at (18, 10): outside torch ellipse from (10, 10)
    // (`8^2 = 64 >= 50`), inside once the player steps east to (11, 10)
    // (`7^2 = 49 < 50`).
    board.tiles[9][17] = Tile {
        element: E_STAR,
        color: 0x09,
    };
    let mut info = empty_info();
    info.torches = 1;
    let mut engine = Engine::from_board(board, info);

    assert!(engine.use_torch());
    assert_eq!(
        engine.tile(12, 10).unwrap().color,
        0x0A,
        "DrawPlayerSurroundings advances a visible statless star"
    );
    assert_eq!(
        engine.tile(18, 10).unwrap().color,
        0x09,
        "a statless star outside torch light stays unchanged"
    );

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(
        engine.tile(18, 10).unwrap().color,
        0x0A,
        "MoveStat's torch-boundary redraw advances a newly lit statless star"
    );
}

// Reference: `OopPlaceTile` calls `AddStat` (`BoardDrawTile`, `SRC/GAME.PAS:923`)
// and then `BoardDrawTile` again (`SRC/OOP.PAS:438`), advancing a visible placed
// star twice. `ElementDuplicatorTick` does the same for a statful source
// (`SRC/ELEMENTS.PAS:984-988`) and draws once for a statless source (`:993`).
#[test]
fn oop_put_and_duplicator_star_advance_color_per_reference_draw_count() {
    let mut board = board_with_player();
    let mut placer = empty_stat(5, 5);
    placer.data = b"#put e star\r#end\r".to_vec();
    board.tiles[4][4] = Tile {
        element: E_OBJECT,
        color: 0x0F,
    };
    board.stats.push(placer);

    // Duplicator copying the statful star at (6, 5) to (6, 7).
    let mut dup_statful = empty_stat(6, 6);
    dup_statful.p1 = 5;
    dup_statful.step_y = -1;
    board.tiles[5][5] = Tile {
        element: E_DUPLICATOR,
        color: 0x0F,
    };
    board.stats.push(dup_statful);

    // Statless star at (10, 5) copied by duplicator at (10, 6) to (10, 7).
    board.tiles[4][9] = Tile {
        element: E_STAR,
        color: 0x09,
    };
    let mut dup_statless = empty_stat(10, 6);
    dup_statless.p1 = 5;
    dup_statless.step_y = -1;
    board.tiles[5][9] = Tile {
        element: E_DUPLICATOR,
        color: 0x0F,
    };
    board.stats.push(dup_statless);

    let mut engine = Engine::from_board(board, empty_info());

    // `#put e star` starts at 0x0F -> 9 (AddStat) -> 10 (OopPlaceTile).
    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(6, 5).unwrap().element, E_STAR);
    assert_eq!(engine.tile(6, 5).unwrap().color, 10);

    // Duplicating the statful star: 10 -> 11 (AddStat) -> 12 (DuplicatorTick).
    engine.tick_stat(2).unwrap();
    assert_eq!(engine.tile(6, 7).unwrap().element, E_STAR);
    assert_eq!(engine.tile(6, 7).unwrap().color, 12);

    // Duplicating the statless star: 9 -> 10 (DuplicatorTick).
    engine.tick_stat(3).unwrap();
    assert_eq!(engine.tile(10, 7).unwrap().element, E_STAR);
    assert_eq!(engine.tile(10, 7).unwrap().color, 10);
}

// Reference: `ElementStarTick` moves via `MoveStat` (`SRC/ELEMENTS.PAS:692-694`)
// and `BoardDrawTile` checks the tile's actual element (`SRC/GAME.PAS:377-395`).
// When a star pushes a boulder into a lower-index creature and shifts into a
// non-star record, `MoveStat` must not advance the non-star tile's color.
#[test]
fn star_push_shifted_non_star_does_not_cycle_its_color() {
    let mut board = board_with_player();
    // Stat 1: centipede head at (6, 1) — destructible and not pushable, so the
    // boulder destroys it and shifts higher stats down.
    board.tiles[0][5] = Tile {
        element: E_CENTIPEDE_HEAD,
        color: 0x0C,
    };
    board.stats.push(empty_stat(6, 1));
    // Boulder at (5, 1) between star (4, 1) and head (6, 1).
    board.tiles[0][4] = Tile {
        element: E_BOULDER,
        color: 0x0E,
    };
    // Place player at (10, 1) so the star at (4, 1) seeks east into the boulder.
    board.stats[0].x = 10;
    board.stats[0].y = 1;
    board.tiles[0][0] = Tile::default();
    board.tiles[0][9] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    let mut star = empty_stat(4, 1);
    star.p2 = 3;
    board.tiles[0][3] = Tile {
        element: E_STAR,
        color: 0x0A,
    };
    board.stats.push(star);
    // Stat 3: object at (20, 5) with step_x = 1 that shifts into slot 2 when
    // the head dies; its tile color 0x0B must not be incremented by `ElementStarDraw`.
    let mut obj = empty_stat(20, 5);
    obj.step_x = 1;
    board.tiles[4][19] = Tile {
        element: E_OBJECT,
        color: 0x0B,
    };
    board.stats.push(obj);

    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(2).unwrap();

    // The shifted object moved from (20, 5) to (21, 5) and kept its color 0x0B.
    assert_eq!(engine.tile(21, 5).unwrap().element, E_OBJECT);
    assert_eq!(engine.tile(21, 5).unwrap().color, 0x0B);
}
