//! Local compatibility harness for official ZZT worlds (Milestone 29 Phase A).
//!
//! The harness is deliberately test-only: it parses, round-trips, ticks, and
//! saves worlds while recording classified findings. It never writes into
//! `test-worlds/`; all generated files go under a unique system-temp directory.
//!
//! Phase A must not change engine, parser, OOP, or file-format behavior, so this
//! module only observes and reports.

#![allow(dead_code)]
#![allow(clippy::too_many_arguments)]

pub mod dos;
pub mod json;
pub mod snapshot;
pub mod state;
pub mod trace;
pub mod trace_matrix;

use std::any::Any;
use std::collections::BTreeSet;
use std::fs;
use std::panic::{self, AssertUnwindSafe, PanicHookInfo};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// Worlds committed under `tests/fixtures/`; a missing one is a harness error,
/// not an absent local asset.
pub const COMMITTED_WORLDS: &[&str] = &[
    "DEMO.ZZT",
    "RNG.ZZT",
    "ARENA.ZZT",
    "DUP.ZZT",
    "TIMER.ZZT",
    "TEXTID.ZZT",
];

/// Resolves a world from the committed fixtures or the untracked
/// `test-worlds/` corpus. A committed world never falls back to
/// `test-worlds/`, so a stale copy cannot mask a missing fixture.
pub fn resolve_world(name: &str) -> Option<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let fixture = root.join("tests/fixtures").join(name);
    if fixture.is_file() {
        return Some(fixture);
    }
    if COMMITTED_WORLDS.contains(&name) {
        return None;
    }
    let official = root.join("test-worlds").join(name);
    official.is_file().then_some(official)
}

use zzt_port::editor::Editor;
use zzt_port::engine::{
    E_EMPTY, E_OBJECT, E_PASSAGE, E_PLAYER, E_SCROLL, E_STAR, Engine, PlayerMove,
};
use zzt_port::world::{
    BOARD_HEIGHT, BOARD_WIDTH, Board, Tile, World, parse_world, serialize_world,
};

/// Default number of engine ticks per board in the main sweep.
const DEFAULT_TICKS_PER_BOARD: usize = 500;

/// The documented board-record format limit (`i16::MAX`, `DIV-100`, ADR 0037).
/// `zztris` boards 1/4/5 exceed it when a duplicator `AddStat` copies the
/// 15,429-byte `@Piece` program (`SRC/GAME.PAS:907-918`), growing the live
/// record past the cap. The expected byte counts are part of the allowlist so a
/// new oversized record on those boards still fails as P1.
const FORMAT_LIMIT_ALLOWLIST: &[(&str, &[(usize, usize)])] =
    &[("zztris", &[(1, 34_727), (4, 50_258), (5, 34_868)])];

