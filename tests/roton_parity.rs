//! Scenario parity tests adapted from Roton's ZZT integration suite.
//!
//! Roton is an independent C# ZZT/Super ZZT emulation with an in-memory
//! scenario test suite (`Source/Roton.Test/Roton/Integration`). These tests
//! re-create the ZZT-relevant scenarios in Rust against `zzt-port`'s engine and
//! cite both the Roton test name and the Reconstruction of ZZT symbol where the
//! behavior is defined. Super ZZT-only tests are intentionally omitted.
//!
//! Source: <https://github.com/SaxxonPike/roton>, ISC license. The scenarios are
//! rewritten rather than copied; see `docs/spec/reference-resources.md`.

use zzt_port::engine::{
    E_BEAR, E_BOARD_EDGE, E_BOULDER, E_BREAKABLE, E_CENTIPEDE_HEAD, E_EMPTY, E_GEM, E_INVISIBLE,
    E_NORMAL, E_OBJECT, E_PLAYER, E_PUSHER, E_SLIME, E_SOLID, E_TRANSPORTER, Engine, PlayerMove,
};
use zzt_port::world::{
    BOARD_HEIGHT, BOARD_WIDTH, Board, BoardInfo, PascalString, Tile, World, WorldInfo,
};

mod common;
use common::{add_stat, set_tile, stat};

fn world_info() -> WorldInfo {
    common::world_info_with("Roton parity", 10)
}

fn empty_board(name: &str) -> Board {
    Board {
        name: PascalString::new(name),
        tiles: [[Tile::default(); BOARD_WIDTH]; BOARD_HEIGHT],
        info: BoardInfo {
            max_shots: 255,
            is_dark: false,
            is_dark_raw: 0,
            neighbor_boards: [0; 4],
            reenter_when_zapped: false,
            reenter_when_zapped_raw: 0,
            message: PascalString::new(""),
            start_player_x: 1,
            start_player_y: 1,
            time_limit_sec: 0,
            padding: [0; 16],
        },
        stats: vec![stat(1, 1, 1, 2, 0)],
        trailing: Vec::new(),
    }
}

fn board_with_player(x: u8, y: u8) -> Board {
    let mut board = empty_board("Roton parity");
    board.stats[0].x = x;
    board.stats[0].y = y;
    set_tile(&mut board, x, y, E_PLAYER, 0x1F);
    board
}

fn add_object(board: &mut Board, x: u8, y: u8, code: &str, cycle: i16) -> usize {
    let mut object = stat(x, y, cycle, 0, 0);
    object.data = code.as_bytes().to_vec();
    add_stat(board, x, y, E_OBJECT, object);
    board.stats.len() - 1
}

fn engine_with(board: Board) -> Engine {
    Engine::from_board(board, world_info())
}

// ---------------------------------------------------------------------------
// Transporter (Roton TransporterTests.cs)
// ---------------------------------------------------------------------------

// Roton: Transporter_BlocksMovementFromPerpendicularSide.
// Reference: ElementTransporterMove only acts when the transporter's step
// matches the movement delta (SRC/ELEMENTS.PAS:620-640).
#[test]
fn transporter_blocks_from_a_perpendicular_side() {
    let mut board = board_with_player(10, 10);
    let mut transporter = stat(11, 10, 1, 0, 0);
    transporter.step_y = 1;
    add_stat(&mut board, 11, 10, E_TRANSPORTER, transporter);
    let mut engine = engine_with(board);

    let _ = engine.move_player(1, 0);
    assert_eq!(engine.player_position(), (10, 10));
    assert_eq!(engine.tile(11, 10).unwrap().element, E_TRANSPORTER);
}

// Roton: Transporter_BlocksMovementFromBackSide.
// Reference: the back side is the direction opposite the transporter's step.
#[test]
fn transporter_blocks_from_its_back_side() {
    let mut board = board_with_player(10, 10);
    let mut transporter = stat(11, 10, 1, 0, 0);
    transporter.step_x = -1;
    add_stat(&mut board, 11, 10, E_TRANSPORTER, transporter);
    let mut engine = engine_with(board);

    let _ = engine.move_player(1, 0);
    assert_eq!(engine.player_position(), (10, 10));
}

