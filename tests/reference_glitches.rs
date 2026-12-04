//! Reference glitch investigations reproduced by the port.
//!
//! These tests pin the reference's immediate stat-array shift behavior so the
//! stat lifecycle cannot silently regress. See `docs/spec/reference-resources.md`
//! and the Museum of ZZT article "Glitch Investigation: The Lion, The Switch,
//! And The Wardrobe" (<https://museumofzzt.com/article/view/664/>).

use zzt_port::engine::{E_BLINK_WALL, E_EMPTY, E_LION, E_OBJECT, E_PLAYER, Engine};
use zzt_port::world::{BOARD_HEIGHT, BOARD_WIDTH, Board, BoardInfo, PascalString, Tile, WorldInfo};

mod common;
use common::{add_stat, set_tile, stat};

fn world_info() -> WorldInfo {
    common::world_info_with("Reference glitches", 0)
}

fn empty_board() -> Board {
    Board {
        name: PascalString::new("Reference glitches"),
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
        stats: vec![stat(10, 10, 1, 2, 0)],
        trailing: Vec::new(),
    }
}

fn add_object(board: &mut Board, x: u8, y: u8, code: &str, cycle: i16) -> usize {
    let mut object = stat(x, y, cycle, 0, 0);
    object.data = code.as_bytes().to_vec();
    add_stat(board, x, y, E_OBJECT, object);
    board.stats.len() - 1
}

// Reference: destroying a stat *after* the executing stat shifts later stats
// but leaves the executing index pointing at the same stat, so execution
// continues normally (`SRC/GAME.PAS:965-967`).
#[test]
fn change_of_a_later_stat_does_not_redirect_execution() {
    let mut board = empty_board();
    set_tile(&mut board, 10, 10, E_PLAYER, 0x1F);
    let switch = add_object(&mut board, 2, 1, "#change lion empty\r#cycle 5\r", 1);
    add_stat(&mut board, 3, 1, E_LION, stat(3, 1, 1, 0, 0));
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(switch).unwrap();

    assert_eq!(engine.tile(3, 1).unwrap().element, E_EMPTY);
    assert_eq!(engine.board().stats.len(), 2);
    assert_eq!(engine.board().stats[switch].cycle, 5);
}
// Reference: the executing `var position` aliases the shifted stat's `DataPos`,
// so even a short Wardrobe program restarts at its first line rather than
// resuming at the Switch's old offset (`SRC/OOP.PAS:544`, `SRC/GAME.PAS:965-967`).
#[test]
fn wardrobe_position_resets_to_the_shifted_record() {
    let mut board = empty_board();
    set_tile(&mut board, 10, 10, E_PLAYER, 0x1F);
    add_stat(&mut board, 1, 1, E_LION, stat(1, 1, 1, 0, 0));
    let switch = add_object(&mut board, 2, 1, "#change lion empty\r", 1);
    add_object(&mut board, 3, 1, "@X\r#cycle 1\r#char 5\r", 7);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(switch).unwrap();

    assert_eq!(engine.board().stats.len(), 3);
    let wardrobe = engine
        .board()
        .stats
        .iter()
        .position(|stat| stat.x == 3 && stat.y == 1)
        .expect("wardrobe stat");
    assert_eq!(engine.board().stats[wardrobe].cycle, 1);
    assert_eq!(engine.board().stats[wardrobe].p1, 5);
}

// Reference: a `#CHANGE` that destroys a stat earlier in the list shifts the
// stat array, but the executing OOP block keeps its old index and continues on
// the shifted stat. This is the "Lion, The Switch, And The Wardrobe" glitch
// (`SRC/OOP.PAS:757-771`, `SRC/GAME.PAS:942-943`): the Switch's index now holds
// the Wardrobe, so the Wardrobe's first line is skipped and its `#cycle`/`#char`
// run (DIV-020/DIV-023/DIV-147).
#[test]
fn lion_switch_wardrobe_glitch_is_reproduced() {
    let mut board = empty_board();
    set_tile(&mut board, 10, 10, E_PLAYER, 0x1F);
    add_stat(&mut board, 1, 1, E_LION, stat(1, 1, 1, 0, 0));
    let switch = add_object(&mut board, 2, 1, "#change lion empty\r", 1);
    add_object(
        &mut board,
        3,
        1,
        "@Sacrificial Line of Code!\r#cycle 1\r#char 5\r",
        7,
    );
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(switch).unwrap();

    assert_eq!(engine.tile(1, 1).unwrap().element, E_EMPTY);
    // The Wardrobe shifted from stat 3 into the Switch's slot 2 and executed
    // the commands at the Switch's saved position.
    assert_eq!(engine.board().stats.len(), 3);
    let wardrobe = engine
        .board()
        .stats
        .iter()
        .position(|stat| stat.x == 3 && stat.y == 1)
        .expect("wardrobe stat");
    assert_eq!(engine.board().stats[wardrobe].cycle, 1);
    assert_eq!(engine.board().stats[wardrobe].p1, 5);
}

