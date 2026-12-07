//! Port-side deterministic replay and capture driver matching
//! `extras/differential/dbx_oracle.py`.
//!
//! Consumes the exact `probe.script` format used by `dbx_oracle.py run` and
//! writes matching 4000-byte `B800:0000` screen dumps (`<name>.bin`,
//! `<name>.txt`) plus structured `Board`/`World`/RNG state dumps
//! (`<name>.state.json`) at every `capture <name>` command.
//!
//! Usage:
//!
//! ```text
//! cargo run --example dbx_port_replay -- WORLD.ZZT --script probe.script --out out_dir
//! ```

#[path = "../tests/harness/snapshot.rs"]
mod snapshot;

use std::collections::VecDeque;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde::Serialize;
use snapshot::snapshot_play_with_screen;
use zzt_port::cp437::cp437_char;
use zzt_port::engine::Engine;
use zzt_port::tui::game_flow::{GameFlow, Mode};
use zzt_port::tui::render::{BoardSnapshot, RenderOptions, ScreenBuffer};
use zzt_port::tui::{apply_play_key, step_dos_tick};
use zzt_port::world::{BOARD_HEIGHT, BOARD_WIDTH, parse_world};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

enum Step {
    Key(KeyEvent),
    Pin { seed: u32, tick: i16 },
    Wait(u32),
    WaitPause,
    WaitWindow,
    Capture(String),
}

#[derive(Serialize)]
struct StateDump {
    rand_seed: u32,
    current_tick: i16,
    game_paused: bool,
    world: WorldDump,
    board: BoardDump,
}

#[derive(Serialize)]
struct WorldDump {
    ammo: i16,
    gems: i16,
    keys: [bool; 7],
    health: i16,
    current_board: i16,
    torches: i16,
    torch_ticks: i16,
    energizer_ticks: i16,
    score: i16,
    name_hex: String,
    flags_hex: [String; 10],
    board_time_sec: i16,
    board_time_hsec: i16,
    is_save: bool,
}

#[derive(Serialize)]
struct BoardDump {
    name_hex: String,
    max_shots: u8,
    is_dark: bool,
    neighbor_boards: [u8; 4],
    reenter_when_zapped: bool,
    message_hex: String,
    start_player_x: u8,
    start_player_y: u8,
    time_limit_sec: i16,
    tiles: Vec<Vec<[u8; 2]>>,
    stats: Vec<StatDump>,
}

