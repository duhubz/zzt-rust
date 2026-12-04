use zzt_port::engine::{
    E_BOARD_EDGE, E_PASSAGE, E_PLAYER, E_TORCH, Engine, PlayerMove, TORCH_DURATION,
};
use zzt_port::world::{
    BOARD_HEIGHT, BOARD_WIDTH, Board, BoardInfo, PascalString, Stat, Tile, World, WorldInfo,
};

mod common;
use common::set_tile;

fn world_info() -> WorldInfo {
    common::world_info_with("Milestone 8", 0)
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
        follower: -1,
        leader: -1,
        under: Tile::default(),
        data_pointer: [0; 4],
        data_pos: 0,
        data: Vec::new(),
        shared_from: None,
        unk1: [0; 4],
        unk2: [0; 4],
    }
}

fn empty_board(name: &str, is_dark: bool) -> Board {
    Board {
        name: PascalString::new(name),
        tiles: [[Tile::default(); BOARD_WIDTH]; BOARD_HEIGHT],
        info: BoardInfo {
            max_shots: 0,
            is_dark,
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

fn board_with_player(x: u8, y: u8, is_dark: bool) -> Board {
    let mut board = empty_board("Milestone 8", is_dark);
    board.stats[0].x = x;
    board.stats[0].y = y;
    set_tile(&mut board, x, y, E_PLAYER, 0x1F);
    board
}

fn count_message(engine: &Engine, message: &str) -> usize {
    engine
        .messages()
        .iter()
        .filter(|candidate| *candidate == message)
        .count()
}

// Reference: SRC/GAME.PAS:371-376 BoardDrawTile keeps a tile visible when the
// board is lit, the element is VisibleInDark, or a burning torch covers it with
// Sqr(px - x) + Sqr(py - y) * 2 < TORCH_DIST_SQR.
#[test]
fn dark_room_visibility_matches_board_draw_tile() {
    let mut board = board_with_player(10, 10, true);
    set_tile(&mut board, 5, 5, E_TORCH, 0x06);
    set_tile(&mut board, 6, 5, E_PASSAGE, 0x0F);
    let mut engine = Engine::from_board(board, world_info());

    assert!(!engine.tile_visible(10, 9));
    assert!(engine.tile_visible(10, 10));
    assert!(engine.tile_visible(5, 5));
    assert!(engine.tile_visible(6, 5));

    engine.state_mut().info.torch_ticks = TORCH_DURATION;
    assert!(engine.tile_visible(10, 14));
    assert!(!engine.tile_visible(10, 15));
    assert!(engine.tile_visible(17, 10));
    assert!(!engine.tile_visible(18, 10));
}

// Reference: SRC/GAME.PAS:371 not Board.Info.IsDark keeps every tile visible.
#[test]
fn lit_board_keeps_every_tile_visible() {
    let engine = Engine::from_board(board_with_player(10, 10, false), world_info());
    assert!(engine.tile_visible(1, 1));
    assert!(engine.tile_visible(10, 9));
    assert!(engine.tile_visible(60, 25));
}

// Reference: SRC/ELEMENTS.PAS:1407-1416 ElementPlayerTick consumes a torch on
// a dark board and sets TorchTicks := TORCH_DURATION.
#[test]
fn torch_use_consumes_a_torch_on_a_dark_board() {
    let mut info = world_info();
    info.torches = 1;
    let mut engine = Engine::from_board(board_with_player(1, 1, true), info);
    engine.state_mut().messages.clear();

    assert!(engine.use_torch());
    assert_eq!(engine.info().torches, 0);
    assert_eq!(engine.info().torch_ticks, TORCH_DURATION);
    assert!(engine.messages().is_empty());
}

// Reference: SRC/ELEMENTS.PAS:1409 the T action only acts when TorchTicks <= 0.
#[test]
fn torch_use_does_nothing_while_a_torch_is_burning() {
    let mut info = world_info();
    info.torches = 1;
    info.torch_ticks = 50;
    let mut engine = Engine::from_board(board_with_player(1, 1, true), info);
    engine.state_mut().messages.clear();

    assert!(!engine.use_torch());
    assert_eq!(engine.info().torches, 1);
    assert_eq!(engine.info().torch_ticks, 50);
    assert!(engine.messages().is_empty());
}

// Reference: SRC/ELEMENTS.PAS:1417-1421 a lit board shows the room-not-dark
// message once and does not consume a torch.
#[test]
fn torch_on_a_lit_board_shows_the_message_once() {
    let mut info = world_info();
    info.torches = 1;
    let mut engine = Engine::from_board(board_with_player(1, 1, false), info);

    assert!(!engine.use_torch());
    assert!(!engine.use_torch());
    assert_eq!(engine.info().torches, 1);
    assert_eq!(engine.info().torch_ticks, 0);
    assert_eq!(
        count_message(&engine, "Don't need torch - room is not dark!"),
        1
    );
}

// Reference: SRC/ELEMENTS.PAS:1423-1427 no torches shows the out-of-torches
// message once, regardless of board darkness.
#[test]
fn torch_without_torches_shows_the_message_once() {
    let mut engine = Engine::from_board(board_with_player(1, 1, true), world_info());
    engine.state_mut().messages.clear();

    assert!(!engine.use_torch());
    assert!(!engine.use_torch());
    assert_eq!(engine.info().torches, 0);
    assert_eq!(engine.info().torch_ticks, 0);
    assert_eq!(count_message(&engine, "You don't have any torches!"), 1);
}

// Reference: SRC/ELEMENTS.PAS:1459-1468 TorchTicks decrements each tick while
// positive and the renderer hides the lit area at zero.
#[test]
fn torch_ticks_count_down_to_zero() {
    let mut info = world_info();
    info.torch_ticks = 2;
    let mut engine = Engine::from_board(board_with_player(1, 1, true), info);
    engine.state_mut().messages.clear();

    assert!(engine.tile_visible(2, 1));
    engine.tick().unwrap();
    assert_eq!(engine.info().torch_ticks, 1);
    engine.tick().unwrap();
    assert_eq!(engine.info().torch_ticks, 0);
    assert!(!engine.tile_visible(2, 1));

    engine.tick().unwrap();
    assert_eq!(engine.info().torch_ticks, 0);
}

// Reference: SRC/GAME.PAS:1312-1315 BoardEnter shows the dark-room hint once
// per game, including the initial board.
#[test]
fn initial_dark_board_shows_the_entry_hint() {
    let engine = Engine::from_board(board_with_player(1, 1, true), world_info());
    assert_eq!(
        count_message(&engine, "Room is dark - you need to light a torch!"),
        1
    );
}

// Reference: SRC/GAME.PAS:1312-1315 and SRC/GAME.PAS:1351 BoardEnter runs on
// board transitions and MessageHintTorchNotShown suppresses repeats.
#[test]
fn dark_board_transition_shows_the_entry_hint_once() {
    let mut first = board_with_player(60, 1, false);
    first.info.neighbor_boards[3] = 1;
    let mut second = board_with_player(1, 1, true);
    second.info.neighbor_boards[3] = 2;
    set_tile(&mut second, 2, 1, E_BOARD_EDGE, 0x00);
    let mut third = board_with_player(1, 1, true);
    third.info.neighbor_boards[2] = 1;
    let world = World {
        info: world_info(),
        boards: vec![first, second, third],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).unwrap();

    assert!(engine.messages().is_empty());
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().current_board, 1);
    assert_eq!(
        count_message(&engine, "Room is dark - you need to light a torch!"),
        1
    );

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().current_board, 2);
    assert_eq!(
        count_message(&engine, "Room is dark - you need to light a torch!"),
        1
    );

    assert_eq!(engine.move_player(-1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().current_board, 1);
    assert_eq!(
        count_message(&engine, "Room is dark - you need to light a torch!"),
        1
    );
}
