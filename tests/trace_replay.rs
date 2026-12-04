//! Port-side trace replay and committed region-hash checks.
//!
//! This is the CI-safe companion to `tests/differential.rs`: it verifies that
//! the committed DEMO traces replay deterministically through the same key
//! mapping as the terminal frontend, without needing oracle assets.
//!
//! The committed `expected` hashes are **port-side goldens**, not oracle
//! output. The M37 differential oracle is built with FPC 3.2.2 from
//! `extras/differential/build-oracle.ps1`; the four DEMO traces match it. See
//! `tests/fixtures/traces/README.md` for regeneration.

mod harness;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use harness::json::Json;
use harness::snapshot::Region;
use harness::state::{normalize_state, state_hash, state_text};
use harness::trace::{discover_traces, load_trace, region_hash, replay};
use harness::trace_matrix::{generate_trace, load_matrix};
use zzt_port::engine::{
    E_BLINK_RAY_EW, E_BLINK_WALL, E_BOARD_EDGE, E_BULLET, E_DUPLICATOR, E_EMPTY, E_LION, E_NORMAL,
    E_OBJECT, E_PASSAGE, E_PLAYER, E_RICOCHET, E_STAR, E_TIGER, Engine,
};
use zzt_port::sound::{Sequencer, SoundStep};
use zzt_port::world::{BOARD_HEIGHT, BOARD_WIDTH, parse_world, serialize_world};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn trace_directory() -> PathBuf {
    repo_root().join("tests/fixtures/traces")
}

fn matrix_path() -> PathBuf {
    repo_root().join("tests/fixtures/trace-matrix.json")
}

use harness::{COMMITTED_WORLDS, resolve_world};

#[test]
fn committed_traces_replay_and_match_region_hashes() {
    let directory = trace_directory();
    let traces = discover_traces(&directory)
        .unwrap_or_else(|error| panic!("cannot discover traces: {error}"));
    assert!(!traces.is_empty(), "no committed traces found");

    let mut missing = Vec::new();
    for path in traces {
        let trace = load_trace(&path)
            .unwrap_or_else(|error| panic!("cannot load {}: {error}", path.display()));
        let Some(world_path) = resolve_world(&trace.world) else {
            assert!(
                !COMMITTED_WORLDS.contains(&trace.world.as_str()),
                "committed fixture {} is missing for trace {}",
                trace.world,
                trace.name
            );
            println!(
                "trace_replay skip: {} needs local world {} (test-worlds/ is untracked)",
                trace.name, trace.world
            );
            continue;
        };
        let bytes = std::fs::read(&world_path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", world_path.display()));
        let world = parse_world(&bytes)
            .unwrap_or_else(|error| panic!("cannot parse {}: {error}", world_path.display()));
        let replay = replay(&world, &world_path, &trace)
            .unwrap_or_else(|error| panic!("trace {} replay failed: {error}", trace.name));

        for checkpoint in &trace.checkpoints {
            let screen = replay.snapshots.get(&checkpoint.tick).unwrap_or_else(|| {
                panic!(
                    "trace {} has no snapshot for checkpoint tick {}",
                    trace.name, checkpoint.tick
                )
            });
            for region in &checkpoint.regions {
                let hash = region_hash(screen, *region);
                match trace.expected_hash(checkpoint.tick, *region) {
                    Some(expected) if !expected.is_empty() => assert_eq!(
                        hash,
                        expected,
                        "trace {} tick {} region {} hash changed",
                        trace.name,
                        checkpoint.tick,
                        region.name()
                    ),
                    _ => missing.push(format!(
                        "{} tick {} {} {}",
                        trace.name,
                        checkpoint.tick,
                        region.name(),
                        hash
                    )),
                }
            }

            if checkpoint.state {
                let state = replay.states.get(&checkpoint.tick).unwrap_or_else(|| {
                    panic!(
                        "trace {} has no state for checkpoint tick {}",
                        trace.name, checkpoint.tick
                    )
                });
                let hash = state_hash(state);
                match trace.expected_state_hash(checkpoint.tick) {
                    Some(expected) if !expected.is_empty() => assert_eq!(
                        hash, expected,
                        "trace {} tick {} state hash changed",
                        trace.name, checkpoint.tick
                    ),
                    _ => missing.push(format!(
                        "{} tick {} state {}",
                        trace.name, checkpoint.tick, hash
                    )),
                }
            }
        }
    }

    if !missing.is_empty() {
        panic!(
            "committed traces have missing expected hashes:\n{}",
            missing.join("\n")
        );
    }
}

#[test]
#[ignore = "prints port-side region hashes for trace regeneration"]
fn print_trace_region_hashes() {
    let directory = trace_directory();
    let traces = discover_traces(&directory)
        .unwrap_or_else(|error| panic!("cannot discover traces: {error}"));
    for path in traces {
        let trace = load_trace(&path)
            .unwrap_or_else(|error| panic!("cannot load {}: {error}", path.display()));
        let Some(world_path) = resolve_world(&trace.world) else {
            println!(
                "trace_replay skip: {} needs local world {} (test-worlds/ is untracked)",
                trace.name, trace.world
            );
            continue;
        };
        let bytes = std::fs::read(&world_path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", world_path.display()));
        let world = parse_world(&bytes)
            .unwrap_or_else(|error| panic!("cannot parse {}: {error}", world_path.display()));
        let replay = replay(&world, &world_path, &trace)
            .unwrap_or_else(|error| panic!("trace {} replay failed: {error}", trace.name));
        for checkpoint in &trace.checkpoints {
            let screen = replay.snapshots.get(&checkpoint.tick).unwrap_or_else(|| {
                panic!(
                    "trace {} has no snapshot for checkpoint tick {}",
                    trace.name, checkpoint.tick
                )
            });
            for region in &checkpoint.regions {
                println!(
                    "{} tick {} {} {}",
                    trace.name,
                    checkpoint.tick,
                    region.name(),
                    region_hash(screen, *region)
                );
            }
            if checkpoint.state {
                let state = replay.states.get(&checkpoint.tick).unwrap_or_else(|| {
                    panic!(
                        "trace {} has no state for checkpoint tick {}",
                        trace.name, checkpoint.tick
                    )
                });
                println!(
                    "{} tick {} state {}",
                    trace.name,
                    checkpoint.tick,
                    state_hash(state)
                );
            }
        }
    }
}

// The fixture is generated by `examples/make_rng_world.rs`; this test pins the
// shape the M37 Phase B RNG trace depends on (`docs/spec/phase-b.md`).
#[test]
fn rng_fixture_is_well_formed() {
    let path = repo_root().join("tests/fixtures/RNG.ZZT");
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let world = parse_world(&bytes)
        .unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()));

    assert_eq!(world.boards.len(), 1, "RNG.ZZT must have one board");
    let board = &world.boards[0];
    assert_eq!(board.name.as_bytes(), b"RNG");
    assert_eq!(board.stats.len(), 2, "RNG.ZZT must have two stats");

    let player = &board.stats[0];
    assert_eq!((player.x, player.y), (30, 12));
    assert_eq!(player.cycle, 1);
    assert_eq!(player.p1, 2);
    assert_eq!(player.under.element, E_EMPTY);
    assert_eq!(player.under.color, 0x0F);

    let lion = &board.stats[1];
    assert_eq!((lion.x, lion.y), (31, 12));
    assert_eq!(lion.p1, 0);
    assert_eq!(lion.cycle, 1);
    assert_eq!((lion.step_x, lion.step_y), (0, 0));
    assert_eq!(lion.under.element, E_EMPTY);
    assert_eq!(lion.under.color, 0x0F);

    assert_eq!(board.tiles[11][29].element, E_PLAYER, "player tile");
    assert_eq!(board.tiles[11][29].color, 0x1F);
    assert_eq!(board.tiles[11][30].element, E_LION, "lion tile");
    assert_eq!(board.tiles[11][30].color, 0x0C);

    for x in 0..BOARD_WIDTH {
        assert_eq!(board.tiles[0][x].element, E_NORMAL, "top border at x={x}");
        assert_eq!(
            board.tiles[BOARD_HEIGHT - 1][x].element,
            E_NORMAL,
            "bottom border at x={x}"
        );
    }
    for (y, row) in board.tiles.iter().enumerate() {
        assert_eq!(row[0].element, E_NORMAL, "left border at y={y}");
        assert_eq!(
            row[BOARD_WIDTH - 1].element,
            E_NORMAL,
            "right border at y={y}"
        );
    }
    assert_eq!(board.tiles[11][28].element, E_EMPTY, "interior is empty");

    assert_eq!(
        serialize_world(&world).unwrap(),
        bytes,
        "the fixture must round-trip through parse_world/serialize_world"
    );
    // Pin the committed bytes to the generator's output; the README records the
    // same SHA-256 so a generator edit that is not regenerated is visible.
    assert_eq!(
        harness::sha256(&bytes),
        "679c5598285c44876c930854a821191c303f0f3e2e63b2ed625c0f11cf1e7b71",
        "RNG.ZZT changed; regenerate it with `cargo run --example make_rng_world`"
    );
}