#[derive(Serialize)]
struct StatDump {
    x: u8,
    y: u8,
    step_x: i16,
    step_y: i16,
    cycle: i16,
    p1: u8,
    p2: u8,
    p3: u8,
    follower: i16,
    leader: i16,
    under: [u8; 2],
    data_pos: i16,
    data_hex: String,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut world_path: Option<PathBuf> = None;
    let mut script_path: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut save_path: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--script" => {
                script_path = Some(PathBuf::from(
                    args.get(i + 1).ok_or("missing value for --script")?,
                ));
                i += 2;
            }
            "--out" => {
                out_dir = Some(PathBuf::from(
                    args.get(i + 1).ok_or("missing value for --out")?,
                ));
                i += 2;
            }
            "--save" => {
                save_path = Some(PathBuf::from(
                    args.get(i + 1).ok_or("missing value for --save")?,
                ));
                i += 2;
            }
            "--help" | "-h" => {
                println!(
                    "usage: dbx_port_replay <WORLD.ZZT|GAME.SAV> --script <probe.script> --out <out_dir> [--save <out.sav>]"
                );
                return Ok(());
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown flag: {other}").into());
            }
            other => {
                world_path = Some(PathBuf::from(other));
                i += 1;
            }
        }
    }

    let world_path = world_path.ok_or("missing WORLD.ZZT argument")?;
    let script_path = script_path.ok_or("missing --script argument")?;
    let out_dir = out_dir.ok_or("missing --out argument")?;

    let steps = parse_script(&script_path)?;
    let world = parse_world(&fs::read(&world_path)?)?;
    let world_name: String = world
        .info
        .name
        .as_bytes()
        .iter()
        .map(|&b| cp437_char(b))
        .collect();

    let is_sav = world_path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("sav"));

    let mut engine = if is_sav {
        // Mirror menu `R` restore (`SRC/GAME.PAS:1659-1665`): restore saved
        // game without `BoardEnter` so `StartPlayerX/Y` stays preserved.
        let mut restored = Engine::load_game(&world_path)?;
        restored.begin_paused();
        restored.state_mut().clear_screen_events();
        restored
    } else {
        // Mirror startup title-screen monitor entry (`GAME.PAS:1493, 1503-1504`):
        // `GameTitleLoop` opens board 0 and runs `DisplayMessage(0, '')`, which
        // removes any saved `(0, 0)` stat on board 0 and writes its `Under` into
        // `Board.Tiles[0][0]`. Menu `P` reloads the world via `WorldLoad` without
        // calling `BoardCreate`, carrying `Board.Tiles[0][0]` into play.
        let mut title_world = world.clone();
        title_world.info.current_board = 0;
        let mut title_engine = Engine::new_without_initial_hint(&title_world)?;
        title_engine.enter_monitor();
        let carried_tile_0_0 = title_engine.state().tile_0_0();

        // Mirror menu `P` play entry (`SRC/GAME.PAS:1636-1644`): load full world
        // without initial hint, run `BoardChange` on the current board, `BoardEnter`,
        // and start paused.
        let mut play = Engine::new_without_initial_hint(&world)?;
        play.state_mut().set_tile_0_0(carried_tile_0_0);
        play.board_change_to_current();
        play.begin_play();
        play.begin_paused();
        play.state_mut().clear_screen_events();
        play
    };

    let mut board_screen = ScreenBuffer::rebuild(&engine);
    let mut text_window_board: Option<BoardSnapshot> = None;
    let mut flow = GameFlow::new(Some(&world_path), world_name, engine.info().score);
    flow.begin_paused();
    let mut last_direction: Option<(i16, i16)> = None;
    let mut key_queue: VecDeque<KeyEvent> = VecDeque::new();

    for step in steps {
        match step {
            Step::Key(key) => {
                key_queue.push_back(key);
            }
            Step::Pin { seed, tick } => {
                engine.seed_rng(seed);
                engine.state_mut().tick = tick;
            }
            Step::Wait(count) => {
                for _ in 0..count {
                    wait_one_cycle_break(
                        &mut engine,
                        &mut flow,
                        &mut last_direction,
                        &mut key_queue,
                        &mut board_screen,
                        &mut text_window_board,
                    )?;
                }
            }
            Step::WaitPause => {
                wait_until_paused(
                    &mut engine,
                    &mut flow,
                    &mut last_direction,
                    &mut key_queue,
                    &mut board_screen,
                    &mut text_window_board,
                )?;
            }
            Step::WaitWindow => {
                wait_until_window(
                    &mut engine,
                    &mut flow,
                    &mut last_direction,
                    &mut key_queue,
                    &mut board_screen,
                    &mut text_window_board,
                )?;
            }
            Step::Capture(name) => {
                write_capture(&out_dir, &name, &engine, &board_screen, &flow)?;
            }
        }
    }

    if let Some(path) = save_path {
        engine.save_game(&path)?;
    }

    println!("wrote port captures to {}", out_dir.display());
    Ok(())
}

