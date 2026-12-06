# Gotchas

Durable implementation traps and environment requirements for maintainers.

- Known fidelity differences live in `docs/divergences.md`. Do not rediscover or
  silently change an accepted divergence; add or update an entry when behavior
  changes, and check the registry before accepting a milestone.
- Windows `core.autocrlf=true`: `.gitattributes` uses `reference/** -text` to preserve upstream CRLF. Verify vendored hashes with `git hash-object --no-filters`; the default hash normalizes and reports false mismatches.
- Board is 60x25 inside an 80x25 terminal (20-column status sidebar). Do not model board coordinates as 80x25; the base-screen buffer is 80x25 (board columns 0..60, sidebar 60..80, message row 24), and board draws map 1-based 1..60/1..25 coordinates to screen columns at record time.
- The TUI now enforces that 80x25 minimum: smaller terminals show a centered overlay and freeze ticks/audio until resized. `Ctrl-C` quits cleanly; cursor/raw-mode/alternate-screen restoration is best-effort and retried by `TerminalGuard`. Verify on a real terminal after changing terminal lifecycle code.
- Held-key polling (DIV-099/ADR 0057): the kitty `REPORT_EVENT_TYPES` and focus-reporting flags are pushed after raw mode and popped by `TerminalGuard` (only the flags this session successfully pushed) before the editor handoff, the terminal restore, and on panic. Never push the kitty flag unconditionally: a terminal that ignores the protocol never sends releases, so a pressed direction would stay "held" and move forever; a failed push falls back to terminal autorepeat. A focus loss clears the tracker where the terminal reports focus, but a terminal that ignores focus reporting can still stick after a lost release. The Win32 `GetAsyncKeyState` poll is focus-gated (console window or the Windows Terminal host class) so a held arrow in a non-terminal window cannot move the player; another Windows Terminal window or tab shares that class and still qualifies. Apply a synthetic repeat only at the point `InputUpdate` consumes a key and only once per iteration (`key_consumed`), or the paused branch and the same cycle move twice. `ZZT_HELD_KEY_POLLING=off` (also `keyrepeat`, `key-repeat`, `0`, `false`, `no`, `none`) skips the kitty probe and the Win32 key-state poll and uses terminal autorepeat; this avoids the up-to-two-second probe on terminals that do not answer the query.
- Forced-panic terminal restore (`VG-004`): set `ZZT_FORCE_PANIC=1` in a debug build. The panic fires after `TerminalGuard` is active and the alternate screen/keyboard flags are set. Run `cargo run -- --play test-worlds/TOWN.ZZT` and `cargo run -- --edit test-worlds/TOWN.ZZT`; the terminal must return with raw mode, the alternate screen, the cursor, and the kitty/focus flags restored. `VG-004` stays pending until both paths pass; a broken terminal means the guard failed (use `reset`/`stty sane` on Unix or reopen the terminal on Windows).
- Canonical save zeroes the 512-byte header padding, so byte-identical round-trip is only guaranteed for canonical new-format files (e.g. `DEMO.ZZT`). Board-name padding and stat `unk1`/`unk2` bytes can be nonzero and must be preserved. `WorldInfo`/`BoardInfo` keep raw `Keys`/`IsSave`/`IsDark`/`ReenterWhenZapped` bytes (`keys_raw`, `is_save_raw`, `is_dark_raw`, `reenter_when_zapped_raw`) so a non-canonical value such as `2` survives an unedited round trip; a changed decoded bool writes canonical `0`/`1` (`SRC/GAME.PAS:734-735`, `247`, ADR 0067).
- `BoardCount` and `StatCount` are max indices, not counts. `DataLen` is raw text length (no length prefix); negative means "share stat `-DataLen`". Dedup searches earlier stats from index 1 with no `break`, so a later sharer links to the largest earlier sharer (`-1,-2` for three sharers), not the first owner; stat 0 is never referenced. The scan runs only when `DataLen > 0` (`SRC/GAME.PAS:194-199`), so an empty group member keeps `DataLen 0` and is never linked (P2.3/O4-8). The absolute value is a 0-based stat index (the reference indexes `Board.Stats[-DataLen]`), so it is always less than the current stat's index and is never 0.
- `EngineState::remove_stat(0)` is a port-only no-op; the reference never calls
  `RemoveStat(0)` (and `RemoveStat(-1)` is likewise a safety no-op, DIV-024).
  `remove_stat` shifts later stats immediately, re-links the whole shared group
  in largest-earlier-sharer order, and rewrites `CurrentStatTicked` and queued
  stat ids (`SRC/GAME.PAS:927-969`, `192-198`, ADR 0043).
