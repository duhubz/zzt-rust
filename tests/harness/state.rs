//! Canonical `.state` dump (version 1) for the Phase B differential harness.
//!
//! The port builds the same line-oriented text the oracle writes to
//! `<tick>.state` (`extras/differential/oracle.pas::DumpState`). The grammar,
//! field order, normalization rules, and hash definition live in
//! `docs/spec/phase-b.md` ("State dump format (version 1)").
//!
//! Strict records are compared after normalization; `sound` records are
//! diagnostic only and are dropped by [`normalize_state`] (DIV-030/DIV-044).

#![allow(dead_code)]

use std::fmt::Write;

use zzt_port::engine::Engine;
use zzt_port::world::{BOARD_HEIGHT, BOARD_WIDTH};

/// Builds the canonical version-1 state text for the current engine state at
/// the given trace checkpoint tick.
///
/// The board records come from `Engine::snapshot()`, which syncs runtime
/// programs into stats (`src/engine/mod.rs:2861-2888`). World info, RNG, tick
/// time, and the player glyph come from the live state; `is_save` must use the
/// loaded runtime value because the snapshot forces it to `true`. The `tick`
/// record is the checkpoint tick, not `EngineState::tick`: the reference oracle
/// dumps the checkpoint argument, and the port may freeze a tick for a text
/// window or pause; see `docs/spec/phase-b.md`.
pub fn state_text(engine: &Engine, tick: i16) -> String {
    let mut snapshot = engine.snapshot();
    let current = usize::try_from(snapshot.info.current_board).unwrap_or(0);
    // `Engine::snapshot` restores stat 0's player tile in monitor mode so a
    // saved game stays loadable (`src/engine/mod.rs:2870-2874`); the reference
    // state dump reads the live monitor tile instead (`GAME.PAS:1500-1502`).
    if engine.is_monitor_mode()
        && let Some(stat) = engine.state().board.stats.first()
    {
        let x = stat.x as i16;
        let y = stat.y as i16;
        if (1..=BOARD_WIDTH as i16).contains(&x) && (1..=BOARD_HEIGHT as i16).contains(&y) {
            let row = (y - 1) as usize;
            let column = (x - 1) as usize;
            snapshot.boards[current].tiles[row][column] = engine.state().board.tiles[row][column];
        }
    }
    let board = &snapshot.boards[current];
    let info = engine.info();
    let state = engine.state();

    let mut out = String::new();

    out.push_str("version 1\n");
    let _ = writeln!(out, "tick {tick}");
    let _ = writeln!(out, "tick_time {}", state.tick_time_duration);
    let _ = writeln!(out, "player_char {}", engine.player_character());

    // Probe a copy of the live RNG so the game state is untouched.
    let mut probe = state.rng.clone();
    let a = probe.next(100);
    let b = probe.next(100);
    let c = probe.next(100);
    let d = probe.next(100);
    let _ = writeln!(out, "rng_probe {a} {b} {c} {d}");
    // Diagnostic: the live `RandSeed`, recorded so a debug dump can be
    // reproduced with `--seed` (DIV-104). `normalize_state` drops it, like the
    // `sound` records, so it does not affect oracle comparison.
    let _ = writeln!(out, "seed {}", state.rng.seed());

    let mut keys = String::with_capacity(7);
    for key in info.keys {
        keys.push(if key { '1' } else { '0' });
    }
    let _ = write!(
        out,
        "world {} {} {} {} {} {} {} {} {} {} {} {} {}",
        info.ammo,
        info.gems,
        info.health,
        info.current_board,
        info.torches,
        info.torch_ticks,
        info.energizer_ticks,
        info.score,
        info.board_time_sec,
        info.board_time_hsec,
        u8::from(info.is_save),
        keys,
        info.name.len()
    );
    if !info.name.is_empty() {
        let _ = write!(out, " {}", hex_bytes(info.name.as_bytes()));
    }
    out.push('\n');

    for (index, flag) in info.flags.iter().enumerate() {
        let _ = write!(out, "flag {} {}", index + 1, flag.len());
        if !flag.is_empty() {
            let _ = write!(out, " {}", hex_bytes(flag.as_bytes()));
        }
        out.push('\n');
    }

    let _ = write!(out, "board {}", board.name.len());
    if !board.name.is_empty() {
        let _ = write!(out, " {}", hex_bytes(board.name.as_bytes()));
    }
    let _ = write!(out, " {}", board.info.max_shots);
    let _ = write!(out, " {}", u8::from(board.info.is_dark));
    for neighbor in board.info.neighbor_boards {
        let _ = write!(out, " {}", neighbor);
    }
    let _ = write!(out, " {}", u8::from(board.info.reenter_when_zapped));
    let _ = write!(out, " {}", board.info.message.len());
    if !board.info.message.is_empty() {
        let _ = write!(out, " {}", hex_bytes(board.info.message.as_bytes()));
    }
    let _ = write!(
        out,
        " {} {} {} {}",
        board.info.start_player_x,
        board.info.start_player_y,
        board.info.time_limit_sec,
        board.stats.len()
    );
    out.push('\n');

    for y in 1..=BOARD_HEIGHT {
        let _ = write!(out, "row {y}");
        for x in 1..=BOARD_WIDTH {
            let tile = board.tiles[y - 1][x - 1];
            let _ = write!(out, " {}:{}", tile.element, tile.color);
        }
        out.push('\n');
    }

    for (index, stat) in board.stats.iter().enumerate() {
        let _ = write!(
            out,
            "stat {index} {} {} {} {} {} {} {} {} {} {} {} {} {} {}",
            stat.x,
            stat.y,
            stat.step_x,
            stat.step_y,
            stat.cycle,
            stat.p1,
            stat.p2,
            stat.p3,
            stat.follower,
            stat.leader,
            stat.under.element,
            stat.under.color,
            stat.data_pos,
            stat.data.len()
        );
        if !stat.data.is_empty() {
            let _ = write!(out, " {}", hex_bytes(&stat.data));
        }
        out.push('\n');
    }

    // Diagnostic only: `normalize_state` drops every `sound` line.
    let sounds = &state.sounds;
    let _ = writeln!(out, "sound queued {}", sounds.len());
    for request in sounds {
        let _ = write!(out, "sound request {}", request.priority);
        let mut bytes = Vec::with_capacity(request.pattern.steps().len() * 2);
        for step in request.pattern.steps() {
            bytes.push(step.tone);
            bytes.push(step.duration);
        }
        if !bytes.is_empty() {
            let _ = write!(out, " {}", hex_bytes(&bytes));
        }
        out.push('\n');
    }

    out
}

