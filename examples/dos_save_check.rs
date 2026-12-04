//! Port side of the real-DOS save check (`extras/dos-save-check/`).
//!
//! `port` replays a key script on a world through the port's title `P` path and
//! writes a saved game. `diff` compares two saved games field by field. `show`
//! prints a saved game's current board stats.
//!
//! ```text
//! cargo run --example dos_save_check -- port WORLD.ZZT SCRIPT.keys OUT.SAV
//! cargo run --example dos_save_check -- diff DOS.SAV PORT.SAV
//! cargo run --example dos_save_check -- show FILE.SAV
//! ```
//!
//! The `port` run follows the menu `P` reload
//! (`src/tui/mod.rs::handle_menu_key`, `SRC/GAME.PAS:1636-1644`): load the full
//! world without the initial hint, run `BoardChange` on the current board, run
//! `BoardEnter`, and start paused.
//!
//! Script lines (`#` starts a comment):
//!
//! - `key NAME`: one key, using xdotool names (`Right`, `Left`, `Up`, `Down`,
//!   `Return`, `Escape`, `space`, or one character). With a text window open
//!   the key goes to the window; otherwise it goes to `apply_play_key`. After
//!   the key, one cycle runs if play is not frozen.
//! - `wait SECONDS CYCLES`: DOS sleeps `SECONDS`; the port runs `CYCLES`
//!   cycles.
//!
//! `diff` ignores `Stat::data_pointer`, which is the DOS heap address saved
//! verbatim. It exits with status 1 when the files differ.

use std::env;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use zzt_port::engine::{Engine, TextWindowLink};
use zzt_port::tui::apply_play_key;
use zzt_port::tui::game_flow::GameFlow;
use zzt_port::world::{BOARD_HEIGHT, BOARD_WIDTH, World, parse_world};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["port", world, script, out] => {
            port(Path::new(world), Path::new(script), Path::new(out)).map(|()| ExitCode::SUCCESS)
        }
        ["diff", a, b] => diff(Path::new(a), Path::new(b)),
        ["show", file] => show(Path::new(file)).map(|()| ExitCode::SUCCESS),
        _ => {
            eprintln!(
                "usage: dos_save_check port WORLD SCRIPT OUT.SAV | diff A.SAV B.SAV | show FILE"
            );
            return ExitCode::from(2);
        }
    };
    result.unwrap_or_else(|error| {
        eprintln!("error: {error}");
        ExitCode::from(2)
    })
}

enum Step {
    Key(String),
    Wait(u32),
}

fn parse_script(path: &Path) -> Result<Vec<Step>> {
    let mut steps = Vec::new();
    for (number, line) in fs::read_to_string(path)?.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            [] => {}
            ["key", name] => steps.push(Step::Key((*name).to_string())),
            ["wait", _seconds, cycles] => steps.push(Step::Wait(cycles.parse()?)),
            _ => {
                return Err(format!("{}:{}: bad line {line:?}", path.display(), number + 1).into());
            }
        }
    }
    Ok(steps)
}

fn key_code(name: &str) -> Result<KeyCode> {
    Ok(match name {
        "Right" => KeyCode::Right,
        "Left" => KeyCode::Left,
        "Up" => KeyCode::Up,
        "Down" => KeyCode::Down,
        "Return" => KeyCode::Enter,
        "Escape" => KeyCode::Esc,
        "space" => KeyCode::Char(' '),
        _ if name.chars().count() == 1 => KeyCode::Char(name.chars().next().unwrap_or(' ')),
        _ => return Err(format!("unsupported key {name:?}").into()),
    })
}

fn tick(engine: &mut Engine, flow: &GameFlow) -> Result<()> {
    if engine.text_window().is_none() && flow.tick_allowed() {
        engine.tick()?;
    }
    Ok(())
}