- Stat data-pointer bytes (offset 17-20 in each 33-byte stat) are DOS segment:offset values and can be nonzero (DEMO object stats); preserve them verbatim for byte-identical round-trip. Negative `DataLen` shares an earlier stat's data; resolved bytes are exposed while the original sharing index is retained.
- `DEMO.ZZT` has no shared stat data; the unit tests use a raw byte fixture to pin the negative `DataLen` layout.
- Shared stats (`shared_from`) must carry data equal to the target stat's data; the writer rejects mismatches with `InvalidSharedData`. To change shared data, edit the target or clear `shared_from`.
- World/board trailing bytes are preserved and written back; reference ZZT drops them on save. See `docs/spec/world-format.md`.
- Verified layout: header is 512 bytes (`i16` version, `i16` board count, 275-byte `WorldInfo`); a board is a 51-byte Pascal name + RLE 60x25 + 86-byte `BoardInfo` + `i16` stat count + 33-byte stats + inline data. `DEMO.ZZT` is 26,465 bytes, version `-1`, 16 boards, and contains RLE count 255.
- A board record is capped at `world::MAX_BOARD_BYTES = i16::MAX` (32,767), the largest value the two-byte `.ZZT`/`.SAV`/`.BRD` length field can encode. Exactly 32,767 bytes is accepted; 32,768 is `BoardTooLarge` on parse, `.ZZT`/`.SAV` save, and `.BRD` export. The reference's 20,000-byte `TIoTmpBuf` is a DOS memory constraint, not a format limit; boards over 20,000 bytes are a port extension and are not safely savable by DOS ZZT (DIV-100).
- RLE Count `0` decodes as 256 tiles because the reference decrements a byte and underflows. Accept `0` when parsing; canonical output only emits `1..255`.
- `#PLAY` durations are byte counters in the reference timer handler; a parsed duration of `0` wraps to `255` and the step lasts **256** PIT ticks (`SRC/SOUNDS.PAS:196-212`, wiki `Play`). Use `sound::effective_duration`; do not clamp `0` to one tick.
- Element IDs `>= 47` are text in `BoardDrawTile` (`SRC/GAME.PAS:383-392`), not just `47..=53`. IDs above 53 use `((id - 47) + 1) * 16` with byte truncation (54..=61 are blinking, 69 is white on light gray, and corpus IDs such as 246 follow the same formula). Keep the `53` special case. `dos_style` drops the blink bit in the portable `BlinkMode::GlyphToggle` path and emits SGR 5 in `BlinkMode::Sgr` (ADR 0058); the renderer passes the detected mode through `RenderOptions`.
- The instrumented Reconstruction oracle crashes on `ElementDefs[Element]` for text IDs above `MAX_ELEMENT`; `extras/differential/instrument.py` extends the generated `ElementDefs` array to `0..255` so those reads use zeroed defaults (no draw proc, not visible in dark, not walkable). Do not remove that patch when rebuilding the oracle, or `textid-play` fails with FPC runtime error 216. The zeroed `Color`/`Cycle` differ from the port's `ElementDef::default()` (`$FF`/`-1`), so a color/cycle probe for out-of-range IDs must initialize those entries explicitly or use the DOS oracle.
- The [Wiki of ZZT file-format page](https://wiki.zzt.org/wiki/ZZT_file_format) confirms this layout and is a useful cross-check. It is CC BY-SA 4.0; cite or paraphrase, do not copy text into MIT-licensed files.
- Official ZZT v3.2 registered-only worlds (`CAVES`, `DUNGEONS`, `CITY`, `TOUR`) are under Epic's 1997 license, which requires distribution as the complete, unmodified package. Keep them in `test-worlds/` (gitignored) for local compatibility testing; do not commit them. The shareware `TOWN.ZZT` and `TOWN.HI` are bundled under `assets/` per ADR 0073, and `DEMO.ZZT` is committed from the MIT-licensed Reconstruction and matches the Museum copy.
- `reference/` is read-only and excluded from formatting, lint, and secret scans.
- The FPC oracle needs `{$PACKRECORDS 1}` (Turbo Pascal record packing) and an
  explicit capture of `OopChar` before `OopReadLineToEnd`; FPC aligns records
  and evaluates operands differently from Turbo Pascal. Win32 also has no
  `Port` array or `B800` text segment, so `instrument.py` supplies a
  `VideoScreen` buffer. Keep these patches in `instrument.py` on the generated
  copy, never in `reference/`.
- `Cargo.lock` is committed; `target/` is ignored.
- OOP execution walks raw bytes, not the parsed statement tree; `#ZAP`/`#RESTORE`
  mutate program bytes in place and update the parsed label flags.
- Label lookup mirrors `OopFindString`: it searches for `\r:`/`\r'` and rejects a
  match when the next byte is A-Z or `_`; digits do not continue a word.
- `#SEND` uses positive stat IDs for object sends (self ignores its own lock) and
  negative IDs for world events (self respects its lock).
- `#BIND` copies the target's program, labels, and name, then skips the bound
  program's first line.
- `#IF ANY` and `#CHANGE` match through `GetColorForTileMatch`
  (`SRC/OOP.PAS:377-405`): concrete-default elements compare their low three
  bits, passages/doors compare the background nibble plus 8, and
  choice-on-black compares the foreground nibble. A named color (9..=15)
  therefore does not match an element whose default is below
  `COLOR_SPECIAL_MIN` (for example, `#CHANGE RED LION` leaves a lion alone).
  `OopParseTile` only accepts names from `ElementDefs[0..MAX_ELEMENT]`
  (`SRC/OOP.PAS:350-375`), so a target element above 53 cannot be expressed;
  out-of-range text IDs never reach `GetColorForTileMatch` through normal OOP.
- `#RESTORE` numeric labels: the outer `OopFindLabel` ignores trailing digits
  (so `touch` matches `'touch1`), then the inner exact scan uses `\r'label\r`.
  `#RESTORE touch` restores the first loose match plus every exact `'touch`
  occurrence, so with only `'touch1` labels only the first is restored.
  `#RESTORE touch1` restores every exact `'touch1` whose following line does not
  start with `A..Z`/`_`; `OopFindString` rejects those trailing-byte matches
  (`SRC/OOP.PAS:200-208`, `718-724`).
- `#PUT`/`#CHANGE`/`#BECOME` colors follow `OopPlaceTile`
  (`SRC/OOP.PAS:407-440`): element defaults below `$F0` win; choice elements
  fall back to the supplied color, then the under tile, then `$0F`; passages
  and doors apply `((color - 8) * $10) + $0F`. `#PUT`/`#CHANGE` route every
  match through `place_tile`, which runs `BoardDamageTile` and `AddStat` for a
  cycling target (composing `(color & $0F) + (under.color & $70)` from the
  restored under tile); a cycle-less target leaves no stat. `#BECOME` keeps the
  stat slot, resets it to `StatTemplateDefault` with the new element's cycle
  after `BoardDamageTile` leaves the restored `Under` (usually an `E_EMPTY` tile
  carrying the old color, or another stat's restored `Under`), clears stale
  runtime object fields, and retires player/same-element/cycle-less
  replacements; `#DIE`/`#BECOME EMPTY` place `E_EMPTY` `$70`. Composition
  applies whenever `BoardDamageTile` leaves a placeable-on-top tile, including
  `#BECOME` onto a position with another stat.
- Removing a stat shifts every later stat down immediately (`RemoveStat`,
  `SRC/GAME.PAS:927-969`); `Follower`/`Leader` links equal to the removed index
  are cleared and higher links decrement, and `CurrentStatTicked` decrements
  when the removed stat is before the cursor. The runtime object vector follows
  the compact stat array (ADR 0043). The stat after a removed object can move in
  the same cycle (diemove) or be skipped depending on the shifted cycle index;
  `tests/reference_glitches.rs` pins both variants. `ElementConveyorTick` moves
  the tile but not the stat for a cycle-less pushable (for example a boulder,
  cycle -1), leaving the stat at the old tile; stat-backed pushables move their
  stats with `MoveStat` (`SRC/ELEMENTS.PAS:485-495`,
  `tests/conveyor.rs::conveyor_moves_stat_backed_pushables_and_leaves_cycleless_stats_behind`).
  `run_scroll` removes `GetStatIdAt(x, y)` after execution
  (`SRC/ELEMENTS.PAS:1035-1037`), so a scroll that `#CHANGE`s its own tile
  removes the replacement stat. The non-OOP `add_stat` helper composes from the
  under tile's `PlaceableOnTop` (`SRC/GAME.PAS:916`).
- `#CLEAR` and the editor `clear_flag` use the last duplicate slot, matching
  `WorldGetFlagPosition`'s full scan (`SRC/OOP.PAS:303-332`). `#SET`,
  `flag_set`, and `#IF` still treat any matching slot as set. `WorldSetFlag`/
  `WorldClearFlag` assign into the existing slot (`PascalString::assign`), so
  the fixed-width bytes past the new length survive as a Turbo Pascal string
  assignment does (`SRC/OOP.PAS:314-332`, O4-9).
- `#GIVE`/`#TAKE` apply only when `counter + value >= 0` (`SRC/OOP.PAS:677-690`).
  A positive overflow wraps negative in the reference, so the port's signed
  `i16` guard takes the same failure path; pinned by
  `tests/milestone31.rs::give_overflow_runs_the_inline_failure_command` and
  `take_below_zero_runs_the_inline_failure_command`.
- `OopError::reference_message` supplies the reference diagnostics
  (`Bad direction`, `Bad object kind`, `Bad #BECOME`, `Bad #PUT`, `Bad #CHANGE`,
  `Bad command <text>`); both `ERR: ` display sites use it. `#BECOME`/`#PUT`/
  `#CHANGE` tile-parse failures map to their reference variants, not the generic
  `BadObjectKind`.
- A statless `E_OBJECT` tile reads `Board.Stats[-1].P1`
  (`SRC/ELEMENTS.PAS:949-952`). This is not undefined memory: it aliases
  `Board.Tiles[61][15].Color` (`SRC/GAMEVARS.PAS:130-136`), which `BoardCreate`
  sets to 0 (`SRC/GAME.PAS:291-298`), so it draws a blank cell (not `?`).
  `EngineState::dummy_stat` models the record for statless touch (`OopSend(+1,
  'TOUCH', false)`, ignores `#LOCK`), statless passage destination (`P3 = 0`),
  and statless bomb activation (`P1 := 9`). DIV-008 is `CLOSED`; pinned by
  `tests/statless_quirks.rs`.
- Statless dynamic elements use the same `Board.Stats[-1]` record: pusher 31
  (StepX/StepY = 256 fallthrough), bomb 11 (P1 = 0), duplicator 250, and
  transporter 197 (a documented safety fallback because the real EW index is
  out of range, DIV-178). Blink
  wall 206 is an unconditional draw constant (`SRC/ELEMENTS.PAS:797-800`), not
  a stat read. A statless slime touch guards the missing stat and turns the
  tile breakable instead of crashing; the reference reads `Board.Stats[-1]`
  (`SRC/ELEMENTS.PAS:768-778`). Pinned by
  `tui::render::tests::statless_dynamic_elements_use_reference_or_safe_fallbacks`
  and `tests/roton_parity.rs::statless_slime_touch_is_a_safe_no_crash`.
- Engine objects are the runtime source of truth; `sync_runtime_programs` copies
  `E_OBJECT`/`E_SCROLL` programs and positions into `State.board` stats at
  snapshot and board-change boundaries. Do not rely on `State.board.stats[].data`
  reflecting live edits during play.
- `Engine::tick` increments a `CurrentTick` counter (`1..=420`). `begin_play`,
  monitor entry, `refresh_monitor`, direct-play setup, and `Engine::unpause` set
  it to `Random(100)` like `GamePlayLoop` (`SRC/GAME.PAS:1515`, `1564`); the
  first completed cycle increments it. Tests can force a seed with
  `Engine::seed_rng`, set `state_mut().tick` directly, or use `tick_stat` when
  cycle timing must be ignored (DIV-104, ADR 0052 amendment).
- `Rng` mirrors Turbo Pascal 5.5's `Random` (`ZZT.EXE` 3.2 `1BE1:1150`):
  `RandSeed := RandSeed * 134775813 + 1` and `Random(Range)` is
  `(RandSeed >> 16) mod Range` (16-bit unsigned `DIV BX` remainder, matching
  `src/audio.rs::tp_random`). Keep the sequence identical for a given seed.
  Normal play seeds from the system clock (`Rng::from_clock`, the stand-in for
  `Randomize` at `SRC/ZZT.PAS:146`); `--seed <n>` and `Engine::seed_rng` force a
  seed for tests and traces, and `Engine::rng_seed` records the live seed.
  Pinned by `engine::tests::rng::sequence_matches_the_turbo_pascal_lcg`,
  `seed_rng_sets_the_live_seed_and_the_tick_phase`, and
  `unpause_randomizes_the_tick_and_sets_is_save`; the reference call
  sites include `SRC/ELEMENTS.PAS:90`, `SRC/GAME.PAS:1276-1289`, and
  `SRC/OOP.PAS:143-158`.
- The engine tick loop excludes stat 0; player movement is driven explicitly by
  `Engine::move_player`. `Engine::tick` decrements `energizer_ticks` and restores
  the player color when it expires. `EngineState::update_player_color` runs after
  the tick advances and sets stat 0's tile to `$0F` on odd ticks or
  `(((CurrentTick mod 7) + 1) * 16) + $0F` on even ticks while energized; the
  engine toggles the global `player_character` (the renderer reads it), and
  non-player tiles are untouched. `EngineHost::shoot`
  now creates enemy projectiles via `BoardShoot`, so `#SHOOT`/`#THROWSTAR` work.
- `Engine::tick_stat` dispatches by the tile element at the stat position, not
  just `E_OBJECT`; scrolls, monsters, dynamic elements, and non-zero
  `E_PLAYER`/`E_MONITOR` stats each have their own tick path. `tick()` schedules
  stats by their stat `Cycle`, matching the reference loop. `tick_stat(0)` is a
  no-op so stat 0 is never double-ticked.
- `TickInput` is the one-shot stat-loop input (`InputDeltaX/Y`,
  `InputShiftPressed`, `InputKeyPressed`, `PlayerDirX/Y`). Set it with
  `Engine::set_tick_input` before a tick; `tick_with_board_time` consumes it and
  clears it, so an old movement cannot replay. The TUI clears it while ticks are
  frozen and after an unpausing move (`GAME.PAS:1563-1567`). `Engine::cancel_tick_delta`
  zeroes only the delta after a touch-cancelled stat-0 move; a clone touch does
  the same to the shared input for later clones. `tick_stat` reads the stored
  input without consuming it (a lower-level helper for tests); use
  `tick_with_board_time` for the one-shot cycle semantics.
- `EngineState::player_character` is the reference's global
  `ElementDefs[E_PLAYER].Character`; it toggles once per player stat tick and the
  renderer uses it for every `E_PLAYER` tile. It resets to `#2` on a new
  engine/load and is not stored in `.SAV`.
- `EngineState::tile_0_0` models `Board.Tiles[0][0]` (`SRC/GAMEVARS.PAS:144`,
  `SRC/GAME.PAS:216-245, 291-298, 907, 945, 1573`, RUNTIME-CONFIRMED against
  `ZZT.EXE` 3.2): `BoardCreate` initializes it to `TileBoardEdge`, while
  `BoardOpen`/`BoardChange`/`WorldLoad` never reset it, so it persists across
  board changes and menu loads (carried via `apply_loaded_engine` and
  `SessionState`). `DisplayMessage` stores `tile_0_0` into the new `(0, 0)`
  timer's `Under` and sets `tile_0_0` to `E_MESSAGE_TIMER`; `RemoveStat` on a
  `(0, 0)` stat restores `Under` into `tile_0_0`; and `GamePlayLoop` ticks a
  `(0, 0)` stat as `ElementMessageTimerTick` only while
  `tile_0_0.element == E_MESSAGE_TIMER` (a saved `(0, 0)` stat in a fresh
  process is dormant while `tile_0_0` is `E_BOARD_EDGE`). Tests that push a
  synthetic `(0, 0)` stat directly onto `board.stats` without calling
  `display_message` must set `tile_0_0` to `E_MESSAGE_TIMER` if they expect it
  to tick.
- A stat-backed `E_PLAYER` clone runs the tile-local `ElementPlayerTick` branches:
  energizer color and the global `player_character` glyph toggle, health-zero
  message/duration, shooting from its own position, outer-border crossing, and
  touch/movement with `MoveStat(0, ...)` (the black hole). Since P4.2-P4.4 every
  `E_PLAYER` stat also runs the shared torch/energizer countdowns, the key
  `case`, and the time block, so clone countdown/key-action/time multiplicity is
  the reference behavior; DIV-096 is `CLOSED` (ADR 0036). A clone touch
  that zeroes the input delta propagates to later clones; a clone passage
  teleport sets `passage_paused` and the stat loop breaks; a stat-backed
  `E_MONITOR` tick sets `take_monitor_exit_requested()` for
  `#27, A, E, H, N, P, Q, R, S, W, |` and breaks the loop. Modal-intercepted keys
  and the exit-before-key ordering are DIV-097 (closed; ADR 0052 P4.5/P4.6).
  Clone board-edge transitions use stat 0's entry coordinate; the
  reference border is now crossed, and only truly out-of-grid targets are blocked
  (DIV-101).
- Player movement is cardinal-only and pushes boulders/sliders (and a bomb whose
  stat `P1` is nonzero) before walking. Item, door, passage, energizer, bomb,
  slime, transporter, terrain, scroll, object-touch, and damaging-monster touches
  follow the reference handlers. `move_player` synchronizes stat 0 and all pushed
  object positions so later `sync_stats` passes do not rewind them.
- Scroll stats are loaded into the runtime object list and ticked for their color
  animation; touching a scroll executes its program and removes it.
- Object `TOUCH` sends only set the object's program position; the label runs on
  the object's next tick. Bullet hits on objects/scrolls queue `SHOT` through the
  same pending-send path. Touching an object still blocks the player because
  `E_OBJECT` is not walkable.
- Damaging contact subtracts 10 health when `energizer_ticks <= 0`; energized
  contact scores by the element's score value and destroys the monster without
  damage. `ReenterWhenZapped` (`SRC/GAME.PAS:1179-1192`, R12-M1) clears the
  vacated cell to `E_EMPTY`, sets `Board.Stats[0].X/Y := StartPlayerX/Y`
  without writing `E_PLAYER` into the start tile, and sets `GamePaused := true`.
  If triggered during `ElementPlayerTick`'s movement branch, the same-tick
  `MoveStat(0, start + delta)` copies the start tile's real element (`E_EMPTY`
  or passage) and does **not** unpause; the subsequent paused unpause move
  takes the raw branch (`GAME.PAS:1548-1559`), writes `E_PLAYER` at the
  destination, unpauses, and sets `IsSave := true`.
- Removed runtime stats shift immediately like the reference `RemoveStat`
  (`SRC/GAME.PAS:927-969`, ADR 0043): the tile restores to `Under`, `Follower`/
  `Leader`/`shared_from` indices adjust, `CurrentStatTicked` decrements when
  `removed < CurrentStatTicked`, and OOP execution mirrors shifts via
  `apply_stat_shifts` (including on `OopError` paths, R13-M3b).
- Dynamic stats (projectiles, slimes, duplicated objects) append to
  `board.stats` and the runtime object list, capped at the reference `MAX_STAT`
  (150). Object reconciliation runs after each element tick.
- Board edges are triggered by touching interior element `1` anywhere as well as
  by stepping outside the 60x25 grid; `OutOfBounds` means the edge has no linked
  neighbor. Board changes save the current runtime board into `Engine::boards`
  and reload objects.
- A passage tile on a board-edge entry follows `ElementBoardEdgeTouch`
  (`ELEMENTS.PAS:1239-1256`): the touch teleports first, then the port checks
  the destination board's entry coordinate; a blocked coordinate reverts to the
  original board and leaves the passage pause signal set, while a walkable one
  moves to the entry coordinate and calls `board_enter`. The delta cancellation
  itself matches the reference.
- Pushing into a transporter delegates to `ElementTransporterMove`; pushes
  damage only destructible targets, so a boulder pushed into a breakable wall
  stays blocked (`ElementDefs[23].Destructible := false`). `BoardShoot` still
  breaks breakable tiles, matching the reference.
- Passages keep the destination tile under stat 0 so moving away restores it.
  Touch messages are first-time hints controlled by per-engine flags.
- The TUI maps CP437 glyphs and the DOS/CGA palette to RGB. Text elements use the
  tile color byte as the glyph and the element ID as the background color; object
  glyphs come from stat `p1`. Dynamic elements use tick/stat draw-state characters.
- `EngineState::screen_events` must store the appearance **at the reference
  draw/write call**, never recompute it at drain time. A later undrawn mutation
  (for example `DamageStat(0)` writing `$7F` at `SRC/GAME.PAS:1175`) must not
  change an earlier event. Record at every play-mode
  `BoardDrawTile`/`DrawPlayerSurroundings` site in the plan's inventory, including
  torch expiry through `tick_torch_at(x, y)`; `#CHAR` goes through
  `OopHost::object_char_changed`, which sets `P1` before recording. Board draws
  are mapped to 0-based screen coordinates at record time, and the play board
  renders from `ScreenBuffer` (ADR 0061/0062), so a missing site leaves a stale
  cell; both the message border paths (`record_board_border` ->
  `draw_board_border`, R11-9a, DIV-111) and the transition path advance visible
  border/corner stars.
- The test-only live-vs-buffer comparison was removed at the screen-buffer
  closeout (ADR 0061); the board is authoritative. A missed draw site is caught
  by the focused draw-site tests, the differential, the DOS oracle, and the
  committed `CLONE.ZZT` residue test, not by a full-frame live comparison. The
  full-screen milestone's test-only base-screen comparison
  (`tests/full_screen.rs`) was removed at Phase 6 closeout; the focused
  sidebar/message tests, the differential, and the DOS oracle remain.
- The base screen is a persistent 80x25 `ScreenBuffer` (ADR 0062): board columns
  0..60, sidebar columns 60..80, and message row 24. Recorded cells are draw-time
  appearances; a value that changes without a reference write stays stale, so
  `#ENDGAME` keeps the pre-death health (DIV-160) and the monitor exit keeps the
  cleared row 5 while a modal blocks the loop (DIV-158).
  `game_update_sidebar_cells` records only the `GameUpdateSidebar` cells
  (`SRC/GAME.PAS:1091-1147`), so a shorter value's trailing cell keeps its
  previous `$1E` attribute. Rebuild the monitor base screen only on a
  `GamePlayLoop` re-entry or a screen change, never on a modal open or a
  modal-to-modal key; the speed screen is the exception (its editable slider rows
  21-23 and marker are recorded on every key through
  `Engine::record_speed_slider`).
- Play-mode star draw-proc coverage routes every `BoardDrawTile` site through
  `EngineState::draw_board_tile` (`DIV-111`), which advances `E_STAR`'s color
  iff `tile_visible(x, y)` is true (covering dark-room hidden stars, torch/bomb
  rectangles, `MoveStat`, `AddStat`, `OopPlaceTile`, duplicators, conveyors,
  and border/transition draws). Pure TUI repaints never mutate tile colors. The
  editor's deterministic redraw sites run the same side effect (`DIV-181`),
  while the idle cursor redraw stays excluded (`DIV-175`).
- Text windows own the screen while open: `PlayUi` snapshots `BoardSnapshot`
  (the reference text-window region, rows 3-21 x columns 5-54) at open and drops
  recorded screen writes until close (`SRC/TXTWIND.PAS:108-145`).
  `sync_text_window` restores the snapshot before
  `resume_after_text_window` runs the interrupted cycle's remaining stats, and a
  send hyperlink restores before `send_text_window_link` so the label's draws land
  on the restored board (`SRC/OOP.PAS:844-849`); a label that opens a new window
  snapshots again. `rebuild_screen`/`clear` drop the snapshot. The sidebar and
  message row are not snapshotted (ADR 0062).
- Stat 0 keeps the TUI `ElementPlayerTick` path (ADR 0036): `tick_with_board_time`
  runs the color/glyph, torch, energizer, and time blocks even if OOP
  (`#PUT`/`#CHANGE`) has replaced stat 0's tile with a non-`E_PLAYER` element.
  The reference dispatches the stat loop by tile element, so it would not run
  those blocks. This is a pre-existing stat-0 approximation; Phase 3's
  `tick_torch_at` rectangle inherits it.
- The play loop uses one `timing::TickTimeCounter` (`TickTimeDuration` quantized
  to PIT ticks; default ~110 ms) for the play cycle, the title/monitor tick, and
  the paused blink (ADR 0054). It maps arrows plus keypad `8`/`4`/`6`/`2`; Space
  shoots in the last movement direction and Shift+direction shoots in that
  direction. The counter starts stale and is never reset on mode changes, so a
  cycle after a blocked state (modal, text window, too-small overlay) may fire
  immediately; `fire`/`reset` snap the anchor to the last PIT boundary so a late
  wake-up does not accumulate drift (T9-2), and do not add wall-clock anchor
  resets to "smooth" a transition. Speed 0 and the game-over loop are
  uncapped (`tick_time_duration = 0`), so their cadence is host/terminal-bound
  (DIV-220). Pause is
  different: the blink keeps firing the same counter every 25 hundredths, so it
  is not stale while paused. The reference uses variable timing and a random
  starting tick.
- Dark-room visibility uses the squared-distance ellipse
  `Sqr(px - x) + Sqr(py - y) * 2 < TORCH_DIST_SQR`, not the rectangular
  `TORCH_DX`/`TORCH_DY` scan bounds. `TorchTicks` decrements once per engine tick
  before the energizer countdown; the TUI draws the sidebar from the
  `ScreenBuffer` each frame, and live state is read only at recorded writes and
  rebuilds (ADR 0062).
- `Engine::from_board` shows the initial dark-room hint without overwriting the
  saved start position; `board_enter` on transitions still sets the start
  position like the reference `BoardEnter`.
- Both the engine and the editor use immediate-shift `RemoveStat`
  (`GAME.PAS:927-969`, ADR 0043): later stats shift down and `Follower`/
  `Leader`/`shared_from` links adjust in place.
- Editing a stat with `shared_from` set must detach it into independent data
  (`shared_from = None`), and removing a stat must re-link every survivor of
  its shared group to the largest earlier survivor; otherwise `serialize_world`
  returns `InvalidSharedData`.
- Editing a shared *source* stat also detaches every later stat whose
  `shared_from` pointed at it; those dependents keep their old data. Otherwise
  the writer sees mismatched shared data.
- Editor save sets the world name from the file stem with `PascalString::assign`,
  preserving fixed-width padding bytes; this keeps canonical unmodified saves
  byte-identical. The header padding is zeroed by `serialize_world`, so only
  canonical new-format files are guaranteed byte-identical.
- In the editor, `S`/`s` save and stay in the editor (clearing `was_modified` on
  accept even on write error, P0-A/R14-L3); cursor movement uses arrows and
  keypad `8`/`4`/`6`/`2` (`SRC/INPUT.PAS:217-234`), `Q`/Esc quit with the save
  prompt and set `World.Info.Name := LoadedGameFileName` (`EDITOR.PAS:207`,
  R14-L7c), `Z` leaves `was_modified` unchanged (`R14-L3`), `L`/`N` preserve
  `cursorX/Y`, `pattern`, `color`, and `copied_*` (`R14-L4a`), and `N`/refused
  `L` run `WorldCreate -> InitElementsGame` (`R14-L4b`, P0-B).
- Editor text windows use CR-separated data (`CopyStatDataToTextWindow`,
  `GAME.PAS:873-896`, R14-H2): each `\r` appends a line (no phantom trailing
  empty line after the final `\r`, capped at 1024 lines and 50 bytes/line),
  Escape drops one trailing empty line, and reconstruction appends a `\r` after
  every remaining line. Empty data round-trips to empty; text without a
  trailing CR gains one when edited. Live `TextWindowEdit` sessions carry an
  explicit `window_id` so edits never replay the open/close animation (R14-H1).
- Adding a board from the board-info neighbor menu or a stat's board prompt sets
  the neighbor/`P3` on the source board before `EditorAppendBoard` switches to
  the new board (`SRC/EDITOR.PAS:470-484`, `51-69`). The editor stays on the new
  board (DIV-229 `CLOSED`); the reference's later `Board.Stats[statId]` copy
  uses the old index on the new board, which the port bounds-guards (DIV-241).
- The editor always draws boards fully lit (`InitElementsEditor`), renders
  `E_INVISIBLE` as CP437 `#176`, centers the board title on row 0, and uses the
  reference `#197` cursor with a mod-3 blink cadence driven by a 15-hundredths
  `TickTimeCounter` (`SRC/EDITOR.PAS:651-652`, ADR 0054). Input polling is a
  separate 16 ms timeout; do not tie the poll to the blink interval.
- The editor board renderer (`board_lines_with_options`) is read-only. Star
  colors advance only through the explicit draw helpers
  (`Editor::draw_tile`/`draw_tile_and_neighbors`/`draw_transition`/`draw_refresh`)
  at the reference draw sites: `draw_refresh` is two border passes plus every
  cell (interior +1, edge +3, corner +5), Board Info close is one
  `draw_transition`, and `prepare_modify_tile` draws its target twice and each
  neighbor once. `place`/text/`SetAndCopy` add a tile-and-neighbors draw, and
  `AddStat` draws its target. The idle cursor redraw stays excluded (DIV-175,
  DIV-181).
- `Editor::select_board` mirrors `BoardChange`: it stamps `E_PLAYER`/`$1F` at
  stat 0 on the board being left before switching, and editor entry stamps the
  live board when `World.Info.CurrentBoard != 0` (the `W`-then-`E` case). The
  `L` load path skips the stamp because `GameWorldLoad`/`WorldLoad` does not
  call `BoardChange` (`SRC/EDITOR.PAS:735-749`; DIV-182).
- `.HI` high scores resolve beside the loaded world as `<world name>.HI` (only
  unsafe path characters are replaced, ordinary punctuation is preserved, and
  Windows device names are prefixed with `_`; an empty name falls back to the
  file stem). The file is 30 records of a CP437 Pascal `string[50]` plus a
  little-endian `i16` score: 53 bytes per record, 1590 bytes total. Missing,
  short, oversized, or non-regular files load empty names with score `-1`; reads
  stop at 1590 bytes and saves refuse symlinks.
- `Engine::is_game_over()` is health-only (`health <= 0`); `#ENDGAME` sets health
  to zero and a later `#GIVE HEALTH` can revive the game. The TUI zeroes movement
  and Shift at zero health but still runs the `ElementPlayerTick` key case
  (`SRC/ELEMENTS.PAS:1340-1349`, `1407-1456`), so a dead player can shoot with
  Space, use `T`/`S`/`B`/`H`/`F`/`?`, and exit with Esc/Q while `P` is ignored.
  The engine keeps ticking on game over; pause and every modal freeze ticks. A
  tick that heals the player returns the flow to `Playing`.
- The game-over message is persistent on the board's bottom row; the
  `Pausing...` status is drawn at absolute sidebar column 64 (local column 4).
  While paused only Esc opens the `End this game?` prompt; `Q` is ignored
  (`SRC/GAME.PAS:1536-1537`). In live play `Q`/`Esc` open that prompt and `Y`
  exits. A paused move unpauses only when the move succeeds, matching the
  reference walkable branch.
- High-score name entry uses the reference 34-column prompt width (the `.HI`
  field holds up to 50). The preview shows the pending score as `-- You! --`;
  `HighScoresAdd` closes it after the name prompt and returns to the title, and
  a non-qualifying score never opens a table. The title-screen `H` viewer uses
  the reference `TextWindowSelect` layout (arrows/page/home/end; Esc/Enter/Shift
  closes, `Q` is ignored).
- Cancelling high-score name entry saves an empty name (the reference clears
  the buffer). The empty entry still occupies a table slot but is hidden by the
  display filter.
- `tui::run_world(engine, path)` is the path-aware entry point used by `main`;
  `tui::run(engine)` keeps the old API but does not persist `.HI` files.
- Unpausing runs `Engine::unpause`, which reseeds `EngineState::tick` with
  `CurrentTick := Random(100)` (`SRC/GAME.PAS:1564`), clears the unpausing
  input, and sets `World.Info.IsSave := true` (`1562-1567`). Force a seed with
  `Engine::seed_rng` in tests that need a fixed phase (DIV-104).
- A `.SAV` is a `.ZZT` layout with `WorldInfo.IsSave = 1` (file offset 264) and
  `CurrentBoard` set to the live board; only the current board is rewritten from
  runtime state; other boards keep their last serialized runtime state (their
  loaded bytes if never visited).
- `Engine::snapshot` detaches `shared_from` links that no longer match their
  target; valid sharing is preserved and normalized to the largest earlier
  sharer (`-1, -2`, `SRC/GAME.PAS:192-198`, DIV-057, R14-L6).
- `Engine::load_game` mirrors the reference `R` restore entry
  (`GameWorldLoad('.SAV')` -> `WorldLoad`/`BoardOpen` -> `BoardChange` ->
  `GamePlayLoop(true)`, `SRC/GAME.PAS:1659-1665`, `270-276`, `1416-1509`): it
  preserves the saved `BoardTimeSec`/`StartPlayerX/Y`, skips the dark-room hint,
  and resets stat 0 via `BoardChange` (ADR 0063). `Engine::new` keeps the
  original load semantics (initial hint) for startup/direct play.
- The play save prompt accepts both `s` and `S` (movement is arrows + keypad
  `8`/`4`/`6`/`2`, not WASD; ADR 0031). It accepts `A-Z`, `0-9`, and `-`, caps
  the stem at eight characters, clears the `SAVED` default on the first
  printable key, and remembers the typed filename even on write error (R13-L4).
- Saved games are written beside the world as `<NAME>.SAV` (the reference writes
  in the current directory); the editor refuses them through `IsSave`.
- `.SAV` restores runtime object/scroll program bytes and `DataPos`
  (`#ZAP`/`#RESTORE`/`#BIND` and `#SEND` positions); pending intra-tick sends are
  not persisted because they are drained before a save can run.
- A zapped label loads as a comment and is absent from `Object::labels`;
  `#RESTORE` still finds it in the raw program bytes. Bound programs share a
  `program_group` and save as negative `DataLen` links pointing to the largest
  earlier sharer (`-1, -2`, DIV-057, ADR 0044, R14-L6).
- `Engine::enter_monitor` switches to board 0 and replaces stat 0's tile with
  `E_MONITOR`; `leave_monitor` restores `E_PLAYER` before switching back.
  `refresh_monitor` re-enters after a title modal: it reasserts the monitor tile
  and clears the message line (`GAME.PAS:1500-1506`). The monitor tile lives only
  in `EngineState::board`, and `Engine::snapshot` restores the player tile while
  `monitor_mode` is set, so `.SAV` files never contain the monitor glyph.
- The title/monitor screen ticks board 0 while `MenuMode::Monitor` (ADR 0052);
  pickers/About/high scores/speed/configure/debug/quit freeze. `Engine::tick_monitor`
  skips stat 0's player work (torch/energizer/board time/game-over) because stat
  0 is the `E_MONITOR` tile. Menu-selected games start paused and unpause on a
  successful move (`GamePaused := true`, `GAME.PAS:1680`).
- Title-board OOP text: one line becomes a bottom-row message
  (`OOP.PAS:850-853`) and multiple lines open a blocking engine text window
  (`OOP.PAS:831-845`). The menu draws both through the play renderers; the
  message stays behind a modal until `refresh_monitor` clears it on re-entry.
  `suspend_monitor` restores stat 0's player tile on every monitor-loop exit,
  and `refresh_monitor` reasserts the monitor tile; `suspend_monitor` checks
  monitor mode internally, and the TUI gates `refresh_monitor` on
  `Engine::is_monitor_mode()`, so a direct-play `--configure` launch never writes
  the monitor glyph into play. Every reference monitor command key
  (`ELEMENTS.PAS:1497-1501`, including `N`) clears the queued title cue
  (`GAME.PAS:1594`), and the speed slider feeds `TickTimeDuration` before the
  next title tick (`1511`, `1158`). See `docs/spec/title-screen-fidelity.md`.
- The first menu frame opens the reference startup About
  (`JustStarted`, `GAME.PAS:1616`, `1488-1489`) through
  `SessionOptions::startup_about`; the binary clears that flag after the first
  TUI session so returning from the editor does not repeat it. The startup
  sequence runs the configuration screen, shows About over a blank
  `WorldCreate` world, then loads the title-only startup world and re-enters the
  monitor (`SRC/GAME.PAS:1488-1497`; ADR 0065). The startup screen and the `A`
  command both skip when `ABOUT.HLP` is absent or empty (`TXTWIND.PAS:626`;
  DIV-063 closed). `--configure` remains a port flag but the menu flow no
  longer depends on it.
- `TextWindowSelect` accepts on Enter, or on Shift+Left/Right (and keypad
  `4`/`6`): `InputUpdate` sets `InputShiftPressed` only for a movement key with a
  delta (`INPUT.PAS:239-242`), and the select loop checks `InputDeltaY` first
  (`TXTWIND.PAS:289-290`). Shift+Up/Down (and keypad `8`/`2`) moves the
  selection and then exits on the Shift flag (`TXTWIND.PAS:362`); every file
  viewer (`Mode::HelpWindow` R13-M2, About, editor `H` help) moves and closes
  without following a `!` link, a picker accepts the new row, and the title
  high-score viewer moves then closes. Shift+PageUp/PageDown pages, Shift+letters
  are no-ops, and a plain letter never closes the high-score viewer. All file
  viewers (OOP windows, `H`/`F`, About, editor `H`, board-list `!-` links) share
  `zztdat::load_linked_help_file` (`*` plain-only, `is_plain_file_name`, 8.3
  fallback, 50-byte cap; R14-M3/M4). `Alt-P` prints the loaded file in the
  help/About/high-score/editor-`H` viewers (DIV-050, R14-M3d).
- Text-window reveal and replacement: `TextWindowDrawOpen` grows a blank
  `StrTop`/`StrText`/`StrBottom` frame and draws the separator, title, and
  content only after it returns (`SRC/TXTWIND.PAS:108-127`, `285`);
  `TextWindowDrawClose` marches `StrTop`/`StrBottom` inward over ten 18 ms steps
  starting at `(0, 18)` while leaving unrevealed/restored rows transparent so
  the underlying board shows through (`:129-145`, R11-6, DIV-106 closed). A
  link's new window waits for the old window's `DrawClose`
  (`SRC/OOP.PAS:842-845`; P8.1), while a `!-FILE` link replaces the contents in
  place without an animation (including editor list `!-FILE` links, R14-H1).
  The two calls only `Delay`, so keys pressed during the 250/180 ms animation
  stay buffered in the single global `InputBuffer` (F2, R13-M5). The title can
  change inside `TextWindowSelect` when the cursor moves onto/off a `!` line;
  that is a title redraw, not a new `TextWindowDrawOpen`, so `same_window`
  ignores the title (F0) and compares explicit `window_id` for `TextWindowEdit`
  (R14-H1).
- Ctrl/Alt+letter is not the letter command: `InputUpdate` maps only the key
  byte (`INPUT.PAS:217-234`), so Ctrl+S is `#19` and Alt+letter is an extended
  key. The play/title/editor handlers ignore Ctrl/Alt+char. The buffered key's
  Shift bit is replaced by the live sample at tick consumption
  (`InputBuffer::set_shift`), so a Shift+arrow tap that ends before the cycle
  walks (I9-2/I9-3, ADR 0057). Ctrl+A/Ctrl+B are extended-key prefixes in DOS
  (`INPUT.PAS:205-208`) and consume the next key; the port maps them to `#1`/`#2`
  without the prefix (DIV-217). The buffer-trim carry is modeled only for play;
  text windows, prompts, and the editor consume one terminal event directly
  (timing-only, DIV-219).
- `zzt-port <world.zzt>` opens the menu; `--play <world.zzt>` starts play
  directly; `.SAV` paths resume directly. Game over/end-game returns to the menu
  (`FlowAction::EndGame`); only the menu's `Quit ZZT?` exits the process.
- The menu's `P` on a `.SAV` reloads `<World.Info.Name>.ZZT` beside the saved
  game, matching `.zzt` case-insensitively. A `.ZZT` is reloaded only when
  `World.Info.IsSave` is set and `DebugEnabled` is false
  (`SRC/GAME.PAS:1636-1641`); a game over does not force a reload. The play loop
  sets `IsSave` only on a successful unpause (and a loaded `.SAV` keeps its
  flag), matching `GAME.PAS:1566`; a normal move does not set it. A failed
  reload keeps the live world (DIV-204).
- The pickers list files beside the loaded world (not the current directory) and
  append `Exit`; entries are sorted case-insensitively. The window shows 16
  content rows and pages by 14, like `TextWindowSelect`; filenames, notices, and
  text windows are sanitized for terminal control characters.
- The game-speed slider stores `TickSpeed` as `0..=8` with default `4`
  (`ZZT.PAS:166`); `1`..`9` select `0..=8` and Left/Right adjust.
  `Engine::set_tick_speed` sets `tick_time_duration = speed * 2` hundredths
  (`GAME.PAS:1511`). The play loop converts that to PIT ticks via
  `timing::tick_period`: speed 0 is uncapped, 1-2 = ~54.9 ms, 3-5 = ~109.9 ms,
  and 6-8 = ~164.8 ms, so the default is ~110 ms (ADR 0053). The title/monitor
  tick uses `TitleMenu::cycle_hundredths` (`TickSpeed * 2`) through the same
  shared `TickTimeCounter`, so it is ~110 ms at default too (ADR 0054). The
  monitor track labels
  are `F....:....S`, derived from the `;FS` suffix in
  `SidebarPromptSlider(false, 66, 21, 'Game speed:;FS', TickSpeed)`
  (`SRC/GAME.PAS:1457`, `458-476`), not `1....:....9` (DIV-154, ADR 0049).
  Shift+movement (including the keypad direction) closes the slider
  (`SRC/GAME.PAS:494`; P8.4/NEW-E); a plain key still adjusts or selects.
- Play input is collected once per cycle (`InputUpdate`, `SRC/GAME.PAS:1589`).
  `tui::input::InputBuffer` accumulates pending keys (cap 15, the BIOS ring's
  scan-code capacity; the full-buffer beep is not modeled, DIV-216), consumes
  the first, and keeps `Copy(buffer, Length - 1, 1)` (the second-to-last
  original entry, or a duplicate of the first when two keys are pending); the
  rest are dropped. Paused/modal/text-window input is immediate, and a key
  carried into an open text window is consumed as window input (ADR 0053).
- `E_LINE` glyphs count an out-of-board neighbor as `E_BOARD_EDGE`:
  `WorldLoad` fills the border with `TileBoardEdge` (`SRC/GAME.PAS:292-297`)
  and `ElementLineDraw` counts `E_LINE`/`E_BOARD_EDGE` (`SRC/ELEMENTS.PAS:398-411`).
  Keep the `NeighborDeltaX`/`NeighborDeltaY` order and `LineChars` bitmask
  (`SRC/GAME.PAS:97-98`, `107`); `engine::screen::dynamic_character` (called by
  `board_cell` → `glyph_for`, which backs `tile_glyph` and the board buffer)
  maps an out-of-board `state.tile(...) == None` to the edge element
  (DIV-155, ADR 0049).
- Shift+arrow returns `FlowAction::ShootDir(dx, dy)` and updates `last_direction`
  before shooting; Space uses `last_direction` (`ELEMENTS.PAS:1351-1355`). A
  passage teleport sets the one-shot `take_passage_paused()` signal and the TUI
  pauses (`GAME.PAS:1348`). The title `|` prompt uses `MenuMode::DebugPrompt`,
  applies `Engine::debug_command`, clears the old monitor cue, and keeps the
  prompt's completion cue (DIV-095 closed, ADR 0053). Speed 0 busy-loops because
  it has no wait.
- About reads `ABOUT.HLP` through `zztdat::load_resource` (DAT first, then a
  plain file) and skips an absent or empty resource; there is no built-in
  attribution fallback (DIV-063, P8.2). `E` is offered for `.ZZT` worlds unless
  `zzt.cfg` disables it; `E` on a saved game reaches the live `IsSave`/`SECRET`
  gate and silently opens a blank editor world (DIV-203), while "Can not edit"
  belongs only to the editor `L` path.
- `TuiOutcome::Edit` hands off through `SessionState` (ADR 0064): the terminal
  restores before the editor runs on the live in-memory `World`, and
  `SessionState::resume_from_editor` carries all process globals (including
  `sound_enabled`, `debug_enabled`, `audio_probe_failed`, `RandSeed`, and
  `TickTimeCounter`) back into the TUI without re-reading disk.
- The editor stat editor runs the reference sequential field prompts
  (`EditorEditStat`, `EDITOR.PAS:396-524`): Enter accepts and copies the stat by
  ID, Esc cancels and removes a newly added stat, and a newly added stat is kept
  on accept. The reference panel has no Text/Done rows; the category/name rows
  are reference-derived (`REF-EDITOR-023`).
- Runtime stat removal shifts `board.stats` immediately (`RemoveStat`,
  `GAME.PAS:927-969`, ADR 0043), so `.SAV` snapshots and board close serialize
  the compact live stat array directly.
- Editor and `.SAV` writes use `fsutil::write_atomic`: symlinks and non-regular
  targets are refused, bytes go to a `create_new` temp file with a short name,
  the target's permissions are preserved, and the temp file is renamed into
  place.
- The name-entry preview scrolls to the pending `-- You! --` rank; the
  high-score display reserves one row when a save error is shown.
- `StringPrompt` clears its buffer on the first printable key before mode
  filtering and clears `first_key` after ignored keys (`GAME.PAS:579-604`).
- Editing the board-info title closes the info window (`EDITOR.PAS:299-306`).
  Esc in `Save first?`/`Save world:` cancels the outer quit/load; `N` proceeds
  without saving.
- Editor list pickers model `TextWindowSelect`: Esc rewrites the key to accept
  and sets `TextWindowRejected` (`SRC/TXTWIND.PAS:363-366`). `EditorSelectBoard`
  callers ignore the flag and take the highlighted row
  (`SRC/EDITOR.PAS:1105-1108`); the passage `None` row 0 still cancels
  (`485-487`, `880-882`), and the editor `L` world picker honors the flag
  (`SRC/GAME.PAS:862`) (DIV-183).
- The play sidebar draws the reference's border in local column 0; local column
  `n` is absolute column `60 + n`, matching reference `VideoWriteText` x values
  (`GAME.PAS:112-115`, `1422-1455`). Blank cells and the border use `$11`; each
  segment keeps its reference attribute (ADR 0031).
- `zzt-port` with no arguments resolves `TOWN.ZZT` (or the first line of
  `zzt.cfg`) beside the working directory, case-insensitively. A path-bearing
  configured name (`WORLDS/TOWN`) resolves beside that path; symlinked config
  and world files are followed. `resolve_world` returns a typed `WorldNotFound`
  with the world name and directory sanitized; the startup path falls back to a
  blank `WorldCreate` world (ADR 0065). Explicit world arguments strip a
  trailing three-character extension and resolve `<stem>.ZZT`
  (`ZZT.PAS:47-50`, `GAME.PAS:711`), so `zzt-port DEMO` loads `DEMO.ZZT`;
  `.SAV` arguments still resume directly.
- `zzt.cfg` parsing accepts CRLF/LF/CR, strips a UTF-8 BOM, and trims ASCII
  whitespace (a documented robustness divergence). The second line
  (registration) is retained in `StartupConfig`; the configuration screen shows
  `Version  3.2` when present, and the order form remains deferred. The
  configured world name gets `.ZZT` appended unconditionally, as in the
  reference (`GAME.PAS:711`), so a `zzt.cfg` containing `TOWN.ZZT` resolves
  `TOWN.ZZT.ZZT` (DIV-059).
- The menu's editor gate hides `E` and reports `The editor is disabled` when
  `zzt.cfg` starts the world name with `*`; `--edit` bypasses the gate as an
  explicit port extension. `zzt.cfg` applies to every launch, but an explicit
  world path still overrides the configured world.
- A `.BRD` is a little-endian `i16` length followed by one board record (the
  same bytes `serialize_world` writes after each board length: name, RLE tiles,
  `BoardInfo`, stats, data). Import reads only the length-bounded record
  (`EDITOR.PAS:546-550`), replaces the current board, and zeroes all four
  neighbors (`EDITOR.PAS:558-561`); a bad length, short read, corrupt record, or
  over-cap stat count is `InvalidBoardFile` and leaves the board untouched
  instead of blanking it like the reference. Import sets `was_modified` so
  quitting prompts to save; the reference does not set `wasModified` there.
  Export preserves board trailing bytes (the port's general policy).
- `.BRD` and `.HLP` names resolve case-insensitively beside the loaded world
  (or the working directory when the editor has no path). This differs from the
  reference's working-directory lookup.
- `.HLP` reads accept CRLF, LF, and lone CR; writes always use CRLF
  (`TXTWIND.PAS:518-617`). A missing help file opens as an empty window so `!`
  can create it; an unreadable file reports an error instead (safer than the
  reference `Reset` failure). Saving writes to the resolved stored-case path,
  preserving the existing file's case on case-sensitive filesystems.
- `SavedBoardFileName` defaults to `TEMP` (`ZZT.PAS:169`), survives loads/new
  worlds, and is carried by `SessionState` across editor opens (ADR 0064,
  DIV-197); the first `T` prompt starts with `TEMP`.
- The editor debug prompt (`?`) upper-cases input; a leading `+` sets and `-`
  clears a world flag, and `HEALTH`/`AMMO`/`KEYS`/`TORCHES`/`TIME`/`GEMS`/`DARK`/
  `ZAP` follow `GAME.PAS:1382-1403`. `DARK` is set by the prefix (plain `DARK`
  sets it), not toggled. `DebugEnabled` is the process-global carried by
  `SessionState` (`ZZT.PAS:167`, `GAME.PAS:1380`; ADR 0064); the editor refreshes
  it from `?` (including Esc) and it survives loads/new worlds and the
  TUI/editor handoff. Setting `DEBUG` lets the editor's `L` load saved games and
  `SECRET` worlds (`EDITOR.PAS:736-749`), while a world file's `DEBUG` flag alone
  does not enable the gate. Debug writes do not set `was_modified`.
- The editor and in-game `?` prompts share `debug::DebugInput::parse`. The
  editor no longer reports a `Debug: ...` message (DIV-070, P7.7); the reference
  `GameDebugPrompt` only clears and updates the sidebar (`GAME.PAS:1405-1408`).
  The in-game prompt has no message of its own. Debug writes do not set
  `was_modified` or `IsSave`.
- An erased `+`/`-` leaves an empty accepted debug buffer. Turbo Pascal
  `input := ''` rewrites only the length byte, so the stale `input[1]` still
  holds the character last written at position 1 and `GameDebugPrompt` runs
  `WorldSetFlag('')` / `WorldClearFlag('')` (`GAME.PAS:1360`, `1369-1377`,
  `600-608`). Backspace and an Esc restore of the empty old buffer do not
  overwrite that byte. The play, title, and editor prompts track it; letters do
  not become a flag change, and no typing leaves it 0. An open flag slot already
  matches `WorldGetFlagPosition('')`, so the write is a no-op, while a full array
  overwrites slot 10 (O4-10).
- The in-game debug prompt is a modal eleven-column text window; it opens only
  while playing (the paused branch does not run `ElementPlayerTick`), freezes
  ticks, and follows `PromptString` clear/delete/cancel/accept rules.
- `DebugEnabled` is process-global in the reference (`ZZT.PAS:167`) and is
  carried by `SessionState` across the TUI/editor handoff (ADR 0064); the engine
  refreshes it from `debug_command` (`GAME.PAS:1380`). A world's `DEBUG` flag or
  an OOP `#SET`/`#CLEAR` does not update it until `?` runs. When set, the title
  menu's `P` keeps the live game instead of reloading the `.ZZT`, matching
  `GAME.PAS:1636-1645`; a game over does not force a reload. The cached value
  survives menu play/restore and the editor handoff; only a new process starts
  false.
- The debug play sidebar shows the portable `m<free stat slots> ` substitute for
  `m<MemAvail> ` (ADR 0024), and sound is scheduled as terminal-bell cues (ADR
  0025); `ZAP` and `DARK` record the reference `BoardDrawTile`/
  `TransitionDrawToBoard` calls in the draw log, and the play board renders that
  buffer (ADR 0061).
- In-game `H`/`F` help files resolve through `ZZT.DAT` first and then beside the
  loaded world (or the working directory without a world path),
  case-insensitively; a missing or empty resource opens no window, matching
  `TextWindowDisplayFile`'s `LineCount > 0` guard. Help windows show 15 content
  rows, page by 14, keep the selected line visible while scrolling by first
  visible line and clamping so content stays on screen (the reference centers
  `LinePos`), and freeze ticks. `$` heading markers are stripped and centered;
  `!` lines draw the `#16` marker in `$1D` with the post-`;` text in `$1F`, and
  `:` lines draw the post-`;` text in `$1F` (ADR 0038). Enter follows `!` links;
  Enter on a plain line and Esc close.
  Help lines are truncated to 50 characters like `TTextWindowLine`; following a
  file link resets the selection to the first line; an empty `!` pointer is a
  `:` label search; the selected row uses a full-width `»`/`«` arrows row; and
  `<stem>.TXT` printouts are UTF-8 rather than CP437 bytes.
- Enter on a `!` line follows the link: `!-file;text` opens the file (append
  `.HLP` when there is no dot, strip a leading `*`, resolve case-insensitively
  beside the world; only plain file names are accepted, and a missing or empty
  file closes the window) and `!label;text` jumps to the first case-insensitive
  `:label` prefix (no match closes). The selected row is bracketed with `»`/`«`
  and the title becomes `«Press ENTER for more info»` while a link is selected.
- `Alt-P` writes `<stem>.TXT` beside the world through `fsutil::write_atomic`
  instead of the DOS `Lst` printer: centered `$` headings, `!`/`:` text after
  `;`, ten-space indent for other lines, and a trailing form feed. `ORDER.HLP`
  printouts omit the reference `OrderPrintId` registration line.
- `B` toggles `sound_enabled`, updates `ui.audio.set_enabled` immediately before
  draining (`S10-5`), clears `EngineState::sounds` and the active audio queue,
  and refreshes the sidebar (` Be quiet`/` Be noisy`). Pitched `#PLAY`/element
  cues run on the `cpal` callback's 18.2 Hz PIT sequencer (with terminal-bell
  fallback), and `SessionState` carries `sound_enabled` and `audio_probe_failed`
  across menu/play/editor handoffs (ADR 0028/0053/0064). The reference paused
  branch does not run `ElementPlayerTick`, so `H`/`F`/`B` are no-ops while
  paused.
- The play sidebar now draws T/Torch, B/sound, H/Help, Shift+arrows/Shoot, and
  S/Save game in addition to movement/P/Q, using the 20-column mapping in ADR
  0007 (local column `n` is absolute column `60 + n`).
- `src/textfile.rs` owns DOS text-file line handling shared by editor `.HLP`
  editing and in-game help; `fsutil::resolve_case_insensitive` is the shared
  DOS-style name matcher and `fsutil::asset_directories` gives the asset read
  order (beside the world, then the working directory). Keep new asset/`.HLP`
  display lookups on these helpers; the editor's `.BRD` transfer and edited
  `.HLP` files use `Editor::working_directory` (the DOS current directory,
  DIV-210).
- `ZZT.DAT` is a read-only resource container: a fixed 1,322-byte header
  (`i16` entry count, 24 Pascal `string[50]` name slots of 51 bytes, then 24
  little-endian `i32` offsets) followed by Pascal-string entry lines terminated
  by `@`. `src/zztdat.rs` clamps corrupt counts to 24 and name lengths to 50,
  treats short/empty/negative headers as absent, rejects files above 16 MiB or
  directories and special files, decodes names through CP437, and keeps the `@`
  line as a trailing empty line (`TXTWIND.PAS:576-592`). The last duplicate entry wins,
  and only a complete one-byte `@` line terminates an entry. Symlinks to regular
  files are followed; directories and other special files are rejected. Help
  lines are truncated to 50 characters, and an entry lacking `@` stops at EOF
  without the reference's extra uninitialized line.
- In-game help resolves `ZZT.DAT` case-insensitively beside the world, then in
  the working directory, before a plain `.HLP` beside the world, then in the
  working directory; `!-*file` strips `*` and skips the container. A matching
  entry with an unreadable offset closes the window instead of falling back
  (ADR 0059, DIV-018/DIV-048). The editor's `.HLP` editor stays plain-file only
  because the reference passes `*` there (`EDITOR.PAS:1029`).
  `zztdat::load_resource` is the shared loader for every DAT-then-plain lookup;
  keep new resource reads on it.
- Saved-game and high-score reads use the same beside-world-then-working-directory
  order: `tui::high_scores::load_high_scores` tries `<World.Info.Name>.HI` beside
  the world first, `tui::menu::saved_game_entries` lists `*.SAV` beside the world
  first, and a saved game's `P` reload resolves `<World.Info.Name>.ZZT` beside
  the saved game then in the working directory (`SRC/EDITOR.PAS:943-954`,
  `SRC/GAME.PAS:844-855`, `1636-1637`; ADR 0060, DIV-049). Writes stay beside the
  world: `saved_game_path` and `high_score_path` are the only write targets. A
  present-but-unreadable beside-world `.HI` resets the table instead of falling
  through to the working-directory copy.
- The About window reads `ABOUT.HLP` through `zztdat::load_resource`, strips
  `$`/`!`/`:` markers through `textfile::format_help_line`, and truncates lines
  to 50 characters (`TTextWindowLine`, `TXTWIND.PAS:35`). An absent or empty
  resource opens no window; there is no built-in attribution fallback
  (DIV-063, P8.2). The lines are loaded once when the window opens and cached
  until it closes.
- Plain `ABOUT.HLP`/`END*.MSG` fallback files must be regular files (symlinks to
  regular files are followed); empty files, directories, FIFOs, and other
  special files are treated as absent.
- `END1.MSG`..`END4.MSG` are selected from `SystemTime` subsecond nanos (the
  reference uses `Random(4)`), read from `ZZT.DAT` first (beside the world, then
  the working directory) and then a plain file beside the world, then the
  working directory. `main` prints them after the TUI restores the terminal; the
  `Press any key to exit...` wait runs only for an unregistered build when stdin
  is a terminal, and briefly enables raw mode so any key works. The registered
  banner prints without waiting (`ZZT.PAS:186-192`). The output is plain text, without the
  reference's per-blank-line color decrement. A matched END entry with zero
  readable lines prints nothing and skips the wait; the reference still waits
  inside the matched-entry branch (`GAME.PAS:1726-1730`). The port prints at the
  current cursor without clearing the screen; the reference clears (`ZZT.PAS:184`)
  and draws the prompt at row 24, column 28 (`GAME.PAS:1726`).
- A registration name in `zzt.cfg` prints the reference
  `Registered version -- Thank you for playing ZZT.` banner instead of an END
  message. The `Game Configuration` screen shows `Version  3.2` when a
  registration name is present (`SRC/ZZT.PAS:95-98`, ADR 0030).
- The debug play sidebar shows `m<free stat slots> ` at row 4, local column 9
  when `DebugEnabled` is true (`GAME.PAS:1142-1144`); local column 9 is absolute
  column 69 because the sidebar border is at column 60. The reference shows Turbo
  Pascal `MemAvail` bytes; free stat slots are the documented substitute. Dead
  stat slots count until a board close/change compacts them; `Engine::snapshot`
  compacts only the saved copy, so saving does not change the live figure. The
  monitor and editor sidebars do not show the readout; tests pin their row 4.
- `#PLAY` patterns are parsed by `sound::SoundPattern::parse` into reference
  tone/duration bytes; element effects use `SoundRequest::from_bytes` over the
  same raw pairs. The TUI turns each non-rest note or drum into one terminal bell
  (BEL), so the substitute has no pitch or volume and is silent in terminals with
  the bell disabled. The parser mirrors `SoundParse` (`SOUNDS.PAS:223-339`),
  including byte truncation of durations and a zero duration consuming one tick.
- `SoundQueue` applies `SoundQueue` (`SOUNDS.PAS:60-79`) priority semantics:
  an idle buffer is replaced; priority `-1` `#PLAY` appends while playing when
  the remaining buffer plus the new pattern is at most 127 pairs; priority
  `>= 0` replaces a playing buffer only when the current priority is not `-1`
  and the new priority is at least the current one; other requests are dropped.
  Every append first drops the already-played prefix (`Copy(SoundBuffer,
  SoundBufferPos, ...)`; `SoundBufferPos := 1`, `71-75`), so the buffer only
  holds unplayed bytes. A replace keeps 127 pairs plus the lone tone of the
  128th pair; the append guard counts bytes (`2 * unplayed pairs + lone byte +
  2 * new pairs < 255`), and an accepted append into an odd buffer shifts the
  appended pattern by one byte (`199-212`). The output's `position_for` reports
  the absolute started count since the last replace, not the post-compaction
  index, so the queue can compute the unplayed pair count; keep that counter
  monotonic across `Sequencer::compact`. Requests queued in one engine tick are
  applied in queue order when the TUI drains them.
- The game's sound sequencer lives in the `cpal` callback (`Sequencer` in
  `src/sound.rs`), one duration unit per 54.925 ms PIT tick, so game speed does
  not change tempo and playback continues through pause, modals, and text
  windows. The main thread pushes whole replace/append batches through a
  lock-free SPSC command ring and reads the callback's `SoundIsPlaying`/
  position; do not publish a partial batch (the callback could see a replace
  before its steps). The bell fallback runs the same sequencer in the TUI loop
  at the same unit and caps poll timeouts. Only the too-small overlay freezes
  output. `B` clears both `EngineState::sounds` and `PlayUi::sound`.
