//! Play/monitor cycle stepping, key handling, text-window resume, and trace stepper.

use std::path::{Path, PathBuf};
use std::time::Instant;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::Terminal;

use crate::engine::{
    Engine, EngineError, PlayerKeyRequest, PlayerMove, TickInput, reference_key_after_player_case,
};
use crate::frontend::FrontendBackend;
use crate::sound::SoundQueueOutput;
use crate::timing::{BoardClock, TickTimeCounter};
use crate::world::WorldError;

use super::game_flow::{FlowAction, GameFlow, Mode};
use super::held_keys::HeldKeys;
use super::input;
use super::menu::{self, MenuAction, MenuMode, TitleMenu};
use super::render::{BoardSnapshot, RenderOptions, ScreenBuffer};
use super::{PlayUi, Screen, TuiError, TuiOutcome, load_engine_animated, world_name};

/// Groups the mutable play/menu state references shared across loop helpers.
pub(super) struct PlayContext<'a> {
    pub(super) engine: &'a mut Engine,
    pub(super) flow: &'a mut GameFlow,
    pub(super) menu: &'a mut TitleMenu,
    pub(super) screen: &'a mut Screen,
    pub(super) ui: &'a mut PlayUi,
}

/// Discards elapsed time for the port-only too-small terminal overlay. The
/// reference has no equivalent state and the game is frozen until the layout
/// fits, so charging a resize to the board clock would punish the player for a
/// port-only condition. Every reference-defined frozen state (pause, modal,
/// menu, text window, death) keeps counting on the DOS wall clock
/// (`SRC/SOUNDS.PAS:156-182`, DIV-092, ADR 0056).
pub(super) fn discard_resize_time(clock: &mut BoardClock) {
    clock.discard(Instant::now());
}

/// Whether a play cycle is blocked before the stat loop. A text window blocks
/// inside the tick proc; save/help/debug/end prompts stop the port's tick; `P`
/// pauses and the reference's paused branch skips the remaining stats
/// (`SRC/GAME.PAS:1519-1578`).
#[cfg(test)]
pub(super) fn cycle_blocks_tick(mode: Mode, text_window_open: bool) -> bool {
    text_window_open
        || matches!(
            mode,
            Mode::Paused
                | Mode::SavePrompt
                | Mode::HelpWindow
                | Mode::DebugPrompt
                | Mode::EndGamePrompt
                | Mode::NameEntry
                | Mode::IoError
        )
}

/// Runs the paused-start cycle-boundary `InputUpdate` once when
/// `GamePaused and CurrentStatTicked > Board.StatCount` and `TickTimeDuration`
/// has elapsed (`SRC/GAME.PAS:1516`, `1580-1590`, DIV-218). Firing
/// resets `tick_counter` (lengthening the first pause blink phase by
/// `TickTimeDuration`), advances `CurrentTick`, sets `CurrentStatTicked := 0`
/// so it does not fire again while paused, and consumes one carried key from
/// `input_buffer`.
pub(super) fn run_paused_cycle_boundary(
    tick_counter: &mut TickTimeCounter,
    engine: &mut Engine,
    input_buffer: &mut input::InputBuffer,
    now: Instant,
) -> bool {
    if !engine.paused_cycle_boundary_due() {
        return false;
    }
    if !tick_counter.has_elapsed(engine.state().tick_time_duration, now) {
        return false;
    }
    engine.advance_paused_cycle_tick();
    let _ = input_buffer.update();
    true
}

/// Whether `mode` is a blocking Stage C modal opened inside `ElementPlayerTick`
/// (`SRC/ELEMENTS.PAS:1431-1456`, ADR 0068).
pub(super) fn is_stage_c_modal(mode: Mode) -> bool {
    matches!(
        mode,
        Mode::SavePrompt
            | Mode::DebugPrompt
            | Mode::HelpWindow
            | Mode::EndGamePrompt
            | Mode::IoError
    )
}

/// Whether the engine tick loop should freeze. The title/monitor screen ticks
/// board-0 stats (ADR 0052); non-monitor menu modals, paused/modal play, and
/// text windows freeze ticks. Sound is separate: the reference PIT clock keeps
/// playing through all of these states.
pub(super) fn ticks_frozen(
    screen: Screen,
    flow: &GameFlow,
    text_open: bool,
    monitor_active: bool,
) -> bool {
    match screen {
        // The menu's play flow is stale while the title screen is shown; only
        // the monitor screen ticks.
        Screen::Menu => !monitor_active || text_open,
        Screen::Play => !flow.tick_allowed() || text_open,
    }
}

/// Mutable flags for one TUI session. The configuration screen and the startup
/// About both consume themselves after the first transition. The foreground
/// `TickTimeCounter` is borrowed so the editor handoff keeps the phase
/// (ADR 0054, amended).
pub(super) struct LoopOptions<'a> {
    pub(super) configure_before_play: bool,
    pub(super) startup_about: bool,
    pub(super) startup_phase: bool,
    pub(super) tick_counter: &'a mut TickTimeCounter,
    /// Held-direction tracking for the session (DIV-099).
    pub(super) held_keys: &'a mut HeldKeys,
    /// Carried process-wide audio probe status (ADR 0064).
    pub(super) audio_probe_failed: &'a mut bool,
}

/// What the menu should do after a key while the monitor was active.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MonitorTransition {
    None,
    /// The command key left the monitor loop (modal, play, editor, quit).
    Leave,
    /// The monitor loop re-entered (immediate command or modal close).
    Reenter {
        clear_audio: bool,
    },
}

/// Mirrors the reference `GamePlayLoop` exit/re-entry around a title key
/// (`SRC/GAME.PAS:1594-1605`, `1628-1676`). `monitor_command` is the
/// `ElementMonitorTick` key set (`SRC/ELEMENTS.PAS:1497-1501`).
pub(super) fn monitor_transition(
    was_monitor: bool,
    monitor_command: bool,
    screen: Screen,
    mode: MenuMode,
    monitor_mode: bool,
) -> MonitorTransition {
    if screen == Screen::Menu && mode == MenuMode::Monitor {
        if monitor_mode && (monitor_command || !was_monitor) {
            return MonitorTransition::Reenter {
                clear_audio: monitor_command,
            };
        }
        return MonitorTransition::None;
    }
    if was_monitor && monitor_command {
        return MonitorTransition::Leave;
    }
    MonitorTransition::None
}

/// The reference `ElementMonitorTick` command-key set that exits
/// `GamePlayLoop` (`SRC/ELEMENTS.PAS:1497-1501`). The run loop now trusts the
/// engine's stat-0 exit signal instead of a duplicate set; this mapping stays
/// as the test-side pin for the TUI's key-byte conversion.
#[cfg(test)]
pub(super) fn is_monitor_command_key(key: KeyEvent) -> bool {
    input::key_byte(key).is_some_and(crate::engine::monitor_exit_key)
}

/// Whether the title/monitor screen should advance board-0 stats. The reference
/// runs `GamePlayLoop` with `GamePaused = false` while the monitor is shown
/// (`SRC/GAME.PAS:1619-1626`) and blocks in every modal (`1628-1676`).
pub(super) fn monitor_ticks(screen: Screen, menu: &TitleMenu, engine: &Engine) -> bool {
    screen == Screen::Menu && menu.mode() == MenuMode::Monitor && engine.is_monitor_mode()
}

/// Consumes the one-shot startup `JustStarted` About flag when the monitor is
/// ready. The reference runs `GameConfigure` before `GameTitleLoop`
/// (`SRC/ZZT.PAS:154-155`), so a pending configuration screen delays it
/// (`SRC/GAME.PAS:1488-1489`); the flag clears even when `ABOUT.HLP` is absent
/// so a fallback screen does not reappear every frame.
/// The startup phase ends after `JustStarted`/About closes, so the caller can
/// load the startup world (`SRC/GAME.PAS:1488-1497`).
pub(super) fn startup_phase_ready(startup_about_opened: bool, mode: MenuMode) -> bool {
    startup_about_opened && mode != MenuMode::About
}

pub(super) fn take_startup_about(
    options: &mut LoopOptions<'_>,
    screen: Screen,
    mode: MenuMode,
) -> bool {
    if !options.startup_about || screen != Screen::Menu || mode != MenuMode::Monitor {
        return false;
    }
    options.startup_about = false;
    true
}

/// Drains title/monitor cues. The device opens lazily only when a cue is
/// queued AND sound is enabled, so a silent or muted title board does not touch
/// the audio backend.
pub(super) fn drain_monitor_cues(ui: &mut PlayUi, engine: &mut Engine, enabled: bool) {
    if !engine.state().sounds.is_empty() {
        if enabled {
            ui.ensure_audio();
        }
        // A lazily opened device starts enabled; apply the global toggle before
        // the cue is drained.
        ui.audio.set_enabled(enabled);
    }
    ui.drain(engine);
}

