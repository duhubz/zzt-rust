//! Focused base-screen write tests for the Phase 2 sidebar/message audit
//! (ADR 0062).
//!
//! Each test pins a reference `GameUpdateSidebar`/`DisplayMessage`/
//! `ElementMessageTimerTick`/monitor write to the screen event the engine
//! records at that site. Expectations are literal glyph/attribute pairs from
//! the reference tables.

use super::*;
use crate::tui::render::ScreenBuffer;

/// Applies the engine's pending screen writes to a fresh buffer and returns it.
fn drain(engine: &mut Engine) -> ScreenBuffer {
    let mut screen = ScreenBuffer::new();
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
    screen
}

fn sidebar_cell(screen: &ScreenBuffer, row: u8, column: u8) -> CellAppearance {
    screen
        .cell((BOARD_WIDTH + usize::from(column)) as u16, u16::from(row))
        .expect("sidebar cell")
}

fn sidebar_text(screen: &ScreenBuffer, row: u8, column: u8, len: usize) -> Vec<char> {
    (0..len)
        .map(|offset| {
            crate::cp437::cp437_char(sidebar_cell(screen, row, column + offset as u8).glyph)
        })
        .collect()
}

fn row_text(screen: &ScreenBuffer, row: u8, start: u8, len: usize) -> Vec<char> {
    (0..len)
        .map(|offset| {
            crate::cp437::cp437_char(
                screen
                    .cell(start as u16 + offset as u16, u16::from(row))
                    .expect("screen cell")
                    .glyph,
            )
        })
        .collect()
}

// Reference: `DamageStat(0)` subtracts ten health and calls `GameUpdateSidebar`
// (`SRC/GAME.PAS:1169-1172`), which writes `World.Info.Health` at `(72, 7)`
// (`SRC/GAME.PAS:1105-1109`).
#[test]
fn damage_records_the_live_health_row() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    engine.state.record_sidebar();
    let screen = drain(&mut engine);
    assert_eq!(sidebar_text(&screen, 7, 12, 4), ['1', '0', '0', ' ']);

    engine.state.damage_player();
    let screen = drain(&mut engine);
    assert_eq!(sidebar_text(&screen, 7, 12, 3), ['9', '0', ' ']);
    assert_eq!(sidebar_cell(&screen, 7, 12).attribute, 0x1E);
}

// Reference: `#ENDGAME` zeroes `World.Info.Health` without calling
// `GameUpdateSidebar` (`SRC/OOP.PAS:695-697`), so the sidebar keeps the
// pre-death health until the next sidebar write (DIV-160, generalized by the
// buffer in ADR 0062).
#[test]
fn end_game_keeps_the_pre_death_health_until_a_sidebar_write() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    engine.state.record_sidebar();
    let mut screen = drain(&mut engine);
    assert_eq!(sidebar_text(&screen, 7, 12, 4), ['1', '0', '0', ' ']);

    engine.state.end_game();
    // No sidebar write is recorded by `#ENDGAME`.
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
    assert_eq!(
        sidebar_text(&screen, 7, 12, 4),
        ['1', '0', '0', ' '],
        "the buffer keeps the stale pre-death health"
    );
    assert_eq!(engine.info().health, 0);

    engine.state.record_sidebar();
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
    // `GameUpdateSidebar` writes only `Str(Health) + ' '` at `(72, 7)`
    // (`SRC/GAME.PAS:1105-1109`), so the two trailing cells keep the initial
    // `"100 "` glyphs and their `$1E` attribute. The stale trailing cells are
    // part of the reference incremental write (ADR 0062).
    assert_eq!(sidebar_text(&screen, 7, 12, 4), ['0', ' ', '0', ' ']);
    assert_eq!(sidebar_cell(&screen, 7, 15).attribute, 0x1E);
}

