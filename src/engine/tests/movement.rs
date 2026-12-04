use super::*;

#[test]
fn player_color_restores_when_the_energizer_expires() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    engine.state_mut().info.energizer_ticks = 1;
    engine.state_mut().board.tiles[0][0].color = 0x7F;

    engine.tick().unwrap();
    assert_eq!(engine.info().energizer_ticks, 0);
    assert_eq!(
        engine.tile(1, 1).unwrap().color,
        element_def(E_PLAYER).color
    );
}

#[test]
fn player_moves_onto_walkable_tiles() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.player_position(), (2, 1));
    assert_eq!(engine.tile(2, 1).unwrap().element, E_PLAYER);
    assert_eq!(engine.tile(1, 1).unwrap().element, E_EMPTY);

    assert_eq!(engine.move_player(0, 1), PlayerMove::Moved);
    assert_eq!(engine.player_position(), (2, 2));
}

#[test]
fn player_movement_reports_blocked_and_out_of_bounds() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[0][1] = Tile {
        element: E_SOLID,
        color: 0x07,
    };
    let mut engine = Engine::from_board(board, empty_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_eq!(engine.player_position(), (1, 1));

    assert_eq!(engine.move_player(-1, 0), PlayerMove::OutOfBounds);
    assert_eq!(engine.player_position(), (1, 1));
}

// Reference: a normal walk does not zero `InputDeltaX`/`InputDeltaY`, so the
// movement blip remains eligible (`SRC/ELEMENTS.PAS:1391-1403`).
#[test]
fn normal_move_does_not_cancel_the_input_delta() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert!(!engine.state().move_cancelled_by_touch());
}

// Reference: `ElementTransporterTouch` zeroes the input delta and an
// invalid transporter queues no sound (`SRC/ELEMENTS.PAS:649-650`,
// `638-641`), so the reference skips the blip.
#[test]
fn invalid_transporter_cancels_the_input_delta_without_sound() {
    let mut board = board_with_object("@Mover\r#END\r");
    add_object_stat(&mut board, "", 2, 1);
    board.tiles[0][1] = Tile {
        element: E_TRANSPORTER,
        color: 0x0F,
    };
    let mut engine = Engine::from_board(board, empty_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.player_position(), (1, 1));
    assert!(engine.state().move_cancelled_by_touch());
    assert!(engine.sounds().is_empty());
}

// Reference: `ElementBoardEdgeTouch` zeroes the input delta after a
// successful transition (`SRC/ELEMENTS.PAS:1251-1252`), but not when the
// entry tile is blocked.
#[test]
fn board_edge_transition_cancels_the_input_delta_only_on_success() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.stats[0].x = 60;
    board.stats[0].y = 12;
    board.tiles[0][0] = Tile::default();
    board.tiles[11][59] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    board.info.neighbor_boards[3] = 1;
    let mut second = board_with_object("@Second\r#END\r");
    let mut engine = Engine::from_board(board, empty_info());
    engine.boards.push(second.clone());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().current_board, 1);
    assert_eq!(engine.player_position(), (1, 12));
    assert!(engine.state().move_cancelled_by_touch());

    let mut blocked = board_with_object("@Mover\r#END\r");
    blocked.stats[0].x = 60;
    blocked.stats[0].y = 12;
    blocked.tiles[0][0] = Tile::default();
    blocked.tiles[11][59] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    blocked.info.neighbor_boards[3] = 1;
    second.tiles[11][0] = Tile {
        element: E_SOLID,
        color: 0x07,
    };
    let mut engine = Engine::from_board(blocked, empty_info());
    engine.boards.push(second);

    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_eq!(engine.info().current_board, 0);
    assert!(!engine.state().move_cancelled_by_touch());
}