// Roton: Transporter_ShouldLeadToBackSide_WhenBackSideIsWalkable.
// Reference: ElementTransporterMove scans forward for the first walkable tile
// (SRC/ELEMENTS.PAS:620-640).
#[test]
fn transporter_moves_to_the_back_side_when_walkable() {
    let mut board = board_with_player(12, 10);
    let mut transporter = stat(11, 10, 1, 0, 0);
    transporter.step_x = -1;
    add_stat(&mut board, 11, 10, E_TRANSPORTER, transporter);
    let mut engine = engine_with(board);

    assert_eq!(engine.move_player(-1, 0), PlayerMove::Moved);
    assert_eq!(engine.player_position(), (10, 10));
    assert_eq!(engine.tile(12, 10).unwrap().element, E_EMPTY);
}

// Roton: Transporter_ShouldLeadToBackSide_WhenBackSideCanBePushed.
#[test]
fn transporter_moves_to_the_back_side_and_pushes_a_boulder() {
    let mut board = board_with_player(12, 10);
    let mut transporter = stat(11, 10, 1, 0, 0);
    transporter.step_x = -1;
    add_stat(&mut board, 11, 10, E_TRANSPORTER, transporter);
    add_stat(&mut board, 10, 10, E_BOULDER, stat(10, 10, 0, 0, 0));
    let mut engine = engine_with(board);

    assert_eq!(engine.move_player(-1, 0), PlayerMove::Moved);
    assert_eq!(engine.player_position(), (10, 10));
    assert_eq!(engine.tile(9, 10).unwrap().element, E_BOULDER);
}

// Roton: Transporter_ShouldLeadToOtherTransporter_WhenBackSideIsBlocked_AndOtherEndIsWalkable.
#[test]
fn transporter_falls_back_to_an_opposing_transporter() {
    let mut board = board_with_player(12, 10);
    let mut right = stat(11, 10, 1, 0, 0);
    right.step_x = -1;
    add_stat(&mut board, 11, 10, E_TRANSPORTER, right);
    set_tile(&mut board, 10, 10, E_SOLID, 0x0E);
    let mut left = stat(5, 10, 1, 0, 0);
    left.step_x = 1;
    add_stat(&mut board, 5, 10, E_TRANSPORTER, left);
    let mut engine = engine_with(board);

    assert_eq!(engine.move_player(-1, 0), PlayerMove::Moved);
    assert_eq!(engine.player_position(), (4, 10));
}

// Roton: Transporter_ShouldLeadToOtherTransporter_WhenBackSideIsBlocked_AndOtherEndCanBePushed.
#[test]
fn transporter_falls_back_to_an_opposing_transporter_and_pushes() {
    let mut board = board_with_player(12, 10);
    let mut right = stat(11, 10, 1, 0, 0);
    right.step_x = -1;
    add_stat(&mut board, 11, 10, E_TRANSPORTER, right);
    set_tile(&mut board, 10, 10, E_SOLID, 0x0E);
    let mut left = stat(5, 10, 1, 0, 0);
    left.step_x = 1;
    add_stat(&mut board, 5, 10, E_TRANSPORTER, left);
    add_stat(&mut board, 4, 10, E_BOULDER, stat(4, 10, 0, 0, 0));
    let mut engine = engine_with(board);

    assert_eq!(engine.move_player(-1, 0), PlayerMove::Moved);
    assert_eq!(engine.player_position(), (4, 10));
    assert_eq!(engine.tile(3, 10).unwrap().element, E_BOULDER);
}

// Roton: Transporter_ShouldBlock_WhenBackSideIsBlocked_AndNoOpposingTransporter.
#[test]
fn transporter_blocks_when_the_back_side_is_blocked() {
    let mut board = board_with_player(12, 10);
    let mut right = stat(11, 10, 1, 0, 0);
    right.step_x = -1;
    add_stat(&mut board, 11, 10, E_TRANSPORTER, right);
    set_tile(&mut board, 10, 10, E_SOLID, 0x0E);
    let mut engine = engine_with(board);

    let _ = engine.move_player(-1, 0);
    assert_eq!(engine.player_position(), (12, 10));
}

