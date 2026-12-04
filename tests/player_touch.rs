use zzt_port::engine::{E_EMPTY, E_PLAYER, Engine, PlayerMove};
use zzt_port::world::{
    BOARD_HEIGHT, BOARD_WIDTH, Board, BoardInfo, PascalString, Stat, Tile, World, WorldInfo,
};

const E_AMMO: u8 = 5;
const E_TORCH: u8 = 6;
const E_GEM: u8 = 7;
const E_KEY: u8 = 8;
const E_DOOR: u8 = 9;
const E_SCROLL: u8 = 10;
const E_PASSAGE: u8 = 11;
const E_WATER: u8 = 19;
const E_FOREST: u8 = 20;
const E_SOLID: u8 = 21;
const E_NORMAL: u8 = 22;
const E_FAKE: u8 = 27;
const E_INVISIBLE: u8 = 28;
const E_BEAR: u8 = 34;
const E_OBJECT: u8 = 36;

mod common;
use common::set_tile;

fn world_info() -> WorldInfo {
    common::world_info_with("Touch Test", 0)
}

fn stat(x: u8, y: u8) -> Stat {
    Stat {
        x,
        y,
        step_x: 0,
        step_y: 0,
        cycle: 1,
        p1: 2,
        p2: 0,
        p3: 0,
        follower: 0,
        leader: 0,
        under: Tile::default(),
        data_pointer: [0; 4],
        data_pos: 0,
        data: Vec::new(),
        shared_from: None,
        unk1: [0; 4],
        unk2: [0; 4],
    }
}

fn empty_board(name: &str) -> Board {
    Board {
        name: PascalString::new(name),
        tiles: [[Tile::default(); BOARD_WIDTH]; BOARD_HEIGHT],
        info: BoardInfo {
            max_shots: 0,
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
        stats: vec![stat(1, 1)],
        trailing: Vec::new(),
    }
}

fn single_board() -> Board {
    let mut board = empty_board("Touch Test");
    set_tile(&mut board, 1, 1, E_PLAYER, 0x1F);
    board
}

#[test]
fn player_collects_items_and_updates_counters() {
    let mut board = single_board();
    set_tile(&mut board, 2, 1, E_AMMO, 0x03);
    set_tile(&mut board, 3, 1, E_GEM, 0x04);
    set_tile(&mut board, 4, 1, E_TORCH, 0x06);
    set_tile(&mut board, 5, 1, E_KEY, 0x02);
    let mut engine = Engine::from_board(board, world_info());

    for _ in 0..4 {
        assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    }

    assert_eq!(engine.info().ammo, 5);
    assert_eq!(engine.info().gems, 1);
    assert_eq!(engine.info().health, 101);
    assert_eq!(engine.info().score, 10);
    assert_eq!(engine.info().torches, 1);
    assert!(engine.info().keys[1]);
    assert_eq!(engine.player_position(), (5, 1));

    for x in 2..=4 {
        assert_eq!(engine.tile(x, 1).unwrap().element, E_EMPTY);
    }
    assert_eq!(engine.tile(5, 1).unwrap().element, E_PLAYER);
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "Ammunition - 5 shots per container.")
    );
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "Gems give you Health!")
    );
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "Torch - used for lighting in the underground.")
    );
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "You now have the Green key.")
    );
}

#[test]
fn item_messages_are_shown_only_once() {
    let mut board = single_board();
    set_tile(&mut board, 2, 1, E_AMMO, 0x03);
    set_tile(&mut board, 3, 1, E_AMMO, 0x03);
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);

    assert_eq!(engine.info().ammo, 10);
    assert_eq!(
        engine
            .messages()
            .iter()
            .filter(|message| *message == "Ammunition - 5 shots per container.")
            .count(),
        1
    );
}

#[test]
fn door_opens_with_matching_key_and_consumes_it() {
    let mut board = single_board();
    set_tile(&mut board, 2, 1, E_DOOR, 0x20);
    let mut info = world_info();
    info.keys[1] = true;
    let mut engine = Engine::from_board(board, info);

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.tile(2, 1).unwrap().element, E_PLAYER);
    assert!(!engine.info().keys[1]);
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "The Green door is now open.")
    );
}

