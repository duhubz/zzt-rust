// Reference-cited reproductions for the Round 1 audit quirks. Each test asserts
// the DOS expectation and is ignored until the port fix lands; the audit
// reports are source-supported claims, so these pin the current divergence.

use zzt_port::engine::{
    E_BEAR, E_BOULDER, E_CENTIPEDE_HEAD, E_DUPLICATOR, E_EMPTY, E_GEM, E_LION, E_OBJECT, E_PLAYER,
    E_SCROLL, E_SOLID, E_STAR, E_TRANSPORTER, Engine, PlayerMove, ScreenEvent, TickInput,
};

mod common;
use common::{add_stat, board_with_player, set_tile, stat, world_info};

// Round 1 N1. Reference: `TextWindowSelect` blocks inside `OopExecute`
// (`SRC/TXTWIND.PAS:273`, `SRC/OOP.PAS:843`). The Kill link jumps the talker to
// `:kill` and `goto StartParsing`. `#change lion empty` calls `RemoveStat(1)`,
// which shifts the walker into the talker's slot and decrements
// `CurrentStatTicked` (`SRC/GAME.PAS:942-943`). `OopExecute`'s
// `with Board.Stats[statId]` and `var position` alias now point at the walker's
// record, so the talker's `#end` sets the walker's `DataPos` to -1 before its
// `#walk e` runs. The walker never moves.
// RUNTIME-CONFIRMED with ZZT.EXE 3.2 (May 1992 build) in DOSBox 0.74. After
// Kill, the saved game holds the talker at (20,5) and the walker at (20,6),
// both with DataPos -1 and the walker with StepX 0.
#[test]
fn a_link_removing_an_earlier_stat_ends_the_shifted_walker() {
    let mut board = board_with_player(1, 1);

    // The earlier stat removed by the link's `#change lion empty`.
    add_stat(&mut board, 10, 10, E_LION, stat(10, 10, 0, 0, 0));

    // The talking object at stat 2 opens the window; its `:kill` label removes
    // the lion at stat 1.
    let mut talker = stat(20, 5, 1, 0, 0);
    talker.data =
        b"@Talker\rHi\rThere\r!kill;Kill\r#end\r:kill\r#change lion empty\r#end\r".to_vec();
    add_stat(&mut board, 20, 5, E_OBJECT, talker);

    // The later walker at stat 3 shifts into stat 2 after the removal.
    let mut walker = stat(20, 6, 1, 0, 0);
    walker.data = b"#walk e\r#end\r".to_vec();
    add_stat(&mut board, 20, 6, E_OBJECT, walker);

    let mut engine = Engine::from_board(board, world_info());
    engine.tick().expect("opening tick");
    assert!(engine.text_window().is_some(), "the talker opens a window");
    assert!(engine.cycle_resume_pending());

    assert!(engine.send_text_window_link("kill"), "the self-link runs");
    for _ in 0..20 {
        engine.tick().expect("later ticks");
    }

    let state = |data: &[u8]| {
        engine
            .board()
            .stats
            .iter()
            .find(|stat| stat.data == data)
            .map(|stat| (stat.x, stat.y, stat.data_pos, stat.step_x, stat.step_y))
    };
    assert_eq!(engine.board().stats.len(), 3, "the lion is removed");
    assert_eq!(
        state(b"@Talker\rHi\rThere\r!kill;Kill\r#end\r:kill\r#change lion empty\r#end\r"),
        Some((20, 5, -1, 0, 0)),
    );
    assert_eq!(
        state(b"#walk e\r#end\r"),
        Some((20, 6, -1, 0, 0)),
        "the talker's #end lands on the shifted walker, which never walks"
    );
}

