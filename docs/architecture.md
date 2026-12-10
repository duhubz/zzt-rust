# Architecture

## Purpose
zzt-port lets players run ZZT worlds on modern operating systems without DOS.
It aims for behavioral and file-format compatibility with the original engine so
existing `.ZZT` worlds, boards, and ZZT-OOP programs keep working. The port runs
as a native EGA graphical window by default (with `--tui` retaining classic
terminal mode) on Windows, macOS, and Linux.

## Context
The project reads and writes `.ZZT` world files (a DOS-era binary format) and
runs natively on desktop or in a terminal, with a browser build for WebAssembly.
There are no external services or data stores; inputs include world files,
keyboard input, and optional game controllers, while outputs include the EGA
framebuffer / terminal display and optional audio.
The original ZZT source was lost, so the behavioral reference is The Reconstruction
of ZZT (ZZT 3.2, byte-identical to the original executable), vendored read-only
under `reference/`.

## Components
- `engine` (`src/engine/`) — game loop, player state, board transitions, stats, inventory, element behavior, and runtime-state save/restore (`.SAV`), organized into `mod.rs` (`Engine` and main stat-tick cycle), `state.rs` (`EngineState`, `Rng`, screen recording, and board/stat mutation), `combat.rs` (pushing, transporters, torch/energizer, damage, shooting, and tile touch), `ai.rs` (element AI ticks), `oop_host.rs` (`OopHost` adapter, scroll/object execution, and text-window continuations), `travel.rs` (board transitions, monitor mode, board-edge/passage travel, and save/load snapshots), `player.rs` (player movement, shooting, torch, debug commands, and player clones), `elements.rs`, `text_window.rs`, and `screen.rs`. `EngineState` owns the unified `GamePlayLoop` state machine (`paused`, `current_stat_ticked`, Stage A–D stat-0 ordering, `ModalResume`, `WindowOrigin`, and `sound_block_queueing`; ADR 0068), driven identically by `src/tui/cycle.rs` and `tests/harness/trace.rs`. `src/engine/screen.rs` holds the terminal-free draw-time cell appearance (`CellAppearance`/`ScreenEvent`/`board_cell`) and the shared `GameDrawSidebar`/`GameUpdateSidebar` sidebar layout (`play_sidebar_cells`) used by the draw log and the renderer; `EngineState` records board draws and full sidebar/message writes for the persistent base-screen buffer (ADR 0061/0062).
- `world` (`src/world/`) — `.ZZT` binary parser/writer, board model, tile and element definitions, stat removal/compaction, and human-readable JSON serialization (`src/world/json.rs`: `Serialize`/`Deserialize` on world types, `world_to_json`/`world_from_json`, named elements, lossless CP437 strings, line-oriented OOP arrays; ADR 0070). It retains every board's raw record and a per-board decode result, so a corrupt unvisited board does not reject the world and an unedited save writes the original bytes back (ADR 0065), while `World::clear_raw_board` invalidates the sidecar on any edit, clear, or import (`R14-M6`); `WorldInfo`/`BoardInfo` also keep the raw `Keys`/`IsSave`/`IsDark`/`ReenterWhenZapped` bytes (ADR 0067), and `serialize_board` normalizes shared-data links to the largest earlier sharer (`-1, -2`, `DIV-057`).
- `oop` (`src/oop/`) — ZZT-OOP tokenizer, parser, and interpreter for object programs.
- `sound` (`src/sound.rs`) — reference-faithful `#PLAY` parsing, priority-aware `SoundQueue` requests, and the independent PIT `Sequencer` (`SoundTimerHandler`) used by the callback and the bell fallback.
- `timing` (`src/timing.rs`) — the 18.2065 Hz PIT tick constant, the reference `TickTimeDuration` → PIT-tick game-cycle mapping, `TickTimeCounter`, the foreground `SoundHasTimeElapsed` timer shared by the play/monitor cycle, paused blink, and editor cursor (the process main loop owns the instance across the editor handoff, ADR 0054 amended), and `BoardClock`, the injectable DOS wall clock behind the board-time limit (ADR 0056).
- `audio` (`src/audio.rs`) — `cpal` square-wave pitch synthesis with a 4.5 kHz sample-rate-normalized one-pole RC speaker low-pass filter (ADR 0070), the callback-owned PIT sound sequencer with a 64-bit command ring and overflow mailbox (`A10-1..3`), verbatim `ZZT.EXE` 3.2 `Real48` frequency table and TP 5.5 drum RNG (`A10-5..6`), process-wide ALSA error silencing (`A10-4`), direct 110 Hz movement blip, pause/clear control, and terminal-bell fallback.
- `startup` (`src/startup.rs`) — `zzt.cfg` parsing, the default/configured startup world resolution, and the executable-relative `DEMO.ZZT` fallback for packaged installs (ADR 0074).
- `session` (`src/session.rs`) — the process-global `SessionState` carried across every TUI/editor handoff: `RandSeed`/`Rng`, tick speed, sound/debug flags, `audio_probe_failed` (`A10-8`), save names, message flags, player direction/glyph, editor stat settings, and the shared foreground `TickTimeCounter` (ADR 0064). It opens the editor on the live `World` and resumes the engine from the edited world without a disk read.
- `debug` (`src/debug.rs`) — shared parsing for the editor and in-game `?` debug prompts.
- `fsutil` (`src/fsutil.rs`) — shared atomic, symlink-safe file writes for editor and `.SAV` saves, case-insensitive asset lookup, and the executable-relative program data directories (ADR 0074).
- `textfile` (`src/textfile.rs`) — shared DOS text-file line handling (CRLF/LF/CR reads, CRLF writes) for editor `.HLP` files and in-game help windows.
- `zztdat` (`src/zztdat.rs`) — read-only `ZZT.DAT` resource parser and shared DAT-then-plain-file loader for in-game `.HLP`/`ABOUT.HLP`/`END*.MSG` resources.
- `exit_message` (`src/exit_message.rs`) — reference `END1.MSG`..`END4.MSG` selection, registered-version banner, and control-character-safe resource lines.
- `tui` (`src/tui/`) — terminal frontend organized into `mod.rs` (entry points, audio/UI state, and event loop), `cycle.rs` (play/monitor cycle stepping, key handling, text-window resume, and trace stepper), `draw.rs` (frame, modal, menu, and text-window rendering), plus domain submodules (`config.rs`, `game_flow.rs`, `held_keys.rs`, `high_scores.rs`, `input.rs`, `io_error.rs`, `loading.rs`, `menu.rs`, `render.rs`, `save_game.rs`, `text_window.rs`, `transition.rs`): title/monitor menu with world/saved-game pickers, 60x25 board rendering, 20-column status sidebar (including the `DEBUG` stat-capacity readout), HUD, input, text windows (including in-game `GAME.HLP`/`ORDER.HLP` with `!` hyperlinks, `ZZT.DAT` lookup, and `Alt-P` printing), game-over/pause flow, the `B` sound toggle with pitched `#PLAY`/element cues and a terminal-bell fallback, `.HI` high scores, and the `.SAV` save prompt. It enforces an 80x25 minimum with a centered overlay, freezes ticks/audio while too small, restores the cursor/raw mode/alternate screen on every exit path, and treats `Ctrl-C` as a clean quit (ADR 0029). `src/tui/config.rs` adds the `Game Configuration` screen (`--configure` at startup) with a live game-controller selector (`J` cycles connected controllers or `Off`, showing `None Available` when none are plugged in, with keyboard always active; ADR 0072), session-only color/monochrome selection, and the reference `VideoWriteTextBW80` grayscale mapping for the board, sidebar, messages, windows, and menu overlays (ADR 0030). Play, monitor, and editor sidebars use the reference `$11` blue background/border and per-segment attributes; movement is arrows plus keypad `8`/`4`/`6`/`2`; both `s`/`S` save; the editor follows the session video mode across a menu handoff (ADR 0031). `render::ScreenBuffer` is the persistent 80x25 base-screen buffer that stores draw-time appearances from an ordered screen-coordinate engine log; its rebuild initializes the board, 20-column sidebar, and message row, and the play/monitor base screen renders from it through `board_lines_from_screen` and `sidebar_lines_from_screen` (ADR 0061/0062). Text windows, sidebar prompts, `Pausing...`/`Saved`, the port-only monitor notice, configuration, too-small, paused blink, SGR blink, and the cursor stay overlays above the buffer; a text window saves the reference rows 3-21 x columns 5-54 at open and restores them at close before the interrupted cycle resumes, and a send hyperlink restores before its `OopSend`/`StartParsing` continuation. The monitor base screen is rebuilt only on a `GamePlayLoop` re-entry or a screen change so the recorded monitor-exit row-5 clear stays while a modal blocks the loop; the speed screen's editable slider rows 21-23 and marker are recorded on every key instead.
- `editor` (`src/editor/`) — world/board editor (`mod.rs`, `elements.rs`, `prompts.rs`, `render.rs`, `text.rs`, and `ui/{mod.rs, prompts.rs, modals.rs}`): board and tile painting, board metadata and management, stat/text editing, editor-only element metadata, `.BRD` board transfer, `.HLP` editing, the debug prompt, save/load, and a `--edit` frontend with color/monochrome rendering.
- `gui` (`src/gui/`), `gamepad` (`src/gamepad.rs`), & `frontend` (`src/frontend.rs`) — native graphical window frontend (`winit` + `softbuffer`) implementing `ratatui::backend::Backend` over the embedded 8x14 IBM EGA CP437 bitmap font (`640x350` logical framebuffer, matching ZZT's `INT 10h AX=$1201 BL=$30` EGA text mode), sharp-bilinear scaling, `4:3 CRT` / `Native (640x350)` aspect ratio modes, global `Alt+Enter` borderless fullscreen, moiré-free uniform horizontal CRT scanline filtering (`Off`/`Light`/`Strong`), native OS press/release input, simultaneous cross-platform joystick/gamepad input (`gilrs` for Windows WGI/XInput/DirectInput, Linux `evdev`, macOS `IOKit`, plus a Windows `--tui` dynamic XInput fallback and focus gating; ADR 0072), in-window exit message rendering, and unified switching with `--tui` terminal mode (ADR 0069).
- `prefs` (`src/prefs.rs`) — small atomic `key=value` user preferences file (`prefs.ini` in the platform config directory, `ZZT_PREFS_PATH` override) persisting graphical `fullscreen`, `aspect`, and `scanlines` settings independently of DOS `zzt.cfg` (ADR 0069).
- `web` (`src/web.rs`), `wasm/` (`wasm/src/lib.rs`), & `web/` — non-blocking, timestamp-driven HTML5/WebAssembly browser frontend compiling the core engine, 8×14 EGA `SoftwareRenderer`, CRT scanlines, and pull-based `audio::PcSpeakerSynth` to `wasm32-unknown-unknown` with `wasm-bindgen`, WebAudio `AudioWorklet` output, HTML5 Gamepad API support (ADR 0072), bundled `DEMO.ZZT`, drag-and-drop `.ZZT`/`.SAV`/`.JSON` loading, and `.SAV`/`.JSON` downloads (ADR 0071).
- `main` (`src/main.rs`) — CLI entry point that wires the world loader and display flags (`--tui`, `--fullscreen`, `--windowed`, `--aspect`, `--scanlines`) to the graphical or terminal frontend.

## Data flow
A `.ZZT` file is parsed into a world/board model. The parser retains every
board's raw record and a per-board decode result; the engine decodes only the
board it opens, and a corrupt unvisited board does not reject the world
(ADR 0065). Startup uses a title-only load: only board 0 is decoded, with
`IsSave = true` and `CurrentBoard = 0`, so title-board mutations do not leak
into play or saves; the first `P` reloads the full world. The engine runs the
game loop and interprets ZZT-OOP objects. For `.ZZT` paths the TUI opens on the
title/monitor menu (board 0 with the player tile replaced by `E_MONITOR`),
loads worlds or saved games through the menu, and renders the 60x25 board and
the 20-column status sidebar (an 80x25 terminal) each tick. One process-owned
`SessionState` carries the reference process globals (`RandSeed`/`Rng`, tick
speed, sound/debug, save names, message flags, player direction/glyph, editor
stat settings, and the foreground `TickTimeCounter`) across the TUI and editor
handoffs; the editor opens the live `World` and `P` plays the edited in-memory
board (ADR 0064). The
board, sidebar, and message row come from the persistent `ScreenBuffer`, which is
rebuilt on load/board change/play start/monitor enter/re-entry and screen
changes (a title modal keeps the recorded monitor-exit row-5 clear) and updated
from the engine's ordered screen-coordinate log; a text window saves the reference rows
3-21 x columns 5-54 at open and restores them at close (ADR 0061/0062). The first menu frame shows the startup About screen (`JustStarted`), then the monitor
screen ticks board-0 stats, plays their cues, and renders the bottom-row message
or blocking OOP text window a title stat creates; modal menus freeze ticks
(ADR 0052). Text windows accept Enter or Shift+Left/Right, and file viewers
follow `!` links to labels or linked resources. It translates key presses into
player actions and sends them back to the engine. Play input is collected once
per reference game cycle (`InputUpdate`); where the terminal exposes key state,
a held direction is also polled so the paused branch and live cycle see it
without waiting for a host autorepeat event (`tui::held_keys`: Win32 console key
state, focus-gated, or the kitty protocol's press/repeat/release events, with a
portable autorepeat fallback; ADR 0057). The play cycle follows
`TickTimeDuration` quantized to PIT ticks, so the default speed is ~110 ms
(ADR 0053). The play cycle, the monitor tick, and the paused blink share one
foreground `TickTimeCounter` that fires at the cycle boundary before input and
is never reset on mode changes (ADR 0054).
`--play` and `.SAV` paths start directly in play. `--configure` at startup opens
the terminal-native `Game Configuration` screen before the menu or play;
`--configure <saved.sav>` shows it before resuming the saved game, and
`--configure --play <world>` shows it before direct play. Its
color/monochrome choice is session-only, survives menu/play transitions and
editor handoffs, and is applied by the renderer to the board, sidebar, message
line, text windows (including frames/titles), menu overlays, and the editor.
`#PLAY` patterns and element sound effects queued by the engine use the
reference `SoundQueue` priority rules, honouring the `B` sound toggle. The
sequencer lives in the `cpal` callback and advances one duration unit per
54.925 ms PIT tick, independently of the game speed and of blocking text
windows/prompts; each step is a square-wave tone or a reference drum sequence.
If no audio device is available, initialization fails, or the stream reports an
error, the TUI runs the same `Sequencer` on a main-thread PIT clock and falls
back to terminal-bell cues for the rest of the session; the device is probed at
most once per session. On ALSA targets a process-wide `snd_lib_error_set_handler` quiet handler is
installed once before that probe, so headless/SSH sessions do not print backend
diagnostics from either the main thread or `cpal`'s background worker (DIV-037);
WASAPI/CoreAudio do not print. `SessionState::audio_probe_failed` carries a
failed probe across TUI ↔ Editor handoffs so the device is probed at most once
per process (`A10-8`). The player opens
when play starts or when the monitor screen queues a title-board cue (ADR 0052).
The editor queues its `PauseOnError` pattern through the same `SoundQueue` and
blocks for the reference two-second delay (ADR 0027, amended).
On launch the startup module reads `zzt.cfg` from the working directory; with no
arguments it resolves the configured world (default `TOWN`) case-insensitively
and opens the menu on it. If the default `TOWN` is missing, a packaged install
starts the bundled `DEMO.ZZT` from the executable's data directory instead
(ADR 0074); a custom configured world that is missing still uses the blank
`WorldCreate` board. The configured editor flag hides the menu's editor
command.
The editor loads the same world model, mutates boards and stats directly, and
saves through the shared serializer. Saving serializes the world model back to
`.ZZT`. A saved game (`.SAV`) uses the same serializer over an engine snapshot:
the live board replaces its stored copy, runtime object/scroll program bytes and
`DataPos` are written into the stat records, the save flag is set, and the file
resumes through the engine on the next load. The `.SAV` restore mirrors
`GameWorldLoad('.SAV')` + `WorldLoad`/`BoardOpen` + `BoardChange` + the
`GamePlayLoop(true)` entry, not `BoardEnter`, so it keeps the saved board clock
and start position (ADR 0063).

## Interfaces
- CLI: `zzt-port` opens the title/monitor menu on the world named in `zzt.cfg`
  (default `TOWN.ZZT`) in the working directory;
  `zzt-port <world.zzt>` (or `<world>`; `.ZZT` is resolved case-insensitively)
  opens the title/monitor menu with a world;
  `zzt-port <saved-game.sav>` resumes a saved game directly;
  `zzt-port --play <world.zzt>` starts play directly;
  `zzt-port --configure [<world.zzt>]` opens the `Game Configuration` screen
  before the menu; `zzt-port --configure --play <world.zzt>` opens it before
  direct play, and `--configure <saved-game.sav>` opens it before resuming;
  `zzt-port --edit <world.zzt>` launches the world editor;
  `zzt-port --board <n>` / `-b <n>` jumps directly to board `n` in play or with `--edit` (ADR 0070);
  `zzt-port --dump-json <world.zzt|saved.sav>` exports a world as pretty JSON to stdout and `zzt-port --from-json <input.json|-> <output.zzt>` converts JSON back to `.ZZT` (ADR 0070);
  `zzt-port --tui [...]` runs in classic terminal mode instead of the default
  graphical EGA window; `--fullscreen`/`--windowed`, `--aspect <crt|native>`,
  and `--scanlines <off|light|strong>` override graphical display preferences
  (ADR 0069); `--seed <n>` forces a deterministic RNG seed; `zzt-port --help`
  prints usage.
- File format: `.ZZT` worlds (compatible read/write), `.SAV` saved games (the
  same layout with the save flag set), `.HI` high scores, `.BRD` single-board
  transfers, `.HLP` help text, `<stem>.TXT` help printouts, and read-only
  `ZZT.DAT` resource containers for in-game help, About, and exit messages;
  fixtures live in `tests/`.
- Scripting: ZZT-OOP programs embedded in world objects.

## Constraints
- Cross-platform: Windows, macOS, and Linux; avoid OS-specific APIs outside small adapters. `cpal` is used for pitch synthesis and requires ALSA headers (`libasound2-dev`) on Linux; Windows needs no extra package, and macOS needs Xcode Command Line Tools for `bindgen`/libclang. CI covers Ubuntu, Windows, and macOS.
- Fidelity: preserve the 60x25 board size, 80x25 terminal layout (20-column status sidebar), DOS color palette, tile semantics, timing, RNG, and ZZT-OOP behavior of ZZT 3.2.
- Reference: consult `reference/reconstruction-of-zzt/` for behavior and cite the relevant file/symbol when deriving semantics.
- Divergence tracking: record every known fidelity difference in
  `docs/divergences.md` with a status (`OPEN`, `SCHEDULED`, `ACCEPTED`,
  `PLATFORM`, `WON'T FIX`, `CLOSED`, `EQUIVALENT`); add or update an entry when
  behavior changes, and record verified-equivalent items separately.
  `docs/fidelity-decisions.md` explains the rationale behind the safety,
  platform, format, input, and numerical decisions and links back to the
  registry and ADRs.
- Reference coverage: `docs/reference-coverage.md` is the behavior-level map
  from every reference procedure/function to the port, with `AUDITED`/`SEEDED`
  review states. `examples/check_reference_coverage.rs` fails when a reference
  routine is missing from the ledger.
- External conformance resources: `docs/spec/reference-resources.md` records
  the BASETEST world, the Museum of ZZT glitch articles, Roton's test suite, and
  the planned DOS oracle, with the ported scenarios in
  `tests/basetest_invariants.rs`, `tests/roton_parity.rs`, and
  `tests/reference_glitches.rs`.
- Differential testing (ADR 0047): the committed scaffolding covers a local-only
  instrumented-Reconstruction oracle, committed JSON traces, port-side 80x25 `(character, attribute)`
  snapshots, and region-level diffs. The replay and snapshots live in
  `tests/harness/`; `tests/trace_replay.rs` guards the committed port-side
  hashes, and `tests/differential.rs` is the ignored local oracle comparison.
  The four DEMO traces plus the RNG-driven `rng-lion` trace match the oracle,
  including the `demo-oop-text` state checkpoint. VG-001 Phase 2 (ADR 0048)
  automates the original DOS `ZZT.EXE` under DOSBox-X and compares the B800
  text buffer with the port; the full 46-world local corpus reports 0 P1, 0
  unexplained P2, and 0 port panics, with four DOS-only P3 failures. DIV-154
  (title speed-slider labels) and DIV-155 (board-edge `E_LINE` glyph) were fixed
  under ADR 0049 and accepted on 2026-11-15; both are `CLOSED`, and the DOS
  oracle no longer normalizes them. Oracle scripts live in `extras/differential/`; DOS ZZT and
  official worlds stay untracked.
- Safety: keep `unsafe` out of the codebase unless a documented reason requires it.
- No network access at runtime.

## Documentation map
- `docs/README.md` — index of user and contributor documentation, specifications, and ADRs.
- `docs/gotchas.md` — durable implementation traps and environment requirements.
- `docs/divergences.md` — fidelity registry; check before accepting a milestone.
- `docs/fidelity-decisions.md` — rationale behind safety, platform, format, input, and numerical decisions.
- `docs/reference-coverage.md` — routine-by-routine reference coverage ledger.
- `docs/adr/` — durable decisions; link them here.
- `docs/spec/` — durable technical specifications (`.ZZT` format, elements, ZZT-OOP, editor, title/monitor, conformance resources).

## Decisions
Record durable choices in `docs/adr/` and link them here.
- `0001` — Rust and Cargo, with ratatui planned for the TUI.
- `0002` — The Reconstruction of ZZT as the behavioral reference; MIT licensing with attribution.
- `0003` — Typed library errors derived with `thiserror`.
- `0004` — Byte-identical canonical round-trip, semantic round-trip for edits, legacy headers upgraded on save.
- `0005` — ZZT-OOP tokenizer/parser/interpreter module with a host interface for world effects.
- `0006` — Engine runtime state with an `OopHost` adapter, object ticks, `WALK`/`THUD`, and minimal element metadata.
- `0007` — Player movement input and a `ratatui`/`crossterm` terminal TUI for the 60x25 board and 20-column sidebar.
- `0008` — Player touch effects (items, doors, passages, terrain) and board transitions using the retained board list.
- `0009` — Scroll text, object `TOUCH` sends, and non-energized damaging-monster contact.
- `0010` — Full element metadata, element AI, projectiles, complete push behavior, interior board edges, energized scoring, and `ReenterWhenZapped`.
- `0011` — Dark-room rendering and torch lighting as a render-time visibility predicate with engine-owned torch state; amended by `0061` for the board buffer (the predicate still runs at draw time, while the board shows the last drawn appearance between draws).
- `0012` — World editor module with editor-only element metadata, reference board mutation, prompts/text windows, save/load, and a `--edit` launch path.
- `0013` — Game-over/pause flow and reference-compatible `.HI` high scores in the TUI; the engine exposes `is_game_over`.
- `0014` — Runtime-state save (`.SAV`) through an engine snapshot, with a reference-compatible save prompt in the TUI.
- `0015` — Title/monitor menu with world/saved-game pickers, engine monitor mode, menu-selected play, and editor handoff.
- `0016` — Runtime ZZT-OOP program bytes and `DataPos` persist through `.SAV` snapshots and board changes.
- `0017` — `zzt.cfg` startup configuration, the `TOWN` default world, case-insensitive world resolution, and the config-driven editor gate.
- `0018` — Editor `.BRD` board transfer, `.HLP` help-file editing, and the debug prompt.
- `0019` — In-game `?` debug prompt with shared command parsing and a cached `DebugEnabled` gate on `.SAV` reloads.
- `0020` — In-game `GAME.HLP`/`ORDER.HLP` help windows, the `B` sound toggle, and the complete play sidebar.
- `0021` — Help-file `!` hyperlinks and `Alt-P` printing to `<stem>.TXT` beside the world.
- `0022` — Read-only `ZZT.DAT` resource lookup for in-game help files, with plain-file fallback and `*` bypass.
- `0023` — `ABOUT.HLP` About window, random `END*.MSG` exit messages, and the registered-version banner from the same resource lookup.
- `0024` — Debug play-sidebar capacity readout using free stat slots as the portable substitute for Turbo Pascal `MemAvail`.
- `0025` — Portable PC-speaker substitute: reference `#PLAY` parsing and tick-driven terminal-bell cues.
- `0026` — Reference element sound effects with `SoundQueue` priority semantics.
- `0027` — Board-time countdown and time-limit warning, movement blips, `PauseOnError`, and `SoundBlockQueueing`.
- `0028` - Portable PC-speaker pitch synthesis with `cpal` square waves and a terminal-bell fallback.
- `0029` - Terminal size guard, resize freeze, lifecycle restore, and `Ctrl-C` quit.
- `0030` - Terminal-native `Game Configuration` screen and reference-derived monochrome mode.
- `0031` - Reference sidebar palette for play/monitor/editor, arrows/keypad movement, `s`/`S` save, and editor monochrome rendering.
- `0032` - Reference-faithful OOP tile color mutation (`OopPlaceTile`, `GetColorForTileMatch`, `#CHANGE`) and stable-slot `#BECOME` replacement.
- `0033` - Reference-faithful OOP stat lifecycle (`BoardDamageTile`/`AddStat`, `#PUT`/`#CHANGE`/`#BECOME`/`#DIE`) with stable runtime indices, link/shared-data adjustment, and save compaction (superseded for stat-array semantics by `0043`).
- `0034` - Engine-owned OOP text windows with `!` links, the `E_MESSAGE_TIMER` stat, `BOMBED`, health-only `#ENDGAME`, checked `#GIVE`, duplicator live copies, and empty-word board edges.
- `0035` - Shift+arrow shooting, one-shot passage pause, the title `|` debug prompt, and the reference `TickSpeed * 2` speed mapping.
- `0036` - Stat-backed `E_PLAYER`/`E_MONITOR` ticks with a terminal-neutral one-shot `TickInput`, black-hole `MoveStat(0, ...)` clone movement, outer-border crossing, input-delta propagation, clone passage pause, monitor-exit loop stopping, multi-clone glyph parity, and a stat-backed monitor exit signal.
- `0037` - Board-record limit raised to the 16-bit format maximum (32,767 bytes; over 20,000 is a DOS-compatibility extension), last-duplicate `#CLEAR`, safe statless-object glyph, energized player color flash, and reference OOP error wording.
- `0038` — Divergence cleanup: silent movement, help/order formatting and link-hint timing, the `$9E` quit underscore without terminal blink, the two-stage re-enter continuation with reference `IsSave`, board-edge passage reversion, and the iterative note-frequency table.
- `0039` — Reference text-window geometry/frame (`TextWindowInit(5, 3, 50, 18)`) and editor `SidebarPrompt*` rendering; closes DIV-042 and records DIV-106..108.
- `0040` — ZZT-OOP global `OopWord` clobber across `#ZAP`/`#RESTORE` and raw left-side `OopParseTile` name matching; closes DIV-143/DIV-145.
- `0041` — Progress-aware world/saved-game loading with the reference `Loading.....`/spinner indicator; closes DIV-109.
- `0042` — `#BIND` skips runtime-dead stable stat slots for `ALL`/`OTHERS`/named lookups; closes DIV-125.
- `0043` — Reference-faithful immediate stat-array shifting (compact stats, `CurrentStatTicked` cursor, dynamic OOP slot resolution); supersedes `0033` for stat-array semantics and was implemented in Milestone 36.
- `0044` — Shared `#BIND` runtime program groups with `#ZAP`/`#RESTORE` propagation and reference-ordered negative `DataLen` save links; closes DIV-121.
- `0045` — OOP text-window hyperlink same-pass continuation: `send_text_window_link` reports source receipt and runs the `StartParsing` pass immediately; closes DIV-120.
- `0046` — Raw CP437 OOP text and untrimmed `@` titles, decoded only at the display/window boundary through the neutral `cp437` module; closes DIV-119.
- `0047` — Differential trace harness (VG-001 Phase 1): shared `tui::apply_play_key` replay mapping, 80x25 attribute snapshots, committed JSON traces, an instrumented Reconstruction oracle built from a copied source tree, and a normalization allowlist.
- `0048` — DOS ZZT oracle automation (VG-001 Phase 2): DOSBox-X MCP/debugger B800 capture, BIOS keyboard injection, static-cell comparison, untracked DOS assets/dumps, and the initial DIV-154/DIV-155 normalization (removed by ADR 0049).
- `0049` — Monitor game-speed slider `F`/`S` labels and board-edge `E_LINE` glyphs: `SidebarPromptSlider`'s `;FS` suffix and the reference's `E_BOARD_EDGE` board border; closes DIV-154/DIV-155 and removes their DOS-oracle normalizations.
- `0050` — Phase 3 helper visibility and the OOP sidebar hook: narrow `Engine::displayed_health`/`Engine::clear_message` to `pub(crate)` (the displayed-health helper was removed by `0062` Phase 4), remove the dead `tui::menu` high-score helpers, and add `OopHost::update_sidebar` for the `#GIVE`/`#TAKE` sidebar refresh.
- `0051` — Headless editor screen harness: a doc-hidden `editor::ui::HeadlessEditor` that applies the real `Session` key handling and `draw` path into an 80x25 `TestBackend` buffer for the editor screen matrix.
- `0052` — Title/monitor stat ticks and audio: `Engine::tick_monitor` runs board-0 stats while the monitor is shown, monitor entry runs the transition draw and resets the deterministic phase, title cues play at the menu tick rate, and title messages/OOP text windows render through the play paths; closes DIV-066 and partially closes DIV-032, superseding ADR 0015's menu-tick freeze. See `docs/spec/title-screen-fidelity.md`. Its menu-tick-rate audio consequence is superseded by `0053` and its monitor cadence by `0054`.
- `0053` — Reference game tick, input cadence, and independent sound clock: `TickTimeDuration` quantized to 18.2065 Hz PIT ticks (default ~110 ms), `InputUpdate`-style one-key-per-cycle buffering, a callback-owned PIT sound sequencer at 54.925 ms/unit that runs through pause/modals/text windows, and the direct 110 Hz movement blip; supersedes ADR 0025/0027/0028/0035/0038 timing decisions and closes DIV-011/DIV-030/DIV-031/DIV-032/DIV-095.
- `0054` — One foreground `TickTimeCounter`: a `timing::TickTimeCounter` with reference `SoundHasTimeElapsed` semantics drives the play cycle, the title/monitor tick (`TitleMenu::cycle_hundredths`), and the 25-hundredth paused blink from one stale-initialized counter that fires at the cycle boundary before input and is never reset on mode changes; the process main loop owns the counter and passes it across the editor handoff, where the cursor blink uses 15 hundredths with a 16 ms input poll split from the blink (2026-11-17 amendment). Closes DIV-044/DIV-117/DIV-172 and supersedes ADR 0052's monitor cadence and ADR 0053's deferred timing items.
- `0055` — DOS `BoardTimeHsec` timestamp semantics: the field is the DOS wall-clock timestamp of the last board-clock fire (`sec * 100 + hSec`, `0..=5999`), a runtime `EngineState::board_clock_hsec` accumulates play-time hundredths modulo 6000, and a fire stores `now` and drops the excess; the `.SAV` two-byte layout is unchanged. Supersedes ADR 0027's remainder representation and closes DIV-093.
- `0056` — Injectable board clock: `timing::BoardClock` replaces the TUI-only `Instant` anchor with an injected-instant DOS wall-clock stand-in, preserving the sub-millisecond remainder. P2.2 added fake-clock tests for the reference pause/modal/menu/dead semantics; P2.3 wired the counting model by removing the frozen-state discards (except the port-only too-small overlay) and advancing the engine's runtime clock before the time-limit guard, closing DIV-092.
- `0057` - Terminal held-direction polling: `tui::held_keys` selects Win32 console key state (focus-gated, with live Shift) or the kitty protocol's press/repeat/release events and applies a synthetic repeat at the point the reference consumes a key (never left in `InputBuffer`), keeping the portable autorepeat fallback; the kitty flags and focus reporting are popped by `TerminalGuard` before the editor handoff and on panic. DIV-099 stays `PLATFORM`.
- `0058` — Exact IBM CGA 16-color palette and terminal blink: `render::CGA_PALETTE` maps the reference DOS colors, and `BlinkMode` adds SGR 5 for a conservative terminal allowlist with the 1.875 Hz glyph toggle as the portable fallback (`ZZT_TERMINAL_BLINK` override); DIV-038/DIV-102 stay `PLATFORM`.
- `0059` — Asset/`!-file` lookup fallback: `ZZT.DAT` and plain resources are tried beside the world, then in the working directory, case-insensitively, keeping the beside-world location first and the container-before-plain priority; DIV-018/DIV-048 are `CLOSED`.
- `0060` — `.SAV`/`.HI` load fallback: high-score loads, saved-game listings, and a saved game's `.ZZT` reload resolve beside the world first, then in the working directory, while writes stay beside the world; DIV-049 is `CLOSED`.
- `0061` — DOS-style board screen buffer: a persistent 60x25 `BoardScreen` stores draw-time appearances from an engine `draw_events` log, the play board renders from it, torch expiry records the phase-0 `DrawPlayerSurroundings` rectangle (DIV-174), the broad `$7F` override moves into the buffer (DIV-152), and text windows save/restore the board-only buffer; amends `0011` and defers the full 80x25 buffer.
- `0062` — Full 80x25 screen buffer (finalized 2026-11-19): extends the persistent buffer to the base screen (board, 20-column sidebar, message row, monitor sidebar, game-over border, transition fill), stores ordered 0-based `ScreenEvent`s with draw-time appearances, rebuilds every cell from live state on load/board change/play start/monitor enter/re-entry, records only the reference `GameUpdateSidebar` segment writes (`game_update_sidebar_cells`, so stale trailing attributes survive), and keeps text windows/prompts/config/too-small/paused blink/SGR blink/cursor as overlays with recorded post-close refreshes. The text-window snapshot covers the reference rows 3-21 x columns 5-54. The DOS oracle compares static sidebar/message cells exactly while keeping the dynamic-cell classification, the blink-bit mask, and the four DOS-only failures. DIV-158/DIV-160 are buffer consequences after the Phase 4 removal of `sidebar_health_frozen`/`displayed_health` and the monitor static-sidebar mode check; buffering modal/text-window chrome stays deferred because no checkpoint required it. Amends `0061`/`0011`.
- `0063` — Saved-game restore semantics: `Engine::load_game` mirrors `GameWorldLoad('.SAV')` + `BoardChange` + `GamePlayLoop(true)` without `BoardEnter`, preserving the saved board clock and start position; menu loads carry the session `Message*NotShown` flags. Amends `0014`; the `.SAV` format is unchanged.
- `0064` — Process-global session state and editor handoff: one `SessionState` carries `RandSeed`/`Rng`, `TickSpeed`, `SoundEnabled`, `DebugEnabled`, `SavedGameFileName`, `SavedBoardFileName`, `Message*NotShown`, `PlayerDirX/Y`, the player glyph, `EditorStatSettings`, and the foreground `TickTimeCounter` across every TUI/editor handoff; the editor opens the live `World` and `P` plays the edited board.
- `0065` — Title-only startup, lazy board decode, and `WorldCreate` fallback: startup decodes only board 0 with `IsSave = true`/`CurrentBoard = 0`, the first `P` reloads the full world, a corrupt unvisited board is kept as raw bytes and refused safely when opened, and a missing startup/`--edit` world falls back to a blank `WorldCreate` world. Supersedes ADR 0041's Option A; the `.ZZT`/`.SAV` layout is unchanged.
- `0066` — Editor draw-proc redraw sites and title refresh ordering: the editor renderer stays read-only, star-color bumps run only at the explicit reference draw sites (the idle cursor redraw is excluded, DIV-175), the board title is refresh-only (E8-3), and the sidebar copied-tile preview runs the draw procedure at `copiedX/copiedY` (E8-2). See `docs/adr/0066-editor-draw-proc-and-title-refresh.md`.
- `0067` — Raw boolean bytes in world headers: `WorldInfo`/`BoardInfo` keep `Keys`/`IsSave`/`IsDark`/`ReenterWhenZapped` raw bytes alongside the decoded booleans; the writer preserves the raw byte while the decoded value agrees and emits canonical `0`/`1` after a change. The `.ZZT`/`.SAV` layout is unchanged.
- `0068` — Unified `GamePlayLoop` stat-0, pause, modal, and text-window state machine: moves stat-0 Stage A–D ordering, `GamePaused`, `CurrentStatTicked`, `ModalResume`, `WindowOrigin` context-aware text-window resume, and single global `InputBuffer` into `Engine` + `src/tui/mod.rs` and unifies `tests/harness/trace.rs` on the same stepper. Amends `0027`/`0035`/`0036`/`0045`/`0052`/`0053`; closes `DIV-036`/`096`/`153`/`161`/`169`/`218`.
- `0069` — Native graphical window frontend (`winit` + `softbuffer`), 8x14 IBM EGA CP437 font (`640x350`), 4:3 CRT scaling, global `Alt+Enter` fullscreen, `Off`/`Light`/`Strong` CRT scanlines, graphical `Game Configuration` controls, local `prefs.ini` persistence, in-window exit message, and `--tui` terminal mode (`DIV-248`).
- `0070` — 4.5 kHz sample-rate-normalized PC-speaker RC low-pass filter (`src/audio.rs`), `--board <n>` / `-b <n>` startup board jump (`Engine::select_board`), and `serde`/`serde_json` world JSON serialization with `--dump-json` / `--from-json` CLI submodes (`src/world/json.rs`).
- `0071` — HTML5/WebAssembly browser player frontend: `wasm32` target gating of desktop crates, pull-based `audio::PcSpeakerSynth`, non-blocking `src/web.rs` (`BrowserPlayer`) testable natively, standalone `wasm/` `wasm-bindgen` crate, static `web/` player (`<canvas>` + `AudioWorklet` + drag-and-drop `.ZZT`/`.SAV`/`.JSON`), and `scripts/build-wasm.sh`.
- `0072` — Cross-platform joystick/gamepad input through `gilrs`, with a Windows `--tui` XInput fallback and HTML5 Gamepad API support in the browser player.
- `0073` — Bundle the shareware `TOWN.ZZT`/`TOWN.HI` assets alongside the MIT Reconstruction Demo and help resources in native release archives.
- `0074` — Executable-relative data fallback: distro installs start the bundled `DEMO.ZZT` when the default `TOWN` is missing, and `ZZT.DAT`/`*.HLP` resolve from `<exe_dir>` and `<exe_dir>/../share/zzt-rust` after the beside-world and working-directory locations (`DIV-249`/`DIV-250`).
