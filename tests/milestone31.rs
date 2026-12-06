//! Milestone 31 reference-faithful behavior: OOP text windows, the message
//! timer, `BOMBED`, `#ENDGAME`/`#GIVE`, duplicator live copies, and empty tile
//! words. Each test cites the reference symbol it pins.

use std::fs;
use std::path::PathBuf;

use zzt_port::engine::{
    E_BOMB, E_DUPLICATOR, E_EMPTY, E_OBJECT, E_PLAYER, E_SCROLL, E_SOLID, Engine, PlayerMove,
    TextWindowLink,
};
use zzt_port::oop::StatId;
use zzt_port::world::{BOARD_HEIGHT, BOARD_WIDTH, Board, BoardInfo, PascalString, Tile, WorldInfo};

mod common;
use common::{set_tile, stat};

fn world_info() -> WorldInfo {
    common::world_info_with("Milestone 31", 10)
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
        stats: vec![stat(1, 1, 1, 2, 0)],
        trailing: Vec::new(),
    }
}

fn board_with_player(x: u8, y: u8) -> Board {
    let mut board = empty_board("Milestone 31");
    board.stats[0].x = x;
    board.stats[0].y = y;
    set_tile(&mut board, x, y, E_PLAYER, 0x1F);
    board
}

fn add_object(board: &mut Board, x: u8, y: u8, program: &str) -> StatId {
    add_object_bytes(board, x, y, program.as_bytes())
}

fn add_object_bytes(board: &mut Board, x: u8, y: u8, program: &[u8]) -> StatId {
    let mut object = stat(x, y, 3, 2, 0);
    object.data = program.to_vec();
    set_tile(board, x, y, E_OBJECT, 0x0F);
    board.stats.push(object);
    board.stats.len() - 1
}

fn temp_path(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("zzt_m31_{}_{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp dir");
    dir.join("GAME.SAV")
}

// Reference: `OopExecute` opens a text window for multi-line text, reads the
// `@name` title, and `TextWindowSelect` sends a selected `!` hyperlink through
// `OopSend(statId, Hyperlink, false)` (`SRC/OOP.PAS:815-852`, `487-515`,
// `SRC/TXTWIND.PAS:273-330`).
#[test]
fn oop_text_window_formats_selects_and_sends_a_self_label() {
    let mut board = board_with_player(1, 1);
    add_object(
        &mut board,
        5,
        5,
        "@Talker\r:START\r$Heading\r!GO;Go there\rplain\r#END\r:GO\rWent!\r#END\r",
    );
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("object tick");
    {
        let window = engine.text_window().expect("text window");
        assert_eq!(window.title, "Talker");
        assert_eq!(window.source_stat, 1);
        assert_eq!(window.lines, vec!["$Heading", "!GO;Go there", "plain"]);
        assert_eq!(window.hint(), None);
    }

    engine.text_window_move(1);
    let window = engine.text_window().expect("text window");
    assert_eq!(
        window.hint(),
        Some("\u{00AB}Press ENTER to select this\u{00BB}")
    );
    assert_eq!(window.link(), Some(TextWindowLink::Send("GO".to_string())));

    // Reference: a successful self-send does `goto StartParsing` in the same
    // `OopExecute` pass (`SRC/OOP.PAS:847-849`), so the label runs now rather
    // than on the next tick.
    assert!(engine.send_text_window_link("GO"));
    assert!(engine.text_window().is_none());
    assert!(engine.messages().iter().any(|message| message == "Went!"));
}

// Reference: a self-send sets `lineFinished := false` and jumps to the label
// (`SRC/OOP.PAS:729-732`). `OopFindLabel` matches `#13':'`, so `DataPos` points
// at the carriage return before the label; the resumed pass reads that `#13`
// and appends an empty string when the window already has a line
// (`SRC/OOP.PAS:507-512`, `814-816`). A single message line therefore becomes a
// two-line text window. Wiki `ZZT-OOP 101` ("Flashing Text and Message
// Windows") documents this label-jump quirk.
#[test]
fn oop_self_send_label_jump_blank_line_turns_message_into_a_window() {
    let mut board = board_with_player(1, 1);
    add_object(
        &mut board,
        5,
        5,
        "@A\r:START\rLine one\r#SEND A:GO\r#END\r:GO\r#END\r",
    );
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("object tick");
    let window = engine.text_window().expect("text window");
    assert_eq!(window.title, "A");
    assert_eq!(window.lines, vec!["Line one", ""]);
    assert!(
        engine.messages().is_empty(),
        "the appended blank line must turn the message into a window"
    );
}

// Reference: `OopSend` resolves `object:label` by object name and respects the
// target lock for in-world sends (`SRC/OOP.PAS:487-515`).
#[test]
fn oop_text_window_sends_an_object_label() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "@A\r$Heading\r!TARGET:GO;Go\r#END\r");
    add_object(&mut board, 6, 5, "@TARGET\r:GO\rHit!\r#END\r");
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("source tick");
    // `OopSend` returns false when the source stat itself did not receive the
    // label, so no `StartParsing` continuation runs (`SRC/OOP.PAS:504-514`,
    // `847-849`). The target runs on its next tick.
    assert!(!engine.send_text_window_link("TARGET:GO"));
    assert!(!engine.messages().iter().any(|message| message == "Hit!"));
    engine.tick_stat(2).expect("target tick");
    assert!(engine.messages().iter().any(|message| message == "Hit!"));
}

// Reference: the sent label runs the target program, including its
// conditionals (`SRC/OOP.PAS:487-515`).
#[test]
fn oop_text_window_sent_label_runs_conditional_target_program() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "@A\r$Heading\r!TARGET:GO;Go\r#END\r");
    add_object(
        &mut board,
        6,
        5,
        "@TARGET\r:GO\r#IF FLAG THEN YES\rNo\r#END\r:YES\rYes\r#END\r",
    );
    let mut engine = Engine::from_board(board, world_info());
    engine.set_flag("FLAG");

    engine.tick_stat(1).expect("source tick");
    assert!(!engine.send_text_window_link("TARGET:GO"));
    assert!(!engine.messages().iter().any(|message| message == "Yes"));
    engine.tick_stat(2).expect("target tick");
    assert!(engine.messages().iter().any(|message| message == "Yes"));
}