type PanicHook = Box<dyn Fn(&PanicHookInfo<'_>) + Sync + Send + 'static>;
type TickOutcome = (
    Engine,
    usize,
    usize,
    usize,
    bool,
    bool,
    Option<String>,
    Observations,
);

static PANIC_LOCATION: Mutex<Option<String>> = Mutex::new(None);
static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Test-only sweep controls. Defaults match the historical ignored sweep; the
/// environment variables let a subset run in minutes without changing tests.
#[derive(Debug, Clone)]
pub struct SweepOptions {
    pub ticks_per_board: usize,
    pub max_boards: Option<usize>,
    pub worlds: Option<Vec<String>>,
    pub probes: bool,
    pub coverage: bool,
}

impl Default for SweepOptions {
    fn default() -> Self {
        Self {
            ticks_per_board: DEFAULT_TICKS_PER_BOARD,
            max_boards: None,
            worlds: None,
            probes: true,
            coverage: true,
        }
    }
}

impl SweepOptions {
    /// Reads `ZZT_SWEEP_WORLDS`, `ZZT_SWEEP_TICKS`, `ZZT_SWEEP_MAX_BOARDS`,
    /// `ZZT_SWEEP_PROBES`, and `ZZT_SWEEP_COVERAGE`.
    pub fn from_env() -> Self {
        let mut options = Self::default();
        if let Ok(value) = std::env::var("ZZT_SWEEP_TICKS")
            && let Ok(ticks) = value.trim().parse::<usize>()
            && ticks > 0
        {
            options.ticks_per_board = ticks;
        }
        if let Ok(value) = std::env::var("ZZT_SWEEP_MAX_BOARDS")
            && let Ok(max) = value.trim().parse::<usize>()
            && max > 0
        {
            options.max_boards = Some(max);
        }
        if let Ok(value) = std::env::var("ZZT_SWEEP_WORLDS") {
            let worlds: Vec<String> = value
                .split(',')
                .map(|item| item.trim().to_ascii_lowercase())
                .filter(|item| !item.is_empty())
                .collect();
            if !worlds.is_empty() {
                options.worlds = Some(worlds);
            }
        }
        if let Ok(value) = std::env::var("ZZT_SWEEP_PROBES") {
            let value = value.trim().to_ascii_lowercase();
            options.probes = !matches!(value.as_str(), "0" | "false" | "off");
        }
        if let Ok(value) = std::env::var("ZZT_SWEEP_COVERAGE") {
            let value = value.trim().to_ascii_lowercase();
            options.coverage = !matches!(value.as_str(), "0" | "false" | "off");
        }
        options
    }

    fn selects(&self, name: &str) -> bool {
        self.worlds
            .as_ref()
            .is_none_or(|worlds| worlds.iter().any(|world| world.eq_ignore_ascii_case(name)))
    }

    /// Whether these are the default full-corpus settings: all worlds, all
    /// boards, and the default tick count. Used by the ignored test's exact
    /// format-limit assertion so filtered or reduced-tick runs do not trip it.
    pub fn is_full_corpus(&self) -> bool {
        self.ticks_per_board == DEFAULT_TICKS_PER_BOARD
            && self.max_boards.is_none()
            && self.worlds.is_none()
    }
}

/// Cumulative OOP observations for one board or world.
#[derive(Debug, Clone, Default)]
pub struct Observations {
    pub text_opens: usize,
    pub color_mutations: usize,
    /// Canonical event stream for the color digest: `source, board, x, y,
    /// before, after, tick` (little-endian).
    color_events: Vec<u8>,
}

impl Observations {
    pub fn digest(&self) -> String {
        sha256(&self.color_events)
    }

    pub fn absorb(&mut self, other: &Observations) {
        self.text_opens += other.text_opens;
        self.color_mutations += other.color_mutations;
        self.color_events.extend_from_slice(&other.color_events);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    P1Panic,
    P1DataLoss,
    P2OopError,
    P2Divergence,
    P3Observation,
    P3FormatLimit,
}

impl Class {
    pub fn label(self) -> &'static str {
        match self {
            Class::P1Panic => "P1 panic",
            Class::P1DataLoss => "P1 parse/data loss",
            Class::P2OopError => "P2 expected OOP error",
            Class::P2Divergence => "P2 reference divergence",
            Class::P3Observation => "P3 observation",
            Class::P3FormatLimit => "P3 documented format limit",
        }
    }

    pub fn is_p1(self) -> bool {
        matches!(self, Class::P1Panic | Class::P1DataLoss)
    }

    pub fn is_p2(self) -> bool {
        matches!(self, Class::P2OopError | Class::P2Divergence)
    }

    pub fn is_p3(self) -> bool {
        matches!(self, Class::P3Observation | Class::P3FormatLimit)
    }
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub class: Class,
    pub world: String,
    pub board: Option<usize>,
    pub scenario: String,
    pub observed: String,
    pub reference: Option<&'static str>,
    pub suggested: &'static str,
}

impl Finding {
    fn new(
        class: Class,
        world: &str,
        board: Option<usize>,
        scenario: &str,
        observed: String,
        reference: Option<&'static str>,
        suggested: &'static str,
    ) -> Self {
        Self {
            class,
            world: world.to_string(),
            board,
            scenario: scenario.to_string(),
            observed,
            reference,
            suggested,
        }
    }
}

#[derive(Debug, Clone)]
pub struct TimeReport {
    pub limit: i16,
    pub warning: bool,
    pub died: bool,
    pub health_after: i16,
}

#[derive(Debug, Clone)]
pub struct BoardReport {
    pub index: usize,
    pub name: String,
    pub stats: usize,
    pub ticks: usize,
    pub tick_errors: usize,
    pub messages: usize,
    pub texts_last_tick: usize,
    pub observations: Observations,
    pub ended: bool,
    pub game_over: bool,
    pub panicked: bool,
    pub touch_probes: usize,
    pub coverage_moves: usize,
    pub coverage_errors: usize,
    pub edge_out_of_bounds: usize,
    pub edge_transitions: usize,
    pub passage_transitions: usize,
    pub shots: usize,
    pub shoot_forced: bool,
    pub torch_used: bool,
    pub torch_forced: bool,
    pub time_limit: Option<TimeReport>,
    pub snapshot_ok: bool,
    pub save_load_ok: bool,
}

#[derive(Debug, Clone)]
pub struct WorldReport {
    pub name: String,
    pub path: String,
    pub bytes: usize,
    pub sha256: String,
    pub boards: usize,
    pub parsed: bool,
    pub byte_identical: Option<bool>,
    pub semantic_roundtrip: Option<bool>,
    pub editor_semantic: Option<bool>,
    pub editor_bytes_identical: Option<bool>,
    pub editor_refused: Option<String>,
    pub total_ticks: usize,
    pub tick_errors: usize,
    pub messages: usize,
    pub texts_last_tick: usize,
    pub observations: Observations,
    pub game_over_boards: usize,
    pub panics: usize,
    pub touch_probes: usize,
    pub coverage_moves: usize,
    pub edge_out_of_bounds: usize,
    pub edge_transitions: usize,
    pub passages: usize,
    pub shots: usize,
    pub forced_shoots: usize,
    pub torch_boards: usize,
    pub time_limit_boards: usize,
    pub time_limit_deaths: usize,
    pub snapshot_failures: usize,
    pub save_load_failures: usize,
    pub board_reports: Vec<BoardReport>,
}

#[derive(Debug, Clone)]
pub struct SweepReport {
    pub worlds: Vec<WorldReport>,
    pub findings: Vec<Finding>,
    pub options: SweepOptions,
}

impl SweepReport {
    pub fn p1_count(&self) -> usize {
        self.findings.iter().filter(|f| f.class.is_p1()).count()
    }
}

struct PanicCapture {
    previous: Option<PanicHook>,
}

impl PanicCapture {
    fn install() -> Self {
        let previous: PanicHook = panic::take_hook();
        panic::set_hook(Box::new(|info| {
            let location = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
            if let Ok(mut slot) = PANIC_LOCATION.lock() {
                *slot = location;
            }
        }));
        Self {
            previous: Some(previous),
        }
    }
}

impl Drop for PanicCapture {
    fn drop(&mut self) {
        if let Some(previous) = self.previous.take() {
            panic::set_hook(previous);
        }
    }
}

pub fn unique_temp_dir(label: &str) -> PathBuf {
    let counter = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let path =
        std::env::temp_dir().join(format!("zzt-port-{label}-{}-{counter}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    path
}

/// Captures the row-major `(element, color)` tile state before a tick or stat
/// probe. The sweep reuses the returned vector via [`fill_tile_snapshot`].
pub fn tile_snapshot(engine: &Engine) -> Vec<(u8, u8)> {
    let mut snapshot = Vec::with_capacity(BOARD_WIDTH * BOARD_HEIGHT);
    fill_tile_snapshot(engine, &mut snapshot);
    snapshot
}

fn fill_tile_snapshot(engine: &Engine, snapshot: &mut Vec<(u8, u8)>) {
    snapshot.clear();
    for row in &engine.state.board.tiles {
        for tile in row {
            snapshot.push((tile.element, tile.color));
        }
    }
}

/// Counts a text window that is open after a tick or stat probe. The main loop
/// closes it immediately so the paused cycle can resume.
pub fn record_text_open(observations: &mut Observations, engine: &Engine) {
    if engine.text_window().is_some() {
        observations.text_opens += 1;
    }
}

/// The player, star, and scroll ticks change tile colors outside OOP
/// (`SRC/ELEMENTS.PAS:669-675`, `SRC/ELEMENTS.PAS:1013`, and the player
/// color/glyph branch), so exclude them from the color observation.
fn is_animated_color_element(element: u8) -> bool {
    matches!(element, E_PLAYER | E_STAR | E_SCROLL)
}

/// Counts same-element color changes between `before` and `engine`, excluding
/// the animated player/star/scroll tiles. Each event is appended to the digest
/// stream. This is a test-only observation heuristic: it cannot attribute a
/// change to a specific OOP command, but the reference-cited synthetic tests
/// pin the `#PUT`/`#CHANGE` color rules.
pub fn record_color_mutations(
    observations: &mut Observations,
    before: &[(u8, u8)],
    engine: &Engine,
    board: usize,
    tick: u16,
    source: u8,
) {
    assert_eq!(
        before.len(),
        BOARD_WIDTH * BOARD_HEIGHT,
        "tile snapshot must cover the whole board"
    );
    for y in 0..BOARD_HEIGHT {
        for x in 0..BOARD_WIDTH {
            let tile = engine.state.board.tiles[y][x];
            let (before_element, before_color) = before[y * BOARD_WIDTH + x];
            if before_element == tile.element
                && before_color != tile.color
                && !is_animated_color_element(tile.element)
            {
                observations.color_mutations += 1;
                observations.color_events.push(source);
                observations
                    .color_events
                    .extend_from_slice(&(board as u16).to_le_bytes());
                observations.color_events.push(x as u8);
                observations.color_events.push(y as u8);
                observations.color_events.push(before_color);
                observations.color_events.push(tile.color);
                observations
                    .color_events
                    .extend_from_slice(&tick.to_le_bytes());
            }
        }
    }
}

/// Whether an oversized-board error is the documented `zztris` format-limit
/// case. The allowlist is deliberately narrow: other oversized records remain
/// P1 so a new regression cannot hide behind this classification.
pub fn is_documented_format_limit(world_name: &str, board: usize, error: &str) -> bool {
    FORMAT_LIMIT_ALLOWLIST.iter().any(|(name, boards)| {
        name.eq_ignore_ascii_case(world_name)
            && boards.iter().any(|(index, bytes)| {
                *index == board
                    && error.contains(&format!(
                        "board record is {bytes} bytes, exceeding the 16-bit board length field"
                    ))
            })
    })
}

pub fn discover_worlds(directory: &Path) -> Result<Vec<PathBuf>, String> {
    if !directory.is_dir() {
        return Err(format!(
            "{} is missing; the official-world sweep requires the licensed test-worlds/ directory",
            directory.display()
        ));
    }

    let mut worlds = Vec::new();
    let entries = fs::read_dir(directory)
        .map_err(|error| format!("cannot read {}: {error}", directory.display()))?;
    for entry in entries {
        let entry =
            entry.map_err(|error| format!("cannot read {} entry: {error}", directory.display()))?;
        let path = entry.path();
        let is_zzt = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("zzt"));
        if is_world_file(&path) && is_zzt {
            worlds.push(path);
        }
    }

    worlds.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    if worlds.is_empty() {
        return Err(format!("no .ZZT worlds found in {}", directory.display()));
    }
    Ok(worlds)
}

fn is_world_file(path: &Path) -> bool {
    path.is_file()
}

pub fn sweep(world_paths: &[PathBuf], temp_root: &Path) -> SweepReport {
    sweep_with_options(world_paths, temp_root, &SweepOptions::from_env())
}

pub fn sweep_with_options(
    world_paths: &[PathBuf],
    temp_root: &Path,
    options: &SweepOptions,
) -> SweepReport {
    let _capture = PanicCapture::install();
    if let Err(error) = fs::create_dir_all(temp_root) {
        panic!(
            "cannot create sweep temp directory {}: {error}",
            temp_root.display()
        );
    }

    let mut worlds = Vec::new();
    let mut findings = Vec::new();
    for path in world_paths {
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("unknown");
        if !options.selects(name) {
            continue;
        }
        worlds.push(sweep_world(path, temp_root, &mut findings, options));
    }
    if worlds.is_empty() && options.worlds.is_some() {
        panic!(
            "no worlds matched ZZT_SWEEP_WORLDS={:?}; available worlds were not selected",
            options.worlds
        );
    }

    let _ = fs::remove_dir_all(temp_root);
    SweepReport {
        worlds,
        findings,
        options: options.clone(),
    }
}

fn sweep_world(
    path: &Path,
    temp_root: &Path,
    findings: &mut Vec<Finding>,
    options: &SweepOptions,
) -> WorldReport {
    let name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("unknown")
        .to_string();
    let mut report = WorldReport {
        name: name.clone(),
        path: path.display().to_string(),
        bytes: 0,
        sha256: String::new(),
        boards: 0,
        parsed: false,
        byte_identical: None,
        semantic_roundtrip: None,
        editor_semantic: None,
        editor_bytes_identical: None,
        editor_refused: None,
        total_ticks: 0,
        tick_errors: 0,
        messages: 0,
        texts_last_tick: 0,
        observations: Observations::default(),
        game_over_boards: 0,
        panics: 0,
        touch_probes: 0,
        coverage_moves: 0,
        edge_out_of_bounds: 0,
        edge_transitions: 0,
        passages: 0,
        shots: 0,
        forced_shoots: 0,
        torch_boards: 0,
        time_limit_boards: 0,
        time_limit_deaths: 0,
        snapshot_failures: 0,
        save_load_failures: 0,
        board_reports: Vec::new(),
    };

    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            findings.push(Finding::new(
                Class::P1DataLoss,
                &name,
                None,
                "read",
                format!("cannot read world: {error}"),
                None,
                "check the world file and permissions",
            ));
            return report;
        }
    };
    report.bytes = bytes.len();
    report.sha256 = sha256(&bytes);

    let world = match parse_world(&bytes) {
        Ok(world) => world,
        Err(error) => {
            findings.push(Finding::new(
                Class::P1DataLoss,
                &name,
                None,
                "parse",
                format!("parse_world failed: {error}"),
                Some("docs/spec/world-format.md"),
                "fix the parser or document the format divergence",
            ));
            return report;
        }
    };
    report.parsed = true;
    report.boards = world.boards.len();

    sweep_world_roundtrip(&name, &bytes, &world, &mut report, findings);
    sweep_editor(
        &name,
        path,
        &bytes,
        &world,
        temp_root,
        &mut report,
        findings,
    );
    sweep_boards(&name, &world, temp_root, &mut report, findings, options);

    report
}