// Reference: `ElementBoardEdgeTouch` touches the entry tile, then checks the
// resulting board's entry coordinate and reverts to the original board when
// it is not walkable (`SRC/ELEMENTS.PAS:1239-1256`). A passage on the edge
// therefore teleports first but reverts when the destination edge tile is
// blocked.
#[test]
fn board_edge_passage_reverts_when_the_entry_coordinate_is_blocked() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.stats[0].x = 60;
    board.stats[0].y = 12;
    board.tiles[0][0] = Tile::default();
    board.tiles[11][59] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    board.info.neighbor_boards[3] = 1;

    let mut neighbor = board_with_object("@Neighbor\r#END\r");
    let passage = add_tile_stat(&mut neighbor, E_PASSAGE, 0x0F, 1, 12, Tile::default());
    neighbor.stats[passage].p3 = 2;

    let mut destination = board_with_object("@Destination\r#END\r");
    add_tile_stat(&mut destination, E_PASSAGE, 0x0F, 30, 20, Tile::default());
    destination.tiles[11][0] = Tile {
        element: E_SOLID,
        color: 0x07,
    };

    let mut engine = Engine::from_board(board, empty_info());
    engine.boards.push(neighbor);
    engine.boards.push(destination);

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().current_board, 0);
    assert_eq!(engine.player_position(), (60, 12));
    assert!(engine.state().move_cancelled_by_touch());
    assert!(engine.state_mut().take_passage_paused());
}

// Reference: `ElementBoardEdgeTouch` touches the entry tile first (which
// teleports through a passage), then calls `MoveStat(0, entryX, entryY)` on
// the resulting board when the entry coordinate is walkable
// (`SRC/ELEMENTS.PAS:1239-1256`, `SRC/GAME.PAS:1341-1346`).
#[test]
fn board_edge_passage_enters_the_walkable_destination_entry() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.stats[0].x = 60;
    board.stats[0].y = 5;
    board.tiles[0][0] = Tile::default();
    board.tiles[4][59] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    board.info.neighbor_boards[3] = 1;

    let mut neighbor = board_with_object("@Neighbor\r#END\r");
    let passage = add_tile_stat(&mut neighbor, E_PASSAGE, 0x0F, 1, 5, Tile::default());
    neighbor.stats[passage].p3 = 2;

    let mut destination = board_with_object("@Destination\r#END\r");
    add_tile_stat(&mut destination, E_PASSAGE, 0x0F, 10, 10, Tile::default());

    let mut engine = Engine::from_board(board, empty_info());
    engine.boards.push(neighbor);
    engine.boards.push(destination);

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().current_board, 2);
    // The destination entry is walkable, so `ElementBoardEdgeTouch` moves
    // stat 0 there; `MoveStat` copies the passage element from the teleport
    // destination.
    assert_eq!(engine.player_position(), (1, 5));
    assert_eq!(engine.tile(1, 5).unwrap().element, E_PASSAGE);
    assert_eq!(engine.tile(10, 10).unwrap().element, E_EMPTY);
    assert!(engine.state_mut().take_passage_paused());
}

// Reference: `DamageStat(0)` pauses after a `ReenterWhenZapped` teleport
// (`SRC/GAME.PAS:1192`); the TUI consumes the one-shot signal.
#[test]
fn reenter_sets_a_one_shot_pause_signal() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.info.reenter_when_zapped = true;
    let mut engine = Engine::from_board(board, empty_info());

    engine.state_mut().damage_player();
    assert!(engine.state_mut().take_reentered());
    assert!(!engine.state_mut().take_reentered());

    // A new move resets the signal at the start of `move_player`.
    engine.state_mut().damage_player();
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert!(!engine.state_mut().take_reentered());
}

// Reference: after a re-enter, the same-tick movement branch tries the input
// delta from the board start and moves there, but does not unpause
// (`SRC/ELEMENTS.PAS:1391-1404`). The pause signal stays set; the paused
// flow handles the next input and sets `IsSave` on a successful unpause
// (`SRC/GAME.PAS:1544-1567`).
#[test]
fn reenter_continues_the_input_delta_from_the_start() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.info.reenter_when_zapped = true;
    board.info.start_player_x = 1;
    board.info.start_player_y = 1;
    board.stats[0].x = 2;
    board.stats[0].y = 1;
    board.tiles[0][0] = Tile::default();
    board.tiles[0][1] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    add_tile_stat(&mut board, E_BEAR, 0x0E, 3, 1, Tile::default());
    let mut engine = Engine::from_board(board, empty_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.player_position(), (2, 1));
    assert_eq!(engine.info().health, 90);
    assert!(engine.state_mut().take_reentered());
}