// Round 1 N2. Reference: `TextWindowSelect` calls `InputUpdate` in its loop
// (`SRC/TXTWIND.PAS:287`); Enter/Esc leave `InputDeltaX/Y = 0` (`INPUT.PAS:210-237`),
// so a player clone listed after the talking object stands still. The port
// reuses the stored `cycle_resume` input (`src/engine/mod.rs:5675-5682`) and
// clears it only when health is zero, so the clone moves with the key pressed
// before the window.
#[test]
fn a_clone_after_a_window_stands_still_when_the_window_is_accepted() {
    let mut board = board_with_player(1, 1);

    let mut talker = stat(20, 5, 1, 0, 0);
    talker.data = b"@Talker\rHi\rThere\r#end\r".to_vec();
    add_stat(&mut board, 20, 5, E_OBJECT, talker);

    // A stat-backed player clone at stat 2; (6, 5) is empty.
    let clone = stat(5, 5, 1, 0, 0);
    set_tile(&mut board, 5, 5, E_PLAYER, 0x1F);
    board.stats.push(clone);

    let mut engine = Engine::from_board(board, world_info());
    engine.set_tick_input(TickInput {
        delta_x: 1,
        delta_y: 0,
        direction_x: 1,
        direction_y: 0,
        ..TickInput::default()
    });

    engine.tick().expect("opening tick");
    assert!(engine.text_window().is_some());
    engine.close_text_window();
    engine.tick().expect("resume the same cycle");

    // The reference clone's movement branch calls `MoveStat(0, ...)`
    // (`SRC/ELEMENTS.PAS:1400`), so stale input moves the real player, not the
    // clone. DOS's window `InputUpdate` clears the delta, so stat 0 stays put.
    assert_eq!(
        engine.player_position(),
        (1, 1),
        "the clone tick must not move stat 0 after the window's InputUpdate clears the delta"
    );
}

// Round 1 / R12-L1 star push. Reference: `ElementStarTick` binds
// `with Board.Tiles[X + StepX][Y + StepY]` BEFORE `ElementPushablePush`
// (`SRC/ELEMENTS.PAS:684-695`). When pushing the boulder destroys the lower
// centipede head at stat 1, the boulder shifts into `statId = 2`. The `with`
// tile binding still points to `(11, 10)` (now `E_EMPTY`, walkable!), so
// `MoveStat(2, X + StepX, Y + StepY)` runs on the shifted boulder at `(12, 10)`
// with `Step = (0, 0)`, overwriting `(12, 10)` with its old `Under` (`E_EMPTY`)
// and leaving a ghost boulder stat at `(12, 10)` (R12-L1).
#[test]
fn a_star_push_into_a_lower_creature_uses_the_shifted_stat_fields() {
    let mut board = board_with_player(1, 1);
    // Put the player on the star's row so `CalcDirectionSeek` returns east.
    set_tile(&mut board, 1, 1, E_EMPTY, 0);
    board.stats[0].x = 15;
    board.stats[0].y = 10;
    set_tile(&mut board, 15, 10, E_PLAYER, 0x1F);

    // A centipede head is destructible but not pushable, so the boulder's push
    // destroys it and shifts the array (`SRC/ELEMENTS.PAS:690-693`).
    add_stat(&mut board, 12, 10, E_CENTIPEDE_HEAD, stat(12, 10, 0, 0, 0));

    // `P2 = 3` decrements to the even move branch.
    let mut star = stat(10, 10, 1, 0, 3);
    star.step_x = 1;
    add_stat(&mut board, 10, 10, E_STAR, star);

    // The boulder at stat 3 is pushed east into the centipede head at stat 1.
    add_stat(&mut board, 11, 10, E_BOULDER, stat(11, 10, 0, 0, 0));

    let mut engine = Engine::from_board(board, world_info());
    engine.tick_stat(2).expect("star tick");

    assert_eq!(
        engine.tile(12, 10).expect("pushed boulder cell").element,
        E_EMPTY,
        "DOS `with Board.Tiles[11][10]` sees `E_EMPTY` and calls `MoveStat(2, 12, 10)`, overwriting (12, 10) with `E_EMPTY` (R12-L1)"
    );
    assert_eq!(
        (engine.board().stats[2].x, engine.board().stats[2].y),
        (12, 10),
        "the ghost boulder stat remains at (12, 10) with `Under = E_BOULDER`"
    );
    assert_eq!(engine.board().stats[2].under.element, E_BOULDER);
    assert_eq!(
        engine.tile(11, 10).expect("old boulder cell").element,
        E_EMPTY,
        "the boulder's old cell stays empty"
    );
}

