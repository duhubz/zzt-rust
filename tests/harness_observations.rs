//! Regression tests for the test-only OOP observation helpers.
//!
//! The corpus itself stays untracked under `test-worlds/`; these tests build
//! synthetic engine states and pin the reference color rules used by the
//! ignored sweep. References: `SRC/OOP.PAS:407-440` (`OopPlaceTile`),
//! `SRC/OOP.PAS:741-775` (`#PUT`/`#CHANGE`), and `SRC/OOP.PAS:757-771`
//! (`#CHANGE` target-color normalization).

mod common;
mod harness;

use common::{add_stat, board_with_player, set_tile, stat, world_info};
use harness::{
    Class, Observations, is_documented_format_limit, record_color_mutations, record_text_open,
    tile_snapshot,
};
use zzt_port::engine::{E_AMMO, E_OBJECT, E_PLAYER, E_SCROLL, E_STAR, E_WATER, Engine};
use zzt_port::world::Board;

fn add_object(board: &mut Board, x: u8, y: u8, code: &str, cycle: i16) -> usize {
    let mut object = stat(x, y, cycle, 0, 0);
    object.data = code.as_bytes().to_vec();
    add_stat(board, x, y, E_OBJECT, object);
    board.stats.len() - 1
}

#[allow(clippy::too_many_arguments)]
fn ammo_recolor_run_at(
    board_index: usize,
    object_x: u8,
    object_y: u8,
    target_x: u8,
    target_y: u8,
    before_color: u8,
    tick: u16,
    source: u8,
) -> Observations {
    let mut board = board_with_player(1, 1);
    set_tile(&mut board, target_x, target_y, E_AMMO, before_color);
    let stat_id = add_object(&mut board, object_x, object_y, "#PUT N AMMO\r#END\r", 1);
    let mut engine = Engine::from_board(board, world_info());
    let before = tile_snapshot(&engine);
    let mut observations = Observations::default();
    engine.tick_stat(stat_id).expect("tick_stat");
    record_color_mutations(
        &mut observations,
        &before,
        &engine,
        board_index,
        tick,
        source,
    );
    observations
}

fn ammo_recolor_run(board_index: usize, source: u8) -> Observations {
    ammo_recolor_run_at(board_index, 5, 5, 5, 4, 0x0E, 0, source)
}

// `TextWindowSelect` blocks inside the tick proc (`SRC/TXTWIND.PAS:273`,
// `SRC/OOP.PAS:843`); the sweep closes the window to resume the cycle.
#[test]
fn text_window_open_is_counted_once_and_resumes_after_close() {
    let mut board = board_with_player(1, 1);
    add_object(&mut board, 5, 5, "@Talker\rHello\rWorld\r#END\r", 1);
    let star = stat(6, 6, 1, 1, 100);
    add_stat(&mut board, 6, 6, E_STAR, star);
    let mut engine = Engine::from_board(board, world_info());
    let mut observations = Observations::default();

    engine.tick().expect("tick");
    assert!(engine.text_window().is_some(), "the object opens a window");
    assert!(engine.cycle_resume_pending());
    assert_eq!(
        engine.state().board.stats[2].p2,
        100,
        "the later star waits for the window to close"
    );
    record_text_open(&mut observations, &engine);
    assert_eq!(observations.text_opens, 1);

    engine.close_text_window();
    assert!(engine.text_window().is_none());
    assert!(engine.cycle_resume_pending());
    engine.tick().expect("resume");
    assert!(!engine.cycle_resume_pending());
    assert_eq!(
        engine.state().tick,
        1,
        "resuming finishes the same cycle instead of advancing"
    );
    assert_eq!(
        engine.state().board.stats[2].p2,
        99,
        "the later star ticks in the resumed cycle"
    );
    record_text_open(&mut observations, &engine);
    assert_eq!(
        observations.text_opens, 1,
        "closing and resuming must not count a second open"
    );
}

// `TextWindowSelect` only runs after a show-text command (`SRC/OOP.PAS:843`);
// an engine with no window must not count an open.
#[test]
fn no_text_window_is_not_counted() {
    let board = board_with_player(1, 1);
    let engine = Engine::from_board(board, world_info());
    let mut observations = Observations::default();
    record_text_open(&mut observations, &engine);
    assert_eq!(observations.text_opens, 0);
}

