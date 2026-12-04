//! Phase 3 buffer-behavior tests (ADR 0061, DIV-174).
//!
//! These pin the DOS-style board screen buffer against the reference draw sites:
//! torch residue (`SRC/ELEMENTS.PAS:1459-1464`), the undrawn `$7F` damage flash
//! (`SRC/GAME.PAS:1175`), and the re-enter/paused rectangles
//! (`SRC/GAME.PAS:1183-1190`, `1551-1558`). Expectations are literal glyph and
//! attribute pairs from the reference tables; the live board is consulted only
//! for the documented residue contrast.

use super::*;
use crate::engine::board_cell;
use crate::tui::render::ScreenBuffer;

/// A dark board with stat 0 at `player` and an optional stat-backed `E_PLAYER`
/// clone. `torch_ticks` seeds the shared countdown.
fn dark_engine(player: (u8, u8), clone: Option<(u8, u8)>, torch_ticks: i16) -> Engine {
    let mut board = board_with_player();
    board.info.is_dark = true;
    board.tiles[0][0] = Tile::default();
    board.stats[0].x = player.0;
    board.stats[0].y = player.1;
    board.tiles[(player.1 - 1) as usize][(player.0 - 1) as usize] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    if let Some((clone_x, clone_y)) = clone {
        add_tile_stat(
            &mut board,
            E_PLAYER,
            0x1F,
            clone_x,
            clone_y,
            Tile::default(),
        );
    }
    let mut info = empty_info();
    info.torch_ticks = torch_ticks;
    info.torches = 1;
    Engine::from_board(board, info)
}

fn apply_events(engine: &mut Engine, screen: &mut ScreenBuffer) {
    for event in engine.take_screen_events() {
        screen.apply(event);
    }
}

/// Compares every board cell with the appearance a `BoardDrawTile` would write
/// from live state now. On screen row 24 a visible message overwrites the
/// board's bottom border; the message span is checked by the focused
/// sidebar/message tests and the DOS oracle, while the rest of the row is still
/// compared here (ADR 0062).
fn buffer_matches_live(engine: &Engine, screen: &ScreenBuffer) -> Vec<String> {
    let mut differences = Vec::new();
    let message_span = engine.message_state().map(|(message, _)| {
        let start = BOARD_WIDTH.saturating_sub(message.chars().count()) / 2;
        start..start + message.chars().count() + 2
    });
    for y in 0..BOARD_HEIGHT as i16 {
        for x in 0..BOARD_WIDTH as i16 {
            if y == BOARD_HEIGHT as i16 - 1
                && message_span
                    .as_ref()
                    .is_some_and(|span| span.contains(&(x as usize)))
            {
                continue;
            }
            let Some(cell) = screen.cell(x as u16, y as u16) else {
                differences.push(format!("({x}, {y}): missing buffer cell"));
                continue;
            };
            let live = board_cell(&engine.state, x + 1, y + 1).expect("board cell");
            if cell != live {
                differences.push(format!("({x}, {y}): buffer {cell:?} != live {live:?}"));
            }
        }
    }
    differences
}

// Reference: at torch expiry the ticking player stat calls
// `DrawPlayerSurroundings(X, Y, 0)` (`SRC/ELEMENTS.PAS:1459-1464`). A clone's
// rectangle is centred on the clone, so the lit ellipse around stat 0 keeps its
// previous appearance until a later `BoardDrawTile` touches it (DIV-174).
#[test]
fn clone_torch_expiry_leaves_residue_outside_its_rectangle() {
    let mut engine = dark_engine((30, 12), Some((10, 12)), 2);
    engine.state.tick = 0;
    let mut screen = ScreenBuffer::rebuild(&engine);
    // Stat 0 lights the empty cell above it.
    assert_eq!(
        screen.cell(29, 10),
        Some(CellAppearance {
            glyph: b' ',
            attribute: 0x0F,
            text: false,
            text_white: false,
        })
    );

    engine.tick_with_board_time(0).expect("tick");
    apply_events(&mut engine, &mut screen);

    // Stat 0 drains 2 -> 1; the clone drains 1 -> 0 and draws only its own
    // rectangle, so the cell above stat 0 is stale lit.
    assert_eq!(engine.info().torch_ticks, 0);
    assert_eq!(
        screen.cell(29, 10),
        Some(CellAppearance {
            glyph: b' ',
            attribute: 0x0F,
            text: false,
            text_white: false,
        }),
        "the lit cell above stat 0 is residue"
    );
    let live = board_cell(&engine.state, 30, 11).expect("live cell");
    assert_eq!(
        live,
        CellAppearance {
            glyph: 176,
            attribute: 0x07,
            text: false,
            text_white: false,
        },
        "the live board is dark"
    );

    // The clone's own rectangle was redrawn dark.
    assert_eq!(
        screen.cell(9, 10),
        Some(CellAppearance {
            glyph: 176,
            attribute: 0x07,
            text: false,
            text_white: false,
        })
    );
}