- `Engine::advance_board_time(hsecs)` owns the time-limit block: it advances the
  runtime wall-clock stand-in first, then returns without firing when
  `TimeLimitSec <= 0` or health is `<= 0`, adds at most one second per call, and
  drops whole seconds beyond the first after a long stall. `BoardTimeHsec` is the DOS timestamp of the last fire
  (`sec * 100 + hSec`, `0..=5999`); the port compares
  `(now - BoardTimeHsec) mod 6000` against 100, stores `now`, and wraps at a
  minute, matching `SoundHasTimeElapsed` (`SRC/SOUNDS.PAS:168-178`). The runtime
  clock (`EngineState::board_clock_hsec`) is not part of `.SAV`; it starts from
  the saved timestamp so a reference-written save keeps its phase (DIV-093,
  ADR 0055). It warns at `TimeLimitSec - 10` and damages through `DamageStat(0)`
  past the limit. The TUI supplies real elapsed hundredths from
  `timing::BoardClock` (an injectable DOS wall-clock stand-in, ADR 0056) and calls
  `Engine::tick_with_board_time(hsecs)`, which runs the
  torch/energizer countdowns first and then the time block, matching
  `ElementPlayerTick` order; it returns before the stat loop when the time block
  sets a re-enter pause, and breaks the stat loop if a stat tick sets one.
  `BoardClock::take_hsecs` advances by whole hundredths so sub-millisecond time
  is preserved. The DOS wall clock keeps running while paused, in a modal, on the
  title/menu screen, or dead (`SRC/SOUNDS.PAS:156-182`), so the play loop takes
  the elapsed hundredths on the next live cycle instead of discarding them; the
  engine advances `board_clock_hsec` before the `TimeLimitSec`/health guard, so
  the first check after a frozen gap or revival fires once and stores the current
  timestamp, and death/untimed intervals survive until that check (DIV-092 closed
  under ADR 0056). Only the port-only too-small overlay calls `BoardClock::discard`.