fn sweep_world_roundtrip(
    name: &str,
    original_bytes: &[u8],
    world: &World,
    report: &mut WorldReport,
    findings: &mut Vec<Finding>,
) {
    let serialized = match serialize_world(world) {
        Ok(serialized) => serialized,
        Err(error) => {
            findings.push(Finding::new(
                Class::P1DataLoss,
                name,
                None,
                "serialize",
                format!("serialize_world failed: {error}"),
                Some("docs/spec/world-format.md"),
                "fix the writer or document the format divergence",
            ));
            return;
        }
    };

    report.byte_identical = Some(serialized == original_bytes);
    let reparsed = match parse_world(&serialized) {
        Ok(reparsed) => reparsed,
        Err(error) => {
            report.semantic_roundtrip = Some(false);
            findings.push(Finding::new(
                Class::P1DataLoss,
                name,
                None,
                "round-trip parse",
                format!("serialized world no longer parses: {error}"),
                Some("docs/spec/world-format.md"),
                "fix the writer/parser round-trip",
            ));
            return;
        }
    };

    let semantic_equal = *world == reparsed;
    report.semantic_roundtrip = Some(semantic_equal);
    if !semantic_equal {
        findings.push(Finding::new(
            Class::P1DataLoss,
            name,
            None,
            "round-trip semantic",
            describe_world_diff(world, &reparsed),
            Some("docs/spec/world-format.md"),
            "fix the writer/parser round-trip",
        ));
    } else if !report.byte_identical.unwrap_or(false) {
        findings.push(Finding::new(
            Class::P3Observation,
            name,
            None,
            "round-trip bytes",
            format!(
                "semantic round-trip is equal but bytes differ ({} vs {} bytes)",
                original_bytes.len(),
                serialized.len()
            ),
            Some("docs/spec/world-format.md"),
            "document as legitimate canonicalization or preserve bytes",
        ));
    }
}

fn sweep_editor(
    name: &str,
    original_path: &Path,
    original_bytes: &[u8],
    _world: &World,
    temp_root: &Path,
    report: &mut WorldReport,
    findings: &mut Vec<Finding>,
) {
    let editor_dir = temp_root.join(name);
    if let Err(error) = fs::create_dir_all(&editor_dir) {
        findings.push(Finding::new(
            Class::P1DataLoss,
            name,
            None,
            "editor temp",
            format!("cannot create editor temp directory: {error}"),
            None,
            "check temp directory permissions",
        ));
        return;
    }

    let save_path = editor_dir.join(
        original_path
            .file_name()
            .unwrap_or_else(|| std::ffi::OsStr::new("WORLD.ZZT")),
    );

    let mut editor = match Editor::open(original_path) {
        Ok(editor) => editor,
        Err(error) => {
            findings.push(Finding::new(
                Class::P1DataLoss,
                name,
                None,
                "editor open",
                format!("Editor::open failed: {error}"),
                Some("SRC/EDITOR.PAS:621-624"),
                "investigate editor load failure",
            ));
            return;
        }
    };

    if let Some(notice) = editor.notice.clone() {
        report.editor_refused = Some(notice.clone());
        findings.push(Finding::new(
            Class::P3Observation,
            name,
            None,
            "editor open",
            format!("editor refused the world: {notice}"),
            Some("SRC/EDITOR.PAS:621-624"),
            "expected refusal for a saved game or SECRET world",
        ));
        return;
    }

    if let Err(error) = editor.save(&save_path) {
        findings.push(Finding::new(
            Class::P1DataLoss,
            name,
            None,
            "editor save",
            format!("Editor::save failed: {error}"),
            Some("SRC/GAME.PAS:815-827"),
            "investigate editor save failure",
        ));
        return;
    }

    let saved_bytes = match fs::read(&save_path) {
        Ok(bytes) => bytes,
        Err(error) => {
            findings.push(Finding::new(
                Class::P1DataLoss,
                name,
                None,
                "editor read",
                format!("cannot read editor save: {error}"),
                None,
                "check temp directory permissions",
            ));
            return;
        }
    };
    let saved_world = match parse_world(&saved_bytes) {
        Ok(world) => world,
        Err(error) => {
            findings.push(Finding::new(
                Class::P1DataLoss,
                name,
                None,
                "editor save parse",
                format!("editor save no longer parses: {error}"),
                Some("docs/spec/world-format.md"),
                "fix the editor writer",
            ));
            return;
        }
    };

    let stem = save_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    // The editor's in-memory world is the expected saved state: opening runs
    // the reference draw-proc side effects (for example the TIMER star color
    // bump, DIV-181), and `EditorLoop` may append a board for a
    // `BoardCount = 0` world (`SRC/EDITOR.PAS:641-643`).
    let mut expected = editor.world.clone();
    expected.info.name.assign(stem);
    expected.info.current_board = editor.board_index as i16;

    let semantic_equal = expected == saved_world;
    report.editor_semantic = Some(semantic_equal);
    report.editor_bytes_identical = Some(saved_bytes == original_bytes);
    if !semantic_equal {
        findings.push(Finding::new(
            Class::P1DataLoss,
            name,
            None,
            "editor round-trip",
            describe_world_diff(&expected, &saved_world),
            Some("SRC/GAME.PAS:815-827"),
            "fix the editor writer",
        ));
    } else if !report.editor_bytes_identical.unwrap_or(false) {
        findings.push(Finding::new(
            Class::P3Observation,
            name,
            None,
            "editor round-trip bytes",
            format!(
                "editor save is semantically equal but not byte-identical ({} vs {} bytes)",
                original_bytes.len(),
                saved_bytes.len()
            ),
            Some("SRC/GAME.PAS:815-827"),
            "document as legitimate canonicalization",
        ));
    }
}