#[test]
fn locked_door_blocks_the_player() {
    let mut board = single_board();
    set_tile(&mut board, 2, 1, E_DOOR, 0x20);
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_eq!(engine.player_position(), (1, 1));
    assert_eq!(engine.tile(2, 1).unwrap().element, E_DOOR);
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "The Green door is locked!")
    );
}

// Reference: `ElementKeyTouch` indexes `ColorNames` by `Color mod 8`
// (`SRC/ELEMENTS.PAS:1046`) and prints the matching name (`:1052-1055`);
// `ColorNames` is `('Blue', 'Green', 'Cyan', 'Red', 'Purple', 'Yellow',
// 'White')` (`SRC/GAME.PAS:92-93`). Existing tests cover only keys 1 and 2.
#[test]
fn key_color_names_match_the_reference_for_every_key() {
    for (color, name) in [
        (3u8, "Cyan"),
        (4, "Red"),
        (5, "Purple"),
        (6, "Yellow"),
        (7, "White"),
    ] {
        let mut board = single_board();
        set_tile(&mut board, 2, 1, E_KEY, color);
        let mut engine = Engine::from_board(board, world_info());

        assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
        assert!(
            engine
                .messages()
                .iter()
                .any(|message| message == &format!("You now have the {name} key.")),
            "key color {color} should report {name}"
        );
    }
}

// Reference: `ElementDoorTouch` indexes `ColorNames` by
// `(Color div 16) mod 8` (`SRC/ELEMENTS.PAS:1101`) and prints the matching name
// for a locked door (`:1113`); `ColorNames` is defined at `SRC/GAME.PAS:92-93`.
// Existing tests cover only door key 2 (Green).
#[test]
fn door_color_names_match_the_reference_for_every_key() {
    for (color, name) in [
        (3u8, "Cyan"),
        (4, "Red"),
        (5, "Purple"),
        (6, "Yellow"),
        (7, "White"),
    ] {
        let mut board = single_board();
        set_tile(&mut board, 2, 1, E_DOOR, color * 16);
        let mut engine = Engine::from_board(board, world_info());

        assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
        assert!(
            engine
                .messages()
                .iter()
                .any(|message| message == &format!("The {name} door is locked!")),
            "door color {:#04x} should report {name}",
            color * 16
        );
    }
}

#[test]
fn passage_teleports_to_matching_passage_and_preserves_it() {
    let mut first = empty_board("First");
    set_tile(&mut first, 1, 1, E_PLAYER, 0x1F);
    set_tile(&mut first, 2, 1, E_PASSAGE, 0x0B);
    first.stats.push(stat(2, 1));
    first.stats[1].p3 = 1;

    let mut second = empty_board("Second");
    second.stats[0].x = 30;
    second.stats[0].y = 12;
    set_tile(&mut second, 30, 12, E_PLAYER, 0x1F);
    set_tile(&mut second, 10, 10, E_PASSAGE, 0x0B);
    second.stats.push(stat(10, 10));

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
    assert_eq!(engine.player_position(), (10, 10));
    // `BoardPassageTeleport` leaves the destination passage tile in place and
    // clears the loaded stat-0 tile instead (`SRC/GAME.PAS:1341-1346`).
    assert_eq!(engine.tile(10, 10).unwrap().element, E_PASSAGE);
    assert_eq!(engine.tile(30, 12).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(30, 12).unwrap().color, 0);

    // The paused unpause branch writes `E_PLAYER` into the new tile
    // (`SRC/GAME.PAS:1548-1556`) and leaves the old passage tile alone.
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.player_position(), (11, 10));
    assert_eq!(engine.tile(11, 10).unwrap().element, E_PLAYER);
    assert_eq!(engine.tile(10, 10).unwrap().element, E_PASSAGE);
}

