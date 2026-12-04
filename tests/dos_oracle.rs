//! Local-only DOS ZZT oracle comparison (VG-001 Phase 2).
//!
//! Reads the untracked 80x25 text-buffer captures produced by
//! `extras/differential/dos_oracle.py` and compares the static cells with the
//! port's title and first play screens. The test skips cleanly when the DOS
//! captures or worlds are absent. Run it with:
//!
//! `cargo test --test dos_oracle -- --ignored --nocapture`
//!
//! See `docs/adr/0048-dos-oracle-automation.md` and ADR 0048.

mod harness;

use std::fs;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use harness::dos::{
    RegionComparison, compare_static, load_capture, normalize_capture, normalize_message_row,
    sidebar_status_skip,
};
use harness::json::Json;
use harness::snapshot::{
    BOARD_WIDTH, Region, SCREEN_HEIGHT, SCREEN_WIDTH, Screen, snapshot_menu, snapshot_play,
};
use zzt_port::cp437::cp437_char;
use zzt_port::editor::Editor;
use zzt_port::editor::ui::HeadlessEditor;
use zzt_port::engine::Engine;
use zzt_port::tui::apply_play_key;
use zzt_port::tui::game_flow::{GameFlow, Mode};
use zzt_port::tui::menu::{MenuMode, TitleMenu};
use zzt_port::tui::render::RenderOptions;
use zzt_port::world::{World, parse_world};

/// Documented DOS/port divergences that are allowed at the region level.
/// Keep this list narrow: an entry names a world (`*` for a world-independent
/// checkpoint), checkpoint, region, and the `DIV-*` row that records the
/// difference. DIV-156 (the About layout) is fixed, so this list is empty.
const KNOWN_DIVERGENCES: &[(&str, &str, &str, &str)] = &[];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn dump_root() -> PathBuf {
    repo_root().join("extras/differential/dumps/dos")
}

fn worlds_dir() -> PathBuf {
    repo_root().join("test-worlds")
}

fn world_name(engine: &Engine) -> String {
    engine
        .info()
        .name
        .as_bytes()
        .iter()
        .map(|&byte| cp437_char(byte))
        .collect()
}

/// Pins the port's replay state after a `GamePlayLoop` entry. The reference
/// randomizes `CurrentTick` and `RandSeed` (`SRC/GAME.PAS:1515`,
/// `SRC/ZZT.PAS:146`, DIV-104), but the DOS captures are compared as static
/// cells at the port's deterministic tick-0 replay, so the harness forces the
/// seed and resets the phase after `begin_play`/`enter_monitor`.
fn pin_tick(engine: &mut Engine) {
    engine.seed_rng(12345);
    engine.state_mut().tick = 0;
}

fn render_title(world: &World, world_path: &Path) -> Screen {
    let mut engine = Engine::new(world).expect("Engine::new for title");
    engine.enter_monitor();
    pin_tick(&mut engine);
    let name = world_name(&engine);
    let menu = TitleMenu::new(Some(world_path), name, engine.info().current_board);
    snapshot_menu(&engine, &menu, RenderOptions::default(), true)
}

/// A path whose parent contains the DOS `ZZT.DAT`. `TitleMenu` and `GameFlow`
/// resolve `ABOUT.HLP`/`GAME.HLP` through the DAT first
/// (`TXTWIND.PAS:518-598`), so the port's windows must read the same container
/// as DOS.
fn dos_resource_path() -> Option<PathBuf> {
    let directory = std::env::var("ZZT_DOS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| repo_root().join("test-worlds/dos/zzt32"));
    if directory.join("ZZT.DAT").is_file() {
        Some(directory.join("ZZT.EXE"))
    } else {
        None
    }
}

fn render_title_about(world: &World, resource_path: &Path) -> Screen {
    let mut engine = Engine::new(world).expect("Engine::new for title About");
    engine.enter_monitor();
    pin_tick(&mut engine);
    let name = world_name(&engine);
    let mut menu = TitleMenu::new(Some(resource_path), name, engine.info().current_board);
    // The DOS title loop opens About automatically on `JustStarted`
    // (`SRC/GAME.PAS:1488-1489`); `A` opens the same window from the menu.
    menu.handle_key(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::NONE));
    snapshot_menu(&engine, &menu, RenderOptions::default(), true)
}

/// Renders one title modal (`W` world picker, `R` saved-game picker, or `H`
/// high scores) from a controlled run directory.
///
/// The reference lists `*.ZZT`/`*.SAV` in the current directory
/// (`GameWorldLoad`, `SRC/GAME.PAS:829-871`, `1629-1634`, `1659-1665`) and loads
/// `<World.Info.Name>.HI` for the high-score window
/// (`SRC/EDITOR.PAS:938-943`). The port resolves the pickers beside the loaded
/// world and the `.HI` file beside it, so `run_world_path` must point into the
/// driver's run directory.
fn render_menu(world: &World, run_world_path: &Path, key: KeyCode) -> Option<Screen> {
    let mut engine = Engine::new(world).expect("Engine::new for menu");
    engine.enter_monitor();
    pin_tick(&mut engine);
    let name = world_name(&engine);
    let mut menu = TitleMenu::new(Some(run_world_path), name, engine.info().current_board);
    menu.handle_key(KeyEvent::new(key, KeyModifiers::NONE));
    if menu.mode() == MenuMode::Monitor {
        return None;
    }
    let mut screen = snapshot_menu(&engine, &menu, RenderOptions::default(), true);
    // `GamePlayLoop` exits before `GameTitleLoop` handles the modal key and
    // records `SidebarClearLine(5)` (`SRC/GAME.PAS:1600-1601`). The production
    // TUI applies that recorded write and does not rebuild the monitor sidebar
    // while the modal is open (DIV-158); this test-only snapshot harness models
    // the same row-5 clear.
    for column in 0..harness::snapshot::SIDEBAR_WIDTH {
        let character = if column == 0 { 179 } else { b' ' };
        screen.set_raw(harness::snapshot::BOARD_WIDTH + column, 5, character, 0x11);
    }
    Some(screen)
}

/// Loads an optional `name-a`/`name-b` DOS capture pair and normalizes it.
fn load_pair(dump_dir: &Path, name: &str) -> Result<Option<(Screen, Screen)>, String> {
    let first_path = dump_dir.join(format!("{name}-a.bin"));
    if !first_path.is_file() {
        return Ok(None);
    }
    let mut first = load_capture(&first_path)?;
    let mut second = load_capture(&dump_dir.join(format!("{name}-b.bin")))?;
    normalize_capture(&mut first);
    normalize_capture(&mut second);
    Ok(Some((first, second)))
}

/// The driver's `run_dir` from `meta.json`, with the default run-root fallback.
fn run_dir_for(stem: &str, meta: &str) -> PathBuf {
    let fallback = repo_root()
        .join("extras/differential/build/dos-run")
        .join(stem);
    match harness::json::parse(meta) {
        Ok(json) => json
            .get("run_dir")
            .and_then(Json::as_str)
            .map(PathBuf::from)
            .unwrap_or(fallback),
        Err(_) => fallback,
    }
}

/// Skips the title board outside the text window. The reference ticks board 0
/// in monitor mode; the harness renders the modal immediately after
/// `enter_monitor` without replaying the DOS monitor tick cadence (ADR 0052), so
/// only the blocking modal and the deterministic monitor sidebar are compared.
/// `TextWindowDrawClose` restores only columns 5-54 (`SRC/TXTWIND.PAS:129-145`),
/// so columns 55-58 are the residue cells for long `TextWindowDrawLine` output
/// (`:160`, `185-187`); skip them too.
fn menu_board_skip() -> Vec<(usize, usize)> {
    let (top, bottom, left, right) = Region::TextWindow.bounds();
    let restored_right = left + zzt_port::tui::text_window::WIDTH as usize - 1;
    let mut skip = Vec::new();
    for y in 0..SCREEN_HEIGHT {
        for x in 0..BOARD_WIDTH {
            if !(top <= y && y <= bottom && left <= x && x <= right)
                || (top <= y && y <= bottom && x > restored_right)
            {
                skip.push((x, y));
            }
        }
    }
    skip
}

/// The About file viewer's frame is 49 columns
/// (`TextWindowInit(5, 3, 50, 18)`, `SRC/ZZT.PAS:160`,
/// `SRC/TXTWIND.PAS:648-651`). `TextWindowDrawClose` restores only columns 5-54
/// (`:129-145`), so columns 55-58 can hold line residue after a close
/// (`:160`, `185-187`); the harness captures open frames and does not replay
/// monitor ticks, so skip those residue columns (ADR 0052, ADR 0062).
fn about_overflow_skip() -> Vec<(usize, usize)> {
    let (top, bottom, left, right) = Region::TextWindow.bounds();
    let restored_right = left + zzt_port::tui::text_window::WIDTH as usize - 1;
    let mut skip = Vec::new();
    for y in top..=bottom {
        for x in (restored_right + 1)..=right {
            skip.push((x, y));
        }
    }
    skip
}

fn render_board(world: &World, world_path: &Path) -> Screen {
    // The reference title loop starts play at `ReturnBoardId`, which
    // `WorldLoad` sets from `World.Info.CurrentBoard` (`SRC/GAME.PAS:1495`,
    // `1629-1631`); the play screen is therefore the world's current board,
    // not necessarily board 0.
    let mut engine = Engine::new(world).expect("Engine::new for play");
    engine.begin_play();
    pin_tick(&mut engine);
    // The DOS default `TickSpeed` is 4 (`TickTimeDuration := TickSpeed * 2`).
    engine.set_tick_speed(4);
    let name = world_name(&engine);
    let flow = GameFlow::new(Some(world_path), name, engine.info().score);
    snapshot_play(&engine, &flow, RenderOptions::default(), true)
}