// Roton: Transporter_ShouldBlock_WhenBackSideIsBlocked_AndNoEligibleTransporter.
#[test]
fn transporter_blocks_when_both_ends_are_blocked() {
    let mut board = board_with_player(12, 10);
    let mut right = stat(11, 10, 1, 0, 0);
    right.step_x = -1;
    add_stat(&mut board, 11, 10, E_TRANSPORTER, right);
    set_tile(&mut board, 10, 10, E_SOLID, 0x0E);
    let mut left = stat(5, 10, 1, 0, 0);
    left.step_x = 1;
    add_stat(&mut board, 5, 10, E_TRANSPORTER, left);
    set_tile(&mut board, 4, 10, E_SOLID, 0x0E);
    let mut engine = engine_with(board);

    let _ = engine.move_player(-1, 0);
    assert_eq!(engine.player_position(), (12, 10));
}

// Roton: Transporter_ShouldAllowPushablesThrough_ToBackSide.
#[test]
fn transporter_moves_a_pushed_boulder_to_its_back_side() {
    let mut board = board_with_player(13, 10);
    let mut transporter = stat(11, 10, 1, 0, 0);
    transporter.step_x = -1;
    add_stat(&mut board, 11, 10, E_TRANSPORTER, transporter);
    add_stat(&mut board, 12, 10, E_BOULDER, stat(12, 10, 0, 0, 0));
    let mut engine = engine_with(board);

    assert_eq!(engine.move_player(-1, 0), PlayerMove::Moved);
    assert_eq!(engine.player_position(), (12, 10));
    assert_eq!(engine.tile(10, 10).unwrap().element, E_BOULDER);
}

// Roton: Transporter_ShouldAllowPushablesThrough_ToOtherSide.
#[test]
fn transporter_moves_a_pushed_boulder_to_an_opposing_transporter() {
    let mut board = board_with_player(13, 10);
    let mut right = stat(11, 10, 1, 0, 0);
    right.step_x = -1;
    add_stat(&mut board, 11, 10, E_TRANSPORTER, right);
    set_tile(&mut board, 10, 10, E_SOLID, 0x0E);
    add_stat(&mut board, 12, 10, E_BOULDER, stat(12, 10, 0, 0, 0));
    let mut left = stat(5, 10, 1, 0, 0);
    left.step_x = 1;
    add_stat(&mut board, 5, 10, E_TRANSPORTER, left);
    let mut engine = engine_with(board);

    assert_eq!(engine.move_player(-1, 0), PlayerMove::Moved);
    assert_eq!(engine.player_position(), (12, 10));
    assert_eq!(engine.tile(4, 10).unwrap().element, E_BOULDER);
}

// ---------------------------------------------------------------------------
// Board edge (Roton BoardEdgeTests.cs)
// ---------------------------------------------------------------------------

// Roton: BoardEdge_ShouldDoNothing_WhenNoNeighborExists.
#[test]
fn board_edge_without_a_neighbor_blocks_like_a_wall() {
    let mut board = board_with_player(10, 10);
    set_tile(&mut board, 11, 10, E_BOARD_EDGE, 0x00);
    let mut engine = engine_with(board);

    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_eq!(engine.player_position(), (10, 10));
    assert_eq!(engine.info().current_board, 0);
}

// Roton: BoardEdge_ShouldChangeBoards_WhenNeighborExists_AndTargetIsNotBlocked.
#[test]
fn board_edge_enters_the_neighbor_at_the_matching_coordinate() {
    let mut first = board_with_player(10, 10);
    set_tile(&mut first, 11, 10, E_BOARD_EDGE, 0x00);
    first.info.neighbor_boards[3] = 1;

    let mut second = empty_board("Second");
    second.stats[0].x = 30;
    second.stats[0].y = 12;
    set_tile(&mut second, 30, 12, E_PLAYER, 0x1F);
    set_tile(&mut second, 1, 10, E_EMPTY, 0x00);

    let world = World {
        info: world_info(),
        boards: vec![first, second],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).unwrap();

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().current_board, 1);
    assert_eq!(engine.player_position(), (1, 10));
}

// Roton: BoardEdge_ShouldNotChangeBoards_WhenNeighborExists_AndTargetIsBlocked.
#[test]
fn board_edge_does_not_enter_a_blocked_neighbor() {
    let mut first = board_with_player(10, 10);
    set_tile(&mut first, 11, 10, E_BOARD_EDGE, 0x00);
    first.info.neighbor_boards[3] = 1;

    let mut second = empty_board("Second");
    second.stats[0].x = 30;
    second.stats[0].y = 12;
    set_tile(&mut second, 30, 12, E_PLAYER, 0x1F);
    set_tile(&mut second, 1, 10, E_SOLID, 0x0E);

    let world = World {
        info: world_info(),
        boards: vec![first, second],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).unwrap();

    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_eq!(engine.info().current_board, 0);
    assert_eq!(engine.player_position(), (10, 10));
}