// Reference: CAVES uses `!DOYES;Yes` followed by a `:DOYES` label. A successful
// self-send does `goto StartParsing`, so the label (lock, message, end) runs in
// the same `OopExecute` pass (`SRC/OOP.PAS:847-849`; CAVES object text).
#[test]
fn caves_style_self_hyperlink_runs_the_label_in_the_same_pass() {
    let mut board = board_with_player(1, 1);
    add_object(
        &mut board,
        5,
        5,
        "@Devil\r\
         $Do you challenge the powers of evil?\r\
         !DOYES;Yes\r\
         !DONO;No\r\
         #END\r\
         :DOYES\r\
         #LOCK\r\
         Ok, you win.\r\
         #END\r\
         :DONO\r\
         Then die, cowardly adventurer!\r\
         #END\r",
    );
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("source tick");
    let window = engine.text_window().expect("text window");
    assert_eq!(window.title, "Devil");
    assert_eq!(window.source_stat, 1);

    assert!(engine.send_text_window_link("DOYES"));
    assert!(engine.text_window().is_none());
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "Ok, you win.")
    );
    assert!(engine.objects[1].locked);
    assert_eq!(engine.objects[1].position, -1);
}

// Reference: `OopReadLineToEnd` keeps raw CP437 bytes and `TextWindowDrawLine`
// draws them as CP437 (`SRC/OOP.PAS:474-485`, `820-822`, `831-841`;
// `SRC/TXTWIND.PAS:147-199`). The `@` title is read raw, including padding.
#[test]
fn oop_text_decodes_cp437_and_preserves_padded_titles() {
    let mut board = board_with_player(1, 1);
    add_object_bytes(&mut board, 5, 5, b"@  \xB0  \rFirst\r\xB0\xB1\xDB\r#END\r");
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("object tick");
    let window = engine.text_window().expect("text window");
    assert_eq!(window.title, "  \u{2591}  ");
    assert_eq!(window.lines, vec!["First", "\u{2591}\u{2592}\u{2588}"]);
}

// Reference: `OopExecute` reads the `@` line into the caller's name; a bare
// `@` leaves it empty, and `Length(name) = 0` then becomes the literal
// `Interaction`, overriding a scroll's passed-in `'Scroll'`
// (`SRC/OOP.PAS:831-841`; `SRC/ELEMENTS.PAS:1035`). A program with no `@` line
// keeps the caller's default. `TextWindowSelect` calls `InputUpdate`, clearing
// the movement delta before `ElementScrollTouch` returns
// (`SRC/TXTWIND.PAS:287-290`, `SRC/ELEMENTS.PAS:1387-1404`), so the player
// stays on the source tile.
#[test]
fn empty_oop_titles_keep_interaction_and_scroll_defaults() {
    let mut board = board_with_player(1, 1);
    add_object_bytes(&mut board, 5, 5, b"@\rFirst\rSecond\r#END\r");
    let mut engine = Engine::from_board(board, world_info());
    engine.tick_stat(1).expect("object tick");
    assert_eq!(
        engine.text_window().expect("object window").title,
        "Interaction"
    );

    let mut board = board_with_player(1, 1);
    let mut scroll = stat(2, 1, 1, 0, 0);
    scroll.data = b"@\rFirst\rSecond\r".to_vec();
    set_tile(&mut board, 2, 1, E_SCROLL, 0x0E);
    board.stats.push(scroll);
    let mut engine = Engine::from_board(board, world_info());
    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_eq!(
        engine.text_window().expect("scroll window").title,
        "Interaction",
        "a bare @ overrides the scroll's passed-in name"
    );

    let mut board = board_with_player(1, 1);
    let mut scroll = stat(2, 1, 1, 0, 0);
    scroll.data = b"First\rSecond\r".to_vec();
    set_tile(&mut board, 2, 1, E_SCROLL, 0x0E);
    board.stats.push(scroll);
    let mut engine = Engine::from_board(board, world_info());
    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_eq!(
        engine.text_window().expect("scroll window").title,
        "Scroll",
        "no @ line keeps ElementScrollTouch's passed-in name"
    );
}

// Round 5 audit T1. Reference: `OopExecute` reads the `@` title; an empty name
// becomes the literal `Interaction`, overriding the scroll's passed-in
// `'Scroll'` (`SRC/OOP.PAS:831-841`; `SRC/ELEMENTS.PAS:1035`).
#[test]
fn a_bare_at_scroll_title_is_interaction_in_dos() {
    let mut board = board_with_player(1, 1);
    let mut scroll = stat(2, 1, 1, 0, 0);
    scroll.data = b"@\rFirst\rSecond\r".to_vec();
    set_tile(&mut board, 2, 1, E_SCROLL, 0x0E);
    board.stats.push(scroll);
    let mut engine = Engine::from_board(board, world_info());
    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_eq!(
        engine.text_window().expect("scroll window").title,
        "Interaction",
        "DOS's empty @ name becomes the literal Interaction"
    );
}

// Round 5 audit T2. Reference: a one-line OOP message goes through
// `TextWindowAppend` (`TTextWindowLine = string[50]`) before
// `DisplayMessage(200, Lines[1]^)` (`SRC/OOP.PAS:820-851`,
// `SRC/TXTWIND.PAS:35`), so DOS shows at most 50 characters.
#[test]
fn a_long_single_line_message_is_cut_to_fifty_in_dos() {
    let mut board = board_with_player(1, 1);
    let program = format!("@x\r{}\r#END\r", "A".repeat(55));
    add_object(&mut board, 5, 5, &program);
    let mut engine = Engine::from_board(board, world_info());
    engine.tick_stat(1).expect("object tick");
    let message = engine.messages().last().expect("message");
    assert_eq!(message.chars().count(), 50, "DOS's string[50] line cap");
}

// Reference: `BoardClose`/`WorldLoad` keep the raw `Data` bytes and `DataPos`
// (`SRC/GAME.PAS:152-213`, `743-748`); CP437 decoding happens only when the
// window is drawn.
#[test]
fn high_byte_oop_text_survives_a_sav_round_trip() {
    let mut board = board_with_player(1, 1);
    add_object_bytes(&mut board, 5, 5, b"@  \xB0  \rFirst\r\xB0\xB1\xDB\r#END\r");
    let engine = Engine::from_board(board, world_info());
    let path = temp_path("cp437");
    engine.save_game(&path).expect("save game");

    let mut loaded = Engine::load_game(&path).expect("load game");
    loaded.tick_stat(1).expect("object tick");
    let window = loaded.text_window().expect("text window");
    assert_eq!(window.title, "  \u{2591}  ");
    assert_eq!(window.lines, vec!["First", "\u{2591}\u{2592}\u{2588}"]);
}

