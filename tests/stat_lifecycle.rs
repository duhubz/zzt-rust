// Reference-cited tests for the Stat lifecycle REAL GAP groups in
// `docs/spec/mutation-triage.md`. Expectations come from `DisplayMessage`
// (`SRC/GAME.PAS:1149-1161`, `StatTemplateDefault` at `SRC/GAME.PAS:102-106`),
// `BoardAttack` (`SRC/GAME.PAS:1224-1244`, cursor decrement at `:1233-1234`,
// stat loop at `:1570-1575`), `ElementDuplicatorTick`/`AddStat`
// (`SRC/ELEMENTS.PAS:963-999`, `SRC/GAME.PAS:898-925`), the duplicator
// player-front touch (`SRC/ELEMENTS.PAS:973-975`) with
// `ElementBoardEdgeTouch` (`SRC/ELEMENTS.PAS:1214-1258`), and
// `ElementObjectTick` (`SRC/ELEMENTS.PAS:932-947`) with `OopSend`'s negative-id
// self-lock (`SRC/OOP.PAS:497-508`).

use zzt_port::engine::{
    E_BEAR, E_BOARD_EDGE, E_DUPLICATOR, E_EMPTY, E_OBJECT, E_PLAYER, E_SOLID, E_WATER, Engine,
    PlayerMove,
};
use zzt_port::world::{Board, World};

mod common;
use common::{add_stat, board_with_player, empty_board, set_tile, stat, world_info};

/// `tests/common::board_with_player` leaves element `2` (the message timer) on
/// the player's tile; the reference player tile is `E_PLAYER`
/// (`SRC/GAMEVARS.PAS:222`), which the bear and duplicator touch paths test.
fn player_board(x: u8, y: u8) -> Board {
    let mut board = board_with_player(x, y);
    set_tile(&mut board, x, y, E_PLAYER, 0x1F);
    board
}

// Reference: `DisplayMessage` creates the timer through `AddStat` with
// `StatTemplateDefault` (`SRC/GAME.PAS:1151-1158`), whose `Follower`/`Leader`
// are both `-1` (`SRC/GAME.PAS:102-106`). The timer record is serialized
// verbatim, so both the live board and a snapshot must expose `-1`.
#[test]
fn message_timer_uses_the_default_follower_and_leader() {
    let mut board = player_board(1, 1);
    set_tile(&mut board, 2, 1, E_WATER, 0x09);
    let mut engine = Engine::from_board(board, world_info());

    // `ElementWaterTouch` displays a 100-tick message (`SRC/ELEMENTS.PAS:1262`).
    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);

    let timer = engine.board().stats.last().expect("message timer stat");
    assert_eq!((timer.x, timer.y), (0, 0));
    assert_eq!(timer.follower, -1);
    assert_eq!(timer.leader, -1);

    let snapshot = engine.snapshot();
    let saved = snapshot.boards[0]
        .stats
        .last()
        .expect("serialized message timer");
    assert_eq!(saved.follower, -1);
    assert_eq!(saved.leader, -1);
}

// Reference: `BoardAttack` decrements `CurrentStatTicked` when
// `attackerStatId > 0` and `attackerStatId <= CurrentStatTicked`
// (`SRC/GAME.PAS:1233-1234`) after `DamageStat` removed the attacker. The stat
// loop then advances to `CurrentStatTicked + 1` (`SRC/GAME.PAS:1570-1575`), so
// the stat that shifted into the attacker's slot is ticked in the same cycle.
// A bear attacking the player is the `attackerStatId > 0` case
// (`SRC/ELEMENTS.PAS:190-191`); its removal shifts the following object down.
#[test]
fn board_attack_decrements_the_tick_cursor_so_the_shifted_stat_ticks() {
    let mut board = player_board(1, 1);
    let mut bear = stat(2, 1, 1, 8, 0);
    bear.step_x = -1;
    add_stat(&mut board, 2, 1, E_BEAR, bear);

    let mut object = stat(3, 1, 1, 2, 0);
    object.data = b"@Second\rSecond!\r#END\r".to_vec();
    add_stat(&mut board, 3, 1, E_OBJECT, object);

    let mut engine = Engine::from_board(board, world_info());
    engine.tick().expect("tick");

    // The bear was stat 1 and the object stat 2. Removing the bear shifts the
    // object to slot 1; the cursor must decrement so slot 1 is ticked.
    assert_eq!(engine.info().health, 90);
    assert_eq!(engine.board().stats.len(), 3);
    assert!(
        engine.messages().iter().any(|message| message == "Second!"),
        "the object shifted into the attacker's slot must tick this cycle"
    );
}

