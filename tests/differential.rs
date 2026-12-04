//! Local-only differential test (VG-001 Phase 1).
//!
//! The test is ignored by default because it needs a local instrumented
//! Reconstruction-of-ZZT oracle. When the oracle binary or committed traces are
//! absent it prints a clear skip message and returns. The committed trace hashes
//! are port-side goldens verified against the oracle on 2026-11-13 for the Phase
//! 1 traces, on 2026-11-16 for the Workstream B traces, and on 2026-11-17 for
//! `textid-play` (25 in total); generated screen dumps stay under a temp
//! directory and only traces/region hashes are committed.

mod harness;

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use harness::snapshot::{Region, Screen};
use harness::state::{normalize_state, state_hash};
use harness::trace::{
    NORMALIZATION_ALLOWLIST, diff_regions, discover_traces, load_trace, normalize_screen,
    region_hash, replay, to_oracle_text,
};
use harness::trace_matrix::load_matrix;
use zzt_port::world::parse_world;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn oracle_binary() -> Option<PathBuf> {
    if let Ok(value) = env::var("ZZT_ORACLE_BIN") {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Some(path);
        }
    }
    let build = repo_root().join("extras/differential/build");
    for name in ["oracle.exe", "oracle"] {
        let path = build.join(name);
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

use harness::{COMMITTED_WORLDS, resolve_world};

/// Optional comma-separated trace-name filter for targeted oracle runs, for
/// example `ZZT_DIFF_TRACES=oop-end,oop-play`.
fn trace_filter() -> Option<Vec<String>> {
    env::var("ZZT_DIFF_TRACES").ok().map(|value| {
        value
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .collect()
    })
}

#[test]
#[ignore = "local-only: requires the instrumented Reconstruction oracle and committed traces"]
fn demo_traces_match_the_oracle() {
    let trace_directory = repo_root().join("tests/fixtures/traces");
    let traces = match discover_traces(&trace_directory) {
        Ok(traces) => traces,
        Err(error) => {
            println!("differential skip: {error}");
            return;
        }
    };

    let Some(oracle) = oracle_binary() else {
        println!(
            "differential skip: oracle assets are absent; build extras/differential or set ZZT_ORACLE_BIN"
        );
        println!("normalization allowlist:");
        for (id, reason) in NORMALIZATION_ALLOWLIST {
            println!("  {id}: {reason}");
        }
        return;
    };

    let temp_root = harness::unique_temp_dir("differential");
    if let Err(error) = fs::create_dir_all(&temp_root) {
        panic!(
            "cannot create differential temp directory {}: {error}",
            temp_root.display()
        );
    }

    let filter = trace_filter();
    let mut failures = Vec::new();
    let mut matched = 0;
    for path in traces {
        let trace = load_trace(&path)
            .unwrap_or_else(|error| panic!("cannot load {}: {error}", path.display()));
        if let Some(filter) = &filter
            && !filter.iter().any(|name| name == &trace.name)
        {
            continue;
        }
        let Some(world_path) = resolve_world(&trace.world) else {
            assert!(
                !COMMITTED_WORLDS.contains(&trace.world.as_str()),
                "committed fixture {} is missing for trace {}",
                trace.world,
                trace.name
            );
            println!(
                "differential skip: trace {} needs local world {} (test-worlds/ is untracked)",
                trace.name, trace.world
            );
            continue;
        };
        let bytes = fs::read(&world_path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", world_path.display()));
        let world = parse_world(&bytes)
            .unwrap_or_else(|error| panic!("cannot parse {}: {error}", world_path.display()));
        matched += 1;
        // Record the forced seed/start tick so a trace run is reproducible
        // (DIV-104, ADR 0052 amendment).
        println!(
            "differential trace {}: seed {} tick {}",
            trace.name, trace.seed, trace.tick
        );
        let replay = replay(&world, &world_path, &trace)
            .unwrap_or_else(|error| panic!("trace {} replay failed: {error}", trace.name));

        let trace_file = temp_root.join(format!("{}.trc", trace.name));
        fs::write(&trace_file, to_oracle_text(&trace))
            .unwrap_or_else(|error| panic!("cannot write {}: {error}", trace_file.display()));
        let dump_dir = temp_root.join(&trace.name);
        fs::create_dir_all(&dump_dir)
            .unwrap_or_else(|error| panic!("cannot create {}: {error}", dump_dir.display()));
        let status = Command::new(&oracle)
            .arg(&trace_file)
            .arg(&world_path)
            .arg(&dump_dir)
            .status()
            .unwrap_or_else(|error| panic!("cannot run oracle {}: {error}", oracle.display()));
        if !status.success() {
            failures.push(format!("{}: oracle exited with {status}", trace.name));
            continue;
        }

        for checkpoint in &trace.checkpoints {
            let port = replay.snapshots.get(&checkpoint.tick).unwrap_or_else(|| {
                panic!(
                    "trace {} has no port snapshot at tick {}",
                    trace.name, checkpoint.tick
                )
            });
            let mut port = port.clone();
            normalize_screen(&mut port);

            let dump_path = dump_dir.join(format!("{}.bin", checkpoint.tick));
            let dump = fs::read(&dump_path).unwrap_or_else(|error| {
                panic!(
                    "{} tick {}: cannot read oracle dump {}: {error}",
                    trace.name,
                    checkpoint.tick,
                    dump_path.display()
                )
            });
            let mut oracle_screen = Screen::from_bytes(&dump).unwrap_or_else(|error| {
                panic!(
                    "{} tick {}: bad oracle dump {}: {error}",
                    trace.name,
                    checkpoint.tick,
                    dump_path.display()
                )
            });
            normalize_screen(&mut oracle_screen);

            for region in &checkpoint.regions {
                let port_hash = region_hash(&port, *region);
                let oracle_hash = region_hash(&oracle_screen, *region);
                if let Some(expected) = trace.expected_hash(checkpoint.tick, *region)
                    && !expected.is_empty()
                    && expected != port_hash
                {
                    failures.push(format!(
                        "{} tick {} region {}: committed hash {} != port {}",
                        trace.name,
                        checkpoint.tick,
                        region.name(),
                        expected,
                        port_hash
                    ));
                }
                if port_hash != oracle_hash {
                    let mut message = format!(
                        "{} tick {} region {}: port {} != oracle {}",
                        trace.name,
                        checkpoint.tick,
                        region.name(),
                        port_hash,
                        oracle_hash
                    );
                    for difference in diff_regions(&port, &oracle_screen, *region, 20) {
                        message.push_str("\n  ");
                        message.push_str(&difference);
                    }
                    failures.push(message);
                }
            }

            if checkpoint.state {
                let port_state = replay.states.get(&checkpoint.tick).unwrap_or_else(|| {
                    panic!(
                        "trace {} has no port state at tick {}",
                        trace.name, checkpoint.tick
                    )
                });
                let state_path = dump_dir.join(format!("{}.state", checkpoint.tick));
                let oracle_state = fs::read_to_string(&state_path).unwrap_or_else(|error| {
                    panic!(
                        "{} tick {}: cannot read oracle state {}: {error}",
                        trace.name,
                        checkpoint.tick,
                        state_path.display()
                    )
                });

                let port_hash = state_hash(port_state);
                if let Some(expected) = trace.expected_state_hash(checkpoint.tick)
                    && !expected.is_empty()
                    && expected != port_hash
                {
                    failures.push(format!(
                        "{} tick {} state: committed hash {} != port {}",
                        trace.name, checkpoint.tick, expected, port_hash
                    ));
                }

                let port_lines = normalize_state(port_state);
                let oracle_lines = normalize_state(&oracle_state);
                let oracle_hash = state_hash(&oracle_state);
                if port_lines != oracle_lines {
                    let mut message = format!(
                        "{} tick {} state: port {} != oracle {}",
                        trace.name, checkpoint.tick, port_hash, oracle_hash
                    );
                    let mut shown = 0;
                    for index in 0..port_lines.len().max(oracle_lines.len()) {
                        let port_line = port_lines
                            .get(index)
                            .map(String::as_str)
                            .unwrap_or("<missing>");
                        let oracle_line = oracle_lines
                            .get(index)
                            .map(String::as_str)
                            .unwrap_or("<missing>");
                        if port_line != oracle_line {
                            message.push_str(&format!(
                                "\n  line {}: port={port_line:?} oracle={oracle_line:?}",
                                index + 1
                            ));
                            shown += 1;
                            if shown >= 20 {
                                message.push_str("\n  ... (more differences)");
                                break;
                            }
                        }
                    }
                    failures.push(message);
                }
            }
        }
    }

    let _ = fs::remove_dir_all(&temp_root);
    if !failures.is_empty() {
        panic!("differential mismatches:\n{}", failures.join("\n"));
    }
    assert!(
        matched > 0,
        "differential selected no replayable traces; check the oracle, ZZT_DIFF_TRACES filter, and world fixtures"
    );
    println!("differential: {matched} trace file(s) matched the oracle");
}

#[test]
fn normalization_allowlist_covers_the_scheduled_divergences() {
    let ids: Vec<&str> = NORMALIZATION_ALLOWLIST.iter().map(|(id, _)| *id).collect();
    for expected in [
        "DIV-104", "DIV-105", "DIV-106", "DIV-109", "DIV-102", "DIV-117", "DIV-030", "DIV-044",
    ] {
        assert!(
            ids.contains(&expected),
            "normalization allowlist is missing {expected}"
        );
    }
}

#[test]
fn region_names_round_trip() {
    for region in [
        Region::Board,
        Region::Sidebar,
        Region::Message,
        Region::TextWindow,
        Region::Monitor,
        Region::Menu,
    ] {
        assert_eq!(Region::parse(region.name()), Some(region));
    }
}

// VG-001 Phase 3 B10: the differential run's coverage list. Every scenario in
// the trace matrix must have a committed trace (including the synthetic
// `ARENA`/`DUP`/`TIMER` rows), and the Phase 1 traces must remain. This test is
// CI-safe and fails before the ignored oracle run can silently skip a row.
#[test]
fn trace_matrix_scenarios_are_in_the_differential_coverage() {
    let matrix = load_matrix(&repo_root().join("tests/fixtures/trace-matrix.json"))
        .unwrap_or_else(|error| panic!("cannot load the scenario table: {error}"));
    let traces = discover_traces(&repo_root().join("tests/fixtures/traces"))
        .unwrap_or_else(|error| panic!("cannot discover traces: {error}"));
    let names: Vec<String> = traces
        .iter()
        .map(|path| {
            load_trace(path)
                .unwrap_or_else(|error| panic!("cannot load {}: {error}", path.display()))
                .name
        })
        .collect();

    for scenario in &matrix.scenarios {
        assert!(
            names.iter().any(|name| name == &scenario.id),
            "scenario {} has no committed trace; the oracle run would skip it",
            scenario.id
        );
    }
    for expected in [
        "demo-title-move",
        "demo-scroll-text",
        "demo-oop-text",
        "demo-board-transition",
        "rng-lion",
    ] {
        assert!(
            names.iter().any(|name| name == expected),
            "missing Phase 1 trace {expected}; found {names:?}"
        );
    }
    assert_eq!(
        names.len(),
        matrix.scenarios.len() + 5,
        "the trace directory must hold the 20 Phase 3 rows plus the 5 Phase 1 traces"
    );
}