// Reference: `DisplayMessage` creates an `E_MESSAGE_TIMER` stat at `(0, 0)`
// with `P2 := ticks div (TickTimeDuration + 1)` and writes
// `Board.Info.Message` (`SRC/GAME.PAS:1151-1160`). A single OOP line becomes
// `DisplayMessage(200, line)` (`SRC/OOP.PAS:851`).
#[test]
fn oop_message_creates_the_message_timer_stat_and_board_message() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "@Msg\rHello message\r#END\r");
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("object tick");
    assert_eq!(
        engine.board().info.message.as_bytes(),
        b"Hello message".as_slice()
    );
    let stat_id = engine
        .board()
        .stats
        .iter()
        .position(|stat| stat.x == 0 && stat.y == 0)
        .expect("message timer stat");
    assert_eq!(engine.board().stats[stat_id].p2, 200 / (8 + 1));
    // `DisplayMessage` does not draw the line until the timer ticks
    // (`SRC/GAME.PAS:1149-1160`).
    engine.tick().expect("tick");
    let (message, color) = engine.message_state().expect("message");
    assert_eq!(message, "Hello message");
    // `ElementMessageTimerTick` draws `9 + (P2 mod 7)` with the pre-decrement
    // `P2` (`SRC/ELEMENTS.PAS:66-68`).
    assert_eq!(color, 9 + (22 % 7));
}

// Reference: `ElementMessageTimerTick` decrements `P2` and removes the timer
// and `Board.Info.Message` on expiry (`SRC/ELEMENTS.PAS:62-78`).
#[test]
fn message_timer_counts_down_and_expires() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "@Msg\rHello message\r#END\r");
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("object tick");
    for _ in 0..22 {
        engine.tick().expect("tick");
    }
    assert!(engine.message_state().is_none());
    assert!(engine.board().info.message.is_empty());
    assert!(!engine.has_message_timer());
}

// Reference: `ElementPlayerTick` shows the game-over message only while no
// stat exists at `(0, 0)` (`SRC/ELEMENTS.PAS:1345-1346`).
#[test]
fn game_over_message_is_suppressed_while_a_message_is_active() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "@Msg\rHello message\r#END\r");
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("object tick");
    engine.state_mut().info.health = 0;
    engine.tick().expect("tick");
    let (message, _) = engine.message_state().expect("active message");
    assert_eq!(message, "Hello message");
    assert!(engine.is_game_over());

    // After the timer expires, the next tick shows the game-over message.
    for _ in 0..22 {
        engine.tick().expect("tick");
    }
    let (message, _) = engine.message_state().expect("game over message");
    assert_eq!(message, " Game over  -  Press ESCAPE");
}

// Reference: the timer stat and `Board.Info.Message` are board state and are
// saved in `.SAV` (`SRC/GAME.PAS:1151-1160`, `SRC/ELEMENTS.PAS:62-78`).
// Because `BoardOpen` never writes `Board.Tiles[0][0]` (`SRC/GAME.PAS:216-245`),
// a fresh process starts with `Board.Tiles[0][0] = E_BOARD_EDGE` (leaving a
// restored `(0, 0)` timer dormant), while a same-process restore that carries
// `Board.Tiles[0][0] = E_MESSAGE_TIMER` ticks and draws the saved message
// (`SRC/GAME.PAS:1573`, runtime-confirmed against ZZT.EXE 3.2).
#[test]
fn message_timer_and_board_message_round_trip_through_a_saved_game() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "@Msg\rHello message\r#END\r");
    let mut engine = Engine::from_board(board, world_info());
    engine.tick_stat(1).expect("object tick");

    let path = temp_path("save");
    engine.save_game(&path).expect("save game");
    let mut loaded = Engine::load_game(&path).expect("load game");
    assert_eq!(
        loaded.board().info.message.as_bytes(),
        b"Hello message".as_slice()
    );
    assert!(loaded.has_message_timer());
    // Fresh process: `Board.Tiles[0][0]` is `E_BOARD_EDGE`, so the timer is
    // dormant (`SRC/GAME.PAS:1573`).
    loaded.tick().expect("tick");
    assert!(loaded.message_state().is_none());

    // Same-process restore carrying `Board.Tiles[0][0]` from the active session
    // ticks and draws the saved message.
    loaded.state_mut().set_tile_0_0(engine.state().tile_0_0());
    loaded.tick().expect("tick");
    let (message, _) = loaded.message_state().expect("message");
    assert_eq!(message, "Hello message");
    let _ = fs::remove_dir_all(path.parent().expect("temp dir"));
}

// Reference: `DrawPlayerSurroundings` sends `OopSend(-statId, 'BOMBED', false)`
// to in-radius objects/scrolls before damaging tiles
// (`SRC/ELEMENTS.PAS:1266-1300`).
#[test]
fn bomb_explosion_sends_bombed_to_nearby_objects() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 6, "@Target\r:BOMBED\rBombed!\r#END\r");
    let mut bomb = stat(5, 5, 1, 2, 0);
    bomb.p1 = 2;
    set_tile(&mut board, 5, 5, E_BOMB, 0x0F);
    board.stats.push(bomb);
    let bomb_id = board.stats.len() - 1;
    let mut engine = Engine::from_board(board, world_info());

    // `ElementBombTick` phase 1 (`SRC/ELEMENTS.PAS:565`).
    engine.tick_stat(bomb_id).expect("bomb tick");
    engine.tick_stat(1).expect("BOMBED label tick");
    assert!(engine.messages().iter().any(|message| message == "Bombed!"));
}

// Reference: `#ENDGAME` only zeroes health, so a later `#GIVE HEALTH` revives
// the game (`SRC/OOP.PAS:695`, `655-690`).
#[test]
fn endgame_then_give_health_revives_the_game() {
    let mut board = board_with_player(1, 1);
    add_object(
        &mut board,
        5,
        5,
        "@End\r#ENDGAME\r#GIVE HEALTH 10\rAlive\r#END\r",
    );
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("object tick");
    assert_eq!(engine.info().health, 10);
    assert!(!engine.is_game_over());
    assert!(engine.messages().iter().any(|message| message == "Alive"));
}

// Reference: `#GIVE` applies only when `counter + amount` stays non-negative
// and in signed-16-bit range; otherwise the inline failure command runs
// (`SRC/OOP.PAS:655-690`).
#[test]
fn give_overflow_runs_the_inline_failure_command() {
    let mut board = board_with_player(1, 1);
    add_object(
        &mut board,
        5,
        5,
        "@Overflow\r#GIVE HEALTH 32767\rFailed\r#END\r",
    );
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("object tick");
    assert_eq!(engine.info().health, 100);
    assert!(engine.messages().iter().any(|message| message == "Failed"));
}