// VG-001 Phase 3 B1: the scenario table must be complete enough for the B2
// generator to build traces without guessing keys or ticks. Every row names a
// reference citation, and synthetic rows describe the fixture they need.
#[test]
fn scenario_matrix_is_complete_and_reference_cited() {
    let path = repo_root().join("tests/fixtures/trace-matrix.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let root = harness::json::parse(&text)
        .unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()));
    let object = root
        .as_object()
        .unwrap_or_else(|| panic!("{} is not a JSON object", path.display()));

    assert_eq!(
        object.get("version").and_then(Json::as_i64),
        Some(1),
        "trace matrix version must be 1"
    );

    let required_groups: BTreeSet<&str> = [
        "oop",
        "text-window",
        "transition",
        "combat",
        "stat",
        "timer",
        "save-load",
        "display",
    ]
    .into_iter()
    .collect();
    let declared_groups: BTreeSet<&str> = object
        .get("groups")
        .and_then(Json::as_array)
        .expect("trace matrix needs a groups array")
        .iter()
        .map(|value| value.as_str().expect("group must be a string"))
        .collect();
    assert_eq!(
        declared_groups, required_groups,
        "trace matrix groups must cover every Workstream B high-risk group"
    );

    let scenarios = object
        .get("scenarios")
        .and_then(Json::as_array)
        .expect("trace matrix needs a scenarios array");
    assert!(!scenarios.is_empty(), "trace matrix has no scenarios");

    let mut ids = BTreeSet::new();
    let mut seen_groups = BTreeSet::new();
    for (index, value) in scenarios.iter().enumerate() {
        let scenario = value
            .as_object()
            .unwrap_or_else(|| panic!("scenario {index} is not an object"));
        let id = scenario
            .get("id")
            .and_then(Json::as_str)
            .unwrap_or_else(|| panic!("scenario {index} has no string id"));
        assert!(ids.insert(id.to_string()), "duplicate scenario id {id:?}");

        let group = scenario
            .get("group")
            .and_then(Json::as_str)
            .unwrap_or_else(|| panic!("scenario {id} has no string group"));
        assert!(
            required_groups.contains(group),
            "scenario {id} has unknown group {group:?}"
        );
        seen_groups.insert(group);

        let world = scenario
            .get("world")
            .and_then(Json::as_str)
            .unwrap_or_else(|| panic!("scenario {id} has no string world"));
        assert!(
            world.to_ascii_lowercase().ends_with(".zzt"),
            "scenario {id} world {world:?} must be a .ZZT file"
        );
        let board = scenario
            .get("board")
            .and_then(Json::as_i64)
            .unwrap_or_else(|| panic!("scenario {id} has no integer board"));
        assert!(board >= 0, "scenario {id} board must be non-negative");
        let seed = scenario
            .get("seed")
            .and_then(Json::as_i64)
            .unwrap_or_else(|| panic!("scenario {id} has no integer seed"));
        assert!(seed > 0, "scenario {id} seed must be positive");
        let start_tick = scenario
            .get("start_tick")
            .and_then(Json::as_i64)
            .unwrap_or_else(|| panic!("scenario {id} has no integer start_tick"));
        assert!(start_tick >= 0, "scenario {id} start_tick must be >= 0");
        let speed = scenario
            .get("speed")
            .and_then(Json::as_i64)
            .unwrap_or_else(|| panic!("scenario {id} has no integer speed"));
        assert!(speed > 0, "scenario {id} speed must be positive");

        let player = scenario
            .get("player")
            .and_then(Json::as_array)
            .unwrap_or_else(|| panic!("scenario {id} has no player array"));
        assert_eq!(player.len(), 2, "scenario {id} player must be [x, y]");
        let player_x = player[0].as_i64().expect("player x");
        let player_y = player[1].as_i64().expect("player y");
        assert!(
            (1..=60).contains(&player_x) && (1..=25).contains(&player_y),
            "scenario {id} player ({player_x},{player_y}) is outside the 60x25 board"
        );

        let mut previous_event_tick = start_tick;
        for event in scenario
            .get("events")
            .and_then(Json::as_array)
            .unwrap_or_else(|| panic!("scenario {id} has no events array"))
        {
            let event_object = event
                .as_object()
                .unwrap_or_else(|| panic!("scenario {id} event is not an object"));
            let tick = event_object
                .get("tick")
                .and_then(Json::as_i64)
                .unwrap_or_else(|| panic!("scenario {id} event has no tick"));
            assert!(
                tick > previous_event_tick,
                "scenario {id} event ticks must increase from {previous_event_tick}"
            );
            previous_event_tick = tick;
            let key = event_object
                .get("key")
                .and_then(Json::as_str)
                .unwrap_or_else(|| panic!("scenario {id} event has no key"));
            assert!(!key.is_empty(), "scenario {id} event key is empty");
        }

        let mut previous_checkpoint_tick = start_tick;
        let mut roles = BTreeSet::new();
        for checkpoint in scenario
            .get("checkpoints")
            .and_then(Json::as_array)
            .unwrap_or_else(|| panic!("scenario {id} has no checkpoints array"))
        {
            let checkpoint_object = checkpoint
                .as_object()
                .unwrap_or_else(|| panic!("scenario {id} checkpoint is not an object"));
            let tick = checkpoint_object
                .get("tick")
                .and_then(Json::as_i64)
                .unwrap_or_else(|| panic!("scenario {id} checkpoint has no tick"));
            assert!(
                tick >= previous_checkpoint_tick,
                "scenario {id} checkpoint ticks must not decrease"
            );
            previous_checkpoint_tick = tick;
            let role = checkpoint_object
                .get("role")
                .and_then(Json::as_str)
                .unwrap_or_else(|| panic!("scenario {id} checkpoint has no role"));
            assert!(
                matches!(role, "before" | "during" | "save" | "after"),
                "scenario {id} checkpoint role {role:?} is not documented"
            );
            roles.insert(role);
            let regions = checkpoint_object
                .get("regions")
                .and_then(Json::as_array)
                .unwrap_or_else(|| panic!("scenario {id} checkpoint has no regions"));
            assert!(
                !regions.is_empty(),
                "scenario {id} checkpoint at tick {tick} has no regions"
            );
            for region in regions {
                let name = region.as_str().expect("region must be a string");
                assert!(
                    matches!(
                        name,
                        "board" | "sidebar" | "message" | "text_window" | "menu" | "monitor"
                    ),
                    "scenario {id} checkpoint region {name:?} is not a trace region"
                );
            }
            assert_eq!(
                checkpoint_object.get("state").and_then(Json::as_bool),
                Some(true),
                "scenario {id} checkpoint at tick {tick} must request a state dump"
            );
        }
        assert!(
            roles.contains("before") && roles.contains("after"),
            "scenario {id} needs before and after checkpoints"
        );

        let references = scenario
            .get("reference")
            .and_then(Json::as_array)
            .unwrap_or_else(|| panic!("scenario {id} has no reference array"));
        assert!(
            !references.is_empty(),
            "scenario {id} must name at least one reference citation"
        );
        for reference in references {
            let citation = reference
                .as_str()
                .unwrap_or_else(|| panic!("scenario {id} reference must be a string"));
            let (file, range) = citation.split_once(':').unwrap_or_else(|| {
                panic!("scenario {id} reference {citation:?} must be FILE:LINE")
            });
            assert!(
                file.starts_with("SRC/") && file.ends_with(".PAS"),
                "scenario {id} reference {citation:?} must name a SRC/*.PAS file"
            );
            let reference_path = repo_root()
                .join("reference/reconstruction-of-zzt")
                .join(file);
            let source = std::fs::read_to_string(&reference_path).unwrap_or_else(|error| {
                panic!(
                    "scenario {id} reference {citation:?} cannot read {}: {error}",
                    reference_path.display()
                )
            });
            let line_count = source.lines().count();
            let (start, end) = match range.split_once('-') {
                Some((start, end)) => (
                    start.parse::<usize>().expect("reference start line"),
                    end.parse::<usize>().expect("reference end line"),
                ),
                None => (
                    range.parse::<usize>().expect("reference line"),
                    range.parse::<usize>().expect("reference line"),
                ),
            };
            assert!(
                start >= 1 && start <= end && end <= line_count,
                "scenario {id} reference {citation:?} is outside {} ({} lines)",
                reference_path.display(),
                line_count
            );
        }

        match scenario.get("fixture") {
            Some(fixture) => {
                let fixture_object = fixture
                    .as_object()
                    .unwrap_or_else(|| panic!("scenario {id} fixture is not an object"));
                let generator = fixture_object
                    .get("generator")
                    .and_then(Json::as_str)
                    .unwrap_or_else(|| panic!("scenario {id} fixture has no generator"));
                assert!(
                    generator.starts_with("examples/"),
                    "scenario {id} fixture generator {generator:?} must be an example"
                );
                assert!(
                    fixture_object
                        .get("board_name")
                        .and_then(Json::as_str)
                        .is_some_and(|name| !name.is_empty()),
                    "scenario {id} fixture needs a board_name"
                );
                let tiles = fixture_object
                    .get("tiles")
                    .and_then(Json::as_array)
                    .unwrap_or_else(|| panic!("scenario {id} fixture has no tiles"));
                assert!(
                    !tiles.is_empty(),
                    "scenario {id} fixture must describe its tiles"
                );
            }
            None => {
                if let Some(world_path) = resolve_world(world) {
                    let bytes = std::fs::read(&world_path).unwrap_or_else(|error| {
                        panic!(
                            "scenario {id} cannot read {}: {error}",
                            world_path.display()
                        )
                    });
                    let world = parse_world(&bytes).unwrap_or_else(|error| {
                        panic!(
                            "scenario {id} cannot parse {}: {error}",
                            world_path.display()
                        )
                    });
                    assert!(
                        (board as usize) < world.boards.len(),
                        "scenario {id} board {board} is outside {} ({} boards)",
                        world_path.display(),
                        world.boards.len()
                    );
                }
            }
        }
    }

    assert_eq!(
        seen_groups, required_groups,
        "trace matrix scenarios must cover every declared group"
    );
}

// VG-001 Phase 3 B2/B10: every row in the scenario table, including the
// synthetic `ARENA`/`DUP`/`TIMER` fixture rows added by B6/B7/B8, has a
// committed trace whose header, events, and checkpoints match the table. This
// check needs no world assets, so it runs in CI; a missing fixture-backed trace
// fails here instead of being silently skipped by the oracle run.
#[test]
fn committed_trace_matrix_matches_the_table() {
    let matrix = load_matrix(&matrix_path())
        .unwrap_or_else(|error| panic!("cannot load the scenario table: {error}"));
    let mut checked = 0;
    for scenario in &matrix.scenarios {
        let path = trace_directory().join(format!("{}.json", scenario.id));
        assert!(
            path.is_file(),
            "missing committed trace {} for scenario {}; run regenerate_trace_matrix",
            path.display(),
            scenario.id
        );
        let trace = load_trace(&path)
            .unwrap_or_else(|error| panic!("cannot load {}: {error}", path.display()));
        assert_eq!(trace.name, scenario.id);
        assert_eq!(trace.world, scenario.world);
        assert_eq!(trace.board, scenario.board);
        assert_eq!(trace.seed, scenario.seed);
        assert_eq!(trace.tick, scenario.start_tick);
        assert_eq!(trace.speed, scenario.speed);
        assert_eq!(trace.player, scenario.player);
        assert_eq!(trace.events, scenario.events);
        assert_eq!(
            trace.checkpoints.len(),
            scenario.checkpoints.len(),
            "scenario {} checkpoint count changed",
            scenario.id
        );
        for (trace_checkpoint, matrix_checkpoint) in
            trace.checkpoints.iter().zip(&scenario.checkpoints)
        {
            assert_eq!(
                trace_checkpoint.tick, matrix_checkpoint.tick,
                "scenario {} checkpoint tick changed",
                scenario.id
            );
            assert_eq!(
                trace_checkpoint.regions, matrix_checkpoint.regions,
                "scenario {} checkpoint regions changed",
                scenario.id
            );
            assert_eq!(
                trace_checkpoint.state, matrix_checkpoint.state,
                "scenario {} checkpoint state flag changed",
                scenario.id
            );
            for region in &trace_checkpoint.regions {
                assert!(
                    trace_checkpoint
                        .expected
                        .get(region)
                        .is_some_and(|hash| !hash.is_empty()),
                    "scenario {} tick {} region {} has no expected hash",
                    scenario.id,
                    trace_checkpoint.tick,
                    region.name()
                );
            }
            if trace_checkpoint.state {
                assert!(
                    trace_checkpoint
                        .expected_state
                        .as_deref()
                        .is_some_and(|hash| !hash.is_empty()),
                    "scenario {} tick {} has no expected state hash",
                    scenario.id,
                    trace_checkpoint.tick
                );
            }
        }
        checked += 1;
    }
    assert!(checked >= 20, "expected at least 20 table-backed traces");
    assert_eq!(
        checked,
        matrix.scenarios.len(),
        "every scenario row must have a committed trace"
    );
}