// Reference: `#GIVE AMMO 5` updates the counter and calls `GameUpdateSidebar`
// (`SRC/OOP.PAS:655-691`), which writes the ammo row at `(72, 8)` with a
// trailing two-cell pad (`SRC/GAME.PAS:1110-1111`).
#[test]
fn give_records_the_updated_ammo_row() {
    let mut engine = Engine::from_board(board_with_object("#GIVE AMMO 5\r#END\r"), empty_info());

    engine.tick_stat(1).expect("object tick");

    let screen = drain(&mut engine);
    assert_eq!(sidebar_text(&screen, 8, 12, 4), ['5', ' ', ' ', ' ']);
    assert_eq!(sidebar_cell(&screen, 8, 12).attribute, 0x1E);
}

// Reference: `GameUpdateSidebar` writes each held key at `(71 + i, 12)` with
// `$18 + i`, and a `$1F` space in every unheld slot (`SRC/GAME.PAS:1130-1134`).
#[test]
fn keys_row_records_the_held_key_attributes() {
    let mut info = empty_info();
    info.keys = [true, false, true, false, false, false, false];
    let mut engine = Engine::from_board(board_with_player(), info);
    engine.state.record_sidebar();

    let screen = drain(&mut engine);
    // Reference slot 1 (local column 12) and slot 3 (local column 14).
    assert_eq!(sidebar_cell(&screen, 12, 12).attribute, 0x19);
    assert_eq!(sidebar_cell(&screen, 12, 12).glyph, 12);
    assert_eq!(sidebar_cell(&screen, 12, 14).attribute, 0x1B);
    assert_eq!(sidebar_cell(&screen, 12, 14).glyph, 12);
    // An unheld slot keeps the `$1F` blank.
    assert_eq!(sidebar_cell(&screen, 12, 13).attribute, 0x1F);
    assert_eq!(sidebar_cell(&screen, 12, 13).glyph, b' ');
}

// Reference: the torch gauge writes `#177` for each filled cell and `#176` for
// each empty one at `(73 + i, 9)` with `$16` (`SRC/GAME.PAS:1119-1128`). A zero
// count writes four spaces.
#[test]
fn torch_gauge_records_the_reference_fill() {
    let mut info = empty_info();
    info.torch_ticks = TORCH_DURATION;
    let mut engine = Engine::from_board(board_with_player(), info);
    engine.state.record_sidebar();
    let screen = drain(&mut engine);
    for column in 15..19 {
        assert_eq!(sidebar_cell(&screen, 9, column).glyph, 177);
        assert_eq!(sidebar_cell(&screen, 9, column).attribute, 0x16);
    }

    engine.state.info.torch_ticks = 0;
    engine.state.record_sidebar();
    let screen = drain(&mut engine);
    for column in 15..19 {
        assert_eq!(sidebar_cell(&screen, 9, column).glyph, b' ');
        assert_eq!(sidebar_cell(&screen, 9, column).attribute, 0x16);
    }
}

// Reference: `ElementMessageTimerTick` writes `' '+Message+' '` at
// `(60-Length(Message)) div 2, 24` with `9 + (P2 mod 7)`
// (`SRC/ELEMENTS.PAS:67`), then `BoardDrawBorder` clears it on expiry
// (`69-73`).
#[test]
fn message_timer_records_the_centered_line_and_clears_it() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    engine.state.display_message(200, "Hello");
    // `DisplayMessage` adds the timer but does not draw the line
    // (`SRC/GAME.PAS:1149-1160`).
    assert!(
        drain(&mut engine)
            .cell(27, 24)
            .is_none_or(|cell| cell == CellAppearance::blank())
    );

    engine.state.tick_message_timer();
    let screen = drain(&mut engine);
    // `(60 - 5) div 2` is 27; `P2` is 22, so `9 + (22 mod 7)` is `$0A`.
    assert_eq!(
        row_text(&screen, 24, 27, 7),
        [' ', 'H', 'e', 'l', 'l', 'o', ' ']
    );
    assert_eq!(screen.cell(27, 24).expect("message cell").attribute, 0x0A);

    // Expiry: `P2` reaches 1, the timer is removed, and `BoardDrawBorder`
    // overwrites row 24 with the board's bottom border.
    let timer = engine.state.stat_at(0, 0).expect("timer");
    engine.state.board.stats[timer].p2 = 1;
    engine.state.tick_message_timer();
    let screen = drain(&mut engine);
    assert_eq!(
        screen.cell(27, 24).expect("border cell"),
        CellAppearance::blank()
    );
    assert!(engine.message_state().is_none());
}