fn render_message(world: &World, world_path: &Path, keys: &[KeyEvent]) -> Screen {
    let mut engine = Engine::new(world).expect("Engine::new for message");
    engine.begin_play();
    pin_tick(&mut engine);
    engine.set_tick_speed(4);
    let name = world_name(&engine);
    let mut flow = GameFlow::new(Some(world_path), name, engine.info().score);
    flow.begin_paused();
    let mut last_direction = None;
    // The driver records the key sequence that reaches the message tile; the
    // first key is also the board-b unpause key.
    for key in keys {
        let _ = apply_play_key(&mut engine, &mut flow, &mut last_direction, *key);
        engine.tick().expect("message tick");
    }
    snapshot_play(&engine, &flow, RenderOptions::default(), true)
}

/// Parses a driver key-sequence string (for example `Right Left Up`) from
/// `meta.json` for `field`.
fn meta_keys(meta: &str, field: &str) -> Option<Vec<KeyEvent>> {
    let needle = format!("\"{field}\"");
    let line = meta.lines().find(|line| line.contains(&needle))?;
    let value = line.split('"').nth(3)?;
    let mut keys = Vec::new();
    for name in value.split_whitespace() {
        keys.push(harness::trace::parse_key(name)?);
    }
    Some(keys)
}

/// Parses the driver's `message_trigger` string from `meta.json`.
fn message_trigger_keys(meta: &str) -> Option<Vec<KeyEvent>> {
    meta_keys(meta, "message_trigger")
}

/// Parses a whitespace-separated driver string (for example the editor group
/// list) from `meta.json`.
fn meta_words(meta: &str, field: &str) -> Option<Vec<String>> {
    let needle = format!("\"{field}\"");
    let line = meta.lines().find(|line| line.contains(&needle))?;
    let value = line.split('"').nth(3)?;
    Some(value.split_whitespace().map(str::to_string).collect())
}

/// Renders the port's scroll/OOP text window after replaying the driver's
/// trigger sequence from the paused start.
///
/// Scrolls open their window inside `ElementScrollTouch`
/// (`SRC/ELEMENTS.PAS:1022-1040`), so the window is already open after the
/// touch. Objects queue `TOUCH` (`ElementObjectTouch`) and run the label on
/// their next tick, so the replay ticks a few extra times until the window
/// opens. The reference blocks inside the window, so no tick runs while it is
/// open (`SRC/ELEMENTS.PAS:1481` runs from `ElementPlayerTick`).
fn render_oop(world: &World, world_path: &Path, keys: &[KeyEvent]) -> Option<Screen> {
    let mut engine = Engine::new(world).expect("Engine::new for oop");
    engine.begin_play();
    pin_tick(&mut engine);
    engine.set_tick_speed(4);
    let name = world_name(&engine);
    let mut flow = GameFlow::new(Some(world_path), name, engine.info().score);
    flow.begin_paused();
    let mut last_direction = None;
    for key in keys {
        let _ = apply_play_key(&mut engine, &mut flow, &mut last_direction, *key);
        if engine.text_window().is_none() {
            engine.tick().expect("oop tick");
        }
    }
    // An object's TOUCH label runs on its own cycle; wait a bounded number of
    // ticks for it to open the window.
    for _ in 0..12 {
        if engine.text_window().is_some() {
            break;
        }
        engine.tick().expect("oop wait tick");
    }
    engine.text_window()?;
    Some(snapshot_play(
        &engine,
        &flow,
        RenderOptions::default(),
        true,
    ))
}

/// Renders the port's play screen after replaying the driver's full movement
/// sequence from the paused start and the reference `GameDebugPrompt` commands
/// (`SRC/GAME.PAS:1354-1409`). The sequence includes the message/oop/help keys
/// that moved the player before the dark checkpoint. When `light_torch` is set,
/// presses `T` to light a torch (`SRC/ELEMENTS.PAS:1407-1430`). Returns the
/// screen and the player's 0-based cell so the caller can apply the DIV-117
/// normalization.
fn render_debug_play(
    world: &World,
    world_path: &Path,
    keys: &[KeyEvent],
    has_oop_trigger: bool,
    commands: &[&str],
    light_torch: bool,
) -> Option<(Screen, Option<(usize, usize)>)> {
    let mut engine = Engine::new(world).expect("Engine::new for dark");
    engine.begin_play();
    pin_tick(&mut engine);
    engine.set_tick_speed(4);
    let name = world_name(&engine);
    let mut flow = GameFlow::new(Some(world_path), name, engine.info().score);
    flow.begin_paused();
    let mut last_direction = None;
    for key in keys {
        let _ = apply_play_key(&mut engine, &mut flow, &mut last_direction, *key);
        // The driver closes the oop text window before the next group; a
        // scroll opens it inside the touch, so close it before applying the
        // next key (`SRC/TXTWIND.PAS:273`).
        if engine.text_window().is_some() {
            engine.close_text_window();
        }
        // The reference's paused branch handles the blink and the movement
        // input only; it does not tick stats (`SRC/GAME.PAS:1519-1568`). A key
        // that cannot unpause therefore must not advance the stat loop.
        if flow.mode() == Mode::Playing {
            engine.tick().expect("dark unpause tick");
        }
    }
    if flow.mode() != Mode::Playing {
        return None;
    }
    let player_before_settle = engine.player_position();
    // An oop trigger can open a text window (a scroll opens it inside the
    // touch; an object runs its `TOUCH` label on its next cycle). The driver
    // closes it before the dark commands, so close it here too
    // (`SRC/TXTWIND.PAS:273`). Only worlds with an oop trigger need this wait;
    // extra ticks would expire a message timer that the DOS help window kept
    // alive while it blocked the gameplay loop.
    if has_oop_trigger {
        for _ in 0..12 {
            if engine.text_window().is_some() {
                break;
            }
            engine.tick().expect("dark oop wait tick");
        }
        if engine.text_window().is_some() {
            engine.close_text_window();
        }
    }
    // The DOS game keeps ticking while the driver waits for the debug prompt
    // and the captures. Let small-cycle objects run before the debug commands;
    // a cycle-3 `#put` object such as SIDS's `thing` otherwise never fires in
    // this replay (`SRC/ELEMENTS.PAS:932-947`).
    for _ in 0..12 {
        engine.tick().expect("dark settle tick");
    }
    // A pusher/conveyor/OOP object can move the player while the DOS game
    // ticks during the driver's waits. The torch ellipse is centered on the
    // player, so the light cells cannot be aligned; report the checkpoint as
    // P3 instead of comparing a shifted ellipse.
    if engine.player_position() != player_before_settle {
        return None;
    }
    for command in commands {
        let _ = apply_play_key(
            &mut engine,
            &mut flow,
            &mut last_direction,
            KeyEvent::new(KeyCode::Char('?'), KeyModifiers::NONE),
        );
        for character in command.chars() {
            let _ = apply_play_key(
                &mut engine,
                &mut flow,
                &mut last_direction,
                KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE),
            );
        }
        let _ = apply_play_key(
            &mut engine,
            &mut flow,
            &mut last_direction,
            KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE),
        );
    }
    if light_torch {
        let _ = apply_play_key(
            &mut engine,
            &mut flow,
            &mut last_direction,
            KeyEvent::new(KeyCode::Char('T'), KeyModifiers::NONE),
        );
    }
    let (x, y) = engine.player_position();
    let player = if (1..=60).contains(&x) && (1..=25).contains(&y) {
        Some((usize::try_from(x - 1).ok()?, usize::try_from(y - 1).ok()?))
    } else {
        None
    };
    Some((
        snapshot_play(&engine, &flow, RenderOptions::default(), true),
        player,
    ))
}

/// Renders the port's in-game `GAME.HLP` viewer and the play screen after it
/// closes. `unpause_keys` is the driver's recorded key sequence from the paused
/// start; the help window itself is a blocking modal
/// (`SRC/ELEMENTS.PAS:1447-1452`, `SRC/TXTWIND.PAS:619-632`).
fn render_help(
    world: &World,
    resource_path: &Path,
    unpause_keys: &[KeyEvent],
) -> Option<(Screen, Screen)> {
    let mut engine = Engine::new(world).expect("Engine::new for help");
    engine.begin_play();
    pin_tick(&mut engine);
    engine.set_tick_speed(4);
    let name = world_name(&engine);
    let mut flow = GameFlow::new(Some(resource_path), name, engine.info().score);
    flow.begin_paused();
    let mut last_direction = None;
    for key in unpause_keys {
        let _ = apply_play_key(&mut engine, &mut flow, &mut last_direction, *key);
        // The reference's paused branch does not tick stats
        // (`SRC/GAME.PAS:1519-1568`).
        if flow.mode() == Mode::Playing {
            engine.tick().expect("help unpause tick");
        }
        // A tick can run an object/scroll touch that opens a text window. The
        // driver's oop window is closed before `H`; close it here too so the
        // help window is the one rendered (`SRC/TXTWIND.PAS:273`).
        if engine.text_window().is_some() {
            engine.close_text_window();
        }
    }
    let _ = flow.handle_key(
        KeyEvent::new(KeyCode::Char('H'), KeyModifiers::NONE),
        last_direction,
    );
    if flow.mode() != Mode::HelpWindow {
        return None;
    }
    let help = snapshot_play(&engine, &flow, RenderOptions::default(), true);
    let _ = flow.handle_key(
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
        last_direction,
    );
    let closed = snapshot_play(&engine, &flow, RenderOptions::default(), true);
    Some((help, closed))
}

/// Renders the paused play screen captured by the driver before board-b.
///
/// The reference starts play paused (`SRC/GAME.PAS:1679-1680`) and writes
/// `Pausing...` on sidebar row 5 (`SRC/GAME.PAS:1533`).
fn render_pause(world: &World, world_path: &Path) -> Screen {
    let mut engine = Engine::new(world).expect("Engine::new for pause");
    engine.begin_play();
    pin_tick(&mut engine);
    engine.set_tick_speed(4);
    let name = world_name(&engine);
    let mut flow = GameFlow::new(Some(world_path), name, engine.info().score);
    flow.begin_paused();
    snapshot_play(&engine, &flow, RenderOptions::default(), true)
}