// Reference: a passage touch also zeroes the input delta
// (`SRC/ELEMENTS.PAS:1090-1095`), so the movement blip must be suppressed.
#[test]
fn passage_touch_cancels_the_input_delta() {
    let mut board = board_with_object("@Mover\r#END\r");
    let passage = add_object_stat(&mut board, "", 2, 1);
    board.tiles[0][1] = Tile {
        element: E_PASSAGE,
        color: 0x0F,
    };
    board.stats[passage].p3 = 1;
    let mut destination = board_with_object("@Dest\r#END\r");
    destination.tiles[2][2] = Tile {
        element: E_PASSAGE,
        color: 0x0F,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.boards.push(destination);

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().current_board, 1);
    assert!(engine.state().move_cancelled_by_touch());
}

// Reference: `BoardPassageTeleport` sets `GamePaused := true` after the
// board switch (`SRC/GAME.PAS:1348`); the TUI consumes the one-shot signal.
#[test]
fn passage_teleport_sets_a_one_shot_pause_signal() {
    let mut board = board_with_object("@Mover\r#END\r");
    let passage = add_object_stat(&mut board, "", 2, 1);
    board.tiles[0][1] = Tile {
        element: E_PASSAGE,
        color: 0x0F,
    };
    board.stats[passage].p3 = 1;
    let mut destination = board_with_object("@Dest\r#END\r");
    destination.tiles[2][2] = Tile {
        element: E_PASSAGE,
        color: 0x0F,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.boards.push(destination);

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert!(engine.state_mut().take_passage_paused());
    assert!(!engine.state_mut().take_passage_paused());
}

// Reference: `BoardPassageTeleport` pauses even when no matching-color
// passage exists on the destination board (`SRC/GAME.PAS:1335-1348`).
#[test]
fn passage_without_a_destination_still_sets_the_pause_signal() {
    let mut board = board_with_object("@Mover\r#END\r");
    let passage = add_object_stat(&mut board, "", 2, 1);
    board.tiles[0][1] = Tile {
        element: E_PASSAGE,
        color: 0x0F,
    };
    board.stats[passage].p3 = 1;
    let mut destination = board_with_object("@Dest\r#END\r");
    destination.tiles[2][2] = Tile {
        element: E_PASSAGE,
        color: 0x0A,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.boards.push(destination);

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().current_board, 1);
    assert_eq!(engine.player_position(), (1, 1));
    // `BoardPassageTeleport` clears the stat-0 tile even when no matching
    // destination exists (`SRC/GAME.PAS:1341-1346`).
    assert_eq!(engine.tile(1, 1).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(1, 1).unwrap().color, 0);
    assert!(engine.state_mut().take_passage_paused());
}

#[test]
fn player_pushes_a_pushable_tile() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[0][1] = Tile {
        element: E_BOULDER,
        color: 0x0E,
    };
    let mut engine = Engine::from_board(board, empty_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.player_position(), (2, 1));
    assert_eq!(engine.tile(3, 1).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(2, 1).unwrap().element, E_PLAYER);
}

// An active bomb (`P1 <> 0`) is a push target (`ElementPushableTouch`,
// `SRC/ELEMENTS.PAS:1118-1122`; `ElementPushablePush`, `:894-918`); an inactive
// bomb instead activates and blocks (`ElementBombTouch`, `:582-594`; the
// `E_BOMB` definition is at `:1884-1890`). Inactive activation is covered by
// `sound_debug::bomb_and_push_effects_queue_reference_sounds`.
#[test]
fn player_pushes_an_active_bomb() {
    let mut board = board_with_object("@Mover\r#END\r");
    let bomb = add_tile_stat(&mut board, E_BOMB, 0x0F, 2, 1, Tile::default());
    board.stats[bomb].p1 = 9;
    let mut engine = Engine::from_board(board, empty_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.player_position(), (2, 1));
    assert_eq!(engine.tile(2, 1).unwrap().element, E_PLAYER);
    assert_eq!(engine.tile(3, 1).unwrap().element, E_BOMB);
    assert_eq!(engine.state().board.stats[bomb].x, 3);
}