/// Updates the game-over flow and drains any queued sounds. `Engine`'s own
/// `sound_block_queueing` is the single source of truth for `SoundBlockQueueing`
/// (`SRC/ELEMENTS.PAS:1349`, `SRC/SOUNDS.PAS:36`, ADR 0068): it is set
/// only when stat 0 (or a player clone) actually ticks at zero health, never
/// prematurely here, so an `#ENDGAME` + text-window hyperlink revival keeps
/// audio working.
pub(super) fn sync_play_state(engine: &mut Engine, flow: &mut GameFlow, ui: &mut PlayUi) {
    if engine.is_game_over() {
        flow.note_game_over(engine.info().score);
        ui.drain(engine);
    } else {
        flow.note_revived();
    }
}

/// Notes a terminal event for the held-direction tracker (DIV-099).
///
/// Releases update the tracker, and a focus loss clears it so a direction
/// cannot stick when the release event is lost. Only a press/repeat is returned
/// as the key the reference `InputUpdate` would consume.
pub(super) fn note_terminal_event(event: Event, held: &mut HeldKeys) -> Option<KeyEvent> {
    match event {
        Event::Key(key) => {
            held.note(&key);
            matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat).then_some(key)
        }
        Event::FocusLost => {
            held.clear();
            None
        }
        _ => None,
    }
}

/// Whether the paused branch may use a synthetic held-direction repeat this
/// iteration (DIV-099). The reference consumes one key per `InputUpdate`
/// iteration (`SRC/GAME.PAS:1534`, `1544-1567`), so a key already consumed this
/// iteration wins; text windows and other modals keep their own input paths.
pub(super) fn held_repeat_allowed(
    mode: Mode,
    text_open: bool,
    key_consumed: bool,
    buffer_empty: bool,
) -> bool {
    mode == Mode::Paused && !text_open && !key_consumed && buffer_empty
}

/// Buffers a key seen while a text-window reveal blocks input into the single
/// process-global `InputBuffer` (`SRC/TXTWIND.PAS:108-145`, `SRC/INPUT.PAS:203-215`,
/// ADR 0068).
pub(super) fn buffer_animation_key(key: KeyEvent, input_buffer: &mut input::InputBuffer) {
    input_buffer.push(key);
}

/// Consumes at most ONE buffered key for paused or modal play per loop
/// iteration (`SRC/GAME.PAS:1534`, `SRC/INPUT.PAS:203-215`, ADR 0068).
/// Returns whether a key was consumed.
pub(super) fn drain_one_paused_or_modal_key(
    input_buffer: &mut input::InputBuffer,
    held_keys: &HeldKeys,
    ctx: &mut PlayContext<'_>,
    last_direction: &mut Option<(i16, i16)>,
    hsecs: u32,
) -> Result<bool, EngineError> {
    let Some(key) = consume_buffered_key(input_buffer, held_keys) else {
        return Ok(false);
    };
    handle_play_key(
        key,
        ctx.engine,
        ctx.flow,
        ctx.menu,
        ctx.screen,
        ctx.ui,
        last_direction,
    );
    finish_modal_if_closed(
        ctx.engine,
        ctx.flow,
        ctx.menu,
        ctx.screen,
        ctx.ui,
        last_direction,
        hsecs,
    )?;
    Ok(true)
}

/// Consumes one buffered key with `InputUpdate`'s live Shift sample
/// (`SRC/INPUT.PAS:239-242`): a key pressed with Shift but consumed after the
/// user released it walks instead of shooting, and vice versa.
pub(super) fn consume_buffered_key(
    buffer: &mut input::InputBuffer,
    held: &HeldKeys,
) -> Option<KeyEvent> {
    if let Some(shift) = held.shift_held() {
        buffer.set_shift(shift);
    }
    buffer.update()
}

/// The key for one play cycle: a buffered real key first, otherwise the held
/// direction when no key was already consumed in this iteration (DIV-099). The
/// reference's cycle-boundary `InputUpdate` (`SRC/GAME.PAS:1589`) finds an empty
/// buffer right after the paused branch consumed a key, so it must not produce a
/// second move.
pub(super) fn cycle_key(
    buffer: &mut input::InputBuffer,
    held: &mut HeldKeys,
    key_consumed: bool,
) -> Option<KeyEvent> {
    cycle_key_at(buffer, held, key_consumed, Instant::now())
}

pub(super) fn cycle_key_at(
    buffer: &mut input::InputBuffer,
    held: &mut HeldKeys,
    key_consumed: bool,
    now: Instant,
) -> Option<KeyEvent> {
    if let Some(key) = consume_buffered_key(buffer, held) {
        held.note_consumed_at(&key, now);
        return Some(key);
    }
    if key_consumed {
        None
    } else {
        held.repeat_event_at(now)
    }
}

/// Executes one play-loop cycle (`GamePlayLoop` + `ElementPlayerTick`,
/// `SRC/GAME.PAS:1518-1592`, `SRC/ELEMENTS.PAS:1315-1496`, ADR 0068):
/// 1. Stage A (`begin_stat_zero_stage_a`: color/glyph + health-zero/sound-block)
/// 2. Stage B/C (`handle_play_key`: shoot/move/touch/keys)
/// 3. If Stage C opened a blocking modal (`S`/`?`/`H`/`F`/`Q`/`Esc`), parks
///    via `engine.park_for_modal` BEFORE Stage D and stats `1..`.
/// 4. Otherwise finishes Stage D + stats `1..` (`tick_with_board_time`), where
///    `P`/passage/reenter runs Stage D and stops before stat 1.
pub(super) fn step_play_cycle_with_key(
    key: Option<KeyEvent>,
    hsecs: u32,
    ctx: &mut PlayContext<'_>,
    last_direction: &mut Option<(i16, i16)>,
) -> Result<(), EngineError> {
    let player_ticks = ctx.engine.begin_stat_zero_stage_a();
    if let Some(key) = key {
        handle_play_key(
            key,
            ctx.engine,
            ctx.flow,
            ctx.menu,
            ctx.screen,
            ctx.ui,
            last_direction,
        );
    }

    if *ctx.screen != Screen::Play || ctx.flow.mode() == Mode::NameEntry {
        ctx.engine.abort_modal_resume();
        return Ok(());
    }
    if ctx.engine.text_window().is_some() {
        // Scroll/object touch in Stage B opened a blocking text window; Stage D
        // and remaining stats wait for `resume_after_text_window`.
        return Ok(());
    }
    if is_stage_c_modal(ctx.flow.mode()) {
        // Blocking modal opened in Stage C (`S`/`?`/`H`/`F`/`Q`/`Esc`):
        // park before Stage D and stats `1..`.
        ctx.engine.park_for_modal(player_ticks);
        return Ok(());
    }

    ctx.engine.tick_with_board_time(hsecs)?;
    finish_post_tick(
        ctx.engine,
        ctx.flow,
        ctx.menu,
        ctx.screen,
        ctx.ui,
        last_direction,
    );
    Ok(())
}

/// Resumes or aborts a parked Stage C modal cycle once the modal closes
/// (`SRC/ELEMENTS.PAS:1431-1493`, ADR 0068).
pub(super) fn finish_modal_if_closed(
    engine: &mut Engine,
    flow: &mut GameFlow,
    menu: &mut TitleMenu,
    screen: &mut Screen,
    ui: &mut PlayUi,
    last_direction: &mut Option<(i16, i16)>,
    hsecs: u32,
) -> Result<(), EngineError> {
    if !engine.has_modal_resume() {
        return Ok(());
    }
    if *screen != Screen::Play || flow.mode() == Mode::NameEntry {
        engine.abort_modal_resume();
        return Ok(());
    }
    if flow.tick_allowed() {
        engine.resume_after_modal(hsecs)?;
        finish_post_tick(engine, flow, menu, screen, ui, last_direction);
    }
    Ok(())
}

/// Exits play when `GamePlayExitRequested` fires from an engine stat (such as
/// `E_MONITOR` or a player clone's `Q`/`Esc` at zero health;
/// `SRC/GAME.PAS:1594-1607`): always clears audio first, then
/// runs `HighScoresAdd` (`finish_game_over`) when `Health <= 0`.
pub(super) fn exit_play_from_engine(
    engine: &mut Engine,
    flow: &mut GameFlow,
    menu: &mut TitleMenu,
    screen: &mut Screen,
    last_direction: &mut Option<(i16, i16)>,
    ui: &mut PlayUi,
) {
    ui.clear();
    if engine.is_game_over() {
        engine.clear_message();
        flow.note_game_over(engine.info().score);
        if flow.finish_game_over() == FlowAction::None {
            // Qualifying high score opened `Mode::NameEntry`; audio is already
            // cleared (`SRC/GAME.PAS:1594`).
            return;
        }
    }
    engine.enter_monitor();
    menu.reload_high_scores();
    menu.return_to_monitor();
    *screen = Screen::Menu;
    *last_direction = engine.player_dir();
    ui.rebuild_screen(engine, *screen, menu, flow.sound_enabled());
}

