use super::*;

// `DisplayMessage` removes the old `(0, 0)` timer and appends a fresh one
// (`SRC/GAME.PAS:1151-1158`), so the timer moves to the end of the compact
// stat array.
#[test]
fn display_message_appends_a_fresh_timer_stat() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    engine.state.display_message(200, "First");
    assert_eq!(engine.state().board.stats.len(), 3);
    assert_eq!(engine.state().board.stats[2].x, 0);
    assert_eq!(engine.state().board.stats[2].y, 0);

    engine.apply_stat_shifts();
    engine.state.display_message(200, "Second");
    assert_eq!(engine.state().board.stats.len(), 3);
    assert_eq!(engine.state().board.stats[2].x, 0);
    assert_eq!(engine.state().board.stats[2].y, 0);
    assert_eq!(
        engine.messages(),
        &["First".to_string(), "Second".to_string()]
    );
}

// `AddStat` sets `Under := Board.Tiles[tx][ty]` (`SRC/GAME.PAS:907`); the
// `(0, 0)` message timer sits on the `E_BOARD_EDGE`/`$00` border
// (`SRC/GAME.PAS:292-297`, `1157`).
#[test]
fn display_message_timer_under_is_the_board_edge() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    engine.state.display_message(200, "Hi");
    let timer = engine.state().board.stats.last().expect("message timer");
    assert_eq!((timer.x, timer.y), (0, 0));
    assert_eq!(timer.under.element, E_BOARD_EDGE);
    assert_eq!(timer.under.color, 0);
}

// A5. `ElementMessageTimerTick` runs in stat order and, when it
// expires, removes itself and decrements `CurrentStatTicked`
// (`SRC/ELEMENTS.PAS:62-78`, `SRC/GAME.PAS:1570-1575`). The stat that shifts
// into the timer's slot therefore ticks in the same cycle. The port used to
// tick the timer after the stat loop, so the shifted walker missed its move.
#[test]
fn message_timer_removal_still_ticks_the_shifted_stat() {
    let mut board = board_with_player();
    let mut timer = empty_stat(0, 0);
    timer.cycle = 1;
    timer.p2 = 1;
    timer.under = Tile {
        element: E_BOARD_EDGE,
        color: 0,
    };
    board.stats.push(timer);

    let mut walker = empty_stat(5, 5);
    walker.cycle = 1;
    walker.step_x = 1;
    walker.data = b"#end\r".to_vec();
    board.stats.push(walker);
    board.tiles[4][4] = Tile {
        element: E_OBJECT,
        color: 0x0F,
    };
    board.info.message = PascalString::new("Hi");

    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().set_tile_0_0(Tile {
        element: E_MESSAGE_TIMER,
        color: 0,
    });

    engine.tick().expect("tick");

    assert_eq!(engine.board().stats.len(), 2, "the timer removes itself");
    let shifted = &engine.board().stats[1];
    assert_eq!(
        (shifted.x, shifted.y),
        (6, 5),
        "the walker shifted into the timer's slot and still stepped"
    );
    assert!(engine.board().info.message.is_empty());
}

// A7. `ElementObjectTick` applies the step after `OopExecute`
// returns, reading the `with Board.Stats[statId]` alias (`SRC/ELEMENTS.PAS:932-947`).
// When `#walk` is followed by `#die`, the executing stat is removed and the
// shifted stat's step is used, so the shifted stat moves in the same tick.
#[test]
fn object_walk_then_die_steps_the_shifted_stat() {
    let mut board = board_with_object("@Mover\r#walk e\r#die\r");
    let mut boulder = empty_stat(6, 5);
    boulder.cycle = 0;
    boulder.step_x = 1;
    board.stats.push(boulder);
    board.tiles[4][5] = Tile {
        element: E_BOULDER,
        color: 0x0E,
    };

    let mut engine = Engine::from_board(board, empty_info());

    engine.tick_stat(1).expect("object tick");

    assert_eq!(engine.board().stats.len(), 2, "the object removed itself");
    assert_eq!(
        (engine.board().stats[1].x, engine.board().stats[1].y),
        (7, 5),
        "the boulder shifted into the object's slot and used its own step"
    );
    assert_eq!(engine.tile(7, 5).unwrap().element, E_BOULDER);
}