// The raw paused-branch move (`SRC/GAME.PAS:1548-1556`) is bounds-checked in
// the port; an out-of-grid destination is ignored instead of writing outside
// the board (DIV-101).
#[test]
fn raw_move_player_ignores_out_of_bounds() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    engine.state_mut().raw_move_player(61, 1);
    assert_eq!(engine.player_position(), (1, 1));
    assert_eq!(engine.tile(1, 1).unwrap().element, E_PLAYER);
}

// Reference: a zero-delta `ElementPushablePush` recurses on the same tile
// forever; the port skips it as a safety guard. This applies to every
// `EngineState::push` caller, not only the duplicator player-front path.
#[test]
fn zero_delta_push_is_a_no_op() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[4][5] = Tile {
        element: E_BOULDER,
        color: 0x0E,
    };
    let mut engine = Engine::from_board(board, empty_info());

    engine.state_mut().push(6, 5, 0, 0);

    assert_eq!(engine.tile(6, 5).unwrap().element, E_BOULDER);
}

#[test]
fn player_does_not_push_monsters() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[0][1] = Tile {
        element: E_SPINNING_GUN,
        color: 0x06,
    };
    let mut engine = Engine::from_board(board, empty_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_eq!(engine.player_position(), (1, 1));
    assert_eq!(engine.tile(2, 1).unwrap().element, E_SPINNING_GUN);
}

#[test]
fn player_cannot_move_when_dead() {
    let mut info = empty_info();
    info.health = 0;
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), info);
    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_eq!(engine.player_position(), (1, 1));
}

// Reference: SRC/OOP.PAS:695-697 #ENDGAME sets health to zero, and
// SRC/ELEMENTS.PAS:1340-1346 treats zero health as game over.
#[test]
fn game_over_tracks_zero_health() {
    let engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    assert!(!engine.is_game_over());

    let mut info = empty_info();
    info.health = 0;
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), info);
    assert!(engine.is_game_over());
    engine.tick().expect("tick");
    assert_eq!(engine.state().tick_time_duration, 0);
}

#[test]
fn endgame_program_sets_game_over() {
    let mut engine = Engine::from_board(board_with_object("@End\r#ENDGAME\r#END\r"), empty_info());
    engine.tick_stat(1).expect("object tick");
    assert_eq!(engine.info().health, 0);
    assert!(engine.is_game_over());
}

// Reference: `#ENDGAME` zeroes health without calling `GameUpdateSidebar`
// (`SRC/OOP.PAS:695-697`), so the sidebar screen buffer keeps the pre-death
// health until another sidebar update (`SRC/GAME.PAS:1091-1134`).
#[test]
fn endgame_keeps_the_pre_death_health_in_the_buffer() {
    let mut engine = Engine::from_board(board_with_object("@End\r#ENDGAME\r#END\r"), empty_info());
    let mut screen = crate::tui::render::ScreenBuffer::rebuild(&engine);
    engine.state_mut().clear_screen_events();
    engine.tick_stat(1).expect("object tick");
    assert_eq!(engine.info().health, 0);
    apply_screen_events(&mut engine, &mut screen);
    assert_eq!(
        sidebar_health_text(&screen),
        ['1', '0', '0', ' '],
        "the buffer keeps the stale pre-death health"
    );
}