- `Engine::move_player` sets `move_cancelled` when a touch zeroes the input
  delta (board edge, passage, transporter; `ELEMENTS.PAS:649-650`, `1090-1095`,
  `1251-1252`); the TUI treats those moves as unsuccessful for `IsSave` and
  keeps a paused game paused. An invalid transporter queues no sound and reports
  `Moved` without changing position, matching the reference's delta
  cancellation.
- The reference `Sound(110)` movement blip is a direct Turbo Pascal Crt speaker
  frequency, not a `SoundFreqTable` tone byte; ADR 0038's silent-blip decision
  was a misreading. The port plays a direct 110 Hz one-millisecond pulse when
  `SoundEnabled and not SoundIsPlaying`, on walkable and blocked moves, but not
  in the paused branch or after a touch clears the delta (ADR 0053). It has no
  terminal-bell fallback.
- `EngineState::take_reentered` is a one-shot signal set by `DamageStat(0)` when
  `ReenterWhenZapped` teleports the player; the TUI pauses the flow after a move
  or tick (`GAME.PAS:1192`). A successful continued move clears it before the
  TUI consumes it, matching the reference unpause (`GAME.PAS:1544-1567`). Do not
  treat it as persistent state.
- `SoundBlockQueueing` is owned by `EngineState` and set at the stat-0/clone
  health-zero call site from the cycle-start health (`SRC/ELEMENTS.PAS:1340-1349`).
  `queue_sound`/`queue_play`/`queue_play_at` drop requests while it is set, so the
  death tick's cue and later-stat sounds play and the next stat-0 tick is silent
  (`SRC/SOUNDS.PAS:62`). `Engine::enter_monitor` clears the staged queue and
  resets the flag when play exits (`SRC/GAME.PAS:1594`, `1607`); revival does not
  unblock. `SoundQueue::block_queueing` remains the drained-request guard and
  `PlayUi::clear` resets it on leaving play.
