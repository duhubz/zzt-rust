use std::env;
use std::error::Error;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use zzt_port::editor::{self, Editor};
use zzt_port::engine::{Engine, Rng};
use zzt_port::gui::{self, WindowHandle};
use zzt_port::prefs::{self, AspectMode, DisplayPrefs, Scanlines};
use zzt_port::session::SessionState;
use zzt_port::startup::{self, StartupConfig, StartupError, StartupWorld};
use zzt_port::timing::TickTimeCounter;
use zzt_port::tui::render::RenderOptions;
use zzt_port::tui::{self, SessionOptions, TuiOutcome, VideoMode};
use zzt_port::world::{
    parse_world, serialize_world, world_from_json, world_to_json, write_world_bytes_atomic,
};

/// Outcome of CLI argument dispatch so `main` returns the matching exit code.
enum Dispatch {
    /// No game session ran (`--help`).
    NoSession,
    /// A game or editor session ran and exited cleanly.
    Session,
    /// Invalid arguments.
    UsageError,
}

/// Port display CLI flags (`--tui`, `--fullscreen`, `--windowed`,
/// `--scanlines`, `--aspect`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct DisplayCli {
    tui: bool,
    fullscreen: Option<bool>,
    scanlines: Option<Scanlines>,
    aspect: Option<AspectMode>,
}

impl DisplayCli {
    fn apply_to(self, mut prefs: DisplayPrefs) -> DisplayPrefs {
        if let Some(fullscreen) = self.fullscreen {
            prefs.fullscreen = fullscreen;
        }
        if let Some(scanlines) = self.scanlines {
            prefs.scanlines = scanlines;
        }
        if let Some(aspect) = self.aspect {
            prefs.aspect = aspect;
        }
        prefs
    }
}

/// The command line after parsing flags. Kept separate from dispatch so the
/// accepted forms can be unit-tested without opening a terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Command {
    /// No world argument: resolve the configured default world.
    Default {
        configure: bool,
    },
    Help,
    Edit(String),
    /// Start play directly, optionally after configuration.
    Play {
        path: String,
        configure: bool,
    },
    /// Open the title menu on this world, optionally after configuration.
    Open {
        path: String,
        configure: bool,
    },
    /// Dump a `.ZZT`/`.SAV` world as pretty JSON to stdout (ADR 0070).
    DumpJson(String),
    /// Convert a JSON world file (or `-` for stdin) to `.ZZT` (ADR 0070).
    FromJson {
        input: String,
        output: String,
    },
    Invalid,
}

/// Parses the port's modern `--` flags plus the reference's DOS-style
/// arguments. Positionals use last-wins like `ParseArguments`
/// (`SRC/ZZT.PAS:46-50`); `/T`/`/R` and unknown `/` switches are ignored
/// (`SRC/ZZT.PAS:38-45`). Absolute Unix paths are treated as positionals
/// because they also begin with `/`.
fn parse_args(args: &[String]) -> Command {
    let mut configure = false;
    let mut help = false;
    let mut has_board = false;
    let mut edit: Option<String> = None;
    let mut play: Option<String> = None;
    let mut dump_json: Option<String> = None;
    let mut from_json: Option<(String, String)> = None;
    let mut world: Option<String> = None;
    let mut index = 0;

    while index < args.len() {
        let arg = &args[index];
        if arg == "--help" || arg == "-h" {
            help = true;
            index += 1;
        } else if arg == "--configure" {
            configure = true;
            index += 1;
        } else if arg == "--edit" {
            let Some(path) = args.get(index + 1) else {
                return Command::Invalid;
            };
            if path.starts_with('-') {
                return Command::Invalid;
            }
            edit = Some(path.clone());
            index += 2;
        } else if arg == "--play" {
            let Some(path) = args.get(index + 1) else {
                return Command::Invalid;
            };
            if path.starts_with('-') {
                return Command::Invalid;
            }
            play = Some(path.clone());
            index += 2;
        } else if arg == "--dump-json" {
            let Some(path) = args.get(index + 1) else {
                return Command::Invalid;
            };
            if path.starts_with('-') {
                return Command::Invalid;
            }
            dump_json = Some(path.clone());
            index += 2;
        } else if arg == "--from-json" {
            let Some(input) = args.get(index + 1) else {
                return Command::Invalid;
            };
            let Some(output) = args.get(index + 2) else {
                return Command::Invalid;
            };
            if (input.starts_with('-') && input != "-") || output.starts_with('-') {
                return Command::Invalid;
            }
            from_json = Some((input.clone(), output.clone()));
            index += 3;
        } else if arg == "--board" || arg == "-b" {
            // Port convenience flag for jumping directly to a board (ADR 0070);
            // `parse_board` validates the integer value.
            if args.get(index + 1).is_none() {
                return Command::Invalid;
            }
            has_board = true;
            index += 2;
        } else if arg == "--seed" {
            // Port test hook for reproducible runs (DIV-104, ADR 0052
            // amendment); `parse_seed` validates the value.
            if args.get(index + 1).is_none() {
                return Command::Invalid;
            }
            index += 2;
        } else if arg == "--tui" || arg == "--fullscreen" || arg == "--windowed" {
            // Graphical/terminal display flags (ADR 0069); validated by
            // `parse_display_cli`.
            index += 1;
        } else if arg == "--scanlines" || arg == "--aspect" {
            if args.get(index + 1).is_none() {
                return Command::Invalid;
            }
            index += 2;
        } else if arg.starts_with('-') {
            return Command::Invalid;
        } else if is_dos_switch(arg) {
            // DOS switch (`SRC/ZZT.PAS:38-45`): `/T` and `/R` are accepted
            // no-ops in the port, and unknown switches are ignored.
            index += 1;
        } else {
            world = Some(arg.clone());
            index += 1;
        }
    }

    if help {
        return Command::Help;
    }
    if let Some(path) = dump_json {
        if from_json.is_some()
            || edit.is_some()
            || play.is_some()
            || world.is_some()
            || configure
            || has_board
        {
            return Command::Invalid;
        }
        return Command::DumpJson(path);
    }
    if let Some((input, output)) = from_json {
        if edit.is_some() || play.is_some() || world.is_some() || configure || has_board {
            return Command::Invalid;
        }
        return Command::FromJson { input, output };
    }
    if let Some(path) = edit {
        if play.is_some() || world.is_some() {
            return Command::Invalid;
        }
        return Command::Edit(path);
    }
    if let Some(path) = play {
        // A later positional wins, matching `StartupWorldFileName := pArg`.
        return Command::Play {
            path: world.unwrap_or(path),
            configure,
        };
    }
    if let Some(path) = world {
        return Command::Open { path, configure };
    }
    Command::Default { configure }
}