// Reference: a successful `#GIVE HEALTH` revives the game and calls
// `GameUpdateSidebar` (`SRC/OOP.PAS:683-691`), so the sidebar shows the new
// live value.
#[test]
fn give_health_after_endgame_revives_and_refreshes_the_sidebar() {
    let mut engine = Engine::from_board(
        board_with_object("@End\r#ENDGAME\r#GIVE HEALTH 50\r#END\r"),
        empty_info(),
    );
    let mut screen = crate::tui::render::ScreenBuffer::rebuild(&engine);
    engine.state_mut().clear_screen_events();
    engine.tick_stat(1).expect("object tick");
    assert_eq!(engine.info().health, 50);
    apply_screen_events(&mut engine, &mut screen);
    assert_eq!(sidebar_health_text(&screen), ['5', '0', ' ', ' ']);
}

// Reference: `#GIVE`/`#TAKE` still reach `GameUpdateSidebar` for a zero value
// or an invalid item; only the negative-result branch jumps past it
// (`SRC/OOP.PAS:677-691`), so the stale pre-death health becomes the live zero.
#[test]
fn zero_or_invalid_counter_command_after_endgame_refreshes_the_sidebar() {
    for program in [
        "@End\r#ENDGAME\r#GIVE HEALTH 0\r#END\r",
        "@End\r#ENDGAME\r#GIVE BOGUS 5\r#END\r",
        "@End\r#ENDGAME\r#TAKE HEALTH 0\r#END\r",
        "@End\r#ENDGAME\r#TAKE BOGUS 5\r#END\r",
    ] {
        let mut engine = Engine::from_board(board_with_object(program), empty_info());
        let mut screen = crate::tui::render::ScreenBuffer::rebuild(&engine);
        engine.state_mut().clear_screen_events();
        engine.tick_stat(1).expect("object tick");
        assert_eq!(engine.info().health, 0);
        apply_screen_events(&mut engine, &mut screen);
        assert_eq!(
            sidebar_health_text(&screen),
            ['0', ' ', '0', ' '],
            "program {program:?}"
        );
    }
}

// Reference: `#GIVE`/`#TAKE` call `GameUpdateSidebar` after a successful counter
// change (`SRC/OOP.PAS:691`), so a later counter change after `#ENDGAME`
// rewrites the sidebar health row with the live zero.
#[test]
fn counter_update_after_endgame_shows_live_zero_sidebar_health() {
    let mut engine = Engine::from_board(
        board_with_object("@End\r#ENDGAME\r#GIVE SCORE 10\r#END\r"),
        empty_info(),
    );
    let mut screen = crate::tui::render::ScreenBuffer::rebuild(&engine);
    engine.state_mut().clear_screen_events();
    engine.tick_stat(1).expect("object tick");
    assert_eq!(engine.info().health, 0);
    assert_eq!(engine.info().score, 10);
    apply_screen_events(&mut engine, &mut screen);
    assert_eq!(sidebar_health_text(&screen), ['0', ' ', '0', ' ']);
}

// Reference: a failed counter change (a `#TAKE` that would go negative) jumps
// to `ReadCommand` before `GameUpdateSidebar` (`SRC/OOP.PAS:683-691`), so the
// pre-death sidebar value remains.
#[test]
fn failed_take_after_endgame_keeps_the_pre_death_sidebar_health() {
    let mut engine = Engine::from_board(
        board_with_object("@End\r#ENDGAME\r#TAKE HEALTH 999\r#END\r"),
        empty_info(),
    );
    let mut screen = crate::tui::render::ScreenBuffer::rebuild(&engine);
    engine.state_mut().clear_screen_events();
    engine.tick_stat(1).expect("object tick");
    assert_eq!(engine.info().health, 0);
    apply_screen_events(&mut engine, &mut screen);
    assert_eq!(sidebar_health_text(&screen), ['1', '0', '0', ' ']);
}