// Round 1 duplicator back-push. Reference: `ElementDuplicatorTick` pushes the
// back tile (`SRC/ELEMENTS.PAS:977-978`) and then re-reads `X - StepX`/`X + StepX`
// through the `with Board.Stats[statId]` alias (`:980-995`). When the push
// destroys a lower-index stat, the alias names the shifted stat, so the copy
// uses that stat's coordinates. The port caches the duplicator's back/front
// coordinates (`src/engine/mod.rs:3041-3085`).
#[test]
fn a_duplicator_back_push_copies_at_the_shifted_stat_coordinates() {
    let mut board = board_with_player(1, 1);

    // The creature removed by pushing the back boulder one tile further back.
    // A centipede head is destructible and not pushable, so the push destroys
    // it and shifts the stat array (`SRC/ELEMENTS.PAS:977-995`).
    add_stat(&mut board, 3, 5, E_CENTIPEDE_HEAD, stat(3, 5, 0, 0, 0));

    // Duplicator at stat 2 with its back tile at (4, 5).
    let mut duplicator = stat(5, 5, 1, 5, 0);
    duplicator.step_x = 1;
    add_stat(&mut board, 5, 5, E_DUPLICATOR, duplicator);

    // A later stat at stat 3 shifts into the duplicator's index; its front tile
    // holds the tile the reference copies.
    let mut walker = stat(20, 20, 0, 0, 0);
    walker.step_y = 1;
    walker.data = b"#end\r".to_vec();
    add_stat(&mut board, 20, 20, E_OBJECT, walker);
    set_tile(&mut board, 20, 21, E_SOLID, 0x07);

    // The back boulder at stat 4.
    add_stat(&mut board, 4, 5, E_BOULDER, stat(4, 5, 0, 0, 0));
    // The port's stale front tile also has a copyable solid.
    set_tile(&mut board, 6, 5, E_SOLID, 0x07);

    let mut engine = Engine::from_board(board, world_info());
    engine.tick_stat(2).expect("duplicator tick");

    assert_eq!(
        engine.tile(20, 19).expect("shifted back tile").element,
        E_SOLID,
        "DOS copies the shifted stat's front tile into its back tile"
    );
    assert_eq!(
        engine.tile(4, 5).expect("duplicator back tile").element,
        E_EMPTY,
        "the duplicator's own back tile stays empty"
    );
}

// Round 1 negative Cycle. Reference: the stat loop ticks when
// `(Cycle <> 0) and ((CurrentTick mod Cycle) = (CurrentStatTicked mod Cycle))`
// (`SRC/GAME.PAS:1572`). With `Cycle = -2`, tick 1, and stat 1, Turbo Pascal's
// `mod` returns 1 for both sides, so the stat ticks. The port requires
// `cycle > 0` (`src/engine/mod.rs:5624`), so a negative-cycle stat never ticks.
#[test]
fn a_negative_cycle_stat_ticks_in_dos() {
    let mut board = board_with_player(1, 1);
    let mut walker = stat(5, 5, -2, 0, 0);
    walker.data = b"#walk e\r#end\r".to_vec();
    add_stat(&mut board, 5, 5, E_OBJECT, walker);

    let mut engine = Engine::from_board(board, world_info());
    engine.tick().expect("tick 1");

    let walker_position = engine
        .board()
        .stats
        .iter()
        .find(|stat| stat.data == b"#walk e\r#end\r")
        .map(|stat| (stat.x, stat.y));
    assert_eq!(
        walker_position,
        Some((6, 5)),
        "DOS ticks the negative-cycle stat on this phase"
    );
}