/// Applies post-tick engine signals (reenter/passage pause, clone blips, clone
/// key requests, `E_MONITOR` exit, and audio drain) shared by normal play
/// cycles and resumed Stage C modal cycles.
pub(super) fn finish_post_tick(
    engine: &mut Engine,
    flow: &mut GameFlow,
    menu: &mut TitleMenu,
    screen: &mut Screen,
    ui: &mut PlayUi,
    last_direction: &mut Option<(i16, i16)>,
) {
    if engine.state_mut().take_reentered() {
        flow.begin_paused();
    }
    if engine.state_mut().take_passage_paused() {
        flow.begin_paused();
    }
    *last_direction = engine.player_dir();
    apply_clone_movement_blips(engine, flow, ui);
    apply_player_key_requests(engine, flow, menu, screen, last_direction, ui);
    if *screen != Screen::Play || flow.mode() == Mode::NameEntry {
        return;
    }
    if engine.state_mut().take_monitor_exit_requested() {
        exit_play_from_engine(engine, flow, menu, screen, last_direction, ui);
        return;
    }
    ui.drain(engine);
    if !flow.sound_enabled() {
        ui.sound.clear(&mut ui.audio);
        ui.audio.clear();
    }
}

/// Handles a monitor key after stat 0's `ElementMonitorTick` requested
/// `GamePlayExitRequested`. The reference exits `GamePlayLoop`, clears the
/// title cue, restores stat 0's player tile (`SRC/GAME.PAS:1594-1605`), and
/// then `GameTitleLoop` handles the key (`1628-1676`). Returns the TUI outcome
/// when the key leaves the TUI.
pub(super) fn handle_monitor_command(
    terminal: Option<&mut Terminal<FrontendBackend>>,
    key: KeyEvent,
    ctx: PlayContext<'_>,
    world_path: &mut Option<PathBuf>,
) -> Option<TuiOutcome> {
    let PlayContext {
        engine,
        flow,
        menu,
        screen,
        ui,
    } = ctx;
    // The reference exits `GamePlayLoop` first: `SoundClearQueue`, the sidebar
    // row-5 clear, stat 0's player tile restore, and `SoundBlockQueueing :=
    // false` (`SRC/GAME.PAS:1594-1607`). Only then does `GameTitleLoop` handle
    // the command key (`1628-1676`), so a modal's own cue (for example the
    // `GameDebugPrompt` completion cue, `1405`) is queued after the clear.
    engine.suspend_monitor();
    if let Some(outcome) = handle_menu_key(terminal, key, engine, flow, menu, screen, world_path) {
        ui.clear();
        return Some(outcome);
    }
    // A command that opens a modal leaves the loop; a command that stays on
    // the monitor (or a modal close) re-enters and clears the cue. Non-command
    // keys never reach here because `ElementMonitorTick` does not set the exit
    // signal (`SRC/ELEMENTS.PAS:1497-1501`).
    let mut rebuild = true;
    match monitor_transition(true, true, *screen, menu.mode(), engine.is_monitor_mode()) {
        MonitorTransition::None => {}
        MonitorTransition::Leave => {
            // The top-of-function `suspend_monitor` already recorded the
            // reference monitor-loop exit; do not record it twice.
            ui.clear();
            if *screen == Screen::Menu {
                // A title modal blocks `GamePlayLoop`. The reference only
                // clears row 5 at the monitor exit (`SRC/GAME.PAS:1600-1601`)
                // and does not redraw the base screen, so apply that recorded
                // write and keep the buffer (DIV-158, ADR 0062).
                ui.drain(engine);
                rebuild = false;
            }
        }
        MonitorTransition::Reenter { clear_audio } => {
            if clear_audio {
                ui.clear();
            }
            engine.refresh_monitor();
            // Do not restart the cadence anchor. The reference re-enters
            // `GamePlayLoop` with the same global `TickTimeCounter`
            // (`SRC/GAME.PAS:1619-1626`), so a stale counter fires the first
            // cycle immediately.
        }
    }
    if rebuild {
        // The monitor exit/enter above rewrote stat 0's tile; rebuild the 80x25
        // base screen from live state (ADR 0062).
        ui.rebuild_screen(engine, *screen, menu, flow.sound_enabled());
    }
    None
}

/// Finishes a title-modal key in `run_loop`: re-enters `GamePlayLoop` when the
/// modal closed back to the monitor, rebuilds the base screen when needed, and
/// drains any modal-queued cues (such as `GameDebugPrompt`'s `#39#4`,
/// `SRC/GAME.PAS:1405`, `1670-1671`) immediately instead of waiting for
/// the next monitor tick.
pub(super) fn finish_title_modal_key(
    engine: &mut Engine,
    flow: &GameFlow,
    menu: &TitleMenu,
    screen: Screen,
    ui: &mut PlayUi,
) {
    match monitor_transition(false, false, screen, menu.mode(), engine.is_monitor_mode()) {
        MonitorTransition::None => {}
        MonitorTransition::Leave => {
            engine.suspend_monitor();
            ui.clear();
        }
        MonitorTransition::Reenter { clear_audio } => {
            if clear_audio {
                ui.clear();
            }
            engine.refresh_monitor();
            // Do not restart the cadence anchor. The reference re-enters
            // `GamePlayLoop` with the same global `TickTimeCounter`
            // (`SRC/GAME.PAS:1619-1626`), so a stale counter fires the first
            // cycle immediately.
        }
    }
    // A menu load, a monitor enter/exit, or a screen change redraws the base
    // screen from live state (ADR 0062). A modal-to-modal key does not
    // re-enter `GamePlayLoop`, so the recorded row-5 clear stays in the buffer
    // (DIV-158).
    if screen != Screen::Menu || menu.mode() == MenuMode::Monitor {
        ui.rebuild_screen(engine, screen, menu, flow.sound_enabled());
        // Drain modal completion cues (e.g. title `|` `GameDebugPrompt`
        // `#39#4`) immediately after the rebuild so a fast follow-up key
        // within 400 ms never swallows the cue (DIV-095).
        if screen == Screen::Menu {
            drain_monitor_cues(ui, engine, flow.sound_enabled());
        } else {
            ui.drain(engine);
        }
    } else {
        ui.drain(engine);
    }
}