// Reference: `BoardEnter` calls `GameUpdateSidebar` (`SRC/GAME.PAS:1318`), so
// entering a board (including a replay through `begin_play`) refreshes the
// sidebar from live state and replaces the stale `#ENDGAME` value.
#[test]
fn begin_play_after_endgame_refreshes_the_sidebar_health() {
    let mut engine = Engine::from_board(board_with_object("@End\r#ENDGAME\r#END\r"), empty_info());
    let mut screen = crate::tui::render::ScreenBuffer::rebuild(&engine);
    engine.state_mut().clear_screen_events();
    engine.tick_stat(1).expect("object tick");
    apply_screen_events(&mut engine, &mut screen);
    assert_eq!(sidebar_health_text(&screen), ['1', '0', '0', ' ']);

    engine.begin_play();
    apply_screen_events(&mut engine, &mut screen);
    assert_eq!(sidebar_health_text(&screen), ['0', ' ', '0', ' ']);
}

// Reference: `ElementPlayerTick` calls `GameUpdateSidebar` at each 40-tick torch
// boundary (`SRC/ELEMENTS.PAS:1466-1467`), including expiry, so a stale
// `#ENDGAME` health is replaced by the live zero while the torch burns.
#[test]
fn torch_boundary_after_endgame_refreshes_the_sidebar_health() {
    let mut engine = Engine::from_board(board_with_object("@End\r#ENDGAME\r#END\r"), empty_info());
    let mut screen = crate::tui::render::ScreenBuffer::rebuild(&engine);
    engine.state_mut().clear_screen_events();
    engine.tick_stat(1).expect("object tick");
    apply_screen_events(&mut engine, &mut screen);
    assert_eq!(sidebar_health_text(&screen), ['1', '0', '0', ' ']);

    engine.state_mut().info.torch_ticks = 41;
    engine.tick().expect("tick");
    assert_eq!(engine.state().info.torch_ticks, 40);
    apply_screen_events(&mut engine, &mut screen);
    assert_eq!(sidebar_health_text(&screen), ['0', ' ', '0', ' ']);
}

// Reference: the torch expiry tick leaves `TorchTicks = 0`, which satisfies the
// 40-tick refresh (`SRC/ELEMENTS.PAS:1461-1467`), so the stale health clears.
#[test]
fn torch_expiry_after_endgame_refreshes_the_sidebar_health() {
    let mut engine = Engine::from_board(board_with_object("@End\r#ENDGAME\r#END\r"), empty_info());
    let mut screen = crate::tui::render::ScreenBuffer::rebuild(&engine);
    engine.state_mut().clear_screen_events();
    engine.tick_stat(1).expect("object tick");
    apply_screen_events(&mut engine, &mut screen);
    assert_eq!(sidebar_health_text(&screen), ['1', '0', '0', ' ']);

    engine.state_mut().info.torch_ticks = 1;
    engine.tick().expect("tick");
    assert_eq!(engine.state().info.torch_ticks, 0);
    apply_screen_events(&mut engine, &mut screen);
    assert_eq!(sidebar_health_text(&screen), ['0', ' ', '0', ' ']);
}

// Reference: `GameDebugPrompt` clears rows 4-5 and calls `GameUpdateSidebar`
// (`SRC/GAME.PAS:1406-1408`), so a debug `HEALTH` after `#ENDGAME` shows the
// revived live value.
#[test]
fn debug_health_after_endgame_refreshes_the_sidebar() {
    let mut engine = Engine::from_board(board_with_object("@End\r#ENDGAME\r#END\r"), empty_info());
    let mut screen = crate::tui::render::ScreenBuffer::rebuild(&engine);
    engine.state_mut().clear_screen_events();
    engine.tick_stat(1).expect("object tick");
    apply_screen_events(&mut engine, &mut screen);
    assert_eq!(sidebar_health_text(&screen), ['1', '0', '0', ' ']);

    assert_eq!(
        engine.debug_command("HEALTH").as_deref(),
        Some("Debug: HEALTH")
    );
    assert_eq!(engine.info().health, 50);
    apply_screen_events(&mut engine, &mut screen);
    assert_eq!(sidebar_health_text(&screen), ['5', '0', ' ', ' ']);
}