// Round 1 scroll title after a self-`#change`. Reference: `ElementScrollTouch`
// passes `'Scroll'` as the `OopExecute` name (`SRC/ELEMENTS.PAS:1036`), and
// `OopExecute` keeps that name unless the text starts with `@`
// (`SRC/OOP.PAS:831-841`). The port derives the default title from the current
// tile element (`src/engine/mod.rs:3430-3447`), so a scroll that changes its own
// tile to a lion is titled "Interaction".
#[test]
fn a_scroll_that_changes_its_own_tile_keeps_the_scroll_title() {
    let mut board = board_with_player(5, 5);
    let mut scroll = stat(6, 5, 0, 0, 0);
    scroll.data = b"Line1\rLine2\r#change scroll lion\r".to_vec();
    add_stat(&mut board, 6, 5, E_SCROLL, scroll);

    let mut engine = Engine::from_board(board, world_info());
    let _ = engine.move_player(1, 0);

    let window = engine.text_window().expect("scroll text window");
    assert_eq!(
        window.title, "Scroll",
        "the reference passes the caller's scroll title"
    );
}

// Cycle-resume off-by-one (fix/audit-plan review). The talker at stat 1 opens a
// window; `TextWindowSelect` blocks inside its tick (`SRC/OOP.PAS:843`), and
// `replaceStat` is applied only after the window closes (`:855-860`), so
// `DamageStat` -> `RemoveStat(1)` runs while `CurrentStatTicked = 1`.
// `RemoveStat` decrements only when `statId < CurrentStatTicked`
// (`SRC/GAME.PAS:942-943`), so it stays 1; the walker shifts from stat 2 to 1
// and the loop's `CurrentStatTicked + 1 = 2` is past `StatCount`
// (`:1570-1578`). The walker is skipped for the rest of this cycle and steps
// east on the next one.
#[test]
fn a_stat_that_removes_itself_after_its_window_skips_the_shifted_stat() {
    for ending in ["#die", "#become gem"] {
        let mut board = board_with_player(1, 1);
        let mut talker = stat(20, 5, 1, 0, 0);
        talker.data = format!("@Talker\rHi\rThere\r{ending}\r").into_bytes();
        add_stat(&mut board, 20, 5, E_OBJECT, talker);
        let mut walker = stat(20, 8, 1, 0, 0);
        walker.data = b"#walk e\r#end\r".to_vec();
        add_stat(&mut board, 20, 8, E_OBJECT, walker);

        let mut engine = Engine::from_board(board, world_info());
        engine.tick().expect("opening tick");
        assert!(engine.text_window().is_some(), "{ending}: window opens");
        engine.close_text_window();
        engine.tick().expect("resume the same cycle");

        let walker_position = |engine: &Engine| {
            engine
                .board()
                .stats
                .iter()
                .find(|stat| stat.data == b"#walk e\r#end\r")
                .map(|stat| (stat.x, stat.y))
        };
        assert_eq!(
            walker_position(&engine),
            Some((20, 8)),
            "{ending}: DOS skips the stat that shifted into the removed slot"
        );

        engine.tick().expect("next cycle");
        assert_eq!(
            walker_position(&engine),
            Some((21, 8)),
            "{ending}: the walker ticks on the next cycle"
        );
    }
}

// Reference `SRC/ELEMENTS.PAS:604, 639` (R12-L2): `ElementTransporterMove`
// holds `with Board.Stats[transporterStat]` across its destination search push.
// If pushing a boulder off the exit tile destroys a lower-index creature,
// `ElementMove(X - deltaX, Y - deltaY, newX, newY)` moves the tile behind the
// shifted stat instead of the player behind the transporter.
#[test]
fn transporter_search_push_uses_shifted_stat_alias_r12_l2() {
    let mut board = board_with_player(10, 5);
    // Stat 1: destructible centipede head at (13, 5) — destroyed when the
    // transporter's search pushes the boulder at (12, 5) east.
    add_stat(&mut board, 13, 5, E_CENTIPEDE_HEAD, stat(13, 5, 0, 0, 0));
    // Stat 2: east-facing transporter at (11, 5).
    let mut transporter = stat(11, 5, 1, 0, 0);
    transporter.step_x = 1;
    add_stat(&mut board, 11, 5, E_TRANSPORTER, transporter);
    // Stat 3: decoy stat at (20, 10) that shifts into stat 2, with a gem at (19, 10).
    add_stat(&mut board, 20, 10, E_OBJECT, stat(20, 10, 0, 0, 0));
    set_tile(&mut board, 19, 10, E_GEM, 0x0A);
    // Non-stat boulder at (12, 5) right in front of the transporter.
    set_tile(&mut board, 12, 5, E_BOULDER, 0x0E);

    let mut engine = Engine::from_board(board, world_info());
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);

    // Search pushed boulder (12, 5) -> (13, 5), destroying stat 1 and shifting
    // decoy stat (20, 10) into stat 2. `ElementMove(20 - 1, 10, 12, 5)` moves
    // the gem from (19, 10) to (12, 5), leaving the player at (10, 5)!
    assert_eq!(engine.player_position(), (10, 5));
    assert_eq!(engine.tile(12, 5).unwrap().element, E_GEM);
    assert_eq!(engine.tile(19, 10).unwrap().element, E_EMPTY);
}