/// Whether `arg` is a reference DOS switch.
///
/// `ParseArguments` treats any argument starting with `/` as a switch
/// (`SRC/ZZT.PAS:38-45`). On Windows that is unambiguous because absolute
/// paths start with a drive letter. On Unix an absolute path also starts with
/// `/`, so a switch is a single-segment word with no extension or path
/// separator that does not name an existing file; `/T`, `/R`, and `/BOGUS`
/// stay switches, while `/tmp/DEMO.ZZT` and an existing `/tmp` are paths.
fn is_dos_switch(arg: &str) -> bool {
    if !arg.starts_with('/') {
        return false;
    }
    if cfg!(windows) {
        return !Path::new(arg).is_absolute();
    }
    let rest = &arg[1..];
    !rest.is_empty() && !rest.contains('/') && !rest.contains('.') && !Path::new(arg).exists()
}

/// Parses the port's `--seed <n>` test hook. The reference `Randomize`s
/// `RandSeed` from the DOS timer at startup (`SRC/ZZT.PAS:146`); the override
/// makes a session reproducible for tests and bug reports (DIV-104, ADR 0052
/// amendment). An invalid or missing value is a usage error.
fn parse_seed(args: &[String]) -> Result<Option<u32>, ()> {
    let mut index = 0;
    let mut seed = None;
    while index < args.len() {
        match args[index].as_str() {
            "--seed" => {
                let Some(value) = args.get(index + 1) else {
                    return Err(());
                };
                seed = Some(value.parse::<u32>().map_err(|_| ())?);
                index += 2;
            }
            "--edit" | "--play" | "--board" | "-b" | "--scanlines" | "--aspect" | "--dump-json" => {
                index += 2;
            }
            "--from-json" => {
                index += 3;
            }
            _ => {
                index += 1;
            }
        }
    }
    Ok(seed)
}

/// Parses `--board <n>` / `-b <n>` to jump directly to a board index on startup
/// (ADR 0070). Rejects negative, out-of-`i16`, or non-integer values.
fn parse_board(args: &[String]) -> Result<Option<u16>, ()> {
    let mut index = 0;
    let mut board = None;
    while index < args.len() {
        match args[index].as_str() {
            "--board" | "-b" => {
                let Some(value) = args.get(index + 1) else {
                    return Err(());
                };
                let parsed = value.parse::<u16>().map_err(|_| ())?;
                if parsed > i16::MAX as u16 {
                    return Err(());
                }
                board = Some(parsed);
                index += 2;
            }
            "--edit" | "--play" | "--seed" | "--scanlines" | "--aspect" | "--dump-json" => {
                index += 2;
            }
            "--from-json" => {
                index += 3;
            }
            _ => {
                index += 1;
            }
        }
    }
    Ok(board)
}

/// Parses display flags (`--tui`, `--fullscreen`, `--windowed`,
/// `--scanlines <off|light|strong>`).
fn parse_display_cli(args: &[String]) -> Result<DisplayCli, ()> {
    let mut cli = DisplayCli::default();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--tui" => {
                cli.tui = true;
                index += 1;
            }
            "--fullscreen" => {
                cli.fullscreen = Some(true);
                index += 1;
            }
            "--windowed" => {
                cli.fullscreen = Some(false);
                index += 1;
            }
            "--scanlines" => {
                let Some(value) = args.get(index + 1) else {
                    return Err(());
                };
                cli.scanlines = Some(Scanlines::parse(value).ok_or(())?);
                index += 2;
            }
            "--aspect" => {
                let Some(value) = args.get(index + 1) else {
                    return Err(());
                };
                cli.aspect = Some(AspectMode::parse(value).ok_or(())?);
                index += 2;
            }
            "--edit" | "--play" | "--seed" | "--board" | "-b" | "--dump-json" => {
                index += 2;
            }
            "--from-json" => {
                index += 3;
            }
            _ => {
                index += 1;
            }
        }
    }
    Ok(cli)
}

fn main() -> ExitCode {
    // Register the executable-relative data directories once, before any world
    // or resource lookup (ADR 0074).
    startup::init_program_data_dirs();
    // The reference always runs `GameConfigure` before `ParseArguments`
    // (`SRC/ZZT.PAS:154-155`), so `zzt.cfg` applies to every launch.
    let cwd = match env::current_dir() {
        Ok(cwd) => cwd,
        Err(error) => {
            eprintln!("error: could not determine the working directory: {error}");
            return ExitCode::FAILURE;
        }
    };
    let config = startup::load(&cwd);
    let args: Vec<String> = env::args().skip(1).collect();

    // Validate CLI arguments before opening a graphical window so `--help` and
    // usage errors never flash a window.
    let display_cli = match parse_display_cli(&args) {
        Ok(cli) => cli,
        Err(()) => {
            usage_error();
            return ExitCode::from(2);
        }
    };
    if parse_seed(&args).is_err() || parse_board(&args).is_err() {
        usage_error();
        return ExitCode::from(2);
    }
    match parse_args(&args) {
        Command::Help => {
            print_usage();
            return ExitCode::SUCCESS;
        }
        Command::DumpJson(path) => {
            return match run_dump_json(&cwd, &path) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("error: {}", tui::render::sanitize_text(&error.to_string()));
                    ExitCode::FAILURE
                }
            };
        }
        Command::FromJson { input, output } => {
            return match run_from_json(&cwd, &input, &output) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("error: {}", tui::render::sanitize_text(&error.to_string()));
                    ExitCode::FAILURE
                }
            };
        }
        Command::Invalid => {
            usage_error();
            return ExitCode::from(2);
        }
        _ => {}
    }

    if display_cli.tui {
        return match dispatch(&cwd, &config, &args, None) {
            Ok(Dispatch::Session | Dispatch::NoSession) => ExitCode::SUCCESS,
            Ok(Dispatch::UsageError) => ExitCode::from(2),
            Err(error) => {
                // Sanitize control characters so a crafted config/path cannot
                // inject terminal escapes into stderr.
                eprintln!("error: {}", tui::render::sanitize_text(&error.to_string()));
                ExitCode::FAILURE
            }
        };
    }

    // Default: native graphical window with persisted display preferences
    // (ADR 0069). Close immediately on quit without showing the DOS
    // registration/nag exit screen (DIV-062).
    let initial_prefs = display_cli.apply_to(prefs::load());
    let run_result = gui::run_with_window(initial_prefs, move |window| {
        match dispatch(&cwd, &config, &args, Some(&window)) {
            Ok(Dispatch::Session | Dispatch::NoSession) => Ok(ExitCode::SUCCESS),
            Ok(Dispatch::UsageError) => Ok(ExitCode::from(2)),
            Err(error) => Err(error.to_string()),
        }
    });

    match run_result {
        Ok(Ok(code)) => code,
        Ok(Err(message)) => {
            eprintln!("error: {}", tui::render::sanitize_text(&message));
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!(
                "error: {} (pass --tui to run in a terminal)",
                tui::render::sanitize_text(&error.to_string())
            );
            ExitCode::FAILURE
        }
    }
}

/// Bundles session launch parameters for [`run_world`].
struct LaunchOptions {
    start_in_menu: bool,
    editor_enabled: bool,
    configure_first: bool,
    registered: bool,
    seed: Option<u32>,
    board: Option<u16>,
}