/// Writes one committed trace per scenario from the scenario table.
///
/// Rows whose world is absent from the local `tests/fixtures/` and
/// `test-worlds/` directories are skipped with a printed note. The synthetic
/// `ARENA`/`DUP`/`TIMER` fixtures are committed under `tests/fixtures/`, so
/// those rows regenerate on a clean checkout; run the matching example only
/// after changing a fixture generator.
#[test]
#[ignore = "local-only: regenerates committed traces from the scenario table"]
fn regenerate_trace_matrix() {
    let matrix = load_matrix(&matrix_path())
        .unwrap_or_else(|error| panic!("cannot load the scenario table: {error}"));
    let directory = trace_directory();
    let mut written = 0;
    let mut skipped = 0;
    for scenario in &matrix.scenarios {
        let Some(world_path) = resolve_world(&scenario.world) else {
            assert!(
                !COMMITTED_WORLDS.contains(&scenario.world.as_str()),
                "committed fixture {} is missing for scenario {}",
                scenario.world,
                scenario.id
            );
            if let Some(generator) = &scenario.fixture_generator {
                println!(
                    "skip {}: synthetic fixture {} needs `cargo run --example {}` first",
                    scenario.id,
                    scenario.world,
                    example_name(generator)
                );
            } else {
                println!(
                    "skip {}: world {} is not present locally",
                    scenario.id, scenario.world
                );
            }
            skipped += 1;
            continue;
        };
        let bytes = std::fs::read(&world_path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", world_path.display()));
        let world = parse_world(&bytes)
            .unwrap_or_else(|error| panic!("cannot parse {}: {error}", world_path.display()));
        let text = generate_trace(scenario, &world, &world_path)
            .unwrap_or_else(|error| panic!("cannot generate {}: {error}", scenario.id));
        let path = directory.join(format!("{}.json", scenario.id));
        std::fs::write(&path, &text)
            .unwrap_or_else(|error| panic!("cannot write {}: {error}", path.display()));
        println!("wrote {} ({} bytes)", path.display(), text.len());
        written += 1;
    }
    println!("trace matrix: {written} trace(s) written, {skipped} skipped");
}

/// `examples/make_arena_world.rs` â†’ `make_arena_world` for the skip hint.
fn example_name(generator: &str) -> &str {
    generator
        .strip_prefix("examples/")
        .unwrap_or(generator)
        .strip_suffix(".rs")
        .unwrap_or(generator)
}

/// Regenerates every available scenario in memory and compares the bytes with
/// the committed trace. This is the B2 acceptance check for stable output.
#[test]
#[ignore = "local-only: regenerates traces and compares committed bytes"]
fn trace_matrix_is_byte_for_byte_stable() {
    let matrix = load_matrix(&matrix_path())
        .unwrap_or_else(|error| panic!("cannot load the scenario table: {error}"));
    let mut compared = 0;
    let mut skipped = 0;
    for scenario in &matrix.scenarios {
        let Some(world_path) = resolve_world(&scenario.world) else {
            assert!(
                !COMMITTED_WORLDS.contains(&scenario.world.as_str()),
                "committed fixture {} is missing for scenario {}",
                scenario.world,
                scenario.id
            );
            skipped += 1;
            continue;
        };
        let bytes = std::fs::read(&world_path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", world_path.display()));
        let world = parse_world(&bytes)
            .unwrap_or_else(|error| panic!("cannot parse {}: {error}", world_path.display()));
        let generated = generate_trace(scenario, &world, &world_path)
            .unwrap_or_else(|error| panic!("cannot generate {}: {error}", scenario.id));
        let path = trace_directory().join(format!("{}.json", scenario.id));
        let committed = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        assert_eq!(
            generated, committed,
            "trace {} is stale; rerun regenerate_trace_matrix",
            scenario.id
        );
        compared += 1;
    }
    println!("trace matrix stability: {compared} trace(s) byte-for-byte, {skipped} skipped");
}

// VG-001 Phase 3 B4: the text-window traces pin the open window content, the
// mid-cycle stat freeze (DIV-153), and the resumed/closed state. The reference
// blocks inside `TextWindowSelect` (`SRC/TXTWIND.PAS:273`, `SRC/OOP.PAS:843`),
// so the remaining stats tick only after the window closes and the cycle
// advances afterwards (`SRC/GAME.PAS:1570-1591`).
#[test]
fn text_window_traces_pin_the_open_content_and_mid_cycle_freeze() {
    for name in ["text-scroll-open-close", "text-oop-menu"] {
        let trace = load_trace(&trace_directory().join(format!("{name}.json")))
            .unwrap_or_else(|error| panic!("cannot load {name}: {error}"));
        let world_path = resolve_world(&trace.world)
            .unwrap_or_else(|| panic!("{name} needs committed world {}", trace.world));
        let bytes = std::fs::read(&world_path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", world_path.display()));
        let world = parse_world(&bytes)
            .unwrap_or_else(|error| panic!("cannot parse {}: {error}", world_path.display()));
        let replay = replay(&world, &world_path, &trace)
            .unwrap_or_else(|error| panic!("{name} replay failed: {error}"));

        let open = trace
            .checkpoints
            .iter()
            .find(|checkpoint| checkpoint.regions.contains(&Region::TextWindow))
            .unwrap_or_else(|| panic!("{name} has no open text-window checkpoint"));
        assert!(
            open.state,
            "{name} tick {} must dump state while the window is open",
            open.tick
        );
        assert!(
            open.expected
                .get(&Region::TextWindow)
                .is_some_and(|hash| !hash.is_empty()),
            "{name} tick {} must pin the text-window content hash",
            open.tick
        );
        assert!(
            open.expected_state
                .as_deref()
                .is_some_and(|hash| !hash.is_empty()),
            "{name} tick {} must pin the mid-cycle state hash (DIV-153)",
            open.tick
        );
        assert_eq!(
            replay.windows.get(&open.tick),
            Some(&true),
            "{name} tick {} must have the text window open",
            open.tick
        );
        if name == "text-oop-menu" {
            // The object's TOUCH label opens the window inside a stat tick, so
            // the remaining stats wait for the close (DIV-153).
            assert_eq!(
                replay.resumes.get(&open.tick),
                Some(&true),
                "{name} tick {} must freeze the cycle mid-stat-loop (DIV-153)",
                open.tick
            );
        } else {
            // A scroll opens its window in the key handler before the tick
            // (`SRC/ELEMENTS.PAS:1021-1040`, DIV-161), so no cycle is in
            // progress; the replay skips ticks while the window is open.
            assert_eq!(
                replay.resumes.get(&open.tick),
                Some(&false),
                "{name} tick {} must not have a pending cycle resume",
                open.tick
            );
        }

        let close_event = trace
            .events
            .iter()
            .find(|event| event.key == "Esc" && event.tick > open.tick)
            .unwrap_or_else(|| panic!("{name} must close the window after tick {}", open.tick));
        let closed = trace
            .checkpoints
            .iter()
            .find(|checkpoint| {
                checkpoint.tick >= close_event.tick
                    && checkpoint.state
                    && !checkpoint.regions.contains(&Region::TextWindow)
            })
            .unwrap_or_else(|| panic!("{name} has no closed text-window checkpoint"));
        assert!(
            closed
                .expected_state
                .as_deref()
                .is_some_and(|hash| !hash.is_empty()),
            "{name} tick {} must pin the resumed state hash",
            closed.tick
        );
        assert_eq!(
            replay.windows.get(&closed.tick),
            Some(&false),
            "{name} tick {} must have the text window closed",
            closed.tick
        );
        assert_eq!(
            replay.resumes.get(&closed.tick),
            Some(&false),
            "{name} tick {} must have resumed the frozen cycle",
            closed.tick
        );
        assert_ne!(
            open.expected_state, closed.expected_state,
            "{name} must pin distinct open and closed states"
        );
    }
}

// The fixture is generated by `examples/make_arena_world.rs` and committed under
// `tests/fixtures/`; this test pins the shape the B6 combat traces depend on.
// A missing committed fixture is a harness error, not an absent local asset.
#[test]
fn arena_fixture_is_well_formed() {
    let path = resolve_world("ARENA.ZZT")
        .expect("committed fixture ARENA.ZZT is missing; run cargo run --example make_arena_world");
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let world = parse_world(&bytes)
        .unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()));

    assert_eq!(world.boards.len(), 1, "ARENA.ZZT must have one board");
    let board = &world.boards[0];
    assert_eq!(board.name.as_bytes(), b"ARENA");
    assert_eq!(world.info.ammo, 10);
    assert_eq!(world.info.health, 100);
    assert_eq!(board.info.max_shots, 255);
    assert_eq!(board.stats.len(), 2, "ARENA.ZZT must have two stats");

    let player = &board.stats[0];
    assert_eq!((player.x, player.y), (30, 12));
    assert_eq!(player.cycle, 1);
    assert_eq!(player.p1, 2);

    // Reference: `ElementLionTick` takes `CalcDirectionRnd` when
    // `P1 < Random(10)` and `CalcDirectionSeek` otherwise
    // (`SRC/ELEMENTS.PAS:90-93`); `P1=9` therefore always seeks the player,
    // which keeps the combat-player-shot trace deterministic.
    let lion = &board.stats[1];
    assert_eq!((lion.x, lion.y), (40, 12));
    assert_eq!(lion.p1, 9);
    assert_eq!(lion.cycle, 1);
    assert_eq!(lion.under.element, E_EMPTY);

    assert_eq!(board.tiles[11][29].element, E_PLAYER, "player tile");
    assert_eq!(board.tiles[11][30].element, E_EMPTY, "interior is empty");
    assert_eq!(
        board.tiles[9][34].element, E_RICOCHET,
        "ricochet tile at (35,10)"
    );
    assert_eq!(board.tiles[9][34].color, 0x0A);

    for x in 0..BOARD_WIDTH {
        assert_eq!(board.tiles[0][x].element, E_NORMAL, "top border at x={x}");
        assert_eq!(
            board.tiles[BOARD_HEIGHT - 1][x].element,
            E_NORMAL,
            "bottom border at x={x}"
        );
    }
    for (y, row) in board.tiles.iter().enumerate() {
        assert_eq!(row[0].element, E_NORMAL, "left border at y={y}");
        assert_eq!(
            row[BOARD_WIDTH - 1].element,
            E_NORMAL,
            "right border at y={y}"
        );
    }

    assert_eq!(
        serialize_world(&world).unwrap(),
        bytes,
        "the fixture must round-trip through parse_world/serialize_world"
    );
}

// The fixture is generated by `examples/make_dup_world.rs` and committed under
// `tests/fixtures/`; this test pins the shape the B7 `stat-duplicator` trace
// depends on. A missing committed fixture is a harness error.
#[test]
fn dup_fixture_is_well_formed() {
    let path = resolve_world("DUP.ZZT")
        .expect("committed fixture DUP.ZZT is missing; run cargo run --example make_dup_world");
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let world = parse_world(&bytes)
        .unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()));

    assert_eq!(world.boards.len(), 1, "DUP.ZZT must have one board");
    assert_eq!(world.info.name.as_bytes(), b"DUP");
    assert_eq!(world.info.ammo, 0);
    assert_eq!(world.info.health, 100);
    let board = &world.boards[0];
    assert_eq!(board.name.as_bytes(), b"DUP");
    assert_eq!(board.info.max_shots, 255);
    assert_eq!(board.stats.len(), 3, "DUP.ZZT must have three stats");

    let player = &board.stats[0];
    assert_eq!((player.x, player.y), (30, 12));
    assert_eq!(player.cycle, 1);
    assert_eq!(player.p1, 2);

    // `ElementDuplicatorTick` recomputes `Cycle := (9 - P2) * 3`
    // (`SRC/ELEMENTS.PAS:1006`); `P2=8` gives the trace its tick-16 copy.
    let duplicator = &board.stats[1];
    assert_eq!((duplicator.x, duplicator.y), (20, 12));
    assert_eq!((duplicator.step_x, duplicator.step_y), (1, 0));
    assert_eq!(duplicator.p2, 8);
    assert_eq!(duplicator.cycle, 1);

    let source = &board.stats[2];
    assert_eq!((source.x, source.y), (21, 12));
    assert_eq!(source.data.as_slice(), b"@copy\r#end\r");
    assert_eq!(source.data_pos, 0);
    assert_eq!(source.cycle, 1);
    assert_eq!(source.p1, 2);

    assert_eq!(board.tiles[11][29].element, E_PLAYER, "player tile");
    assert_eq!(board.tiles[11][19].element, E_DUPLICATOR, "duplicator tile");
    assert_eq!(board.tiles[11][20].element, E_OBJECT, "source object tile");
    assert_eq!(board.tiles[11][18].element, E_EMPTY, "back tile is empty");

    for x in 0..BOARD_WIDTH {
        assert_eq!(board.tiles[0][x].element, E_NORMAL, "top border at x={x}");
        assert_eq!(
            board.tiles[BOARD_HEIGHT - 1][x].element,
            E_NORMAL,
            "bottom border at x={x}"
        );
    }
    for (y, row) in board.tiles.iter().enumerate() {
        assert_eq!(row[0].element, E_NORMAL, "left border at y={y}");
        assert_eq!(
            row[BOARD_WIDTH - 1].element,
            E_NORMAL,
            "right border at y={y}"
        );
    }

    assert_eq!(
        serialize_world(&world).unwrap(),
        bytes,
        "the fixture must round-trip through parse_world/serialize_world"
    );
}