fn port(world_path: &Path, script: &Path, out: &Path) -> Result<()> {
    let steps = parse_script(script)?;
    let world = parse_world(&fs::read(world_path)?)?;
    let name = String::from_utf8_lossy(world.info.name.as_bytes()).into_owned();
    let mut engine = Engine::new_without_initial_hint(&world)?;
    engine.board_change_to_current();
    engine.begin_play();
    let mut flow = GameFlow::new(Some(world_path), name, engine.info().score);
    flow.begin_paused();
    let mut last_direction = None;

    for step in steps {
        match step {
            Step::Key(name) => {
                let code = key_code(&name)?;
                if engine.text_window().is_some() {
                    match code {
                        KeyCode::Up => engine.text_window_move(-1),
                        KeyCode::Down => engine.text_window_move(1),
                        KeyCode::Esc => engine.close_text_window(),
                        KeyCode::Enter => match engine.text_window().and_then(|w| w.link()) {
                            Some(TextWindowLink::Send(label)) => {
                                engine.send_text_window_link(&label);
                            }
                            _ => engine.close_text_window(),
                        },
                        _ => {}
                    }
                } else {
                    let key = KeyEvent::new(code, KeyModifiers::NONE);
                    let _ = apply_play_key(&mut engine, &mut flow, &mut last_direction, key);
                }
                tick(&mut engine, &flow)?;
            }
            Step::Wait(cycles) => {
                for _ in 0..cycles {
                    tick(&mut engine, &flow)?;
                }
            }
        }
    }
    engine.save_game(out)?;
    println!("wrote {}", out.display());
    Ok(())
}

fn load(path: &Path) -> Result<World> {
    Ok(parse_world(&fs::read(path)?)?)
}

fn diff(a_path: &Path, b_path: &Path) -> Result<ExitCode> {
    let (a, b) = (load(a_path)?, load(b_path)?);
    let mut differences = 0usize;
    let mut report = |what: String| {
        differences += 1;
        if differences <= 40 {
            println!("{what}");
        }
    };
    if format!("{:?}", a.info) != format!("{:?}", b.info) {
        report(format!("world info:\n  a {:?}\n  b {:?}", a.info, b.info));
    }
    let (ab, bb) = (
        &a.boards[a.info.current_board as usize],
        &b.boards[b.info.current_board as usize],
    );
    if format!("{:?}", ab.info) != format!("{:?}", bb.info) {
        report(format!("board info:\n  a {:?}\n  b {:?}", ab.info, bb.info));
    }
    if ab.stats.len() != bb.stats.len() {
        report(format!(
            "stat count: a={} b={}",
            ab.stats.len(),
            bb.stats.len()
        ));
    }
    for (index, (sa, sb)) in ab.stats.iter().zip(bb.stats.iter()).enumerate() {
        let (mut sa, mut sb) = (sa.clone(), sb.clone());
        sa.data_pointer = [0; 4];
        sb.data_pointer = [0; 4];
        if sa != sb {
            report(format!("stat {index}:\n  a {sa:?}\n  b {sb:?}"));
        }
    }
    for y in 0..BOARD_HEIGHT {
        for x in 0..BOARD_WIDTH {
            if ab.tiles[y][x] != bb.tiles[y][x] {
                report(format!(
                    "tile ({},{}): a {:?} b {:?}",
                    x + 1,
                    y + 1,
                    ab.tiles[y][x],
                    bb.tiles[y][x]
                ));
            }
        }
    }
    println!(
        "{} vs {}: {differences} difference(s) on board {}",
        a_path.display(),
        b_path.display(),
        a.info.current_board
    );
    Ok(if differences == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

fn show(path: &Path) -> Result<()> {
    let world = load(path)?;
    let board = &world.boards[world.info.current_board as usize];
    println!("current board {}", world.info.current_board);
    for (index, stat) in board.stats.iter().enumerate() {
        println!(
            "stat {index} ({},{}) step=({},{}) cycle={} data_pos={} data={:?}",
            stat.x,
            stat.y,
            stat.step_x,
            stat.step_y,
            stat.cycle,
            stat.data_pos,
            String::from_utf8_lossy(&stat.data[..stat.data.len().min(24)])
        );
    }
    Ok(())
}