fn sweep_boards(
    name: &str,
    world: &World,
    temp_root: &Path,
    report: &mut WorldReport,
    findings: &mut Vec<Finding>,
    options: &SweepOptions,
) {
    let board_count = options
        .max_boards
        .map_or(world.boards.len(), |max| world.boards.len().min(max));
    for index in 0..board_count {
        let board_report = sweep_board(name, world, index, temp_root, findings, options);
        report.total_ticks += board_report.ticks;
        report.tick_errors += board_report.tick_errors;
        report.messages += board_report.messages;
        report.texts_last_tick += board_report.texts_last_tick;
        report.observations.absorb(&board_report.observations);
        if board_report.game_over {
            report.game_over_boards += 1;
        }
        if board_report.panicked {
            report.panics += 1;
        }
        report.touch_probes += board_report.touch_probes;
        report.coverage_moves += board_report.coverage_moves;
        report.edge_out_of_bounds += board_report.edge_out_of_bounds;
        report.edge_transitions += board_report.edge_transitions;
        report.passages += board_report.passage_transitions;
        report.shots += board_report.shots;
        if board_report.shoot_forced {
            report.forced_shoots += 1;
        }
        if board_report.torch_used {
            report.torch_boards += 1;
        }
        if board_report.time_limit.is_some() {
            report.time_limit_boards += 1;
        }
        if board_report
            .time_limit
            .as_ref()
            .is_some_and(|time| time.died)
        {
            report.time_limit_deaths += 1;
        }
        if !board_report.snapshot_ok {
            report.snapshot_failures += 1;
        }
        if !board_report.save_load_ok {
            report.save_load_failures += 1;
        }
        report.board_reports.push(board_report);
    }
}

fn sweep_board(
    world_name: &str,
    world: &World,
    index: usize,
    temp_root: &Path,
    findings: &mut Vec<Finding>,
    options: &SweepOptions,
) -> BoardReport {
    let board = &world.boards[index];
    let mut report = BoardReport {
        index,
        name: board_name(board),
        stats: board.stats.len(),
        ticks: 0,
        tick_errors: 0,
        messages: 0,
        texts_last_tick: 0,
        observations: Observations::default(),
        ended: false,
        game_over: false,
        panicked: false,
        touch_probes: 0,
        coverage_moves: 0,
        coverage_errors: 0,
        edge_out_of_bounds: 0,
        edge_transitions: 0,
        passage_transitions: 0,
        shots: 0,
        shoot_forced: false,
        torch_used: false,
        torch_forced: false,
        time_limit: None,
        snapshot_ok: false,
        save_load_ok: false,
    };

    let mut board_world = world.clone();
    board_world.info.current_board = index as i16;
    let info = board_world.info.clone();

    let mut panic_keys = BTreeSet::new();
    let mut error_keys = BTreeSet::new();

    // Main tick sweep.
    let tick_outcome = guarded(|| -> Result<TickOutcome, String> {
        let mut engine =
            Engine::new(&board_world).map_err(|error| format!("Engine::new failed: {error}"))?;
        engine.begin_play();
        let mut ticks = 0;
        let mut messages = engine.messages().len();
        let mut texts_last_tick = 0;
        let mut ended = false;
        let mut game_over = false;
        let mut first_error = None;
        let mut observations = Observations::default();
        let mut before = Vec::with_capacity(BOARD_WIDTH * BOARD_HEIGHT);
        for _ in 0..options.ticks_per_board {
            fill_tile_snapshot(&engine, &mut before);
            if let Err(error) = engine.tick() {
                if first_error.is_none() {
                    first_error = Some(error.to_string());
                }
                break;
            }
            ticks += 1;
            record_color_mutations(
                &mut observations,
                &before,
                &engine,
                index,
                engine.state.tick as u16,
                0,
            );
            texts_last_tick = usize::from(engine.text_window().is_some());
            if texts_last_tick != 0 {
                observations.text_opens += 1;
                // A player closes the window; the next tick resumes the paused
                // cycle (`SRC/TXTWIND.PAS:273`, `SRC/OOP.PAS:843`).
                engine.close_text_window();
            }
            messages = engine.messages().len();
            ended |= engine.state.info.health <= 0;
            game_over |= engine.is_game_over();
            if game_over {
                break;
            }
        }
        Ok((
            engine,
            ticks,
            messages,
            texts_last_tick,
            ended,
            game_over,
            first_error,
            observations,
        ))
    });

    let mut tick_engine = None;
    match tick_outcome {
        Ok(Ok((
            engine,
            ticks,
            messages,
            texts_last_tick,
            ended,
            game_over,
            first_error,
            observations,
        ))) => {
            report.ticks = ticks;
            report.messages = messages;
            report.texts_last_tick = texts_last_tick;
            report.observations = observations;
            report.ended = ended;
            report.game_over = game_over;
            if let Some(error) = first_error {
                report.tick_errors = 1;
                record_divergence(
                    &mut error_keys,
                    findings,
                    world_name,
                    index,
                    "tick",
                    format!("Engine::tick returned an error: {error}"),
                );
            }
            if ended || game_over {
                findings.push(Finding::new(
                    Class::P3Observation,
                    world_name,
                    Some(index),
                    "tick",
                    format!(
                        "board reached {} during {ticks} ticks",
                        if ended { "ENDGAME" } else { "game over" }
                    ),
                    Some("SRC/GAME.PAS:1192"),
                    "expected gameplay outcome; no action",
                ));
            }
            tick_engine = Some(engine);
        }
        Ok(Err(error)) => {
            findings.push(Finding::new(
                Class::P1DataLoss,
                world_name,
                Some(index),
                "engine load",
                error,
                None,
                "investigate engine load failure",
            ));
        }
        Err(panic) => {
            report.panicked = true;
            record_panic(
                &mut panic_keys,
                findings,
                world_name,
                index,
                "tick sweep",
                &panic,
            );
        }
    }

    // Record OOP errors and locate the responsible stat when possible.
    if let Some(engine) = &tick_engine {
        let oop_errors: BTreeSet<String> = engine
            .messages()
            .iter()
            .filter(|message| message.starts_with("ERR: "))
            .cloned()
            .collect();
        let located = if options.probes {
            probe_oop_stats(
                world_name,
                board,
                &info,
                index,
                findings,
                &mut panic_keys,
                &mut report.observations,
            )
        } else {
            BTreeSet::new()
        };
        for error in oop_errors {
            if !located.contains(&error) {
                findings.push(Finding::new(
                    Class::P2OopError,
                    world_name,
                    Some(index),
                    "tick",
                    error,
                    Some("SRC/OOP.PAS:44"),
                    "expected malformed official program; continue",
                ));
            }
        }
    }

    if options.coverage || options.probes {
        let base = match guarded(|| Engine::from_board(board.clone(), info.clone())) {
            Ok(engine) => engine,
            Err(panic) => {
                report.panicked = true;
                record_panic(
                    &mut panic_keys,
                    findings,
                    world_name,
                    index,
                    "engine base",
                    &panic,
                );
                return report;
            }
        };

        if options.coverage {
            sweep_stat_moves(
                world_name,
                board,
                index,
                &base,
                &mut report,
                findings,
                &mut panic_keys,
                &mut error_keys,
            );
            sweep_tile_moves(
                world_name,
                board,
                index,
                &base,
                &mut report,
                findings,
                &mut panic_keys,
                &mut error_keys,
            );
            sweep_edges_and_passages(
                world_name,
                board,
                &board_world,
                &mut report,
                findings,
                &mut panic_keys,
                &mut error_keys,
            );
            sweep_shooting(
                world_name,
                board,
                index,
                &base,
                &mut report,
                findings,
                &mut panic_keys,
                &mut error_keys,
            );
            sweep_torch(
                world_name,
                board,
                index,
                &base,
                &mut report,
                findings,
                &mut panic_keys,
                &mut error_keys,
            );
            sweep_time_limit(
                world_name,
                board,
                index,
                &base,
                &mut report,
                findings,
                &mut panic_keys,
            );
        }

        if options.probes {
            sweep_oop_touch_observations(
                world_name,
                board,
                index,
                &base,
                findings,
                &mut panic_keys,
                &mut report.observations,
                &mut report.touch_probes,
                &mut report.panicked,
            );
        }
    }

    if let Some(engine) = tick_engine {
        sweep_snapshot_and_save(
            world_name,
            index,
            &engine,
            temp_root,
            &mut report,
            findings,
            &mut panic_keys,
        );
    }

    report
}