// Item 5. `#CHANGE` parses `argTile2` before checking the result; a failed
// second parse leaves `Element` stale (the previous `#change`'s target) while
// resetting `Color` to 0, and the reference still runs the change
// (`SRC/OOP.PAS:539`, `757-771`). RUNTIME-CONFIRMED with ZZT.EXE 3.2 in DOSBox
// 0.74: `#change water solid` (no water) followed by `#change empty notatile`
// turns every empty tile solid.
#[test]
fn change_with_a_bad_second_tile_uses_the_stale_target() {
    let mut board = board_with_player(1, 1);
    add_object(
        &mut board,
        5,
        5,
        "@Chg\r#change water solid\r#change empty notatile\r#end\r",
    );
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("object tick");

    assert_eq!(
        engine.tile(10, 10).expect("tile").element,
        E_SOLID,
        "the stale solid target replaces every empty tile"
    );
    assert_eq!(engine.object(1).unwrap().position, -1);
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "ERR: Bad #CHANGE")
    );
}

// With no earlier `#change`, DOS's stack local reads 0 (empty) and the failed
// change recolors every empty tile with the empty element's `$70` default.
#[test]
fn change_with_a_bad_second_tile_on_a_fresh_stack_uses_empty() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "@Chg\r#change empty notatile\r#end\r");
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("object tick");

    let tile = engine.tile(10, 10).expect("tile");
    assert_eq!(tile.element, E_EMPTY);
    assert_eq!(tile.color, 0x70);
}

// `OopParseTile` stores the parsed color before the element lookup fails
// (`SRC/OOP.PAS:350-375`), and `#CHANGE` applies it with the stale element
// (`:760-771`). The port must not drop the color word on failure.
#[test]
fn change_with_a_bad_second_tile_keeps_the_parsed_color() {
    let mut board = board_with_player(1, 1);
    add_object(
        &mut board,
        5,
        5,
        "@Chg\r#change water red solid\r#change empty yellow notatile\r#end\r",
    );
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("object tick");

    let tile = engine.tile(10, 10).expect("tile");
    assert_eq!(tile.element, E_SOLID, "the stale target element survives");
    assert_eq!(
        tile.color, 0x0E,
        "the parsed color word survives the failure"
    );
}

// Reference: Turbo Pascal `Val` stores the low 16 bits of a value that fits a
// `LongInt`, and `#GIVE` then rejects a negative 16-bit result. RUNTIME-
// CONFIRMED with ZZT.EXE 3.2 (DIV-123): 65537 adds 1; 1234567 truncates to
// -10617 and runs the inline failure command.
#[test]
fn give_uses_the_turbo_pascal_val_truncation() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "@Wrap\r#GIVE GEMS 65537\r#END\r");
    add_object(
        &mut board,
        10,
        5,
        "@Neg\r#GIVE GEMS 1234567\rFailed\r#END\r",
    );
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("wrap object tick");
    engine.tick_stat(2).expect("negative object tick");

    assert_eq!(engine.info().gems, 1);
    assert!(engine.messages().iter().any(|message| message == "Failed"));
}

// Reference: `#TAKE` negates the positive value and applies it only when
// `counterPtr^ + OopValue >= 0` (`SRC/OOP.PAS:677-690`). A subtraction below
// zero takes the `goto ReadCommand` path and runs the following line; the
// port's signed `i16` guard produces the same failure. This pins the large
// negative-result rejection, not an arithmetic overflow (the `#GIVE` test
// covers the overflow-wrap case).
#[test]
fn take_below_zero_runs_the_inline_failure_command() {
    let mut board = board_with_player(1, 1);
    add_object(
        &mut board,
        5,
        5,
        "@Overflow\r#TAKE HEALTH 32767\rFailed\r#END\r",
    );
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("object tick");
    assert_eq!(engine.info().health, 100);
    assert!(engine.messages().iter().any(|message| message == "Failed"));
}

// Reference: `ElementDuplicatorTick` copies the live source `TStat` (program,
// cycle, and step); the effective cap is `MAX_STAT` because `AddStat` checks
// `StatCount < MAX_STAT` (`SRC/ELEMENTS.PAS:963-999`, `SRC/GAME.PAS:900`).
#[test]
fn duplicator_copies_the_live_source_program() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "@Source\r:START\rOriginal\r#END\r");
    let mut duplicator = stat(5, 4, 1, 5, 0);
    duplicator.step_y = 1;
    set_tile(&mut board, 5, 4, E_DUPLICATOR, 0x0F);
    board.stats.push(duplicator);
    let duplicator_id = board.stats.len() - 1;
    let mut engine = Engine::from_board(board, world_info());

    // Simulate a runtime-only edit (e.g. `#ZAP`/`#BIND`) that is not yet in the
    // serialized stat data.
    engine.objects[1].program = b":START\rLive copy\r#END\r".to_vec();
    engine.objects[1].position = 0;
    engine.tick_stat(duplicator_id).expect("duplicator tick");
    let copy = engine.board().stats.last().expect("copied stat");
    assert_eq!(copy.data, b":START\rLive copy\r#END\r");
    assert_eq!(copy.cycle, engine.objects[1].cycle);
}

// Reference: the duplicator's outer `MAX_STAT + 24` guard is followed by
// `AddStat`'s `StatCount < MAX_STAT` check (`SRC/ELEMENTS.PAS:983`,
// `SRC/GAME.PAS:900`), so the effective cap is `MAX_STAT`. With `MAX_STAT = 150`,
// 150 records (max index 149) allow one more copy, producing 151 records.
#[test]
fn duplicator_copies_at_the_effective_max_stat_boundary() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "@Source\r#END\r");
    let mut duplicator = stat(5, 4, 1, 5, 0);
    duplicator.step_y = 1;
    set_tile(&mut board, 5, 4, E_DUPLICATOR, 0x0F);
    board.stats.push(duplicator);
    let duplicator_id = board.stats.len() - 1;
    while board.stats.len() < 150 {
        let index = board.stats.len() as u8;
        let filler = stat(10 + (index % 40), 10 + (index / 40), 0, 0, 0);
        board.stats.push(filler);
    }
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(duplicator_id).expect("duplicator tick");

    assert_eq!(engine.board().stats.len(), 151);
    assert_eq!(engine.tile(5, 3).expect("copied tile").element, E_OBJECT);
}

// Reference: the duplicator's outer `MAX_STAT + 24` guard is followed by
// `AddStat`'s `StatCount < MAX_STAT` check (`SRC/ELEMENTS.PAS:983`,
// `SRC/GAME.PAS:900`), so the effective cap is `MAX_STAT`. With `MAX_STAT = 150`,
// 151 records (max index 150) are refused.
#[test]
fn duplicator_refuses_a_copy_at_the_effective_max_stat_cap() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "@Source\r#END\r");
    let mut duplicator = stat(5, 4, 1, 5, 0);
    duplicator.step_y = 1;
    set_tile(&mut board, 5, 4, E_DUPLICATOR, 0x0F);
    board.stats.push(duplicator);
    let duplicator_id = board.stats.len() - 1;
    while board.stats.len() < 151 {
        let index = board.stats.len() as u8;
        let filler = stat(10 + (index % 40), 10 + (index / 40), 0, 0, 0);
        board.stats.push(filler);
    }
    let mut engine = Engine::from_board(board, world_info());
    let before = engine.board().stats.len();
    engine.tick_stat(duplicator_id).expect("duplicator tick");
    assert_eq!(engine.board().stats.len(), before);
}