- The editor's `PauseOnError` queues `s004x114x9` with priority 1 through
  `SoundQueue` and blocks for the reference `Delay(2000)` on a saved-game or
  `SECRET` load refusal on the `L` path. The independent sound clock plays the
  cue while the editor thread sleeps. The process-global `SoundEnabled` carries
  across the monitor/editor handoff; while false, the port does not open the
  device or queue the cue but still runs the delay. If audio is unavailable or
  fails, it rings one bell. I/O and parse errors stay silent. After the pause,
  the reference's `WorldUnload; WorldCreate` reset runs
  (`SRC/EDITOR.PAS:736-749`), clearing the refusal text and returning the editor
  to a blank world.
- `src/audio.rs` owns `cpal`; `PitchPlayer::new` returns a typed `AudioError` and
  the TUI switches permanently to terminal bells on initialization, direct
  `play_step`/`play_blip`, or stream failure; game-program playback failure is
  observed through `is_failed` after `replace`/`append`. Tests use
  `PitchPlayer::null` or `with_sink`; no test opens a real device.
- `note_frequency` indexes the verbatim reference `SoundInitFreqTable` for tones
  `0..=239` (`SOUNDS.PAS:88-103`): octave `tone >> 4`, semitone `tone & 0x0F`,
  only octaves 1..=14 and semitones 0..=11, `u16` wrap values, and silence for
  zero entries. Do not recompute the table with `f64`: the reference build rounds
  octave boundaries down (`C3=255`, `C5=1023`, `C10=32767`) while `f64` rounds
  tones 80/160/176 up (DIV-103 is `CLOSED`); `#PLAY` clamps octaves to 1..=6.
  `drum_sequence` maps `240..=249`; drums 4, 5, 8, and 9 use the reference TP7
  `Random` calls at the `SOUNDS` unit-init seed 0, in reference order (4, 5, 8,
  9), built at compile time so they do not consume the play RNG (DIV-029 is
  `CLOSED`); drum 3 is fourteen zero entries.