/// Exercises object/scroll touch paths so touch-triggered OOP text windows and
/// color writes are observed. The main loop and per-stat probe do not press a
/// key into a scroll/object, so this is the only path to those windows.
fn sweep_oop_touch_observations(
    world_name: &str,
    board: &Board,
    index: usize,
    base: &Engine,
    findings: &mut Vec<Finding>,
    panic_keys: &mut BTreeSet<String>,
    observations: &mut Observations,
    touch_probes: &mut usize,
    panicked: &mut bool,
) {
    let mut before = Vec::with_capacity(BOARD_WIDTH * BOARD_HEIGHT);
    let mut oop_errors = BTreeSet::new();
    let mut tick_errors = BTreeSet::new();
    for stat_id in 1..board.stats.len() {
        let stat = &board.stats[stat_id];
        let x = stat.x as i16;
        let y = stat.y as i16;
        if !in_bounds(x, y) {
            continue;
        }
        let element = board.tiles[(y - 1) as usize][(x - 1) as usize].element;
        if !matches!(element, E_OBJECT | E_SCROLL) {
            continue;
        }
        let Some((player_x, player_y, delta_x, delta_y)) = adjacent(x, y) else {
            continue;
        };

        *touch_probes += 1;
        let result = guarded(|| {
            let mut engine = base.clone();
            place_player(&mut engine, player_x, player_y);
            fill_tile_snapshot(&engine, &mut before);
            let message_count = engine.messages().len();
            let _moved = engine.move_player(delta_x, delta_y);
            // A scroll touch runs OOP immediately; skip the tick if it opened a
            // window so the observation does not advance a paused cycle.
            let tick = if engine.text_window().is_none() {
                engine.tick()
            } else {
                Ok(Vec::new())
            };
            record_color_mutations(
                observations,
                &before,
                &engine,
                index,
                engine.state.tick as u16,
                2,
            );
            record_text_open(observations, &engine);
            // Only messages appended by this touch/tick belong to this probe;
            // do not attribute an earlier main-loop or unrelated message.
            let errors: Vec<String> = engine
                .messages()
                .iter()
                .skip(message_count)
                .filter(|message| message.starts_with("ERR: "))
                .cloned()
                .collect();
            (tick, errors)
        });
        match result {
            Ok((tick, errors)) => {
                if let Err(error) = tick {
                    let key = format!("touch tick: {error}");
                    if tick_errors.insert(key) {
                        findings.push(Finding::new(
                            Class::P2Divergence,
                            world_name,
                            Some(index),
                            "touch observation",
                            format!("Engine::tick returned an error: {error}"),
                            Some("SRC/GAME.PAS:927-969"),
                            "investigate the touch tick error",
                        ));
                    }
                }
                for error in errors {
                    if oop_errors.insert(error.clone()) {
                        findings.push(Finding::new(
                            Class::P2OopError,
                            world_name,
                            Some(index),
                            &format!("stat {stat_id} touch observation"),
                            error,
                            Some("SRC/OOP.PAS:44"),
                            "expected malformed official program; continue",
                        ));
                    }
                }
            }
            Err(panic) => {
                *panicked = true;
                record_panic(
                    panic_keys,
                    findings,
                    world_name,
                    index,
                    &format!("stat {stat_id} touch observation"),
                    &panic,
                );
            }
        }
    }
}

fn sweep_stat_moves(
    world_name: &str,
    board: &Board,
    index: usize,
    base: &Engine,
    report: &mut BoardReport,
    findings: &mut Vec<Finding>,
    panic_keys: &mut BTreeSet<String>,
    error_keys: &mut BTreeSet<String>,
) {
    for stat_id in 1..board.stats.len() {
        let stat = &board.stats[stat_id];
        let target_x = stat.x as i16;
        let target_y = stat.y as i16;
        if !in_bounds(target_x, target_y) {
            continue;
        }
        let target = board.tiles[(target_y - 1) as usize][(target_x - 1) as usize];
        if target.element == E_PLAYER {
            continue;
        }
        let Some((player_x, player_y, delta_x, delta_y)) = adjacent(target_x, target_y) else {
            continue;
        };

        report.coverage_moves += 1;
        let result = guarded(|| {
            let mut engine = base.clone();
            place_player(&mut engine, player_x, player_y);
            let moved = engine.move_player(delta_x, delta_y);
            let tick = engine.tick();
            (moved, tick)
        });
        match result {
            Ok((_moved, Ok(_))) => {}
            Ok((_moved, Err(error))) => {
                report.coverage_errors += 1;
                record_divergence(
                    error_keys,
                    findings,
                    world_name,
                    index,
                    &format!("stat {stat_id} move/tick"),
                    format!("Engine error: {error}"),
                );
            }
            Err(panic) => {
                report.panicked = true;
                record_panic(
                    panic_keys,
                    findings,
                    world_name,
                    index,
                    &format!("stat {stat_id} move/tick"),
                    &panic,
                );
            }
        }
    }
}

fn sweep_tile_moves(
    world_name: &str,
    board: &Board,
    index: usize,
    base: &Engine,
    report: &mut BoardReport,
    findings: &mut Vec<Finding>,
    panic_keys: &mut BTreeSet<String>,
    error_keys: &mut BTreeSet<String>,
) {
    for y in 1..=BOARD_HEIGHT as i16 {
        for x in 1..=BOARD_WIDTH as i16 {
            let target = board.tiles[(y - 1) as usize][(x - 1) as usize];
            if target.element == E_PLAYER {
                continue;
            }
            let Some((player_x, player_y, delta_x, delta_y)) = adjacent(x, y) else {
                continue;
            };

            report.coverage_moves += 1;
            let result = guarded(|| {
                let mut engine = base.clone();
                place_player(&mut engine, player_x, player_y);
                let moved = engine.move_player(delta_x, delta_y);
                let tick = engine.tick();
                (moved, tick)
            });
            match result {
                Ok((_moved, Ok(_))) => {}
                Ok((_moved, Err(error))) => {
                    report.coverage_errors += 1;
                    record_divergence(
                        error_keys,
                        findings,
                        world_name,
                        index,
                        &format!("tile ({x},{y}) move/tick"),
                        format!("Engine error: {error}"),
                    );
                }
                Err(panic) => {
                    report.panicked = true;
                    record_panic(
                        panic_keys,
                        findings,
                        world_name,
                        index,
                        &format!("tile ({x},{y}) move/tick"),
                        &panic,
                    );
                }
            }
        }
    }
}