#[test]
fn board_edge_loads_neighbor_board() {
    let mut first = empty_board("First");
    first.stats[0].x = 60;
    first.stats[0].y = 5;
    set_tile(&mut first, 60, 5, E_PLAYER, 0x1F);
    first.info.neighbor_boards[3] = 1;

    let mut second = empty_board("Second");
    second.stats[0].x = 30;
    second.stats[0].y = 12;
    set_tile(&mut second, 30, 12, E_PLAYER, 0x1F);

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
    assert_eq!(engine.player_position(), (1, 5));
    assert_eq!(engine.tile(1, 5).unwrap().element, E_PLAYER);
    assert_eq!(engine.board().name.as_bytes(), b"Second");
    assert_eq!(engine.info().board_time_sec, 0);
}

#[test]
fn blocked_board_edge_entry_reverts_to_the_previous_board() {
    let mut first = empty_board("First");
    first.stats[0].x = 60;
    first.stats[0].y = 5;
    set_tile(&mut first, 60, 5, E_PLAYER, 0x1F);
    first.info.neighbor_boards[3] = 1;

    let mut second = empty_board("Second");
    second.stats[0].x = 30;
    second.stats[0].y = 12;
    set_tile(&mut second, 30, 12, E_PLAYER, 0x1F);
    set_tile(&mut second, 1, 5, E_SOLID, 0x07);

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
    assert_eq!(engine.player_position(), (60, 5));
    assert_eq!(engine.board().name.as_bytes(), b"First");
}

#[test]
fn water_blocks_and_fake_wall_is_walkable_with_messages() {
    let mut board = single_board();
    set_tile(&mut board, 2, 1, E_FAKE, 0x70);
    set_tile(&mut board, 2, 2, E_WATER, 0x09);
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.player_position(), (2, 1));
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "A fake wall - secret passage!")
    );

    assert_eq!(engine.move_player(0, 1), PlayerMove::Blocked);
    assert_eq!(engine.player_position(), (2, 1));
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "Your way is blocked by water.")
    );
}

#[test]
fn forest_is_cleared_and_shows_the_hint_once() {
    let mut board = single_board();
    set_tile(&mut board, 2, 1, E_FOREST, 0x20);
    set_tile(&mut board, 2, 2, E_FOREST, 0x20);
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.player_position(), (2, 1));
    assert_eq!(
        engine
            .messages()
            .iter()
            .filter(|message| message.as_str() == "A path is cleared through the forest.")
            .count(),
        1
    );

    assert_eq!(engine.move_player(0, 1), PlayerMove::Moved);
    assert_eq!(engine.player_position(), (2, 2));
    assert_eq!(engine.tile(2, 1).unwrap().element, E_EMPTY);
    assert_eq!(
        engine
            .messages()
            .iter()
            .filter(|message| message.as_str() == "A path is cleared through the forest.")
            .count(),
        1
    );
}

#[test]
fn invisible_wall_becomes_solid_on_touch() {
    let mut board = single_board();
    set_tile(&mut board, 2, 1, E_INVISIBLE, 0x00);
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_eq!(engine.tile(2, 1).unwrap().element, E_NORMAL);
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "You are blocked by an invisible wall.")
    );
}

// Reference: `ElementScrollTouch` executes the scroll and removes it
// (`SRC/ELEMENTS.PAS:1022-1040`). The scroll's text window calls `InputUpdate`
// in its loop (`SRC/TXTWIND.PAS:287-290`), which clears the movement delta, so
// `ElementPlayerTick` does not step onto the scroll (`SRC/ELEMENTS.PAS:1387-1404`).
#[test]
fn touching_scroll_shows_text_and_removes_the_scroll() {
    let mut board = single_board();
    set_tile(&mut board, 2, 1, E_SCROLL, 0x0E);
    board.stats.push(stat(2, 1));
    board.stats[1].data = b"First scroll line\rSecond scroll line\r".to_vec();
    board.stats[1].data_pos = 0;
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_eq!(engine.player_position(), (1, 1));
    // `ElementScrollTouch` keeps the scroll alive through `OopExecute` and its
    // blocking `TextWindowSelect`; the removal runs after it returns
    // (`SRC/ELEMENTS.PAS:1035-1039`, B1).
    assert_eq!(engine.tile(2, 1).unwrap().element, E_SCROLL);
    let window = engine.text_window().expect("text window");
    assert_eq!(window.title, "Scroll");
    assert_eq!(window.source_stat, 1);
    assert_eq!(
        window.lines,
        vec![
            "First scroll line".to_string(),
            "Second scroll line".to_string()
        ]
    );
    engine.close_text_window();
    assert_eq!(engine.tile(2, 1).unwrap().element, E_EMPTY);
}