// `OopPlaceTile` forces the element default color for elements whose default
// is below `COLOR_SPECIAL_MIN` (`SRC/OOP.PAS:407-440`); ammo's default is `$03`.
#[test]
fn put_forces_the_reference_element_default_color_and_is_observed() {
    let mut board = board_with_player(1, 1);
    set_tile(&mut board, 5, 4, E_AMMO, 0x0E);
    let stat_id = add_object(&mut board, 5, 5, "#PUT N AMMO\r#END\r", 1);
    let mut engine = Engine::from_board(board, world_info());
    let before = tile_snapshot(&engine);
    let mut observations = Observations::default();

    engine.tick_stat(stat_id).expect("tick_stat");
    record_color_mutations(
        &mut observations,
        &before,
        &engine,
        0,
        engine.state().tick as u16,
        1,
    );

    let tile = engine.tile(5, 4).expect("ammo tile");
    assert_eq!(tile.element, E_AMMO);
    assert_eq!(
        tile.color, 0x03,
        "OopPlaceTile forces the element default color (SRC/OOP.PAS:407-440)"
    );
    assert_eq!(observations.color_mutations, 1);
    assert_eq!(observations.digest().len(), 64);
}

// `#CHANGE` normalizes a zero target color to the element default when that
// default is below `COLOR_SPECIAL_MIN` (`SRC/OOP.PAS:757-771`). For those
// elements `OopPlaceTile` also forces the default, so the final color pins the
// reference result even though the normalization step is redundant.
#[test]
fn change_normalizes_a_zero_target_color_and_is_observed() {
    let mut board = board_with_player(1, 1);
    set_tile(&mut board, 3, 3, E_AMMO, 0x0E);
    set_tile(&mut board, 4, 3, E_AMMO, 0x0D);
    let stat_id = add_object(&mut board, 5, 5, "#CHANGE AMMO AMMO\r#END\r", 1);
    let mut engine = Engine::from_board(board, world_info());
    let before = tile_snapshot(&engine);
    let mut observations = Observations::default();

    engine.tick_stat(stat_id).expect("tick_stat");
    record_color_mutations(
        &mut observations,
        &before,
        &engine,
        0,
        engine.state().tick as u16,
        1,
    );

    assert_eq!(engine.tile(3, 3).unwrap().color, 0x03);
    assert_eq!(engine.tile(4, 3).unwrap().color, 0x03);
    assert_eq!(observations.color_mutations, 2);
}

// A target element whose default is at or above `COLOR_SPECIAL_MIN` is not
// normalized; the zero color falls back to the under color. Water's default is
// `$F9`, so a wrong normalization would produce `$F9` instead of `$0E`
// (`SRC/OOP.PAS:407-440`, `757-771`).
#[test]
fn change_does_not_normalize_a_special_target_default() {
    let mut board = board_with_player(1, 1);
    set_tile(&mut board, 3, 3, E_AMMO, 0x0E);
    let stat_id = add_object(&mut board, 5, 5, "#CHANGE AMMO WATER\r#END\r", 1);
    let mut engine = Engine::from_board(board, world_info());
    let before = tile_snapshot(&engine);
    let mut observations = Observations::default();

    engine.tick_stat(stat_id).expect("tick_stat");
    record_color_mutations(
        &mut observations,
        &before,
        &engine,
        0,
        engine.state().tick as u16,
        1,
    );

    let tile = engine.tile(3, 3).expect("water tile");
    assert_eq!(tile.element, E_WATER);
    assert_eq!(
        tile.color, 0x0E,
        "a special target keeps the under color instead of normalizing to its default"
    );
    assert_eq!(
        observations.color_mutations, 0,
        "the element changed, so this is not a same-element color mutation"
    );
}

#[test]
fn color_observation_digest_is_deterministic() {
    let first = ammo_recolor_run(0, 1);
    let second = ammo_recolor_run(0, 1);
    assert_eq!(first.color_mutations, second.color_mutations);
    assert_eq!(first.digest(), second.digest());
}

#[test]
fn color_digest_changes_with_board_and_source() {
    let base = ammo_recolor_run(0, 1);
    let other_board = ammo_recolor_run(1, 1);
    let other_source = ammo_recolor_run(0, 2);
    assert_eq!(base.color_mutations, 1);
    assert_ne!(base.digest(), other_board.digest());
    assert_ne!(base.digest(), other_source.digest());
}

