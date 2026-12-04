//! Committed-fixture board-buffer tests (ADR 0061, DIV-174).
//!
//! The buffer is authoritative for the play board, so these tests check its
//! draw-time appearances directly. The test-only live-vs-buffer comparison was
//! removed at closeout; the committed `CLONE.ZZT` fixture pins the torch residue
//! outside a clone's expiry rectangle.

use std::fs;
use std::path::Path;

use zzt_port::engine::{Engine, board_cell};
use zzt_port::tui::render::ScreenBuffer;
use zzt_port::world::parse_world;

fn load_fixture(name: &str) -> Engine {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/fixtures/{name}"));
    let bytes =
        fs::read(&path).unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let mut world = parse_world(&bytes)
        .unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()));
    world.info.current_board = 0;
    let mut engine = Engine::new(&world).expect("fixture board 0 must load");
    engine.seed_rng(12345);
    engine.begin_play();
    engine
}

// Reference: a clone's torch expiry draws only the clone's
// `DrawPlayerSurroundings` rectangle (`SRC/ELEMENTS.PAS:1459-1464`), leaving
// stale lit cells around stat 0 (DIV-174). The fixture starts `TorchTicks` at 2:
// stat 0 drains it to 1 and the clone drains it to 0 in the same cycle.
#[test]
fn clone_fixture_keeps_the_torch_residue_after_the_clone_expires_it() {
    let mut engine = load_fixture("CLONE.ZZT");
    engine.state_mut().clear_screen_events();
    let mut screen = ScreenBuffer::rebuild(&engine);

    // `(30, 11)` is the lit empty cell above stat 0 at `(30, 12)`.
    assert_eq!(screen.cell(29, 10).expect("lit cell").glyph, b' ');

    engine.tick().expect("tick");
    for event in engine.take_screen_events() {
        screen.apply(event);
    }

    assert_eq!(engine.info().torch_ticks, 0);
    assert_eq!(
        screen.cell(29, 10).expect("residue cell").glyph,
        b' ',
        "the buffer keeps the stale lit appearance"
    );
    assert_eq!(screen.cell(29, 10).expect("residue cell").attribute, 0x0F);
    let live = board_cell(&engine.state, 30, 11).expect("live cell");
    assert_eq!(live.glyph, 176);
    assert_eq!(live.attribute, 0x07);
}
