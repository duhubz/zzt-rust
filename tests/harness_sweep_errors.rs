//! Synthetic sweep coverage for probe-only and touch-only OOP errors.
//!
//! The ignored official-world sweep is local-only; this test builds a tiny
//! committed world in a temp directory so the harness error-reporting paths run
//! under normal `cargo test`. `#FOO`/`#BAR` are malformed commands
//! (`SRC/OOP.PAS:44`).

mod common;
mod harness;

use std::fs;

use zzt_port::engine::E_OBJECT;
use zzt_port::world::{World, serialize_world};

#[test]
fn sweep_reports_probe_and_touch_only_oop_errors() {
    let mut board = common::board_with_player(1, 1);

    // Cycle 0 keeps this object out of the main tick loop; the per-stat probe
    // is the only path that executes it.
    let mut probe_object = common::stat(5, 5, 0, 0, 0);
    probe_object.data = b"#FOO\r#END\r".to_vec();
    common::add_stat(&mut board, 5, 5, E_OBJECT, probe_object);

    // `#END` stops the probe before the label; the touch probe sends `TOUCH`,
    // which jumps to the label and executes `#BAR`.
    let mut touch_object = common::stat(6, 5, 1, 0, 0);
    touch_object.data = b"#END\r:TOUCH\r#BAR\r#END\r".to_vec();
    common::add_stat(&mut board, 6, 5, E_OBJECT, touch_object);

    let world = World {
        info: common::world_info(),
        boards: vec![board],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let temp_root = harness::unique_temp_dir("sweep-errors");
    fs::create_dir_all(&temp_root).expect("create temp root");
    let path = temp_root.join("sweep-errors.zzt");
    fs::write(&path, serialize_world(&world).expect("serialize world")).expect("write world");

    let options = harness::SweepOptions {
        ticks_per_board: 10,
        max_boards: None,
        worlds: None,
        probes: true,
        coverage: false,
    };
    let report = harness::sweep_with_options(&[path], &temp_root, &options);

    assert_eq!(report.p1_count(), 0);
    let observed: Vec<&str> = report
        .findings
        .iter()
        .filter(|finding| finding.class == harness::Class::P2OopError)
        .map(|finding| finding.observed.as_str())
        .collect();
    assert!(
        observed
            .iter()
            .any(|message| message.contains("Bad command FOO")),
        "probe-only error missing: {observed:?}"
    );
    assert!(
        observed
            .iter()
            .any(|message| message.contains("Bad command BAR")),
        "touch-only error missing: {observed:?}"
    );
}
