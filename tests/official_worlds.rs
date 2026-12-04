mod harness;

use std::path::Path;

#[test]
#[ignore = "local-only: requires the licensed test-worlds/ directory"]
fn official_world_compatibility_sweep() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let directory = root.join("test-worlds");
    let worlds = harness::discover_worlds(&directory)
        .unwrap_or_else(|error| panic!("official-world sweep cannot run: {error}"));
    let temp_root = harness::unique_temp_dir("official-worlds");
    let report = harness::sweep(&worlds, &temp_root);
    harness::print_report(&report);

    let p1 = report.p1_count();
    assert_eq!(
        p1, 0,
        "official-world sweep found {p1} P1 finding(s); see output above"
    );

    // The only documented format-limit cases are the six `zztris` snapshot and
    // save/load findings on boards 1/4/5. A new case should fail this gate and
    // be reviewed rather than silently joining the allowlist. Only the default
    // full-corpus run makes this assertion; filtered, capped, or reduced-tick
    // subsets may omit `zztris`, some boards, or the tick that grows the record.
    if report.options.is_full_corpus() {
        assert!(
            report
                .worlds
                .iter()
                .any(|world| world.name.eq_ignore_ascii_case("zztris")),
            "the full corpus is missing zztris; cannot verify the documented format-limit cases"
        );
        let mut cases: Vec<(usize, &str)> = report
            .findings
            .iter()
            .filter(|finding| finding.class == harness::Class::P3FormatLimit)
            .map(|finding| {
                (
                    finding.board.unwrap_or(usize::MAX),
                    finding.scenario.as_str(),
                )
            })
            .collect();
        cases.sort();
        let expected: Vec<(usize, &str)> = vec![
            (1, "save/load"),
            (1, "snapshot"),
            (4, "save/load"),
            (4, "snapshot"),
            (5, "save/load"),
            (5, "snapshot"),
        ];
        assert_eq!(
            cases, expected,
            "unexpected documented format-limit findings; expected the six zztris snapshot/save cases"
        );
    }
}