// Reference: `DisplayMessage(0, '')` removes the timer and calls
// `BoardDrawBorder` (`SRC/GAME.PAS:1151-1154`), which overwrites the game-over
// line on screen row 24 (DIV-159).
#[test]
fn game_over_border_clears_the_message_row() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    engine
        .state
        .display_message(32000, " Game over  -  Press ESCAPE");
    engine.state.tick_message_timer();
    let screen = drain(&mut engine);
    // The message is 27 bytes, so `(60 - 27) div 2` is 16; the timer writes a
    // leading space, putting `G` at 18.
    assert_eq!(
        crate::cp437::cp437_char(screen.cell(18, 24).expect("message cell").glyph),
        'G'
    );

    engine.clear_message();
    let screen = drain(&mut engine);
    assert_eq!(
        screen.cell(18, 24).expect("border cell"),
        CellAppearance::blank(),
        "the border clears the game-over line"
    );
}

// Reference: monitor entry clears the message and writes `Pick a command:` at
// `(62, 5)` with `$1B` (`SRC/GAME.PAS:1503-1506`); the monitor loop exit calls
// `SidebarClearLine(5)` (`1600-1601`).
#[test]
fn monitor_entry_and_exit_record_the_prompt_row() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    assert!(engine.enter_monitor());
    let screen = drain(&mut engine);
    assert_eq!(
        sidebar_text(&screen, 5, 2, 15),
        "Pick a command:".chars().collect::<Vec<_>>()
    );
    assert_eq!(sidebar_cell(&screen, 5, 2).attribute, 0x1B);

    engine.suspend_monitor();
    let screen = drain(&mut engine);
    assert_eq!(sidebar_cell(&screen, 5, 0).glyph, 179);
    assert_eq!(sidebar_cell(&screen, 5, 0).attribute, 0x11);
    for column in 1..20 {
        assert_eq!(sidebar_cell(&screen, 5, column).glyph, b' ');
        assert_eq!(sidebar_cell(&screen, 5, column).attribute, 0x11);
    }
}

// Reference: `GameUpdateSidebar` does nothing unless
// `GameStateElement = E_PLAYER` (`SRC/GAME.PAS:1096`). `GameTitleLoop` sets
// `E_MONITOR` before the monitor tick (`1622`) and `E_PLAYER` only when play
// starts (`1679`), so a title-board counter change (`#GIVE`/`#TAKE` at
// `SRC/OOP.PAS:691`, a bullet score at `SRC/ELEMENTS.PAS:354`) must not record
// play-sidebar cells over the monitor sidebar.
#[test]
fn monitor_ticks_do_not_record_play_sidebar_cells() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    assert!(engine.enter_monitor());
    engine.state.clear_screen_events();

    engine.state.record_sidebar();
    assert!(engine.state().screen_events().is_empty());

    // Leaving the monitor restores `E_PLAYER`, so the same write records again.
    assert!(engine.leave_monitor(0));
    engine.state.clear_screen_events();
    engine.state.record_sidebar();
    assert!(!engine.state().screen_events().is_empty());
}

// Reference: `#GIVE SCORE 50` updates the counter and calls
// `GameUpdateSidebar` (`SRC/OOP.PAS:655-691`), which writes the score row at
// `(72, 11)` (`SRC/GAME.PAS:1116-1117`).
#[test]
fn give_records_the_updated_score_row() {
    let mut engine = Engine::from_board(board_with_object("#GIVE SCORE 50\r#END\r"), empty_info());

    engine.tick_stat(1).expect("object tick");

    let screen = drain(&mut engine);
    assert_eq!(sidebar_text(&screen, 11, 12, 4), ['5', '0', ' ', ' ']);
    assert_eq!(sidebar_cell(&screen, 11, 12).attribute, 0x1E);
}