// Roton: BoardEdge_ShouldCausePlayerInteraction_WhenBlocked.
// Reference: ElementBoardEdgeTouch runs the entry tile's TouchProc before the
// walkability check (SRC/ELEMENTS.PAS:1239-1256).
#[test]
fn board_edge_runs_the_blocked_entry_tiles_touch() {
    let mut first = board_with_player(10, 10);
    set_tile(&mut first, 11, 10, E_BOARD_EDGE, 0x00);
    first.info.neighbor_boards[3] = 1;

    let mut second = empty_board("Second");
    second.stats[0].x = 30;
    second.stats[0].y = 12;
    set_tile(&mut second, 30, 12, E_PLAYER, 0x1F);
    set_tile(&mut second, 1, 10, E_INVISIBLE, 0x0F);

    let world = World {
        info: world_info(),
        boards: vec![first, second],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).unwrap();

    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_eq!(engine.info().current_board, 0);
    let snapshot = engine.snapshot();
    assert_eq!(snapshot.boards[1].tiles[9][0].element, E_NORMAL);
}

// ---------------------------------------------------------------------------
// Pusher / pushable (Roton PusherTests.cs, PushableTests.cs)
// ---------------------------------------------------------------------------

// Roton: Pusher_ShouldPushPushableElement.
#[test]
fn pusher_pushes_a_boulder() {
    let mut board = board_with_player(10, 10);
    let mut pusher = stat(5, 5, 1, 0, 0);
    pusher.step_x = 1;
    add_stat(&mut board, 5, 5, E_PUSHER, pusher);
    add_stat(&mut board, 6, 5, E_BOULDER, stat(6, 5, 0, 0, 0));
    let mut engine = engine_with(board);

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_PUSHER);
    assert_eq!(engine.tile(7, 5).unwrap().element, E_BOULDER);
}

// Roton: Pusher_ShouldCrushGem_WhenBlockedAndNotAdjacentToPusher.
// Reference: ElementPushablePush damages a destructible target that cannot
// move (SRC/ELEMENTS.PAS:1843-1860).
#[test]
fn pusher_crushes_a_gem_behind_a_boulder() {
    let mut board = board_with_player(10, 10);
    let mut pusher = stat(4, 5, 1, 0, 0);
    pusher.step_x = 1;
    add_stat(&mut board, 4, 5, E_PUSHER, pusher);
    add_stat(&mut board, 5, 5, E_BOULDER, stat(5, 5, 0, 0, 0));
    add_stat(&mut board, 6, 5, E_GEM, stat(6, 5, 0, 0, 0));
    set_tile(&mut board, 7, 5, E_SOLID, 0x0E);
    let mut engine = engine_with(board);

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(4, 5).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_PUSHER);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_BOULDER);
}

// Roton: Pusher_ShouldNotCrushGem_WhenBlockedAndGemIsAdjacentToPusher.
#[test]
fn pusher_does_not_crush_a_gem_at_the_front_of_its_chain() {
    let mut board = board_with_player(10, 10);
    let mut pusher = stat(4, 5, 1, 0, 0);
    pusher.step_x = 1;
    add_stat(&mut board, 4, 5, E_PUSHER, pusher);
    add_stat(&mut board, 5, 5, E_GEM, stat(5, 5, 0, 0, 0));
    add_stat(&mut board, 6, 5, E_BOULDER, stat(6, 5, 0, 0, 0));
    set_tile(&mut board, 7, 5, E_SOLID, 0x0E);
    let mut engine = engine_with(board);

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(4, 5).unwrap().element, E_PUSHER);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_GEM);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_BOULDER);
}

// ---------------------------------------------------------------------------
// Slime (Roton SlimeTests.cs)
// ---------------------------------------------------------------------------