// Reference: `AddStat` resets `DataPos := 0` after copying the live template
// (`SRC/GAME.PAS:908`), so a duplicate of a mid-program object starts at the
// program top.
#[test]
fn duplicator_resets_the_source_data_pos() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "@Source\r:START\rOriginal\r#END\r");
    let mut duplicator = stat(5, 4, 1, 5, 0);
    duplicator.step_y = 1;
    set_tile(&mut board, 5, 4, E_DUPLICATOR, 0x0F);
    board.stats.push(duplicator);
    let duplicator_id = board.stats.len() - 1;
    let mut engine = Engine::from_board(board, world_info());
    engine.objects[1].program = b":START\rOriginal\r#END\r".to_vec();
    engine.objects[1].position = 5;

    engine.tick_stat(duplicator_id).expect("duplicator tick");
    let copy = engine.board().stats.last().expect("copied stat");
    assert_eq!(copy.data_pos, 0);
    assert_eq!(copy.data, b":START\rOriginal\r#END\r");
}

// Reference: `OopParseTile` matches the empty element name to `E_BOARD_EDGE`
// (`SRC/OOP.PAS:350-375`, `SRC/ELEMENTS.PAS:1538`).
#[test]
fn empty_put_kind_places_a_board_edge() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "@Edge\r#PUT N\r#END\r");
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("object tick");
    assert_eq!(engine.tile(5, 4).expect("put tile").element, 1);
}

// Reference: a non-empty unknown tile word still fails (`OopParseTile`,
// `SRC/OOP.PAS:350-375`).
#[test]
fn unknown_put_kind_reports_bad_object_kind() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "@Bad\r#PUT N BOGUS\r#END\r");
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("object tick");
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message.starts_with("ERR: "))
    );
}

// Reference: a scroll's default text-window title is `Scroll` (`SRC/OOP.PAS:830-837`).
// `TextWindowSelect` clears the movement delta (`SRC/TXTWIND.PAS:287-290`,
// `SRC/ELEMENTS.PAS:1387-1404`), so the player does not step onto the scroll.
#[test]
fn scroll_text_window_uses_the_scroll_title() {
    let mut board = board_with_player(1, 1);
    let mut scroll = stat(2, 1, 1, 0, 0);
    scroll.data = b"First line\rSecond line\r".to_vec();
    set_tile(&mut board, 2, 1, E_SCROLL, 0x0E);
    board.stats.push(scroll);
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    let window = engine.text_window().expect("scroll text window");
    assert_eq!(window.title, "Scroll");
    assert_eq!(window.lines, vec!["First line", "Second line"]);
}

// Round 0 audit B1. Reference: `ElementScrollTouch` runs `OopExecute` while the
// scroll still exists; `TextWindowSelect` blocks inside it, and a chosen link is
// sent to the scroll itself (`SRC/OOP.PAS:843-849`). The scroll is removed only
// after `OopExecute` returns (`SRC/ELEMENTS.PAS:1035-1039`). The port removes the
// scroll before the window closes (`src/engine/mod.rs:4686-4691`), so
// `send_text_window_link` targets the stat that shifted into the scroll's index.
// A later object with the same label exposes the misrouting.
#[test]
fn scroll_hyperlink_runs_the_scroll_label_not_the_shifted_object() {
    let mut board = board_with_player(1, 1);
    let mut scroll = stat(2, 1, 1, 0, 0);
    scroll.data = b"Pick\r!a;A\r#END\r:a\r#give gems 5\rGot it\r#END\r".to_vec();
    set_tile(&mut board, 2, 1, E_SCROLL, 0x0E);
    board.stats.push(scroll);
    add_object(
        &mut board,
        5,
        5,
        "@Other\r:a\r#give health 1\rWrong object\r#END\r",
    );
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert!(engine.text_window().is_some());

    assert!(engine.send_text_window_link("a"));
    assert_eq!(engine.info().health, 100);
    assert!(
        !engine
            .messages()
            .iter()
            .any(|message| message == "Wrong object")
    );
    assert_eq!(engine.info().gems, 5);
    assert!(engine.messages().iter().any(|message| message == "Got it"));
}

// Round 0 audit B2. Reference: `OopExecute` shows the window before applying a
// pending `replaceStat`; a successful self-link does `goto StartParsing`, which
// resets `replaceStat := false` (`SRC/OOP.PAS:545-552`, `843-860`). An NPC that
// runs `#DIE` after its text is therefore still alive while the player chooses,
// and a self-link cancels the pending death. The port applies the removal before
// the window closes (`src/oop/interpreter.rs:1309-1331`).
#[test]
fn self_link_cancels_a_pending_die_before_the_window_closes() {
    let mut board = board_with_player(1, 1);
    add_object(
        &mut board,
        5,
        5,
        "@Talker\rHello\r!yes;Yes\r#die\r:yes\rThanks\r#end\r",
    );
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("object tick");
    assert!(engine.text_window().is_some());
    assert_eq!(
        engine.board().stats.len(),
        2,
        "DOS keeps the object while the window is open"
    );

    assert!(engine.send_text_window_link("yes"));
    assert!(engine.messages().iter().any(|message| message == "Thanks"));
    assert!(
        engine
            .board()
            .stats
            .iter()
            .any(|stat| stat.data.starts_with(b"@Talker")),
        "the self-link cancels the pending #DIE"
    );
    // The single-line "Thanks" message adds the `(0, 0)` message-timer stat.
    assert_eq!(engine.board().stats.len(), 3);
}