- The audio callback performs atomic loads/stores and a compare-exchange; it
  never allocates, locks, or logs on targets with native 64-bit atomics. Atomics
  hold direct-step frequency/remaining/drum state, pause/failure/enabled state,
  the fixed-point phase, the SPSC command ring cursors, and the published
  `SoundIsPlaying`/position/generation. The callback owns a `Sequencer` and a
  fixed-point PIT accumulator; it emits a 0.1-amplitude square wave, duplicates
  mono samples to every channel, prefers `F32` at the default sample
  rate/channels, and falls back to the bell when no `F32` config exists. The
  direct path decrements remaining samples with a compare-exchange so a
  concurrent `clear` cannot underflow.
- Playback runs on the 54.925 ms PIT clock, so drums are not truncated by the
  game tick and speed 0 does not change tempo. Audio keeps playing through
  pause, modals, text windows, and the monitor screen; only the port-only
  too-small overlay pauses output. `B` and leaving play clear the player; game
  over lets the death cue finish and then blocks new requests. `SoundEnabled` is
  applied globally through `AudioSink::set_enabled`.
- Keep `sound` parsing/queue rules/sequencing in `src/sound.rs`; the `cpal`
  callback owns the `Sequencer` and the TUI drains the engine queue into
  `SoundQueue`. The terminal bell is the fallback for failed/unavailable audio
  and runs the same sequencer on a main-thread PIT clock. The movement click is
  a direct 110 Hz pulse (ADR 0053).
