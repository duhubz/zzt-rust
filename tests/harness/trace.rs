//! JSON trace schema, port-side replay, normalization, and region hashes for
//! the VG-001 Phase 1 differential harness.
//!
//! A trace is committed under `tests/fixtures/traces/`; oracle screen dumps are
//! generated locally with the instrumented Reconstruction oracle
//! (`extras/differential/build-oracle.ps1`) and stay untracked. The port replay
//! uses the same `tui::apply_play_key` mapping as the terminal frontend
//! (`docs/adr/0047-differential-trace-harness.md`).

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use zzt_port::engine::{E_EMPTY, E_PLAYER, Engine, Rng};
use zzt_port::tui::game_flow::GameFlow;
use zzt_port::tui::render::{BoardSnapshot, RenderOptions, ScreenBuffer};
use zzt_port::tui::step_trace_tick;
use zzt_port::world::{Tile, World};

use super::json::{self, Json};
use super::snapshot::{Region, Screen, snapshot_play_with_screen};
use super::state::state_text;

/// Documented divergences and replay-determinism parameters that are normalized
/// before comparison.
///
/// The Phase 3 Workstream B traces (B3-B10) use only the `DIV-102` blink mask;
/// the remaining entries cover the Phase 1 traces and the sound/diagnostic
/// paths (`DIV-030`, `DIV-044`). `DIV-104` is a replay parameter now that the
/// port randomizes `RandSeed`/`CurrentTick` like DOS: both sides force the
/// trace's seed/start tick so the comparison is deterministic.
pub const NORMALIZATION_ALLOWLIST: &[(&str, &str)] = &[
    (
        "DIV-104",
        "trace determinism: force the same seed/start tick on both sides (closed)",
    ),
    (
        "DIV-105",
        "player_character reset: force the oracle start state",
    ),
    (
        "DIV-106",
        "text-window open/close animation: compare the completed window",
    ),
    (
        "DIV-109",
        "loading spinner frame count: compare after loading",
    ),
    (
        "DIV-102",
        "cursor/blink phase: blank cursor and blink cells",
    ),
    (
        "DIV-117",
        "paused player blink: compare a paused checkpoint after one phase",
    ),
    (
        "DIV-030",
        "sound/PC speaker vs terminal bell: compare the screen only",
    ),
    (
        "DIV-044",
        "DOS timer vs tick anchors: compare the screen only",
    ),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceEvent {
    pub tick: i16,
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checkpoint {
    pub tick: i16,
    pub regions: Vec<Region>,
    pub expected: BTreeMap<Region, String>,
    /// Opts into the canonical `<tick>.state` dump (`docs/spec/phase-b.md`).
    pub state: bool,
    /// SHA-256 of the normalized state text; not a screen region, so it never
    /// goes through `Region::parse("state")`.
    pub expected_state: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trace {
    pub name: String,
    pub world: String,
    pub board: i16,
    pub seed: u32,
    pub tick: i16,
    pub speed: u8,
    pub player: Option<(i16, i16)>,
    pub events: Vec<TraceEvent>,
    pub checkpoints: Vec<Checkpoint>,
}

impl Trace {
    pub fn max_tick(&self) -> i16 {
        self.events
            .iter()
            .map(|event| event.tick)
            .chain(self.checkpoints.iter().map(|checkpoint| checkpoint.tick))
            .max()
            .unwrap_or(0)
    }

    pub fn checkpoint_ticks(&self) -> Vec<i16> {
        let mut ticks: Vec<i16> = self
            .checkpoints
            .iter()
            .map(|checkpoint| checkpoint.tick)
            .collect();
        ticks.sort_unstable();
        ticks.dedup();
        ticks
    }

    pub fn expected_hash(&self, tick: i16, region: Region) -> Option<&str> {
        self.checkpoints
            .iter()
            .find(|checkpoint| checkpoint.tick == tick)
            .and_then(|checkpoint| checkpoint.expected.get(&region))
            .map(String::as_str)
    }

    pub fn expected_state_hash(&self, tick: i16) -> Option<&str> {
        self.checkpoints
            .iter()
            .find(|checkpoint| checkpoint.tick == tick)
            .and_then(|checkpoint| checkpoint.expected_state.as_deref())
    }

    pub fn has_state_checkpoint(&self, tick: i16) -> bool {
        self.checkpoints
            .iter()
            .any(|checkpoint| checkpoint.tick == tick && checkpoint.state)
    }
}

pub fn load_trace(path: &Path) -> Result<Trace, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("cannot read trace {}: {error}", path.display()))?;
    let root = json::parse(&text)
        .map_err(|error| format!("cannot parse trace {}: {error}", path.display()))?;
    let object = root
        .as_object()
        .ok_or_else(|| format!("trace {} is not a JSON object", path.display()))?;

    let name = required_string(object, "name")?;
    let world = required_string(object, "world")?;
    let board = required_i16(object, "board")?;
    let seed = required_u32(object, "seed")?;
    let tick = optional_i16(object, "tick").unwrap_or(0);
    let speed = optional_u8(object, "speed").unwrap_or(4);
    let player = match object.get("player") {
        None => None,
        Some(value) => {
            let array = value
                .as_array()
                .ok_or_else(|| "player must be [x, y]".to_string())?;
            if array.len() != 2 {
                return Err("player must be [x, y]".to_string());
            }
            Some((
                i16::try_from(array[0].as_i64().unwrap_or(0))
                    .map_err(|_| "player x out of range".to_string())?,
                i16::try_from(array[1].as_i64().unwrap_or(0))
                    .map_err(|_| "player y out of range".to_string())?,
            ))
        }
    };

    let mut events = Vec::new();
    for value in required_array(object, "events")? {
        let event = value
            .as_object()
            .ok_or_else(|| "event must be an object".to_string())?;
        events.push(TraceEvent {
            tick: required_i16(event, "tick")?,
            key: required_string(event, "key")?,
        });
    }
    events.sort_by_key(|event| event.tick);

    let mut checkpoints = Vec::new();
    for value in required_array(object, "checkpoints")? {
        let checkpoint = value
            .as_object()
            .ok_or_else(|| "checkpoint must be an object".to_string())?;
        let mut regions = Vec::new();
        for region in required_array(checkpoint, "regions")? {
            let name = region
                .as_str()
                .ok_or_else(|| "region must be a string".to_string())?;
            let region =
                Region::parse(name).ok_or_else(|| format!("unknown trace region {name:?}"))?;
            regions.push(region);
        }
        let mut expected = BTreeMap::new();
        let mut expected_state = None;
        if let Some(value) = checkpoint.get("expected") {
            let expected_object = value
                .as_object()
                .ok_or_else(|| "expected must be an object".to_string())?;
            for (name, hash) in expected_object {
                let hash = hash
                    .as_str()
                    .ok_or_else(|| "expected hash must be a string".to_string())?;
                // `state` is a canonical dump hash, not a screen region; keep it
                // out of the region map so `Region::parse("state")` is never
                // called; see `docs/spec/phase-b.md`.
                if name == "state" {
                    expected_state = Some(hash.to_string());
                    continue;
                }
                let region = Region::parse(name)
                    .ok_or_else(|| format!("unknown expected region {name:?}"))?;
                expected.insert(region, hash.to_string());
            }
        }
        let state = match checkpoint.get("state") {
            None => false,
            Some(value) => value
                .as_bool()
                .ok_or_else(|| "checkpoint state must be a boolean".to_string())?,
        };
        if expected_state.is_some() && !state {
            return Err(format!(
                "checkpoint {} has expected.state without \"state\": true",
                required_i16(checkpoint, "tick")?
            ));
        }
        checkpoints.push(Checkpoint {
            tick: required_i16(checkpoint, "tick")?,
            regions,
            expected,
            state,
            expected_state,
        });
    }
    checkpoints.sort_by_key(|checkpoint| checkpoint.tick);

    Ok(Trace {
        name,
        world,
        board,
        seed,
        tick,
        speed,
        player,
        events,
        checkpoints,
    })
}

pub fn discover_traces(directory: &Path) -> Result<Vec<PathBuf>, String> {
    if !directory.is_dir() {
        return Err(format!(
            "{} is missing; the differential harness requires committed traces",
            directory.display()
        ));
    }
    let mut traces = Vec::new();
    for entry in fs::read_dir(directory)
        .map_err(|error| format!("cannot read {}: {error}", directory.display()))?
    {
        let entry =
            entry.map_err(|error| format!("cannot read {} entry: {error}", directory.display()))?;
        let path = entry.path();
        if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
        {
            traces.push(path);
        }
    }
    traces.sort();
    if traces.is_empty() {
        return Err(format!(
            "no trace JSON files found in {}",
            directory.display()
        ));
    }
    Ok(traces)
}

fn required_string(object: &BTreeMap<String, Json>, key: &str) -> Result<String, String> {
    object
        .get(key)
        .and_then(Json::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("missing string field {key:?}"))
}

fn required_i16(object: &BTreeMap<String, Json>, key: &str) -> Result<i16, String> {
    optional_i16(object, key).ok_or_else(|| format!("missing integer field {key:?}"))
}

fn optional_i16(object: &BTreeMap<String, Json>, key: &str) -> Option<i16> {
    object
        .get(key)
        .and_then(Json::as_i64)
        .and_then(|value| i16::try_from(value).ok())
}

fn required_u32(object: &BTreeMap<String, Json>, key: &str) -> Result<u32, String> {
    object
        .get(key)
        .and_then(Json::as_i64)
        .and_then(|value| u32::try_from(value).ok())
        .ok_or_else(|| format!("missing unsigned integer field {key:?}"))
}

fn optional_u8(object: &BTreeMap<String, Json>, key: &str) -> Option<u8> {
    object
        .get(key)
        .and_then(Json::as_i64)
        .and_then(|value| u8::try_from(value).ok())
}

fn required_array<'a>(object: &'a BTreeMap<String, Json>, key: &str) -> Result<&'a [Json], String> {
    object
        .get(key)
        .and_then(Json::as_array)
        .ok_or_else(|| format!("missing array field {key:?}"))
}