// Reference: `ElementDuplicatorTick` calls the front tile's `TouchProc` when
// the back tile is the player (`SRC/ELEMENTS.PAS:973-975`). An in-grid
// `E_BOARD_EDGE` front tile (possible after a border copy, `:990-994`) runs
// `ElementBoardEdgeTouch`, which changes to neighbor 3 with entry `(1, Y)` when
// the delta is zero (`SRC/ELEMENTS.PAS:1214-1258`).
#[test]
fn in_grid_board_edge_touch_enters_the_linked_board() {
    let mut first = player_board(5, 3);
    let mut duplicator = stat(5, 4, 1, 5, 0);
    duplicator.step_y = 1;
    add_stat(&mut first, 5, 4, E_DUPLICATOR, duplicator);
    // The duplicator's front tile is in-grid; a copied border tile can put an
    // `E_BOARD_EDGE` here without leaving the board.
    set_tile(&mut first, 5, 5, E_BOARD_EDGE, 0x00);
    first.info.neighbor_boards[3] = 1;

    let mut second = empty_board("Second");
    // The loaded board's stat 0 starts at the saved position; `BoardChange`
    // moves it to the entry coordinate (1, Y) on a successful transition.
    set_tile(&mut second, 1, 1, E_PLAYER, 0x1F);

    let world = World {
        info: world_info(),
        boards: vec![first, second],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).expect("world");

    engine.tick_stat(1).expect("duplicator tick");

    assert_eq!(engine.info().current_board, 1);
    assert_eq!(engine.player_position(), (1, 3));
    assert_eq!(engine.tile(1, 3).expect("entry tile").element, E_PLAYER);
}

// Reference: `ElementObjectTick` moves when `(StepX <> 0) or (StepY <> 0)`
// (`SRC/ELEMENTS.PAS:940`) and calls `MoveStat(statId, X + StepX, Y + StepY)`
// (`:942`). A vertical-only step must move one row in the step direction.
#[test]
fn object_with_a_vertical_step_moves_one_tile_down() {
    let mut board = player_board(1, 1);
    let mut object = stat(5, 5, 1, 2, 0);
    object.step_y = 1;
    object.data = b"@Mover\r#END\r".to_vec();
    add_stat(&mut board, 5, 5, E_OBJECT, object);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("object tick");

    assert_eq!(engine.object(1).expect("object").y, 6);
    assert_eq!(engine.tile(5, 6).expect("moved tile").element, E_OBJECT);
    assert_eq!(engine.tile(5, 5).expect("old tile").element, E_EMPTY);
}

// Reference: `ElementObjectTick` only enters the move block for a non-zero
// step (`SRC/ELEMENTS.PAS:940`), so a zero-step object never probes its own
// tile and never sends `THUD`. The `:THUD` label is reached only by a send; the
// sequential path stops at `#END`.
#[test]
fn object_with_no_step_does_not_send_thud() {
    let mut board = player_board(1, 1);
    let mut object = stat(5, 5, 1, 2, 0);
    object.data = b"@Idle\r#END\r:THUD\rThud!\r#END\r".to_vec();
    add_stat(&mut board, 5, 5, E_OBJECT, object);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("object tick");
    engine.tick_stat(1).expect("follow-up tick");

    assert!(
        !engine.messages().iter().any(|message| message == "Thud!"),
        "a zero-step object must not probe its own tile"
    );
    assert_eq!(engine.object(1).expect("object").x, 5);
    assert_eq!(engine.object(1).expect("object").y, 5);
}

// Reference: a blocked object move sends `OopSend(-statId, 'THUD', false)`
// (`SRC/ELEMENTS.PAS:944`). The negative id makes `OopSend` respect the
// object's `#LOCK` (`SRC/OOP.PAS:497-508`), so a locked object ignores its own
// THUD and the `:THUD` label never runs.
#[test]
fn locked_object_ignores_its_own_thud() {
    let mut board = player_board(1, 1);
    let mut object = stat(5, 5, 1, 2, 0);
    object.step_x = 1;
    object.data = b"@Locked\r#LOCK\r#END\r:THUD\rThud!\r#END\r".to_vec();
    add_stat(&mut board, 5, 5, E_OBJECT, object);
    set_tile(&mut board, 6, 5, E_SOLID, 0x07);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("object tick");
    engine.tick_stat(1).expect("follow-up tick");

    assert!(
        !engine.messages().iter().any(|message| message == "Thud!"),
        "a locked object must ignore a THUD sent with a negative id"
    );
    assert_eq!(engine.object(1).expect("object").x, 5);
    assert_eq!(engine.object(1).expect("object").y, 5);
}

// Reference: the duplicator copies a stat-backed front tile through `AddStat`
// (`SRC/ELEMENTS.PAS:984-987`). `AddStat` composes the target color from the
// target tile only when it is `PlaceableOnTop`; the duplicator's copy path is
// guarded by `Board.Tiles[X - StepX][Y - StepY].Element = E_EMPTY`
// (`SRC/ELEMENTS.PAS:990-994`), so the empty back tile takes the `else` branch
// and keeps the front tile's full color (`SRC/GAME.PAS:916-919`).
#[test]
fn duplicator_copy_keeps_the_front_color_on_an_empty_back_tile() {
    let mut board = player_board(1, 1);
    let mut source = stat(5, 5, 1, 2, 0);
    source.data = b"@Source\r#END\r".to_vec();
    add_stat(&mut board, 5, 5, E_OBJECT, source);
    set_tile(&mut board, 5, 5, E_OBJECT, 0x2E);
    let mut duplicator = stat(5, 4, 1, 5, 0);
    duplicator.step_y = 1;
    add_stat(&mut board, 5, 4, E_DUPLICATOR, duplicator);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(2).expect("duplicator tick");

    let copy = engine.tile(5, 3).expect("copied tile");
    assert_eq!(copy.element, E_OBJECT);
    assert_eq!(copy.color, 0x2E);
}