/// Advances to the next `GAME.PAS:1584` (`CurrentTick := CurrentTick + 1`)
/// cycle-breakpoint stop.
///
/// - When `GamePaused` is set, consumes queued keys through the paused loop
///   until a walkable move unpauses, then stops *before* cycle 1 ticks
///   (`GAME.PAS:1562-1567` sets `CurrentStatTicked := Board.StatCount + 1`,
///   which immediately trips line 1584 before any stat ticks).
/// - When unpaused, consumes at most one queued key for `InputUpdate` and runs
///   one full cycle (plus any blocking text-window keys queued for a window
///   opened mid-cycle), stopping before the next cycle begins.
fn wait_one_cycle_break(
    engine: &mut Engine,
    flow: &mut GameFlow,
    last_direction: &mut Option<(i16, i16)>,
    key_queue: &mut VecDeque<KeyEvent>,
    board_screen: &mut ScreenBuffer,
    text_window_board: &mut Option<BoardSnapshot>,
) -> Result<()> {
    if flow.mode() == Mode::Paused {
        while flow.mode() == Mode::Paused {
            let Some(key) = key_queue.pop_front() else {
                return Err(
                    "wait while paused with no unpause key queued (DOS would wait forever)".into(),
                );
            };
            if engine.text_window().is_some() {
                step_dos_tick(
                    engine,
                    flow,
                    last_direction,
                    &[key],
                    board_screen,
                    text_window_board,
                )?;
            } else {
                let _ = apply_play_key(engine, flow, last_direction, key);
                if engine.text_window().is_some() {
                    engine.complete_blocked_oop_pass();
                }
                drain_screen(engine, board_screen, text_window_board);
            }
        }
        // Unpaused! Stop right before cycle 1 starts (matching `GAME.PAS:1584`).
        return Ok(());
    }

    let first_keys: Vec<KeyEvent> = key_queue.pop_front().into_iter().collect();
    step_dos_tick(
        engine,
        flow,
        last_direction,
        &first_keys,
        board_screen,
        text_window_board,
    )?;

    // In DOS, `TextWindowSelect` and `GameDebugPrompt` (`SidebarPromptString`)
    // block inside the stat tick and consume keys until closed, then finish the
    // remaining stats in the same cycle before returning to `GAME.PAS:1584`.
    while engine.text_window().is_some() || flow.mode() == Mode::DebugPrompt {
        let Some(key) = key_queue.pop_front() else {
            return Err("blocking modal opened mid-cycle with no closing key queued".into());
        };
        step_dos_tick(
            engine,
            flow,
            last_direction,
            &[key],
            board_screen,
            text_window_board,
        )?;
    }

    // If the cycle re-entered `GamePaused` (passage teleport, zap-reenter, or
    // `P`), DOS enters the paused loop without reaching `GAME.PAS:1584` until
    // an unpause key runs; mirror that here so `wait 1` always stops at 1584.
    if flow.mode() == Mode::Paused {
        return wait_one_cycle_break(
            engine,
            flow,
            last_direction,
            key_queue,
            board_screen,
            text_window_board,
        );
    }
    Ok(())
}

/// Advances cycles until `GamePaused` becomes true (for passage teleports,
/// zap-reenter, or pressing `P`), stopping at the paused loop (`GAME.PAS:1534`).
fn wait_until_paused(
    engine: &mut Engine,
    flow: &mut GameFlow,
    last_direction: &mut Option<(i16, i16)>,
    key_queue: &mut VecDeque<KeyEvent>,
    board_screen: &mut ScreenBuffer,
    text_window_board: &mut Option<BoardSnapshot>,
) -> Result<()> {
    // If already paused with a queued key (e.g. stepping onto an adjacent
    // passage directly from initial pause), deliver that key first so we stop
    // at the *next* `GamePaused` entry, matching `dbx_oracle.py`'s
    // `_step_to_break(gdb, paused_input)`.
    if flow.mode() == Mode::Paused && !key_queue.is_empty() {
        let key = key_queue.pop_front().unwrap();
        let _ = apply_play_key(engine, flow, last_direction, key);
        if engine.text_window().is_some() {
            engine.complete_blocked_oop_pass();
        }
        drain_screen(engine, board_screen, text_window_board);
        if flow.mode() == Mode::Paused {
            return Ok(());
        }
    }
    for _ in 0..10_000 {
        if flow.mode() == Mode::Paused {
            return Ok(());
        }
        let first_keys: Vec<KeyEvent> = key_queue.pop_front().into_iter().collect();
        step_dos_tick(
            engine,
            flow,
            last_direction,
            &first_keys,
            board_screen,
            text_window_board,
        )?;
        while engine.text_window().is_some() {
            let Some(key) = key_queue.pop_front() else {
                return Err("text window opened during wait_pause with no closing key".into());
            };
            step_dos_tick(
                engine,
                flow,
                last_direction,
                &[key],
                board_screen,
                text_window_board,
            )?;
        }
        if flow.mode() == Mode::Paused {
            return Ok(());
        }
    }
    Err("wait_pause did not enter GamePaused within 10000 cycles".into())
}