/// Lowercase two-digit-per-byte hex; an empty slice yields an empty string.
pub fn hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// Normalizes a state dump for comparison (`docs/spec/phase-b.md`).
///
/// Strips one trailing `\r` and trailing ASCII spaces from each line, drops
/// empty lines, and drops the diagnostic `sound` and `seed` records.
pub fn normalize_state(text: &str) -> Vec<String> {
    text.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .map(|line| line.trim_end_matches(' '))
        .filter(|line| !line.is_empty())
        .filter(|line| {
            let record = line.split_whitespace().next();
            record != Some("sound") && record != Some("seed")
        })
        .map(str::to_string)
        .collect()
}

/// SHA-256 over the normalized text joined with `\n` plus a final `\n`.
pub fn state_hash(text: &str) -> String {
    let mut canonical = normalize_state(text).join("\n");
    canonical.push('\n');
    super::sha256(canonical.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    use zzt_port::engine::{E_MONITOR, Rng, element_def};
    use zzt_port::world::parse_world;

    fn demo_engine() -> Engine {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/DEMO.ZZT");
        let bytes = fs::read(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        let mut world = parse_world(&bytes)
            .unwrap_or_else(|error| panic!("cannot parse {}: {error}", path.display()));
        world.info.current_board = 0;
        let mut engine = Engine::new(&world).expect("DEMO.ZZT board 0 must load");
        engine.begin_play();
        engine.state_mut().tick = 0;
        engine.state_mut().rng = Rng::new(12345);
        engine
    }

    #[test]
    fn state_text_starts_with_the_version_line() {
        let text = state_text(&demo_engine(), 0);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.first().copied(), Some("version 1"));
        assert_eq!(
            lines.get(1).and_then(|line| line.split(' ').next()),
            Some("tick")
        );
        assert!(text.ends_with('\n'), "canonical text ends with a newline");
    }

    // Reference: the oracle writes the trace checkpoint argument to the `tick`
    // record (`extras/differential/oracle.pas::DumpState`), not `CurrentTick`;
    // the port can freeze `EngineState::tick` for a text window or pause
    // (see `docs/spec/phase-b.md`).
    #[test]
    fn tick_is_the_checkpoint_argument_not_the_engine_tick() {
        let mut engine = demo_engine();
        engine.state_mut().tick = 7;
        let text = state_text(&engine, 3);
        assert_eq!(text.lines().nth(1), Some("tick 3"));
    }

    // Reference: `GamePlayLoop` replaces stat 0's tile with the monitor element
    // (`SRC/GAME.PAS:1500-1502`); `Engine::snapshot` restores the player tile
    // for a loadable save (`src/engine/mod.rs:2870-2874`), so the harness must
    // read the live tile.
    #[test]
    fn monitor_mode_uses_the_live_player_tile() {
        let mut engine = demo_engine();
        engine.enter_monitor();
        let (x, y) = {
            let stat = &engine.state().board.stats[0];
            (stat.x as usize, stat.y as usize)
        };
        let text = state_text(&engine, 0);
        let row = text
            .lines()
            .find(|line| line.starts_with(&format!("row {y} ")))
            .expect("player row");
        let cells: Vec<&str> = row.split_whitespace().skip(2).collect();
        let expected = format!("{}:{}", E_MONITOR, element_def(E_MONITOR).color);
        assert_eq!(cells[x - 1], expected);
    }

    #[test]
    fn hex_bytes_is_deterministic_and_lowercase() {
        assert_eq!(hex_bytes(&[]), "");
        assert_eq!(hex_bytes(&[0x00, 0x0A, 0xFF]), "000aff");

        let engine = demo_engine();
        assert_eq!(state_text(&engine, 0), state_text(&engine, 0));
    }

    // Reference: `Randomize` seeds `RandSeed` from the DOS timer at startup
    // (`SRC/ZZT.PAS:146`); the debug/state dump records the live seed so a run
    // can be reproduced with `--seed` (DIV-104). The record is diagnostic and
    // dropped by `normalize_state`, like `sound`.
    #[test]
    fn state_text_records_the_live_seed() {
        let engine = demo_engine();
        assert!(
            state_text(&engine, 0)
                .lines()
                .any(|line| line == "seed 12345")
        );
    }

    #[test]
    fn normalize_state_drops_sound_seed_and_blank_lines() {
        let text =
            "version 1\r\nsound buffer 0 \r\nseed 12345\r\n\r\nrow 1 1:15 \nsound\n tick 0\n";
        assert_eq!(
            normalize_state(text),
            vec!["version 1", "row 1 1:15", " tick 0"]
        );
    }

    #[test]
    fn state_hash_is_stable_across_normalized_variants() {
        // Independently computed SHA-256 of "version 1\ntick 0\nrow 1 1:15\n".
        const EXPECTED: &str = "60ebc0e05b70bf94e511da7217c87d14a03d9a324ac328ca17715bfcf4e46e6d";

        let canonical = "version 1\ntick 0\nrow 1 1:15\n";
        let noisy = "version 1\r\nsound buffer 0\r\n\r\ntick 0 \r\nrow 1 1:15  \nsound\n";
        assert_eq!(state_hash(canonical), EXPECTED);
        assert_eq!(state_hash(noisy), EXPECTED);
        assert_eq!(state_hash(canonical).len(), 64);
    }
}