/// Replays a trace against a loaded world and returns the checkpoint screens
/// plus the canonical state text for checkpoints that opt into `state: true`.
pub struct Replay {
    pub engine: Engine,
    pub flow: GameFlow,
    pub snapshots: BTreeMap<i16, Screen>,
    pub states: BTreeMap<i16, String>,
    /// Whether a text window is open at each checkpoint tick.
    pub windows: BTreeMap<i16, bool>,
    /// Whether the cycle is frozen mid-stat-loop at each checkpoint tick
    /// (DIV-153).
    pub resumes: BTreeMap<i16, bool>,
}

pub fn replay(world: &World, world_path: &Path, trace: &Trace) -> Result<Replay, String> {
    let mut trace_world = world.clone();
    trace_world.info.current_board = trace.board;
    let mut engine = Engine::new(&trace_world)
        .map_err(|error| format!("cannot load world for trace: {error}"))?;
    engine.begin_play();
    engine.state_mut().tick = trace.tick;
    engine.state_mut().rng = Rng::new(trace.seed);
    engine.set_tick_speed(trace.speed);

    if let Some((x, y)) = trace.player {
        place_player(&mut engine, x, y);
    }
    // The trace pins `CurrentTick`/`RandSeed` after `begin_play`, and
    // `PlacePlayer` mutates the board. Rebuild the board buffer from live state
    // at the pinned phase, then apply recorded draws as the TUI would (ADR
    // 0061); a `from_draw_log` replay would use the pre-pin transition glyphs.
    engine.state_mut().clear_screen_events();
    let mut board_screen = ScreenBuffer::rebuild(&engine);
    // The board saved when a text window opened (`TextWindowDrawOpen`,
    // `SRC/TXTWIND.PAS:108-127`, save at 114); restored on close (`129-145`,
    // restore at 139-142).
    let mut text_window_board: Option<BoardSnapshot> = None;

    let world_name = trace
        .world
        .rsplit_once('.')
        .map(|(stem, _)| stem)
        .unwrap_or(&trace.world)
        .to_string();
    let mut flow = GameFlow::new(Some(world_path), world_name, engine.info().score);
    let mut last_direction: Option<(i16, i16)> = None;
    let mut snapshots = BTreeMap::new();
    let mut states = BTreeMap::new();
    let mut windows = BTreeMap::new();
    let mut resumes = BTreeMap::new();

    let options = RenderOptions::default();
    let checkpoint_ticks = trace.checkpoint_ticks();
    if checkpoint_ticks.contains(&trace.tick) {
        snapshots.insert(
            trace.tick,
            snapshot_play_with_screen(&engine, &board_screen, &flow, options, true),
        );
        windows.insert(trace.tick, engine.text_window().is_some());
        resumes.insert(trace.tick, engine.cycle_resume_pending());
    }
    if trace.has_state_checkpoint(trace.tick) {
        states.insert(trace.tick, state_text(&engine, trace.tick));
    }

    let max_tick = trace.max_tick().max(trace.tick);
    for tick in (trace.tick + 1)..=max_tick {
        let mut keys = Vec::new();
        for event in trace.events.iter().filter(|event| event.tick == tick) {
            let key = parse_key(&event.key)
                .ok_or_else(|| format!("unknown trace key {:?}", event.key))?;
            keys.push(key);
        }
        step_trace_tick(
            &mut engine,
            &mut flow,
            &mut last_direction,
            &keys,
            &mut board_screen,
            &mut text_window_board,
        )
        .map_err(|error| format!("trace tick {tick} failed: {error}"))?;

        if checkpoint_ticks.contains(&tick) {
            snapshots.insert(
                tick,
                snapshot_play_with_screen(&engine, &board_screen, &flow, options, true),
            );
            windows.insert(tick, engine.text_window().is_some());
            resumes.insert(tick, engine.cycle_resume_pending());
        }
        if trace.has_state_checkpoint(tick) {
            states.insert(tick, state_text(&engine, tick));
        }
    }

    Ok(Replay {
        engine,
        flow,
        snapshots,
        states,
        windows,
        resumes,
    })
}