pub(super) fn handle_menu_key(
    terminal: Option<&mut Terminal<FrontendBackend>>,
    key: KeyEvent,
    engine: &mut Engine,
    flow: &mut GameFlow,
    menu: &mut TitleMenu,
    screen: &mut Screen,
    world_path: &mut Option<PathBuf>,
) -> Option<TuiOutcome> {
    let was_quit_prompt = menu.mode() == MenuMode::QuitPrompt;
    let was_debug_prompt = menu.mode() == MenuMode::DebugPrompt;
    let action = menu.handle_key(key);
    // `SidebarPromptYesNo('Quit ZZT? ')` clears rows 3-5 at open
    // (`SRC/GAME.PAS:1674`, `611-629`, `613-615`) and row 5 after the key on
    // both Y and N/Esc (`627`). A quit exits the TUI, but the clear is still
    // recorded in reference order.
    if !was_quit_prompt && menu.mode() == MenuMode::QuitPrompt {
        engine.open_sidebar_yes_no_prompt();
    }
    if was_quit_prompt
        && (matches!(action, MenuAction::Quit) || menu.mode() != MenuMode::QuitPrompt)
    {
        engine.close_sidebar_yes_no_prompt();
    }
    // `GameTitleLoop` calls `GameDebugPrompt` for `|` (`SRC/GAME.PAS:1670-1671`);
    // it clears rows 4-5 at open (`1354-1409`, `1361-1362`).
    if !was_debug_prompt && menu.mode() == MenuMode::DebugPrompt {
        engine.open_sidebar_debug_prompt();
    }
    // `SidebarPromptSlider(true, 66, 21, 'Game speed:;FS', TickSpeed)` rewrites
    // rows 21-23 and its marker on every speed-screen key (`SRC/GAME.PAS:458-499`);
    // the modal does not re-enter `GamePlayLoop`, so the buffer needs the write.
    if menu.mode() == MenuMode::Speed {
        engine.record_speed_slider(menu.speed());
    }
    match action {
        MenuAction::None => {}
        MenuAction::Quit => return Some(TuiOutcome::Quit),
        MenuAction::OpenEditor(path) => {
            return Some(TuiOutcome::Edit {
                path,
                video_mode: menu.video_mode(),
                sound_enabled: flow.sound_enabled(),
            });
        }
        MenuAction::Debug(command) => {
            // `GameTitleLoop` calls `GameDebugPrompt` (`GAME.PAS:1670-1671`);
            // the command applies to the loaded engine and refreshes
            // `DebugEnabled` (`GAME.PAS:1380`). The monitor-loop exit cleared the
            // old cue (`GAME.PAS:1594`) before the title loop handled `|`, so
            // the prompt's completion cue (`1405`) is the only one queued.
            engine.debug_command(&command);
        }
        MenuAction::PlayCurrent => {
            // The reference reloads the `.ZZT` only when `World.Info.IsSave` is
            // set and `DebugEnabled` is false (`GAME.PAS:1636-1641`); a game
            // over does not add a reload. The reload resolves
            // `World.Info.Name + '.ZZT'` (`1636-1637`), not the opened path.
            let reload = engine.info().is_save && !engine.debug_enabled();
            let reload_path = if reload {
                menu.world_path().and_then(|current| {
                    self::menu::world_zzt_path(current, &world_name(engine), Path::new("."))
                })
            } else {
                None
            };
            if reload {
                if let Some(path) = reload_path {
                    match load_engine_animated(
                        terminal,
                        &path,
                        RenderOptions::detected(menu.video_mode()),
                    ) {
                        Ok(new_engine) => {
                            apply_loaded_engine(
                                new_engine, &path, engine, menu, world_path, false, false,
                            );
                            // `BoardChange(ReturnBoardId)` runs after the reload
                            // and before `BoardEnter` (`GAME.PAS:1636-1644`), so
                            // stat 0's tile becomes `E_PLAYER` before play.
                            engine.board_change_to_current();
                            engine.begin_play();
                            start_play(engine, flow, menu, screen, world_path.as_deref());
                        }
                        Err(error) => note_load_error(menu, &error),
                    }
                } else {
                    // `WorldLoad` failed; the reference leaves `startPlay`
                    // false and keeps the live world (`GAME.PAS:1636-1645`).
                    menu.show_io_error();
                }
            } else if engine.leave_monitor(menu.return_board()) {
                engine.begin_play();
                start_play(engine, flow, menu, screen, world_path.as_deref());
            } else {
                menu.note_error("Could not return to the world");
            }
        }
        MenuAction::Restore(path) => {
            match load_engine_animated(terminal, &path, RenderOptions::detected(menu.video_mode()))
            {
                Ok(new_engine) => {
                    // `Engine::load_game` already ran the restore entry and
                    // recorded `GameWorldLoad`'s `$44` fill
                    // (`SRC/GAME.PAS:867`), so do not record it again. The
                    // restore entry randomized with the new engine's default
                    // seed; draw once from the carried session seed for the
                    // `GamePlayLoop` entry (`SRC/GAME.PAS:1515`, DIV-104).
                    apply_loaded_engine(new_engine, &path, engine, menu, world_path, false, false);
                    engine.randomize_tick();
                    start_play(engine, flow, menu, screen, world_path.as_deref());
                }
                Err(error) => note_load_error(menu, &error),
            }
        }
        MenuAction::LoadWorld(path) => {
            match load_engine_animated(terminal, &path, RenderOptions::detected(menu.video_mode()))
            {
                Ok(new_engine) => {
                    apply_loaded_engine(new_engine, &path, engine, menu, world_path, false, true);
                    engine.enter_monitor();
                    // The title text-window file links resolve through `flow`.
                    flow.set_world(Some(&path), world_name(engine), engine.info().score);
                }
                Err(error) => note_load_error(menu, &error),
            }
        }
    }
    None
}

/// `WorldLoad` shows the two-line newer-version notice for a header below -1
/// and the blocking `DisplayIOError` modal for file I/O or truncated-read
/// failures (`SRC/GAME.PAS:652-680`, `723-727`). Port-only engine-init
/// refusals fall back to the menu notice.
pub(super) fn note_load_error(menu: &mut TitleMenu, error: &TuiError) {
    match error {
        TuiError::World(WorldError::UnsupportedVersion(_)) => menu.show_newer_version(),
        TuiError::Io(_) | TuiError::World(_) => menu.show_io_error(),
        TuiError::Engine(engine_error) => {
            menu.note_error(format!("Could not load: {engine_error}"))
        }
    }
}

/// Installs a newly loaded engine and updates the menu's world/high-score state.
/// `begin_play` is false for saved games because `Engine::load_game` already ran
/// the reference restore entry (`BoardChange` + `GamePlayLoop(true)`); it is
/// true for a `.ZZT` load that starts play. `world_load_fill` is set for
/// `GameWorldLoad` paths, which run `TransitionDrawToFill(#219, $44)` after a
/// successful load (`SRC/GAME.PAS:867`); a direct `WorldLoad` (a saved game's
/// `P` reload) does not.
pub(super) fn apply_loaded_engine(
    new_engine: Engine,
    path: &Path,
    engine: &mut Engine,
    menu: &mut TitleMenu,
    world_path: &mut Option<PathBuf>,
    begin_play: bool,
    world_load_fill: bool,
) {
    // `DebugEnabled` is a reference process-global (`SRC/ZZT.PAS:167`,
    // `SRC/GAME.PAS:1380`), so it survives menu world/saved-game loads.
    let debug_enabled = engine.debug_enabled();
    // `ElementDefs[E_PLAYER].Character` is likewise a reference process-global
    // (`SRC/ELEMENTS.PAS:1578`, `1322-1336`). `WorldLoad` does not call
    // `InitElementsGame` (`SRC/GAME.PAS:691-761`), so a menu load carries the
    // glyph instead of resetting it to `#2`.
    let player_character = engine.player_character();
    // `PlayerDirX/Y` is a process-global reset only by `InitEditorStatSettings`
    // on `WorldCreate` (`SRC/ELEMENTS.PAS:1966-1970`, `SRC/GAME.PAS:334`);
    // `WorldLoad` keeps it, so a menu load carries the last direction.
    let player_dir = engine.player_dir();
    // `RandSeed` is also a reference process-global: `Randomize` runs once at
    // startup (`SRC/ZZT.PAS:146`) and `WorldLoad` never reseeds it. Carry the
    // live generator across a menu world/saved-game load (DIV-104).
    let rng = engine.state().rng.clone();
    // `Message*NotShown` are process-globals reset only by `WorldCreate`
    // (`SRC/GAME.PAS:331-335`, `SRC/ELEMENTS.PAS:1503-1516`); `WorldLoad`
    // keeps them, so a menu load carries the session flags (ADR 0063).
    let message_flags = engine.state().message_flags();
    // `Board.Tiles[0][0]` is initialized by `BoardCreate` (`SRC/GAME.PAS:291-298`)
    // and never reset by `BoardOpen`/`WorldLoad` (`SRC/GAME.PAS:216-245, 691-761`),
    // so it carries across menu world/saved-game reloads.
    let tile_0_0 = engine.state().tile_0_0();
    *engine = new_engine;
    engine.set_debug_enabled(debug_enabled);
    engine.set_player_character(player_character);
    if let Some((dir_x, dir_y)) = player_dir {
        engine.set_player_dir(dir_x, dir_y);
    }
    engine.state_mut().rng = rng;
    engine.state_mut().set_message_flags(message_flags);
    engine.state_mut().set_tile_0_0(tile_0_0);
    *world_path = Some(path.to_path_buf());
    let name = world_name(engine);
    menu.set_world(Some(path), name, engine.info().current_board);
    if world_load_fill {
        // `GameWorldLoad` fills the board after `WorldLoad` succeeds
        // (`SRC/GAME.PAS:867`). The following board change/entry redraws it.
        engine.record_world_load_fill();
    }
    if begin_play {
        engine.begin_play();
    }
    // A `W` load does not randomize here: the following `enter_monitor` runs
    // the single `GamePlayLoop` entry draw (`SRC/GAME.PAS:1515`). The
    // restore caller adds its own single draw after carrying the session RNG.
}

pub(super) fn start_play(
    engine: &mut Engine,
    flow: &mut GameFlow,
    menu: &TitleMenu,
    screen: &mut Screen,
    world_path: Option<&Path>,
) {
    // `SoundEnabled` and `SavedGameFileName` are reference process globals
    // (`SOUNDS.PAS:348`, `ZZT.PAS:168`), so keep them when the menu starts or
    // restores another game (ADR 0064).
    let sound_enabled = flow.sound_enabled();
    let saved_game_name = flow.saved_game_name().to_string();
    *flow = GameFlow::new(world_path, menu.world_name(), engine.info().score);
    flow.set_sound_enabled(sound_enabled);
    flow.set_saved_game_name(saved_game_name);
    // `TickTimeDuration := TickSpeed * 2` hundredths (`GAME.PAS:1511`).
    engine.set_tick_speed(menu.speed());
    flow.begin_paused();
    engine.begin_paused();
    *screen = Screen::Play;
}