/// Replays the driver's game-over route from the paused start and returns the
/// game-over screen plus the name-entry screen after Esc.
///
/// `#endgame` sets health to zero (`SRC/OOP.PAS:695-697`); the game-over
/// message appears on the player's next tick (`SRC/ELEMENTS.PAS:1340-1347`).
/// Esc runs `GamePromptEndPlay`, which calls `BoardDrawBorder`
/// (`SRC/ELEMENTS.PAS:1302-1306`) and then `HighScoresAdd`
/// (`SRC/EDITOR.PAS:1039-1067`). The recorded sequence includes `Enter` for
/// the score object's `!a;A` link (`SRC/OOP.PAS:843-849`).
fn replay_gameover(
    world: &World,
    world_path: &Path,
    keys: &[KeyEvent],
) -> Option<(Screen, Option<Screen>)> {
    let mut engine = Engine::new(world).expect("Engine::new for gameover");
    engine.begin_play();
    pin_tick(&mut engine);
    engine.set_tick_speed(4);
    let name = world_name(&engine);
    let mut flow = GameFlow::new(Some(world_path), name, engine.info().score);
    flow.begin_paused();
    let mut last_direction = None;
    for key in keys {
        if engine.text_window().is_some() && key.code == KeyCode::Enter {
            // `TextWindowSelect` activates the selected hyperlink and sends
            // its label to the object (`SRC/OOP.PAS:843-849`).
            match engine.text_window().and_then(|window| window.link()) {
                Some(zzt_port::engine::TextWindowLink::Send(label)) => {
                    engine.send_text_window_link(&label);
                }
                Some(zzt_port::engine::TextWindowLink::File { name, allow_dat }) => {
                    match flow.load_linked_file(&name, allow_dat) {
                        Some((lines, filename)) => engine.text_window_set_file(lines, filename),
                        None => engine.close_text_window(),
                    }
                }
                None => engine.close_text_window(),
            }
            continue;
        }
        let _ = apply_play_key(&mut engine, &mut flow, &mut last_direction, *key);
        if engine.text_window().is_none() {
            engine.tick().expect("gameover tick");
        }
        if engine.is_game_over() {
            flow.note_game_over(engine.info().score);
        }
    }
    // `ElementObjectTouch` queues a `TOUCH` label for the object's next cycle
    // (`SRC/ELEMENTS.PAS:1043-1047`), so wait a bounded number of ticks for the
    // `#endgame` object to run.
    for _ in 0..12 {
        if engine.is_game_over() {
            break;
        }
        engine.tick().expect("gameover wait tick");
    }
    if engine.is_game_over() {
        flow.note_game_over(engine.info().score);
    }
    if !engine.is_game_over() {
        return None;
    }
    // `ElementPlayerTick` only writes the game-over message when no message
    // timer exists (`SRC/ELEMENTS.PAS:1345-1346`). The object's single-line
    // `Wrong code!` text is a 200-tick `DisplayMessage` (`SRC/OOP.PAS:850-852`),
    // so tick until that timer expires and the game-over line appears.
    for _ in 0..40 {
        if engine
            .message_state()
            .is_some_and(|(message, _)| message.contains("Game over"))
        {
            break;
        }
        engine.tick().expect("gameover message tick");
    }
    let gameover = snapshot_play(&engine, &flow, RenderOptions::default(), true);
    let _ = apply_play_key(
        &mut engine,
        &mut flow,
        &mut last_direction,
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
    );
    let nameentry = if flow.mode() == Mode::NameEntry {
        Some(snapshot_play(
            &engine,
            &flow,
            RenderOptions::default(),
            true,
        ))
    } else {
        None
    };
    Some((gameover, nameentry))
}

// Reference: an object's `:touch` label can add a positive score with
// `#GIVE SCORE` and end the game with `#ENDGAME` (`SRC/OOP.PAS:655-689`,
// `695-697`). The game-over line appears on the player's next tick
// (`SRC/ELEMENTS.PAS:1340-1347`); Esc exits the zero-health play loop through
// `GamePromptEndPlay` (`SRC/ELEMENTS.PAS:1302-1306`), and `HighScoresAdd`
// opens the name-entry preview and `PopupPromptString` only for a positive
// score (`SRC/EDITOR.PAS:1039-1067`).
#[test]
fn entry_fixture_reaches_the_positive_score_name_entry_prompt() {
    let path = repo_root().join("tests/fixtures/ENTRY.ZZT");
    let bytes = fs::read(&path).expect("committed ENTRY.ZZT fixture");
    let world = parse_world(&bytes).expect("ENTRY.ZZT parses");
    let mut engine = Engine::new(&world).expect("Engine::new for ENTRY");
    engine.begin_play();
    pin_tick(&mut engine);
    engine.set_tick_speed(4);
    let name = world_name(&engine);
    let mut flow = GameFlow::new(Some(&path), name, engine.info().score);
    flow.begin_paused();
    let mut last_direction = None;
    for key in [
        KeyEvent::new(KeyCode::Right, KeyModifiers::NONE),
        KeyEvent::new(KeyCode::Left, KeyModifiers::NONE),
        KeyEvent::new(KeyCode::Up, KeyModifiers::NONE),
    ] {
        let _ = apply_play_key(&mut engine, &mut flow, &mut last_direction, key);
        engine.tick().expect("ENTRY route tick");
    }
    // `ElementObjectTouch` queues the `TOUCH` label for the object's next
    // cycle (`SRC/ELEMENTS.PAS:960`), so wait a bounded number of ticks.
    for _ in 0..12 {
        if engine.is_game_over() {
            break;
        }
        engine.tick().expect("ENTRY object wait tick");
    }
    assert!(engine.is_game_over(), "the ENTRY route runs #endgame");
    assert_eq!(engine.info().score, 500, "#give score 500");
    flow.note_game_over(engine.info().score);
    for _ in 0..12 {
        if engine
            .message_state()
            .is_some_and(|(message, _)| message.contains("Game over"))
        {
            break;
        }
        engine.tick().expect("ENTRY message tick");
    }
    let _ = apply_play_key(
        &mut engine,
        &mut flow,
        &mut last_direction,
        KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE),
    );
    assert_eq!(flow.mode(), Mode::NameEntry);
    assert_eq!(flow.name(), "");
    let preview = flow.preview_lines();
    assert!(
        preview.iter().any(|line| line.contains("-- You! --")),
        "the pending entry is shown under the reference placeholder: {preview:?}"
    );
    // `HighScoresAdd` sets `textWindow.LinePos := listPos` (`listPos = 1` for
    // the 500-point score), so the selected 0-based line is the header, as in
    // the DOS `nameentry` capture (`SRC/EDITOR.PAS:1045-1055`).
    assert_eq!(flow.preview_selected(), Some(0));
}

/// The DOS player glyph cells (`E_PLAYER`, `#2`, `$1F`) in a capture. A moving
/// player (conveyor/pusher/OOP) shifts the torch ellipse, so the light cells
/// cannot be aligned between the port replay and the DOS frames.
fn dos_player_cells(screen: &Screen) -> Vec<(usize, usize)> {
    let mut cells = Vec::new();
    for (y, row) in screen.rows.iter().enumerate() {
        for (x, &cell) in row[..BOARD_WIDTH].iter().enumerate() {
            if cell.character == 2 && (cell.attribute & 0x7F) == 0x1F {
                cells.push((x, y));
            }
        }
    }
    cells
}

fn dos_player_moved(dos_a: &Screen, dos_b: &Screen) -> bool {
    dos_player_cells(dos_a) != dos_player_cells(dos_b)
}

/// Moving stat and conveyor glyphs. The DOS timer seed is not forced
/// (VG-001 Phase 2), so a stat/conveyor can sit at the same phase in both DOS
/// captures and still differ from the port's tick-0 replay. Skip conveyor tiles
/// and a one-cell radius around every moving stat; the surrounding terrain is
/// still compared.
fn dynamic_board_skip(world: &World) -> Vec<(usize, usize)> {
    let board_index = usize::try_from(world.info.current_board).ok();
    let Some(board) = board_index.and_then(|index| world.boards.get(index)) else {
        return Vec::new();
    };
    let mut skip = Vec::new();
    for (y, row) in board.tiles.iter().enumerate() {
        for (x, tile) in row.iter().enumerate() {
            // `E_CONVEYOR_CW`/`E_CONVEYOR_CCW` animate their glyph
            // (`SRC/ELEMENTS.PAS:16-17`, draw procs).
            if tile.element == 16 || tile.element == 17 {
                skip.push((x, y));
            }
        }
    }
    for stat in board.stats.iter().skip(1) {
        if stat.cycle == 0 {
            continue;
        }
        let sx = isize::from(stat.x);
        let sy = isize::from(stat.y);
        for dy in -1..=1 {
            for dx in -1..=1 {
                let x = sx + dx;
                let y = sy + dy;
                if (1..=60).contains(&x) && (1..=25).contains(&y) {
                    skip.push(((x - 1) as usize, (y - 1) as usize));
                }
            }
        }
    }
    skip.sort_unstable();
    skip.dedup();
    skip
}

/// The board's bottom row (row 24) carries the message line. The DOS timer seed
/// is not forced (VG-001 Phase 2), so a message can be present in one frame and
/// absent in the other even when the underlying board matches. The dark/torch
/// board comparison skips it as P3; the message/pause/game-over checkpoints
/// compare `Region::Message` directly.
fn board_message_row_skip() -> Vec<(usize, usize)> {
    (0..BOARD_WIDTH).map(|x| (x, SCREEN_HEIGHT - 1)).collect()
}