// Round 0 audit B4. Reference: `OopError` displays `ERR: ...`, queues the cue,
// and sets `DataPos := -1` but returns normally (`SRC/OOP.PAS:40-47`). The
// instruction loop still falls through to the text-window/message block
// (`SRC/OOP.PAS:831-853`), so text read before the bad command is shown; a
// one-line message overwrites the ERR line. `ElementObjectTick` then applies the
// step (`SRC/ELEMENTS.PAS:940-945`). The port's `?` error returns discard the
// accumulated `text_lines` (`src/oop/interpreter.rs:863`, `944`, `998`, `1005`,
// `1021`, `1102`, `1233`), skip the message, and skip the step
// (`src/engine/mod.rs:6037`).
#[test]
fn oop_error_after_text_still_shows_the_message_and_applies_the_step() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "@Typo\r#walk e\rHello there\r#jum\r");
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("object tick");
    assert_eq!(
        engine.messages().last().map(String::as_str),
        Some("Hello there"),
        "the one-line message overwrites the ERR line"
    );
    assert_eq!(
        engine.board().info.message.as_bytes(),
        b"Hello there".as_slice(),
        "Board.Info.Message holds the visible line"
    );
    assert_eq!(
        (engine.objects[1].x, engine.objects[1].y),
        (6, 5),
        "the step still applies after the error"
    );
}

// Round 0 audit B4 rework. `OopError` sets `DataPos := -1`, which is the
// `var position` alias (`SRC/OOP.PAS:40-47`). After the bad command,
// `OopSkipLine` reads `#0` at -1 (`:812-813`, `49-59`), the next
// `ReadInstruction` reads `#0` and sets `endOfProgram` (`:817-818`), and the
// loop ends (`:823`). No line after the bad command runs: `#SET AFTER` and
// `Later` are never reached. Text read before the error is still shown as the
// one-line message (`:847-849`), and the position stays -1 (`:828-829`).
#[test]
fn oop_bad_command_stops_the_program() {
    let mut board = board_with_player(1, 1);
    add_object(
        &mut board,
        5,
        5,
        "@Typo\rHello\r#bogus\r#set after\rLater\r",
    );
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("object tick");
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "ERR: Bad command BOGUS"),
        "the error is displayed"
    );
    assert!(!engine.flag_set("AFTER"), "no line after the error runs");
    assert_eq!(
        engine.messages().last().map(String::as_str),
        Some("Hello"),
        "only the text before the error is shown"
    );
    assert_eq!(engine.objects[1].position, -1);

    engine.tick_stat(1).expect("second object tick");
    assert!(!engine.flag_set("AFTER"), "the object stays stopped");
}

// Round 0 audit B4 rework, remaining paths. Every failing direction or tile
// parse calls `OopError`, which sets `DataPos := -1` (`SRC/OOP.PAS:40-47`)
// and returns; `OopReadDirection` leaves zero deltas (`:170-184`). Each
// command then runs with those values on the object's own tile, where push
// and shoot do nothing (`ELEMENTS.PAS:894-918`, `GAME.PAS` `BoardShoot`), and
// its next read at -1 sees `#0`, so the loop ends (`:812-818`). No later line
// runs, the text read before the error is still shown (`:847-849`), and
// `ElementObjectTick` still applies the step (`ELEMENTS.PAS:938-945`). `#IF
// ANY` with a bad kind searches an uninitialized tile, but both results stop.
#[test]
fn oop_bad_direction_and_tile_errors_stop_the_program() {
    for (command, error) in [
        ("#go x", "ERR: Bad direction"),
        ("#go cw x", "ERR: Bad direction"),
        ("#try x", "ERR: Bad direction"),
        ("#shoot x", "ERR: Bad direction"),
        ("#throwstar x", "ERR: Bad direction"),
        ("#if blocked x then set after", "ERR: Bad direction"),
        ("#if not blocked x then set after", "ERR: Bad direction"),
        ("#if any notatile then set after", "ERR: Bad object kind"),
        ("#become notatile", "ERR: Bad #BECOME"),
    ] {
        let mut board = board_with_player(1, 1);
        add_object(
            &mut board,
            5,
            5,
            &format!("@T\r#walk e\rHello\r{command}\r#set after\rLater\r"),
        );
        let mut engine = Engine::from_board(board, world_info());
        // The one-line message adds the `(0, 0)` message-timer stat; count
        // the others so a spawned bullet or star would show.
        let board_stats = |engine: &Engine| {
            engine
                .board()
                .stats
                .iter()
                .filter(|stat| (stat.x, stat.y) != (0, 0))
                .count()
        };
        let stats = board_stats(&engine);

        engine.tick_stat(1).expect("object tick");
        assert!(
            engine.messages().iter().any(|message| message == error),
            "{command}: expected {error:?}, got {:?}",
            engine.messages()
        );
        assert!(!engine.flag_set("AFTER"), "{command}: a later line ran");
        assert_eq!(
            engine.messages().last().map(String::as_str),
            Some("Hello"),
            "{command}: the text before the error is shown"
        );
        assert_eq!(engine.objects[1].position, -1, "{command}");
        assert_eq!(
            (engine.objects[1].x, engine.objects[1].y),
            (6, 5),
            "{command}: the step still applies"
        );
        assert_eq!(board_stats(&engine), stats, "{command}: nothing spawned");
    }
}

// Round 0 audit B5. Reference: `/` sets `repeatInsNextTick` before parsing the
// direction (`SRC/OOP.PAS:571-575`). A bad direction calls `OopError`, which
// sets `DataPos := -1` (`:40-47`, `595-596`). The `/`/`?` branch has no
// trailing `OopSkipLine`, so `OopChar` is still the `#13` that ended the word
// (`:61-79`). For `/`, `repeatInsNextTick` ends the loop (`:823`), `:825-826`
// rewinds to `lastPosition`, and `:828-829` does not fire, so the line errors
// again every tick. For `?`, the loop continues, `ReadInstruction` reads `#0`
// at -1 (`:817-818`), and the object stops. A `/` word that ends at the end of
// the data leaves `OopChar = #0`, so that object stops too.
#[test]
fn bad_slash_direction_errors_every_tick_and_question_mark_stops() {
    let count = |engine: &Engine| {
        engine
            .messages()
            .iter()
            .filter(|message| message.as_str() == "ERR: Bad direction")
            .count()
    };

    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "/baddir\r#set after\r");
    let mut engine = Engine::from_board(board, world_info());
    engine.tick_stat(1).expect("first object tick");
    assert_eq!(count(&engine), 1);
    assert_eq!(engine.objects[1].position, 0, "the / line rewinds");
    engine.tick_stat(1).expect("second object tick");
    assert_eq!(count(&engine), 2, "DOS repeats the bad / line every tick");
    assert!(!engine.flag_set("AFTER"));

    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "?baddir\r#set after\r");
    let mut engine = Engine::from_board(board, world_info());
    engine.tick_stat(1).expect("first object tick");
    engine.tick_stat(1).expect("second object tick");
    assert_eq!(count(&engine), 1, "a bad ? direction stops the object");
    assert_eq!(engine.objects[1].position, -1);
    assert!(!engine.flag_set("AFTER"));

    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "/baddir");
    let mut engine = Engine::from_board(board, world_info());
    engine.tick_stat(1).expect("first object tick");
    engine.tick_stat(1).expect("second object tick");
    assert_eq!(count(&engine), 1, "OopChar = #0 at the end of the data");
    assert_eq!(engine.objects[1].position, -1);
}

