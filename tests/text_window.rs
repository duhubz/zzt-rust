//! Engine text-window accessor behavior: the mutable accessor, paging, loading
//! an `!-file` resource, and closing the window. Each test cites the reference
//! symbol it pins (`SRC/TXTWIND.PAS`).

use zzt_port::engine::{E_OBJECT, E_PLAYER, Engine};
use zzt_port::oop::StatId;
use zzt_port::world::{BOARD_HEIGHT, BOARD_WIDTH, Board, BoardInfo, PascalString, Tile, WorldInfo};

mod common;
use common::{set_tile, stat};

fn world_info() -> WorldInfo {
    common::world_info_with("Text window", 0)
}

fn board_with_player(x: u8, y: u8) -> Board {
    let mut board = Board {
        name: PascalString::new("Text window"),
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
        stats: vec![stat(x, y, 1, 2, 0)],
        trailing: Vec::new(),
    };
    set_tile(&mut board, x, y, E_PLAYER, 0x1F);
    board
}

fn add_object(board: &mut Board, x: u8, y: u8, program: &str) -> StatId {
    let mut object = stat(x, y, 3, 2, 0);
    object.data = program.as_bytes().to_vec();
    set_tile(board, x, y, E_OBJECT, 0x0F);
    board.stats.push(object);
    board.stats.len() - 1
}

// Reference: `TextWindowSelect` moves `LinePos` by `InputDeltaY`
// (`SRC/TXTWIND.PAS:289-290`), clamps it to the line count (`:345-348`), and
// draws the select hint once the new line begins with `!` (`:350-358`).
#[test]
fn text_window_mut_edits_the_open_window_selection() {
    let mut board = board_with_player(1, 1);
    add_object(
        &mut board,
        5,
        5,
        "@Talker\r:START\r$Heading\r!GO;Go there\rplain\r#END\r",
    );
    let mut engine = Engine::from_board(board, world_info());
    engine.tick_stat(1).expect("object tick");

    {
        let window = engine.text_window_mut().expect("mutable text window");
        window.move_selection(1);
        assert_eq!(window.selected, 1);
    }

    let window = engine.text_window().expect("text window");
    assert_eq!(window.selected, 1);
    assert_eq!(
        window.hint(),
        Some("\u{00AB}Press ENTER to select this\u{00BB}")
    );
}

// Reference: `TextWindowSelect` pages by `TextWindowHeight - 4`
// (`SRC/TXTWIND.PAS:336-339`) and clamps the new `LinePos` (`:345-348`).
#[test]
fn text_window_page_advances_by_the_page_size() {
    let mut board = board_with_player(1, 1);
    let mut program = String::from("@Pager\r:START\r");
    for line in 0..20 {
        program.push_str(&format!("line {line:02}\r"));
    }
    program.push_str("#END\r");
    add_object(&mut board, 5, 5, &program);
    let mut engine = Engine::from_board(board, world_info());
    engine.tick_stat(1).expect("object tick");
    assert_eq!(engine.text_window().expect("text window").lines.len(), 20);

    // TextWindowHeight is 18, so a page is 18 - 4 = 14 lines.
    engine.text_window_page(1, 14);
    assert_eq!(engine.text_window().expect("text window").selected, 14);

    engine.text_window_page(-1, 14);
    assert_eq!(engine.text_window().expect("text window").selected, 0);
}

// Reference: `TextWindowOpenFile` calls `TextWindowInitState` (`SRC/TXTWIND.PAS:542`),
// which resets `LineCount`, `LinePos`, and `LoadedFilename` (`:93-100`), then
// sets `LoadedFilename := UpCaseString(filename)` (`:543`). The select loop
// marks the window as viewing a file after the load (`:307`).
#[test]
fn text_window_set_file_replaces_contents_and_resets_the_selection() {
    let mut board = board_with_player(1, 1);
    add_object(
        &mut board,
        5,
        5,
        "@Reader\r:START\r!-HELP;help\rplain\r#END\r",
    );
    let mut engine = Engine::from_board(board, world_info());
    engine.tick_stat(1).expect("object tick");
    engine.text_window_move(1);
    assert_eq!(engine.text_window().expect("text window").selected, 1);

    engine.text_window_set_file(
        vec!["one".to_string(), "two".to_string()],
        "HELP.HLP".to_string(),
    );

    let window = engine.text_window().expect("text window");
    assert_eq!(window.lines, vec!["one", "two"]);
    assert_eq!(window.selected, 0);
    assert_eq!(window.loaded_filename.as_deref(), Some("HELP.HLP"));
    assert!(window.viewing_file);
}

// Reference: `TextWindowDrawClose` closes the window animation
// (`SRC/TXTWIND.PAS:129-145`) and `TextWindowFree` disposes its lines and
// clears `LoadedFilename` (`:221-231`).
#[test]
fn close_text_window_removes_the_open_window() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "@Closer\r:START\rplain\rsecond\r#END\r");
    let mut engine = Engine::from_board(board, world_info());
    engine.tick_stat(1).expect("object tick");
    assert!(engine.text_window().is_some());

    engine.close_text_window();
    assert!(engine.text_window().is_none());
}