/// The sidebar time row (row 6) is skipped for a time-limited board. The port
/// models board time from its own ticks (DIV-092); the DOS capture advances
/// from wall-clock time, so the remaining-seconds value cannot be aligned.
fn sidebar_time_skip(world: &World) -> Vec<(usize, usize)> {
    let board_index = usize::try_from(world.info.current_board).ok();
    let has_time_limit = board_index
        .and_then(|index| world.boards.get(index))
        .is_some_and(|board| board.info.time_limit_sec > 0);
    if has_time_limit {
        (BOARD_WIDTH..SCREEN_WIDTH).map(|x| (x, 6)).collect()
    } else {
        Vec::new()
    }
}

/// The CP437 text of one comparison region, used to confirm a modal window is
/// gone without re-comparing the moving board behind it.
fn region_text(screen: &Screen, region: Region) -> String {
    let (top, bottom, left, right) = region.bounds();
    let mut text = String::new();
    for row in &screen.rows[top..=bottom] {
        for &cell in &row[left..=right] {
            text.push(cp437_char(cell.character));
        }
        text.push('\n');
    }
    text
}

fn selected(world_path: &Path) -> bool {
    let Ok(value) = std::env::var("ZZT_DOS_WORLDS") else {
        return true;
    };
    let stem = world_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    value
        .split(',')
        .map(|item| item.trim())
        .filter(|item| !item.is_empty())
        .any(|item| item.eq_ignore_ascii_case(stem))
}

fn known_divergence(world: &str, checkpoint: &str, region: &str) -> Option<&'static str> {
    KNOWN_DIVERGENCES
        .iter()
        .find(|(entry_world, entry_checkpoint, entry_region, _)| {
            (*entry_world == "*" || entry_world.eq_ignore_ascii_case(world))
                && *entry_checkpoint == checkpoint
                && *entry_region == region
        })
        .map(|(_, _, _, div)| *div)
}

fn print_comparison(
    world: &str,
    checkpoint: &str,
    region: Region,
    comparison: &harness::dos::RegionComparison,
    world_name: &str,
    checkpoint_name: &str,
) -> (usize, usize) {
    let label = region.name();
    let mut unexplained = 0;
    let mut explained = 0;
    if comparison.has_mismatch() {
        if let Some(div) = known_divergence(world_name, checkpoint_name, label) {
            explained = comparison.mismatches.len();
            println!(
                "  {checkpoint} {label}: {} mismatch(es) allowed by {div}",
                comparison.mismatches.len()
            );
        } else {
            unexplained = comparison.mismatches.len();
            println!(
                "  {checkpoint} {label}: P2 {} static mismatch(es)",
                comparison.mismatches.len()
            );
            for difference in comparison.mismatches.iter().take(10) {
                println!("    {}", difference.describe());
            }
            if comparison.mismatches.len() > 10 {
                println!("    ... ({} more)", comparison.mismatches.len() - 10);
            }
        }
    } else {
        println!(
            "  {checkpoint} {label}: static {}/{} dynamic {} skipped {}",
            comparison.static_cells,
            comparison.total_cells - comparison.skipped_cells,
            comparison.dynamic_cells,
            comparison.skipped_cells
        );
    }
    let _ = checkpoint;
    let _ = world;
    (unexplained, explained)
}

fn player_cell(world: &World) -> Option<(usize, usize)> {
    let board_index = usize::try_from(world.info.current_board).ok()?;
    let board = world.boards.get(board_index)?;
    let player = board.stats.first()?;
    let x = usize::from(player.x);
    let y = usize::from(player.y);
    if (1..=60).contains(&x) && (1..=25).contains(&y) {
        Some((x - 1, y - 1))
    } else {
        None
    }
}

fn title_board_is_dynamic(world: &World) -> bool {
    // The reference title loop ticks board 0 (`GamePlayLoop(boardChanged)` in
    // monitor mode). The port now ticks it too (ADR 0052), but this harness
    // renders the title immediately after `enter_monitor` without replaying the
    // DOS tick cadence, so the board is only comparable when board 0 has no
    // moving stats.
    world
        .boards
        .first()
        .is_some_and(|board| board.stats.iter().skip(1).any(|stat| stat.cycle != 0))
}

/// Editor checkpoint groups and the regions each one compares.
const EDITOR_GROUPS: &[(&str, &[Region])] = &[
    ("main", &[Region::Board, Region::Sidebar]),
    ("strips", &[Region::Sidebar]),
    ("elements", &[Region::Sidebar]),
    ("board-list", &[Region::TextWindow]),
    ("board-info", &[Region::TextWindow]),
    ("stat", &[Region::TextWindow, Region::Sidebar]),
    ("text", &[Region::Board, Region::Sidebar]),
    ("help", &[Region::TextWindow]),
    ("prompt-clear", &[Region::Sidebar]),
    ("prompt-new", &[Region::Sidebar]),
    ("prompt-save", &[Region::Sidebar]),
    ("prompt-quit", &[Region::Sidebar]),
    ("transfer", &[Region::Sidebar]),
    ("debug", &[Region::Sidebar]),
    ("edge", &[Region::Board]),
];

/// Builds the port-side editor screen for each captured editor group and
/// compares the requested regions.
fn editor_region_comparisons(
    stem: &str,
    world_path: &Path,
    dump_dir: &Path,
    meta: &str,
) -> (usize, Vec<(String, Region, RegionComparison)>) {
    // Editor captures are compared only when the driver recorded the expected
    // group list. Older Phase 2/3 dumps do not carry it.
    let Some(expected) = meta_words(meta, "editor_expected_groups") else {
        return (0, Vec::new());
    };
    let mut missing = 0;
    let mut comparisons = Vec::new();
    for name in expected {
        let Some((_, regions)) = EDITOR_GROUPS
            .iter()
            .find(|(group, _)| *group == name.as_str())
        else {
            println!("{stem}: P2 editor group {name} is not in the Rust matrix");
            missing += 1;
            continue;
        };
        let a_path = dump_dir.join(format!("editor-{name}-a.bin"));
        let b_path = dump_dir.join(format!("editor-{name}-b.bin"));
        if !a_path.is_file() || !b_path.is_file() {
            println!("{stem}: P2 editor group {name} has no capture");
            missing += 1;
            continue;
        }
        let (mut dos_a, mut dos_b) = match (load_capture(&a_path), load_capture(&b_path)) {
            (Ok(first), Ok(second)) => (first, second),
            (Err(error), _) | (_, Err(error)) => {
                println!("{stem}: P3 {error}");
                missing += 1;
                continue;
            }
        };
        normalize_capture(&mut dos_a);
        normalize_capture(&mut dos_b);

        let Some(keys) = meta_keys(meta, &format!("editor_{name}_route")) else {
            println!("{stem}: P2 editor group {name} has no route");
            missing += 1;
            continue;
        };
        let mut editor = match Editor::open(world_path) {
            Ok(editor) => editor,
            Err(error) => {
                println!("{stem}: P3 editor open failed: {error}");
                missing += 1;
                continue;
            }
        };
        if let Some(notice) = editor.notice.as_deref() {
            println!("{stem}: P3 editor refused the world: {notice}");
            missing += 1;
            continue;
        }
        editor.board_index = 0;
        let mut headless = HeadlessEditor::new(editor);
        for key in keys {
            headless.handle_key(key);
        }
        let cursor = (headless.editor().cursor_x, headless.editor().cursor_y);
        let port = harness::snapshot::snapshot_editor(&mut headless, RenderOptions::default(), 1);

        for region in *regions {
            let mut skip = Vec::new();
            if *region == Region::Board {
                skip.push((
                    usize::try_from(cursor.0 - 1).unwrap_or(0),
                    usize::try_from(cursor.1 - 1).unwrap_or(0),
                ));
            }
            if *region == Region::Sidebar
                && !matches!(
                    name.as_str(),
                    "main" | "strips" | "elements" | "board-list" | "board-info"
                )
            {
                // The stat-editor route leaves the reference copied-tile slot
                // at `(67, 22)` in a timing-dependent state; the earlier groups
                // compare the slot itself.
                skip.push((67, 22));
            }
            comparisons.push((
                format!("editor-{name}"),
                *region,
                compare_static(&port, &dos_a, &dos_b, *region, &skip),
            ));
        }
    }
    (missing, comparisons)
}