// Reference: removing a stat before `CurrentStatTicked` decrements the cursor
// (`SRC/GAME.PAS:942-943`). The loop then advances to the shifted stat and
// evaluates its cycle at the new index, so the stat after the removed one can
// act in the same cycle. This is the diemove/next-stat behavior documented by
// the Wiki `Diemove` and the Museum Lion/Switch/Wardrobe article.
#[test]
fn diemove_skips_the_next_stat_when_its_shifted_cycle_does_not_match() {
    let mut board = empty_board();
    set_tile(&mut board, 10, 10, E_PLAYER, 0x1F);
    // Cycle 0 keeps the sacrificial lion from acting, but `#change` still
    // removes it.
    add_stat(&mut board, 1, 1, E_LION, stat(1, 1, 0, 0, 0));
    add_object(&mut board, 2, 1, "#change lion empty\r", 1);
    let mut wall = stat(20, 12, 2, 4, 4);
    wall.step_x = 1;
    add_stat(&mut board, 20, 12, E_BLINK_WALL, wall);
    let mut engine = Engine::from_board(board, world_info());

    // Tick 1: the switch removes the lion (cursor 2 -> 1), the loop advances
    // to the blink wall now at index 2, and `1 mod 2 != 2 mod 2`, so it is
    // skipped this cycle. Without the shift it would have ticked at index 3
    // (`1 mod 2 == 3 mod 2`).
    engine.tick().unwrap();
    // The shifted wall is not ticked (`P3` stays 0), but the interpreter's
    // post-pass `apply_object_step` moves it by its `StepX/StepY` (1,0). This
    // is the diemove/next-stat move the Museum article describes.
    let wall = engine
        .board()
        .stats
        .iter()
        .find(|stat| stat.x == 21 && stat.y == 12)
        .expect("the shifted blink wall moved east");
    assert_eq!(wall.p3, 0, "the shifted blink wall is skipped on tick 1");
    assert_eq!(
        engine.tile(20, 12).unwrap().element,
        E_EMPTY,
        "the wall's old tile is cleared"
    );

    // Tick 2 matches the shifted index (2 mod 2 == 2 mod 2), so the wall
    // loads `P3 := P1 + 1 = 5` and decrements to 4.
    engine.tick().unwrap();
    let wall = engine
        .board()
        .stats
        .iter()
        .find(|stat| stat.x == 21 && stat.y == 12)
        .expect("blink wall stat");
    assert_eq!(wall.p3, 4, "the wall resumes on the next matching cycle");
}

// Reference: when the removed stat is the one being ticked, `RemoveStat` does
// not decrement `CurrentStatTicked` (`SRC/GAME.PAS:942-943`). The loop advances
// past the shifted stat, so the stat after a self-destructing object is
// skipped for that cycle. This is the `#die`/`#become` variant of diemove.
#[test]
fn self_destruction_skips_the_shifted_next_stat() {
    let mut board = empty_board();
    set_tile(&mut board, 10, 10, E_PLAYER, 0x1F);
    add_object(&mut board, 2, 1, "#die\r", 1);
    let mut wall = stat(20, 12, 1, 4, 4);
    wall.step_x = 1;
    add_stat(&mut board, 20, 12, E_BLINK_WALL, wall);
    let mut engine = Engine::from_board(board, world_info());

    // The object is stat 1. It dies; the wall shifts into index 1, but the
    // loop advances to index 2 and exits, so the wall does not tick. The
    // interpreter's post-pass `apply_object_step` still moves the shifted wall
    // by its `StepX/StepY` (1,0), the `#die`/`becomemove` diemove variant.
    engine.tick().unwrap();
    let wall = engine
        .board()
        .stats
        .iter()
        .find(|stat| stat.x == 21 && stat.y == 12)
        .expect("the shifted blink wall moved east");
    assert_eq!(wall.p3, 0, "the shifted wall is skipped after #die");

    // The next cycle starts at index 1 and ticks the wall.
    engine.tick().unwrap();
    let wall = engine
        .board()
        .stats
        .iter()
        .find(|stat| stat.x == 21 && stat.y == 12)
        .expect("blink wall stat");
    assert_eq!(wall.p3, 4, "the wall ticks on the next cycle");
}