// Reference: when stat 0 expires the torch, its `DrawPlayerSurroundings`
// rectangle covers the lit ellipse around stat 0, so every lit cell is redrawn
// dark and no residue remains (`SRC/ELEMENTS.PAS:1459-1464`).
#[test]
fn stat_zero_torch_expiry_leaves_no_residue() {
    let mut engine = dark_engine((30, 12), Some((10, 12)), 1);
    engine.state.tick = 0;
    let mut screen = ScreenBuffer::rebuild(&engine);

    engine.tick_with_board_time(0).expect("tick");
    apply_events(&mut engine, &mut screen);

    assert_eq!(engine.info().torch_ticks, 0);
    assert!(
        buffer_matches_live(&engine, &screen).is_empty(),
        "{:?}",
        buffer_matches_live(&engine, &screen)
    );
}

// Reference: a clone's `T` branch sets `TorchTicks` and calls
// `DrawPlayerSurroundings(X, Y, 0)` at the clone's position
// (`SRC/ELEMENTS.PAS:1409-1415`). `BoardDrawTile` still measures torch light
// from stat 0 (`SRC/GAME.PAS:371-376`), so the clone rectangle is drawn dark
// while the lit ellipse around stat 0 stays stale dark until a later draw: the
// inverse residue.
#[test]
fn clone_torch_use_draws_only_the_clone_rectangle() {
    let mut engine = dark_engine((30, 12), Some((10, 12)), 0);
    engine.state.tick = 0;
    let mut screen = ScreenBuffer::rebuild(&engine);
    engine.set_tick_input(TickInput {
        key: Some(b'T'),
        ..TickInput::default()
    });

    engine.tick_stat(1).expect("clone tick");
    apply_events(&mut engine, &mut screen);

    // The `T` branch sets `TorchTicks := 200`, then the same tick's end-of-tick
    // countdown decrements it to 199 (`SRC/ELEMENTS.PAS:1409-1415`, `1459-1461`).
    assert_eq!(engine.info().torch_ticks, TORCH_DURATION - 1);
    // The clone rectangle is drawn while the board is still dark there.
    assert_eq!(
        screen.cell(9, 10),
        Some(CellAppearance {
            glyph: 176,
            attribute: 0x07,
            text: false,
            text_white: false,
        })
    );
    // Stat 0's ellipse is lit live but was not drawn.
    assert_eq!(
        screen.cell(29, 10),
        Some(CellAppearance {
            glyph: 176,
            attribute: 0x07,
            text: false,
            text_white: false,
        })
    );
    assert_eq!(
        board_cell(&engine.state, 30, 11).expect("live cell"),
        CellAppearance {
            glyph: b' ',
            attribute: 0x0F,
            text: false,
            text_white: false,
        }
    );
}

// Reference: a later `BoardDrawTile` of a residue cell replaces it with the
// current appearance (`SRC/GAME.PAS:366-399`, ADR 0061).
#[test]
fn a_later_draw_clears_the_torch_residue() {
    let mut engine = dark_engine((30, 12), Some((10, 12)), 2);
    engine.state.tick = 0;
    let mut screen = ScreenBuffer::rebuild(&engine);
    engine.tick_with_board_time(0).expect("tick");
    apply_events(&mut engine, &mut screen);
    assert_eq!(screen.cell(29, 10).expect("residue").glyph, b' ');

    engine.state.record_draw(30, 11);
    apply_events(&mut engine, &mut screen);
    assert_eq!(
        screen.cell(29, 10),
        Some(CellAppearance {
            glyph: 176,
            attribute: 0x07,
            text: false,
            text_white: false,
        })
    );
}