// The fixture is generated by `examples/make_timer_world.rs` and committed under
// `tests/fixtures/`; this test pins the shape the B8 `timer-star` trace depends
// on. A missing committed fixture is a harness error.
#[test]
fn timer_fixture_is_well_formed() {
    let path = resolve_world("TIMER.ZZT")
        .expect("committed fixture TIMER.ZZT is missing; run cargo run --example make_timer_world");
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let world = parse_world(&bytes)
        .unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()));

    assert_eq!(world.boards.len(), 1, "TIMER.ZZT must have one board");
    assert_eq!(world.info.name.as_bytes(), b"TIMER");
    assert_eq!(world.info.ammo, 0);
    assert_eq!(world.info.health, 100);
    let board = &world.boards[0];
    assert_eq!(board.name.as_bytes(), b"TIMER");
    assert_eq!(board.info.max_shots, 255);
    assert_eq!(board.stats.len(), 2, "TIMER.ZZT must have two stats");

    let player = &board.stats[0];
    assert_eq!((player.x, player.y), (30, 12));
    assert_eq!(player.cycle, 1);
    assert_eq!(player.p1, 2);

    // `ElementStarTick` decrements the byte `P2` every tick and seeks on an
    // even value (`SRC/ELEMENTS.PAS:677-700`); `P2=20` makes the trace's
    // tick-2 checkpoint the first seek move.
    let star = &board.stats[1];
    assert_eq!((star.x, star.y), (35, 12));
    assert_eq!((star.step_x, star.step_y), (0, 0));
    assert_eq!(star.cycle, 1);
    assert_eq!(star.p2, 20);
    assert_eq!(star.under.element, E_EMPTY, "star Under tile");
    assert_eq!(star.under.color, 0x0F);

    assert_eq!(board.tiles[11][29].element, E_PLAYER, "player tile");
    assert_eq!(board.tiles[11][34].element, E_STAR, "star tile");
    assert_eq!(board.tiles[11][34].color, 0x0F, "star tile color");

    for x in 0..BOARD_WIDTH {
        assert_eq!(board.tiles[0][x].element, E_NORMAL, "top border at x={x}");
        assert_eq!(
            board.tiles[BOARD_HEIGHT - 1][x].element,
            E_NORMAL,
            "bottom border at x={x}"
        );
    }
    for (y, row) in board.tiles.iter().enumerate() {
        assert_eq!(row[0].element, E_NORMAL, "left border at y={y}");
        assert_eq!(
            row[BOARD_WIDTH - 1].element,
            E_NORMAL,
            "right border at y={y}"
        );
    }

    assert_eq!(
        serialize_world(&world).unwrap(),
        bytes,
        "the fixture must round-trip through parse_world/serialize_world"
    );
}

// The fixture is generated by `examples/make_textid_world.rs` and committed
// under `tests/fixtures/`; this test pins the shape and bytes the `textid-play`
// trace depends on. A missing committed fixture is a harness error.
#[test]
fn textid_fixture_is_well_formed() {
    let path = resolve_world("TEXTID.ZZT").expect(
        "committed fixture TEXTID.ZZT is missing; run cargo run --example make_textid_world",
    );
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let world = parse_world(&bytes)
        .unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()));

    assert_eq!(world.boards.len(), 1, "TEXTID.ZZT must have one board");
    assert_eq!(world.info.name.as_bytes(), b"TEXTID");
    assert_eq!(world.info.health, 100);
    assert_eq!(world.info.ammo, 0);

    let board = &world.boards[0];
    assert_eq!(board.name.as_bytes(), b"TEXTID");
    assert_eq!(board.info.max_shots, 255);
    assert_eq!(board.stats.len(), 2, "TEXTID.ZZT must have two stats");

    let player = &board.stats[0];
    assert_eq!((player.x, player.y), (30, 11));
    assert_eq!(player.p1, 2);

    // The `@music` object queues the corpus `#play` pattern on touch.
    let object = &board.stats[1];
    assert_eq!((object.x, object.y), (30, 10));
    assert_eq!(object.p1, 2);
    assert_eq!(
        object.data, b"@music\r:touch\r#play t0923s09230i0303\r#end\r",
        "object program"
    );

    // Element 246 is outside `ElementDefs` but the tile color byte is the
    // character (`SRC/GAME.PAS:383-392`).
    for (offset, character) in b"KRYPTONITE".iter().enumerate() {
        let tile = board.tiles[4][9 + offset];
        assert_eq!(tile.element, 246, "text tile at x={}", 10 + offset);
        assert_eq!(
            tile.color,
            *character,
            "text character at x={}",
            10 + offset
        );
    }

    assert_eq!(board.tiles[10][29].element, E_PLAYER, "player tile");
    assert_eq!(board.tiles[9][29].element, E_OBJECT, "object tile");

    for x in 0..BOARD_WIDTH {
        assert_eq!(board.tiles[0][x].element, E_NORMAL, "top border at x={x}");
        assert_eq!(
            board.tiles[BOARD_HEIGHT - 1][x].element,
            E_NORMAL,
            "bottom border at x={x}"
        );
    }
    for (y, row) in board.tiles.iter().enumerate() {
        assert_eq!(row[0].element, E_NORMAL, "left border at y={y}");
        assert_eq!(
            row[BOARD_WIDTH - 1].element,
            E_NORMAL,
            "right border at y={y}"
        );
    }

    assert_eq!(
        serialize_world(&world).unwrap(),
        bytes,
        "the fixture must round-trip through parse_world/serialize_world"
    );
    assert_eq!(
        harness::sha256(&bytes),
        "6bf0b751434bf964df56e986ba3624359e3a4165a332f02b784dad1995a8afe1",
        "TEXTID.ZZT changed; regenerate it with cargo run --example make_textid_world"
    );
}

#[test]
fn traces_cover_the_phase_one_scenarios() {
    let traces = discover_traces(&trace_directory())
        .unwrap_or_else(|error| panic!("cannot discover traces: {error}"));
    let names: Vec<String> = traces
        .iter()
        .map(|path| {
            load_trace(path)
                .unwrap_or_else(|error| panic!("cannot load {}: {error}", path.display()))
                .name
        })
        .collect();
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

    let scroll = load_trace(&trace_directory().join("demo-scroll-text.json")).unwrap();
    assert!(
        scroll
            .checkpoints
            .iter()
            .any(|checkpoint| checkpoint.regions.contains(&Region::TextWindow)),
        "scroll trace must check the text-window region"
    );
    let oop = load_trace(&trace_directory().join("demo-oop-text.json")).unwrap();
    assert!(
        oop.checkpoints
            .iter()
            .any(|checkpoint| checkpoint.regions.contains(&Region::TextWindow)),
        "OOP trace must check the text-window region"
    );
    assert!(
        oop.checkpoints.iter().any(|checkpoint| {
            checkpoint.state
                && checkpoint.expected_state.is_some()
                && checkpoint.regions.contains(&Region::TextWindow)
        }),
        "OOP trace must dump state while the text window is open"
    );

    let rng = load_trace(&trace_directory().join("rng-lion.json")).unwrap();
    assert!(
        rng.checkpoints
            .iter()
            .all(|checkpoint| checkpoint.state && checkpoint.expected_state.is_some()),
        "rng-lion must dump state at every checkpoint"
    );
}

// VG-001 Phase 3 B10: the committed trace directory covers every Workstream B
// scenario, including the synthetic `ARENA`/`DUP`/`TIMER` rows. This is the
// explicit coverage list the oracle run relies on, and it is cross-checked
// against the scenario table so a dropped or renamed row fails in CI instead of
// being skipped.
#[test]
fn traces_cover_the_phase_three_scenarios() {
    let traces = discover_traces(&trace_directory())
        .unwrap_or_else(|error| panic!("cannot discover traces: {error}"));
    let names: BTreeSet<String> = traces
        .iter()
        .map(|path| {
            load_trace(path)
                .unwrap_or_else(|error| panic!("cannot load {}: {error}", path.display()))
                .name
        })
        .collect();

    let expected: BTreeSet<&str> = [
        "oop-end",
        "oop-play",
        "oop-send-put-become-die",
        "oop-bind",
        "oop-zap-restore",
        "oop-change",
        "text-scroll-open-close",
        "text-oop-menu",
        "board-edge",
        "board-passage",
        "combat-enemy-attack",
        "combat-player-shot",
        "combat-ricochet",
        "stat-duplicator",
        "stat-change",
        "timer-message",
        "timer-star",
        "timer-blink-wall",
        "save-load",
        "textid-play",
    ]
    .into_iter()
    .collect();
    assert_eq!(
        expected.len(),
        20,
        "the Phase 3 coverage list must cover all 20 scenarios"
    );
    for name in &expected {
        assert!(
            names.contains(*name),
            "missing Phase 3 trace {name}; run regenerate_trace_matrix"
        );
    }

    let matrix = load_matrix(&matrix_path())
        .unwrap_or_else(|error| panic!("cannot load the scenario table: {error}"));
    let matrix_ids: BTreeSet<&str> = matrix
        .scenarios
        .iter()
        .map(|scenario| scenario.id.as_str())
        .collect();
    assert_eq!(
        matrix_ids, expected,
        "the coverage list and the scenario table drifted"
    );
}

