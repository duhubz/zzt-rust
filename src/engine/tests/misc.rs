use super::*;

// Reference: if the continued step from the start is blocked, the game
// stays paused and the teleport is not a successful `IsSave` move
// (`SRC/GAME.PAS:1192`, `1544-1567`).
#[test]
fn blocked_reenter_continuation_keeps_the_pause_signal() {
    let mut board = board_with_object("@Mover\r#END\r");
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
    board.tiles[1][1] = Tile {
        element: E_SOLID,
        color: 0x07,
    };
    add_tile_stat(&mut board, E_BEAR, 0x0E, 3, 1, Tile::default());
    let mut engine = Engine::from_board(board, empty_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_eq!(engine.player_position(), (1, 2));
    assert_eq!(engine.info().health, 90);
    assert!(engine.state_mut().take_reentered());
}

// Reference: stat 0 is the player ticked by the loop, but the port owns
// stat 0 through `move_player`; it must not be double-ticked by `tick_stat`
// or the loop (`GAME.PAS:1587`, ADR 0036).
#[test]
fn tick_stat_zero_is_a_no_op() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    engine.set_tick_input(TickInput {
        delta_x: 1,
        delta_y: 0,
        ..TickInput::default()
    });

    assert!(engine.tick_stat(0).unwrap().is_none());
    engine.tick().expect("tick");
    assert_eq!(engine.player_position(), (1, 1));
}

// Reference: elements without a `TickProc` keep the default no-op
// (`ElementDefaultTick`, `SRC/ELEMENTS.PAS:49-51`).
#[test]
fn default_element_tick_is_a_no_op() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[4][4] = Tile {
        element: E_SOLID,
        color: 0x07,
    };
    board.stats[1].cycle = 1;
    let mut engine = Engine::from_board(board, empty_info());

    assert!(engine.tick_stat(1).unwrap().is_none());
    assert_eq!(engine.tile(5, 5).unwrap().element, E_SOLID);
    assert_eq!(engine.object(1).unwrap().x, 5);
    assert_eq!(engine.object(1).unwrap().y, 5);
}

// Reference: `BoardAttack` calls `DamageStat(attackerStatId)` before the
// energized `E_PLAYER` score read; `RemoveStat` shifts later stats down, so
// `Board.Stats[attackerStatId]` names the next live stat, or keeps the
// removed record when the attacker was last (`SRC/GAME.PAS:1236-1239`,
// `965-966`).
#[test]
fn board_attack_scores_the_shifted_stat_after_removal() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.stats[0].x = 1;
    board.stats[0].y = 1;
    board.stats[1].x = 2;
    board.stats[1].y = 1;
    board.tiles[0][1] = Tile {
        element: E_BEAR,
        color: 0x06,
    };
    board.stats.push(empty_stat(3, 1));
    board.tiles[0][2] = Tile {
        element: E_TIGER,
        color: 0x0B,
    };
    let mut info = empty_info();
    info.energizer_ticks = 10;
    let mut engine = Engine::from_board(board, info);

    engine.state_mut().board_attack(1, 1, 1);

    // Slot 1 shifts the tiger into the removed bear's reference slot, so
    // the score is the tiger's 2, not the bear tile's restored 0.
    assert_eq!(engine.info().score, 2);
    assert_eq!(engine.state().board.stats.len(), 2);
    assert_eq!(engine.tile(2, 1).unwrap().element, E_EMPTY);
}

// Reference: `RemoveStat` shifts the next stat into the removed attacker's
// slot, so `Board.Stats[attackerStatId]` names it directly; a dead-slot skip
// would incorrectly find the following stat (`SRC/GAME.PAS:1236-1239`,
// `965-966`).
#[test]
fn board_attack_scores_the_shifted_stat_without_dead_slots() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.stats[0].x = 1;
    board.stats[0].y = 1;
    board.stats[1].x = 2;
    board.stats[1].y = 1;
    board.tiles[0][1] = Tile {
        element: E_BEAR,
        color: 0x06,
    };
    board.stats.push(empty_stat(3, 1));
    board.tiles[0][2] = Tile {
        element: E_GEM,
        color: 0x04,
    };
    board.stats.push(empty_stat(4, 1));
    board.tiles[0][3] = Tile {
        element: E_TIGER,
        color: 0x0B,
    };
    let mut info = empty_info();
    info.energizer_ticks = 10;
    let mut engine = Engine::from_board(board, info);

    engine.state_mut().board_attack(1, 1, 1);

    // The gem shifts into slot 1, so its (zero) score is read; a dead-slot
    // skip would have found the tiger and scored 2.
    assert_eq!(engine.info().score, 0);
    assert_eq!(engine.state().board.stats.len(), 3);
}