fn compare_world(world_path: &Path, dump_dir: &Path) -> (usize, usize, usize, usize) {
    let stem = world_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("unknown")
        .to_ascii_uppercase();
    let meta_path = dump_dir.join("meta.json");
    let meta = match fs::read_to_string(&meta_path) {
        Ok(text) => text,
        Err(error) => {
            println!("{stem}: P3 missing meta.json ({error})");
            return (0, 0, 1, 0);
        }
    };
    if !meta.contains("\"status\": \"ok\"") {
        println!("{stem}: P3 DOS capture did not complete");
        return (0, 0, 1, 0);
    }

    let mut title_a = match load_capture(&dump_dir.join("title-a.bin")) {
        Ok(screen) => screen,
        Err(error) => {
            println!("{stem}: P3 {error}");
            return (0, 0, 1, 0);
        }
    };
    let mut title_b = match load_capture(&dump_dir.join("title-b.bin")) {
        Ok(screen) => screen,
        Err(error) => {
            println!("{stem}: P3 {error}");
            return (0, 0, 1, 0);
        }
    };
    // The editor-only checkpoint run skips the play capture, so the board
    // captures are optional. A normal `title-board` run still has both.
    let board_captures =
        if dump_dir.join("board-a.bin").is_file() && dump_dir.join("board-b.bin").is_file() {
            match (
                load_capture(&dump_dir.join("board-a.bin")),
                load_capture(&dump_dir.join("board-b.bin")),
            ) {
                (Ok(mut first), Ok(mut second)) => {
                    normalize_capture(&mut first);
                    normalize_capture(&mut second);
                    Some((first, second))
                }
                (Err(error), _) | (_, Err(error)) => {
                    println!("{stem}: P3 {error}");
                    return (0, 0, 1, 0);
                }
            }
        } else {
            None
        };
    normalize_capture(&mut title_a);
    normalize_capture(&mut title_b);

    // The pause group captures the paused play screen before the board-b
    // unpause (`SRC/GAME.PAS:1679-1680`, `1533`). Its message row may be
    // timer-colored, so normalize it like the message checkpoint.
    let pause_captures = match load_pair(dump_dir, "pause") {
        Ok(captures) => captures.map(|(mut first, mut second)| {
            normalize_message_row(&mut first);
            normalize_message_row(&mut second);
            (first, second)
        }),
        Err(error) => {
            println!("{stem}: P3 {error}");
            return (0, 0, 1, 0);
        }
    };

    // The game-over and name-entry groups are captured by the `gameover`
    // checkpoint after `#endgame` and Esc (`SRC/OOP.PAS:695-697`,
    // `SRC/ELEMENTS.PAS:1302-1313`, `SRC/EDITOR.PAS:1039-1067`).
    let gameover_captures = match load_pair(dump_dir, "gameover") {
        Ok(captures) => captures.map(|(mut first, mut second)| {
            normalize_message_row(&mut first);
            normalize_message_row(&mut second);
            (first, second)
        }),
        Err(error) => {
            println!("{stem}: P3 {error}");
            return (0, 0, 1, 0);
        }
    };
    let nameentry_captures = match load_pair(dump_dir, "nameentry") {
        Ok(captures) => captures.map(|(mut first, mut second)| {
            normalize_message_row(&mut first);
            normalize_message_row(&mut second);
            (first, second)
        }),
        Err(error) => {
            println!("{stem}: P3 {error}");
            return (0, 0, 1, 0);
        }
    };

    // The About window group is optional: Phase 2 dumps do not have it, and
    // the driver only captures it with `--checkpoints about`.
    let about_captures = if dump_dir.join("about-a.bin").is_file() {
        let mut about_a = match load_capture(&dump_dir.join("about-a.bin")) {
            Ok(screen) => screen,
            Err(error) => {
                println!("{stem}: P3 {error}");
                return (0, 0, 1, 0);
            }
        };
        let mut about_b = match load_capture(&dump_dir.join("about-b.bin")) {
            Ok(screen) => screen,
            Err(error) => {
                println!("{stem}: P3 {error}");
                return (0, 0, 1, 0);
            }
        };
        normalize_capture(&mut about_a);
        normalize_capture(&mut about_b);
        Some((about_a, about_b))
    } else {
        None
    };

    // The message group is optional; the driver only captures it with
    // `--checkpoints message` for worlds with a mapped trigger.
    let message_captures = if dump_dir.join("message-a.bin").is_file() {
        let mut message_a = match load_capture(&dump_dir.join("message-a.bin")) {
            Ok(screen) => screen,
            Err(error) => {
                println!("{stem}: P3 {error}");
                return (0, 0, 1, 0);
            }
        };
        let mut message_b = match load_capture(&dump_dir.join("message-b.bin")) {
            Ok(screen) => screen,
            Err(error) => {
                println!("{stem}: P3 {error}");
                return (0, 0, 1, 0);
            }
        };
        normalize_capture(&mut message_a);
        normalize_capture(&mut message_b);
        normalize_message_row(&mut message_a);
        normalize_message_row(&mut message_b);
        Some((message_a, message_b))
    } else {
        None
    };

    // The help group is optional; the driver only captures it with
    // `--checkpoints help` after it can unpause the play screen.
    let help_captures = if dump_dir.join("help-a.bin").is_file() {
        let mut help_a = match load_capture(&dump_dir.join("help-a.bin")) {
            Ok(screen) => screen,
            Err(error) => {
                println!("{stem}: P3 {error}");
                return (0, 0, 1, 0);
            }
        };
        let mut help_b = match load_capture(&dump_dir.join("help-b.bin")) {
            Ok(screen) => screen,
            Err(error) => {
                println!("{stem}: P3 {error}");
                return (0, 0, 1, 0);
            }
        };
        normalize_capture(&mut help_a);
        normalize_capture(&mut help_b);
        Some((help_a, help_b))
    } else {
        None
    };

    let help_closed_captures = if dump_dir.join("help-closed-a.bin").is_file() {
        let mut closed_a = match load_capture(&dump_dir.join("help-closed-a.bin")) {
            Ok(screen) => screen,
            Err(error) => {
                println!("{stem}: P3 {error}");
                return (0, 0, 1, 0);
            }
        };
        let mut closed_b = match load_capture(&dump_dir.join("help-closed-b.bin")) {
            Ok(screen) => screen,
            Err(error) => {
                println!("{stem}: P3 {error}");
                return (0, 0, 1, 0);
            }
        };
        normalize_capture(&mut closed_a);
        normalize_capture(&mut closed_b);
        Some((closed_a, closed_b))
    } else {
        None
    };

    // The oop group is optional; the driver only captures it with
    // `--checkpoints oop` for worlds with a mapped scroll/object trigger.
    let oop_captures = if dump_dir.join("oop-a.bin").is_file() {
        let mut oop_a = match load_capture(&dump_dir.join("oop-a.bin")) {
            Ok(screen) => screen,
            Err(error) => {
                println!("{stem}: P3 {error}");
                return (0, 0, 1, 0);
            }
        };
        let mut oop_b = match load_capture(&dump_dir.join("oop-b.bin")) {
            Ok(screen) => screen,
            Err(error) => {
                println!("{stem}: P3 {error}");
                return (0, 0, 1, 0);
            }
        };
        normalize_capture(&mut oop_a);
        normalize_capture(&mut oop_b);
        Some((oop_a, oop_b))
    } else {
        None
    };

    // The dark group is optional; the driver captures it with
    // `--checkpoints dark` after toggling darkness through the reference debug
    // prompt and lighting a torch.
    let dark_captures = if dump_dir.join("dark-a.bin").is_file() {
        let mut dark_a = match load_capture(&dump_dir.join("dark-a.bin")) {
            Ok(screen) => screen,
            Err(error) => {
                println!("{stem}: P3 {error}");
                return (0, 0, 1, 0);
            }
        };
        let mut dark_b = match load_capture(&dump_dir.join("dark-b.bin")) {
            Ok(screen) => screen,
            Err(error) => {
                println!("{stem}: P3 {error}");
                return (0, 0, 1, 0);
            }
        };
        normalize_capture(&mut dark_a);
        normalize_capture(&mut dark_b);
        // A dark/torch capture can still show a message on the bottom board
        // row; `ElementMessageTimerTick` colors it with `9 + (P2 mod 7)`
        // (`SRC/ELEMENTS.PAS:67`), so normalize the printable cells.
        normalize_message_row(&mut dark_a);
        normalize_message_row(&mut dark_b);
        Some((dark_a, dark_b))
    } else {
        None
    };

    let torch_captures = if dump_dir.join("torch-a.bin").is_file() {
        let mut torch_a = match load_capture(&dump_dir.join("torch-a.bin")) {
            Ok(screen) => screen,
            Err(error) => {
                println!("{stem}: P3 {error}");
                return (0, 0, 1, 0);
            }
        };
        let mut torch_b = match load_capture(&dump_dir.join("torch-b.bin")) {
            Ok(screen) => screen,
            Err(error) => {
                println!("{stem}: P3 {error}");
                return (0, 0, 1, 0);
            }
        };
        normalize_capture(&mut torch_a);
        normalize_capture(&mut torch_b);
        // See the dark capture: the message timer colors the bottom board row
        // (`SRC/ELEMENTS.PAS:67`).
        normalize_message_row(&mut torch_a);
        normalize_message_row(&mut torch_b);
        Some((torch_a, torch_b))
    } else {
        None
    };

    // The title picker and high-score groups are optional; the driver captures
    // them with `--checkpoints pickers` from a controlled run directory.
    let world_picker_captures = match load_pair(dump_dir, "world-picker") {
        Ok(captures) => captures,
        Err(error) => {
            println!("{stem}: P3 {error}");
            return (0, 0, 1, 0);
        }
    };
    let saved_picker_captures = match load_pair(dump_dir, "saved-picker") {
        Ok(captures) => captures,
        Err(error) => {
            println!("{stem}: P3 {error}");
            return (0, 0, 1, 0);
        }
    };
    let highscores_captures = match load_pair(dump_dir, "highscores") {
        Ok(captures) => captures,
        Err(error) => {
            println!("{stem}: P3 {error}");
            return (0, 0, 1, 0);
        }
    };

    let bytes = match fs::read(world_path) {
        Ok(bytes) => bytes,
        Err(error) => {
            println!("{stem}: P1 cannot read world: {error}");
            return (1, 0, 0, 0);
        }
    };
    let world = match parse_world(&bytes) {
        Ok(world) => world,
        Err(error) => {
            println!("{stem}: P1 parse failed: {error}");
            return (1, 0, 0, 0);
        }
    };

    let mut title_port = match catch_unwind(AssertUnwindSafe(|| render_title(&world, world_path))) {
        Ok(screen) => screen,
        Err(_) => {
            println!("{stem}: P1 panic while rendering the title screen");
            return (1, 0, 0, 0);
        }
    };
    let mut board_port = match catch_unwind(AssertUnwindSafe(|| render_board(&world, world_path))) {
        Ok(screen) => screen,
        Err(_) => {
            println!("{stem}: P1 panic while rendering the board screen");
            return (1, 0, 0, 0);
        }
    };
    normalize_capture(&mut title_port);
    normalize_capture(&mut board_port);

    let pause_port = if pause_captures.is_some() {
        match catch_unwind(AssertUnwindSafe(|| render_pause(&world, world_path))) {
            Ok(mut screen) => {
                normalize_capture(&mut screen);
                normalize_message_row(&mut screen);
                Some(screen)
            }
            Err(_) => {
                println!("{stem}: P1 panic while rendering the paused screen");
                return (1, 0, 0, 0);
            }
        }
    } else {
        None
    };

    let gameover_screens = if gameover_captures.is_some() {
        match meta_keys(&meta, "gameover_trigger") {
            Some(keys) if !keys.is_empty() => {
                match catch_unwind(AssertUnwindSafe(|| {
                    replay_gameover(&world, world_path, &keys)
                })) {
                    Ok(Some((mut gameover, nameentry))) => {
                        normalize_capture(&mut gameover);
                        normalize_message_row(&mut gameover);
                        let nameentry = nameentry.map(|mut screen| {
                            normalize_capture(&mut screen);
                            normalize_message_row(&mut screen);
                            screen
                        });
                        Some((gameover, nameentry))
                    }
                    Ok(None) => {
                        println!("  gameover message: skipped (the route did not reach #endgame)");
                        None
                    }
                    Err(_) => {
                        println!("{stem}: P1 panic while replaying the game-over route");
                        return (1, 0, 0, 0);
                    }
                }
            }
            _ => {
                println!("  gameover message: skipped (no gameover_trigger key sequence)");
                None
            }
        }
    } else {
        None
    };

    let run_dir = run_dir_for(&stem, &meta);
    let run_world_path = run_dir.join(format!("{stem}.ZZT"));
    let high_score_name: String = world
        .info
        .name
        .as_bytes()
        .iter()
        .map(|&byte| cp437_char(byte))
        .collect();
    let high_score_file = run_dir.join(format!("{high_score_name}.HI"));

    let world_picker_port = if world_picker_captures.is_some() {
        if !run_dir.is_dir() {
            println!("  world-picker menu: skipped (run directory is absent)");
            None
        } else {
            match catch_unwind(AssertUnwindSafe(|| {
                render_menu(&world, &run_world_path, KeyCode::Char('W'))
            })) {
                Ok(Some(mut screen)) => {
                    normalize_capture(&mut screen);
                    Some(screen)
                }
                Ok(None) => {
                    println!("  world-picker menu: skipped (the picker did not open)");
                    None
                }
                Err(_) => {
                    println!("{stem}: P1 panic while rendering the world picker");
                    return (1, 0, 0, 0);
                }
            }
        }
    } else {
        None
    };

    let saved_picker_port = if saved_picker_captures.is_some() {
        if !run_dir.is_dir() {
            println!("  saved-picker menu: skipped (run directory is absent)");
            None
        } else {
            match catch_unwind(AssertUnwindSafe(|| {
                render_menu(&world, &run_world_path, KeyCode::Char('R'))
            })) {
                Ok(Some(mut screen)) => {
                    normalize_capture(&mut screen);
                    Some(screen)
                }
                Ok(None) => {
                    println!("  saved-picker menu: skipped (the picker did not open)");
                    None
                }
                Err(_) => {
                    println!("{stem}: P1 panic while rendering the saved-game picker");
                    return (1, 0, 0, 0);
                }
            }
        }
    } else {
        None
    };

    let highscores_port = if highscores_captures.is_some() {
        if !high_score_file.is_file() {
            println!("  highscores menu: skipped (the .HI file is absent)");
            None
        } else {
            match catch_unwind(AssertUnwindSafe(|| {
                render_menu(&world, &run_world_path, KeyCode::Char('H'))
            })) {
                Ok(Some(mut screen)) => {
                    normalize_capture(&mut screen);
                    Some(screen)
                }
                Ok(None) => {
                    println!("  highscores menu: skipped (the .HI table has no entries)");
                    None
                }
                Err(_) => {
                    println!("{stem}: P1 panic while rendering the high-score window");
                    return (1, 0, 0, 0);
                }
            }
        }
    } else {
        None
    };

    let about_port = if about_captures.is_some() {
        match dos_resource_path() {
            Some(resource) => {
                match catch_unwind(AssertUnwindSafe(|| render_title_about(&world, &resource))) {
                    Ok(mut screen) => {
                        normalize_capture(&mut screen);
                        Some(screen)
                    }
                    Err(_) => {
                        println!("{stem}: P1 panic while rendering the About window");
                        return (1, 0, 0, 0);
                    }
                }
            }
            None => {
                println!("  about text_window: skipped (ZZT.DAT is absent)");
                None
            }
        }
    } else {
        None
    };

    let message_port = if message_captures.is_some() {
        let keys = message_trigger_keys(&meta)
            .unwrap_or_else(|| vec![KeyEvent::new(KeyCode::Right, KeyModifiers::NONE)]);
        match catch_unwind(AssertUnwindSafe(|| {
            render_message(&world, world_path, &keys)
        })) {
            Ok(mut screen) => {
                normalize_capture(&mut screen);
                normalize_message_row(&mut screen);
                Some(screen)
            }
            Err(_) => {
                println!("{stem}: P1 panic while rendering the message screen");
                return (1, 0, 0, 0);
            }
        }
    } else {
        None
    };

    let help_screens = if help_captures.is_some() {
        match dos_resource_path() {
            Some(resource) => match meta_keys(&meta, "help_unpause") {
                Some(keys) if !keys.is_empty() => {
                    match catch_unwind(AssertUnwindSafe(|| render_help(&world, &resource, &keys))) {
                        Ok(Some((mut help, mut closed))) => {
                            normalize_capture(&mut help);
                            normalize_capture(&mut closed);
                            Some((help, closed))
                        }
                        Ok(None) => {
                            println!("  help text_window: skipped (GAME.HLP is absent)");
                            None
                        }
                        Err(_) => {
                            println!("{stem}: P1 panic while rendering the help window");
                            return (1, 0, 0, 0);
                        }
                    }
                }
                _ => {
                    println!("  help text_window: skipped (no help_unpause key sequence)");
                    None
                }
            },
            None => {
                println!("  help text_window: skipped (ZZT.DAT is absent)");
                None
            }
        }
    } else {
        None
    };

    let oop_port = if oop_captures.is_some() {
        match meta_keys(&meta, "oop_trigger") {
            Some(keys) if !keys.is_empty() => {
                match catch_unwind(AssertUnwindSafe(|| render_oop(&world, world_path, &keys))) {
                    Ok(Some(mut screen)) => {
                        normalize_capture(&mut screen);
                        Some(screen)
                    }
                    Ok(None) => {
                        println!("  oop text_window: skipped (the window did not open)");
                        None
                    }
                    Err(_) => {
                        println!("{stem}: P1 panic while rendering the oop text window");
                        return (1, 0, 0, 0);
                    }
                }
            }
            _ => {
                println!("  oop text_window: skipped (no oop_trigger key sequence)");
                None
            }
        }
    } else {
        None
    };

    // The driver records the full movement sequence from the paused start
    // (`dark_keys`) because the message/oop/help groups can move the player
    // before the dark checkpoint. Older dumps only have `dark_unpause`.
    let dark_keys = meta_keys(&meta, "dark_keys").or_else(|| meta_keys(&meta, "dark_unpause"));
    let has_oop_trigger = meta_keys(&meta, "oop_trigger").is_some();
    let dark_port = if dark_captures.is_some() {
        match dark_keys.as_deref() {
            Some(keys) if !keys.is_empty() => match catch_unwind(AssertUnwindSafe(|| {
                render_debug_play(&world, world_path, keys, has_oop_trigger, &["DARK"], false)
            })) {
                Ok(Some((mut screen, player))) => {
                    normalize_capture(&mut screen);
                    normalize_message_row(&mut screen);
                    Some((screen, player))
                }
                Ok(None) => {
                    println!(
                        "  dark board: skipped (the replay did not settle or the player moved)"
                    );
                    None
                }
                Err(_) => {
                    println!("{stem}: P1 panic while rendering the dark board");
                    return (1, 0, 0, 0);
                }
            },
            _ => {
                println!("  dark board: skipped (no dark_keys/dark_unpause key sequence)");
                None
            }
        }
    } else {
        None
    };

    let torch_port = if torch_captures.is_some() {
        match dark_keys.as_deref() {
            Some(keys) if !keys.is_empty() => match catch_unwind(AssertUnwindSafe(|| {
                render_debug_play(
                    &world,
                    world_path,
                    keys,
                    has_oop_trigger,
                    &["DARK", "TORCHES"],
                    true,
                )
            })) {
                Ok(Some((mut screen, player))) => {
                    normalize_capture(&mut screen);
                    normalize_message_row(&mut screen);
                    Some((screen, player))
                }
                Ok(None) => {
                    println!(
                        "  torch board: skipped (the replay did not settle or the player moved)"
                    );
                    None
                }
                Err(_) => {
                    println!("{stem}: P1 panic while rendering the torch board");
                    return (1, 0, 0, 0);
                }
            },
            _ => {
                println!("  torch board: skipped (no dark_keys/dark_unpause key sequence)");
                None
            }
        }
    } else {
        None
    };

    println!("{stem}:");
    // DIV-117: the paused DOS screen blinks the player glyph; the port's
    // tick-0 snapshot is a static player. Normalize only the player cell.
    let mut board_board_skip = Vec::new();
    if let Some(cell) = player_cell(&world) {
        board_board_skip.push(cell);
    }
    board_board_skip.extend(dynamic_board_skip(&world));

    let title_board_dynamic = title_board_is_dynamic(&world);
    let title_board = if title_board_dynamic {
        println!(
            "  title board: skipped (board 0 has moving stats; the harness does not replay monitor ticks)"
        );
        None
    } else {
        // DIV-154/DIV-155 are fixed, so every static title-board cell is
        // compared, including edge `E_LINE` glyphs.
        Some(compare_static(
            &title_port,
            &title_a,
            &title_b,
            Region::Board,
            &[],
        ))
    };
    // The monitor game-speed slider now draws the reference `F`/`S` labels
    // (ADR 0049), so the title sidebar is compared without DIV-154 skips.
    let title_sidebar = compare_static(&title_port, &title_a, &title_b, Region::Sidebar, &[]);
    let (board_board, board_sidebar) = match &board_captures {
        Some((board_a, board_b)) => {
            let board_board = compare_static(
                &board_port,
                board_a,
                board_b,
                Region::Board,
                &board_board_skip,
            );
            let board_sidebar = compare_static(
                &board_port,
                board_a,
                board_b,
                Region::Sidebar,
                &sidebar_status_skip(),
            );
            if !board_board_skip.is_empty() {
                println!("  board board: player cell normalized by DIV-117");
            }
            println!("  board sidebar: Pausing... row normalized (20 cells)");
            (Some(board_board), Some(board_sidebar))
        }
        None => {
            println!("  board: skipped (no play capture in this run)");
            (None, None)
        }
    };

    // The About window overlays the ticking title board; compare only the
    // reference text-window frame (`SRC/TXTWIND.PAS:108-210`) and skip the
    // overflow columns, which hold the title board behind the modal (the harness
    // does not replay monitor ticks; ADR 0052).
    let about_skip = about_overflow_skip();
    let about_comparison = match (&about_port, &about_captures) {
        (Some(port), Some((dos_a, dos_b))) => Some(compare_static(
            port,
            dos_a,
            dos_b,
            Region::TextWindow,
            &about_skip,
        )),
        _ => None,
    };

    // The message row is timer-colored; `normalize_message_row` fixes the
    // ASCII text attributes so the text and position compare strictly.
    let message_comparison = match (&message_port, &message_captures) {
        (Some(port), Some((dos_a, dos_b))) => {
            Some(compare_static(port, dos_a, dos_b, Region::Message, &[]))
        }
        _ => None,
    };

    // The help window is a blocking file viewer; its cells are stable once the
    // reveal settles (`SRC/TXTWIND.PAS:116-122`, `619-632`). The fixed
    // `GAME.HLP` lines stay inside the 49-column frame, so the overflow columns
    // are the play board behind the modal; skip them.
    let help_skip = about_overflow_skip();
    let help_comparison = match (&help_screens, &help_captures) {
        (Some((port, _)), Some((dos_a, dos_b))) => Some(compare_static(
            port,
            dos_a,
            dos_b,
            Region::TextWindow,
            &help_skip,
        )),
        _ => None,
    };

    // A scroll/object text window is a blocking modal as well
    // (`SRC/TXTWIND.PAS:116-122`); compare its text-window region.
    let oop_comparison = match (&oop_port, &oop_captures) {
        (Some(port), Some((dos_a, dos_b))) => {
            Some(compare_static(port, dos_a, dos_b, Region::TextWindow, &[]))
        }
        _ => None,
    };

    // A dark board exercises `BoardDrawTile`'s darkness predicate
    // (`SRC/GAME.PAS:371-376`); the port's player cell is normalized for
    // DIV-117 in case the unpause replay lands on the paused blink phase.
    let dark_board_comparison = match (&dark_port, &dark_captures) {
        (Some((port, player)), Some((dos_a, dos_b))) => {
            if dos_player_moved(dos_a, dos_b) {
                None
            } else {
                let mut skip: Vec<(usize, usize)> = player.iter().copied().collect();
                skip.extend(board_message_row_skip());
                skip.extend(dynamic_board_skip(&world));
                Some(compare_static(port, dos_a, dos_b, Region::Board, &skip))
            }
        }
        _ => None,
    };
    let dark_sidebar_comparison = match (&dark_port, &dark_captures) {
        (Some((port, _)), Some((dos_a, dos_b))) => {
            // The health value cells now come from the base-screen buffer, so
            // they are compared exactly (ADR 0062); only the transient
            // `Pausing...` row stays normalized.
            Some(compare_static(
                port,
                dos_a,
                dos_b,
                Region::Sidebar,
                &sidebar_status_skip(),
            ))
        }
        _ => None,
    };

    // The lit torch exercises the light ellipse (`SRC/ELEMENTS.PAS:1407-1430`,
    // `SRC/GAME.PAS:371-376`) and the sidebar gauge
    // (`SRC/GAME.PAS:1119-1127`).
    let torch_board_comparison = match (&torch_port, &torch_captures) {
        (Some((port, player)), Some((dos_a, dos_b))) => {
            if dos_player_moved(dos_a, dos_b) {
                None
            } else {
                let mut skip: Vec<(usize, usize)> = player.iter().copied().collect();
                skip.extend(board_message_row_skip());
                skip.extend(dynamic_board_skip(&world));
                Some(compare_static(port, dos_a, dos_b, Region::Board, &skip))
            }
        }
        _ => None,
    };
    let torch_sidebar_comparison = match (&torch_port, &torch_captures) {
        (Some((port, _)), Some((dos_a, dos_b))) => {
            // The health and torch-gauge cells now come from the base-screen
            // buffer, so they are compared exactly (ADR 0062); only the
            // transient `Pausing...` row stays normalized.
            Some(compare_static(
                port,
                dos_a,
                dos_b,
                Region::Sidebar,
                &sidebar_status_skip(),
            ))
        }
        _ => None,
    };

    // The picker and high-score windows are blocking modals. The reference
    // ticks board 0 in monitor mode; the harness does not replay the DOS monitor
    // tick cadence (ADR 0052), so compare the full menu screen but skip the
    // board outside the text-window region; the monitor sidebar is deterministic.
    let menu_skip = menu_board_skip();
    let world_picker_comparison = match (&world_picker_port, &world_picker_captures) {
        (Some(port), Some((dos_a, dos_b))) => {
            Some(compare_static(port, dos_a, dos_b, Region::Menu, &menu_skip))
        }
        _ => None,
    };
    let saved_picker_comparison = match (&saved_picker_port, &saved_picker_captures) {
        (Some(port), Some((dos_a, dos_b))) => {
            Some(compare_static(port, dos_a, dos_b, Region::Menu, &menu_skip))
        }
        _ => None,
    };
    let highscores_comparison = match (&highscores_port, &highscores_captures) {
        (Some(port), Some((dos_a, dos_b))) => {
            Some(compare_static(port, dos_a, dos_b, Region::Menu, &menu_skip))
        }
        _ => None,
    };

    // The pause screen compares only the message row and the sidebar. The
    // reference `Pausing...` row is skipped like the board-b status row, and
    // the paused player cell blinks (`DIV-117`).
    let pause_message_comparison = match (&pause_port, &pause_captures) {
        (Some(port), Some((dos_a, dos_b))) => {
            // A player standing on the bottom board row can blink into the
            // message row; normalize it like DIV-117.
            let skip: Vec<(usize, usize)> = player_cell(&world).into_iter().collect();
            Some(compare_static(port, dos_a, dos_b, Region::Message, &skip))
        }
        _ => None,
    };
    let pause_sidebar_comparison = match (&pause_port, &pause_captures) {
        // The port writes `Pausing...` on the reference row 5, so the pause
        // sidebar is compared exactly (ADR 0062).
        (Some(port), Some((dos_a, dos_b))) => {
            Some(compare_static(port, dos_a, dos_b, Region::Sidebar, &[]))
        }
        _ => None,
    };

    // The game-over message is the reference `ElementPlayerTick` health-zero
    // branch (`SRC/ELEMENTS.PAS:1340-1347`); the sidebar time row is skipped
    // for a time-limited board (DIV-092).
    let gameover_sidebar_skip = sidebar_time_skip(&world);
    let gameover_message_comparison = match (&gameover_screens, &gameover_captures) {
        (Some((port, _)), Some((dos_a, dos_b))) => {
            Some(compare_static(port, dos_a, dos_b, Region::Message, &[]))
        }
        _ => None,
    };
    let gameover_sidebar_comparison = match (&gameover_screens, &gameover_captures) {
        (Some((port, _)), Some((dos_a, dos_b))) => Some(compare_static(
            port,
            dos_a,
            dos_b,
            Region::Sidebar,
            &gameover_sidebar_skip,
        )),
        _ => None,
    };

    // The name-entry screen clears the game-over message row with
    // `BoardDrawBorder` (`SRC/ELEMENTS.PAS:1302-1306`) before the popup prompt.
    // The preview is the reference `TextWindowDraw` selection layout with
    // `LinePos := listPos` and `$1C` arrows, and `PopupPromptString` overlays
    // the prompt (`SRC/EDITOR.PAS:1039-1067`, `SRC/GAME.PAS:1055-1071`).
    let nameentry_message_comparison = match (&gameover_screens, &nameentry_captures) {
        (Some((_, Some(port))), Some((dos_a, dos_b))) => {
            Some(compare_static(port, dos_a, dos_b, Region::Message, &[]))
        }
        _ => None,
    };
    let nameentry_text_window_comparison = match (&gameover_screens, &nameentry_captures) {
        (Some((_, Some(port))), Some((dos_a, dos_b))) => {
            Some(compare_static(port, dos_a, dos_b, Region::TextWindow, &[]))
        }
        _ => None,
    };
    let nameentry_sidebar_comparison = match (&gameover_screens, &nameentry_captures) {
        (Some((_, Some(port))), Some((dos_a, dos_b))) => Some(compare_static(
            port,
            dos_a,
            dos_b,
            Region::Sidebar,
            &gameover_sidebar_skip,
        )),
        _ => None,
    };

    let mut p2 = 0;
    let mut explained = 0;
    let mut p3 = 0;
    let mut comparisons = 0;
    for (checkpoint, region, comparison) in [
        ("title", Region::Board, title_board.as_ref()),
        ("title", Region::Sidebar, Some(&title_sidebar)),
        ("board", Region::Board, board_board.as_ref()),
        ("board", Region::Sidebar, board_sidebar.as_ref()),
        ("pause", Region::Message, pause_message_comparison.as_ref()),
        ("pause", Region::Sidebar, pause_sidebar_comparison.as_ref()),
        (
            "gameover",
            Region::Message,
            gameover_message_comparison.as_ref(),
        ),
        (
            "gameover",
            Region::Sidebar,
            gameover_sidebar_comparison.as_ref(),
        ),
        (
            "nameentry",
            Region::Message,
            nameentry_message_comparison.as_ref(),
        ),
        (
            "nameentry",
            Region::TextWindow,
            nameentry_text_window_comparison.as_ref(),
        ),
        (
            "nameentry",
            Region::Sidebar,
            nameentry_sidebar_comparison.as_ref(),
        ),
        ("about", Region::TextWindow, about_comparison.as_ref()),
        (
            "world-picker",
            Region::Menu,
            world_picker_comparison.as_ref(),
        ),
        (
            "saved-picker",
            Region::Menu,
            saved_picker_comparison.as_ref(),
        ),
        ("highscores", Region::Menu, highscores_comparison.as_ref()),
        ("message", Region::Message, message_comparison.as_ref()),
        ("help", Region::TextWindow, help_comparison.as_ref()),
        ("oop", Region::TextWindow, oop_comparison.as_ref()),
        ("dark", Region::Board, dark_board_comparison.as_ref()),
        ("dark", Region::Sidebar, dark_sidebar_comparison.as_ref()),
        ("torch", Region::Board, torch_board_comparison.as_ref()),
        ("torch", Region::Sidebar, torch_sidebar_comparison.as_ref()),
    ] {
        let Some(comparison) = comparison else {
            continue;
        };
        comparisons += 1;
        let (unexplained, allowed) =
            print_comparison(&stem, checkpoint, region, comparison, &stem, checkpoint);
        p2 += unexplained;
        explained += allowed;
        p3 += comparison.dynamic_cells;
    }

    // Editor groups are optional: the driver captures them only with
    // `--checkpoints editor`. Each group's route is recorded in `meta.json` so
    // the port applies the same keys to the headless editor.
    let (missing_editor, editor_comparisons) =
        editor_region_comparisons(&stem, &run_world_path, dump_dir, &meta);
    if meta.contains("\"editor\"") && missing_editor > 0 {
        println!("  editor: P2 {missing_editor} expected editor group(s) missing");
        p2 += missing_editor;
    }
    for (checkpoint, region, comparison) in editor_comparisons {
        comparisons += 1;
        let (unexplained, allowed) =
            print_comparison(&stem, &checkpoint, region, &comparison, &stem, &checkpoint);
        p2 += unexplained;
        explained += allowed;
        p3 += comparison.dynamic_cells;
    }
    // The closed captures confirm the window is gone rather than re-comparing
    // the board behind it. The port's oracle replay renders the closed screen
    // from the engine draw log (`snapshot_play`), so it does not exercise the
    // TUI's Phase 3a board save/restore (`TextWindowDrawOpen`/`DrawClose`,
    // `SRC/TXTWIND.PAS:108-145`; ADR 0061); that restore is pinned by
    // `tui::tests::text_window_close_restores_the_board_saved_at_open`,
    // `text_window_restore_happens_before_the_resumed_cycle`, and
    // `send_link_draws_land_on_the_restored_board`, plus the trace replay. The
    // closed board comparison stays skipped because the DOS capture's saved rows
    // reflect the driver's own tick phase, while the port replays its own tick
    // count; moving stat cells (for example `DEMO`'s bears) cannot be aligned.
    // Check the window title is absent from the text-window region on both sides.
    if let (Some((_, port)), Some((dos_a, dos_b))) = (&help_screens, &help_closed_captures) {
        let mut closed_ok = true;
        for (label, screen) in [("DOS a", dos_a), ("DOS b", dos_b), ("port", port)] {
            if region_text(screen, Region::TextWindow).contains("Playing ZZT") {
                println!("  help-closed text_window: P2 {label} still shows the help window");
                p2 += 1;
                closed_ok = false;
            }
        }
        if closed_ok {
            println!("  help-closed text_window: window closed (title absent)");
        }
    }

    // The sidebar torch gauge is the reference `#177`/`#176` fill at row 9,
    // columns 75..78 (`SRC/GAME.PAS:1119-1127`). Report the gauge cells that
    // were static across both DOS captures; dynamic fill changes stay P3.
    if let (Some((port, _)), Some((dos_a, dos_b))) = (&torch_port, &torch_captures) {
        let mut static_gauge = 0;
        let mut dos_lit = false;
        let mut port_lit = false;
        for x in 75..=78 {
            if dos_a.rows[9][x] == dos_b.rows[9][x] {
                static_gauge += 1;
                dos_lit |= dos_a.rows[9][x].character == 177;
            }
            port_lit |= port.rows[9][x].character == 177;
        }
        if static_gauge == 0 {
            println!("  torch sidebar: P3 no static torch gauge cells");
            p3 += 1;
        } else if !dos_lit || !port_lit {
            println!("  torch sidebar: P2 torch gauge is not lit (DOS {dos_lit}, port {port_lit})");
            p2 += 1;
        } else {
            println!("  torch sidebar: torch gauge static {static_gauge}/4 cells");
        }
    }

    println!("  summary: P1 0, P2 {p2}, P3 {p3}");
    if explained > 0 {
        println!("  {explained} mismatch(es) explained by documented divergences");
    }
    (0, p2, p3, comparisons)
}