// Reference: `DamageStat(0)` writes `$70 + (ElementDefs[E_PLAYER].Color mod
// $10)` without drawing (`SRC/GAME.PAS:1175`). A top-of-tick draw records
// `$1F`; the undrawn `$7F` mutation keeps the buffer at `$1F` until a later
// draw touches the cell (DIV-152, ADR 0061).
#[test]
fn move_then_damage_keeps_the_last_drawn_player_color() {
    let mut board = board_with_player();
    board.stats[0].x = 2;
    board.stats[0].y = 2;
    board.tiles[0][0] = Tile::default();
    board.tiles[1][1] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    let mut engine = Engine::from_board(board, empty_info());
    let mut screen = ScreenBuffer::rebuild(&engine);

    engine.state.record_draw(2, 2);
    apply_events(&mut engine, &mut screen);
    assert_eq!(screen.cell(1, 1).expect("player").attribute, 0x1F);

    engine.state.damage_player();
    assert_eq!(
        screen.cell(1, 1).expect("player").attribute,
        0x1F,
        "the undrawn damage color is not shown"
    );

    engine.state.record_draw(2, 2);
    apply_events(&mut engine, &mut screen);
    assert_eq!(
        screen.cell(1, 1).expect("player").attribute,
        0x7F,
        "a later draw writes the damaged tile"
    );
}

// Reference: the top of `ElementPlayerTick` redraws stat 0's cell when the
// color/glyph changed (`SRC/ELEMENTS.PAS:1334-1338`); a same-tick damage leaves
// the buffer at the drawn `$1F` until the next draw (DIV-152).
#[test]
fn top_of_tick_player_draw_then_damage_keeps_the_last_drawn_color() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    // Force the top-of-tick branch to draw `$1F`.
    engine.state.board.tiles[0][0].color = 0x0F;
    let mut screen = ScreenBuffer::rebuild(&engine);
    assert_eq!(screen.cell(0, 0).expect("player").attribute, 0x0F);

    engine.state.update_player_color();
    apply_events(&mut engine, &mut screen);
    assert_eq!(screen.cell(0, 0).expect("player").attribute, 0x1F);

    engine.state.damage_player();
    assert_eq!(screen.cell(0, 0).expect("player").attribute, 0x1F);

    engine.state.record_draw(1, 1);
    apply_events(&mut engine, &mut screen);
    assert_eq!(screen.cell(0, 0).expect("player").attribute, 0x7F);
}

// Reference: `DamageStat(0)` re-enter clears the old player cell and draws both
// `DrawPlayerSurroundings` rectangles (`SRC/GAME.PAS:1183-1190`). With a burning
// torch centred on the new position, the old ellipse is redrawn dark and the
// new ellipse lit.
#[test]
fn reenter_rectangles_replace_the_old_and_new_ellipses() {
    let mut board = board_with_player();
    board.info.is_dark = true;
    board.info.reenter_when_zapped = true;
    board.info.start_player_x = 40;
    board.info.start_player_y = 12;
    board.tiles[0][0] = Tile::default();
    board.stats[0].x = 20;
    board.stats[0].y = 12;
    board.tiles[11][19] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    let mut info = empty_info();
    info.torch_ticks = 200;
    let mut engine = Engine::from_board(board, info);
    let mut screen = ScreenBuffer::rebuild(&engine);
    assert_eq!(screen.cell(19, 10).expect("old ellipse").glyph, b' ');

    engine.state.damage_player();
    apply_events(&mut engine, &mut screen);

    assert_eq!(
        screen.cell(19, 10),
        Some(CellAppearance {
            glyph: 176,
            attribute: 0x07,
            text: false,
            text_white: false,
        }),
        "the old ellipse is dark after the teleport"
    );
    assert_eq!(
        screen.cell(39, 10),
        Some(CellAppearance {
            glyph: b' ',
            attribute: 0x0F,
            text: false,
            text_white: false,
        }),
        "the new ellipse is lit"
    );
    assert!(buffer_matches_live(&engine, &screen).is_empty());
}

// Reference: the paused raw move draws the old cell, the new cell, and both
// surroundings rectangles (`SRC/GAME.PAS:1551-1558`). The buffer must match the
// live board after those draws.
#[test]
fn paused_raw_move_rectangles_match_the_live_board() {
    let mut board = board_with_player();
    board.info.is_dark = true;
    board.tiles[0][0] = Tile {
        element: E_PASSAGE,
        color: 0x0F,
    };
    board.stats[0].x = 2;
    board.stats[0].y = 2;
    board.tiles[1][1] = Tile::default();
    let mut info = empty_info();
    info.torch_ticks = 200;
    let mut engine = Engine::from_board(board, info);
    let mut screen = ScreenBuffer::rebuild(&engine);

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    apply_events(&mut engine, &mut screen);

    assert!(buffer_matches_live(&engine, &screen).is_empty());
    assert_eq!(
        screen.cell(2, 1).expect("new player cell"),
        CellAppearance {
            glyph: 2,
            attribute: 0x1F,
            text: false,
            text_white: false,
        }
    );
}