/// Resumes the stat cycle that a text window interrupted, using the window's
/// `WindowOrigin` so Shift+dir closes behave identically to DOS
/// (`SRC/TXTWIND.PAS:287-291, 362`, `SRC/ELEMENTS.PAS:1387-1405`,
/// `SRC/GAME.PAS:1539-1567`, ADR 0068).
pub(super) fn resume_after_text_window(
    engine: &mut Engine,
    flow: &mut GameFlow,
    menu: &mut TitleMenu,
    screen: &mut Screen,
    last_direction: &mut Option<(i16, i16)>,
    ui: &mut PlayUi,
) -> Result<(), EngineError> {
    use crate::engine::WindowOrigin;

    // `TextWindowDrawClose` restores the rows saved at open before
    // `TextWindowSelect` returns (`SRC/TXTWIND.PAS:129-145`), so the restored
    // board is in place before the interrupted cycle's remaining draws apply.
    ui.sync_text_window(engine);
    if engine.text_window().is_some() {
        return Ok(());
    }
    let origin = engine.take_window_origin();
    let close_delta = engine.take_window_close_delta();
    let touch_pending = engine.take_touch_window_pending();

    // Handle context-aware post-close actions.
    match origin {
        Some(WindowOrigin::StatZeroScrollTouch) => {
            if let Some((dx, dy)) = close_delta {
                // Drain any hyperlink sound first so `SoundEnabled and not
                // SoundIsPlaying` accurately gates the 110 Hz blip.
                ui.drain(engine);
                if flow.sound_enabled() && !ui.audio.is_playing() {
                    ui.audio.play_blip();
                }
                // `ElementPlayerTick` checks `Walkable` only (NO second
                // `TouchProc`, `SRC/ELEMENTS.PAS:1396-1400`).
                engine.post_touch_walk_player(dx, dy);
                let (dir_x, dir_y) = engine.player_dir().or(*last_direction).unwrap_or((0, 0));
                engine.set_tick_input(TickInput {
                    delta_x: dx,
                    delta_y: dy,
                    shoot: true,
                    direction_x: dir_x,
                    direction_y: dir_y,
                    key: None,
                });
            }
        }
        Some(WindowOrigin::PausedScrollTouch) => {
            // Paused branch (`SRC/GAME.PAS:1539-1567`): on Shift+dir,
            // check `Walkable` only, move stat 0, and unpause without running
            // `ElementPlayerTick` or the 110 Hz blip.
            if let Some((dx, dy)) = close_delta
                && engine.post_touch_walk_player(dx, dy)
            {
                flow.note_move_result(true);
                engine.unpause();
            }
            ui.drain(engine);
            if !flow.sound_enabled() {
                ui.sound.clear(&mut ui.audio);
                ui.audio.clear();
            }
            return Ok(());
        }
        Some(WindowOrigin::ObjectOrClone { .. }) | Some(WindowOrigin::Monitor) | None => {
            // Never call `move_player` for an object, clone, or title/monitor
            // window; still feed the closing Shift+dir into the
            // resumed cycle's `TickInput` for later player clones in play.
            if *screen == Screen::Play
                && let Some((dx, dy)) = close_delta
            {
                let (dir_x, dir_y) = engine.player_dir().or(*last_direction).unwrap_or((0, 0));
                engine.set_tick_input(TickInput {
                    delta_x: dx,
                    delta_y: dy,
                    shoot: true,
                    direction_x: dir_x,
                    direction_y: dir_y,
                    key: None,
                });
            }
        }
        Some(WindowOrigin::BoardEdgeScroll {
            old_board,
            from_paused,
            ..
        }) => {
            // `finalize_pending_window_actions` already removed the scroll on
            // the neighbor board and either entered the neighbor board (zeroing
            // `deltaX/deltaY`, `SRC/ELEMENTS.PAS:1251-1252`) or reverted to
            // `old_board` (`:1255`). Only a revert keeps the closing
            // Shift+dir delta alive for `ElementPlayerTick` / paused unpause.
            let reverted = engine.info().current_board == old_board as i16;
            if from_paused {
                if reverted
                    && let Some((dx, dy)) = close_delta
                    && engine.post_touch_walk_player(dx, dy)
                {
                    flow.note_move_result(true);
                    engine.unpause();
                }
                ui.drain(engine);
                if !flow.sound_enabled() {
                    ui.sound.clear(&mut ui.audio);
                    ui.audio.clear();
                }
                return Ok(());
            }
            if reverted && let Some((dx, dy)) = close_delta {
                ui.drain(engine);
                if flow.sound_enabled() && !ui.audio.is_playing() {
                    ui.audio.play_blip();
                }
                engine.post_touch_walk_player(dx, dy);
                let (dir_x, dir_y) = engine.player_dir().or(*last_direction).unwrap_or((0, 0));
                engine.set_tick_input(TickInput {
                    delta_x: dx,
                    delta_y: dy,
                    shoot: true,
                    direction_x: dir_x,
                    direction_y: dir_y,
                    key: None,
                });
            }
        }
    }

    if !engine.cycle_resume_pending() && !touch_pending {
        if *screen == Screen::Menu {
            drain_monitor_cues(ui, engine, flow.sound_enabled());
        } else {
            ui.drain(engine);
            if !flow.sound_enabled() {
                ui.sound.clear(&mut ui.audio);
                ui.audio.clear();
            }
        }
        return Ok(());
    }

    if *screen == Screen::Menu {
        engine.tick_monitor()?;
        let _ = engine.take_monitor_exit_requested();
        drain_monitor_cues(ui, engine, flow.sound_enabled());
    } else {
        engine.tick_with_board_time(0)?;
        finish_post_tick(engine, flow, menu, screen, ui, last_direction);
    }
    Ok(())
}

/// Mirrors `TextWindowDrawClose` -> `TextWindowFree` -> deferred post-window
/// actions (`replaceStat`, scroll removal, object step, board-edge entry)
/// (`SRC/TXTWIND.PAS:129-145`, `SRC/OOP.PAS:844-860`,
/// `SRC/ELEMENTS.PAS:936-945`, `1035-1039`). Restoring the saved board before
/// `close_text_window` ensures deferred draws (`#DIE`, `#BECOME`, scroll
/// removal, etc.) land on the restored screen instead of being dropped while
/// the window snapshot is still active.
fn close_text_window_and_drain(engine: &mut Engine, ui: &mut PlayUi) {
    ui.restore_text_window_board();
    engine.close_text_window();
    ui.drain(engine);
    ui.sync_text_window(engine);
}

pub(super) fn handle_text_window_key(
    key: KeyEvent,
    engine: &mut Engine,
    flow: &GameFlow,
    menu: &TitleMenu,
    screen: Screen,
    ui: &mut PlayUi,
) {
    match key.code {
        KeyCode::Esc => close_text_window_and_drain(engine, ui),
        // `InputUpdate` maps keypad `8`/`2` to the same vertical delta as the
        // arrow keys (`SRC/INPUT.PAS:218-233`). `TextWindowSelect` applies the
        // delta first, then exits on `InputShiftPressed`, leaving the vertical
        // delta live for the caller (`SRC/TXTWIND.PAS:288-291`, `362`).
        KeyCode::Up | KeyCode::Char('8') => {
            engine.text_window_move(-1);
            if input::is_text_window_shift_move(key) {
                close_text_window_and_drain(engine, ui);
                if engine.text_window().is_none() {
                    engine.set_window_close_delta(0, -1);
                }
            }
        }
        KeyCode::Down | KeyCode::Char('2') => {
            engine.text_window_move(1);
            if input::is_text_window_shift_move(key) {
                close_text_window_and_drain(engine, ui);
                if engine.text_window().is_none() {
                    engine.set_window_close_delta(0, 1);
                }
            }
        }
        KeyCode::PageUp => engine.text_window_page(-1, 14),
        KeyCode::PageDown => engine.text_window_page(1, 14),
        // `TextWindowSelect` accepts on Enter or Shift+Left/Right
        // (`SRC/TXTWIND.PAS:291`, `362`; `INPUT.PAS:239-242`); Shift+Up/Down
        // moves and then exits in the Up/Down arms above (`TXTWIND.PAS:288-290`).
        _ if input::is_text_window_accept(key) => {
            let accept_move = input::movement_for_key(key.code);
            let link = engine.text_window().and_then(|window| window.link());
            match link {
                Some(crate::engine::TextWindowLink::Send(label)) => {
                    // `TextWindowDrawClose`/`Free` happen inside the send path so
                    // a successful self-send can `goto StartParsing` immediately
                    // (`SRC/OOP.PAS:843-849`). The reference restores the saved
                    // screen in `TextWindowDrawClose` before `OopSend`, so the
                    // label's draws land on the restored board.
                    ui.restore_text_window_board();
                    engine.send_text_window_link(&label);
                    ui.drain(engine);
                    // A label that opens a new window saves the restored board
                    // (`TextWindowDrawOpen`, `SRC/TXTWIND.PAS:114`).
                    ui.sync_text_window(engine);
                }
                Some(crate::engine::TextWindowLink::File { name, allow_dat }) => {
                    match flow.load_linked_file(&name, allow_dat) {
                        Some((lines, filename)) => {
                            engine.text_window_set_file(lines, filename);
                            // `TextWindowOpenFile` replaces the viewer contents
                            // in place; it does not run `TextWindowDrawClose`/
                            // `DrawOpen` (`SRC/TXTWIND.PAS:300-312`).
                            match screen {
                                Screen::Menu => menu.text_animator.borrow_mut().replace_in_place(),
                                Screen::Play => flow.text_animator.borrow_mut().replace_in_place(),
                            }
                        }
                        None => close_text_window_and_drain(engine, ui),
                    }
                }
                None => close_text_window_and_drain(engine, ui),
            }
            if engine.text_window().is_none()
                && let Some((delta_x, delta_y)) = accept_move
            {
                // Record the closing Shift+dir delta; `resume_after_text_window`
                // dispatches it according to `WindowOrigin`.
                engine.set_window_close_delta(delta_x, delta_y);
            }
        }
        _ => {}
    }
    ui.drain(engine);
}