- `src/tui/config.rs` is terminal-free; `GameConfigScreen::open` records the
  current session mode, `C`/`M` update it immediately, Enter accepts, and Esc
  restores the previous mode. The screen is session-only and is not written to
  `zzt.cfg`. Esc returns to the menu or direct play; the reference
  `VideoConfigure` returns false and `GameConfigure` sets
  `GameTitleExitRequested`, exiting the game. The footer keeps the reference
  `Press ESC to abort` wording (`SRC/ZZT.PAS:122-126`).
- The configuration screen writes ` Game Configuration ` at 0-based index 29
  (reference `GOTOXY(30, 7)`, `SRC/ZZT.PAS:106-107`) and draws the video prompt
  in reference LightGreen (`SRC/ZZT.PAS:122`, `SRC/VIDEO.PAS:326`). The
  controller prompt/note and the `Current:`/help rows are port additions, so
  their row placement differs from the DOS `Window(1, 8, 80, 23)` flow.
- `--configure` no longer forces a `.SAV` into the monitor menu: a `.SAV` or
  `--play` launch opens the screen and then starts play without entering the
  monitor (`configure_then_play`/`start_play_after_configuration` in
  `src/tui/mod.rs`). A `.ZZT` path or no argument opens the menu after the
  screen. `--configure --play <world>` is accepted; a flag-shaped path after
  `--play`/`--edit` is a usage error.
- `VideoMode`/`RenderOptions`/`BlinkMode` live in `src/tui/render.rs`;
  `bw_attribute` implements `VideoWriteTextBW80` (`SRC/VIDEO.PAS:174-186`) and
  `dos_style` maps color mode to `CGA_PALETTE` (the exact IBM CGA RGB table) or
  monochrome to DOS grayscale (black `0`, light gray `170`, white `255`). Keep
  new TUI styles on `dos_style` so both modes stay consistent. Production entry
  points use `RenderOptions::detected(video)`; tests use
  `RenderOptions::portable(video)`/the default so palette and screen hashes stay
  deterministic. Text-window frames use `$0F`, titles `$1E`, and content `$1E`
  (`SRC/TXTWIND.PAS:119-125`, `155-186`); the too-small overlay follows the
  pending configuration mode via `TitleMenu::display_video_mode`.
- The configuration screen clears and draws the full 80x25 terminal (no board or
  sidebar) like `GameConfigure`. The original `C` menu command was removed on
  2026-11-09 because the reference title menu has no such command; `--configure`
  avoids forcing the screen on every launch.
- The session video mode lives in `TitleMenu` and `SessionOptions`; it survives
  menu/play transitions and is carried across an editor handoff through
  `TuiOutcome::Edit { path, video_mode }`. The editor renders with the session
  mode through `editor::ui::run_with_options`; `--edit` still starts in color.
- Play, monitor, and editor sidebars use the reference `$11` blue
  background/border and per-segment attributes in color mode
  (`SRC/GAME.PAS:112-115`, `1422-1482`; `SRC/EDITOR.PAS:89-143`). Monochrome
  maps `$11` to light gray on black through `VideoWriteTextBW80`; `$1F` becomes
  white on light gray.
- `--configure <saved.sav>` needs the actual `.SAV` path. Saved games are
  written beside the world, so
  `cargo run -- --configure tests/fixtures/SAVED.SAV` resumes directly; a bare
  `SAVED.SAV` at the repository root errors with
  `saved game I/O failed: The system cannot find the file specified`. This is a
  path issue, not a code bug. The manual test creates
  `tests/fixtures/SAVED.SAV`; it is a generated artifact, not a committed
  fixture, so keep it untracked or delete it after testing.
- Both `s` and `S` open the save prompt during play; WASD no longer moves.
  Movement is arrows plus keypad `8`/`4`/`6`/`2` in play and the editor,
  matching `InputUpdate` (`INPUT.PAS:217-234`) and `UpCase(InputKeyPressed)`
  (`ELEMENTS.PAS:1407`, `1435`). The editor help overlay lists the keypad keys.
- The play/monitor/editor sidebars use the reference `$11` blue
  background/border and per-segment `$1F`/`$1E`/`$70`/`$30`/`$1B`/`$16`
  attributes. The monitor `C` Configure row was removed on 2026-11-09. The debug
  readout uses `$1E`, and text-window content uses `$1E`.
- The editor renders in color or monochrome through `RenderOptions`; it follows
  the session mode across a menu handoff and starts in color for `--edit`. The
  message line keeps its bright yellow color-mode highlight and uses
  black-on-light-gray in monochrome.
- OOP multi-line text lives in `EngineState::text_window` (`TextWindow`), not the
  old `texts` queue. `OopHost::show_text` takes the source `StatId`; a bare `@`
  title becomes `Interaction` even for a scroll, while only a program with no
  `@` line keeps the caller's `Scroll`/`Interaction` default
  (`SRC/OOP.PAS:831-841`, `SRC/ELEMENTS.PAS:1035`). Lines are truncated to 50
  characters and capped at 1,024; a one-line message passes through
  `TTextWindowLine` (`string[50]`) and is cut to 50 (`SRC/TXTWIND.PAS:35`;
  T1/T2, P8.5). `!label`/`!object:label` are
  sent through `OopSend` by `Engine::send_text_window_link`; the TUI resolves
  `!-file` through `GameFlow::load_linked_file` and then calls
  `Engine::text_window_set_file`. Text windows stay modal and freeze ticks/audio.
- Messages are engine state: `EngineState::display_message(ticks, text)` replaces
  or clears the `E_MESSAGE_TIMER` stat at `(0, 0)` (cycle 1), sets
  `P2 := ticks div (TickTimeDuration + 1)`, and writes `Board.Info.Message`.
  The timer's `Under` is the `E_BOARD_EDGE`/`$00` border tile, not
  `E_EMPTY`/`$0F` (`SRC/GAME.PAS:907`). `TickTimeDuration` follows the speed
  slider through `Engine::set_tick_speed` (`speed * 2` hundredths,
  `GAME.PAS:1511`). `DisplayMessage` does not draw the message line; the line
  appears when `ElementMessageTimerTick` writes it with the pre-decrement `P2`
  (`SRC/ELEMENTS.PAS:67-68`). `EngineState::message_line_p2` records that value,
  and `Engine::message_state()` returns `None` until the first timer tick, then
  `(message, 9 + (P2 mod 7))`. The TUI and snapshot harness start the line at
  `(60 - Length(Message)) div 2`, not by centering the padded string.
  `Engine::tick_with_board_time` advances the timer because `(0, 0)` is outside
  the tile grid; a timer appended during the stat loop ticks in its creation
  cycle (the post-stat-loop tick matches `BoardAttack`'s `CurrentStatTicked`
  decrement, `SRC/GAME.PAS:1233-1234`, `1570-1576`). Expiry removes the timer
  stat immediately via `RemoveStat` and clears `Board.Info.Message`.
- Text windows block the reference's cycle: `TextWindowSelect` runs inside the
  tick proc (`SRC/TXTWIND.PAS:273`, `SRC/OOP.PAS:843`), so the remaining stats
  tick in the same cycle only after the window closes (`SRC/GAME.PAS:1570-1591`).
  `EngineState::cycle_resume` and `WindowOrigin` (ADR 0068) record the exact
  interrupted site (`StatZeroScrollTouch`, `PausedScrollTouch`, `ObjectOrClone`,
  `Monitor`, `BoardEdgeScroll`) so closing resumes in place without advancing
  the tick counter or re-ticking earlier stats.
- Star tile color advances at every reference draw, including `AddStat`'s
  creation draw (`SRC/GAME.PAS:922-923`): `ElementStarDraw` increments the tile
  color and wraps `> $0F` to `$09` (`SRC/ELEMENTS.PAS:669-675`), so a freshly
  created star starts at `$09`, not `$0F`. `EngineState::add_stat` calls
  `cycle_star_color` for `E_STAR`; the renderer is a pure read and does not
  advance the color per frame.
- The game-over message is a `DisplayMessage(32000, ...)` timer shown only while
  no timer exists (`SRC/ELEMENTS.PAS:1345-1346`). `is_game_over` is health-only;
  `#ENDGAME` zeroes health, so a later `#GIVE HEALTH` revives the game. The old
  `EngineState::ended` field is gone. `#ENDGAME` records no sidebar write, so the
  80x25 `ScreenBuffer` keeps the pre-death health until the next
  `GameUpdateSidebar` (`SRC/GAME.PAS:1091-1134`, DIV-160). Do not add a frozen
  health field: the rebuild uses live health, and the stale cell comes only from
  the buffer.
- The sidebar prompt overlays record their reference open clears as base-screen
  writes (`SidebarPromptYesNo` rows 3-5, `SidebarPromptString` rows 3-5,
  `GameDebugPrompt` rows 4-5), so a stale `Pick a command:` cannot show behind a
  prompt. The monitor exit's `SidebarClearLine(5)` stays in the buffer while a
  modal blocks `GamePlayLoop`; rebuild the monitor sidebar only on a loop
  re-entry or a screen change, not on a modal open or modal-to-modal key
  (`SRC/GAME.PAS:611-644`, `1354-1409`, `1503-1506`, `1600-1601`, DIV-158).
  The speed screen is the exception: `SidebarPromptSlider(true, 66, 21, ...)`
  rewrites rows 21-23 and the marker on every key, so record those cells with
  `Engine::record_speed_slider` and drain; do not rebuild the monitor sidebar
  (that would restore `Pick a command:` at row 5).
- The text-window snapshot is the reference region (screen rows 3-21, columns
  5-54), not the whole board (`SRC/TXTWIND.PAS:114`, `139-142`). The buffer never
  receives window draws, so the narrower restore is behaviorally equivalent; do
  not widen it back without a reference reason.