fn dispatch(
    cwd: &Path,
    config: &StartupConfig,
    args: &[String],
    window: Option<&WindowHandle>,
) -> Result<Dispatch, Box<dyn Error>> {
    let seed = match parse_seed(args) {
        Ok(seed) => seed,
        Err(()) => {
            usage_error();
            return Ok(Dispatch::UsageError);
        }
    };
    let board = match parse_board(args) {
        Ok(board) => board,
        Err(()) => {
            usage_error();
            return Ok(Dispatch::UsageError);
        }
    };
    match parse_args(args) {
        Command::Default { configure } => {
            run_default(cwd, config, configure, seed, board, window)?;
            Ok(Dispatch::Session)
        }
        Command::Help | Command::DumpJson(_) | Command::FromJson { .. } => {
            // Handled headlessly in `main` before opening any window or TUI.
            Ok(Dispatch::NoSession)
        }
        Command::Edit(path) => {
            // Reference: a failed startup `WorldLoad` calls `WorldCreate`
            // (`SRC/GAME.PAS:1493`); `--edit` follows the same path with a blank
            // world (ADR 0065).
            let path = match resolve_explicit_world(cwd, &path) {
                Ok(path) => Some(path),
                Err(StartupError::WorldNotFound { .. }) => None,
                Err(error) => return Err(error.into()),
            };
            run_editor(path.as_deref(), board, window)?;
            Ok(Dispatch::Session)
        }
        Command::Play { path, configure } => {
            let path = match resolve_explicit_world(cwd, &path) {
                Ok(path) => Some(path),
                Err(StartupError::WorldNotFound { .. }) => None,
                Err(error) => return Err(error.into()),
            };
            let _ = run_world(
                path.as_deref(),
                LaunchOptions {
                    start_in_menu: false,
                    editor_enabled: config.editor_enabled,
                    configure_first: configure,
                    registered: config.registration.is_some(),
                    seed,
                    board,
                },
                window,
            )?;
            Ok(Dispatch::Session)
        }
        Command::Open { path, configure } => {
            let path = match resolve_explicit_world(cwd, &path) {
                Ok(path) => Some(path),
                Err(StartupError::WorldNotFound { .. }) => None,
                Err(error) => return Err(error.into()),
            };
            // `--configure` must not turn a saved game into a monitor-menu
            // launch; the configuration screen runs first and then the saved
            // game resumes directly (ADR 0030). Passing `--board <n>` also
            // jumps directly into play on that board (ADR 0070). A missing
            // world falls back to the blank `WorldCreate` monitor (ADR 0065).
            let start_in_menu = board.is_none() && path.as_deref().is_none_or(open_start_in_menu);
            let _ = run_world(
                path.as_deref(),
                LaunchOptions {
                    start_in_menu,
                    editor_enabled: config.editor_enabled,
                    configure_first: configure,
                    registered: config.registration.is_some(),
                    seed,
                    board,
                },
                window,
            )?;
            Ok(Dispatch::Session)
        }
        Command::Invalid => {
            usage_error();
            Ok(Dispatch::UsageError)
        }
    }
}

/// Resolves a world path for `--dump-json`: uses an existing file directly,
/// falling back to case-insensitive `.ZZT` resolution (ADR 0070).
fn resolve_json_source(cwd: &Path, arg: &str) -> Result<PathBuf, StartupError> {
    let direct = if Path::new(arg).is_absolute() {
        PathBuf::from(arg)
    } else {
        cwd.join(arg)
    };
    if direct.is_file() {
        return Ok(direct);
    }
    resolve_explicit_world(cwd, arg)
}

/// Dumps a `.ZZT`/`.SAV` world as pretty JSON to `out` and writes any
/// corrupt-board warnings to `err` (ADR 0070).
fn run_dump_json_to(
    cwd: &Path,
    path_arg: &str,
    out: &mut impl Write,
    err: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    let path = resolve_json_source(cwd, path_arg)?;
    let bytes = fs::read(&path)?;
    let world = parse_world(&bytes)?;
    for index in 0..world.boards.len() {
        if let Some(error) = world.board_error(index) {
            let _ = writeln!(
                err,
                "warning: board {index} failed to decode ({error}); emitted placeholder"
            );
        }
    }
    let json = world_to_json(&world)?;
    writeln!(out, "{json}")?;
    Ok(())
}

/// Dumps a `.ZZT`/`.SAV` world as pretty JSON to stdout (ADR 0070).
fn run_dump_json(cwd: &Path, path_arg: &str) -> Result<(), Box<dyn Error>> {
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    run_dump_json_to(cwd, path_arg, &mut stdout, &mut stderr)
}

/// Converts a JSON world (file path, or `-` for stdin) into a binary `.ZZT`
/// file using atomic, symlink-safe writes (ADR 0070).
fn run_from_json(cwd: &Path, input_arg: &str, output_arg: &str) -> Result<(), Box<dyn Error>> {
    let json = if input_arg == "-" {
        let mut buf = String::new();
        io::stdin().read_to_string(&mut buf)?;
        buf
    } else {
        let input_path = if Path::new(input_arg).is_absolute() {
            PathBuf::from(input_arg)
        } else {
            cwd.join(input_arg)
        };
        fs::read_to_string(&input_path)?
    };
    let world = world_from_json(&json)?;
    let bytes = serialize_world(&world)?;
    let output_path = if Path::new(output_arg).is_absolute() {
        PathBuf::from(output_arg)
    } else {
        cwd.join(output_arg)
    };
    write_world_bytes_atomic(&output_path, &bytes)?;
    Ok(())
}

const USAGE: &[&str] = &[
    "usage: zzt-rust                 (TOWN, DEMO fallback, or zzt.cfg)",
    "       zzt-rust <world.zzt>  (or <world>; .ZZT is resolved)",
    "       zzt-rust <saved-game.sav>",
    "       zzt-rust --play <world.zzt>",
    "       zzt-rust --board <n> | -b <n> [<world.zzt>] (start on board n)",
    "       zzt-rust --configure [<world.zzt>]",
    "       zzt-rust --configure <saved-game.sav>",
    "       zzt-rust --configure --play <world.zzt>",
    "       zzt-rust --edit <world.zzt> [--board <n>]",
    "       zzt-rust --dump-json <world.zzt|saved.sav>",
    "       zzt-rust --from-json <input.json|-> <output.zzt>",
    "       zzt-rust --tui [...]              (run in terminal instead of window)",
    "       zzt-rust --fullscreen | --windowed",
    "       zzt-rust --aspect <crt|native>",
    "       zzt-rust --scanlines <off|light|strong>",
    "       zzt-rust --seed <n> [<world.zzt>]  (reproducible run)",
    "       zzt-rust --help",
];

fn print_usage() {
    for line in USAGE {
        println!("{line}");
    }
}

fn usage_error() {
    for line in USAGE {
        eprintln!("{line}");
    }
}