// Round 0 audit B3. Reference: `ElementObjectTick` applies the step once after
// `OopExecute` returns (`SRC/ELEMENTS.PAS:936-945`), and a self-link continues
// inside that same `OopExecute` call. The port applies the step after the first
// pass (`src/engine/mod.rs:5885`) and again in `run_link_continuation`
// (`:5038-5049`), so the object jumps two cells instead of one.
#[test]
fn self_link_applies_the_object_step_only_once() {
    let mut board = board_with_player(1, 1);
    add_object(
        &mut board,
        5,
        5,
        "@Walker\r#walk e\rHello\r!yes;Yes\r#end\r:yes\rThanks\r#end\r",
    );
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("object tick");
    assert!(engine.text_window().is_some());

    assert!(engine.send_text_window_link("yes"));
    assert!(engine.messages().iter().any(|message| message == "Thanks"));
    assert_eq!(
        (engine.objects[1].x, engine.objects[1].y),
        (6, 5),
        "the step applies once after the whole OopExecute, including the link"
    );
}

// Reference: `ElementScrollTouch` (`SRC/ELEMENTS.PAS:1021-1040`, R13-H2) calls
// `OopExecute` and removes the scroll at its original `(x, y)` without ever
// running `ElementObjectTick`'s `apply_object_step` (`936-945`). A scroll with
// `#WALK E` and a `!link` must stay at `(x, y)` and be removed on close.
#[test]
fn walking_scroll_self_hyperlink_never_steps_and_is_removed() {
    use zzt_port::world::Stat;
    let mut board = board_with_player(4, 5);
    set_tile(&mut board, 5, 5, E_SCROLL, 0x0F);
    board.stats.push(Stat {
        x: 5,
        y: 5,
        step_x: 0,
        step_y: 0,
        cycle: 1,
        p1: 0,
        p2: 0,
        p3: 0,
        follower: -1,
        leader: -1,
        under: Tile::default(),
        data_pointer: [0; 4],
        data_pos: 0,
        data: b"#walk e\rHello\r!go;Go\r#end\r:go\r#set DONE\r#end\r".to_vec(),
        shared_from: None,
        unk1: [0; 4],
        unk2: [0; 4],
    });
    let mut engine = Engine::from_board(board, world_info());

    engine.move_player(1, 0);
    assert!(engine.text_window().is_some());
    assert!(engine.send_text_window_link("go"));
    assert!(engine.flag_set("DONE"));
    assert_eq!(
        engine.tile(5, 5).map(|t| t.element),
        Some(E_EMPTY),
        "scroll must be removed at (5, 5)"
    );
    assert_eq!(
        engine.tile(6, 5).map(|t| t.element),
        Some(E_EMPTY),
        "scroll self-link must never step onto (6, 5) (R13-H2)"
    );
    assert_eq!(engine.board().stats.len(), 1);
}

// Reference: `sync_stats` must preserve full raw `u8` `P2` on Stars and
// Objects and persist OOP mutations (`#WALK`, `#CYCLE`, `#LOCK`) on shifted
// non-object stats even when `stat.data` is empty (`SRC/OOP.PAS:508, 725-728`,
// R13-H3).
#[test]
fn sync_stats_preserves_full_p2_and_non_object_oop_mutations() {
    use zzt_port::engine::{E_LION, E_STAR};
    use zzt_port::world::Stat;

    // 1. Program-bearing Star (`P2 = 100`) survives multiple ticks without
    //    `sync_stats` crushing `P2` to `1`!
    let mut board = board_with_player(1, 1);
    set_tile(&mut board, 10, 10, E_STAR, 0x0E);
    board.stats.push(Stat {
        x: 10,
        y: 10,
        step_x: 0,
        step_y: 0,
        cycle: 1,
        p1: 0,
        p2: 100,
        p3: 0,
        follower: -1,
        leader: -1,
        under: Tile::default(),
        data_pointer: [0; 4],
        data_pos: 0,
        data: b"@Star\r#end\r".to_vec(),
        shared_from: None,
        unk1: [0; 4],
        unk2: [0; 4],
    });
    // 2. `E_OBJECT` authored with `P2 = 42` preserves `P2 = 42`.
    let obj_id = add_object(&mut board, 20, 10, "@Locked\r#end\r");
    board.stats[obj_id].p2 = 42;

    let mut engine = Engine::from_board(board, world_info());
    engine.tick().expect("tick 1");
    engine.tick().expect("tick 2");
    assert_eq!(
        engine.board().stats[1].p2,
        98,
        "Star P2 must decrement from 100, not crush to 1 (R13-H3)"
    );
    assert_eq!(
        engine.board().stats[2].p2,
        42,
        "Object P2 = 42 must not crush to 1 (R13-H3)"
    );

    // 3. Shifted non-object Lion with empty `data` retains OOP mutations
    //    (e.g. `data_pos = -1` after `#change bear empty` shifts Lion into
    //    `stat_id = 2`, `R13-H3`).
    let mut board2 = board_with_player(1, 1);
    set_tile(&mut board2, 5, 5, zzt_port::engine::E_BEAR, 0x06);
    board2.stats.push(Stat {
        x: 5,
        y: 5,
        step_x: 0,
        step_y: 0,
        cycle: 0,
        p1: 0,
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
    });
    let switch_id = add_object(&mut board2, 10, 5, "@Switch\r#change bear empty\r#end\r");
    board2.stats[switch_id].cycle = 1;
    set_tile(&mut board2, 15, 5, E_LION, 0x0C);
    board2.stats.push(Stat {
        x: 15,
        y: 5,
        step_x: 0,
        step_y: 0,
        cycle: 2,
        p1: 0,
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
    });
    let mut engine2 = Engine::from_board(board2, world_info());
    engine2.tick().expect("shifted lion tick");
    assert_eq!(
        engine2.board().stats[2].data_pos,
        -1,
        "shifted non-object with empty data must persist data_pos = -1 (R13-H3)"
    );
}

