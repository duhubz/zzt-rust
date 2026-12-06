//! Statless-element behavior that reads the reference `Board.Stats[-1]`.
//!
//! In DOS `Board.Stats[-1]` is not uninitialized memory: `TBoard` places
//! `Stats` directly after `Tiles[0..61][0..26]` and `StatCount`
//! (`SRC/GAMEVARS.PAS:80-92, 130-136`), and `BoardCreate` fills the outer
//! border with `TileBoardEdge = (Element:1, Color:0)` (`SRC/GAME.PAS:291-298`).
//! The aliased record is therefore deterministic (`P1 = 0`, `P3 = 0`,
//! `StepX = StepY = 256`). These tests pin the observable behavior a real ZZT
//! world can rely on; they replace the old "undefined, render `?`" assumption
//! (DIV-008).

use zzt_port::engine::{E_BOMB, E_OBJECT, E_PASSAGE, E_PLAYER, Engine, PlayerMove, board_cell};
use zzt_port::world::World;

mod common;
use common::{
    add_stat, board_with_player, empty_board, set_tile, stat, world_info, world_info_with,
};

// Reference `ElementObjectDraw` reads `Board.Stats[GetStatIdAt(x, y)].P1`
// (`SRC/ELEMENTS.PAS:949-952`). With no stat, `GetStatIdAt` is -1, so it reads
// `Board.Stats[-1].P1`, which is `Tiles[61][15].Color` = 0 after `BoardCreate`
// (`SRC/GAMEVARS.PAS:130-136`, `SRC/GAME.PAS:291-298`). The port therefore
// draws a blank cell (CP437 #0), not `?` (DIV-008).
#[test]
fn statless_object_draws_the_stats_minus_one_blank_glyph() {
    let mut board = board_with_player(5, 5);
    set_tile(&mut board, 5, 6, E_OBJECT, 0x0E);
    let engine = Engine::from_board(board, world_info());

    let appearance = board_cell(engine.state(), 5, 6).expect("object cell");
    assert_eq!(appearance.glyph, 0, "Board.Stats[-1].P1 is 0");
}

// Reference `ElementObjectTouch` calls `GetStatIdAt(x, y)` (which is -1 for a
// statless object) and then `OopSend(-statId, 'TOUCH', false)`, i.e.
// `OopSend(+1, ...)`. A positive id sets `respectSelfLock := false`
// (`SRC/OOP.PAS:492-502`), so stat 1 receives `:TOUCH` even when `#LOCK`ed.
// This is the "remote touch" wiring real worlds use.
#[test]
fn statless_object_touch_reaches_stat_one_through_lock() {
    let mut board = board_with_player(5, 5);
    // The statless object the player is blocked by at (5, 6).
    set_tile(&mut board, 5, 6, E_OBJECT, 0x0E);
    // Stat 1 locks itself, then only runs its `:TOUCH` label.
    let mut object = stat(20, 5, 1, 0, 0);
    object.data = b"@Remote\r#lock\r#end\r:TOUCH\r#give score 7\r#end\r".to_vec();
    add_stat(&mut board, 20, 5, E_OBJECT, object);

    let mut engine = Engine::from_board(board, world_info());
    engine.tick_stat(1).expect("lock tick");
    assert_eq!(engine.info().score, 0, "#LOCK holds before the touch");

    // A statless object is not walkable, so the move is blocked, but the touch
    // runs before the walkability check (`SRC/ELEMENTS.PAS:1396-1400`).
    assert_eq!(engine.move_player(0, 1), PlayerMove::Blocked);
    engine.tick_stat(1).expect("touch tick");
    assert_eq!(engine.info().score, 7, "the locked stat 1 received TOUCH");
}

// Reference `ElementObjectTouch` on a board with no stat 1 has nothing to send
// to; the port must stay safe instead of indexing out of range.
#[test]
fn statless_object_touch_without_stat_one_is_safe() {
    let mut board = board_with_player(5, 5);
    set_tile(&mut board, 5, 6, E_OBJECT, 0x0E);
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(0, 1), PlayerMove::Blocked);
    // No panic; the player is untouched.
    assert_eq!(engine.player_position(), (5, 5));
}

// Reference `BoardPassageTeleport` calls
// `BoardChange(Board.Stats[GetStatIdAt(x, y)].P3)` (`SRC/GAME.PAS:1331`). A
// statless passage reads `Board.Stats[-1].P3 = Tiles[61][16].Color` = 0, so it
// teleports to board 0 and lands on the last matching-color passage there
// (`SRC/GAME.PAS:1333-1346`).
#[test]
fn statless_passage_teleports_to_board_zero_through_stats_minus_one_p3() {
    let mut title = empty_board("Title");
    title.stats[0].x = 2;
    title.stats[0].y = 2;
    set_tile(&mut title, 2, 2, E_PLAYER, 0x1F);
    set_tile(&mut title, 10, 10, E_PASSAGE, 0x0D);

    let mut second = board_with_player(5, 5);
    // Statless passage of the same color the touched tile carries.
    set_tile(&mut second, 5, 6, E_PASSAGE, 0x0D);

    let mut info = world_info_with("Statless passage", 0);
    info.current_board = 1;
    let world = World {
        info,
        boards: vec![title, second],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).unwrap();

    assert_eq!(engine.move_player(0, 1), PlayerMove::Moved);
    assert_eq!(engine.info().current_board, 0, "Board.Stats[-1].P3 is 0");
    assert_eq!(engine.player_position(), (10, 10));
}