// Reference: damage that reaches zero goes through `DamageStat(0)`, which calls
// `GameUpdateSidebar` after the subtraction (`SRC/GAME.PAS:1169-1172`), so the
// sidebar shows zero health.
#[test]
fn damage_to_zero_updates_the_sidebar_health() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    let mut screen = crate::tui::render::ScreenBuffer::rebuild(&engine);
    engine.state_mut().clear_screen_events();
    // Overkill: `5 - 10 = -5` is clamped to zero by `GameUpdateSidebar`
    // (`SRC/GAME.PAS:1105-1106`), so the sidebar shows zero (DIV-163).
    engine.state_mut().info.health = 5;
    engine.state_mut().damage_player();
    assert_eq!(engine.info().health, 0);
    apply_screen_events(&mut engine, &mut screen);
    assert_eq!(sidebar_health_text(&screen), ['0', ' ', '0', ' ']);
}

#[test]
fn player_rejects_non_cardinal_or_multi_tile_deltas() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());

    assert_eq!(engine.move_player(1, 1), PlayerMove::Blocked);
    assert_eq!(engine.move_player(2, 0), PlayerMove::Blocked);
    assert_eq!(engine.move_player(0, 0), PlayerMove::Blocked);
    assert_eq!(engine.player_position(), (1, 1));
}

#[test]
fn signum_and_difference_match_the_reference() {
    // `Signum` (`SRC/GAME.PAS:1073-1081`) and `Difference`
    // (`SRC/GAME.PAS:1083-1089`).
    assert_eq!(EngineState::signum(-7), -1);
    assert_eq!(EngineState::signum(0), 0);
    assert_eq!(EngineState::signum(9), 1);
    assert_eq!(EngineState::difference(2, 9), 7);
    assert_eq!(EngineState::difference(9, 2), 7);
    assert_eq!(EngineState::difference(4, 4), 0);
}

#[test]
fn player_movement_requires_stat_zero_to_be_the_player() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.stats.clear();
    let mut engine = Engine::from_board(board, empty_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_eq!(engine.player_position(), (1, 1));
}

#[test]
fn pushing_a_stat_backed_tile_updates_its_object_position() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[0][1] = Tile {
        element: E_BOULDER,
        color: 0x0E,
    };
    board.stats.push(empty_stat(2, 1));
    let mut engine = Engine::from_board(board, empty_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.object(2).unwrap().x, 3);
    assert_eq!(engine.object(2).unwrap().y, 1);
    assert_eq!(engine.tile(3, 1).unwrap().element, E_BOULDER);
}

#[test]
fn failed_take_continues_and_clears_flags() {
    let mut engine = Engine::from_board(
        board_with_object("@Taker\r#SET FLAG\r#TAKE HEALTH 200\r#SET AFTER\r#CLEAR FLAG\r#END\r"),
        empty_info(),
    );

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.info().health, 100);
    assert!(!engine.flag_set("FLAG"));
    assert!(engine.flag_set("AFTER"));
}

// Reference: SRC/GAME.PAS:1180 queues the re-enter cue before the
// non-lethal cue; the equal-priority replacement leaves the non-lethal
// cue playing (`SRC/SOUNDS.PAS:60-79`).
#[test]
fn reenter_when_zapped_queues_reference_sound() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.info.reenter_when_zapped = true;
    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().damage_player();

    let first = engine.sounds().first().expect("re-enter cue");
    assert_eq!(first.priority, 4);
    assert_eq!(
        first.pattern.steps(),
        SoundPattern::from_bytes(&[32, 1, 35, 1, 39, 1, 48, 1, 16, 1]).steps()
    );
    assert_last_sound(&engine, 4, &[16, 1, 32, 1, 19, 1, 35, 1]);
}

// Reference: `ElementPusherTick` queues the priority-2 cue after
// `MoveStat` (`SRC/ELEMENTS.PAS:1153-1155`).
#[test]
fn pusher_tick_queues_reference_sound() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[0][1] = Tile {
        element: E_PUSHER,
        color: 0x0F,
    };
    board.stats[1].x = 2;
    board.stats[1].y = 1;
    board.stats[1].step_x = 1;
    board.stats[1].step_y = 0;
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();
    assert_last_sound(&engine, 2, &[21, 1]);
}