#[test]
fn single_line_scroll_uses_a_message() {
    let mut board = single_board();
    set_tile(&mut board, 2, 1, E_SCROLL, 0x0E);
    board.stats.push(stat(2, 1));
    board.stats[1].data = b"Just one line\r".to_vec();
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert!(engine.text_window().is_none());
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "Just one line")
    );
}

// Reference: `ElementScrollTouch` sets `DataPos := 0` before `OopExecute`
// (`SRC/ELEMENTS.PAS:1035-1036`), so a stale stored position must not skip the
// scroll's first line.
#[test]
fn scroll_starts_at_its_first_line_regardless_of_stored_data_pos() {
    let mut board = single_board();
    set_tile(&mut board, 2, 1, E_SCROLL, 0x0E);
    board.stats.push(stat(2, 1));
    board.stats[1].data = b"@AB\rHi\r#END\r".to_vec();
    // Offset 5 points into the text line ("i"), not at the start.
    board.stats[1].data_pos = 5;
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert!(engine.messages().iter().any(|message| message == "Hi"));
    assert!(!engine.messages().iter().any(|message| message == "i"));
}

#[test]
fn touching_object_sends_touch_and_runs_its_program() {
    let mut board = single_board();
    set_tile(&mut board, 2, 1, E_OBJECT, 0x0F);
    board.stats.push(stat(2, 1));
    board.stats[1].data = b"@Toucher\r:TOUCH\r#SET TOUCHED\rTouched!\r#END\r".to_vec();
    board.stats[1].p1 = 2;
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_eq!(engine.player_position(), (1, 1));
    assert!(!engine.flag_set("TOUCHED"));

    engine.tick_stat(1).unwrap();
    assert!(engine.flag_set("TOUCHED"));
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "Touched!")
    );
}

#[test]
fn damaging_monster_contact_reduces_health_and_removes_it() {
    let mut board = single_board();
    set_tile(&mut board, 2, 1, E_BEAR, 0x06);
    board.stats.push(stat(2, 1));
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().health, 90);
    assert_eq!(engine.player_position(), (2, 1));
    assert_eq!(engine.tile(2, 1).unwrap().element, E_PLAYER);
    assert!(engine.messages().iter().any(|message| message == "Ouch!"));
    assert_eq!(engine.state().board.stats.len(), 2);
    assert!(!engine.board().stats.iter().any(|stat| stat.cycle == 3));
}

// Reference: `DamageStat(0)` subtracts 10 and calls `GameUpdateSidebar`
// (`SRC/GAME.PAS:1169-1172`), which clamps a negative health to zero
// (`SRC/GAME.PAS:1105-1106`). Overkill damage therefore leaves health at 0.
#[test]
fn monster_damage_clamps_health_at_zero() {
    let mut board = single_board();
    set_tile(&mut board, 2, 1, E_BEAR, 0x06);
    board.stats.push(stat(2, 1));
    let mut info = world_info();
    info.health = 5;
    let mut engine = Engine::from_board(board, info);

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().health, 0);
    assert_eq!(engine.player_position(), (2, 1));
}

#[test]
fn energized_player_scores_and_destroys_monsters_without_damage() {
    let mut board = single_board();
    set_tile(&mut board, 2, 1, E_BEAR, 0x06);
    board.stats.push(stat(2, 1));
    let mut info = world_info();
    info.energizer_ticks = 10;
    let mut engine = Engine::from_board(board, info);

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().health, 100);
    assert_eq!(engine.info().score, 1);
    assert_eq!(engine.player_position(), (2, 1));
    assert_eq!(engine.tile(2, 1).unwrap().element, E_PLAYER);
    assert!(engine.object(1).is_none());
}