// Reference `ElementBombTouch` reads `Board.Stats[GetStatIdAt(x, y)].P1`
// (`SRC/ELEMENTS.PAS:582-594`). A statless bomb reads `Board.Stats[-1].P1 = 0`
// and writes `P1 := 9`; in DOS that lands in `Board.Tiles[61][15].Color` and
// persists. Every statless object then draws CP437 #9 and every statless bomb
// draws `48 + 9 = 57` (`'9'`), matching `ElementBombDraw`
// (`SRC/ELEMENTS.PAS:546-553`).
#[test]
fn statless_bomb_touch_activates_stats_minus_one_p1() {
    let mut board = board_with_player(5, 5);
    set_tile(&mut board, 5, 6, E_BOMB, 0x0E);
    // A statless object elsewhere, to observe the shared P1 change.
    set_tile(&mut board, 2, 1, E_OBJECT, 0x0E);
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(board_cell(engine.state(), 2, 1).unwrap().glyph, 0);
    engine.take_screen_events();

    // A bomb is not walkable, so the step is blocked, but the touch activates it.
    assert_eq!(engine.move_player(0, 1), PlayerMove::Blocked);

    // `ElementBombTouch` calls `BoardDrawTile(X, Y)` on `Board.Stats[-1]`,
    // whose `(X, Y)` is `(0, 1)` (off-board), so `(5, 6)` itself is not
    // redrawn by the activation (`SRC/ELEMENTS.PAS:586-587`).
    let events = engine.take_screen_events();
    assert!(
        !events.iter().any(|event| event.x == 4 && event.y == 5),
        "BoardDrawTile(0, 1) must not redraw the statless bomb at (5, 6)"
    );
    assert!(
        events.iter().any(|event| event.x == 15
            && event.y == 3
            && event.appearance.glyph == b' '
            && event.appearance.attribute == 0x00),
        "BoardDrawTile(0, 1) calls VideoWriteText(255, 0) which wraps to screen cell (15, 3)"
    );

    assert_eq!(
        board_cell(engine.state(), 5, 6).unwrap().glyph,
        57,
        "the statless bomb now draws '9'"
    );
    assert_eq!(
        board_cell(engine.state(), 2, 1).unwrap().glyph,
        9,
        "statless objects now draw CP437 #9"
    );
    assert!(
        engine
            .state()
            .messages
            .iter()
            .any(|message| message == "Bomb activated!"),
        "the activation message was shown"
    );

    // Touching the activated statless bomb again runs `ElementPushablePush(0, 1)`
    // on `E_BOARD_EDGE`, so a statless bomb is never pushable even with P1 = 9
    // (`SRC/ELEMENTS.PAS:590-592`).
    assert_eq!(engine.move_player(0, 1), PlayerMove::Blocked);
    assert_eq!(engine.player_position(), (5, 5));
    assert_eq!(engine.tile(5, 6).unwrap().element, E_BOMB);
    assert_eq!(engine.tile(5, 7).unwrap().element, 0);
}

// The `Board.Stats[-1]` record survives `BoardChange` because DOS never
// reinitializes `Board.Tiles[61]` after `BoardCreate` (`SRC/GAME.PAS:291-298`).
// A statless bomb activation on one board therefore changes statless object
// glyphs after a board change within the same session.
#[test]
fn stats_minus_one_p1_persists_across_board_change() {
    // Player at the bottom row so a downward move crosses the south edge.
    let mut first = board_with_player(5, 25);
    // Statless bomb directly north of the player.
    set_tile(&mut first, 5, 24, E_BOMB, 0x0E);
    first.info.neighbor_boards[1] = 1;

    let mut second = empty_board("Second");
    second.stats[0].x = 5;
    second.stats[0].y = 5;
    set_tile(&mut second, 5, 5, E_PLAYER, 0x1F);
    set_tile(&mut second, 2, 1, E_OBJECT, 0x0E);

    let mut info = world_info_with("Persist", 0);
    info.current_board = 0;
    let world = World {
        info,
        boards: vec![first, second],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).unwrap();

    // Activate the statless bomb on board 0.
    assert_eq!(engine.move_player(0, -1), PlayerMove::Blocked);
    assert_eq!(board_cell(engine.state(), 5, 24).unwrap().glyph, 57);

    // Cross the south board edge into board 1.
    assert_eq!(engine.move_player(0, 1), PlayerMove::Moved);
    assert_eq!(engine.info().current_board, 1);
    assert_eq!(
        board_cell(engine.state(), 2, 1).unwrap().glyph,
        9,
        "the activated P1 survives the board change"
    );
}