/// Advances until `TextWindowSelect`'s `InputUpdate` (`TXTWIND.PAS:287`):
/// - If a text window is already open, delivers one queued key to it.
/// - Otherwise advances cycles until a text window opens.
fn wait_until_window(
    engine: &mut Engine,
    flow: &mut GameFlow,
    last_direction: &mut Option<(i16, i16)>,
    key_queue: &mut VecDeque<KeyEvent>,
    board_screen: &mut ScreenBuffer,
    text_window_board: &mut Option<BoardSnapshot>,
) -> Result<()> {
    if engine.text_window().is_some() {
        let keys: Vec<KeyEvent> = key_queue.pop_front().into_iter().collect();
        step_dos_tick(
            engine,
            flow,
            last_direction,
            &keys,
            board_screen,
            text_window_board,
        )?;
        return Ok(());
    }
    for _ in 0..10_000 {
        let keys: Vec<KeyEvent> = key_queue.pop_front().into_iter().collect();
        step_dos_tick(
            engine,
            flow,
            last_direction,
            &keys,
            board_screen,
            text_window_board,
        )?;
        if engine.text_window().is_some() {
            return Ok(());
        }
    }
    Err("wait_window did not open a text window within 10000 cycles".into())
}

fn drain_screen(
    engine: &mut Engine,
    board_screen: &mut ScreenBuffer,
    text_window_board: &mut Option<BoardSnapshot>,
) {
    let events = engine.take_screen_events();
    if engine.text_window().is_none()
        && let Some(saved) = text_window_board.take()
    {
        board_screen.restore_board(&saved);
    }
    if text_window_board.is_none() {
        for event in events {
            board_screen.apply(event);
        }
    }
    if engine.text_window().is_some() && text_window_board.is_none() {
        *text_window_board = Some(board_screen.save_board());
    }
}

fn write_capture(
    out_dir: &Path,
    name: &str,
    engine: &Engine,
    board_screen: &ScreenBuffer,
    flow: &GameFlow,
) -> Result<()> {
    fs::create_dir_all(out_dir)?;
    let screen =
        snapshot_play_with_screen(engine, board_screen, flow, RenderOptions::default(), true);
    let bytes = screen.to_bytes();
    fs::write(out_dir.join(format!("{name}.bin")), &bytes)?;

    let mut text = String::new();
    for row in &screen.rows {
        let mut line = String::new();
        for cell in row {
            line.push(char::from(cell.character));
        }
        text.push_str(line.trim_end());
        text.push('\n');
    }
    fs::write(out_dir.join(format!("{name}.txt")), text)?;

    let state = build_state_dump(engine, flow);
    let json = serde_json::to_string_pretty(&state)?;
    fs::write(
        out_dir.join(format!("{name}.state.json")),
        format!("{json}\n"),
    )?;
    Ok(())
}

fn build_state_dump(engine: &Engine, flow: &GameFlow) -> StateDump {
    let snapshot = engine.snapshot();
    let current = usize::try_from(snapshot.info.current_board).unwrap_or(0);
    let board = &snapshot.boards[current];
    let info = engine.info();
    let state = engine.state();

    let mut tiles = Vec::with_capacity(BOARD_HEIGHT);
    for board_row in &board.tiles {
        let mut row = Vec::with_capacity(BOARD_WIDTH);
        for tile in board_row {
            row.push([tile.element, tile.color]);
        }
        tiles.push(row);
    }

    let stats = board
        .stats
        .iter()
        .map(|s| StatDump {
            x: s.x,
            y: s.y,
            step_x: s.step_x,
            step_y: s.step_y,
            cycle: s.cycle,
            p1: s.p1,
            p2: s.p2,
            p3: s.p3,
            follower: s.follower,
            leader: s.leader,
            under: [s.under.element, s.under.color],
            data_pos: s.data_pos,
            data_hex: hex_bytes(&s.data),
        })
        .collect();

    let flags_hex: [String; 10] = std::array::from_fn(|i| hex_bytes(info.flags[i].as_bytes()));

    StateDump {
        rand_seed: state.rng.seed(),
        current_tick: state.tick,
        game_paused: flow.mode() == Mode::Paused || engine.is_paused(),
        world: WorldDump {
            ammo: info.ammo,
            gems: info.gems,
            keys: info.keys,
            health: info.health,
            current_board: info.current_board,
            torches: info.torches,
            torch_ticks: info.torch_ticks,
            energizer_ticks: info.energizer_ticks,
            score: info.score,
            name_hex: hex_bytes(info.name.as_bytes()),
            flags_hex,
            board_time_sec: info.board_time_sec,
            board_time_hsec: info.board_time_hsec,
            is_save: info.is_save,
        },
        board: BoardDump {
            name_hex: hex_bytes(board.name.as_bytes()),
            max_shots: board.info.max_shots,
            is_dark: board.info.is_dark,
            neighbor_boards: board.info.neighbor_boards,
            reenter_when_zapped: board.info.reenter_when_zapped,
            message_hex: hex_bytes(board.info.message.as_bytes()),
            start_player_x: board.info.start_player_x,
            start_player_y: board.info.start_player_y,
            time_limit_sec: board.info.time_limit_sec,
            tiles,
            stats,
        },
    }
}

