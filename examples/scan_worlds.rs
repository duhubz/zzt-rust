//! Read-only scan of local official ZZT worlds.
//!
//! Scans local worlds for behaviors investigated in `docs/divergences.md`.
//! This tool only reads `*.ZZT` files through the crate parser; it never writes to
//! the world directory. `test-worlds/` is licensed material and is excluded
//! from git, so this example is committed instead of the one-off parser that
//! produced the original table.
//!
//! Usage:
//!
//! ```text
//! cargo run --example scan_worlds -- test-worlds
//! ```
//!
//! Pushable adjacency uses the reference `ElementDefs[...].Pushable` flags set
//! by `InitElementDefs` (`reference/reconstruction-of-zzt/SRC/ELEMENTS.PAS`):
//! key `:1661`, ammo `:1669`, gem `:1676`, scroll `:1704`, bomb `:1887`,
//! boulder `:1844`, bear `:1760`, ruffian `:1746`, lion `:1593`, tiger `:1607`.
//! `E_EMPTY` and `E_PLAYER` are pushable in the reference too, but they are
//! terrain/state rather than a movable object, so they are not counted here.
//! `E_TORCH` is not pushable in the reference. A cycle-less pushable (for
//! example a key) is still moved by `ElementConveyorTick` through its
//! `Board.Tiles[ix][iy] := tiles[i]` branch (`ELEMENTS.PAS:495-499`), so keys
//! count as conveyor-movable pushables.
//!
//! "Unique" counts each pushable tile once even when several conveyors touch
//! it. The legacy "pairs" columns count `(pushable tile, conveyor)` adjacency
//! pairs, which is what the original table reported.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use zzt_port::engine::{
    E_AMMO, E_BEAR, E_BLINK_WALL, E_BOMB, E_BOULDER, E_CONVEYOR_CCW, E_CONVEYOR_CW, E_DOOR, E_GEM,
    E_KEY, E_LION, E_OBJECT, E_RUFFIAN, E_SCROLL, E_STAR, E_TIGER, element_cycle,
};
use zzt_port::world::{BOARD_HEIGHT, BOARD_WIDTH, Board, World, parse_world};

/// Reference pushable elements that represent movable objects.
const PUSHABLE_ELEMENTS: &[(u8, &str)] = &[
    (E_AMMO, "ammo"),
    (E_GEM, "gem"),
    (E_KEY, "key"),
    (E_SCROLL, "scroll"),
    (E_BOMB, "bomb"),
    (E_BOULDER, "boulder"),
    (E_BEAR, "bear"),
    (E_RUFFIAN, "ruffian"),
    (E_LION, "lion"),
    (E_TIGER, "tiger"),
];

const COMMANDS: &[(&str, &str)] = &[
    ("#THROWSTAR", "throwstar"),
    ("#BIND", "bind"),
    ("#ZAP", "zap"),
    ("#RESTORE", "restore"),
    ("#SEND", "send"),
];

type Metric = (&'static str, fn(&WorldScan) -> usize);

#[derive(Default)]
struct PushableScan {
    unique_8: BTreeMap<&'static str, usize>,
    unique_stat_backed: BTreeMap<&'static str, usize>,
    pairs_8: BTreeMap<&'static str, usize>,
    unique_cardinal: BTreeMap<&'static str, usize>,
    pairs_cardinal: BTreeMap<&'static str, usize>,
}

struct WorldScan {
    name: String,
    blink_walls: usize,
    conveyors: usize,
    scrolls: usize,
    objects: usize,
    links: usize,
    high_bytes: usize,
    key_or_door_color_zero: usize,
    static_stars: usize,
    commands: BTreeMap<&'static str, usize>,
    pushables: PushableScan,
}

fn main() {
    let mut args = env::args().skip(1);
    let directory = args
        .next()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("test-worlds"));

    let mut worlds = match discover_worlds(&directory) {
        Ok(worlds) => worlds,
        Err(error) => {
            eprintln!("scan failed: {error}");
            std::process::exit(1);
        }
    };
    worlds.sort();

    println!(
        "read-only scan of {} world(s) in {}",
        worlds.len(),
        directory.display()
    );
    println!();

    let mut scans = Vec::new();
    for path in &worlds {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                eprintln!("cannot read {}: {error}", path.display());
                continue;
            }
        };
        let world = match parse_world(&bytes) {
            Ok(world) => world,
            Err(error) => {
                eprintln!("cannot parse {}: {error}", path.display());
                continue;
            }
        };
        let name = path
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_ascii_uppercase())
            .unwrap_or_else(|| "<unknown>".to_owned());
        scans.push(scan_world(&name, &world));
    }

    print_element_table(&scans);
    print_pushable_table(&scans);
    print_command_table(&scans);
    print_notes(&scans);
}