// A7. `ElementBlinkWallTick` writes `P3` through the
// `with Board.Stats[statId]` alias. When the ray destroys a lower stat, the
// wall shifts down and the alias names the shifted-in stat; the final
// `P3 := P2 * 2 + 1` therefore writes that stat's `P2`, while the live wall
// keeps the `P1 + 1` it set before the damage (`SRC/ELEMENTS.PAS:810-811`,
// `851-854`, `870`).
#[test]
fn blink_wall_uses_the_shifted_alias_fields_after_a_ray_kill() {
    let mut board = board_with_player();
    let lion = empty_stat(13, 10);
    board.stats.push(lion);
    board.tiles[9][12] = Tile {
        element: E_LION,
        color: 0x0A,
    };
    let mut wall = empty_stat(12, 10);
    wall.step_x = 1;
    wall.p1 = 0;
    wall.p2 = 4;
    wall.p3 = 0;
    board.stats.push(wall);
    board.tiles[9][11] = Tile {
        element: E_BLINK_WALL,
        color: 0x0F,
    };
    let mut later = empty_stat(20, 20);
    later.cycle = 0;
    later.step_x = 0;
    later.step_y = 1;
    later.p2 = 5;
    board.stats.push(later);
    board.tiles[19][19] = Tile {
        element: E_BOULDER,
        color: 0x0E,
    };

    let mut engine = Engine::from_board(board, empty_info());

    engine.tick_stat(2).expect("blink wall tick");

    assert_eq!(engine.board().stats.len(), 3, "the lion is removed");
    assert_eq!(
        engine.board().stats[1].p3,
        1,
        "the live wall keeps the P1 + 1 it wrote before the shift"
    );
    assert_eq!(
        engine.board().stats[2].p3,
        11,
        "the shifted-in stat receives P2 * 2 + 1 from the alias"
    );
}

// A7. `ElementSlimeTick` writes `Board.Stats[Board.StatCount].P2`
// even when `AddStat` refuses at the cap (`SRC/ELEMENTS.PAS:749-752`). The last
// valid stat index is `MAX_STAT`, so a full table overwrites the last stat's
// `P2`.
#[test]
fn a_full_stat_table_still_overwrites_the_last_stats_p2() {
    let mut board = board_with_player();
    let mut slime = empty_stat(5, 5);
    slime.cycle = 1;
    slime.p1 = 1;
    slime.p2 = 1;
    board.stats.push(slime);
    board.tiles[4][4] = Tile {
        element: E_SLIME,
        color: 0x0C,
    };
    while board.stats.len() <= MAX_STAT {
        let index = board.stats.len();
        let mut filler = empty_stat((index % 50 + 1) as u8, (index / 50 + 1) as u8);
        filler.cycle = 0;
        filler.p2 = 77;
        board.stats.push(filler);
    }
    assert_eq!(board.stats.len(), MAX_STAT + 1);

    let mut engine = Engine::from_board(board, empty_info());

    engine.tick_stat(1).expect("slime tick");

    assert_eq!(
        engine.board().stats[MAX_STAT].p2,
        1,
        "the full-table write targets the last valid stat"
    );
}

fn board_with_lion(p1: u8) -> Board {
    let mut board = board_with_player();
    let mut lion = empty_stat(2, 1);
    lion.p1 = p1;
    board.stats.push(lion);
    board.tiles[0][1] = Tile {
        element: E_LION,
        color: 0x0C,
    };
    board
}

// `BoardAttack` removes the non-player attacker and decrements
// `CurrentStatTicked` (`SRC/GAME.PAS:1233-1234`), so the `(0, 0)` timer that
// `DamageStat` creates (`SRC/GAME.PAS:1157-1158`) is reached by the same stat
// loop (`SRC/GAME.PAS:1570-1576`) and `ElementMessageTimerTick` decrements
// `P2` in its creation cycle (`SRC/ELEMENTS.PAS:67-68`).
#[test]
fn message_timer_created_by_an_attack_ticks_in_the_creation_cycle() {
    let mut engine = Engine::from_board(board_with_lion(255), empty_info());
    engine.set_tick_speed(4);
    engine.tick().expect("tick");
    let timer = engine
        .state()
        .board
        .stats
        .iter()
        .find(|stat| stat.x == 0 && stat.y == 0)
        .expect("message timer");
    // `DisplayMessage(100, ...)` with `TickTimeDuration = 8` starts at
    // `100 div (8 + 1) = 11`; the creation-cycle tick decrements it to 10.
    assert_eq!(timer.p2, 10);
}

