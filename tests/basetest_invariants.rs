//! Invariants derived from the ZZT Behavior and Side Effect Conformance Test
//! v13.12.23 (`basetest.zzt`, slab, 2013; Museum of ZZT).
//!
//! The conformance world is a manual/visual test: its boards describe expected
//! results in text rather than asserting them. These tests re-create the
//! deterministic, engine-level expectations as synthetic scenarios and cite the
//! source board text plus the Reconstruction of ZZT symbol.
//!
//! The world itself is licensed material and stays in untracked `test-worlds/`;
//! this file only encodes the behavioral claims. See
//! `docs/spec/reference-resources.md`.

use zzt_port::engine::{
    E_BEAR, E_BOULDER, E_DOOR, E_GEM, E_KEY, E_PASSAGE, E_PLAYER, E_PUSHER, Engine, PlayerMove,
};
use zzt_port::world::{
    BOARD_HEIGHT, BOARD_WIDTH, Board, BoardInfo, PascalString, Tile, World, WorldInfo,
};

mod common;
use common::{add_stat, set_tile, stat};

fn world_info() -> WorldInfo {
    common::world_info_with("BASETEST invariants", 0)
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
    let mut board = empty_board("BASETEST invariants");
    board.stats[0].x = x;
    board.stats[0].y = y;
    set_tile(&mut board, x, y, E_PLAYER, 0x1F);
    board
}

// BASETEST board 6b: "when several possible exits exist, then the bottom-right
// is used". Reference: BoardPassageTeleport scans x then y and keeps the last
// matching passage (SRC/GAME.PAS:1332-1337).
#[test]
fn passage_destination_is_the_last_matching_passage_in_column_major_order() {
    let mut first = board_with_player(5, 5);
    let mut passage = stat(6, 5, 0, 0, 0);
    passage.p3 = 1;
    add_stat(&mut first, 6, 5, E_PASSAGE, passage);

    let mut second = empty_board("Passages");
    second.stats[0].x = 1;
    second.stats[0].y = 1;
    set_tile(&mut second, 1, 1, E_PLAYER, 0x1F);
    for (x, y) in [(10, 10), (20, 5), (20, 20)] {
        set_tile(&mut second, x, y, E_PASSAGE, 0x0F);
    }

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
    assert_eq!(engine.player_position(), (20, 20));
}

// BASETEST board 7 (Bears): "Bears look in X and Y directions with a width
// based on their sensitivity value." Reference: ElementBearTick uses
// `8 - P1` as the perpendicular width (SRC/ELEMENTS.PAS:165-190).
#[test]
fn bear_sensitivity_controls_its_perpendicular_width() {
    // Sensitivity 7 sees a bear one row away and steps horizontally.
    let mut board = board_with_player(8, 6);
    add_stat(&mut board, 5, 5, E_BEAR, stat(5, 5, 1, 7, 0));
    let mut engine = Engine::from_board(board, world_info());
    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(6, 5).unwrap().element, E_BEAR);

    // Sensitivity 7 does not see a bear two rows away.
    let mut board = board_with_player(8, 7);
    add_stat(&mut board, 5, 5, E_BEAR, stat(5, 5, 1, 7, 0));
    let mut engine = Engine::from_board(board, world_info());
    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(5, 5).unwrap().element, E_BEAR);

    // Sensitivity 8 only reacts when exactly aligned.
    let mut board = board_with_player(8, 6);
    add_stat(&mut board, 5, 5, E_BEAR, stat(5, 5, 1, 8, 0));
    let mut engine = Engine::from_board(board, world_info());
    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(5, 5).unwrap().element, E_BEAR);
}

// BASETEST board 2: "Black keys add 256 gems (Bug in original ZZT)." A key
// color of 0 indexes `Keys[0]`, which aliases the high byte of `Gems`
// (`SRC/GAMEVARS.PAS:108-111`). Only `ColorNames[0]` is undefined, so the port
// keeps a safe text fallback for the message while applying the defined gem
// alias (A4/DIV-114).
#[test]
fn black_key_uses_the_safe_text_fallback() {
    let mut board = board_with_player(5, 5);
    set_tile(&mut board, 6, 5, E_KEY, 0x00);
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().gems, 256);
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "You now have the Unknown key."),
        "the undefined ColorNames[0] falls back to a safe name"
    );
}