// Reference: `GameDebugPrompt` clears rows 4-5 and calls `GameUpdateSidebar`
// after the command (`SRC/GAME.PAS:1406-1408`), which replaces a stale
// pre-death health with the live value.
#[test]
fn debug_prompt_post_close_records_the_sidebar_refresh() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    engine.state.record_sidebar();
    let mut screen = drain(&mut engine);
    assert_eq!(sidebar_text(&screen, 7, 12, 4), ['1', '0', '0', ' ']);

    engine.state.end_game();
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
    assert_eq!(sidebar_text(&screen, 7, 12, 4), ['1', '0', '0', ' ']);

    engine.debug_command("");
    let events = engine.state().screen_events();
    assert!(events.len() > 2 * SIDEBAR_WIDTH);
    // `SidebarClearLine(4)` then `SidebarClearLine(5)` precede the refresh
    // (`SRC/GAME.PAS:1406-1408`).
    for event in &events[..SIDEBAR_WIDTH] {
        assert_eq!(event.y, 4);
        assert_eq!(event.appearance.attribute, 0x11);
    }
    for event in &events[SIDEBAR_WIDTH..2 * SIDEBAR_WIDTH] {
        assert_eq!(event.y, 5);
        assert_eq!(event.appearance.attribute, 0x11);
    }
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
    // `GameUpdateSidebar` writes only the value at `(72, 7)`, so the trailing
    // cells keep the initial `"100 "` glyphs (ADR 0062).
    assert_eq!(sidebar_text(&screen, 7, 12, 4), ['0', ' ', '0', ' ']);
}

// Reference: the `T` branch calls `GameUpdateSidebar` after spending a torch
// (`SRC/ELEMENTS.PAS:1409-1416`), which writes live health (clamped to zero)
// and replaces the stale pre-death value left by `#ENDGAME`
// (`SRC/GAME.PAS:1091-1106`, `SRC/OOP.PAS:695-697`).
#[test]
fn torch_use_after_endgame_records_live_health() {
    let mut board = board_with_player();
    board.info.is_dark = true;
    let mut info = empty_info();
    info.torches = 1;
    let mut engine = Engine::from_board(board, info);
    engine.state.record_sidebar();
    let mut screen = drain(&mut engine);
    assert_eq!(sidebar_text(&screen, 7, 12, 4), ['1', '0', '0', ' ']);

    engine.state.end_game();
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
    assert_eq!(sidebar_text(&screen, 7, 12, 4), ['1', '0', '0', ' ']);

    assert!(engine.use_torch());
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
    assert_eq!(
        sidebar_text(&screen, 7, 12, 4),
        ['0', ' ', '0', ' '],
        "the T-branch sidebar refresh writes live health; the trailing cells keep the old value"
    );
}

// Reference: `GameUpdateSidebar` writes `Be quiet`/`Be noisy` at `(65, 15)`
// based on the process-global `SoundEnabled` (`SRC/GAME.PAS:1137-1140`).
#[test]
fn sidebar_records_the_sound_toggle_row() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    engine.state.record_sidebar();
    let screen = drain(&mut engine);
    assert_eq!(
        sidebar_text(&screen, 15, 5, 9),
        " Be quiet".chars().collect::<Vec<_>>()
    );

    engine.set_sound_enabled(false);
    engine.state.record_sidebar();
    let screen = drain(&mut engine);
    assert_eq!(
        sidebar_text(&screen, 15, 5, 9),
        " Be noisy".chars().collect::<Vec<_>>()
    );
}