fn sweep_edges_and_passages(
    world_name: &str,
    board: &Board,
    board_world: &World,
    report: &mut BoardReport,
    findings: &mut Vec<Finding>,
    panic_keys: &mut BTreeSet<String>,
    error_keys: &mut BTreeSet<String>,
) {
    let full_base = match guarded(|| Engine::new(board_world)) {
        Ok(Ok(engine)) => engine,
        Ok(Err(error)) => {
            findings.push(Finding::new(
                Class::P1DataLoss,
                world_name,
                Some(report.index),
                "engine load",
                format!("Engine::new failed: {error}"),
                None,
                "investigate engine load failure",
            ));
            return;
        }
        Err(panic) => {
            report.panicked = true;
            record_panic(
                panic_keys,
                findings,
                world_name,
                report.index,
                "engine base",
                &panic,
            );
            return;
        }
    };

    let mid_x = BOARD_WIDTH as i16 / 2;
    let mid_y = BOARD_HEIGHT as i16 / 2;
    let edges = [
        (1, mid_y, -1, 0),
        (BOARD_WIDTH as i16, mid_y, 1, 0),
        (mid_x, 1, 0, -1),
        (mid_x, BOARD_HEIGHT as i16, 0, 1),
    ];

    for (x, y, delta_x, delta_y) in edges {
        let mut engine = full_base.clone();
        place_player(&mut engine, x, y);
        let before = engine.info().current_board;
        let result = guarded(|| {
            let moved = engine.move_player(delta_x, delta_y);
            let after = engine.info().current_board;
            let tick = engine.tick();
            (moved, after, tick)
        });
        match result {
            Ok((PlayerMove::OutOfBounds, _after, Ok(_))) => {
                report.edge_out_of_bounds += 1;
            }
            Ok((_moved, after, Ok(_))) => {
                if after != before {
                    report.edge_transitions += 1;
                }
            }
            Ok((_moved, _after, Err(error))) => {
                report.coverage_errors += 1;
                record_divergence(
                    error_keys,
                    findings,
                    world_name,
                    report.index,
                    &format!("edge ({x},{y}) move/tick"),
                    format!("Engine error: {error}"),
                );
            }
            Err(panic) => {
                report.panicked = true;
                record_panic(
                    panic_keys,
                    findings,
                    world_name,
                    report.index,
                    &format!("edge ({x},{y}) move/tick"),
                    &panic,
                );
            }
        }
    }

    for y in 1..=BOARD_HEIGHT as i16 {
        for x in 1..=BOARD_WIDTH as i16 {
            let tile = board.tiles[(y - 1) as usize][(x - 1) as usize];
            if tile.element != E_PASSAGE {
                continue;
            }
            let Some((player_x, player_y, delta_x, delta_y)) = adjacent(x, y) else {
                continue;
            };

            let mut engine = full_base.clone();
            place_player(&mut engine, player_x, player_y);
            let before = engine.info().current_board;
            let result = guarded(|| {
                let moved = engine.move_player(delta_x, delta_y);
                let after = engine.info().current_board;
                let tick = engine.tick();
                (moved, after, tick)
            });
            match result {
                Ok((_moved, after, Ok(_))) => {
                    if after != before {
                        report.passage_transitions += 1;
                    }
                }
                Ok((_moved, _after, Err(error))) => {
                    report.coverage_errors += 1;
                    record_divergence(
                        error_keys,
                        findings,
                        world_name,
                        report.index,
                        &format!("passage ({x},{y}) move/tick"),
                        format!("Engine error: {error}"),
                    );
                }
                Err(panic) => {
                    report.panicked = true;
                    record_panic(
                        panic_keys,
                        findings,
                        world_name,
                        report.index,
                        &format!("passage ({x},{y}) move/tick"),
                        &panic,
                    );
                }
            }
        }
    }
}

fn sweep_shooting(
    world_name: &str,
    board: &Board,
    index: usize,
    base: &Engine,
    report: &mut BoardReport,
    findings: &mut Vec<Finding>,
    panic_keys: &mut BTreeSet<String>,
    error_keys: &mut BTreeSet<String>,
) {
    let positions = [
        (1, 1),
        (BOARD_WIDTH as i16 / 2, BOARD_HEIGHT as i16 / 2),
        (BOARD_WIDTH as i16, BOARD_HEIGHT as i16),
    ];
    let directions = [(0, -1), (0, 1), (-1, 0), (1, 0)];
    let force_shots = board.info.max_shots == 0;
    if force_shots {
        report.shoot_forced = true;
    }

    for (player_x, player_y) in positions {
        for (delta_x, delta_y) in directions {
            let mut engine = base.clone();
            place_player(&mut engine, player_x, player_y);
            engine.state.info.ammo = engine.state.info.ammo.max(10);
            if force_shots {
                engine.state.board.info.max_shots = 4;
            }

            let result = guarded(|| {
                let fired = engine.shoot_player(delta_x, delta_y);
                let tick = engine.tick();
                (fired, tick)
            });
            match result {
                Ok((fired, Ok(_))) => {
                    if fired {
                        report.shots += 1;
                    }
                }
                Ok((_fired, Err(error))) => {
                    report.coverage_errors += 1;
                    record_divergence(
                        error_keys,
                        findings,
                        world_name,
                        index,
                        &format!("shoot ({player_x},{player_y}) ({delta_x},{delta_y})"),
                        format!("Engine error: {error}"),
                    );
                }
                Err(panic) => {
                    report.panicked = true;
                    record_panic(
                        panic_keys,
                        findings,
                        world_name,
                        index,
                        &format!("shoot ({player_x},{player_y}) ({delta_x},{delta_y})"),
                        &panic,
                    );
                }
            }
        }
    }
}

fn sweep_torch(
    world_name: &str,
    board: &Board,
    index: usize,
    base: &Engine,
    report: &mut BoardReport,
    findings: &mut Vec<Finding>,
    panic_keys: &mut BTreeSet<String>,
    error_keys: &mut BTreeSet<String>,
) {
    if !board.info.is_dark {
        return;
    }

    let mut engine = base.clone();
    let force_torch = engine.state.info.torches == 0;
    if force_torch {
        engine.state.info.torches = 1;
        report.torch_forced = true;
    }

    let result = guarded(|| {
        let used = engine.use_torch();
        let tick = engine.tick();
        (used, tick)
    });
    match result {
        Ok((used, Ok(_))) => {
            report.torch_used = used;
        }
        Ok((_used, Err(error))) => {
            report.coverage_errors += 1;
            record_divergence(
                error_keys,
                findings,
                world_name,
                index,
                "torch use/tick",
                format!("Engine error: {error}"),
            );
        }
        Err(panic) => {
            report.panicked = true;
            record_panic(
                panic_keys,
                findings,
                world_name,
                index,
                "torch use/tick",
                &panic,
            );
        }
    }
}

fn sweep_time_limit(
    world_name: &str,
    board: &Board,
    index: usize,
    base: &Engine,
    report: &mut BoardReport,
    findings: &mut Vec<Finding>,
    panic_keys: &mut BTreeSet<String>,
) {
    if board.info.time_limit_sec <= 0 {
        return;
    }

    let limit = board.info.time_limit_sec;
    let mut engine = base.clone();
    engine.begin_play();
    let result = guarded(|| {
        let mut warning = false;
        let mut died = false;
        let mut health_after = engine.info().health;
        for _ in 0..=(limit as u32 + 100) {
            engine.advance_board_time(100);
            if engine
                .messages()
                .iter()
                .any(|message| message == "Running out of time!")
            {
                warning = true;
            }
            health_after = engine.info().health;
            if engine.is_game_over() {
                died = true;
                break;
            }
        }
        (warning, died, health_after)
    });

    match result {
        Ok((warning, died, health_after)) => {
            report.time_limit = Some(TimeReport {
                limit,
                warning,
                died,
                health_after,
            });
            findings.push(Finding::new(
                Class::P3Observation,
                world_name,
                Some(index),
                "time limit",
                format!(
                    "time limit {limit}s swept; warning={warning}, died={died}, health={health_after}"
                ),
                Some("SRC/ELEMENTS.PAS:1481-1493"),
                "expected gameplay outcome; no action",
            ));
        }
        Err(panic) => {
            report.panicked = true;
            record_panic(
                panic_keys,
                findings,
                world_name,
                index,
                "time limit",
                &panic,
            );
        }
    }
}