// CI-safe coverage guard for the editor screen matrix. The ignored DOS run
// consumes this list; a new spec group must be added here and in the driver.
#[test]
fn editor_screen_matrix_covers_the_spec_groups() {
    let expected = [
        "main",
        "strips",
        "elements",
        "board-list",
        "board-info",
        "stat",
        "text",
        "help",
        "prompt-clear",
        "prompt-new",
        "prompt-save",
        "prompt-quit",
        "transfer",
        "debug",
        "edge",
    ];
    let actual: Vec<&str> = EDITOR_GROUPS.iter().map(|(name, _)| *name).collect();
    assert_eq!(actual, expected, "editor screen matrix group list drifted");
}

/// Local-only comparison for the positive-score `nameentry` checkpoint.
///
/// The committed `tests/fixtures/ENTRY.ZZT` fixture runs `#give score 500`
/// and `#endgame` from an object's `:touch` label (`SRC/OOP.PAS:655-689`,
/// `695-697`); `HighScoresAdd` then opens the preview and prompt because the
/// score is positive (`SRC/EDITOR.PAS:1039-1067`). Run:
///
/// ```text
/// powershell -ExecutionPolicy Bypass -File extras/differential/run-dos-oracle.ps1 `
///   -WorldsDir tests/fixtures -Worlds ENTRY -Checkpoints nameentry
/// ```
///
/// Skips cleanly when the fixture, the DOS capture, or the positive-score
/// route is absent.
#[test]
#[ignore = "local-only: requires the ENTRY DOS name-entry capture"]
fn dos_oracle_name_entry_checkpoint_matches() {
    let fixture = repo_root().join("tests/fixtures/ENTRY.ZZT");
    let dump_dir = dump_root().join("ENTRY");
    if !fixture.is_file() || !dump_dir.is_dir() {
        println!(
            "DOS name-entry skip: {} or {} is absent; run \
             extras/differential/run-dos-oracle.ps1 -WorldsDir tests/fixtures \
             -Worlds ENTRY -Checkpoints nameentry",
            fixture.display(),
            dump_dir.display()
        );
        return;
    }
    let meta = match fs::read_to_string(dump_dir.join("meta.json")) {
        Ok(text) => text,
        Err(error) => {
            println!("DOS name-entry skip: cannot read meta.json ({error})");
            return;
        }
    };
    if !meta.contains("\"nameentry_captured\": true") {
        println!("DOS name-entry skip: the run did not capture the name-entry prompt");
        return;
    }
    let (p1, p2, p3, comparisons) = compare_world(&fixture, &dump_dir);
    println!("DOS name-entry: P1 {p1}, P2 {p2}, P3 {p3}, comparisons {comparisons}");
    assert_eq!(p1, 0, "name-entry comparison panicked");
    assert_eq!(p2, 0, "name-entry comparison found unexplained mismatches");
    assert!(
        comparisons > 0,
        "name-entry comparison did not run; check the ENTRY capture"
    );
}