/// Advances one differential-trace tick using the same unified Stage A ->
/// Stage B/C -> Stage D / modal-yield / `WindowOrigin` text-window resume state
/// machine as the live TUI (`SRC/GAME.PAS:1518-1592`,
/// `SRC/ELEMENTS.PAS:1315-1496`, ADR 0068).
#[doc(hidden)]
pub fn step_trace_tick(
    engine: &mut Engine,
    flow: &mut GameFlow,
    last_direction: &mut Option<(i16, i16)>,
    keys: &[KeyEvent],
    board_screen: &mut ScreenBuffer,
    text_window_board: &mut Option<BoardSnapshot>,
) -> Result<(), EngineError> {
    step_play_tick(
        engine,
        flow,
        last_direction,
        keys,
        board_screen,
        text_window_board,
        true,
    )
}

/// Same as [`step_trace_tick`], but leaves deferred post-window actions (such
/// as `ElementScrollTouch`'s `RemoveStat` after `TextWindowSelect`) pending
/// while the window is open, matching genuine `ZZT.EXE` 3.2.
#[doc(hidden)]
pub fn step_dos_tick(
    engine: &mut Engine,
    flow: &mut GameFlow,
    last_direction: &mut Option<(i16, i16)>,
    keys: &[KeyEvent],
    board_screen: &mut ScreenBuffer,
    text_window_board: &mut Option<BoardSnapshot>,
) -> Result<(), EngineError> {
    step_play_tick(
        engine,
        flow,
        last_direction,
        keys,
        board_screen,
        text_window_board,
        false,
    )
}

fn step_play_tick(
    engine: &mut Engine,
    flow: &mut GameFlow,
    last_direction: &mut Option<(i16, i16)>,
    keys: &[KeyEvent],
    board_screen: &mut ScreenBuffer,
    text_window_board: &mut Option<BoardSnapshot>,
    complete_blocked_oop: bool,
) -> Result<(), EngineError> {
    use crate::engine::WindowOrigin;

    // Drive the live `PlayUi` screen/drain/text-window path directly so trace
    // replay exercises the same glue code as interactive play instead of a
    // shadow copy.
    let mut ui = PlayUi::from_screen(std::mem::take(board_screen), text_window_board.take());
    let menu = TitleMenu::new(None, "", 0);

    if engine.is_game_over() {
        flow.note_game_over(engine.info().score);
    } else {
        flow.note_revived();
    }

    let mut stage_a_ran = false;
    let mut player_ticks = false;
    let mut just_paused = false;
    let mut modal_resumed = false;

    for &key in keys {
        if engine.text_window().is_some() {
            handle_text_window_key(key, engine, flow, &menu, Screen::Play, &mut ui);
            if engine.text_window().is_none() {
                let origin = engine.take_window_origin();
                let close_delta = engine.take_window_close_delta();
                let _ = engine.take_touch_window_pending();
                match origin {
                    Some(WindowOrigin::StatZeroScrollTouch) => {
                        if let Some((dx, dy)) = close_delta {
                            engine.post_touch_walk_player(dx, dy);
                            let (dir_x, dir_y) =
                                engine.player_dir().or(*last_direction).unwrap_or((0, 0));
                            engine.set_tick_input(TickInput {
                                delta_x: dx,
                                delta_y: dy,
                                shoot: true,
                                direction_x: dir_x,
                                direction_y: dir_y,
                                key: None,
                            });
                        }
                    }
                    Some(WindowOrigin::PausedScrollTouch) => {
                        if let Some((dx, dy)) = close_delta
                            && engine.post_touch_walk_player(dx, dy)
                        {
                            flow.note_move_result(true);
                            engine.unpause();
                        }
                    }
                    Some(WindowOrigin::ObjectOrClone { .. })
                    | Some(WindowOrigin::Monitor)
                    | None => {
                        if let Some((dx, dy)) = close_delta {
                            let (dir_x, dir_y) =
                                engine.player_dir().or(*last_direction).unwrap_or((0, 0));
                            engine.set_tick_input(TickInput {
                                delta_x: dx,
                                delta_y: dy,
                                shoot: true,
                                direction_x: dir_x,
                                direction_y: dir_y,
                                key: None,
                            });
                        }
                    }
                    Some(WindowOrigin::BoardEdgeScroll {
                        old_board,
                        from_paused,
                        ..
                    }) => {
                        let reverted = engine.info().current_board == old_board as i16;
                        if reverted && let Some((dx, dy)) = close_delta {
                            if from_paused {
                                if engine.post_touch_walk_player(dx, dy) {
                                    flow.note_move_result(true);
                                    engine.unpause();
                                }
                            } else {
                                engine.post_touch_walk_player(dx, dy);
                                let (dir_x, dir_y) =
                                    engine.player_dir().or(*last_direction).unwrap_or((0, 0));
                                engine.set_tick_input(TickInput {
                                    delta_x: dx,
                                    delta_y: dy,
                                    shoot: true,
                                    direction_x: dir_x,
                                    direction_y: dir_y,
                                    key: None,
                                });
                            }
                        }
                    }
                }
            }
        } else if flow.tick_allowed() {
            if !stage_a_ran {
                player_ticks = engine.begin_stat_zero_stage_a();
                stage_a_ran = true;
            }
            let _ = apply_play_key(engine, flow, last_direction, key);
            if flow.mode() == Mode::Paused {
                just_paused = true;
            } else if is_stage_c_modal(flow.mode()) {
                engine.park_for_modal(player_ticks);
            }
        } else {
            let _ = apply_play_key(engine, flow, last_direction, key);
            if flow.tick_allowed() && engine.has_modal_resume() {
                engine.resume_after_modal(0)?;
                modal_resumed = true;
                if engine.take_reentered() || engine.take_passage_paused() {
                    flow.begin_paused();
                }
                *last_direction = engine.player_dir();
                let _ = engine.take_monitor_exit_requested();
                let _ = engine.take_player_key_requests();
            }
        }
    }

    // The Free Pascal oracle's instrumented `TextWindowSelect` returns
    // immediately and keeps the window active, so complete deferred
    // scroll/step actions only when requested by `step_trace_tick`.
    if complete_blocked_oop && engine.text_window().is_some() {
        engine.complete_blocked_oop_pass();
    }
    ui.drain(engine);
    ui.sync_text_window(engine);

    if engine.text_window().is_none()
        && !engine.has_modal_resume()
        && !modal_resumed
        && (flow.tick_allowed() || just_paused)
    {
        engine.tick()?;
        if engine.take_reentered() || engine.take_passage_paused() {
            flow.begin_paused();
        }
        *last_direction = engine.player_dir();
        let _ = engine.take_monitor_exit_requested();
        let _ = engine.take_player_key_requests();
    }
    if complete_blocked_oop && engine.text_window().is_some() {
        engine.complete_blocked_oop_pass();
    }
    ui.drain(engine);
    ui.sync_text_window(engine);
    let (next_screen, next_snapshot) = ui.into_screen();
    *board_screen = next_screen;
    *text_window_board = next_snapshot;
    Ok(())
}