fn sweep_snapshot_and_save(
    world_name: &str,
    index: usize,
    engine: &Engine,
    temp_root: &Path,
    report: &mut BoardReport,
    findings: &mut Vec<Finding>,
    panic_keys: &mut BTreeSet<String>,
) {
    let snapshot_result = guarded(|| -> Result<(), String> {
        let snapshot = engine.snapshot();
        let bytes = serialize_world(&snapshot).map_err(|error| error.to_string())?;
        let reparsed = parse_world(&bytes).map_err(|error| error.to_string())?;
        if snapshot != reparsed {
            return Err(describe_world_diff(&snapshot, &reparsed));
        }
        Ok(())
    });
    match snapshot_result {
        Ok(Ok(())) => report.snapshot_ok = true,
        Ok(Err(error)) => {
            if is_documented_format_limit(world_name, index, &error) {
                findings.push(Finding::new(
                    Class::P3FormatLimit,
                    world_name,
                    Some(index),
                    "snapshot",
                    format!(
                        "documented DIV-100/ADR 0037 format limit (duplicator AddStat copy inflation): {error}"
                    ),
                    Some("docs/divergences.md DIV-100; ADR 0037; SRC/GAME.PAS:907-918"),
                    "expected save limitation; reference AddStat copies the program and DOS ZZT's 20,000-byte save buffer would also fail",
                ));
            } else {
                findings.push(Finding::new(
                    Class::P1DataLoss,
                    world_name,
                    Some(index),
                    "snapshot",
                    format!("snapshot round-trip failed: {error}"),
                    Some("SRC/GAME.PAS:152-213"),
                    "fix snapshot serialization",
                ));
            }
        }
        Err(panic) => {
            report.panicked = true;
            record_panic(panic_keys, findings, world_name, index, "snapshot", &panic);
        }
    }

    let save_dir = temp_root.join(world_name).join(format!("board-{index}"));
    if let Err(error) = fs::create_dir_all(&save_dir) {
        findings.push(Finding::new(
            Class::P1DataLoss,
            world_name,
            Some(index),
            "save temp",
            format!("cannot create save temp directory: {error}"),
            None,
            "check temp directory permissions",
        ));
        return;
    }
    let save_path = save_dir.join(format!("{world_name}-{index}.SAV"));

    let save_result = guarded(|| -> Result<(), String> {
        engine
            .save_game(&save_path)
            .map_err(|error| error.to_string())?;
        let mut loaded = Engine::load_game(&save_path).map_err(|error| error.to_string())?;
        loaded.tick().map_err(|error| error.to_string())?;
        Ok(())
    });
    match save_result {
        Ok(Ok(())) => report.save_load_ok = true,
        Ok(Err(error)) => {
            if is_documented_format_limit(world_name, index, &error) {
                findings.push(Finding::new(
                    Class::P3FormatLimit,
                    world_name,
                    Some(index),
                    "save/load",
                    format!(
                        "documented DIV-100/ADR 0037 format limit (duplicator AddStat copy inflation): {error}"
                    ),
                    Some("docs/divergences.md DIV-100; ADR 0037; SRC/GAME.PAS:907-918"),
                    "expected save limitation; reference AddStat copies the program and DOS ZZT's 20,000-byte save buffer would also fail",
                ));
            } else {
                findings.push(Finding::new(
                    Class::P1DataLoss,
                    world_name,
                    Some(index),
                    "save/load",
                    format!("save/load failed: {error}"),
                    Some("SRC/GAME.PAS:691-761"),
                    "fix save/load",
                ));
            }
        }
        Err(panic) => {
            report.panicked = true;
            record_panic(panic_keys, findings, world_name, index, "save/load", &panic);
        }
    }
}

fn probe_oop_stats(
    world_name: &str,
    board: &Board,
    info: &zzt_port::world::WorldInfo,
    index: usize,
    findings: &mut Vec<Finding>,
    panic_keys: &mut BTreeSet<String>,
    observations: &mut Observations,
) -> BTreeSet<String> {
    let base = match guarded(|| Engine::from_board(board.clone(), info.clone())) {
        Ok(engine) => engine,
        Err(panic) => {
            record_panic(panic_keys, findings, world_name, index, "oop probe", &panic);
            return BTreeSet::new();
        }
    };

    let mut located = BTreeSet::new();
    let mut before = Vec::with_capacity(BOARD_WIDTH * BOARD_HEIGHT);
    for stat_id in 1..board.stats.len() {
        let result = guarded(|| {
            let mut probe = base.clone();
            fill_tile_snapshot(&probe, &mut before);
            let tick = probe.tick_stat(stat_id);
            record_color_mutations(
                observations,
                &before,
                &probe,
                index,
                probe.state.tick as u16,
                1,
            );
            record_text_open(observations, &probe);
            let errors: Vec<String> = probe
                .messages()
                .iter()
                .filter(|message| message.starts_with("ERR: "))
                .cloned()
                .collect();
            (tick, errors)
        });
        match result {
            Ok((tick, errors)) => match tick {
                Ok(_) => {
                    for error in errors {
                        if located.insert(error.clone()) {
                            findings.push(Finding::new(
                                Class::P2OopError,
                                world_name,
                                Some(index),
                                &format!("stat {stat_id} tick"),
                                error,
                                Some("SRC/OOP.PAS:44"),
                                "expected malformed official program; continue",
                            ));
                        }
                    }
                }
                Err(error) => {
                    // A tick_stat failure can be preceded by an OOP error; keep
                    // both findings. This branch is defensive: the current
                    // engine only errors for out-of-range stat ids, and the
                    // probe range is in bounds.
                    for error_message in errors {
                        if located.insert(error_message.clone()) {
                            findings.push(Finding::new(
                                Class::P2OopError,
                                world_name,
                                Some(index),
                                &format!("stat {stat_id} tick"),
                                error_message,
                                Some("SRC/OOP.PAS:44"),
                                "expected malformed official program; continue",
                            ));
                        }
                    }
                    let key = format!("tick_stat error: {error}");
                    if located.insert(key) {
                        findings.push(Finding::new(
                            Class::P2Divergence,
                            world_name,
                            Some(index),
                            &format!("stat {stat_id} probe"),
                            format!("tick_stat returned an error: {error}"),
                            Some("SRC/GAME.PAS:927-969"),
                            "investigate the stat tick error",
                        ));
                    }
                }
            },
            Err(panic) => {
                record_panic(
                    panic_keys,
                    findings,
                    world_name,
                    index,
                    &format!("stat {stat_id} probe"),
                    &panic,
                );
            }
        }
    }
    located
}

fn record_panic(
    seen: &mut BTreeSet<String>,
    findings: &mut Vec<Finding>,
    world_name: &str,
    board: usize,
    scenario: &str,
    panic: &str,
) {
    let key = format!("{scenario}|{panic}");
    if seen.insert(key) {
        findings.push(Finding::new(
            Class::P1Panic,
            world_name,
            Some(board),
            scenario,
            panic.to_string(),
            None,
            "fix the panic",
        ));
    }
}

fn record_divergence(
    seen: &mut BTreeSet<String>,
    findings: &mut Vec<Finding>,
    world_name: &str,
    board: usize,
    scenario: &str,
    observed: String,
) {
    let key = format!("{scenario}|{observed}");
    if seen.insert(key) {
        findings.push(Finding::new(
            Class::P2Divergence,
            world_name,
            Some(board),
            scenario,
            observed,
            Some("SRC/GAME.PAS:927-969"),
            "investigate and document the divergence",
        ));
    }
}

fn guarded<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    if let Ok(mut slot) = PANIC_LOCATION.lock() {
        *slot = None;
    }
    match panic::catch_unwind(AssertUnwindSafe(f)) {
        Ok(value) => Ok(value),
        Err(payload) => {
            let location = PANIC_LOCATION
                .lock()
                .ok()
                .and_then(|slot| slot.clone())
                .unwrap_or_else(|| "unknown location".to_string());
            Err(format!("{} ({location})", panic_message(payload)))
        }
    }
}