#[test]
#[ignore = "local-only: requires DOS oracle captures and test-worlds/"]
fn dos_oracle_static_screens_match() {
    let dump_root = dump_root();
    if !dump_root.is_dir() {
        println!(
            "DOS oracle skip: {} is absent; run extras/differential/run-dos-oracle.ps1",
            dump_root.display()
        );
        return;
    }
    let worlds_dir = worlds_dir();
    let worlds = match harness::discover_worlds(&worlds_dir) {
        Ok(worlds) => worlds,
        Err(error) => {
            println!("DOS oracle skip: {error}");
            return;
        }
    };

    let mut p1 = 0;
    let mut p2 = 0;
    let mut p3 = 0;
    let mut compared = 0;
    let mut comparisons = 0;
    for world_path in worlds.iter().filter(|path| selected(path)) {
        let stem = world_path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("unknown")
            .to_ascii_uppercase();
        let dump_dir = dump_root.join(&stem);
        if !dump_dir.is_dir() {
            println!("{stem}: P3 no DOS capture directory");
            p3 += 1;
            continue;
        }
        let (world_p1, world_p2, world_p3, world_comparisons) =
            compare_world(world_path, &dump_dir);
        p1 += world_p1;
        p2 += world_p2;
        p3 += world_p3;
        comparisons += world_comparisons;
        // Count only worlds that produced at least one checkpoint comparison;
        // a world whose DOS capture failed is a P3, not a comparison.
        if world_comparisons > 0 {
            compared += 1;
        }
    }

    println!("DOS oracle: {compared} world(s) compared; P1 {p1}, P2 {p2}, P3 {p3}");
    assert_eq!(p1, 0, "DOS oracle found P1 panic(s)");
    assert_eq!(p2, 0, "DOS oracle found unexplained P2 static mismatch(es)");
    assert!(
        compared > 0,
        "DOS oracle compared no worlds; check the captures and test-worlds/"
    );
    assert!(
        comparisons > 0,
        "DOS oracle performed no checkpoint comparisons; every selected world was missing a capture or meta.json"
    );
}