/// Resolves the configured startup world. A missing world returns `None`, which
/// the caller turns into the blank `WorldCreate` fallback (`SRC/GAME.PAS:1493`,
/// ADR 0065); other filesystem errors still propagate.
///
/// A packaged install without `TOWN.ZZT` starts the bundled `DEMO.ZZT` instead
/// (DIV-249, ADR 0074). A custom `zzt.cfg` world that is missing still gets the
/// blank board, with a `stderr` note so a typo is not silent.
fn startup_world(cwd: &Path, config: &StartupConfig) -> Result<Option<PathBuf>, Box<dyn Error>> {
    match startup::resolve_startup_world(cwd, config) {
        Ok(StartupWorld::Found(path)) => Ok(Some(path)),
        Ok(StartupWorld::DemoFallback { path, missing }) => {
            eprintln!(
                "note: {}.ZZT not found; using {}",
                tui::render::sanitize_text(&missing),
                display_note_path(&path)
            );
            Ok(Some(path))
        }
        Ok(StartupWorld::Missing { name }) => {
            eprintln!(
                "note: {}.ZZT not found; starting a blank world",
                tui::render::sanitize_text(&name)
            );
            Ok(None)
        }
        Ok(StartupWorld::Blank) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Renders a program data path for a `stderr` note. `canonicalize()` adds a
/// Windows verbatim prefix (`\\?\` or `\\?\UNC\`); dropping it keeps the note
/// readable without changing the path used for file access.
fn display_note_path(path: &Path) -> String {
    let text = path.display().to_string();
    let text = match text.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_string(),
    };
    tui::render::sanitize_text(&text)
}

/// Starts the title menu on the configured world, defaulting to `TOWN`
/// (`SRC/ZZT.PAS:150`, `SRC/GAME.PAS:1493`). A missing startup world falls back
/// to a blank `WorldCreate` world (`1493`, ADR 0065). Passing `--board <n>`
/// starts play directly on that board (ADR 0070).
fn run_default(
    cwd: &Path,
    config: &StartupConfig,
    configure_first: bool,
    seed: Option<u32>,
    board: Option<u16>,
    window: Option<&WindowHandle>,
) -> Result<(), Box<dyn Error>> {
    let path = startup_world(cwd, config)?;
    let _ = run_world(
        path.as_deref(),
        LaunchOptions {
            start_in_menu: board.is_none(),
            editor_enabled: config.editor_enabled,
            configure_first,
            registered: config.registration.is_some(),
            seed,
            board,
        },
        window,
    )?;
    Ok(())
}

/// Loads a `.ZZT` world or resumes a `.SAV` saved game behind the reference
/// loading indicator (`SRC/GAME.PAS:697-701`).
fn load_engine_with_indicator(
    path: &Path,
    options: RenderOptions,
    window: Option<&WindowHandle>,
) -> Result<Engine, Box<dyn Error>> {
    Ok(tui::load_world_in_window(path, options, window)?)
}

fn load_engine_full_with_indicator(
    path: &Path,
    options: RenderOptions,
    board_override: Option<i16>,
    window: Option<&WindowHandle>,
) -> Result<Engine, Box<dyn Error>> {
    Ok(tui::load_world_full_on_board_in_window(
        path,
        options,
        board_override,
        window,
    )?)
}

/// Runs the frontend (graphical window by default, or terminal with `--tui`),
/// reopening across editor handoffs. `path` is `None` for the blank
/// `WorldCreate` fallback (`SRC/GAME.PAS:1493`, ADR 0065).
fn run_world(
    path: Option<&Path>,
    launch: LaunchOptions,
    window: Option<&WindowHandle>,
) -> Result<VideoMode, Box<dyn Error>> {
    let mut current_path = path.map(Path::to_path_buf);
    // `Randomize` runs once at process startup (`SRC/ZZT.PAS:146`); the
    // `--seed` override keeps a session reproducible (DIV-104). The play or
    // monitor entry then randomizes `CurrentTick` (`SRC/GAME.PAS:1515`).
    let seed = launch.seed.unwrap_or_else(|| Rng::from_clock().seed());
    // The reference keeps one foreground `TickTimeCounter` for the whole
    // process (`SRC/GAMEVARS.PAS:194`): `GamePlayLoop` uses it for the
    // play/monitor cycle and `EditorLoop` uses it for the cursor blink
    // (`SRC/GAME.PAS:1582`, `SRC/EDITOR.PAS:651`). The main loop owns it so the
    // editor handoff keeps the phase in both directions (DIV-172). The global
    // starts zero-initialized, so a fresh process starts stale.
    let mut tick_counter = TickTimeCounter::stale(Instant::now());
    let mut start_in_menu = launch.start_in_menu;
    let editor_enabled = launch.editor_enabled;
    let registered = launch.registered;
    // `GameConfigure` runs at every startup (`SRC/ZZT.PAS:154-155`); a menu
    // launch always shows the configuration screen first (DIV-065).
    let mut configure_first = launch.configure_first || start_in_menu;
    let mut video_mode = VideoMode::Color;
    // `GameTitleLoop` shows About once at process startup (`JustStarted`,
    // `SRC/GAME.PAS:1616`, `1488-1489`); returning from the editor re-enters the
    // title loop without repeating it.
    let mut startup_about = start_in_menu;

    // `JustStarted` opens About over the `VideoInstall(80, Blue)` solid-blue
    // backdrop and `WorldCreate` sidebar (before `TransitionDrawBoardChange`),
    // then loads the startup world (`SRC/ZZT.PAS:158, 164`,
    // `SRC/GAME.PAS:1485-1497`). Run the configuration/About phase on a blank
    // world first, then install the title-only startup world.
    let mut session = if start_in_menu {
        let mut blank = Engine::new(&editor::world_create())?;
        blank.seed_rng(seed);
        let mut startup_session = SessionState::new(blank);
        let outcome = tui::run_session_with_window(
            &mut startup_session,
            None,
            true,
            SessionOptions {
                editor_enabled,
                registered,
                configure_first: true,
                startup_about: true,
                startup_phase: true,
                video_mode,
            },
            &mut tick_counter,
            window,
        )?;
        match outcome {
            TuiOutcome::Quit => return Ok(video_mode),
            TuiOutcome::StartupReady { video_mode: mode } => video_mode = mode,
            TuiOutcome::Edit { .. } => {
                return Err("the editor cannot open during the startup phase".into());
            }
        }
        if let Some(startup_path) = path {
            // A failed `WorldLoad` falls back to `WorldCreate`
            // (`SRC/GAME.PAS:1493`), not only a missing file.
            let engine = match load_engine_with_indicator(
                startup_path,
                RenderOptions::detected(video_mode),
                window,
            ) {
                Ok(engine) => engine,
                Err(_) => {
                    current_path = None;
                    Engine::new(&editor::world_create())?
                }
            };
            startup_session.install_engine(engine);
        }
        configure_first = false;
        startup_about = false;
        start_in_menu = true;
        startup_session
    } else {
        let board_override = launch.board.map(|id| id as i16);
        let mut engine = match path {
            Some(path) => {
                // Direct `--play` bypasses the startup title-only load and needs
                // every board available for board changes and saves. Passing
                // `board_override` opens the requested board directly without
                // touching or consuming hints on the unvisited default board
                // (ADR 0070).
                load_engine_full_with_indicator(
                    path,
                    RenderOptions::detected(VideoMode::Color),
                    board_override,
                    window,
                )?
            }
            None => match board_override {
                Some(board_id) => Engine::new_on_board(&editor::world_create(), board_id)?,
                None => Engine::new(&editor::world_create())?,
            },
        };
        engine.seed_rng(seed);
        // The reference keeps one process-wide `World` and its globals across
        // the title/play/editor handoffs (`SRC/GAMEVARS.PAS:151`, `163-194`);
        // ADR 0064.
        SessionState::new(engine)
    };
    loop {
        if window.is_some_and(WindowHandle::is_closed) {
            return Ok(video_mode);
        }
        let options = SessionOptions {
            editor_enabled,
            registered,
            configure_first,
            startup_about,
            startup_phase: false,
            video_mode,
        };
        let outcome = tui::run_session_with_window(
            &mut session,
            current_path.as_deref(),
            start_in_menu,
            options,
            &mut tick_counter,
            window,
        )?;
        configure_first = false;
        startup_about = false;
        match outcome {
            TuiOutcome::Quit => return Ok(video_mode),
            TuiOutcome::StartupReady { .. } => {}
            TuiOutcome::Edit {
                path: world_path,
                video_mode: mode,
                ..
            } => {
                video_mode = mode;
                // A menu `W`/`R` load updates the session world path; use it so
                // the editor save prompt and the post-editor reload resolve the
                // current world, not the path from before the session.
                current_path = world_path;
                // `GameTitleLoop` runs `EditorLoop` on the live process `World`
                // (`SRC/GAME.PAS:1650-1654`), so the editor starts from the
                // in-memory world and its edits survive a quit answered "N".
                let mut editor = session.open_editor(current_path.as_deref());
                let mut audio_probe_failed = session.audio_probe_failed();
                let saved_path = editor::ui::run_with_window_and_controller(
                    &mut editor,
                    RenderOptions::detected(mode),
                    &mut tick_counter,
                    session.sound_enabled(),
                    &mut audio_probe_failed,
                    window,
                    session.controller_selection(),
                )?;
                session.set_audio_probe_failed(audio_probe_failed);
                if window.is_some_and(WindowHandle::is_closed) {
                    return Ok(video_mode);
                }
                // `EditorLoop` ends with only `InitElementsGame` (`935-937`);
                // rebuild the engine from the edited world instead of re-reading
                // the disk file, carrying the process globals.
                session.resume_from_editor(&editor)?;
                current_path = saved_path.or_else(|| editor.path.clone());
                start_in_menu = true;
            }
        }
    }
}

/// Resolves an explicit world argument like the reference `ParseArguments`:
/// a trailing three-character extension is stripped (`SRC/ZZT.PAS:47-50`) and
/// `<stem>.ZZT` is resolved case-insensitively (`SRC/GAME.PAS:711`). `.SAV`
/// arguments still resume directly as a port extension.
fn resolve_explicit_world(cwd: &Path, arg: &str) -> Result<PathBuf, StartupError> {
    let path = Path::new(arg);
    if is_saved_game(path) {
        return Ok(if path.is_absolute() {
            path.to_path_buf()
        } else {
            cwd.join(path)
        });
    }
    startup::resolve_named_world(cwd, &explicit_world_stem(arg))
}

/// Strips a trailing three-character extension, matching
/// `ParseArguments` (`SRC/ZZT.PAS:48-50`): when the name is longer than four
/// characters and the fourth-from-last byte is `.`, the last four bytes are
/// removed. Other extensions stay part of the stem, so `DEMO.V1` resolves
/// `DEMO.V1.ZZT`.
fn explicit_world_stem(arg: &str) -> String {
    let bytes = arg.as_bytes();
    if bytes.len() > 4 && bytes[bytes.len() - 4] == b'.' {
        arg[..arg.len() - 4].to_string()
    } else {
        arg.to_string()
    }
}

/// A `.SAV` path resumes directly in play; a `.ZZT` path opens the menu.
fn open_start_in_menu(path: &Path) -> bool {
    !is_saved_game(path)
}

/// Saved games use the `.SAV` extension (`GameWorldSave`, `SRC/GAME.PAS:815`).
fn is_saved_game(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("sav"))
}