fn hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

fn parse_script(path: &Path) -> Result<Vec<Step>> {
    let mut steps = Vec::new();
    for (index, raw) in fs::read_to_string(path)?.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let command = parts[0].to_ascii_lowercase();
        let args = &parts[1..];
        match command.as_str() {
            "wait" => {
                if args.len() != 1 {
                    return Err(
                        format!("{}:{}: bad wait: {line:?}", path.display(), index + 1).into(),
                    );
                }
                let n = parse_u32(args[0])?;
                steps.push(Step::Wait(n));
            }
            "wait_pause" => {
                if !args.is_empty() {
                    return Err(format!(
                        "{}:{}: bad wait_pause: {line:?}",
                        path.display(),
                        index + 1
                    )
                    .into());
                }
                steps.push(Step::WaitPause);
            }
            "wait_window" => {
                if !args.is_empty() {
                    return Err(format!(
                        "{}:{}: bad wait_window: {line:?}",
                        path.display(),
                        index + 1
                    )
                    .into());
                }
                steps.push(Step::WaitWindow);
            }
            "key" => {
                if args.len() != 1 {
                    return Err(
                        format!("{}:{}: bad key: {line:?}", path.display(), index + 1).into(),
                    );
                }
                steps.push(Step::Key(parse_key(args[0])?));
            }
            "capture" => {
                if args.len() != 1 {
                    return Err(
                        format!("{}:{}: bad capture: {line:?}", path.display(), index + 1).into(),
                    );
                }
                steps.push(Step::Capture(args[0].to_string()));
            }
            "pin" => {
                if args.len() != 2 {
                    return Err(
                        format!("{}:{}: bad pin: {line:?}", path.display(), index + 1).into(),
                    );
                }
                let seed = parse_u32(args[0])?;
                let tick = parse_u32(args[1])? as i16;
                steps.push(Step::Pin { seed, tick });
            }
            _ => {
                return Err(format!(
                    "{}:{}: unknown script command: {command:?}",
                    path.display(),
                    index + 1
                )
                .into());
            }
        }
    }
    Ok(steps)
}

fn parse_u32(text: &str) -> Result<u32> {
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Ok(u32::from_str_radix(hex, 16)?)
    } else {
        Ok(text.parse::<u32>()?)
    }
}

fn parse_key(raw: &str) -> Result<KeyEvent> {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    let (modifiers, rest) = if let Some(after) = lower.strip_prefix("shift+") {
        (KeyModifiers::SHIFT, after)
    } else {
        (KeyModifiers::NONE, lower.as_str())
    };
    let code = match rest {
        "right" => KeyCode::Right,
        "left" => KeyCode::Left,
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "enter" | "return" => KeyCode::Enter,
        "escape" | "esc" => KeyCode::Esc,
        "space" => KeyCode::Char(' '),
        "tab" => KeyCode::Tab,
        "backspace" => KeyCode::Backspace,
        "f1" => KeyCode::F(1),
        "f2" => KeyCode::F(2),
        "f3" => KeyCode::F(3),
        "f4" => KeyCode::F(4),
        _ if trimmed.len() == 1 && modifiers.is_empty() => {
            KeyCode::Char(trimmed.chars().next().unwrap())
        }
        _ => return Err(format!("unknown key name: {raw:?}").into()),
    };
    Ok(KeyEvent::new(code, modifiers))
}