// VG-001 Phase 3 B6: the combat traces pin the player shot, the ricochet
// reversal, and the enemy attack's damage/score.
//
// Reference: `ElementPlayerTick` shoots on Shift+direction, calls `BoardShoot`,
// and decrements ammo after a successful shot (`SRC/ELEMENTS.PAS:1351-1383`);
// `BoardShoot` adds the bullet stat with `P1 = SHOT_SOURCE_PLAYER`, `P2 = 100`,
// and the shot step (`SRC/GAME.PAS:1246-1258`). `ElementBulletTick` reverses
// `StepX`/`StepY` on the first ricochet try and retries the move
// (`SRC/ELEMENTS.PAS:340-378`). A player bullet that hits a destructible enemy
// scores its value and `BoardAttack` removes both the bullet and the target
// (`SRC/ELEMENTS.PAS:1351-1379`, `SRC/GAME.PAS:1224-1244`). A lion that steps
// into the player calls `BoardAttack`, and `DamageStat(0)` subtracts 10 health
// and displays `Ouch!` (`SRC/ELEMENTS.PAS:85-101`, `SRC/GAME.PAS:1163-1198`).
#[test]
fn combat_traces_pin_the_shot_ricochet_and_enemy_damage() {
    // `combat-player-shot`: the tick-1 Shift+Right spends one ammo and adds the
    // player bullet; the P1=9 lion seeks into the bullet row and is hit at
    // tick 5.
    let shot = load_trace(&trace_directory().join("combat-player-shot.json"))
        .expect("combat-player-shot trace loads");
    assert_eq!(shot.world, "ARENA.ZZT");
    assert_eq!(shot.board, 0);
    assert_eq!(shot.player, Some((30, 12)));
    assert_eq!(shot.events.len(), 1);
    assert_eq!(shot.events[0].tick, 1);
    assert_eq!(shot.events[0].key, "Shift+Right");
    assert_eq!(
        shot.checkpoint_ticks(),
        vec![0, 1, 6],
        "shot checkpoints are before/during/after"
    );

    match resolve_world(&shot.world) {
        Some(world_path) => {
            let bytes = std::fs::read(&world_path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", world_path.display()));
            let world = parse_world(&bytes)
                .unwrap_or_else(|error| panic!("cannot parse {}: {error}", world_path.display()));
            let replay = replay(&world, &world_path, &shot)
                .unwrap_or_else(|error| panic!("combat-player-shot replay failed: {error}"));

            let during = replay.states.get(&1).expect("tick-1 state");
            let during_world = state_world_fields(during);
            assert_eq!(during_world[0], 9, "one ammo spent");
            let bullet = state_stat_fields(during, 2).expect("bullet stat at tick 1");
            assert_eq!((bullet[0], bullet[1]), (32, 12), "bullet moved east");
            assert_eq!((bullet[2], bullet[3]), (1, 0), "bullet step east");
            assert_eq!(bullet[5], 0, "P1 is SHOT_SOURCE_PLAYER");
            assert_eq!(bullet[6], 100, "bullet P2 starts at 100");

            let after = replay.states.get(&6).expect("tick-6 state");
            let after_world = state_world_fields(after);
            assert_eq!(after_world[0], 9, "ammo stays spent");
            assert_eq!(after_world[7], 1, "the lion scores one point");
            assert!(
                state_stat_fields(after, 1).is_none(),
                "the lion stat is removed"
            );
            assert!(
                state_stat_fields(after, 2).is_none(),
                "the bullet stat is removed"
            );
            assert_eq!(
                replay.engine.board().stats.len(),
                1,
                "only the player remains"
            );
            assert_eq!(
                replay.engine.tile(36, 12).map(|tile| tile.element),
                Some(E_EMPTY),
                "the vacated lion tile is restored"
            );
            assert_eq!(replay.engine.info().ammo, 9);
            assert_eq!(replay.engine.info().score, 1);
        }
        None => panic!(
            "committed fixture ARENA.ZZT is missing; run cargo run --example make_arena_world"
        ),
    }

    // `combat-ricochet`: the tick-1 shot reaches the ricochet tile at (35,10)
    // on tick 4; the bullet reverses before entering it and continues west.
    let ricochet = load_trace(&trace_directory().join("combat-ricochet.json"))
        .expect("combat-ricochet trace loads");
    assert_eq!(ricochet.world, "ARENA.ZZT");
    assert_eq!(ricochet.board, 0);
    assert_eq!(ricochet.player, Some((30, 10)));
    assert_eq!(ricochet.events.len(), 1);
    assert_eq!(ricochet.events[0].tick, 1);
    assert_eq!(ricochet.events[0].key, "Shift+Right");
    assert_eq!(
        ricochet.checkpoint_ticks(),
        vec![0, 4, 6],
        "ricochet checkpoints are before/during/after"
    );

    match resolve_world(&ricochet.world) {
        Some(world_path) => {
            let bytes = std::fs::read(&world_path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", world_path.display()));
            let world = parse_world(&bytes)
                .unwrap_or_else(|error| panic!("cannot parse {}: {error}", world_path.display()));
            let replay = replay(&world, &world_path, &ricochet)
                .unwrap_or_else(|error| panic!("combat-ricochet replay failed: {error}"));

            let during = replay.states.get(&4).expect("tick-4 state");
            let bullet = state_stat_fields(during, 2).expect("bullet stat at tick 4");
            assert_eq!(
                (bullet[0], bullet[1]),
                (33, 10),
                "bullet reverses before entering the ricochet"
            );
            assert_eq!((bullet[2], bullet[3]), (-1, 0), "StepX reversed");

            let after = replay.states.get(&6).expect("tick-6 state");
            let bullet = state_stat_fields(after, 2).expect("bullet stat at tick 6");
            assert_eq!((bullet[0], bullet[1]), (31, 10), "bullet continues west");
            assert_eq!((bullet[2], bullet[3]), (-1, 0));
            assert_eq!(
                replay.engine.tile(31, 10).map(|tile| tile.element),
                Some(E_BULLET),
                "bullet tile at tick 6"
            );
            assert_eq!(
                replay.engine.tile(35, 10).map(|tile| tile.element),
                Some(E_RICOCHET),
                "the ricochet tile stays in place"
            );
        }
        None => panic!(
            "committed fixture ARENA.ZZT is missing; run cargo run --example make_arena_world"
        ),
    }

    // `combat-enemy-attack`: the RNG lion steps into the player on tick 1;
    // `DamageStat(0)` subtracts 10 health, shows `Ouch!`, and removes the lion.
    let enemy = load_trace(&trace_directory().join("combat-enemy-attack.json"))
        .expect("combat-enemy-attack trace loads");
    assert_eq!(enemy.world, "RNG.ZZT");
    assert_eq!(enemy.checkpoint_ticks(), vec![0, 2]);
    let world_path =
        resolve_world(&enemy.world).expect("RNG.ZZT is a committed fixture and must be present");
    let bytes = std::fs::read(&world_path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", world_path.display()));
    let world = parse_world(&bytes)
        .unwrap_or_else(|error| panic!("cannot parse {}: {error}", world_path.display()));
    let replay = replay(&world, &world_path, &enemy)
        .unwrap_or_else(|error| panic!("combat-enemy-attack replay failed: {error}"));

    let after = replay.states.get(&2).expect("tick-2 state");
    let after_world = state_world_fields(after);
    assert_eq!(after_world[2], 90, "DamageStat(0) subtracts 10 health");
    assert_eq!(after_world[7], 0, "being hit does not score");
    let timer = state_stat_fields(after, 1).expect("Ouch! message timer");
    assert_eq!((timer[0], timer[1]), (0, 0), "message timer at (0,0)");
    assert_eq!(
        replay.engine.board().stats.len(),
        2,
        "player plus the message timer"
    );
    assert!(
        replay
            .engine
            .board()
            .stats
            .iter()
            .all(|stat| stat.x != 31 || stat.y != 12),
        "the lion stat is removed"
    );
    assert_eq!(replay.engine.info().health, 90);
}

// VG-001 Phase 3 B7: the stat traces pin the `#CHANGE` stat shift and a
// duplicator copy.
//
// Reference: `OopChangeTilesInBounds` rewrites every matching tile and
// `OopPlaceTile` calls `AddStat` for each changed tile whose element has a
// cycle (`SRC/OOP.PAS:407-436`, `757-771`); the default template starts at
// `DataPos = 0` with the element's default cycle (`SRC/GAME.PAS:898-925`).
// `ElementDuplicatorTick` advances `P1` while it is at most 4, then duplicates
// the stat in front of it into the empty tile behind it and recomputes
// `Cycle := (9 - P2) * 3` (`SRC/ELEMENTS.PAS:963-1008`). `AddStat` copies the
// live source stat, resets `DataPos := 0`, and copies the program bytes
// (`SRC/GAME.PAS:898-925`); the appended stat is ticked in the same cycle, and
// `ElementObjectTick` runs only while `DataPos >= 0`, so the copied `@copy`
// object executes its `#end` and leaves `DataPos` at -1
// (`SRC/ELEMENTS.PAS:932-947`).
#[test]
fn stat_traces_pin_the_tile_change_shift_and_duplicator_copy() {
    // `stat-change`: the CAVES board 14 object's TOUCH label changes every gem
    // tile to a tiger and dies. `OopPlaceTile` adds a tiger stat for each
    // changed tile, and `#DIE` removes the object, so the stat array shifts.
    let change =
        load_trace(&trace_directory().join("stat-change.json")).expect("stat-change trace loads");
    assert_eq!(change.world, "CAVES.ZZT");
    assert_eq!(change.board, 14);
    assert_eq!(change.player, Some((20, 22)));
    assert_eq!(change.events.len(), 1);
    assert_eq!(change.events[0].key, "Right");
    assert_eq!(change.checkpoint_ticks(), vec![0, 2]);
    assert_ne!(
        change.checkpoints[0].expected_state, change.checkpoints[1].expected_state,
        "stat-change must pin distinct before/after states"
    );

    match resolve_world(&change.world) {
        Some(world_path) => {
            let bytes = std::fs::read(&world_path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", world_path.display()));
            let world = parse_world(&bytes)
                .unwrap_or_else(|error| panic!("cannot parse {}: {error}", world_path.display()));
            let replay = replay(&world, &world_path, &change)
                .unwrap_or_else(|error| panic!("stat-change replay failed: {error}"));

            let initial = &world.boards[14];
            let initial_tigers = initial
                .tiles
                .iter()
                .flatten()
                .filter(|tile| tile.element == E_TIGER)
                .count();
            let after = replay.engine.board();
            let after_tigers = after
                .tiles
                .iter()
                .flatten()
                .filter(|tile| tile.element == E_TIGER)
                .count();
            assert!(
                after_tigers > initial_tigers,
                "the TOUCH label changes gem tiles to tigers"
            );
            // One stat per changed tile is added (`AddStat`) and the object
            // that ran `#DIE` is removed (`RemoveStat`), so the array shifts.
            assert_eq!(
                after.stats.len(),
                initial.stats.len() - 1 + (after_tigers - initial_tigers),
                "the stat array grows by the new tiger stats and loses the object"
            );
            for stat in &after.stats {
                let tile = after.tiles[(stat.y - 1) as usize][(stat.x - 1) as usize];
                if tile.element == E_TIGER {
                    // `ElementDefs[42].Cycle := 2` (`SRC/ELEMENTS.PAS:1608`);
                    // `OopPlaceTile` passes it to `AddStat` with a default
                    // template, so `DataPos` starts at 0 (`SRC/GAME.PAS:908`).
                    assert_eq!(stat.cycle, 2, "new tiger stat cycle");
                    assert_eq!(stat.data_pos, 0, "new tiger stat DataPos");
                    assert!(stat.data.is_empty(), "new tiger stat has no program");
                }
            }
        }
        None => println!(
            "trace_replay skip: stat-change needs local world CAVES.ZZT (test-worlds/ is untracked)"
        ),
    }

    // `stat-duplicator`: the DUP.ZZT fixture's duplicator at (20,12) copies the
    // stationary @copy object at (21,12) into (19,12) on the tick-16 cycle.
    let duplicator = load_trace(&trace_directory().join("stat-duplicator.json"))
        .expect("stat-duplicator trace loads");
    assert_eq!(duplicator.world, "DUP.ZZT");
    assert_eq!(duplicator.board, 0);
    assert_eq!(duplicator.player, Some((30, 12)));
    assert!(duplicator.events.is_empty());
    assert_eq!(duplicator.checkpoint_ticks(), vec![0, 16]);
    for checkpoint in &duplicator.checkpoints {
        assert!(
            checkpoint.state,
            "stat-duplicator tick {} must dump state",
            checkpoint.tick
        );
        assert!(
            checkpoint
                .expected_state
                .as_deref()
                .is_some_and(|hash| !hash.is_empty()),
            "stat-duplicator tick {} must pin the state hash",
            checkpoint.tick
        );
    }
    assert_ne!(
        duplicator.checkpoints[0].expected_state, duplicator.checkpoints[1].expected_state,
        "stat-duplicator must pin distinct before/after states"
    );

    match resolve_world(&duplicator.world) {
        Some(world_path) => {
            let bytes = std::fs::read(&world_path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", world_path.display()));
            let world = parse_world(&bytes)
                .unwrap_or_else(|error| panic!("cannot parse {}: {error}", world_path.display()));
            let replay = replay(&world, &world_path, &duplicator)
                .unwrap_or_else(|error| panic!("stat-duplicator replay failed: {error}"));
            let program = b"@copy\r#end\r";

            // Tick 0 is the loaded world before any cycle: player, duplicator,
            // and the source object.
            let initial = &world.boards[0];
            assert_eq!(initial.stats.len(), 3, "player, duplicator, source object");
            let source = &initial.stats[2];
            assert_eq!((source.x, source.y), (21, 12));
            assert_eq!(source.data.as_slice(), program);
            assert_eq!(source.data_pos, 0, "the source has not run yet");
            assert_eq!((source.follower, source.leader), (0, 0));
            let duplicator_stat = &initial.stats[1];
            assert_eq!((duplicator_stat.x, duplicator_stat.y), (20, 12));
            assert_eq!(
                (duplicator_stat.step_x, duplicator_stat.step_y),
                (1, 0),
                "the duplicator faces east"
            );
            assert_eq!(duplicator_stat.p2, 8);
            assert_eq!(duplicator_stat.p1, 0, "the animation has not advanced");
            assert_eq!(initial.tiles[11][18].element, E_EMPTY, "back tile");
            assert_eq!(initial.tiles[11][19].element, E_DUPLICATOR);
            assert_eq!(initial.tiles[11][20].element, E_OBJECT);

            let after = replay.engine.board();
            assert_eq!(
                after.stats.len(),
                4,
                "the copy is appended to the stat array"
            );
            let copy = &after.stats[3];
            assert_eq!((copy.x, copy.y), (19, 12), "the copy fills the back tile");
            assert_eq!(
                copy.data.as_slice(),
                program,
                "the program bytes are copied"
            );
            // The appended stat ticks in the same cycle and runs `#end`, so the
            // copied object's `DataPos` is -1 (`SRC/ELEMENTS.PAS:932-947`).
            assert_eq!(copy.data_pos, -1, "the copy ran its #end");
            assert_eq!(copy.cycle, 1, "the source cycle is copied");
            assert_eq!((copy.follower, copy.leader), (0, 0), "copied links");
            assert_eq!(copy.p1, 2, "the object character is copied");
            assert_eq!((copy.step_x, copy.step_y), (0, 0));
            assert_eq!((copy.under.element, copy.under.color), (E_EMPTY, 0x0F));
            assert_eq!(after.tiles[11][18].element, E_OBJECT, "the copy tile");
            assert_eq!(
                after.tiles[11][19].element, E_DUPLICATOR,
                "the duplicator tile"
            );
            assert_eq!(after.tiles[11][20].element, E_OBJECT, "the source tile");
            assert_eq!(
                (after.stats[1].p1, after.stats[1].cycle),
                (0, 3),
                "the duplicator resets P1 and recomputes Cycle"
            );
            assert_eq!(
                after.stats[2].data_pos, -1,
                "the source object ran its #end at tick 1"
            );
            assert_eq!(
                replay.engine.tile(19, 12).map(|tile| tile.element),
                Some(E_OBJECT)
            );
        }
        None => {
            panic!("committed fixture DUP.ZZT is missing; run cargo run --example make_dup_world")
        }
    }
}

/// Reads the first ten numeric fields of the canonical `world` record:
/// ammo, gems, health, current_board, torches, torch_ticks, energizer_ticks,
/// score, board_time_sec, board_time_hsec (`docs/spec/phase-b.md`).
fn state_world_fields(text: &str) -> Vec<i64> {
    text.lines()
        .find(|line| line.starts_with("world "))
        .expect("state dump has a world record")
        .split_whitespace()
        .skip(1)
        .take(10)
        .map(|token| token.parse().expect("world field is numeric"))
        .collect()
}

/// Reads the numeric fields of `stat <index>`: x, y, StepX, StepY, Cycle, P1,
/// P2, P3, Follower, Leader, Under element/color, DataPos, DataLen.
fn state_stat_fields(text: &str, index: usize) -> Option<Vec<i64>> {
    let prefix = format!("stat {index} ");
    text.lines()
        .find(|line| line.starts_with(&prefix))
        .map(|line| {
            line.split_whitespace()
                .skip(2)
                .map(|token| token.parse().expect("stat field is numeric"))
                .collect()
        })
}

// VG-001 Phase 3 B5: the two `transition` traces pin the destination tile,
// stat 0's `Under`, the board start position, and the reset board time.
//
// Reference: `BoardChange` restores stat 0's player tile and saves the old
// board before loading the target (`SRC/GAME.PAS:270-276`); `BoardEnter` copies
// stat 0's position into `StartPlayerX/Y` and resets `BoardTimeSec`
// (`SRC/GAME.PAS:1307-1319`); `ElementBoardEdgeTouch` enters the neighbor at
// the matching edge coordinate (`SRC/ELEMENTS.PAS:1213-1254`);
// `BoardPassageTeleport` clears the loaded board's stat-0 tile, moves stat 0 to
// the last passage with the same color without changing its `Under`, and sets
// `GamePaused` (`SRC/GAME.PAS:1321-1349`).
//
// Timing: the tick-1 key is handled before the tick, so the after checkpoint at
// tick 1 is the post-tick state. The trace harness ticks with 0 elapsed
// hundredths (`Engine::tick`), so `BoardTimeSec` stays at the `BoardEnter`
// value; the reset itself is pinned by
// `engine::tests::snapshots::begin_play_updates_the_start_position_and_board_time`.
#[test]
fn transition_traces_pin_destination_tile_under_start_and_board_time() {
    struct Expected {
        name: &'static str,
        start_board: i16,
        destination_board: i16,
        player: (i16, i16),
        tile_element: u8,
        tile_color: u8,
        under: (u8, u8),
    }

    let cases = [
        // `DEMO` board 5 has south neighbor 12; Down from the bottom row enters
        // at (30,1), and `MoveStat` makes that tile the player with `Under`
        // set to the destination entry tile.
        Expected {
            name: "board-edge",
            start_board: 5,
            destination_board: 12,
            player: (30, 1),
            tile_element: E_PLAYER,
            tile_color: 0x1F,
            under: (E_EMPTY, 0x0D),
        },
        // `DEMO` board 1's passage at (39,12) points at board 5; the matching
        // white passage there is (39,12). `BoardPassageTeleport` leaves the
        // passage tile and stat 0's loaded `Under` unchanged.
        Expected {
            name: "board-passage",
            start_board: 1,
            destination_board: 5,
            player: (39, 12),
            tile_element: E_PASSAGE,
            tile_color: 0x7F,
            under: (E_EMPTY, 0x00),
        },
    ];

    for case in cases {
        let trace = load_trace(&trace_directory().join(format!("{}.json", case.name)))
            .unwrap_or_else(|error| panic!("cannot load {}: {error}", case.name));
        assert_eq!(trace.board, case.start_board, "{} start board", case.name);
        assert_eq!(
            trace.checkpoints.len(),
            2,
            "{} needs before/after checkpoints",
            case.name
        );
        for checkpoint in &trace.checkpoints {
            assert!(
                checkpoint.state,
                "{} tick {} must dump state",
                case.name, checkpoint.tick
            );
            assert!(
                checkpoint
                    .expected_state
                    .as_deref()
                    .is_some_and(|hash| !hash.is_empty()),
                "{} tick {} must pin the state hash",
                case.name,
                checkpoint.tick
            );
        }
        assert_ne!(
            trace.checkpoints[0].expected_state, trace.checkpoints[1].expected_state,
            "{} must pin distinct before/after states",
            case.name
        );

        let world_path = resolve_world(&trace.world)
            .unwrap_or_else(|| panic!("{} needs world {}", case.name, trace.world));
        let bytes = std::fs::read(&world_path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", world_path.display()));
        let world = parse_world(&bytes)
            .unwrap_or_else(|error| panic!("cannot parse {}: {error}", world_path.display()));
        let replay = replay(&world, &world_path, &trace)
            .unwrap_or_else(|error| panic!("{} replay failed: {error}", case.name));
        let engine = &replay.engine;

        assert_eq!(
            engine.info().current_board,
            case.destination_board,
            "{} destination board",
            case.name
        );
        assert_eq!(
            engine.player_position(),
            case.player,
            "{} destination tile",
            case.name
        );
        let player = &engine.board().stats[0];
        assert_eq!(
            (player.under.element, player.under.color),
            case.under,
            "{} stat 0 Under",
            case.name
        );
        let tile = engine
            .tile(case.player.0, case.player.1)
            .unwrap_or_else(|| panic!("{} destination tile is off the board", case.name));
        assert_eq!(
            (tile.element, tile.color),
            (case.tile_element, case.tile_color),
            "{} destination tile element/color",
            case.name
        );
        assert_eq!(
            (
                engine.board().info.start_player_x,
                engine.board().info.start_player_y
            ),
            (case.player.0 as u8, case.player.1 as u8),
            "{} board start position",
            case.name
        );
        assert_eq!(
            engine.info().board_time_sec,
            0,
            "{} board time reset",
            case.name
        );
        assert_eq!(
            engine.info().board_time_hsec,
            0,
            "{} board hundredths reset",
            case.name
        );
    }
}

// VG-001 Phase 3 B8: the timer traces pin the message-timer phase and the
// rendered message line, the star `P2`/seek phase, and the blink-wall
// countdown/ray.
//
// Reference: `DisplayMessage` stores `P2 := ticks div (TickTimeDuration + 1)`
// (`SRC/GAME.PAS:1149-1160`) and `ElementMessageTimerTick` writes
// `' '+Message+' '` at `(60 - Length(Message)) div 2` on row 24 with color
// `9 + (P2 mod 7)` using the pre-decrement `P2` (`SRC/ELEMENTS.PAS:62-78`).
// `ElementStarTick` decrements the byte `P2`, redraws on an odd value, and
// seeks/moves on an even value (`SRC/ELEMENTS.PAS:677-700`); `P2` is a byte, so
// a zero wraps to 255 (`DIV-136`). `ElementBlinkWallTick` loads
// `P3 := P1 + 1`, counts down to 1, writes the ray, and sets
// `P3 := P2 * 2 + 1` (`SRC/ELEMENTS.PAS:802-876`).
#[test]
fn timer_traces_pin_the_message_phase_star_p2_and_blink_wall_ray() {
    // `timer-message`: the tick-1 Down collects the DEMO board-2 ammo and
    // creates the 200-tick message timer. With speed 4 the tick duration is 8
    // (`SRC/GAME.PAS:1511`), so `P2 = 200 div 9 = 22`; the creation-cycle tick
    // decrements it to 21 and writes the line with the pre-decrement color
    // (`9 + 22 mod 7 = 10`). Tick 3 has counted down to 19 and redraws with
    // `9 + 20 mod 7 = 15`.
    let message =
        load_trace(&trace_directory().join("timer-message.json")).expect("timer-message trace");
    assert_eq!(message.world, "DEMO.ZZT");
    assert_eq!(message.board, 2);
    assert_eq!(message.events.len(), 1);
    assert_eq!(message.events[0].tick, 1);
    assert_eq!(message.events[0].key, "Down");
    assert_eq!(message.checkpoint_ticks(), vec![0, 1, 3]);
    let world_path =
        resolve_world(&message.world).expect("DEMO.ZZT is a committed fixture and must be present");
    let bytes = std::fs::read(&world_path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", world_path.display()));
    let world = parse_world(&bytes)
        .unwrap_or_else(|error| panic!("cannot parse {}: {error}", world_path.display()));
    let message_replay = replay(&world, &world_path, &message)
        .unwrap_or_else(|error| panic!("timer-message replay failed: {error}"));

    let tick1 = message_replay
        .states
        .get(&1)
        .expect("timer-message tick-1 state");
    assert_eq!(state_world_fields(tick1)[0], 5, "the ammo pickup adds 5");
    let timer = state_stat_at(tick1, 0, 0).expect("message timer stat at (0,0)");
    assert_eq!(timer[4], 1, "message timer cycle");
    assert_eq!(timer[6], 21, "P2 after the creation-cycle tick (22 - 1)");
    assert_eq!(
        (timer[10], timer[11]),
        (i64::from(E_BOARD_EDGE), 0),
        "the timer Under is the board edge tile (DIV-150)"
    );

    let tick3 = message_replay
        .states
        .get(&3)
        .expect("timer-message tick-3 state");
    let timer = state_stat_at(tick3, 0, 0).expect("message timer stat at (0,0)");
    assert_eq!(timer[6], 19, "P2 counts down each cycle");

    let (row, _, left, _) = Region::Message.bounds();
    let screen1 = message_replay
        .snapshots
        .get(&1)
        .expect("timer-message tick-1 screen");
    let message_row = &screen1.rows[row];
    assert_eq!(message_row[left + 12].character, b' ', "leading space");
    let rendered: String = (left + 13..=left + 47)
        .map(|x| message_row[x].character as char)
        .collect();
    assert_eq!(rendered, "Ammunition - 5 shots per container.");
    assert_eq!(message_row[left + 48].character, b' ', "trailing space");
    assert_eq!(
        message_row[left + 13].attribute,
        0x0A,
        "tick-1 color is 9 + (22 mod 7) (SRC/ELEMENTS.PAS:67)"
    );

    let screen3 = message_replay
        .snapshots
        .get(&3)
        .expect("timer-message tick-3 screen");
    assert_eq!(
        screen3.rows[row][left + 13].attribute,
        0x0F,
        "tick-3 color is 9 + (20 mod 7) (SRC/ELEMENTS.PAS:67)"
    );
    assert_eq!(
        message_replay.engine.message_state(),
        Some(("Ammunition - 5 shots per container.".to_string(), 0x0F)),
        "the live message line keeps the last timer tick's pre-decrement phase"
    );

    // `timer-star`: the TIMER.ZZT fixture loads a star at (35,12) with P2=20.
    // `TransitionDrawToBoard` draws every tile after load, so the loaded star
    // color advances once to $09 (DIV-162); tick 1 is the odd-P2 draw and tick
    // 2 seeks west and moves to (34,12) with P2=18 and color $0B.
    let star = load_trace(&trace_directory().join("timer-star.json")).expect("timer-star trace");
    assert_eq!(star.world, "TIMER.ZZT");
    assert_eq!(star.board, 0);
    assert!(star.events.is_empty());
    assert_eq!(star.checkpoint_ticks(), vec![0, 2]);
    match resolve_world(&star.world) {
        Some(world_path) => {
            let bytes = std::fs::read(&world_path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", world_path.display()));
            let world = parse_world(&bytes)
                .unwrap_or_else(|error| panic!("cannot parse {}: {error}", world_path.display()));
            let star_replay = replay(&world, &world_path, &star)
                .unwrap_or_else(|error| panic!("timer-star replay failed: {error}"));

            let tick0 = star_replay.states.get(&0).expect("timer-star tick-0 state");
            let fields = state_stat_fields(tick0, 1).expect("star stat at tick 0");
            assert_eq!((fields[0], fields[1]), (35, 12), "star start position");
            assert_eq!((fields[2], fields[3]), (0, 0), "star starts still");
            assert_eq!(fields[4], 1, "star cycle");
            assert_eq!(fields[6], 20, "star P2 starts at 20");
            assert_eq!(
                state_row_cell(tick0, 12, 35),
                Some((i64::from(E_STAR), 9)),
                "the initial transition draw advances the star color once (DIV-162)"
            );

            let tick2 = star_replay.states.get(&2).expect("timer-star tick-2 state");
            let fields = state_stat_fields(tick2, 1).expect("star stat at tick 2");
            assert_eq!(
                (fields[0], fields[1]),
                (34, 12),
                "the even-P2 seek moves the star west"
            );
            assert_eq!((fields[2], fields[3]), (-1, 0), "StepX/StepY seek west");
            assert_eq!(fields[6], 18, "P2 counts down two ticks");
            assert_eq!(
                state_row_cell(tick2, 12, 34),
                Some((i64::from(E_STAR), 11)),
                "odd draw + move redraw advance the color twice more"
            );
            assert_eq!(
                state_row_cell(tick2, 12, 35),
                Some((i64::from(E_EMPTY), 0x0F)),
                "the vacated star tile restores the empty Under tile"
            );
        }
        None => panic!(
            "committed fixture TIMER.ZZT is missing; run cargo run --example make_timer_world"
        ),
    }

    // `timer-blink-wall`: the DEMO board-6 blink wall at (53,22) has StepX=1,
    // P1=4, and P2=4. Tick 1 loads P3 := P1 + 1 = 5, ticks 1-4 count down to 1,
    // tick 5 writes the east ray and sets P3 := P2 * 2 + 1 = 9, and tick 6
    // decrements to 8. The tick-2 checkpoint pins the countdown phase; the
    // tick-6 checkpoint pins the ray tiles.
    let blink = load_trace(&trace_directory().join("timer-blink-wall.json"))
        .expect("timer-blink-wall trace");
    assert_eq!(blink.world, "DEMO.ZZT");
    assert_eq!(blink.board, 6);
    assert!(blink.events.is_empty());
    assert_eq!(blink.checkpoint_ticks(), vec![0, 2, 6]);
    let world_path =
        resolve_world(&blink.world).expect("DEMO.ZZT is a committed fixture and must be present");
    let bytes = std::fs::read(&world_path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", world_path.display()));
    let world = parse_world(&bytes)
        .unwrap_or_else(|error| panic!("cannot parse {}: {error}", world_path.display()));
    let blink_replay = replay(&world, &world_path, &blink)
        .unwrap_or_else(|error| panic!("timer-blink-wall replay failed: {error}"));

    let tick0 = blink_replay
        .states
        .get(&0)
        .expect("timer-blink-wall tick-0 state");
    let fields = state_stat_fields(tick0, 13).expect("blink wall stat at tick 0");
    assert_eq!((fields[0], fields[1]), (53, 22), "blink wall position");
    assert_eq!((fields[2], fields[3]), (1, 0), "blink wall faces east");
    assert_eq!((fields[5], fields[6], fields[7]), (4, 4, 0), "P1/P2/P3");

    let tick2 = blink_replay
        .states
        .get(&2)
        .expect("timer-blink-wall tick-2 state");
    let fields = state_stat_fields(tick2, 13).expect("blink wall stat at tick 2");
    assert_eq!(fields[7], 3, "P3 counts down from P1 + 1");
    assert_eq!(
        state_row_cell(tick2, 22, 54).map(|(element, _)| element),
        Some(i64::from(E_EMPTY)),
        "the ray is not written during the countdown"
    );

    let tick6 = blink_replay
        .states
        .get(&6)
        .expect("timer-blink-wall tick-6 state");
    let fields = state_stat_fields(tick6, 13).expect("blink wall stat at tick 6");
    assert_eq!(fields[7], 8, "P3 is P2 * 2 + 1 after writing the ray");
    for x in 54..=59 {
        assert_eq!(
            state_row_cell(tick6, 22, x),
            Some((i64::from(E_BLINK_RAY_EW), 0x0F)),
            "blink ray tile at x={x}"
        );
    }
    assert_eq!(
        state_row_cell(tick6, 22, 53),
        Some((i64::from(E_BLINK_WALL), 0x0F)),
        "the wall tile stays in place"
    );
    assert_eq!(
        state_row_cell(tick6, 22, 60),
        Some((i64::from(E_NORMAL), 0x0E)),
        "the ray stops at the border"
    );
}

/// Saves `engine` with the reference `.SAV` writer, reloads it through
/// `WorldLoad`, and returns the loaded engine plus its state text at `tick`.
fn save_load_round_trip(engine: &Engine, tick: i16, label: &str) -> (Engine, String) {
    let directory = harness::unique_temp_dir(label);
    fs::create_dir_all(&directory)
        .unwrap_or_else(|error| panic!("cannot create {}: {error}", directory.display()));
    let path = directory.join("ROUNDTRIP.SAV");
    engine
        .save_game(&path)
        .unwrap_or_else(|error| panic!("cannot save {}: {error}", path.display()));
    let loaded = Engine::load_game(&path)
        .unwrap_or_else(|error| panic!("cannot reload {}: {error}", path.display()));
    let text = state_text(&loaded, tick);
    let _ = fs::remove_dir_all(&directory);
    (loaded, text)
}

/// Returns the `is_save` field of the canonical `world` record.
fn state_world_is_save(text: &str) -> bool {
    text.lines()
        .find(|line| line.starts_with("world "))
        .and_then(|line| line.split_whitespace().nth(11))
        .map(|value| value == "1")
        .expect("state dump has a world record")
}

/// Normalizes the two runtime fields the `.SAV` format does not carry:
///
/// - the `rng_probe` record is dropped because `WorldSave` writes only the
///   world header and board records (`SRC/GAME.PAS:763-801`); the RNG is
///   process state, so a reload starts a fresh generator;
/// - the `world` record's `is_save` field is set to `1` because the port's
///   writer forces a loadable save (`src/engine/mod.rs:2977`), while the trace
///   starts unpaused and the reference sets `IsSave` only on the first
///   successful unpause (`SRC/GAME.PAS:1566`).
fn saved_state_equivalent(text: &str) -> Vec<String> {
    normalize_state(text)
        .into_iter()
        .filter(|line| !line.starts_with("rng_probe "))
        .map(|line| {
            if let Some(rest) = line.strip_prefix("world ") {
                let mut fields: Vec<&str> = rest.split_whitespace().collect();
                fields[10] = "1";
                format!("world {}", fields.join(" "))
            } else {
                line
            }
        })
        .collect()
}

// VG-001 Phase 3 B9: the `save-load` trace saves the `CAVES` board-14
// `#CHANGE` state through the existing `.SAV` writer and reloads it through
// `Engine::load_game`.
//
// Reference: `WorldSave` writes the world header (`World.Info`) and every
// board's runtime record (`SRC/GAME.PAS:763-801`); `BoardClose` is the live
// board snapshot, including the stat array, `DataPos`, and program bytes
// (`SRC/GAME.PAS:152-213`). `WorldLoad` reads the same layout and `BoardEnter`
// refreshes the start position from stat 0 and resets the board clock
// (`SRC/GAME.PAS:691-761`, `1307-1319`). The save format carries no RNG state,
// so `rng_probe` is a documented omission (`docs/spec/phase-b.md`); `IsSave` is
// forced by the port's writer as a loadable-save guarantee
// (`src/engine/mod.rs:2977`), matching the live game's unpause assignment
// (`SRC/GAME.PAS:1566`).
#[test]
fn save_load_trace_round_trips_the_runtime_state() {
    let trace =
        load_trace(&trace_directory().join("save-load.json")).expect("save-load trace loads");
    assert_eq!(trace.world, "CAVES.ZZT");
    assert_eq!(trace.board, 14);
    assert_eq!(trace.player, Some((20, 22)));
    assert_eq!(trace.events.len(), 1);
    assert_eq!(trace.events[0].tick, 1);
    assert_eq!(trace.events[0].key, "Right");
    assert_eq!(trace.checkpoint_ticks(), vec![0, 2]);
    assert_eq!(
        trace.checkpoints.len(),
        3,
        "save-load has before, save, and after checkpoints"
    );
    // The save and after roles share the tick-2 checkpoint: the oracle writes
    // one `<tick>.bin`/`<tick>.state` pair and the differential test reads it
    // for both roles. Keep the committed trace byte-stable.
    assert_eq!(trace.checkpoints[1].tick, 2);
    assert_eq!(trace.checkpoints[2].tick, 2);
    assert_eq!(
        trace.checkpoints[1].expected, trace.checkpoints[2].expected,
        "the save and after roles must pin the same region hashes"
    );
    assert_eq!(
        trace.checkpoints[1].expected_state, trace.checkpoints[2].expected_state,
        "the save and after roles must pin the same state hash"
    );
    assert_ne!(
        trace.checkpoints[0].expected_state, trace.checkpoints[1].expected_state,
        "the tick-1 touch must alter the runtime state"
    );

    match resolve_world(&trace.world) {
        Some(world_path) => {
            let bytes = fs::read(&world_path)
                .unwrap_or_else(|error| panic!("cannot read {}: {error}", world_path.display()));
            let world = parse_world(&bytes)
                .unwrap_or_else(|error| panic!("cannot parse {}: {error}", world_path.display()));

            // Tick 0: the board-14 object at (21,22) still holds its program
            // and DataPos 0. Saving here pins the program-byte copy through the
            // `.SAV` round-trip.
            let mut initial_trace = trace.clone();
            initial_trace.events.clear();
            initial_trace
                .checkpoints
                .retain(|checkpoint| checkpoint.tick == 0);
            let initial = replay(&world, &world_path, &initial_trace)
                .unwrap_or_else(|error| panic!("save-load tick-0 replay failed: {error}"));
            let source = initial
                .engine
                .board()
                .stats
                .get(1)
                .expect("the board-14 object is stat 1");
            assert_eq!((source.x, source.y), (21, 22));
            assert_eq!(source.data_pos, 0, "the object has not run yet");
            assert!(
                source
                    .data
                    .windows(b"#change gem tiger".len())
                    .any(|window| window == b"#change gem tiger"),
                "the object program is loaded from the board record"
            );

            let initial_before = state_text(&initial.engine, 0);
            let (initial_loaded, initial_after) =
                save_load_round_trip(&initial.engine, 0, "save-load-initial");
            assert_eq!(
                saved_state_equivalent(&initial_before),
                saved_state_equivalent(&initial_after),
                "the tick-0 runtime state must survive the .SAV round-trip"
            );
            let reloaded_source = initial_loaded
                .board()
                .stats
                .get(1)
                .expect("the reloaded board keeps the object stat");
            assert_eq!(
                reloaded_source.data, source.data,
                "the .SAV writer copies the object program bytes"
            );
            assert_eq!(reloaded_source.data_pos, 0, "DataPos is copied");
            assert_eq!((reloaded_source.x, reloaded_source.y), (21, 22));
            assert_eq!(reloaded_source.cycle, source.cycle);
            assert_eq!(reloaded_source.under, source.under);
            assert_eq!(
                initial_loaded.board().stats.len(),
                initial.engine.board().stats.len(),
                "the tick-0 stat array is preserved"
            );
            assert!(initial_loaded.info().is_save, "a .SAV is marked as a save");

            // Tick 2: the tick-1 Right runs the object's TOUCH label, which
            // changes every gem tile to a tiger (`OopChangeTilesInBounds` /
            // `OopPlaceTile`, `SRC/OOP.PAS:407-436`, `757-771`) and removes the
            // `#DIE` object (`RemoveStat`, `SRC/GAME.PAS:927-947`).
            let replay = replay(&world, &world_path, &trace)
                .unwrap_or_else(|error| panic!("save-load replay failed: {error}"));
            let before = state_text(&replay.engine, 2);
            assert!(
                !state_world_is_save(&before),
                "the trace starts unpaused; IsSave is set on the first unpause (SRC/GAME.PAS:1566)"
            );

            let initial_tigers = world.boards[14]
                .tiles
                .iter()
                .flatten()
                .filter(|tile| tile.element == E_TIGER)
                .count();
            let after_tigers = replay
                .engine
                .board()
                .tiles
                .iter()
                .flatten()
                .filter(|tile| tile.element == E_TIGER)
                .count();
            assert!(
                after_tigers > initial_tigers,
                "the TOUCH label changes gem tiles to tigers"
            );
            assert_eq!(
                replay.engine.board().stats.len(),
                world.boards[14].stats.len() - 1 + (after_tigers - initial_tigers),
                "the stat array grows by the new tiger stats and loses the object"
            );

            let (loaded, after) = save_load_round_trip(&replay.engine, 2, "save-load-changed");
            assert!(
                state_world_is_save(&after),
                "the writer marks a .SAV for loading (src/engine/mod.rs:2977)"
            );
            assert_eq!(
                saved_state_equivalent(&before),
                saved_state_equivalent(&after),
                "the tick-2 runtime state must survive the .SAV round-trip"
            );

            assert_eq!(loaded.info().current_board, 14, "the current board");
            assert_eq!(
                loaded.player_position(),
                replay.engine.player_position(),
                "the player position"
            );
            assert_eq!(
                loaded.board().stats.len(),
                replay.engine.board().stats.len(),
                "the post-change stat array"
            );
            for (index, (expected, actual)) in replay
                .engine
                .board()
                .stats
                .iter()
                .zip(loaded.board().stats.iter())
                .enumerate()
            {
                assert_eq!(
                    (actual.x, actual.y),
                    (expected.x, expected.y),
                    "stat {index} position"
                );
                assert_eq!(
                    (actual.step_x, actual.step_y),
                    (expected.step_x, expected.step_y),
                    "stat {index} step"
                );
                assert_eq!(actual.cycle, expected.cycle, "stat {index} cycle");
                assert_eq!(
                    (actual.p1, actual.p2, actual.p3),
                    (expected.p1, expected.p2, expected.p3),
                    "stat {index} P1/P2/P3"
                );
                assert_eq!(
                    (actual.follower, actual.leader),
                    (expected.follower, expected.leader),
                    "stat {index} links"
                );
                assert_eq!(actual.under, expected.under, "stat {index} Under tile");
                assert_eq!(actual.data_pos, expected.data_pos, "stat {index} DataPos");
                assert_eq!(actual.data, expected.data, "stat {index} program bytes");
            }

            let expected_info = replay.engine.info();
            let loaded_info = loaded.info();
            assert_eq!(loaded_info.ammo, expected_info.ammo);
            assert_eq!(loaded_info.gems, expected_info.gems);
            assert_eq!(loaded_info.health, expected_info.health);
            assert_eq!(loaded_info.torches, expected_info.torches);
            assert_eq!(loaded_info.torch_ticks, expected_info.torch_ticks);
            assert_eq!(loaded_info.energizer_ticks, expected_info.energizer_ticks);
            assert_eq!(loaded_info.score, expected_info.score);
            assert_eq!(loaded_info.keys, expected_info.keys);
            assert_eq!(loaded_info.name, expected_info.name);
            assert_eq!(loaded_info.flags, expected_info.flags);
            assert_eq!(
                loaded_info.board_time_sec, 0,
                "BoardEnter resets the board clock (SRC/GAME.PAS:1307-1319)"
            );
            assert_eq!(loaded_info.board_time_hsec, 0);
            assert_eq!(
                (
                    loaded.board().info.start_player_x,
                    loaded.board().info.start_player_y
                ),
                (
                    replay.engine.board().info.start_player_x,
                    replay.engine.board().info.start_player_y
                ),
                "BoardEnter refreshes the start position from stat 0"
            );
            assert_eq!(
                loaded.board().info.message,
                replay.engine.board().info.message
            );
            assert_eq!(
                loaded.board().info.neighbor_boards,
                replay.engine.board().info.neighbor_boards
            );
            assert_eq!(
                loaded.board().info.max_shots,
                replay.engine.board().info.max_shots
            );
            assert_eq!(
                loaded.board().info.is_dark,
                replay.engine.board().info.is_dark
            );
            assert_eq!(
                loaded.board().info.time_limit_sec,
                replay.engine.board().info.time_limit_sec
            );
            assert_eq!(loaded.board().tiles, replay.engine.board().tiles);
        }
        None => println!(
            "trace_replay skip: save-load needs local world CAVES.ZZT (test-worlds/ is untracked)"
        ),
    }
}

// DIV-169/DIV-170 differential coverage. Reference: `BoardDrawTile` draws
// every element ID `>= E_TEXT_MIN` as text (`SRC/GAME.PAS:383-392`); element
// 246 is outside `ElementDefs` but still takes the branch. The `#play` pattern
// contains a duration that truncates to zero, and the reference byte counter
// wraps it to 256 PIT ticks (`SRC/SOUNDS.PAS:196-212`, `326`).
#[test]
fn textid_trace_pins_kryptonite_text_and_zero_duration_play() {
    let trace = load_trace(&trace_directory().join("textid-play.json")).expect("textid-play trace");
    assert_eq!(trace.world, "TEXTID.ZZT");
    assert_eq!(trace.board, 0);
    assert_eq!(trace.player, Some((30, 11)));
    assert_eq!(trace.checkpoint_ticks(), vec![0, 2]);

    let world_path = resolve_world(&trace.world).unwrap_or_else(|| {
        panic!("committed fixture TEXTID.ZZT is missing; run cargo run --example make_textid_world")
    });
    let bytes = std::fs::read(&world_path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", world_path.display()));
    let world = parse_world(&bytes)
        .unwrap_or_else(|error| panic!("cannot parse {}: {error}", world_path.display()));
    let replay = replay(&world, &world_path, &trace)
        .unwrap_or_else(|error| panic!("textid-play replay failed: {error}"));

    let tick0 = replay
        .snapshots
        .get(&0)
        .expect("textid-play tick-0 snapshot");
    for (offset, character) in b"KRYPTONITE".iter().enumerate() {
        // Board (10..19, 5) is screen (9..18, 4).
        let cell = tick0.rows[4][9 + offset];
        assert_eq!(
            cell.character,
            *character,
            "element 246 at board x={} uses the tile color as its glyph",
            10 + offset
        );
        // Element 246 derives `((246 - 47) + 1) * 16 + $F`, truncated to `$8F`;
        // the terminal renderer drops the blink bit, so the snapshot is `$0F`.
        assert_eq!(
            cell.attribute, 0x0F,
            "element 246 uses the byte-truncated text attribute"
        );
    }

    let tick0_state = replay.states.get(&0).expect("textid-play tick-0 state");
    assert_eq!(
        state_row_cell(tick0_state, 5, 10),
        Some((246, i64::from(b'K'))),
        "the fixture stores element 246 with the character in the color byte"
    );

    let request = replay
        .engine
        .sounds()
        .iter()
        .find(|request| request.priority == -1)
        .expect("the #play touch queues a priority -1 request");
    let steps = request.pattern.steps();
    assert_eq!(
        steps,
        &[
            SoundStep {
                tone: 240,
                duration: 1
            },
            SoundStep {
                tone: 249,
                duration: 1
            },
            SoundStep {
                tone: 242,
                duration: 1
            },
            SoundStep {
                tone: 240,
                duration: 2
            },
            SoundStep {
                tone: 249,
                duration: 2
            },
            SoundStep {
                tone: 242,
                duration: 2
            },
            SoundStep {
                tone: 240,
                duration: 0
            },
            SoundStep {
                tone: 240,
                duration: 4
            },
            SoundStep {
                tone: 240,
                duration: 1
            },
        ],
        "the parsed pattern preserves the emitted zero-duration step"
    );

    // The independent PIT sequencer holds the zero-duration step for 256
    // ticks. The six preceding steps occupy nine PIT ticks.
    let mut sequencer = Sequencer::default();
    sequencer.replace(1, -1, steps);
    for _ in 0..9 {
        sequencer.tick();
    }
    assert_eq!(
        sequencer.tick(),
        Some(SoundStep {
            tone: 240,
            duration: 0
        }),
        "the seventh step starts on the tenth PIT tick"
    );
    for tick in 0..255 {
        assert_eq!(
            sequencer.tick(),
            None,
            "zero-duration step still sounding at extra tick {tick}"
        );
    }
    assert_eq!(
        sequencer.tick(),
        Some(SoundStep {
            tone: 240,
            duration: 4
        }),
        "the zero-duration step occupied 256 PIT ticks"
    );

    let tick2_state = replay.states.get(&2).expect("textid-play tick-2 state");
    let object = state_stat_at(tick2_state, 30, 10).expect("object stat at tick 2");
    assert_eq!(object[12], -1, "the object's #end sets DataPos to -1");
    assert_eq!(
        state_row_cell(tick2_state, 5, 10),
        Some((246, i64::from(b'K'))),
        "the text row survives the touch"
    );
}

/// Reads the `stat` record whose position is `(x, y)`, in the numeric field
/// order used by [`state_stat_fields`].
fn state_stat_at(text: &str, x: i64, y: i64) -> Option<Vec<i64>> {
    text.lines()
        .filter(|line| line.starts_with("stat "))
        .filter_map(|line| {
            let fields: Vec<i64> = line
                .split_whitespace()
                .skip(2)
                .take(14)
                .map(|token| token.parse().expect("stat field is numeric"))
                .collect();
            (fields[0] == x && fields[1] == y).then_some(fields)
        })
        .next()
}

/// Reads one `(element, color)` cell from a canonical `row <y>` record.
fn state_row_cell(text: &str, y: i16, x: i16) -> Option<(i64, i64)> {
    let line = text
        .lines()
        .find(|line| line.starts_with(&format!("row {y} ")))?;
    let token = line.split_whitespace().nth(2 + (x as usize - 1))?;
    let (element, color) = token.split_once(':')?;
    Some((element.parse().ok()?, color.parse().ok()?))
}

// Reference: `tests/harness/trace.rs` drives the same unified play-loop stepper
// as `src/tui/mod.rs` (ADR 0068, R13-T1): `P` stops before stat 1, Stage C
// modals yield before stat 1, and Shift+Right on an object window does NOT move
// stat 0.
#[test]
fn trace_harness_shares_unified_pause_modal_and_window_origin_stepper() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use zzt_port::editor::world_create;
    use zzt_port::engine::{E_OBJECT, E_PLAYER, Engine};
    use zzt_port::tui::game_flow::{GameFlow, Mode};
    use zzt_port::tui::render::ScreenBuffer;
    use zzt_port::tui::step_trace_tick;
    use zzt_port::world::{Stat, Tile};

    let mut world = world_create();
    world.boards[0].tiles[9][9] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    world.boards[0].stats[0].x = 10;
    world.boards[0].stats[0].y = 10;
    world.boards[0].tiles[9][10] = Tile {
        element: E_OBJECT,
        color: 0x0F,
    };
    world.boards[0].stats.push(Stat {
        x: 11,
        y: 10,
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
        data: b"@Obj\r#set RAN\rLine 1\rLine 2\r#end\r".to_vec(),
        shared_from: None,
        unk1: [0; 4],
        unk2: [0; 4],
    });

    // 1. Pressing `P` stops before stat 1 (`RAN` stays unset).
    let mut engine = Engine::new(&world).expect("engine");
    let mut flow = GameFlow::new(None, "Parity", 0);
    let mut last_dir = None;
    let mut screen = ScreenBuffer::rebuild(&engine);
    let mut saved = None;
    step_trace_tick(
        &mut engine,
        &mut flow,
        &mut last_dir,
        &[KeyEvent::new(KeyCode::Char('P'), KeyModifiers::NONE)],
        &mut screen,
        &mut saved,
    )
    .expect("pause tick");
    assert_eq!(flow.mode(), Mode::Paused);
    assert!(!engine.flag_set("RAN"), "trace P must stop before stat 1");

    // 2. Object window closed with Shift+Right does NOT move stat 0.
    let mut engine2 = Engine::new(&world).expect("engine2");
    let mut flow2 = GameFlow::new(None, "Parity", 0);
    let mut screen2 = ScreenBuffer::rebuild(&engine2);
    let mut saved2 = None;
    step_trace_tick(
        &mut engine2,
        &mut flow2,
        &mut last_dir,
        &[],
        &mut screen2,
        &mut saved2,
    )
    .expect("open window");
    assert!(engine2.text_window().is_some());
    step_trace_tick(
        &mut engine2,
        &mut flow2,
        &mut last_dir,
        &[KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT)],
        &mut screen2,
        &mut saved2,
    )
    .expect("close window");
    assert_eq!(
        engine2.player_position(),
        (10, 10),
        "Shift+Right on an object window must not move stat 0 in trace replay"
    );
}