/// Applies the engine-side effect of a play-mode key. The terminal frontend
/// and the differential trace replay share this mapping so key handling cannot
/// drift. `EndGame` is returned to the caller because it needs the menu/screen;
/// `Save` is handled here through the flow's save path.
#[doc(hidden)]
pub fn apply_play_key(
    engine: &mut Engine,
    flow: &mut GameFlow,
    last_direction: &mut Option<(i16, i16)>,
    key: KeyEvent,
) -> FlowAction {
    let was_playing = flow.mode() == Mode::Playing;
    let was_paused = flow.mode() == Mode::Paused;
    let was_game_over = flow.mode() == Mode::GameOver;
    let was_end_game_prompt = flow.mode() == Mode::EndGamePrompt;
    let was_save_prompt = flow.mode() == Mode::SavePrompt;
    let was_debug_prompt = flow.mode() == Mode::DebugPrompt;
    // `PlayerDirX/Y` is the reference process global (`SRC/GAMEVARS.PAS:151`);
    // the TUI keeps only a mirror. Prefer the engine's value so Space and the
    // paused branch see a clone-written direction from the last cycle. A caller
    // may pass a direction before the engine has one (tests and the first
    // cycle); the input seed below installs it.
    if let Some(direction) = engine.player_dir() {
        *last_direction = Some(direction);
    }
    // `GamePlayLoop` ticks stat 0 only on its Cycle (`SRC/GAME.PAS:1570-1573`),
    // in both live play and zero-health unpaused play. On a
    // gated-out cycle the key is consumed by `InputUpdate` but stat 0 does
    // nothing. The paused branch and modal prompts are outside the tick.
    let stat_zero_gated = (was_playing || was_game_over) && !engine.player_ticks_next_cycle();
    // `InputUpdate` maps only the key byte (`SRC/INPUT.PAS:217-234`): Ctrl+S is
    // `#19` and Alt+letter is an extended key, so neither is the letter command
    // in play, a modal prompt, or the paused branch. `TextWindowSelect` handles
    // `Alt-P` in the help/order file viewer (`SRC/TXTWIND.PAS:340-341`).
    let alt_print = input::is_text_window_print_key(key) && flow.mode() == Mode::HelpWindow;
    let ignore_modified_char = input::is_control_or_alt_char(key) && !alt_print;
    let action = if stat_zero_gated || ignore_modified_char {
        FlowAction::None
    } else {
        flow.handle_key(key, *last_direction)
    };
    // The reference prompts are overlays; their open and post-key row clears
    // are base-screen writes. `SidebarPromptYesNo` clears rows 3-5 at open
    // (`SRC/GAME.PAS:611-629`, `613-615`) and row 5 after the key (`627`);
    // `SidebarPromptString` clears rows 3-5 both at open and after the key
    // (`631-644`, `633-635`, `641-643`); `GameDebugPrompt` clears rows 4-5 at
    // open and after the command (`1354-1409`, `1361-1362`, `1406-1408`).
    if !was_end_game_prompt && flow.mode() == Mode::EndGamePrompt {
        engine.open_sidebar_yes_no_prompt();
    }
    if !was_save_prompt && flow.mode() == Mode::SavePrompt {
        engine.open_sidebar_string_prompt();
    }
    if !was_debug_prompt && flow.mode() == Mode::DebugPrompt {
        engine.open_sidebar_debug_prompt();
    }
    if was_end_game_prompt && (action == FlowAction::EndGame || flow.mode() != Mode::EndGamePrompt)
    {
        engine.close_sidebar_yes_no_prompt();
    }
    if was_save_prompt && (action == FlowAction::Save || flow.mode() != Mode::SavePrompt) {
        engine.close_sidebar_string_prompt();
    }
    if (was_game_over || was_paused)
        && (action == FlowAction::EndGame || flow.mode() == Mode::NameEntry)
    {
        // `GamePromptEndPlay` redraws the board border when the zero-health
        // play loop exits (`SRC/ELEMENTS.PAS:1302-1306`,
        // `SRC/GAME.PAS:401-414`), clearing the game-over message row. A modal
        // opened while dead blocks inside the tick in the reference, so it does
        // not clear the message.
        engine.clear_message();
    }
    // Build the one-shot input for the next stat loop. The engine only uses it
    // for stat-backed `E_PLAYER`/`E_MONITOR` ticks; stat 0 stays on the TUI
    // path (`SRC/GAME.PAS:1570-1577`, ADR 0036).
    let key_byte = input::key_byte(key);
    // `ElementPlayerTick` mutates the global `InputKeyPressed` in its key
    // `case` (`SRC/ELEMENTS.PAS:1407-1456`): `B` rewrites it to Space
    // (`1441-1446`) and `?` clears it (`1453-1456`); `GamePromptEndPlay`
    // clears it too (`1302-1313`), and a closed help/save window consumes it.
    // The port treats every modal as one-shot, so the clones that tick later in
    // this cycle see the rewritten key instead of reopening the modal. A
    // gated-out stat 0 does not run the key `case`, so the rewrite does not
    // happen.
    let mut tick_input = TickInput {
        key: if stat_zero_gated {
            key_byte
        } else {
            key_byte.and_then(reference_key_after_player_case)
        },
        ..TickInput::default()
    };
    if stat_zero_gated {
        // `InputUpdate` still sets `InputDeltaX/Y` and `InputShiftPressed`, so
        // later player clones in the cycle see the movement. Stat 0 never writes
        // `PlayerDirX/Y` on a gated-out cycle.
        if let Some((delta_x, delta_y)) = input::movement_for_key(key.code) {
            tick_input.delta_x = delta_x;
            tick_input.delta_y = delta_y;
            tick_input.shoot = key.modifiers.contains(KeyModifiers::SHIFT);
        }
        if let Some((dir_x, dir_y)) = *last_direction {
            tick_input.direction_x = dir_x;
            tick_input.direction_y = dir_y;
        }
    } else {
        match &action {
            FlowAction::Move(delta_x, delta_y) => {
                tick_input.delta_x = *delta_x;
                tick_input.delta_y = *delta_y;
                if was_paused {
                    // The reference paused branch does its own touch/move and never
                    // runs `ElementPlayerTick` (`SRC/GAME.PAS:1544-1567`), so
                    // `PlayerDirX/Y` is unchanged by an unpause move. Keep the
                    // current direction so the engine seed does not clear it.
                    if let Some((dir_x, dir_y)) = *last_direction {
                        tick_input.direction_x = dir_x;
                        tick_input.direction_y = dir_y;
                    }
                } else {
                    tick_input.direction_x = *delta_x;
                    tick_input.direction_y = *delta_y;
                }
            }
            FlowAction::ShootDir(delta_x, delta_y) => {
                tick_input.shoot = true;
                tick_input.delta_x = *delta_x;
                tick_input.delta_y = *delta_y;
                tick_input.direction_x = *delta_x;
                tick_input.direction_y = *delta_y;
            }
            FlowAction::Shoot => {
                tick_input.shoot = true;
                if let Some((delta_x, delta_y)) = *last_direction {
                    tick_input.direction_x = delta_x;
                    tick_input.direction_y = delta_y;
                }
            }
            _ => {
                if let Some((delta_x, delta_y)) = *last_direction {
                    tick_input.direction_x = delta_x;
                    tick_input.direction_y = delta_y;
                }
            }
        }
    }
    engine.set_tick_input(tick_input);
    if stat_zero_gated {
        return FlowAction::None;
    }
    match &action {
        FlowAction::Move(delta_x, delta_y) => {
            if !was_paused {
                // `ElementPlayerTick` writes `PlayerDirX/Y` in its movement
                // branch (`SRC/ELEMENTS.PAS:1388-1389`). The paused branch does
                // not (`SRC/GAME.PAS:1544-1567`).
                *last_direction = Some((*delta_x, *delta_y));
            }
            // `ElementPlayerTick` calls the direct `Sound(110)`/`NoSound` blip
            // after the touch proc and only when the delta survived the touch
            // (`SRC/ELEMENTS.PAS:1393-1403`); `handle_play_key` plays it once
            // the touch/effect sounds have been drained.
            let moved = engine.move_player(*delta_x, *delta_y) == PlayerMove::Moved;
            let touch_cancelled = engine.state().move_cancelled_by_touch();
            let actually_moved = moved && !touch_cancelled;
            if touch_cancelled {
                // The touch proc zeroed the reference's global `InputDeltaX/Y`;
                // player clones in this cycle must not see the original delta.
                engine.cancel_tick_delta();
            }
            flow.note_move_result(actually_moved);
            if engine.state_mut().take_reentered() && !was_paused {
                // `DamageStat(0)` pauses after a `ReenterWhenZapped` teleport
                // (`GAME.PAS:1192`). A move already in the paused branch does
                // its touch/move/unpause in the same iteration
                // (`GAME.PAS:1544-1567`), so it must not be paused again.
                engine.set_paused(true);
                flow.begin_paused();
            }
            if engine.state_mut().take_passage_paused() {
                // `BoardPassageTeleport` sets `GamePaused := true`
                // (`GAME.PAS:1348`).
                engine.set_paused(true);
                flow.begin_paused();
            }
        }
        FlowAction::Shoot => {
            if let Some((delta_x, delta_y)) = *last_direction {
                engine.shoot_player(delta_x, delta_y);
            }
        }
        FlowAction::ShootDir(delta_x, delta_y) => {
            // `ElementPlayerTick` updates `PlayerDirX/Y` before shooting
            // (`SRC/ELEMENTS.PAS:1351-1355`), so a failed shot still sets the
            // direction used by a later Space press.
            *last_direction = Some((*delta_x, *delta_y));
            engine.shoot_player(*delta_x, *delta_y);
        }
        FlowAction::Torch => {
            engine.use_torch();
        }
        FlowAction::Save => {
            let result = match flow.save_path() {
                Some(path) => engine
                    .save_game(&path)
                    .map_err(|error| format!("Could not save game: {error}")),
                None => Err("No world file to save beside".to_string()),
            };
            flow.note_save_result(result);
        }
        FlowAction::Debug(command) => {
            // `GameDebugPrompt` (`GAME.PAS:1354-1409`) applies the command to
            // the live engine; it has no display message of its own.
            engine.debug_command(command);
        }
        FlowAction::ToggleSound => {
            // `B` clears the reference sound queue and refreshes the sidebar
            // (`ELEMENTS.PAS:1441-1446`).
            engine.state_mut().sounds.clear();
            engine.set_sound_enabled(flow.sound_enabled());
            engine.state_mut().record_sidebar();
        }
        FlowAction::EndGame | FlowAction::None => {}
    }
    if was_playing && flow.mode() == Mode::Paused {
        // `P` sets `GamePaused := true` inside `ElementPlayerTick` Stage C
        // (`SRC/ELEMENTS.PAS:1437-1440`): stat 0 finishes Stage D and
        // stops before stat 1.
        engine.set_paused(true);
    }
    if was_paused && flow.tick_allowed() {
        // The reference unpause sets `CurrentTick := Random(100)`,
        // `CurrentStatTicked := Board.StatCount + 1`, and `World.Info.IsSave :=
        // true` (`SRC/GAME.PAS:1563-1567`), so the unpausing input is not
        // delivered to stat-backed clones in that cycle and the title menu
        // reloads the `.ZZT` instead of resuming the live game (DIV-104).
        engine.unpause();
    }
    action
}