// Reference `SRC/ELEMENTS.PAS:1318, 1391-1404` (R12-L3): a stat-backed player
// clone runs inside `with Board.Stats[statId]`. When its touch destroys a
// lower-index bear (stat 1), stat 3 shifts into stat 2 and `MoveStat(0, X + dx, Y + dy)`
// moves stat 0 relative to the shifted stat's `(X, Y)`.
#[test]
fn player_clone_touch_uses_shifted_stat_alias_for_black_hole_step_r12_l3() {
    let mut board = board_with_player(1, 1);
    // Stat 1: bear at (11, 5) — directly east of the clone, destroyed on touch.
    add_stat(&mut board, 11, 5, E_BEAR, stat(11, 5, 0, 8, 0));
    // Stat 2: player clone at (10, 5).
    add_stat(&mut board, 10, 5, E_PLAYER, stat(10, 5, 1, 0, 0));
    // Stat 3: anchor stat at (30, 15) that shifts into stat 2 when stat 1 dies.
    add_stat(&mut board, 30, 15, E_OBJECT, stat(30, 15, 0, 0, 0));

    let mut engine = Engine::from_board(board, world_info());
    engine.set_tick_input(TickInput {
        delta_x: 1,
        delta_y: 0,
        shoot: false,
        direction_x: 1,
        direction_y: 0,
        key: None,
    });
    engine.tick().expect("clone tick");

    // Clone touched bear at (11, 5) -> bear removed -> stat 3 (30, 15) shifted
    // into stat 2 -> `MoveStat(0, 30 + 1, 15)` moves player stat 0 to (31, 15)!
    assert_eq!(
        engine.player_position(),
        (31, 15),
        "player clone black-hole step must use shifted alias coordinates (30+1, 15) (R12-L3)"
    );
}

// Reference `SRC/ELEMENTS.PAS:973-975, 1002-1003` (R12-L4): when a duplicator's
// player-front touch removes a lower-index stat, the post-touch `BoardDrawTile(X, Y)`
// draws the shifted stat's `(X, Y)` through `with Board.Stats[statId]`.
#[test]
fn duplicator_front_touch_draws_shifted_stat_alias_r12_l4() {
    let mut board = board_with_player(10, 5);
    // Stat 1: bear at (12, 5) — in front of the duplicator, removed by touch.
    add_stat(&mut board, 12, 5, E_BEAR, stat(12, 5, 0, 8, 0));
    // Stat 2: duplicator at (11, 5) facing east (`StepX = 1`, `P1 = 5` ready to fire).
    let mut dup = stat(11, 5, 1, 5, 0);
    dup.step_x = 1;
    add_stat(&mut board, 11, 5, E_DUPLICATOR, dup);
    // Stat 3: decoy stat at (40, 20) that shifts into stat 2 when stat 1 dies.
    add_stat(&mut board, 40, 20, E_OBJECT, stat(40, 20, 0, 0, 0));

    let mut engine = Engine::from_board(board, world_info());
    let _ = engine.take_screen_events();
    engine.tick_stat(2).expect("duplicator tick");

    // Board (40, 20) maps to 0-based screen (39, 19).
    let drew_shifted = engine
        .take_screen_events()
        .iter()
        .any(|event: &ScreenEvent| event.x == 39 && event.y == 19);
    assert!(
        drew_shifted,
        "duplicator post-touch BoardDrawTile(X, Y) must draw shifted stat 2 at (40, 20) (R12-L4)"
    );
}