fn panic_message(payload: Box<dyn Any + Send>) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_string()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "non-string panic payload".to_string()
    }
}

fn place_player(engine: &mut Engine, x: i16, y: i16) {
    if !in_bounds(x, y) || engine.state.board.stats.is_empty() {
        return;
    }

    let board = &mut engine.state.board;
    let old_x = board.stats[0].x as i16;
    let old_y = board.stats[0].y as i16;
    if in_bounds(old_x, old_y) {
        let old_tile = &mut board.tiles[(old_y - 1) as usize][(old_x - 1) as usize];
        if old_tile.element == E_PLAYER {
            *old_tile = Tile {
                element: E_EMPTY,
                color: 0x0F,
            };
        }
    }

    board.stats[0].x = x as u8;
    board.stats[0].y = y as u8;
    board.tiles[(y - 1) as usize][(x - 1) as usize] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };

    if let Some(object) = engine.objects.get_mut(0) {
        object.x = x;
        object.y = y;
    }
}

fn adjacent(x: i16, y: i16) -> Option<(i16, i16, i16, i16)> {
    for (offset_x, offset_y) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        let player_x = x + offset_x;
        let player_y = y + offset_y;
        if in_bounds(player_x, player_y) {
            return Some((player_x, player_y, -offset_x, -offset_y));
        }
    }
    None
}

fn in_bounds(x: i16, y: i16) -> bool {
    x >= 1 && x <= BOARD_WIDTH as i16 && y >= 1 && y <= BOARD_HEIGHT as i16
}

fn board_name(board: &Board) -> String {
    String::from_utf8_lossy(board.name.as_bytes()).into_owned()
}

fn describe_world_diff(expected: &World, actual: &World) -> String {
    let mut parts = Vec::new();
    if expected.info != actual.info {
        parts.push("WorldInfo differs".to_string());
    }
    if expected.trailing != actual.trailing {
        parts.push(format!(
            "trailing bytes differ ({} vs {} bytes)",
            expected.trailing.len(),
            actual.trailing.len()
        ));
    }
    if expected.boards.len() != actual.boards.len() {
        parts.push(format!(
            "board count differs ({} vs {})",
            expected.boards.len(),
            actual.boards.len()
        ));
    } else {
        let differing: Vec<usize> = expected
            .boards
            .iter()
            .zip(actual.boards.iter())
            .enumerate()
            .filter_map(|(index, (left, right))| (left != right).then_some(index))
            .collect();
        if !differing.is_empty() {
            let sample: Vec<String> = differing.iter().take(8).map(usize::to_string).collect();
            parts.push(format!(
                "{} board(s) differ: {}",
                differing.len(),
                sample.join(", ")
            ));
        }
    }

    if parts.is_empty() {
        "no semantic difference".to_string()
    } else {
        parts.join("; ")
    }
}

#[allow(clippy::needless_range_loop, clippy::chunks_exact_to_as_chunks)]
pub fn sha256(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in message.chunks_exact(64) {
        let mut words = [0u32; 64];
        for index in 0..16 {
            words[index] = u32::from_be_bytes([
                chunk[index * 4],
                chunk[index * 4 + 1],
                chunk[index * 4 + 2],
                chunk[index * 4 + 3],
            ]);
        }
        for index in 16..64 {
            let s0 = words[index - 15].rotate_right(7)
                ^ words[index - 15].rotate_right(18)
                ^ (words[index - 15] >> 3);
            let s1 = words[index - 2].rotate_right(17)
                ^ words[index - 2].rotate_right(19)
                ^ (words[index - 2] >> 10);
            words[index] = words[index - 16]
                .wrapping_add(s0)
                .wrapping_add(words[index - 7])
                .wrapping_add(s1);
        }

        let mut a = state[0];
        let mut b = state[1];
        let mut c = state[2];
        let mut d = state[3];
        let mut e = state[4];
        let mut f = state[5];
        let mut g = state[6];
        let mut h = state[7];

        for index in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choice = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(choice)
                .wrapping_add(K[index])
                .wrapping_add(words[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(majority);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }

    state
        .iter()
        .map(|value| format!("{value:08x}"))
        .collect::<String>()
}

pub fn print_report(report: &SweepReport) {
    println!("=== ZZT compatibility sweep ===");
    println!(
        "options: ticks_per_board={}, max_boards={}, worlds={}, probes={}, coverage={}",
        report.options.ticks_per_board,
        report
            .options
            .max_boards
            .map(|max| max.to_string())
            .unwrap_or_else(|| "all".to_string()),
        report
            .options
            .worlds
            .as_ref()
            .map(|worlds| worlds.join(","))
            .unwrap_or_else(|| "all".to_string()),
        report.options.probes,
        report.options.coverage
    );
    for world in &report.worlds {
        println!(
            "{}: {} bytes, sha256 {}, {} boards, parsed={}, byte_identical={:?}, semantic={:?}, editor_semantic={:?}, editor_bytes={:?}",
            world.name,
            world.bytes,
            world.sha256,
            world.boards,
            world.parsed,
            world.byte_identical,
            world.semantic_roundtrip,
            world.editor_semantic,
            world.editor_bytes_identical
        );
        if let Some(notice) = &world.editor_refused {
            println!("  editor refused: {notice}");
        }
        let color_digest = if world.observations.color_mutations > 0 {
            world.observations.digest()
        } else {
            "-".to_string()
        };
        println!(
            "  ticks={}, tick_errors={}, messages={}, texts_last_tick={}, text_opens={}, color_mutations={}, color_digest={}, game_over_boards={}, panics={}",
            world.total_ticks,
            world.tick_errors,
            world.messages,
            world.texts_last_tick,
            world.observations.text_opens,
            world.observations.color_mutations,
            color_digest,
            world.game_over_boards,
            world.panics
        );
        println!(
            "  coverage: touch_probes={}, moves={}, edge_oob={}, edge_transitions={}, passages={}, shots={} (forced_max_shots={}), torch_boards={}, time_limit_boards={}, time_limit_deaths={}, snapshot_failures={}, save_load_failures={}",
            world.touch_probes,
            world.coverage_moves,
            world.edge_out_of_bounds,
            world.edge_transitions,
            world.passages,
            world.shots,
            world.forced_shoots,
            world.torch_boards,
            world.time_limit_boards,
            world.time_limit_deaths,
            world.snapshot_failures,
            world.save_load_failures
        );
    }
    println!("--- per-world summary ---");
    println!(
        "{:<16} {:>8} {:>10} {:>10} {:>8} {:>4} {:>4} {:>4}",
        "world", "ticks", "text_opens", "color_mut", "messages", "P1", "P2", "P3"
    );
    for world in &report.worlds {
        let p1 = report
            .findings
            .iter()
            .filter(|finding| finding.world == world.name && finding.class.is_p1())
            .count();
        let p2 = report
            .findings
            .iter()
            .filter(|finding| finding.world == world.name && finding.class.is_p2())
            .count();
        let p3 = report
            .findings
            .iter()
            .filter(|finding| finding.world == world.name && finding.class.is_p3())
            .count();
        println!(
            "{:<16} {:>8} {:>10} {:>10} {:>8} {:>4} {:>4} {:>4}",
            world.name,
            world.total_ticks,
            world.observations.text_opens,
            world.observations.color_mutations,
            world.messages,
            p1,
            p2,
            p3
        );
    }
    println!(
        "--- findings: {} (P1: {}) ---",
        report.findings.len(),
        report.p1_count()
    );
    for finding in &report.findings {
        println!(
            "[{}] world={} board={:?} scenario={} observed={} reference={:?} suggested={}",
            finding.class.label(),
            finding.world,
            finding.board,
            finding.scenario,
            finding.observed,
            finding.reference,
            finding.suggested
        );
    }
}