- `#GIVE`/`#TAKE` use checked signed-16-bit arithmetic and apply only when the
  result stays non-negative; otherwise the interpreter runs the inline failure
  command. `#PUT`/`#CHANGE`/`#BECOME` with an empty tile word place
  `E_BOARD_EDGE` (1); unknown non-empty words still report `BadObjectKind`.
- Duplicators copy the live `Object` program/cycle/step/position, not the
  serialized stat, and allow copies while `stats.len() <= MAX_STAT + 24` (175
  records). The copied tile color composes from the target's `PlaceableOnTop`
  like `AddStat`. `BOMBED` is sent to in-radius objects/scrolls before bomb
  damage (`SRC/ELEMENTS.PAS:1266-1300`); objects and scrolls are not
  destructible, so they survive to run the label.
- Saved-game restore vs `begin_play`: `Engine::load_game` mirrors the reference
  `R` path (`GameWorldLoad('.SAV')` -> `WorldLoad`/`BoardOpen` -> `BoardChange`
  -> `GamePlayLoop(true)`) and does not call `BoardEnter`
  (`SRC/GAME.PAS:1659-1665`, `270-276`, `1307-1319`, `1416-1509`; ADR 0063), so
  it preserves the saved `BoardTimeSec`/`StartPlayerX/Y`, skips the dark-room
  hint, and resets stat 0's tile. `begin_play` is the `P`/board-entry path and
  does call `BoardEnter`. The `Message*NotShown` flags persist across menu loads
  because `ResetMessageNotShownFlags` runs only in `WorldCreate`
  (`SRC/GAME.PAS:331-335`, `SRC/ELEMENTS.PAS:1503-1516`).
- M37 oracle harness: the `.state` `tick` record is the trace checkpoint
  argument, not the reference `CurrentTick` (the first `GamePlayLoop` call is a
  prime call that increments `CurrentTick` without ticking stats). The oracle
  calls `BoardEnter` after `BoardChange` for the dark hint and start position,
  starts its cycle loop at `TraceTick`, parses the seed as a `cardinal`, and
  does not reapply `TickSpeed * 2` every cycle: the startup value persists, and
  `ElementPlayerTick` can zero it after a game over. It skips the post-loop
  player-tile reset in
  oracle mode because the oracle exits after every cycle while the port's
  `Engine::tick` keeps the in-cycle tile (`SRC/GAME.PAS:1604-1605`). The state
  dump uses the live monitor tile in monitor mode, not `snapshot()`'s
  save-oriented player-tile restore. A dark-board trace hint is created by
  `Engine::from_board` before the trace speed is applied, so a dark trace with
  `speed != 4` would use the default `P2`; all committed traces use speed 4.
- Mutation runs on Windows: integration tests leave thousands of `zzt-port-*`
  directories under `%TEMP%`; a full sweep can exhaust the temp drive and fail
  with `There is not enough space on the disk` while overwriting a copied
  source file. Clear the disposable `zzt-port-*` temp directories and resume
  with `cargo mutants ... --iterate` (it re-tests missed mutants only). The
  editor sweep hit this on 2026-11-14; production line numbers were unchanged,
  so `--iterate` matched the earlier outcomes.
- VG-001 Phase 2 DOS oracle: DOSBox-X 2026.10.01's MCP `BREAK` command crashes
  the Windows build (`0xC0000409`); the driver uses `EXEC` while the emulator
  runs. `MEMDUMPBIN` parses its byte count as hex, so `0FA0` is the 4000-byte
  text buffer. The BIOS keyboard head/tail at `0040:001A`/`001C` are byte
  offsets into `0040:001E..003D` (not 0..15 word indices); write the
  ASCII/scan pair at the tail and advance by two, wrapping to `0x1E`. The
  reference title loop writes the startup filename at sidebar row 8 on its
  first cycle (`SRC/GAME.PAS:1490-1493`); send a harmless key so the next
  cycle writes `World.Info.Name`. Normalize DOS `0x00`/`0xFF` blank glyphs to
  a space and mask the DOS blink bit (`0x80`); skip the paused player cell
  (`DIV-117`) and `Pausing...` row. The title board is skipped when board 0
  has moving stats because the DOS oracle harness renders the title immediately
  after `enter_monitor` without replaying the monitor tick cadence; the port
  itself ticks the monitor (ADR 0052). DOS
  `Error # 0`/`Runtime error 203` captures are P3 DOS-only failures, not port
  divergences. Keep `test-worlds/dos/`, `extras/differential/build/dos-run/`,
  and `extras/differential/dumps/dos/` untracked.
- Phase 3 About checkpoint: the startup About window opens before the title
  board is drawn, so cells outside the 49-column text frame still hold the blue
  background. Close it, let the monitor draw, reopen About with `A`, then
  capture `about-a`/`about-b`; compare only rows 3..21 and columns 5..58. The
  port now uses the reference `TextWindowDisplayFile` layout (raw `ABOUT.HLP`
  lines, centered `LinePos`, `Use ... to view text`/`Alt-P` hints), so the
  checkpoint compares exactly (DIV-156 is `CLOSED`).
- Phase 3 message checkpoint: a blocked touch (for example water) while the
  game is still paused adds a message timer but never ticks it, so the message
  never appears. Unpause first, then touch the tile. The timer color cycles
  with `9 + (P2 mod 7)` (`SRC/ELEMENTS.PAS:67`); normalize printable ASCII
  cells on row 24 to `$09` before comparison. Short messages (water is 100
  ticks, P2 11) can expire quickly; capture `message-a`/`message-b` about
  0.2 s apart. The driver maps `CARD` to `Right Left Up` and `KTL1` to
  `Right`.
- Phase 3 dark-room/torch checkpoint: no corpus world starts play on a dark
  board, so toggle it with the reference debug prompt (`?` then `DARK`), grant
  torches (`?` then `TORCHES`), and light one with `T`. Wait for the board to
  be mostly `#176`/`$07` before capturing and for a `#177` cell in the sidebar
  gauge (row 9, columns 75..78) after `T`. The DOS debug prompt is modal and
  blocks the gameplay loop; wait for its `#31`/`$1F` cursor at row 4, column
  63, and wait for it to advance after each typed letter. ZZT's `InputUpdate`
  keeps only the last character when several BIOS keys arrive in one poll
  (`SRC/INPUT.PAS:200-212`), so a slow world (for example `SIDS`) drops the
  command word without the cursor wait. The port replay types the same keys
  through `tui::apply_play_key`, and the player cell is skipped (`DIV-117`).
  Light radius is `Sqr(dx) + Sqr(dy)*2 < 50` (`SRC/GAMEVARS.PAS:41`); moving
  stats behind the light stay P3. `SIDS`'s fallback unpause exposed one
  start-tile difference during the A5 probe: the `thing` object at `(29,1)`
  runs `#put e solid` once and then stops (`SRC/ELEMENTS.PAS:932-947`,
  `SRC/OOP.PAS:828-829`), so DOS shows `E_SOLID`/`$01` at the vacated
  `(30,1)` after the player moves down. The port replay must not tick stats
  while the game is still paused (`SRC/GAME.PAS:1519-1568`) and must let the
  object run after the unpause; with those replay fixes the torch board
  compares `1439/1439` (A8, 2026-11-16). This was a harness replay issue, not
  a port divergence.
- Phase 3 scroll/OOP checkpoint: a scroll touch that opens a text window clears
  the movement delta (`TextWindowSelect` calls `InputUpdate`,
  `SRC/TXTWIND.PAS:287-290`), so the player does not step onto the scroll
  (`SRC/ELEMENTS.PAS:1387-1404`, DIV-161). The driver closes an oop text window
  after capturing it and before the help/dark groups; the port replay closes the
  engine text window between keys and after the oop wait. The driver records
  `dark_keys`, the full movement sequence from the paused start, so the dark
  replay matches the player position. The board comparisons classify moving
  stats, conveyors, a moving DOS player, the torch ellipse, and the stale
  sidebar health attribute as P3; the DOS timer seed is not forced.

- Phase 3 title picker/high-score checkpoint: the reference clears monitor
  sidebar row 5 at the end of the monitor cycle (`SRC/GAME.PAS:1600-1601`)
  before handling a modal key, so the `W`/`R` pickers, About, and `H` high
  scores show a blank row 5 (DIV-158). Compare `Region::Menu` and skip the
  title board outside the text window (the harness does not replay monitor
  ticks; ADR 0052). `HighScoresDisplay` only
  opens when the `.HI` table has more than two lines (`SRC/EDITOR.PAS:988-1001`),
  so a missing or empty `.HI` keeps the monitor screen. DOSBox-X enumerates the
  mounted run directory in 8.3 name order, matching the port's label sort for
  the fixed official set; keep the controlled set alphabetical. The driver
  records `run_dir` in `meta.json`; the Rust harness reads the picker worlds,
  `TEST.SAV`, and `<World.Info.Name>.HI` from it and skips cleanly when absent.

- Phase 3 Workstream B scenario table: `tests/fixtures/trace-matrix.json` is a
  sibling of `tests/fixtures/traces/`, not a trace. `discover_traces` reads
  every `*.json` in the trace directory, so putting the matrix there would make
  `load_trace` fail on its missing `name`/`world`/`events`. B2 writes traces
  from this table into `tests/fixtures/traces/` via
  `cargo test --test trace_replay -- --ignored --nocapture
  regenerate_trace_matrix`; `trace_matrix_is_byte_for_byte_stable` checks the
  committed bytes. Synthetic rows (`ARENA`, `TIMER`, `DUP`) carry a `fixture`
  block and are generated by their examples into committed
  `tests/fixtures/ARENA.ZZT`, `tests/fixtures/DUP.ZZT`, and
  `tests/fixtures/TIMER.ZZT`; do not add them to `test-worlds/` or hand-edit
  them. Official-world traces replay from the untracked `test-worlds/` corpus
  and skip when it is absent; `DEMO.ZZT`, `RNG.ZZT`, `ARENA.ZZT`, `DUP.ZZT`, and
  `TIMER.ZZT` are mandatory committed fixtures, so a missing one fails instead
  of skipping.

- Phase 3 timer traces: `TIMER.ZZT` is generated by
  `cargo run --example make_timer_world` into committed `tests/fixtures/`.
  The oracle's setup calls `TransitionDrawToBoard`, whose
  `ElementStarDraw` draw proc advances the loaded star color once
  (`SRC/GAME.PAS:401-425`, `SRC/ELEMENTS.PAS:669-675`); the port's pure
  renderer must not advance it per frame, so `EngineState::draw_board_transition`
  applies the same visible-cell draw order only at play start, board-edge entry,
  passage teleport, and the debug `DARK` toggle (DIV-162). Hidden dark-room
  stars are not drawn (`SRC/GAME.PAS:371-376`). With speed 4,
  `TickTimeDuration = 8`, so a `DisplayMessage(200)` timer starts at `P2=22` and
  the creation-cycle tick leaves 21; the message color uses the pre-decrement
  phase (`SRC/ELEMENTS.PAS:67`, DIV-149/DIV-151). `timer-blink-wall` loads
  `P3 := P1 + 1` and only writes the ray when `P3` reaches 1, so tick 2 is the
  countdown and tick 6 is the ray (`SRC/ELEMENTS.PAS:802-876`). Star `P2=0`
  wraps to 255 (DIV-136); message `P2=0` wraps while keeping its line
  (DIV-149).

- Trace-schema tests can flake under parallel runs:
  `tests/harness/trace.rs::write_trace` names its temp directory with the
  process id plus `SystemTime` nanoseconds. Windows clock granularity can give
  two concurrently scheduled tests the same name, so one test's `trace.json`
  overwrites the other and the wrong validation error is asserted (observed
  2026-11-17: `load_trace_rejects_expected_state_without_the_flag` saw the
  non-boolean-state error from its sibling). Re-run the gate; do not treat the
  one-off failure as a regression. A future fix should add a per-call counter
  or random suffix to the directory name.