pub(super) fn handle_play_key(
    key: KeyEvent,
    engine: &mut Engine,
    flow: &mut GameFlow,
    menu: &mut TitleMenu,
    screen: &mut Screen,
    ui: &mut PlayUi,
    last_direction: &mut Option<(i16, i16)>,
) {
    let was_playing = flow.mode() == Mode::Playing;
    let was_name_entry = flow.mode() == Mode::NameEntry;
    // `ElementPlayerTick` checks health at the top, before the touch proc
    // (`SRC/ELEMENTS.PAS:1340`), so use the pre-move value for the blip gate.
    let health_before = engine.info().health;
    let action = apply_play_key(engine, flow, last_direction, key);
    if !was_name_entry && flow.mode() == Mode::NameEntry {
        // `GamePlayLoop` calls `SoundClearQueue` BEFORE `HighScoresAdd`
        // (`SRC/GAME.PAS:1594-1599`), silencing the death jingle on
        // entry to `Mode::NameEntry`.
        ui.clear();
        engine.state_mut().sounds.clear();
    }
    match &action {
        FlowAction::EndGame => {
            engine.enter_monitor();
            menu.reload_high_scores();
            menu.return_to_monitor();
            // `HighScoresSave` reports a write failure through `DisplayIOError`
            // (`SRC/EDITOR.PAS:957-970`, `SRC/GAME.PAS:652-680`). The port
            // surfaces it as the menu's one-line notice (DIV-228).
            if flow.take_save_error().is_some() {
                menu.show_io_error();
            }
            *screen = Screen::Menu;
            *last_direction = None;
            ui.clear();
            ui.rebuild_screen(engine, *screen, menu, flow.sound_enabled());
            // The menu keeps its world path and return board: the reference
            // `ReturnBoardId` is set when the world is loaded (`GAME.PAS:1631`).
        }
        FlowAction::ToggleSound => {
            // `B` toggles `SoundEnabled` immediately and clears the sound queue
            // (`SRC/ELEMENTS.PAS:1441-1446`) so same-tick cues after
            // OFF -> ON survive.
            ui.audio.set_enabled(flow.sound_enabled());
            ui.sound.clear(&mut ui.audio);
            ui.audio.clear();
            ui.drain(engine);
        }
        FlowAction::Move(_, _) => {
            ui.drain(engine);
            // Reference: after the touch proc, `ElementPlayerTick` calls
            // `Sound(110)` when `SoundEnabled and not SoundIsPlaying`
            // (`SRC/ELEMENTS.PAS:1393-1403`). It fires for walkable and blocked
            // moves, but not for a touch that cleared the delta (scroll,
            // passage, transporter, board edge) and not in the paused branch.
            if was_playing
                && health_before > 0
                && !engine.state().move_cancelled_by_touch()
                && engine.text_window().is_none()
                && flow.sound_enabled()
                && !ui.audio.is_playing()
            {
                ui.audio.play_blip();
            }
        }
        FlowAction::ShootDir(_, _) | FlowAction::Torch | FlowAction::Debug(_) => {
            ui.drain(engine);
        }
        FlowAction::Shoot => {
            // The original frontend only drained after a shot when a last
            // direction existed (`handle_play_key`'s `if let Some`).
            if last_direction.is_some() {
                ui.drain(engine);
            }
        }
        FlowAction::Save | FlowAction::None => {
            // A closed sidebar prompt records its base-screen row clears in
            // `apply_play_key`; apply them now so the buffer sees the
            // post-close screen before the next frame (ADR 0062).
            ui.drain(engine);
        }
    }
}

/// Applies the direct `Sound(110)` movement blips requested by stat-backed
/// `E_PLAYER` clones (`SRC/ELEMENTS.PAS:1393-1403`). The engine already drops a
/// request when a queued sound was staged earlier in the cycle (`SoundIsPlaying`,
/// `SRC/SOUNDS.PAS:60-79`); the play loop applies the `SoundEnabled` and
/// live-audio-idle gates, like the stat-0 blip.
pub(super) fn apply_clone_movement_blips(engine: &mut Engine, flow: &GameFlow, ui: &mut PlayUi) {
    let blips = engine.take_movement_blips();
    if blips == 0 || !flow.sound_enabled() || ui.audio.is_playing() {
        return;
    }
    for _ in 0..blips {
        ui.audio.play_blip();
    }
}

/// Applies one-shot key actions requested by stat-backed `E_PLAYER` clones
/// (`SRC/ELEMENTS.PAS:1407-1456`). The reference blocks inside the clone's tick
/// for the modal branches; the port opens the same TUI modal after the cycle,
/// matching the one-shot model used for stat 0's keys.
pub(super) fn apply_player_key_requests(
    engine: &mut Engine,
    flow: &mut GameFlow,
    menu: &mut TitleMenu,
    screen: &mut Screen,
    last_direction: &mut Option<(i16, i16)>,
    ui: &mut PlayUi,
) {
    for request in engine.take_player_key_requests() {
        match request {
            PlayerKeyRequest::EndPlay => {
                if engine.is_game_over() {
                    // `GamePromptEndPlay` exits immediately at zero health
                    // (`SRC/ELEMENTS.PAS:1302-1306`), running
                    // `SoundClearQueue` + `HighScoresAdd`.
                    exit_play_from_engine(engine, flow, menu, screen, last_direction, ui);
                    return;
                }
                flow.request_end_play();
                if flow.mode() == Mode::EndGamePrompt {
                    // `SidebarPromptYesNo` clears rows 3-5 at open
                    // (`SRC/GAME.PAS:611-629`, `613-615`).
                    engine.open_sidebar_yes_no_prompt();
                }
            }
            PlayerKeyRequest::Save => {
                flow.open_save_prompt();
                // `SidebarPromptString` clears rows 3-5 at open
                // (`SRC/GAME.PAS:631-644`, `633-635`).
                engine.open_sidebar_string_prompt();
            }
            PlayerKeyRequest::Pause => flow.begin_paused(),
            PlayerKeyRequest::ToggleSound => {
                // `B` toggles `SoundEnabled` and clears the queue
                // (`SRC/ELEMENTS.PAS:1441-1446`); apply `set_enabled`
                // immediately before any further drain.
                flow.toggle_sound();
                engine.set_sound_enabled(flow.sound_enabled());
                ui.audio.set_enabled(flow.sound_enabled());
                // The reference `B` branch refreshes the sidebar after toggling
                // (`SRC/ELEMENTS.PAS:1441-1446`).
                engine.state_mut().record_sidebar();
                ui.sound.clear(&mut ui.audio);
                ui.audio.clear();
            }
            PlayerKeyRequest::Help(file) => flow.open_help(file.into()),
            PlayerKeyRequest::DebugPrompt => {
                flow.open_debug_prompt();
                // `GameDebugPrompt` clears rows 4-5 at open
                // (`SRC/GAME.PAS:1354-1409`, `1361-1362`).
                engine.open_sidebar_debug_prompt();
            }
        }
    }
}
