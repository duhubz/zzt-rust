mod harness;

use std::path::Path;

#[test]
fn demo_world_compatibility_sweep() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/DEMO.ZZT");
    let temp_root = harness::unique_temp_dir("compatibility");
    // Keep the CI-safe DEMO sweep independent of the local official-sweep
    // selection environment variables.
    let report =
        harness::sweep_with_options(&[path], &temp_root, &harness::SweepOptions::default());
    harness::print_report(&report);

    let p1 = report.p1_count();
    assert_eq!(
        p1, 0,
        "DEMO compatibility sweep found {p1} P1 finding(s); see output above"
    );
}