// Reference: `TransitionDrawToFill` writes every `TransitionTable` cell with
// the given character and color (`SRC/GAME.PAS:358-364`); the table covers
// every board cell (`125-145`).
#[test]
fn transition_fill_records_every_board_cell() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    engine.state.clear_screen_events();
    engine.state.record_transition_fill(219, 0x05);

    let screen = drain(&mut engine);
    for y in 0..BOARD_HEIGHT as u16 {
        for x in 0..BOARD_WIDTH as u16 {
            let cell = screen.cell(x, y).expect("board cell");
            assert_eq!(cell.glyph, 219);
            assert_eq!(cell.attribute, 0x05);
        }
    }
    // The fill covers the board only; the sidebar keeps its blank initial cell.
    assert_eq!(
        screen.cell(BOARD_WIDTH as u16, 0).expect("sidebar cell"),
        CellAppearance::blank()
    );
}

// Reference: `TransitionDrawBoardChange` fills the board first
// (`SRC/GAME.PAS:1301-1305`, `358-364`), then `TransitionDrawToBoard` redraws
// the border and every cell (`416-425`). A debug `DARK` toggle calls only
// `TransitionDrawToBoard` (`1396`), so the fill is not part of that path.
#[test]
fn board_change_fill_precedes_the_board_draws() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    engine.state.clear_screen_events();
    engine.state.draw_board_change();

    let events = engine.state.screen_events();
    let fill_len = BOARD_WIDTH * BOARD_HEIGHT;
    assert!(events.len() > fill_len);
    for event in &events[..fill_len] {
        assert_eq!(event.appearance.glyph, 219);
        assert_eq!(event.appearance.attribute, 0x05);
        assert!(usize::from(event.x) < BOARD_WIDTH);
        assert!(usize::from(event.y) < BOARD_HEIGHT);
    }

    // The following board draws overwrite the fill with the live appearance.
    let mut screen = ScreenBuffer::new();
    for event in events {
        screen.apply(*event);
    }
    // `board_with_player` has the player at (1, 1) and every other tile empty,
    // so the final board is the player glyph over a blank board.
    assert_eq!(
        screen.cell(0, 0),
        Some(CellAppearance {
            glyph: 2,
            attribute: 0x1F,
            text: false,
            text_white: false,
        })
    );
    assert_eq!(screen.cell(1, 1), Some(CellAppearance::blank()));
    assert_eq!(screen.cell(59, 24), Some(CellAppearance::blank()));
}

// Reference: `GameWorldLoad` runs `TransitionDrawToFill(#219, $44)` after a
// successful `WorldLoad` (`SRC/GAME.PAS:867`).
#[test]
fn world_load_fill_uses_the_reference_character_and_color() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    engine.state.clear_screen_events();
    engine.record_world_load_fill();

    let screen = drain(&mut engine);
    for y in 0..BOARD_HEIGHT as u16 {
        for x in 0..BOARD_WIDTH as u16 {
            let cell = screen.cell(x, y).expect("board cell");
            assert_eq!(cell.glyph, 219);
            assert_eq!(cell.attribute, 0x44);
        }
    }
}

// Reference: `SidebarPromptYesNo` clears rows 3-5 at open
// (`SRC/GAME.PAS:611-629`, clears at `613-615`). `SidebarClearLine` writes the
// `$11` border at column 60 and blanks through column 79 (`112-115`).
#[test]
fn yes_no_prompt_open_clears_rows_three_to_five() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    engine.state.clear_screen_events();
    engine.open_sidebar_yes_no_prompt();

    let events = engine.state().screen_events();
    assert_eq!(events.len(), 3 * SIDEBAR_WIDTH);
    for (row_offset, row) in (3..=5).enumerate() {
        for (column, event) in events[row_offset * SIDEBAR_WIDTH..][..SIDEBAR_WIDTH]
            .iter()
            .enumerate()
        {
            assert_eq!(event.y, row);
            assert_eq!(usize::from(event.x), BOARD_WIDTH + column);
            assert_eq!(event.appearance.attribute, 0x11);
            let glyph = if column == 0 { 179 } else { b' ' };
            assert_eq!(event.appearance.glyph, glyph);
        }
    }
}