// Round 0 audit A4 / BASETEST board 2. Reference: `Keys` is `array[1..7]`
// immediately after `Gems: integer` (`SRC/GAMEVARS.PAS:108-111`), so `Keys[0]`
// aliases the high byte of `Gems`. A black key (`Color mod 8 = 0`) sets that byte
// (`SRC/ELEMENTS.PAS:1046-1052`), adding 256 to a zero gem count. Only
// `ColorNames[0]` is out of bounds, so the gem mechanic itself is defined.
// The existing fallback test above pins DIV-114; this test pins the DOS behavior
// that DIV-114 currently omits.
#[test]
fn black_key_adds_256_gems_and_is_consumed() {
    let mut board = board_with_player(5, 5);
    set_tile(&mut board, 6, 5, E_KEY, 0x00);
    let mut engine = Engine::from_board(board, world_info());

    let outcome = engine.move_player(1, 0);

    assert_eq!(engine.info().gems, 256);
    assert_eq!(outcome, PlayerMove::Moved);
    assert_eq!(engine.player_position(), (6, 5));
    assert_eq!(engine.tile(6, 5).unwrap().element, E_PLAYER);
}

// Round 0 audit A4 / BASETEST board 2. A black door (`(Color div 16) mod 8 = 0`)
// checks and clears `Keys[0]` (`SRC/ELEMENTS.PAS:1101-1107`), consuming the
// 256-gem high byte. With `Gems = 256` the door opens and leaves zero gems.
#[test]
fn black_door_opens_and_consumes_the_256_gems() {
    let mut board = board_with_player(5, 5);
    set_tile(&mut board, 6, 5, E_DOOR, 0x00);
    let mut info = world_info();
    info.gems = 256;
    let mut engine = Engine::from_board(board, info);

    let outcome = engine.move_player(1, 0);

    assert_eq!(engine.info().gems, 0);
    assert_eq!(outcome, PlayerMove::Moved);
    assert_eq!(engine.player_position(), (6, 5));
    assert_eq!(engine.tile(6, 5).unwrap().element, E_PLAYER);
}

// BASETEST board 2: "Can't have two of same key at once." Reference:
// ElementKeyTouch reports the already-held key and leaves the tile in place
// (SRC/ELEMENTS.PAS:1044-1056).
#[test]
fn a_second_key_of_the_same_color_is_not_consumed() {
    let mut board = board_with_player(5, 5);
    set_tile(&mut board, 6, 5, E_KEY, 0x09);
    let mut info = world_info();
    info.keys[0] = true;
    let mut engine = Engine::from_board(board, info);

    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_eq!(engine.player_position(), (5, 5));
    assert_eq!(engine.tile(6, 5).unwrap().element, E_KEY);
    assert!(engine.info().keys[0]);
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "You already have a Blue key!")
    );
}

// BASETEST board 4: "This column should be entirely purple." A pusher keeps its
// tile color as it moves; MoveStat copies the tile (SRC/GAME.PAS:1020-1040).
#[test]
fn a_pusher_preserves_its_color_when_it_moves() {
    let mut board = board_with_player(10, 10);
    let mut pusher = stat(5, 5, 1, 0, 0);
    pusher.step_x = 1;
    add_stat(&mut board, 5, 5, E_PUSHER, pusher);
    set_tile(&mut board, 5, 5, E_PUSHER, 0x05);
    set_tile(&mut board, 6, 5, E_GEM, 0x0A);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(6, 5).unwrap().element, E_PUSHER);
    assert_eq!(engine.tile(6, 5).unwrap().color, 0x05);
    assert_eq!(engine.tile(7, 5).unwrap().element, E_GEM);
}

// Keep the boulder import meaningful: BASETEST board 4's pusher column includes
// a boulder chain. This is the same scenario as the Roton pusher test but pins
// the BASETEST color expectation.
#[test]
fn a_pusher_chain_keeps_the_pusher_color() {
    let mut board = board_with_player(10, 10);
    let mut pusher = stat(4, 5, 1, 0, 0);
    pusher.step_x = 1;
    add_stat(&mut board, 4, 5, E_PUSHER, pusher);
    set_tile(&mut board, 4, 5, E_PUSHER, 0x05);
    set_tile(&mut board, 5, 5, E_BOULDER, 0x0E);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(5, 5).unwrap().element, E_PUSHER);
    assert_eq!(engine.tile(5, 5).unwrap().color, 0x05);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_BOULDER);
}