#[test]
fn change_bad_second_tile_applies_stat_shifts_before_title_and_position_r13_m3b() {
    // Reference `SRC/OOP.PAS:757-771`, `812-841`: when `#CHANGE LION BAD`
    // destroys stat 1 (Lion), stat 3 (`@Next`) shifts into slot 2 before the
    // trailing skip, `DataPos := -1`, and `@` window title read (R13-M3b).
    use zzt_port::engine::E_LION;
    use zzt_port::world::Stat;
    let mut board = board_with_player(1, 1);
    set_tile(&mut board, 5, 5, E_LION, 0x0C);
    board.stats.push(Stat {
        x: 5,
        y: 5,
        step_x: 0,
        step_y: 0,
        cycle: 0,
        p1: 0,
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
    });
    let obj_id = add_object(&mut board, 10, 5, "L1\rL2\r#CHANGE LION BAD\r");
    board.stats[obj_id].cycle = 1;
    let next_id = add_object(&mut board, 15, 5, "@Next");
    board.stats[next_id].cycle = 0;

    let mut engine = Engine::from_board(board, world_info());
    engine.tick().expect("tick");

    let window = engine.text_window().expect("text window should open");
    assert_eq!(
        window.title, "Next",
        "window title must come from shifted stat 2 (`@Next`), not old stat 2 (R13-M3b)"
    );
    assert_eq!(
        engine.board().stats[2].data_pos,
        -1,
        "shifted stat 2 (`@Next`) must receive `data_pos = -1` (R13-M3b)"
    );
    assert_eq!(
        engine.board().stats[1].data_pos,
        -1,
        "old stat 2 (now at index 1) already received `data_pos = -1` in OopError"
    );
}

#[test]
fn take_wraps_negative_counter_underflow_in_16_bit_signed_r13_l2() {
    // Reference `SRC/OOP.PAS:680-687`: 16-bit signed `integer` subtraction
    // wraps underflow past -32768 back to positive (`(-30000) - 5000 = +30536 >= 0`)
    // and succeeds without running the inline fallback (R13-L2).
    let mut board = board_with_player(1, 1);
    let obj = add_object(
        &mut board,
        5,
        5,
        "#TAKE SCORE 5000 FAIL\r#END\r:FAIL\r#SET HIT\r",
    );
    board.stats[obj].cycle = 1;
    let mut info = world_info();
    info.score = -30000;

    let mut engine = Engine::from_board(board, info);
    engine.tick().expect("tick");

    assert_eq!(engine.info().score, 30536);
    assert!(
        !engine.flag_set("HIT"),
        "`#TAKE` wrap past -32768 must succeed and not jump to `:FAIL` (R13-L2)"
    );
}

#[test]
fn display_message_empty_preserves_board_info_message_bytes_r13_l7b() {
    // Reference `SRC/GAME.PAS:1151-1160`: `DisplayMessage(0, '')` removes the
    // `(0, 0)` timer and redraws the border, leaving `Board.Info.Message`
    // bytes intact (R13-L7b).
    let mut board = board_with_player(1, 1);
    let obj = add_object(&mut board, 5, 5, "Keep me!\r");
    board.stats[obj].cycle = 1;

    let mut engine = Engine::from_board(board, world_info());
    engine.tick().expect("message tick");
    assert!(engine.has_message_timer());
    assert_eq!(engine.board().info.message.as_bytes(), b"Keep me!");

    // `enter_monitor` runs `DisplayMessage(0, '')` (`SRC/GAME.PAS:1503-1506`).
    engine.enter_monitor();
    assert!(!engine.has_message_timer());
    assert!(engine.message_state().is_none());
    assert_eq!(
        engine.board().info.message.as_bytes(),
        b"Keep me!",
        "`DisplayMessage(0, '')` must leave `Board.Info.Message` untouched (R13-L7b)"
    );
}

#[test]
fn change_stale_arg_tile2_carries_across_link_continuation_r13_u1() {
    // Reference `SRC/OOP.PAS:539`, `760-771`, `847-849`: a hyperlink `goto
    // StartParsing` stays in the same `OopExecute` stack frame, so a failed
    // second `#CHANGE` tile after the link reuses the `argTile2` set before
    // the window opened (R13-U1).
    let mut board = board_with_player(1, 1);
    set_tile(&mut board, 5, 5, zzt_port::engine::E_GEM, 0x0A);
    set_tile(&mut board, 6, 5, zzt_port::engine::E_TORCH, 0x06);
    let obj = add_object(
        &mut board,
        10,
        5,
        "#CHANGE GEM BULLET\rLine 1\r!go;Go\r#END\r:GO\r#CHANGE TORCH BADTILE\r",
    );
    board.stats[obj].cycle = 1;

    let mut engine = Engine::from_board(board, world_info());
    engine.tick().expect("tick 1 opens window");
    assert_eq!(
        engine.board().tiles[4][4].element,
        zzt_port::engine::E_BULLET
    );
    assert!(engine.text_window().is_some());
    assert!(engine.send_text_window_link("GO"));

    assert_eq!(
        engine.board().tiles[4][5].element,
        zzt_port::engine::E_BULLET,
        "failed `#CHANGE` in link continuation must reuse pre-window `argTile2` (R13-U1)"
    );
}

#[test]
fn one_line_oop_message_with_0xff_round_trips_through_sav_r11_13() {
    // Reference `SRC/GAME.PAS:1159`, IBM CP437 `0xFF = U+00A0` (R11-13):
    // a 1-line OOP message containing raw byte `0xFF` stores `0xFF` verbatim
    // in `Board.Info.Message` and round-trips through `.SAV` as `0xFF`.
    let mut board = board_with_player(1, 1);
    let mut obj_stat = zzt_port::world::Stat {
        x: 5,
        y: 5,
        step_x: 0,
        step_y: 0,
        cycle: 1,
        p1: 0,
        p2: 0,
        p3: 0,
        follower: -1,
        leader: -1,
        under: Tile::default(),
        data_pointer: [0; 4],
        data_pos: 0,
        data: vec![b'H', b'i', 0xFF, b'!', b'\r'],
        shared_from: None,
        unk1: [0; 4],
        unk2: [0; 4],
    };
    obj_stat.cycle = 1;
    set_tile(&mut board, 5, 5, zzt_port::engine::E_OBJECT, 0x0F);
    board.stats.push(obj_stat);

    let mut engine = Engine::from_board(board, world_info());
    engine.tick().expect("tick 1");
    assert_eq!(
        engine.board().info.message.as_bytes(),
        &[b'H', b'i', 0xFF, b'!']
    );

    let path = std::env::temp_dir().join(format!("zzt-port-ff-msg-{}.sav", std::process::id()));
    engine.save_game(&path).expect("save .sav");
    let reloaded = Engine::load_game(&path).expect("reload .sav");
    let _ = std::fs::remove_file(&path);
    assert_eq!(
        reloaded.board().info.message.as_bytes(),
        &[b'H', b'i', 0xFF, b'!'],
        "byte 0xFF in Board.Info.Message must survive .SAV round-trip verbatim (R11-13)"
    );
}