// Roton: Slime_ShouldBecomeBreakableWall_WhenSurroundedByWalls.
// Reference: ElementSlimeTick replaces a fully blocked slime with E_BREAKABLE
// (SRC/ELEMENTS.PAS:726-760).
#[test]
fn slime_becomes_a_breakable_wall_when_surrounded() {
    let mut board = board_with_player(1, 1);
    let mut slime = stat(5, 5, 3, 1, 1);
    slime.p1 = 1;
    add_stat(&mut board, 5, 5, E_SLIME, slime);
    for (x, y) in [(4, 5), (6, 5), (5, 4), (5, 6)] {
        set_tile(&mut board, x, y, E_SOLID, 0x0E);
    }
    let mut engine = engine_with(board);

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(5, 5).unwrap().element, E_BREAKABLE);
    assert_eq!(engine.tile(5, 5).unwrap().color, 0x0F);
}

// Roton: Slime_ShouldBecomeBreakableWall_WhenTouched.
#[test]
fn slime_becomes_a_breakable_wall_when_touched() {
    let mut board = board_with_player(6, 5);
    add_stat(&mut board, 5, 5, E_SLIME, stat(5, 5, 3, 1, 1));
    let mut engine = engine_with(board);

    let _ = engine.move_player(-1, 0);
    assert_eq!(engine.player_position(), (6, 5));
    assert_eq!(engine.tile(5, 5).unwrap().element, E_BREAKABLE);
}

// Reference: `ElementSlimeTouch` calls `DamageStat(GetStatIdAt(x, y))`
// (`SRC/ELEMENTS.PAS:768-778`). A statless slime makes `GetStatIdAt` return -1,
// so the DOS engine reads `Board.Stats[-1]` with range checking off and can
// crash. The port guards the missing stat and still turns the tile breakable;
// this is the documented safe fallback for statless dummy stats.
#[test]
fn statless_slime_touch_is_a_safe_no_crash() {
    let mut board = board_with_player(6, 5);
    set_tile(&mut board, 5, 5, E_SLIME, 0x0F);
    let mut engine = engine_with(board);

    let _ = engine.move_player(-1, 0);
    assert_eq!(engine.player_position(), (6, 5));
    assert_eq!(engine.tile(5, 5).unwrap().element, E_BREAKABLE);
    assert_eq!(engine.tile(5, 5).unwrap().color, 0x0F);
    assert_eq!(engine.info().health, 100);
}

// ---------------------------------------------------------------------------
// Centipede (Roton CentipedeTests.cs)
// ---------------------------------------------------------------------------

// Roton: CentipedeHead_ShouldReverse_WhenBlockedInAllDirections.
// Reference: ElementCentipedeHeadTick reverses to the tile behind it when the
// forward, turned, and reversed directions are blocked (SRC/ELEMENTS.PAS:198-250).
#[test]
fn centipede_head_reverses_when_blocked_in_all_directions() {
    let mut board = board_with_player(1, 1);
    let mut head = stat(5, 5, 1, 0, 0);
    head.step_x = 1;
    add_stat(&mut board, 5, 5, E_CENTIPEDE_HEAD, head);
    set_tile(&mut board, 6, 5, E_SOLID, 0x0E);
    set_tile(&mut board, 5, 4, E_SOLID, 0x0E);
    set_tile(&mut board, 5, 6, E_SOLID, 0x0E);
    let mut engine = engine_with(board);

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(4, 5).unwrap().element, E_CENTIPEDE_HEAD);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
}

// ---------------------------------------------------------------------------
// OOP (Roton SameLineTests.cs, FlagTests.cs, DirectionTests.cs)
// ---------------------------------------------------------------------------

// Roton: ShortMovement_ShouldRunCommandsOnSameLine.
#[test]
fn short_movement_runs_commands_on_the_same_line() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "/i#set f2", 1);
    let mut engine = engine_with(board);

    engine.tick_stat(1).unwrap();
    engine.tick_stat(1).unwrap();
    assert!(engine.flag_set("F2"));
}

// Roton: ShortMovement_ShouldRunCommandsOnSameLine_WhenPrecededByIf.
#[test]
fn short_movement_after_if_runs_commands_on_the_same_line() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "#set f1\r#if f1 /i#set f2", 1);
    let mut engine = engine_with(board);

    engine.tick_stat(1).unwrap();
    engine.tick_stat(1).unwrap();
    assert!(engine.flag_set("F2"));
}