// `DisplayMessage` adds the timer without drawing the line
// (`SRC/GAME.PAS:1149-1160`); `ElementMessageTimerTick` writes it with the
// pre-decrement `P2` (`SRC/ELEMENTS.PAS:67-68`).
#[test]
fn message_state_waits_for_the_timer_tick_and_uses_the_pre_decrement_p2() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    engine.state.display_message(100, "Hi");
    assert!(
        engine.message_state().is_none(),
        "DisplayMessage must not draw the message line"
    );
    engine.tick().expect("tick");
    let (message, color) = engine.message_state().expect("message line after the tick");
    assert_eq!(message, "Hi");
    assert_eq!(color, 9 + (11 % 7));
}

// `BoardAttack` removes the non-player attacker and sets `GamePaused` on a
// re-enter board (`SRC/GAME.PAS:1192`, `1233-1234`). The paused branch skips the
// rest of the cycle, so the new timer is not reached until the next cycle
// (`SRC/GAME.PAS:1519-1568`, `ELEMENTS.PAS:67-68`).
#[test]
fn message_timer_created_on_a_reenter_pause_does_not_tick_in_the_creation_cycle() {
    let mut board = board_with_lion(255);
    board.info.reenter_when_zapped = true;
    let mut engine = Engine::from_board(board, empty_info());
    engine.set_tick_speed(4);
    engine.tick().expect("tick");
    assert!(engine.take_reentered(), "the re-enter pause signal");
    let timer = engine
        .state()
        .board
        .stats
        .iter()
        .find(|stat| stat.x == 0 && stat.y == 0)
        .expect("message timer");
    assert_eq!(timer.p2, 100 / (8 + 1));
}

// `P2` is a byte in the reference (`SRC/GAMEVARS.PAS`); `0 - 1` wraps to 255
// and the line stays (`SRC/ELEMENTS.PAS:67-69`). The game-over message hits this
// with a zero `TickTimeDuration`.
#[test]
fn message_timer_p2_zero_wraps_and_keeps_the_line() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    engine.state.tick_time_duration = 0;
    engine.state.display_message(32000, "Game over");
    engine.tick().expect("tick");
    let timer = engine
        .state()
        .board
        .stats
        .iter()
        .find(|stat| stat.x == 0 && stat.y == 0)
        .expect("message timer");
    assert_eq!(timer.p2, 255);
    let (message, color) = engine.message_state().expect("message line");
    assert_eq!(message, "Game over");
    assert_eq!(color, 9);
}

// A loaded board can carry its own `(0, 0)` timer and message; the previous
// board's written `P2` must not color it (`SRC/GAME.PAS:216-268`,
// `ELEMENTS.PAS:67-68`).
#[test]
fn message_line_p2_resets_on_board_change() {
    let first = board_with_player();
    let mut second = board_with_player();
    let mut timer = empty_stat(0, 0);
    timer.p2 = 22;
    second.stats.push(timer);
    second.info.message = PascalString::new("Saved");
    let world = World {
        info: empty_info(),
        boards: vec![first.clone(), second],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).expect("two-board world");
    engine.state.display_message(200, "Current");
    engine.tick().expect("tick");
    assert!(engine.message_state().is_some());
    assert!(engine.change_board(1));
    assert!(
        engine.message_state().is_none(),
        "the loaded message is not drawn before its timer ticks"
    );
    engine.tick().expect("tick");
    let (message, _) = engine.message_state().expect("loaded message line");
    assert_eq!(message, "Saved");
}