fn place_player(engine: &mut Engine, x: i16, y: i16) {
    if !(1..=60).contains(&x) || !(1..=25).contains(&y) || engine.state.board.stats.is_empty() {
        return;
    }
    let board = &mut engine.state_mut().board;
    let old_x = board.stats[0].x as i16;
    let old_y = board.stats[0].y as i16;
    if (1..=60).contains(&old_x) && (1..=25).contains(&old_y) {
        let old_tile = &mut board.tiles[(old_y - 1) as usize][(old_x - 1) as usize];
        if old_tile.element == E_PLAYER {
            // `PlacePlayer` in the oracle clears the old tile to `E_EMPTY`/`0`
            // (`extras/differential/oracle.pas`), matching `BoardEnter`'s
            // start-position refresh (`SRC/GAME.PAS:1309-1310`).
            *old_tile = Tile {
                element: E_EMPTY,
                color: 0,
            };
        }
    }
    board.stats[0].x = x as u8;
    board.stats[0].y = y as u8;
    board.tiles[(y - 1) as usize][(x - 1) as usize] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    // `BoardEnter` sets the saved start position from stat 0
    // (`SRC/GAME.PAS:1309-1310`); the oracle's `PlacePlayer` does the same.
    board.info.start_player_x = x as u8;
    board.info.start_player_y = y as u8;
    if let Some(object) = engine.objects.get_mut(0) {
        object.x = x;
        object.y = y;
    }
}