/// Opens a direct `--edit` world, or a blank `WorldCreate` world when the path
/// is missing (`SRC/GAME.PAS:1493`, ADR 0065), optionally jumping to `board`
/// (`--board <n>`, ADR 0070).
fn editor_from_optional_path(
    path: Option<&Path>,
    board: Option<u16>,
) -> Result<Editor, editor::EditorError> {
    let mut editor = match path {
        Some(path) => Editor::open(path)?,
        // `EditorLoop` on the blank `WorldCreate` world appends a board
        // (`SRC/EDITOR.PAS:641-643`).
        None => Editor::from_live_world(
            editor::world_create(),
            None,
            editor::init_editor_stat_settings(),
            "TEMP".to_string(),
            false,
        ),
    };
    if let Some(board_id) = board {
        editor.select_board(usize::from(board_id))?;
    }
    Ok(editor)
}

fn run_editor(
    path: Option<&Path>,
    board: Option<u16>,
    window: Option<&WindowHandle>,
) -> Result<(), Box<dyn Error>> {
    let editor = editor_from_optional_path(path, board)?;
    // Use `RenderOptions::detected(VideoMode::Color)` so `--edit` honors
    // `ZZT_TERMINAL_BLINK` and terminal blink detection (ADR 0058).
    editor::ui::run_in_window(
        editor,
        zzt_port::tui::render::RenderOptions::detected(zzt_port::tui::render::VideoMode::Color),
        window,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        Command, DisplayCli, display_note_path, editor_from_optional_path, is_saved_game,
        open_start_in_menu, parse_args, parse_board, parse_display_cli, parse_seed,
        resolve_explicit_world, run_dump_json_to, run_from_json, startup_world,
    };
    use std::fs;
    use std::path::{Path, PathBuf};
    use zzt_port::prefs::{AspectMode, DisplayPrefs, Scanlines};
    use zzt_port::startup::StartupConfig;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zzt-port-main-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn saved_game_detection_is_case_insensitive_and_extension_based() {
        assert!(is_saved_game(Path::new("SAVED.SAV")));
        assert!(is_saved_game(Path::new("saved.sav")));
        assert!(is_saved_game(Path::new("C:/worlds/run1.Sav")));
        assert!(!is_saved_game(Path::new("DEMO.ZZT")));
        assert!(!is_saved_game(Path::new("sav")));
        assert!(!is_saved_game(Path::new("SAVED.SAV.bak")));
    }

    // ADR 0030: `--configure` opens the configuration screen before the menu,
    // alone (default world) or with an explicit world.
    // Unix absolute paths also start with `/`; they are worlds, not DOS
    // switches (`SRC/ZZT.PAS:38-45`).
    #[cfg(unix)]
    #[test]
    fn unix_absolute_world_paths_are_not_dos_switches() {
        let dir = std::env::temp_dir();
        let world = dir.join("DEMO.ZZT");
        assert_eq!(
            parse_args(&[world.display().to_string()]),
            Command::Open {
                path: world.display().to_string(),
                configure: false,
            }
        );
        assert_eq!(
            parse_args(&[dir.display().to_string()]),
            Command::Open {
                path: dir.display().to_string(),
                configure: false,
            }
        );
    }

    #[test]
    fn configure_flag_parses_alone_and_with_a_world() {
        assert_eq!(parse_args(&[]), Command::Default { configure: false });
        assert_eq!(
            parse_args(&["--configure".to_string()]),
            Command::Default { configure: true }
        );
        assert_eq!(
            parse_args(&["--configure".to_string(), "DEMO".to_string()]),
            Command::Open {
                path: "DEMO".to_string(),
                configure: true,
            }
        );
        assert_eq!(
            parse_args(&["DEMO".to_string()]),
            Command::Open {
                path: "DEMO".to_string(),
                configure: false,
            }
        );
        assert_eq!(
            parse_args(&["--configure".to_string(), "SAVED.SAV".to_string()]),
            Command::Open {
                path: "SAVED.SAV".to_string(),
                configure: true,
            }
        );
        // `--configure` also works before direct play (ADR 0030).
        assert_eq!(
            parse_args(&[
                "--configure".to_string(),
                "--play".to_string(),
                "DEMO".to_string(),
            ]),
            Command::Play {
                path: "DEMO".to_string(),
                configure: true,
            }
        );
        assert_eq!(
            parse_args(&[
                "--configure".to_string(),
                "--play".to_string(),
                "SAVED.SAV".to_string(),
            ]),
            Command::Play {
                path: "SAVED.SAV".to_string(),
                configure: true,
            }
        );
    }

    #[test]
    fn seed_flag_is_a_test_hook_and_does_not_become_a_world_path() {
        // Reference: `Randomize` seeds `RandSeed` from the DOS timer at startup
        // (`SRC/ZZT.PAS:146`); the port's `--seed` override keeps a run
        // reproducible (DIV-104, ADR 0052 amendment).
        assert_eq!(
            parse_args(&["--seed".to_string(), "12345".to_string()]),
            Command::Default { configure: false }
        );
        assert_eq!(
            parse_args(&[
                "--seed".to_string(),
                "12345".to_string(),
                "--play".to_string(),
                "DEMO".to_string(),
            ]),
            Command::Play {
                path: "DEMO".to_string(),
                configure: false,
            }
        );
        assert_eq!(parse_seed(&[]), Ok(None));
        assert_eq!(
            parse_seed(&["--seed".to_string(), "12345".to_string()]),
            Ok(Some(12345))
        );
        assert_eq!(
            parse_seed(&["--seed".to_string(), "0".to_string()]),
            Ok(Some(0))
        );
        assert_eq!(parse_seed(&["--seed".to_string()]), Err(()));
        assert_eq!(
            parse_seed(&["--seed".to_string(), "not-a-number".to_string()]),
            Err(())
        );
        assert_eq!(
            parse_seed(&["--seed".to_string(), "-1".to_string()]),
            Err(())
        );
    }

    #[test]
    fn existing_cli_forms_still_parse() {
        assert_eq!(
            parse_args(&["--play".to_string(), "DEMO".to_string()]),
            Command::Play {
                path: "DEMO".to_string(),
                configure: false,
            }
        );
        assert_eq!(
            parse_args(&["--edit".to_string(), "DEMO".to_string()]),
            Command::Edit("DEMO".to_string())
        );
        assert_eq!(parse_args(&["--help".to_string()]), Command::Help);
        assert_eq!(parse_args(&["-h".to_string()]), Command::Help);
        assert_eq!(
            parse_args(&["--configure".to_string(), "--play".to_string()]),
            Command::Invalid
        );
        assert_eq!(
            parse_args(&["--play".to_string(), "--configure".to_string()]),
            Command::Invalid
        );
        assert_eq!(
            parse_args(&["--edit".to_string(), "--configure".to_string()]),
            Command::Invalid
        );
        assert_eq!(
            parse_args(&[
                "--configure".to_string(),
                "--play".to_string(),
                "--edit".to_string(),
            ]),
            Command::Invalid
        );
        assert_eq!(
            parse_args(&[
                "--configure".to_string(),
                "--play".to_string(),
                "DEMO".to_string(),
                "extra".to_string(),
            ]),
            Command::Play {
                path: "extra".to_string(),
                configure: true,
            }
        );
        assert_eq!(
            parse_args(&[
                "--configure".to_string(),
                "DEMO".to_string(),
                "extra".to_string(),
            ]),
            Command::Open {
                path: "extra".to_string(),
                configure: true,
            }
        );
        assert_eq!(parse_args(&["--bogus".to_string()]), Command::Invalid);
        assert_eq!(
            parse_args(&["a".to_string(), "b".to_string()]),
            Command::Open {
                path: "b".to_string(),
                configure: false,
            }
        );
    }

    // Reference: `ParseArguments` uses last-positional-wins and ignores `/`
    // switches (`SRC/ZZT.PAS:31-53`); the port accepts `/T`/`/R` as no-ops.
    #[test]
    fn dos_style_arguments_are_permissive() {
        assert_eq!(
            parse_args(&["/T".to_string()]),
            Command::Default { configure: false }
        );
        assert_eq!(
            parse_args(&["/R".to_string()]),
            Command::Default { configure: false }
        );
        assert_eq!(
            parse_args(&["/BOGUS".to_string(), "DEMO".to_string()]),
            Command::Open {
                path: "DEMO".to_string(),
                configure: false,
            }
        );
        assert_eq!(
            parse_args(&["DEMO".to_string(), "/T".to_string(), "TOWN".to_string(),]),
            Command::Open {
                path: "TOWN".to_string(),
                configure: false,
            }
        );
        assert_eq!(
            parse_args(&["--play".to_string(), "DEMO".to_string(), "TOWN".to_string(),]),
            Command::Play {
                path: "TOWN".to_string(),
                configure: false,
            }
        );
        assert_eq!(parse_args(&["-x".to_string()]), Command::Invalid);
        assert_eq!(
            parse_args(&["--edit".to_string(), "DEMO".to_string(), "TOWN".to_string(),]),
            Command::Invalid
        );
    }

    // ADR 0030: `--configure` must not turn a saved game into a monitor-menu
    // launch; `.SAV` paths keep their direct-play start.
    #[test]
    fn saved_games_keep_direct_play_with_configure() {
        assert!(!open_start_in_menu(Path::new("SAVED.SAV")));
        assert!(!open_start_in_menu(Path::new("C:/worlds/run1.Sav")));
        assert!(open_start_in_menu(Path::new("DEMO.ZZT")));
    }

    // Reference: no-argument startup defaults to `TOWN`; a missing world calls
    // `WorldCreate` (`SRC/ZZT.PAS:150`, `SRC/GAME.PAS:711`, `1493`, ADR 0065).
    #[test]
    fn missing_default_world_falls_back_to_the_blank_world() {
        let dir = std::env::temp_dir().join(format!("zzt-port-main-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");

        assert_eq!(
            startup_world(&dir, &StartupConfig::default()).expect("missing world is not an error"),
            None,
            "TOWN.ZZT is absent in the temp dir"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    // The `stderr` note drops the Windows verbatim prefix that
    // `canonicalize()` adds, without changing the path used for file access.
    #[test]
    fn program_data_note_paths_drop_the_windows_verbatim_prefix() {
        assert_eq!(
            display_note_path(Path::new(r"\\?\C:\zzt\DEMO.ZZT")),
            r"C:\zzt\DEMO.ZZT"
        );
        assert_eq!(
            display_note_path(Path::new(r"\\?\UNC\server\share\DEMO.ZZT")),
            r"\\server\share\DEMO.ZZT"
        );
        assert_eq!(
            display_note_path(Path::new("/usr/share/zzt-rust/DEMO.ZZT")),
            "/usr/share/zzt-rust/DEMO.ZZT"
        );
    }

    // ADR 0065: a missing `--edit` world follows the same `WorldCreate`
    // fallback and opens a blank editor world.
    #[test]
    fn missing_edit_world_opens_a_blank_editor_world() {
        let editor = editor_from_optional_path(None, None).expect("blank editor");
        assert_eq!(editor.path, None);
        assert_eq!(
            editor.world.boards.len(),
            2,
            "EditorAppendBoard adds board 1"
        );
        assert_eq!(editor.board_index, 1);
        assert_eq!(editor.world.boards[0].name.as_bytes(), b"Title screen");
    }

    // Reference: `ParseArguments` strips a three-character extension
    // (`SRC/ZZT.PAS:47-50`) and `WorldLoad` appends `.ZZT`
    // (`SRC/GAME.PAS:711`). `.SAV` paths stay direct port resumes.
    #[test]
    fn explicit_world_names_resolve_like_parse_arguments() {
        let dir = std::env::temp_dir().join(format!("zzt-port-main-args-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        std::fs::write(dir.join("DEMO.ZZT"), b"").expect("write DEMO.ZZT");
        std::fs::write(dir.join("DEMO.V1.ZZT"), b"").expect("write DEMO.V1.ZZT");
        std::fs::write(dir.join("DEMO.ZZT.ZZT"), b"").expect("write DEMO.ZZT.ZZT");
        std::fs::write(dir.join("A.ZZT"), b"").expect("write A.ZZT");
        std::fs::create_dir_all(dir.join("WORLDS")).expect("create WORLDS");
        std::fs::write(dir.join("WORLDS/TOWN.ZZT"), b"").expect("write WORLDS/TOWN.ZZT");

        assert_eq!(
            resolve_explicit_world(&dir, "DEMO").unwrap(),
            dir.join("DEMO.ZZT")
        );
        assert_eq!(
            resolve_explicit_world(&dir, "demo.zzt").unwrap(),
            dir.join("DEMO.ZZT")
        );
        assert_eq!(
            resolve_explicit_world(&dir, "demo.abc").unwrap(),
            dir.join("DEMO.ZZT")
        );
        assert_eq!(
            resolve_explicit_world(&dir, "DEMO.V1").unwrap(),
            dir.join("DEMO.V1.ZZT")
        );
        // `ParseArguments` strips exactly one three-character extension; the
        // remaining `.ZZT` is part of the stem, so the reference looks for
        // `DEMO.ZZT.ZZT`.
        assert_eq!(
            resolve_explicit_world(&dir, "DEMO.ZZT.ZZT").unwrap(),
            dir.join("DEMO.ZZT.ZZT")
        );
        assert_eq!(
            resolve_explicit_world(&dir, "DEMO.ZZT.ABC").unwrap(),
            dir.join("DEMO.ZZT.ZZT")
        );
        // The reference checks the fourth-from-last byte, not a parsed
        // extension (`SRC/ZZT.PAS:48-50`).
        assert_eq!(
            resolve_explicit_world(&dir, "A..ZZ").unwrap(),
            dir.join("A.ZZT")
        );
        assert_eq!(
            resolve_explicit_world(&dir, "A.ZZ.").unwrap(),
            dir.join("A.ZZT")
        );
        assert_eq!(
            resolve_explicit_world(&dir, "WORLDS/TOWN").unwrap(),
            dir.join("WORLDS/TOWN.ZZT")
        );
        assert_eq!(
            resolve_explicit_world(&dir, "WORLDS/TOWN.ZZT").unwrap(),
            dir.join("WORLDS/TOWN.ZZT")
        );
        assert_eq!(
            resolve_explicit_world(&dir, dir.join("DEMO.ZZT").to_string_lossy().as_ref()).unwrap(),
            dir.join("DEMO.ZZT")
        );
        assert_eq!(
            resolve_explicit_world(&dir, "SAVED.SAV").unwrap(),
            dir.join("SAVED.SAV")
        );
        assert!(resolve_explicit_world(&dir, "MISSING").is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    // ADR 0069: display CLI flags (--tui, --fullscreen, --windowed, --aspect,
    // --scanlines) parse cleanly alongside world/play/edit arguments and
    // override saved prefs.
    #[test]
    fn display_cli_flags_parse_and_override_preferences() {
        let args = [
            "--fullscreen".to_string(),
            "--aspect".to_string(),
            "native".to_string(),
            "--scanlines".to_string(),
            "strong".to_string(),
            "DEMO".to_string(),
        ];
        assert_eq!(
            parse_args(&args),
            Command::Open {
                path: "DEMO".to_string(),
                configure: false,
            }
        );
        let cli = parse_display_cli(&args).expect("valid display flags");
        assert_eq!(
            cli,
            DisplayCli {
                tui: false,
                fullscreen: Some(true),
                scanlines: Some(Scanlines::Strong),
                aspect: Some(AspectMode::Native),
            }
        );
        assert_eq!(
            cli.apply_to(DisplayPrefs::default()),
            DisplayPrefs {
                fullscreen: true,
                scanlines: Scanlines::Strong,
                aspect: AspectMode::Native,
            }
        );

        let tui_args = ["--tui".to_string(), "--windowed".to_string()];
        assert_eq!(parse_args(&tui_args), Command::Default { configure: false });
        assert_eq!(
            parse_display_cli(&tui_args),
            Ok(DisplayCli {
                tui: true,
                fullscreen: Some(false),
                scanlines: None,
                aspect: None,
            })
        );

        assert_eq!(parse_display_cli(&["--scanlines".to_string()]), Err(()));
        assert_eq!(
            parse_display_cli(&["--scanlines".to_string(), "invalid".to_string()]),
            Err(())
        );
        assert_eq!(parse_display_cli(&["--aspect".to_string()]), Err(()));
        assert_eq!(
            parse_display_cli(&["--aspect".to_string(), "invalid".to_string()]),
            Err(())
        );
    }

    // ADR 0070: `--board <n>` / `-b <n>` parses non-negative board indices
    // alongside world, `--play`, and `--edit` launches, and rejects invalid or
    // negative indices.
    #[test]
    fn board_flag_parses_with_play_open_and_edit() {
        let play_args = [
            "--play".to_string(),
            "DEMO".to_string(),
            "--board".to_string(),
            "3".to_string(),
        ];
        assert_eq!(
            parse_args(&play_args),
            Command::Play {
                path: "DEMO".to_string(),
                configure: false,
            }
        );
        assert_eq!(parse_board(&play_args), Ok(Some(3)));

        let short_args = ["-b".to_string(), "0".to_string(), "DEMO".to_string()];
        assert_eq!(
            parse_args(&short_args),
            Command::Open {
                path: "DEMO".to_string(),
                configure: false,
            }
        );
        assert_eq!(parse_board(&short_args), Ok(Some(0)));

        let edit_args = [
            "--edit".to_string(),
            "DEMO".to_string(),
            "-b".to_string(),
            "2".to_string(),
        ];
        assert_eq!(parse_args(&edit_args), Command::Edit("DEMO".to_string()));
        assert_eq!(parse_board(&edit_args), Ok(Some(2)));

        assert_eq!(parse_board(&[]), Ok(None));
        assert_eq!(parse_board(&["--board".to_string()]), Err(()));
        assert_eq!(
            parse_board(&["--board".to_string(), "-1".to_string()]),
            Err(())
        );
        assert_eq!(
            parse_board(&["--board".to_string(), "32768".to_string()]),
            Err(())
        );
        assert_eq!(parse_board(&["-b".to_string(), "abc".to_string()]), Err(()));
    }

    // ADR 0070: `--edit <world> --board <n>` opens the editor directly on
    // board `n` and surfaces an error if `n` is out of range.
    #[test]
    fn editor_honors_board_override_and_rejects_out_of_range() {
        let demo = Path::new("reference/reconstruction-of-zzt/RES/DEMO.ZZT");
        let editor = editor_from_optional_path(Some(demo), Some(1)).expect("open DEMO board 1");
        assert_eq!(editor.board_index, 1);

        let err =
            editor_from_optional_path(Some(demo), Some(99)).expect_err("board 99 is out of range");
        assert!(err.to_string().contains("99"), "unexpected error: {err}");
    }

    // ADR 0070: `--dump-json` and `--from-json` parse cleanly, reject
    // conflicting flags, emit corrupt-board warnings, refuse symlink writes,
    // and convert DEMO.ZZT <-> JSON <-> .ZZT losslessly.
    #[test]
    fn json_cli_flags_parse_and_round_trip_files() {
        assert_eq!(
            parse_args(&["--dump-json".to_string(), "DEMO.ZZT".to_string()]),
            Command::DumpJson("DEMO.ZZT".to_string())
        );
        assert_eq!(
            parse_args(&[
                "--from-json".to_string(),
                "world.json".to_string(),
                "out.zzt".to_string(),
            ]),
            Command::FromJson {
                input: "world.json".to_string(),
                output: "out.zzt".to_string(),
            }
        );
        assert_eq!(
            parse_args(&[
                "--from-json".to_string(),
                "-".to_string(),
                "out.zzt".to_string(),
            ]),
            Command::FromJson {
                input: "-".to_string(),
                output: "out.zzt".to_string(),
            }
        );
        assert_eq!(parse_args(&["--dump-json".to_string()]), Command::Invalid);
        assert_eq!(
            parse_args(&["--from-json".to_string(), "only-one.json".to_string()]),
            Command::Invalid
        );
        assert_eq!(
            parse_args(&["--from-json".to_string(), "-".to_string(), "-".to_string(),]),
            Command::Invalid
        );
        assert_eq!(
            parse_args(&[
                "--dump-json".to_string(),
                "DEMO.ZZT".to_string(),
                "--board".to_string(),
                "1".to_string(),
            ]),
            Command::Invalid
        );
        assert_eq!(
            parse_args(&[
                "--dump-json".to_string(),
                "DEMO.ZZT".to_string(),
                "--from-json".to_string(),
                "in.json".to_string(),
                "out.zzt".to_string(),
            ]),
            Command::Invalid
        );
        assert_eq!(
            parse_args(&[
                "--from-json".to_string(),
                "in.json".to_string(),
                "out.zzt".to_string(),
                "--edit".to_string(),
                "DEMO.ZZT".to_string(),
            ]),
            Command::Invalid
        );
        assert_eq!(
            parse_args(&[
                "--from-json".to_string(),
                "in.json".to_string(),
                "out.zzt".to_string(),
                "--board".to_string(),
                "1".to_string(),
            ]),
            Command::Invalid
        );

        let dir = temp_dir("json-cli");
        let demo = Path::new("reference/reconstruction-of-zzt/RES/DEMO.ZZT");
        let demo_bytes = fs::read(demo).expect("read DEMO.ZZT");
        fs::write(dir.join("DEMO.ZZT"), &demo_bytes).expect("copy DEMO.ZZT");

        // `run_dump_json_to` resolves case-insensitive stems and emits valid JSON.
        let mut out_buf = Vec::new();
        let mut err_buf = Vec::new();
        run_dump_json_to(&dir, "demo", &mut out_buf, &mut err_buf).expect("dump DEMO");
        assert!(err_buf.is_empty(), "valid DEMO emits no warnings");
        let json_path = dir.join("demo.json");
        fs::write(&json_path, &out_buf).expect("write demo.json");

        // Corrupt board emits a warning on stderr instead of failing silently.
        let mut corrupt = demo_bytes.clone();
        let header = zzt_port::world::WORLD_HEADER_SIZE;
        corrupt[header] = 2;
        corrupt[header + 1] = 0;
        corrupt[2] = 0;
        corrupt[3] = 0;
        corrupt.truncate(header + 2 + 2);
        fs::write(dir.join("CORRUPT.ZZT"), &corrupt).expect("write CORRUPT.ZZT");
        let mut corrupt_out = Vec::new();
        let mut corrupt_err = Vec::new();
        run_dump_json_to(&dir, "CORRUPT.ZZT", &mut corrupt_out, &mut corrupt_err)
            .expect("dump corrupt board with placeholder");
        let err_text = String::from_utf8(corrupt_err).expect("utf8 warning");
        assert!(
            err_text.contains("warning: board 0 failed to decode"),
            "expected corrupt-board warning, got: {err_text}"
        );

        // `run_from_json` converts JSON back to a valid binary `.ZZT` file.
        let world = zzt_port::world::parse_world(&demo_bytes).expect("parse DEMO.ZZT");
        run_from_json(&dir, "demo.json", "rebuilt.zzt").expect("convert JSON to .ZZT");
        let out_zzt = dir.join("rebuilt.zzt");
        let reparsed = zzt_port::world::parse_world(&fs::read(&out_zzt).expect("read rebuilt.zzt"))
            .expect("parse rebuilt.zzt");
        assert_eq!(reparsed.boards.len(), world.boards.len());
        assert_eq!(reparsed.info.current_board, world.info.current_board);

        // Malformed JSON returns an error without creating the target file.
        fs::write(dir.join("bad.json"), "{not json").expect("write bad.json");
        assert!(run_from_json(&dir, "bad.json", "never.zzt").is_err());
        assert!(!dir.join("never.zzt").exists());

        // Atomic writer refuses symlinks (matching DIV-051 safety policy).
        #[cfg(unix)]
        {
            let target = dir.join("target.zzt");
            fs::write(&target, b"untouched").expect("write target");
            let link = dir.join("link.zzt");
            std::os::unix::fs::symlink(&target, &link).expect("create symlink");
            assert!(run_from_json(&dir, "demo.json", "link.zzt").is_err());
            assert_eq!(fs::read(&target).expect("read target"), b"untouched");
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