#[test]
fn color_digest_changes_with_coordinates_tick_and_colors() {
    let base = ammo_recolor_run(0, 1);
    let other_coords = ammo_recolor_run_at(0, 6, 5, 6, 4, 0x0E, 0, 1);
    let other_tick = ammo_recolor_run_at(0, 5, 5, 5, 4, 0x0E, 7, 1);
    let other_before = ammo_recolor_run_at(0, 5, 5, 5, 4, 0x0D, 0, 1);
    assert_eq!(base.color_mutations, 1);
    assert_ne!(base.digest(), other_coords.digest());
    assert_ne!(base.digest(), other_tick.digest());
    assert_ne!(base.digest(), other_before.digest());
}

#[test]
fn observations_absorb_sums_counts_and_preserves_order() {
    let first = ammo_recolor_run(0, 1);
    let second = ammo_recolor_run(1, 1);
    let mut combined = Observations::default();
    combined.absorb(&first);
    combined.absorb(&second);
    assert_eq!(combined.text_opens, first.text_opens + second.text_opens);
    assert_eq!(
        combined.color_mutations,
        first.color_mutations + second.color_mutations
    );

    let mut reversed = Observations::default();
    reversed.absorb(&second);
    reversed.absorb(&first);
    assert_ne!(
        combined.digest(),
        reversed.digest(),
        "absorb order is significant"
    );
}

// The animated player/star/scroll draw ticks change tile colors outside OOP
// (`SRC/ELEMENTS.PAS:669-675`, `SRC/ELEMENTS.PAS:1013`, and the player
// color/glyph branch), so the observation excludes them while still counting a
// normal tile color change.
#[test]
fn animated_tile_color_changes_are_ignored() {
    let mut board = board_with_player(1, 1);
    let animated = [(5, E_STAR), (6, E_SCROLL), (7, E_PLAYER)];
    for (x, element) in animated {
        set_tile(&mut board, x, 4, element, 0x0F);
    }
    set_tile(&mut board, 8, 4, E_AMMO, 0x0E);
    let mut engine = Engine::from_board(board, world_info());
    let before = tile_snapshot(&engine);
    for (x, _) in animated {
        engine.state_mut().board.tiles[3][(x - 1) as usize].color = 0x09;
    }
    engine.state_mut().board.tiles[3][7].color = 0x0D;

    let mut observations = Observations::default();
    record_color_mutations(&mut observations, &before, &engine, 0, 0, 1);
    assert_eq!(
        observations.color_mutations, 1,
        "the animated tile changes are ignored; the ammo change is counted"
    );
}

// The `zztris` boards 1/4/5 record-size failures are the documented
// DIV-100/ADR 0037 format limit: a duplicator `AddStat` copies the
// 15,429-byte `@Piece` program (`SRC/GAME.PAS:907-918`), growing the live
// record past the cap. Keep the exact sizes in the allowlist so a new
// oversized record on those boards still fails as P1.
#[test]
fn documented_format_limit_allowlist_is_narrow() {
    assert!(is_documented_format_limit(
        "zztris",
        1,
        "board record is 34727 bytes, exceeding the 16-bit board length field"
    ));
    assert!(is_documented_format_limit(
        "ZZTRIS",
        4,
        "board record is 50258 bytes, exceeding the 16-bit board length field"
    ));
    assert!(is_documented_format_limit(
        "zztris",
        5,
        "board record is 34868 bytes, exceeding the 16-bit board length field"
    ));
    assert!(!is_documented_format_limit(
        "zztris",
        1,
        "board record is 34728 bytes, exceeding the 16-bit board length field"
    ));
    assert!(!is_documented_format_limit(
        "zztris",
        4,
        "board record is 34727 bytes, exceeding the 16-bit board length field"
    ));
    assert!(!is_documented_format_limit(
        "zztris",
        0,
        "board record is 34727 bytes, exceeding the 16-bit board length field"
    ));
    assert!(!is_documented_format_limit(
        "other",
        1,
        "board record is 34727 bytes, exceeding the 16-bit board length field"
    ));
    assert!(!is_documented_format_limit("zztris", 1, "some other error"));
}

#[test]
fn format_limit_is_not_a_p1_class() {
    assert!(!Class::P3FormatLimit.is_p1());
    assert!(!Class::P3FormatLimit.is_p2());
    assert!(Class::P3FormatLimit.is_p3());
}