fn discover_worlds(directory: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = fs::read_dir(directory)
        .map_err(|error| format!("cannot read directory {}: {error}", directory.display()))?;
    let mut worlds = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| format!("cannot read directory entry: {error}"))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let is_world = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("ZZT"));
        if is_world {
            worlds.push(path);
        }
    }
    if worlds.is_empty() {
        return Err(format!("no .ZZT files found in {}", directory.display()));
    }
    Ok(worlds)
}

fn scan_world(name: &str, world: &World) -> WorldScan {
    let mut scan = WorldScan {
        name: name.to_owned(),
        blink_walls: 0,
        conveyors: 0,
        scrolls: 0,
        objects: 0,
        links: 0,
        high_bytes: 0,
        key_or_door_color_zero: 0,
        static_stars: 0,
        commands: BTreeMap::new(),
        pushables: PushableScan::default(),
    };

    for board in &world.boards {
        scan_board(board, &mut scan);
    }

    scan
}

fn scan_board(board: &Board, scan: &mut WorldScan) {
    for y in 0..BOARD_HEIGHT {
        for x in 0..BOARD_WIDTH {
            let tile = board.tiles[y][x];
            match tile.element {
                E_BLINK_WALL => scan.blink_walls += 1,
                E_CONVEYOR_CW | E_CONVEYOR_CCW => scan.conveyors += 1,
                E_SCROLL => scan.scrolls += 1,
                E_OBJECT => scan.objects += 1,
                E_STAR => scan.static_stars += 1,
                E_KEY if tile.color.is_multiple_of(8) => scan.key_or_door_color_zero += 1,
                E_DOOR if (tile.color / 16).is_multiple_of(8) => {
                    scan.key_or_door_color_zero += 1;
                }
                _ => {}
            }

            if is_pushable(tile.element) {
                count_adjacency(board, x, y, tile.element, &mut scan.pushables);
            }
        }
    }

    for stat in &board.stats {
        for line in stat.data.split(|byte| *byte == b'\r' || *byte == b'\n') {
            let trimmed = trim_ascii_start(line);
            if trimmed.first() == Some(&b'!') && trimmed.contains(&b';') {
                scan.links += 1;
            }
            for (needle, key) in COMMANDS {
                *scan.commands.entry(*key).or_insert(0) +=
                    count_ascii_case_insensitive(trimmed, needle.as_bytes());
            }
        }
        scan.high_bytes += stat.data.iter().filter(|byte| **byte >= 0x80).count();
    }
}

fn is_pushable(element: u8) -> bool {
    PUSHABLE_ELEMENTS
        .iter()
        .any(|(candidate, _)| *candidate == element)
}

fn pushable_name(element: u8) -> &'static str {
    PUSHABLE_ELEMENTS
        .iter()
        .find(|(candidate, _)| *candidate == element)
        .map(|(_, name)| *name)
        .unwrap_or("unknown")
}

fn count_adjacency(board: &Board, x: usize, y: usize, element: u8, scan: &mut PushableScan) {
    let name = pushable_name(element);
    let mut unique_8 = false;
    let mut unique_cardinal = false;
    for dy in -1_i32..=1 {
        for dx in -1_i32..=1 {
            if dx == 0 && dy == 0 {
                continue;
            }
            let nx = x as i32 + dx;
            let ny = y as i32 + dy;
            if !(0..BOARD_WIDTH as i32).contains(&nx) || !(0..BOARD_HEIGHT as i32).contains(&ny) {
                continue;
            }
            let neighbor = board.tiles[ny as usize][nx as usize].element;
            if neighbor != E_CONVEYOR_CW && neighbor != E_CONVEYOR_CCW {
                continue;
            }
            unique_8 = true;
            *scan.pairs_8.entry(name).or_insert(0) += 1;
            if dx == 0 || dy == 0 {
                unique_cardinal = true;
                *scan.pairs_cardinal.entry(name).or_insert(0) += 1;
            }
        }
    }
    if unique_8 {
        *scan.unique_8.entry(name).or_insert(0) += 1;
        // `ElementConveyorTick` captures the target color in `Under` only for
        // `ElementDefs[Element].Cycle > -1` (`ELEMENTS.PAS:485-491`); cycle-less
        // pushables take the plain-tile branch and never capture `Under`.
        if element_cycle(element) > -1 {
            *scan.unique_stat_backed.entry(name).or_insert(0) += 1;
        }
    }
    if unique_cardinal {
        *scan.unique_cardinal.entry(name).or_insert(0) += 1;
    }
}