// Roton: Flags_ShouldReplaceHighestFlag_WhenFlagsAreFull.
#[test]
fn a_full_flag_list_replaces_the_highest_slot() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "#set f99", 1);
    let mut engine = engine_with(board);
    for index in 0..10 {
        engine.set_flag(&format!("F{index}"));
    }

    engine.tick_stat(1).unwrap();
    let flags: Vec<&[u8]> = engine
        .info()
        .flags
        .iter()
        .map(|flag| flag.as_bytes())
        .collect();
    assert_eq!(flags[0], b"F0");
    assert_eq!(flags[8], b"F8");
    assert_eq!(flags[9], b"F99");
}

// Roton: GoIdle_ShouldFail.
#[test]
fn go_idle_stops_execution_without_moving() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "#go idle\r#set f1", 1);
    let mut engine = engine_with(board);

    engine.tick_stat(1).unwrap();
    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(5, 5).unwrap().element, E_OBJECT);
    assert!(!engine.flag_set("F1"));
}

// Roton: ShortMove_ShouldShowError_WhenDirectionIsInvalid.
#[test]
fn invalid_short_movement_reports_bad_direction() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "/q", 1);
    let mut engine = engine_with(board);

    engine.tick_stat(1).unwrap();
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "ERR: Bad direction")
    );
}

// ---------------------------------------------------------------------------
// Player shooting (Roton PlayerTests.cs)
// ---------------------------------------------------------------------------

// Roton: Player_ShouldBeAbleToShootEnemiesPointBlank.
#[test]
fn point_blank_player_shots_destroy_an_enemy() {
    let mut board = board_with_player(10, 10);
    add_stat(&mut board, 11, 10, E_BEAR, stat(11, 10, 1, 8, 0));
    let mut engine = engine_with(board);

    assert!(engine.shoot_player(1, 0));
    assert_eq!(engine.tile(11, 10).unwrap().element, E_EMPTY);
}

// Roton: Player_ShouldBeAbleToShootBreakablesPointBlank.
#[test]
fn point_blank_player_shots_destroy_a_breakable_wall() {
    let mut board = board_with_player(10, 10);
    set_tile(&mut board, 11, 10, E_BREAKABLE, 0x07);
    let mut engine = engine_with(board);

    assert!(engine.shoot_player(1, 0));
    assert_eq!(engine.tile(11, 10).unwrap().element, E_EMPTY);
}

// ---------------------------------------------------------------------------
// End-to-end OOP (Roton EndToEndTests.cs)
// ---------------------------------------------------------------------------

// Roton: TestCase_TownOfZztHouseOfBlues.
// Reference: OopExecute touch labels, #SET/#CLEAR, #CHAR, and
// #SEND OTHERS:RESTART (SRC/OOP.PAS:530-823).
#[test]
fn house_of_blues_touch_restarts_the_other_objects() {
    let codes = [
        "@blue\r#clear f2\r#char 14\r#end\r:touch\r#play qgi+c\r#if not f1 all:restart\r#char 13\r#clear f1\r#set f2",
        "@blue\r#clear f4\r#char 14\r#end\r:touch\r#play qci-a#\r#if not f3 all:restart\r#char 13\r#clear f3\r#set f4",
        "@blue\r#char 14\r#end\r:touch\r#play h.c\r#if not f4 all:restart\r#char 13\r#clear f4\r#zap blue:touch\r#send jazzman:do",
        "@blue\r#clear f1\r#char 14\r#end\r:touch\r#play icd#cd#\r#set f1\r#char 13\r#others:restart\r#end",
        "@blue\r#clear f3\r#char 14\r#end\r:touch\r#play if#fd#\r#if not f2 all:restart\r#char 13\r#clear f2\r#set f3",
    ];
    let mut board = board_with_player(4, 2);
    for (index, code) in codes.iter().enumerate() {
        add_object(&mut board, (index + 1) as u8, 1, code, 1);
    }
    let mut engine = engine_with(board);

    let _ = engine.move_player(0, -1);
    engine.tick().unwrap();

    let p1s: Vec<u8> = engine.board().stats.iter().map(|stat| stat.p1).collect();
    assert_eq!(p1s[1], 14);
    assert_eq!(p1s[2], 14);
    assert_eq!(p1s[3], 14);
    assert_eq!(p1s[4], 13);
    assert_eq!(p1s[5], 14);
}