// Reference: `SidebarPromptString` clears rows 3-5 at open
// (`SRC/GAME.PAS:631-644`, clears at `633-635`).
#[test]
fn string_prompt_open_clears_rows_three_to_five() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    engine.state.clear_screen_events();
    engine.open_sidebar_string_prompt();

    let events = engine.state().screen_events();
    assert_eq!(events.len(), 3 * SIDEBAR_WIDTH);
    for (row_offset, row) in (3..=5).enumerate() {
        for (column, event) in events[row_offset * SIDEBAR_WIDTH..][..SIDEBAR_WIDTH]
            .iter()
            .enumerate()
        {
            assert_eq!(event.y, row);
            assert_eq!(usize::from(event.x), BOARD_WIDTH + column);
            assert_eq!(event.appearance.attribute, 0x11);
            let glyph = if column == 0 { 179 } else { b' ' };
            assert_eq!(event.appearance.glyph, glyph);
        }
    }
}

// Reference: `GameDebugPrompt` clears rows 4-5 at open
// (`SRC/GAME.PAS:1354-1409`, clears at `1361-1362`).
#[test]
fn debug_prompt_open_clears_rows_four_and_five() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    engine.state.clear_screen_events();
    engine.open_sidebar_debug_prompt();

    let events = engine.state().screen_events();
    assert_eq!(events.len(), 2 * SIDEBAR_WIDTH);
    for (row_offset, row) in (4..=5).enumerate() {
        for (column, event) in events[row_offset * SIDEBAR_WIDTH..][..SIDEBAR_WIDTH]
            .iter()
            .enumerate()
        {
            assert_eq!(event.y, row);
            assert_eq!(usize::from(event.x), BOARD_WIDTH + column);
            assert_eq!(event.appearance.attribute, 0x11);
            let glyph = if column == 0 { 179 } else { b' ' };
            assert_eq!(event.appearance.glyph, glyph);
        }
    }
}

// Reference: `SidebarPromptYesNo` clears only row 5 after the key
// (`SRC/GAME.PAS:611-629`, clear at `627`). `SidebarClearLine` writes the `$11`
// border at column 60 and blanks through column 79 (`112-115`).
#[test]
fn yes_no_prompt_close_clears_only_row_five() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    engine.state.clear_screen_events();
    engine.close_sidebar_yes_no_prompt();

    let events = engine.state.screen_events();
    assert_eq!(events.len(), SIDEBAR_WIDTH);
    for (index, event) in events.iter().enumerate() {
        assert_eq!(event.y, 5);
        assert_eq!(usize::from(event.x), BOARD_WIDTH + index);
        assert_eq!(event.appearance.attribute, 0x11);
        let glyph = if index == 0 { 179 } else { b' ' };
        assert_eq!(event.appearance.glyph, glyph);
    }
}

// Reference: `SidebarPromptString` clears rows 3, 4, and 5 after the key
// (`SRC/GAME.PAS:631-644`, clears at `641-643`).
#[test]
fn string_prompt_close_clears_rows_three_to_five() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    engine.state.clear_screen_events();
    engine.close_sidebar_string_prompt();

    let events = engine.state.screen_events();
    assert_eq!(events.len(), 3 * SIDEBAR_WIDTH);
    for (row_offset, row) in (3..=5).enumerate() {
        for (column, event) in events[row_offset * SIDEBAR_WIDTH..][..SIDEBAR_WIDTH]
            .iter()
            .enumerate()
        {
            assert_eq!(event.y, row);
            assert_eq!(usize::from(event.x), BOARD_WIDTH + column);
            assert_eq!(event.appearance.attribute, 0x11);
            let glyph = if column == 0 { 179 } else { b' ' };
            assert_eq!(event.appearance.glyph, glyph);
        }
    }
}
