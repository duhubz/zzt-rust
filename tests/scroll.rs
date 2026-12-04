// Reference-cited tests for the scroll color wrap in
// `docs/spec/mutation-triage.md`. Expectations come from `ElementScrollTick`
// (`SRC/ELEMENTS.PAS:1010-1019`): the tile color is incremented and reset to
// `$09` only when the new value is strictly greater than `$0F`.

use zzt_port::engine::{E_SCROLL, Engine};

mod common;
use common::{add_stat, board_with_player, set_tile, stat, world_info};

// Reference: `ElementScrollTick` increments the tile color (`SRC/ELEMENTS.PAS:1013`)
// and wraps only when the result is `> $0F` (`:1014-1015`). A color of 14
// therefore advances to 15 and stays there; the `> -> >=` mutant resets 15 to
// `$09`.
#[test]
fn scroll_color_keeps_fifteen_at_the_wrap_boundary() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 5, 5, E_SCROLL, stat(5, 5, 1, 0, 0));
    set_tile(&mut board, 5, 5, E_SCROLL, 14);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("scroll color tick");

    assert_eq!(
        engine.tile(5, 5).expect("scroll tile").color,
        15,
        "the reference keeps a color of 15 because the wrap test is strictly > $0F"
    );
}

// Reference: a color of 15 increments to 16, which is `> $0F`, so
// `ElementScrollTick` resets it to `$09` (`SRC/ELEMENTS.PAS:1013-1015`). The
// `> -> ==` mutant leaves 16 in place.
#[test]
fn scroll_color_wraps_sixteen_to_nine() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 5, 5, E_SCROLL, stat(5, 5, 1, 0, 0));
    set_tile(&mut board, 5, 5, E_SCROLL, 15);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).expect("scroll color tick");

    assert_eq!(
        engine.tile(5, 5).expect("scroll tile").color,
        0x09,
        "the reference wraps a color above 15 back to $09"
    );
}