fn trim_ascii_start(mut bytes: &[u8]) -> &[u8] {
    while let Some((first, rest)) = bytes.split_first() {
        if first.is_ascii_whitespace() {
            bytes = rest;
        } else {
            break;
        }
    }
    bytes
}

fn count_ascii_case_insensitive(haystack: &[u8], needle: &[u8]) -> usize {
    if needle.is_empty() || haystack.len() < needle.len() {
        return 0;
    }
    haystack
        .windows(needle.len())
        .filter(|window| window.eq_ignore_ascii_case(needle))
        .count()
}

fn print_element_table(scans: &[WorldScan]) {
    println!("{}", header_line("Feature", scans));
    println!("{}", separator_line(scans));
    let rows: &[Metric] = &[
        ("Blink walls", |scan| scan.blink_walls),
        ("Conveyors", |scan| scan.conveyors),
        ("Scrolls", |scan| scan.scrolls),
        ("Objects", |scan| scan.objects),
        ("OOP `!...;...` links", |scan| scan.links),
        ("High bytes in stat data", |scan| scan.high_bytes),
        ("Key/door color 0", |scan| scan.key_or_door_color_zero),
        ("Static star tiles", |scan| scan.static_stars),
    ];
    for (label, value) in rows {
        let cells: Vec<String> = scans.iter().map(|scan| value(scan).to_string()).collect();
        println!("| {label} | {} |", cells.join(" | "));
    }
    println!();
}

fn header_line(label: &str, scans: &[WorldScan]) -> String {
    let names: Vec<&str> = scans.iter().map(|scan| scan.name.as_str()).collect();
    format!("| {label} | {} |", names.join(" | "))
}

fn separator_line(scans: &[WorldScan]) -> String {
    let cells: Vec<&str> = scans.iter().map(|_| "---:").collect();
    format!("| --- | {} |", cells.join(" | "))
}

fn print_pushable_table(scans: &[WorldScan]) {
    println!("Pushables adjacent to conveyors (reference `ElementDefs[...].Pushable`):");
    println!();
    println!(
        "| World | Unique pushables (8-neighbour) | Stat-backed pushables (8-neighbour) | Adjacency pairs (8-neighbour) | Unique pushables (cardinal only) | Adjacency pairs (cardinal only) |"
    );
    println!("| --- | --- | --- | --- | --- | --- |");
    for scan in scans {
        println!(
            "| {} | {} | {} | {} | {} | {} |",
            scan.name,
            format_counts(&scan.pushables.unique_8),
            format_counts(&scan.pushables.unique_stat_backed),
            format_counts(&scan.pushables.pairs_8),
            format_counts(&scan.pushables.unique_cardinal),
            format_counts(&scan.pushables.pairs_cardinal),
        );
    }
    println!();
}

fn format_counts(counts: &BTreeMap<&'static str, usize>) -> String {
    if counts.is_empty() {
        return "0".to_owned();
    }
    counts
        .iter()
        .map(|(name, count)| format!("{name} {count}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn print_command_table(scans: &[WorldScan]) {
    println!("OOP command occurrences (case-insensitive, all stat data):");
    println!();
    println!("{}", header_line("Command", scans));
    println!("{}", separator_line(scans));
    for (needle, key) in COMMANDS {
        let cells: Vec<String> = scans
            .iter()
            .map(|scan| scan.commands.get(key).copied().unwrap_or(0).to_string())
            .collect();
        println!("| `{needle}` | {} |", cells.join(" | "));
    }
    println!();
}

fn print_notes(scans: &[WorldScan]) {
    println!("Notes:");
    println!("- Keys are pushable in the reference (`ElementDefs[E_KEY].Pushable := true`,");
    println!("  `ELEMENTS.PAS:1661`), and cycle-less pushables move through the conveyor's");
    println!("  plain-tile branch (`ELEMENTS.PAS:495-499`), so keys are conveyor-movable.");
    println!("- `test-worlds/` is licensed material and stays untracked; this scan is read-only.");
    println!("- {} world(s) scanned.", scans.len());
}