pub fn parse_key(name: &str) -> Option<KeyEvent> {
    let (modifiers, name) = match name.strip_prefix("Shift+") {
        Some(rest) => (KeyModifiers::SHIFT, rest),
        None => (KeyModifiers::NONE, name),
    };
    let code = match name {
        "Up" => KeyCode::Up,
        "Down" => KeyCode::Down,
        "Left" => KeyCode::Left,
        "Right" => KeyCode::Right,
        "Space" => KeyCode::Char(' '),
        "Esc" | "Escape" => KeyCode::Esc,
        "Enter" => KeyCode::Enter,
        "Backspace" => KeyCode::Backspace,
        "PageUp" => KeyCode::PageUp,
        "PageDown" => KeyCode::PageDown,
        "Tab" => KeyCode::Tab,
        "F1" => KeyCode::F(1),
        "F2" => KeyCode::F(2),
        "F3" => KeyCode::F(3),
        "F4" => KeyCode::F(4),
        other => {
            let mut chars = other.chars();
            let character = chars.next()?;
            if chars.next().is_some() {
                return None;
            }
            KeyCode::Char(character)
        }
    };
    Some(KeyEvent::new(code, modifiers))
}

/// Clears hardware cursor/blink phase cells that cannot be compared across the
/// terminal renderer and the DOS text buffer (`DIV-102`, `DIV-117`).
///
/// The DOS text buffer keeps the blink bit (`$80`) in the attribute byte. The
/// port's color renderer drops it (`dos_style` masks the background to `$70`)
/// because a terminal cannot blink (`DIV-102`), so mask it on both sides before
/// comparing hashes. The prompt-row pass also blanks the hardware cursor glyphs
/// that toggle with the blink phase.
///
/// Workstream B normalization policy (B3-B10 and the 2026-11-17 display
/// follow-up): these two passes are the only screen normalizations the trace
/// comparison applies. On 2026-11-17 all 25 committed traces matched the oracle
/// with no additional masking, so a new
/// screen mismatch must be fixed in `src/` under a `DIV-*` row (with a
/// reference citation) rather than normalized away. Adding a pass here requires
/// a `NORMALIZATION_ALLOWLIST` entry and a documented reason.
pub fn normalize_screen(screen: &mut Screen) {
    for row in &mut screen.rows {
        for cell in row {
            cell.attribute &= 0x7F;
        }
    }
    for row in &mut screen.rows[3..=5] {
        for cell in &mut row[super::snapshot::BOARD_WIDTH..super::snapshot::SCREEN_WIDTH] {
            if cell.character == 31 || cell.character == b'_' {
                cell.character = b' ';
            }
        }
    }
}