// Reference: `BoardPassageTeleport` clears the loaded board's stat-0 tile,
// moves stat 0 onto the destination passage without changing that tile or
// `Under` (`SRC/GAME.PAS:1341-1346`), and the paused unpause branch then
// writes `E_PLAYER` into the new tile (`1548-1556`).
#[test]
fn passage_teleport_leaves_the_destination_tile_for_the_next_move() {
    let mut board = board_with_object("@Mover\r#END\r");
    let passage = add_object_stat(&mut board, "", 2, 1);
    board.tiles[0][1] = Tile {
        element: E_PASSAGE,
        color: 0x0F,
    };
    board.stats[passage].p3 = 1;

    let mut destination = board_with_object("@Dest\r#END\r");
    destination.stats[0].x = 30;
    destination.stats[0].y = 12;
    destination.stats[0].under = Tile {
        element: E_GEM,
        color: 0x04,
    };
    destination.tiles[11][29] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    destination.tiles[9][9] = Tile {
        element: E_PASSAGE,
        color: 0x0F,
    };
    destination.stats.push(empty_stat(10, 10));

    let mut engine = Engine::from_board(board, empty_info());
    engine.boards.push(destination);

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().current_board, 1);
    assert_eq!(engine.player_position(), (10, 10));
    // The destination passage stays in place; the loaded stat-0 tile is
    // cleared to empty/$00; `Under` is untouched.
    assert_eq!(engine.tile(10, 10).unwrap().element, E_PASSAGE);
    assert_eq!(engine.tile(10, 10).unwrap().color, 0x0F);
    assert_eq!(engine.tile(30, 12).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(30, 12).unwrap().color, 0);
    let preserved_under = Tile {
        element: E_GEM,
        color: 0x04,
    };
    assert_eq!(engine.state().board.stats[0].under, preserved_under);

    // The paused unpause raw move turns the new tile into `E_PLAYER` and
    // leaves the old passage and `Under` alone.
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.player_position(), (11, 10));
    assert_eq!(engine.tile(11, 10).unwrap().element, E_PLAYER);
    assert_eq!(engine.tile(10, 10).unwrap().element, E_PASSAGE);
    assert_eq!(engine.state().board.stats[0].under, preserved_under);
}

// Reference: pushing a boulder into a destructible stat calls
// `BoardDamageTile` before `ElementPushableTouch` queues its priority-2 cue
// (`SRC/ELEMENTS.PAS:907-912, 1118-1122`).
#[test]
fn push_into_monster_queues_damage_sound() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[0][1] = Tile {
        element: E_BOULDER,
        color: 0x07,
    };
    board.stats.push(empty_stat(3, 1));
    board.tiles[0][2] = Tile {
        element: E_CENTIPEDE_HEAD,
        color: 0x0C,
    };
    let mut engine = Engine::from_board(board, empty_info());
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);

    let first = engine.sounds().first().expect("damage cue");
    assert_eq!(first.priority, 3);
    assert_eq!(
        first.pattern.steps(),
        SoundPattern::from_bytes(&[64, 1, 16, 1, 80, 1, 48, 1]).steps()
    );
    assert_last_sound(&engine, 2, &[21, 1]);
}

// Reference: SRC/GAME.PAS:1349 queues the passage teleport cue at
// priority 4.
#[test]
fn passage_teleport_queues_reference_sound() {
    let mut source = board_with_object("@Mover\r#END\r");
    source.tiles[0][1] = Tile {
        element: E_PASSAGE,
        color: 0x0F,
    };
    source.stats.push(empty_stat(2, 1));
    source.stats[2].p3 = 1;

    let mut destination = board_with_object("@Mover\r#END\r");
    destination.tiles[0][4] = Tile {
        element: E_PASSAGE,
        color: 0x0F,
    };
    destination.stats.push(empty_stat(5, 1));
    destination.stats[2].p3 = 0;

    let world = World {
        info: empty_info(),
        boards: vec![source, destination],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).unwrap();
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_last_sound(&engine, 4, SOUND_BOARD_CHANGE);
}