// `#PUT` then `#SEND ALL` in the same pass must see a cycling stat appended
// mid-pass, matching `Board.StatCount` (`SRC/OOP.PAS:794-799`, `217-260`).
#[test]
fn oop_send_all_sees_a_stat_appended_in_the_same_pass() {
    let board = board_with_object("#PUT E LION\r#SEND ALL:TOUCH\r#END\r");
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(
        engine.state().board.stats.len(),
        engine.objects().len(),
        "runtime objects must include the appended lion"
    );
    assert_eq!(engine.state().board.stats[2].cycle, 2);
}

// `MoveStat` composes the moved tile's color from the old tile and the
// destination (`SRC/GAME.PAS:1014-1027`): a player tile keeps its full color,
// an empty destination keeps the old foreground, and a non-empty destination
// keeps the old foreground plus the destination background.
#[test]
fn move_stat_composes_the_reference_color_for_each_destination() {
    // Player source: the full source color survives, including the background.
    let mut board = board_with_player();
    board.tiles[0][1] = Tile {
        element: E_EMPTY,
        color: 0x50,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().move_stat(0, 2, 1);
    assert_eq!(
        engine.state().board.tiles[0][1],
        Tile {
            element: E_PLAYER,
            color: 0x1F,
        }
    );
    assert_eq!(
        engine.state().board.stats[0].under,
        Tile {
            element: E_EMPTY,
            color: 0x50,
        }
    );
    // The source cell is restored to the stat's previous `Under`
    // (`SRC/GAME.PAS:1027`).
    assert_eq!(engine.state().board.tiles[0][0], Tile::default());

    // Empty destination: only the source foreground survives.
    let mut board = board_with_player();
    let stat = add_tile_stat(&mut board, E_LION, 0x0E, 2, 2, Tile::default());
    board.tiles[1][2] = Tile {
        element: E_EMPTY,
        color: 0x50,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().move_stat(stat, 3, 2);
    assert_eq!(
        engine.state().board.tiles[1][2],
        Tile {
            element: E_LION,
            color: 0x0E,
        }
    );
    assert_eq!(engine.state().board.tiles[1][1], Tile::default());

    // Non-empty destination: source foreground plus destination background.
    let mut board = board_with_player();
    let stat = add_tile_stat(&mut board, E_LION, 0x0E, 3, 3, Tile::default());
    board.tiles[2][3] = Tile {
        element: E_SOLID,
        color: 0x70,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().move_stat(stat, 4, 3);
    assert_eq!(
        engine.state().board.tiles[2][3],
        Tile {
            element: E_LION,
            color: 0x7E,
        }
    );
    assert_eq!(engine.state().board.tiles[2][2], Tile::default());
}

// `RemoveStat` shifts later stats and rewrites shared-data owner links
// (`SRC/GAME.PAS:927-969`, ADR 0043): a link to the removed stat transfers to
// the earliest remaining dependent, a later link decrements, and an earlier
// link is unchanged. The reference never calls `RemoveStat(0)`; the port's
// no-op is a safety guard analogous to the `RemoveStat(-1)` no-op in DIV-024.
#[test]
fn remove_stat_rewrites_shared_links_and_rejects_stat_zero() {
    let mut board = board_with_player();
    let owner = add_tile_stat(&mut board, E_OBJECT, 0x0F, 2, 2, Tile::default());
    let removed = add_tile_stat(&mut board, E_OBJECT, 0x0F, 3, 3, Tile::default());
    let before = add_tile_stat(&mut board, E_OBJECT, 0x0F, 4, 4, Tile::default());
    let first = add_tile_stat(&mut board, E_OBJECT, 0x0F, 5, 5, Tile::default());
    let second = add_tile_stat(&mut board, E_OBJECT, 0x0F, 6, 6, Tile::default());
    let after = add_tile_stat(&mut board, E_OBJECT, 0x0F, 7, 7, Tile::default());
    board.stats[before].shared_from = Some(owner as u16);
    board.stats[first].shared_from = Some(removed as u16);
    board.stats[second].shared_from = Some(removed as u16);
    board.stats[after].shared_from = Some(before as u16);
    let mut engine = Engine::from_board(board, empty_info());

    assert!(!engine.state_mut().remove_stat(0));
    assert_eq!(engine.state().board.stats.len(), 7);

    assert!(engine.state_mut().remove_stat(removed));
    let stats = &engine.state().board.stats;
    assert_eq!(stats.len(), 6);
    assert_eq!(stats[before - 1].shared_from, Some(owner as u16));
    assert_eq!(stats[first - 1].shared_from, None);
    assert_eq!(stats[second - 1].shared_from, Some((first - 1) as u16));
    assert_eq!(stats[after - 1].shared_from, Some((before - 1) as u16));
}

// `RemoveStat` keeps a shared `Data` pointer alive while another stat still
// points at it (`SRC/GAME.PAS:933-941`), so removing the middle member of a
// three-sharer DOS chain keeps the survivors sharing. `BoardClose` then writes
// the largest earlier sharer (`SRC/GAME.PAS:192-198`), giving `[data, -1]`.
#[test]
fn remove_stat_keeps_the_dos_chain_for_a_middle_sharer() {
    let mut board = board_with_player();
    let owner = add_tile_stat(&mut board, E_OBJECT, 0x0F, 2, 2, Tile::default());
    let middle = add_tile_stat(&mut board, E_OBJECT, 0x0F, 3, 3, Tile::default());
    let last = add_tile_stat(&mut board, E_OBJECT, 0x0F, 4, 4, Tile::default());
    for index in [owner, middle, last] {
        board.stats[index].data = b"@A\r#END\r".to_vec();
    }
    board.stats[middle].shared_from = Some(owner as u16);
    board.stats[last].shared_from = Some(middle as u16);
    let mut engine = Engine::from_board(board, empty_info());

    assert!(engine.state_mut().remove_stat(middle));
    let stats = &engine.state().board.stats;
    assert_eq!(stats.len(), 3);
    assert_eq!(stats[owner].shared_from, None);
    assert_eq!(
        stats[last - 1].shared_from,
        Some(owner as u16),
        "the old last stat re-links to the surviving owner"
    );
    assert_eq!(stats[last - 1].data, stats[owner].data);
}

// `RemoveStat` decrements `CurrentStatTicked` only when the removed stat is
// before the cursor (`SRC/GAME.PAS:942-943`); equal and later removals leave
// it unchanged.
#[test]
fn remove_stat_adjusts_the_current_stat_ticked_cursor() {
    let mut board = board_with_player();
    let first = add_tile_stat(&mut board, E_OBJECT, 0x0F, 2, 2, Tile::default());
    let _equal = add_tile_stat(&mut board, E_OBJECT, 0x0F, 3, 3, Tile::default());
    let _last = add_tile_stat(&mut board, E_OBJECT, 0x0F, 4, 4, Tile::default());
    let mut engine = Engine::from_board(board, empty_info());

    engine.state_mut().current_stat_ticked = 3;
    assert!(engine.state_mut().remove_stat(first));
    assert_eq!(engine.state().current_stat_ticked, 2);

    // Removing the stat at the cursor itself does not decrement it.
    engine.state_mut().current_stat_ticked = 2;
    assert!(engine.state_mut().remove_stat(2));
    assert_eq!(engine.state().current_stat_ticked, 2);

    // Removing a later stat also leaves the cursor unchanged.
    engine.state_mut().current_stat_ticked = 0;
    assert!(engine.state_mut().remove_stat(1));
    assert_eq!(engine.state().current_stat_ticked, 0);
}

// Removing a stat rewrites ids already queued for later processing
// (`SRC/GAME.PAS:965-967`, ADR 0043): the removed id is dropped, later ids
// decrement, and the text-window source stat follows the shift. The queues are
// private and have no public observation point, so this white-box test pins
// the rewrite directly.
#[test]
fn remove_stat_rewrites_queued_stat_indices() {
    let mut board = board_with_player();
    add_tile_stat(&mut board, E_OBJECT, 0x0F, 2, 2, Tile::default());
    add_tile_stat(&mut board, E_OBJECT, 0x0F, 3, 3, Tile::default());
    add_tile_stat(&mut board, E_OBJECT, 0x0F, 4, 4, Tile::default());
    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().moved_stats = vec![(1, 1, 1), (2, 2, 2), (3, 3, 3)];
    engine.state_mut().pending_sends = vec![
        (1, "A".to_string()),
        (2, "B".to_string()),
        (3, "C".to_string()),
    ];
    engine.state_mut().text_window = Some(TextWindow::new("Test", &[], 3));

    assert!(engine.state_mut().remove_stat(2));
    assert_eq!(engine.state().moved_stats, vec![(1, 1, 1), (2, 3, 3)]);
    assert_eq!(
        engine.state().pending_sends,
        vec![(1, "A".to_string()), (2, "C".to_string())]
    );
    assert_eq!(
        engine
            .state()
            .text_window
            .as_ref()
            .expect("text window")
            .source_stat,
        2
    );
}

// A text-window source stat equal to the removed stat is left stale rather
// than decremented; only later source stats follow the shift
// (`SRC/GAME.PAS:965-967`; the port-side queue rewrite).
#[test]
fn remove_stat_keeps_an_equal_text_window_source() {
    let mut board = board_with_player();
    add_tile_stat(&mut board, E_OBJECT, 0x0F, 2, 2, Tile::default());
    add_tile_stat(&mut board, E_OBJECT, 0x0F, 3, 3, Tile::default());
    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().text_window = Some(TextWindow::new("Test", &[], 2));

    assert!(engine.state_mut().remove_stat(2));
    assert_eq!(
        engine
            .state()
            .text_window
            .as_ref()
            .expect("text window")
            .source_stat,
        2
    );
}

// `TextWindowSelect` blocks inside the tick proc (`SRC/TXTWIND.PAS:273`,
// `SRC/OOP.PAS:843`), so the reference's remaining stats wait until the window
// closes and then tick in the same cycle (`SRC/GAME.PAS:1570-1591`). The port
// must not tick the later stats before the window freezes the cycle.
#[test]
fn text_window_pauses_the_cycle_and_resumes_after_close() {
    let mut board = board_with_object("@Talker\rHello\rWorld\r#END\r");
    let mut star = empty_stat(6, 6);
    star.p1 = 1;
    star.p2 = 100;
    board.stats.push(star);
    board.tiles[5][5] = Tile {
        element: E_STAR,
        color: 0x0F,
    };
    let mut engine = Engine::from_board(board, empty_info());

    engine.tick().expect("tick");
    assert!(engine.text_window().is_some(), "the object opens a window");
    assert!(engine.cycle_resume_pending());
    assert_eq!(
        engine.state().board.stats[2].p2,
        100,
        "the later star waits for the window to close"
    );
    assert_eq!(engine.state().tick, 1, "the cycle has not advanced");

    engine.close_text_window();
    engine.tick().expect("resume");
    assert_eq!(engine.state().board.stats[2].p2, 99);
    assert_eq!(
        engine.state().tick,
        1,
        "resuming finishes the same cycle instead of advancing"
    );
    assert!(!engine.cycle_resume_pending());

    engine.tick().expect("next cycle");
    assert_eq!(engine.state().tick, 2);
}

// `AddStat` draws the new tile (`SRC/GAME.PAS:922-923`), and the star draw proc
// increments/wraps the tile color (`SRC/ELEMENTS.PAS:669-675`), so a star
// created by `BoardShoot` starts at `$09`, not `$0F`.
#[test]
fn a_new_star_starts_one_draw_step_into_the_color_cycle() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    assert!(engine.state.board_shoot(E_STAR, 1, 1, 1, 0, 1));
    assert_eq!(engine.tile(2, 1).unwrap().element, E_STAR);
    assert_eq!(engine.tile(2, 1).unwrap().color, 0x09);
}

// When a text window opens after the `(0, 0)` timer's index, the reference has
// already ticked the timer in this cycle; resuming must not tick it again
// (`SRC/GAME.PAS:1157`, `1570-1573`, `SRC/ELEMENTS.PAS:62-78`).
#[test]
fn a_message_timer_passed_before_the_window_does_not_tick_again_on_resume() {
    let mut board = board_with_player();
    let mut timer = empty_stat(0, 0);
    timer.p2 = 11;
    timer.under = Tile {
        element: E_BOARD_EDGE,
        color: 0,
    };
    board.stats.push(timer);
    add_object_stat(&mut board, "@Talker\rHello\rWorld\r#END\r", 5, 5);
    board.info.message = PascalString::new("Hi");
    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().set_tile_0_0(Tile {
        element: E_MESSAGE_TIMER,
        color: 0,
    });
    // The timer is stat 1 and the window object is stat 2.
    assert_eq!(engine.state().board.stats[1].x, 0);
    assert_eq!(engine.state().board.stats[1].y, 0);
    assert_eq!(engine.state().board.stats[2].x, 5);

    engine.tick().expect("tick");
    assert!(engine.text_window().is_some());
    assert_eq!(
        engine.state().board.stats[1].p2,
        10,
        "the timer ticked before the window opened"
    );

    engine.close_text_window();
    engine.tick().expect("resume");
    assert_eq!(
        engine.state().board.stats[1].p2,
        10,
        "the resume must not tick the timer a second time"
    );
}

// When the window opens before the timer's index, the timer waits for the
// resume and ticks once in the same cycle (`SRC/GAME.PAS:1570-1573`).
#[test]
fn a_message_timer_after_the_window_ticks_once_on_resume() {
    let board = board_with_object("@Talker\rHello\rWorld\r#END\r");
    let mut engine = Engine::from_board(board, empty_info());
    engine.state.display_message(100, "Hi");
    engine.apply_stat_shifts();
    // The object is stat 1 and the timer is appended at stat 2.
    assert_eq!(engine.state().board.stats[2].x, 0);
    assert_eq!(engine.state().board.stats[2].y, 0);
    let p2_before = engine.state().board.stats[2].p2;

    engine.tick().expect("tick");
    assert!(engine.text_window().is_some());
    assert_eq!(
        engine.state().board.stats[2].p2,
        p2_before,
        "the timer waits for the window to close"
    );

    engine.close_text_window();
    engine.tick().expect("resume");
    assert_eq!(
        engine.state().board.stats[2].p2,
        p2_before - 1,
        "the timer ticks once on resume"
    );
}

// Reference `SRC/GAME.PAS:900`, `1157-1158`, `1251-1257`: when the
// stat table is already full (`stats.len() == MAX_STAT + 1 = 151`), `AddStat`
// refuses, and both `BoardShoot` and `DisplayMessage` still write their
// post-`AddStat` fields into `Board.Stats[Board.StatCount]` (`stats[150]`).
#[test]
fn full_stat_table_board_shoot_and_display_message_overwrite_stat_150_r12_l7() {
    let mut board = board_with_player();
    // Fill stats 1..=150 (total 151 entries, `Board.StatCount == MAX_STAT`).
    for idx in 1..=MAX_STAT {
        let col = ((idx - 1) % 50) as u8 + 5;
        let row = ((idx - 1) / 50) as u8 + 5;
        board.tiles[row as usize - 1][col as usize - 1] = Tile {
            element: E_OBJECT,
            color: 0x0F,
        };
        let mut s = empty_stat(col, row);
        s.p1 = 7;
        s.p2 = 9;
        s.step_x = 0;
        s.step_y = 0;
        board.stats.push(s);
    }
    assert_eq!(board.stats.len(), MAX_STAT + 1);

    let mut engine = Engine::from_board(board, empty_info());
    // `BoardShoot` onto empty `(2, 1)` refuses `AddStat` but overwrites `stats[150]`.
    assert!(engine.state_mut().board_shoot(E_BULLET, 1, 1, 1, 0, 1));
    assert_eq!(engine.board().stats.len(), MAX_STAT + 1);
    let last = &engine.board().stats[MAX_STAT];
    assert_eq!(last.p1, 1);
    assert_eq!(last.step_x, 1);
    assert_eq!(last.step_y, 0);
    assert_eq!(last.p2, 100);

    // `DisplayMessage` refuses `AddStat` at 151 stats and overwrites `stats[150].p2`.
    engine.state_mut().display_message(200, "Full table");
    assert_eq!(engine.board().stats.len(), MAX_STAT + 1);
    assert_eq!(
        engine.board().stats[MAX_STAT].p2,
        message_timer_p2(200, engine.state().tick_time_duration)
    );
}

// Reference: `BoardOpen` (`SRC/GAME.PAS:216-268`) only decodes `Tiles[1..60][1..25]`
// and leaves `Board.Tiles[0][0]` untouched. `GamePlayLoop` dispatches
// `ElementDefs[Board.Tiles[X][Y].Element].TickProc` (`SRC/GAME.PAS:1573`), so a
// saved `(0, 0)` stat is dormant while `Board.Tiles[0][0]` is still `E_BOARD_EDGE`.
// RUNTIME-CONFIRMED against real ZZT.EXE 3.2.
#[test]
fn saved_origin_stat_is_dormant_while_tile_0_0_is_board_edge() {
    let mut board = board_with_player();
    let mut timer = empty_stat(0, 0);
    timer.cycle = 1;
    timer.p2 = 10;
    timer.under = Tile {
        element: E_BOARD_EDGE,
        color: 0,
    };
    board.stats.push(timer);
    board.info.message = PascalString::new("Saved");

    let mut engine = Engine::from_board(board, empty_info());
    assert_eq!(engine.state().tile_0_0().element, E_BOARD_EDGE);

    for _ in 0..5 {
        engine.tick().expect("tick");
    }
    assert_eq!(
        engine.board().stats[1].p2,
        10,
        "saved (0, 0) stat must not decrement while Board.Tiles[0][0] is E_BOARD_EDGE"
    );
    assert!(
        engine.message_state().is_none(),
        "dormant (0, 0) stat must not draw the message line"
    );
}

// Reference: changing boards while a message timer is active leaves
// `Board.Tiles[0][0] = E_MESSAGE_TIMER` (`SRC/GAME.PAS:216-276, 907, 916-920`),
// so the next `DisplayMessage` on the destination board captures
// `Under = (E_MESSAGE_TIMER, 0)`. RUNTIME-CONFIRMED against real ZZT.EXE 3.2.
#[test]
fn board_change_with_active_message_carries_tile_0_0_into_next_timer_under() {
    let first = board_with_player();
    let second = board_with_player();
    let world = World {
        info: empty_info(),
        boards: vec![first, second],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).expect("two-board world");
    engine.state_mut().display_message(200, "Before");
    assert_eq!(engine.state().tile_0_0().element, E_MESSAGE_TIMER);
    assert_eq!(
        engine.board().stats.last().expect("timer").under,
        Tile {
            element: E_BOARD_EDGE,
            color: 0,
        }
    );

    assert!(engine.change_board(1));
    assert_eq!(engine.state().tile_0_0().element, E_MESSAGE_TIMER);

    engine.state_mut().display_message(200, "After");
    assert_eq!(
        engine.board().stats.last().expect("timer").under,
        Tile {
            element: E_MESSAGE_TIMER,
            color: 0,
        }
    );
}

// Reference: removing a saved `(0, 0)` stat whose `Under` is `E_MESSAGE_TIMER`
// (as in `1ENCY3C.ZZT`/`2ENCY3C.ZZT` board 0 during `GameTitleLoop`'s
// `DisplayMessage(0, '')`, `SRC/GAME.PAS:945, 1151-1154, 1504`) writes
// `E_MESSAGE_TIMER` into `Board.Tiles[0][0]`, which then persists across
// subsequent `DisplayMessage` calls. RUNTIME-CONFIRMED against real ZZT.EXE 3.2.
#[test]
fn clearing_saved_origin_stat_restores_its_under_into_tile_0_0() {
    let mut board = board_with_player();
    let mut timer = empty_stat(0, 0);
    timer.cycle = 1;
    timer.p2 = 20;
    timer.under = Tile {
        element: E_MESSAGE_TIMER,
        color: 0,
    };
    board.stats.push(timer);
    board.info.message = PascalString::new("E");

    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().display_message(0, "");
    assert_eq!(
        engine.state().tile_0_0(),
        Tile {
            element: E_MESSAGE_TIMER,
            color: 0,
        }
    );

    engine.state_mut().display_message(200, "Next");
    assert_eq!(
        engine.board().stats.last().expect("timer").under,
        Tile {
            element: E_MESSAGE_TIMER,
            color: 0,
        }
    );
}