pub fn region_hash(screen: &Screen, region: Region) -> String {
    let mut bytes = Vec::new();
    for cell in region.cells(screen) {
        bytes.push(cell.character);
        bytes.push(cell.attribute);
    }
    super::sha256(&bytes)
}

/// A human-readable region diff with row/column coordinates.
pub fn diff_regions(port: &Screen, oracle: &Screen, region: Region, limit: usize) -> Vec<String> {
    let (top, bottom, left, right) = region.bounds();
    let mut differences = Vec::new();
    for y in top..=bottom {
        for x in left..=right {
            let left_cell = port.rows[y][x];
            let right_cell = oracle.rows[y][x];
            if left_cell != right_cell {
                differences.push(format!(
                    "{} row {} col {}: port=({:02X},{:02X}) oracle=({:02X},{:02X})",
                    region.name(),
                    y,
                    x,
                    left_cell.character,
                    left_cell.attribute,
                    right_cell.character,
                    right_cell.attribute
                ));
                if differences.len() >= limit {
                    return differences;
                }
            }
        }
    }
    differences
}

/// Serializes a trace to the line-oriented format read by the Pascal oracle
/// driver. The Rust differential test writes this beside a local oracle run.
pub fn to_oracle_text(trace: &Trace) -> String {
    let mut output = String::new();
    output.push_str(&format!("world {}\n", trace.world));
    output.push_str(&format!("board {}\n", trace.board));
    output.push_str(&format!("seed {}\n", trace.seed));
    output.push_str(&format!("tick {}\n", trace.tick));
    output.push_str(&format!("speed {}\n", trace.speed));
    if let Some((x, y)) = trace.player {
        output.push_str(&format!("player {x} {y}\n"));
    }
    for event in &trace.events {
        output.push_str(&format!("event {} {}\n", event.tick, event.key));
    }
    for checkpoint in &trace.checkpoints {
        let mut tokens: Vec<&str> = checkpoint
            .regions
            .iter()
            .map(|region| region.name())
            .collect();
        if checkpoint.state {
            tokens.push("state");
        }
        if tokens.is_empty() {
            output.push_str(&format!("checkpoint {}\n", checkpoint.tick));
        } else {
            output.push_str(&format!(
                "checkpoint {} {}\n",
                checkpoint.tick,
                tokens.join(" ")
            ));
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TRACE_TMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn parses_shift_and_plain_keys() {
        let right = parse_key("Right").unwrap();
        assert_eq!(right.code, KeyCode::Right);
        let shift = parse_key("Shift+Left").unwrap();
        assert_eq!(shift.code, KeyCode::Left);
        assert!(shift.modifiers.contains(KeyModifiers::SHIFT));
        assert_eq!(parse_key("Space").unwrap().code, KeyCode::Char(' '));
        assert!(parse_key("NotAKey").is_none());
    }

    #[test]
    fn parses_state_checkpoint_flag_and_expected_state() {
        let directory = std::env::temp_dir().join(format!(
            "zzt-port-trace-state-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("state-trace.json");
        std::fs::write(
            &path,
            r#"{
                "name": "scratch",
                "world": "DEMO.ZZT",
                "board": 0,
                "seed": 12345,
                "tick": 0,
                "speed": 4,
                "events": [],
                "checkpoints": [
                    {"tick": 0, "regions": ["board"], "state": true,
                     "expected": {"board": "aa", "state": "bb"}}
                ]
            }"#,
        )
        .unwrap();

        let trace = load_trace(&path).unwrap();
        let checkpoint = &trace.checkpoints[0];
        assert!(checkpoint.state);
        assert_eq!(checkpoint.expected_state.as_deref(), Some("bb"));
        assert_eq!(
            checkpoint.expected.get(&Region::Board).map(String::as_str),
            Some("aa")
        );
        assert_eq!(trace.expected_state_hash(0), Some("bb"));
        assert!(trace.has_state_checkpoint(0));
        assert!(!trace.has_state_checkpoint(1));
        assert!(to_oracle_text(&trace).contains("checkpoint 0 board state\n"));

        let _ = std::fs::remove_dir_all(&directory);
    }

    fn write_trace(json: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "zzt-port-trace-schema-{}-{}-{}",
            std::process::id(),
            TRACE_TMP_COUNTER.fetch_add(1, Ordering::Relaxed),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("trace.json");
        std::fs::write(&path, json).unwrap();
        path
    }

    // A committed state hash must not be silently skipped when the checkpoint
    // does not request a state dump.
    #[test]
    fn load_trace_rejects_expected_state_without_the_flag() {
        let path = write_trace(
            r#"{
                "name": "scratch",
                "world": "DEMO.ZZT",
                "board": 0,
                "seed": 12345,
                "events": [],
                "checkpoints": [
                    {"tick": 0, "regions": ["board"], "expected": {"state": "bb"}}
                ]
            }"#,
        );
        let error = load_trace(&path).unwrap_err();
        assert!(error.contains("expected.state"), "{error}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn load_trace_rejects_a_non_boolean_state_flag() {
        let path = write_trace(
            r#"{
                "name": "scratch",
                "world": "DEMO.ZZT",
                "board": 0,
                "seed": 12345,
                "events": [],
                "checkpoints": [
                    {"tick": 0, "regions": ["board"], "state": "true"}
                ]
            }"#,
        );
        let error = load_trace(&path).unwrap_err();
        assert!(error.contains("boolean"), "{error}");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn oracle_text_omits_a_trailing_space_for_a_bare_checkpoint() {
        let path = write_trace(
            r#"{
                "name": "scratch",
                "world": "DEMO.ZZT",
                "board": 0,
                "seed": 12345,
                "events": [],
                "checkpoints": [
                    {"tick": 0, "regions": []}
                ]
            }"#,
        );
        let trace = load_trace(&path).unwrap();
        assert!(to_oracle_text(&trace).contains("checkpoint 0\n"));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn normalizes_blink_cells_only_in_prompt_rows() {
        let mut screen = Screen::default();
        screen.set_raw(65, 4, 31, 0x9E);
        screen.set_raw(65, 6, 31, 0x9E);
        normalize_screen(&mut screen);
        assert_eq!(screen.rows[4][65].character, b' ');
        assert_eq!(screen.rows[6][65].character, 31);
    }

    // Reference: the DOS text buffer keeps the blink bit in the attribute byte
    // (`SRC/GAME.PAS:387-392` writes `$F9` for water); the port's color renderer
    // drops bit 7 because a terminal cannot blink (`DIV-102`). The trace
    // comparison masks the bit so `$F9` and `$79` compare equal.
    #[test]
    fn normalize_screen_clears_the_dos_blink_bit() {
        let mut screen = Screen::default();
        screen.set_raw(14, 2, 176, 0xF9);
        normalize_screen(&mut screen);
        assert_eq!(screen.rows[2][14].attribute, 0x79);
    }
}