// Reference: when the removed attacker was the last stat, `RemoveStat`
// leaves the stale record in `Board.Stats[attackerStatId]`, so the score
// reads the restored `Under` tile at the attacker's own position
// (`SRC/GAME.PAS:1236-1239`, `965-966`).
#[test]
fn board_attack_scores_the_stale_last_stat_tile() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.stats[0].x = 1;
    board.stats[0].y = 1;
    board.stats[1].x = 2;
    board.stats[1].y = 1;
    board.tiles[0][1] = Tile {
        element: E_BEAR,
        color: 0x06,
    };
    board.stats[1].under = Tile {
        element: E_CENTIPEDE_SEGMENT,
        color: 0x0D,
    };
    let mut info = empty_info();
    info.energizer_ticks = 10;
    let mut engine = Engine::from_board(board, info);

    engine.state_mut().board_attack(1, 1, 1);

    // The stale last slot points at the bear's position, where
    // `RemoveStat` restored the `Under` segment (score 3).
    assert_eq!(engine.info().score, 3);
    assert_eq!(engine.tile(2, 1).unwrap().element, E_CENTIPEDE_SEGMENT);
}

// Reference: `BoardDrawTile` writes one cell from the state at the draw call
// (`SRC/GAME.PAS:366-399`). `DamageStat` changes stat 0's tile to `$7F`
// without a draw (`SRC/GAME.PAS:1175`), so a recorded appearance must survive
// the later undrawn mutation (ADR 0061).
#[test]
fn recorded_draw_keeps_the_draw_time_appearance() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    engine.state.record_draw(1, 1);
    assert_eq!(engine.state.screen_events().len(), 1);
    let appearance = engine.state.screen_events()[0].appearance;
    assert_eq!(appearance.attribute, 0x1F);
    assert_eq!(appearance.glyph, 2);

    // The undrawn `$7F` mutation does not change the recorded appearance.
    engine.state.board.tiles[0][0].color = 0x7F;
    assert_eq!(engine.state.screen_events()[0].appearance, appearance);

    // A later draw captures the new appearance, like the next
    // `ElementPlayerTick` resetting and drawing (`SRC/ELEMENTS.PAS:1334-1338`).
    engine.state.record_draw(1, 1);
    assert_eq!(engine.state.screen_events()[1].appearance.attribute, 0x7F);

    assert_eq!(engine.take_screen_events().len(), 2);
    assert!(engine.state.screen_events().is_empty());
}

// Reference: `BoardDrawTile` only addresses the 60x25 board (`SRC/GAME.PAS:366`);
// a coordinate outside it has no cell to record.
#[test]
fn record_draw_ignores_out_of_board_coordinates() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    engine.state.record_draw(0, 1);
    engine.state.record_draw(61, 1);
    engine.state.record_draw(1, 0);
    engine.state.record_draw(1, 26);
    assert!(engine.state.screen_events().is_empty());
}

// Reference: the DOS text screen is 80x25 (`SRC/VIDEO.PAS:354-369`). A base-screen
// write outside it has no cell to record; the sidebar ends at column 80 and the
// message row is row 25 (ADR 0062).
#[test]
fn record_screen_ignores_out_of_screen_coordinates() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    let appearance = CellAppearance::blank();
    engine.state.record_screen(ScreenEvent {
        x: 80,
        y: 0,
        appearance,
    });
    engine.state.record_screen(ScreenEvent {
        x: 0,
        y: 25,
        appearance,
    });
    engine.state.record_screen(ScreenEvent {
        x: 79,
        y: 24,
        appearance,
    });
    assert_eq!(engine.state.screen_events().len(), 1);
    assert_eq!(engine.state.screen_events()[0].x, 79);
    assert_eq!(engine.state.screen_events()[0].y, 24);
}

// Reference: a draw stores the stat-derived glyph at the draw call
// (`SRC/GAME.PAS:379-382`, `SRC/ELEMENTS.PAS:546`); a later stat mutation
// without a draw must not change it (ADR 0061).
#[test]
fn recorded_draw_keeps_a_stat_derived_glyph() {
    let mut board = board_with_player();
    board.tiles[0][1] = Tile {
        element: E_BOMB,
        color: 0x0F,
    };
    let mut bomb = empty_stat(2, 1);
    bomb.p1 = 5;
    board.stats.push(bomb);
    let mut engine = Engine::from_board(board, empty_info());

    engine.state.record_draw(2, 1);
    let appearance = engine.state.screen_events()[0].appearance;
    assert_eq!(appearance.glyph, 48u8.wrapping_add(5));

    // A later P1 change without a draw keeps the recorded glyph.
    engine.state.board.stats[1].p1 = 1;
    assert_eq!(
        engine.state.screen_events()[0].appearance.glyph,
        48u8.wrapping_add(5)
    );

    // The next draw sees the fuse glyph.
    engine.state.record_draw(2, 1);
    assert_eq!(engine.state.screen_events()[1].appearance.glyph, 11);
}
