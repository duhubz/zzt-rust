# 0070 — PC-speaker low-pass filter, `--board` launch flag, and JSON world conversion

- Status: accepted & implemented (2026-12-03)
- Date: 2026-12-03
- Owners: zzt-port contributors
- Extends: ADR 0004, ADR 0028

## Context

Three quality-of-life improvements inspired by `yokljo/ruzzt` make `zzt-port`
more pleasant for players and more ergonomic for world authors and debugging:

1. **Audio harshness:** `src/audio.rs` previously emitted raw `±0.1` square-wave
   steps directly to `cpal`, producing harsh high-frequency aliasing and clicks
   on note start/stop boundaries compared to a physical PC speaker cone.
2. **Board jump on launch:** Testing or editing a specific board in a large
   world required walking through passages or opening the editor board picker on
   every launch.
3. **World inspection and diffing:** Binary `.ZZT`/`.SAV` files cannot be read
   or diffed directly with text tools without a structured JSON representation.

## Decision

1. **Sample-rate-normalized PC-speaker low-pass filter (`src/audio.rs`):**
   - Apply a one-pole RC low-pass filter (`fc = 4500 Hz`,
     `alpha = 1 - exp(-2 * pi * fc / fs)`) inside `CallbackSequencer` over all
     rendered output frames (notes, drums, direct blips, and transitions to
     silence), snapping residual tail energy below `1e-6` to exact `0.0` during
     silence and resetting state on pause/failure/`SoundEnabled = false`.
   - Keep `AudioState::square_wave` and `AudioState::next_sample` unfiltered so
     the raw square-wave generator and reference frequency/drum tables remain
     directly unit-tested.
2. **`--board <n>` / `-b <n>` CLI flag, `Engine::new_on_board`, and `Engine::select_board`:**
   - Add `Engine::new_on_board(&World, i16)` and
     `Engine::load_game_on_board_with_progress(&Path, i16, ...)` so startup
     `--board <n>` opens the requested board directly without touching or
     consuming one-shot hints on an unvisited default board (and still works if
     the stored default board was corrupt or out of range).
   - Add `Engine::select_board(&mut self, board_id: i16) -> Result<(), EngineError>`,
     which validates bounds and board decode errors, switches to `board_id`, and
     runs `begin_play()` (`BoardEnter` + `TransitionDrawBoardChange`).
   - Support `--board <n>` / `-b <n>` in `src/main.rs`: with `--edit`, opens the
     editor directly on board `n`; with `--play`, a world path, a `.SAV`, or the
     default world, starts directly in play on board `n`. Reject negative or
     non-integer values before opening a window.
3. **JSON serialization (`serde` + `serde_json`, `src/world/json.rs`) and CLI
   conversion:**
   - Add `serde` (`derive`) and `serde_json` to `Cargo.toml` (`serde` was
     already in `Cargo.lock` transitively).
   - Implement `Serialize` and `Deserialize` for `world::{World, WorldInfo,
     Board, BoardInfo, Stat, Tile, PascalString}` (using borrowed projection
     structs during serialization to avoid cloning boards/OOP buffers) and
     export `world::{world_to_json, world_from_json, write_world_bytes_atomic}`
     and `world::json::{element_name, parse_element_name}`.
   - Serialize element IDs by canonical name (`"Player"`, `"Solid"`,
     `"Object"`, ...) with numeric fallback for undocumented IDs, CP437 strings
     losslessly (`0x00 -> '\0'`, `0x01..=0xFF -> CP437[b]`), and ZZT-OOP
     `Stat::data` as arrays of `\r`-delimited lines for line-by-line `diff`
     readability (also accepting plain `\n`/`\r\n`/`\r`-delimited strings on
     deserialize). Omit all-zero padding/trailing/unknown fields and
     `shared_from: None` while preserving non-zero values; reject empty
     `boards`, empty `stats`, invalid grid dimensions, and overlong
     `PascalString` payloads on deserialize. Unused DOS slack bytes past
     `PascalString::len()` are zeroed on JSON round-trip, and raw boolean hint
     bytes and empty sidecar vectors are reconstructed on deserialize.
   - Add headless CLI submodes in `src/main.rs` (running before opening any
     window or terminal UI):
     - `zzt-port --dump-json <world.zzt|saved.sav>` — prints pretty JSON to
       stdout (warning on stderr if any board failed to decode).
     - `zzt-port --from-json <input.json|-> <output.zzt>` — reads JSON from a
       file or stdin (`-`) and writes a binary `.ZZT` file atomically via
       `fsutil::write_atomic` (refusing symlinks and non-regular targets).

## Consequences

- Default gameplay, `.ZZT`/`.SAV` binary format compatibility, ZZT-OOP
  semantics, and default startup behavior (when `--board`, `--dump-json`, and
  `--from-json` are omitted) are unchanged.
- Prebuilt release binaries built with `cargo build --release --locked` include
  JSON export/import out of the box with no extra binary to package.
- Two small pure-Rust crates (`serde_json` and its dependency `zmij`) are added
  to `Cargo.lock`.

## Alternatives considered

- **Separate `zzt-json` binary behind a Cargo feature:** Rejected because CI's
  `cargo build --release --locked` ships a single `zzt-port` binary; gating
  JSON behind a non-default feature would exclude it from release downloads.
- **Serializing `Stat::data` as a single escaped JSON string:** Rejected because
  pretty-printed JSON keeps `\n` on one line, making `diff -u` on edited OOP
  scripts hard to read. Using an array of lines (while still accepting a plain
  string on input) makes diffs line-oriented.
- **Fixed divisor low-pass (`(cur - dest) / 3.0`) as in `ruzzt`:** Rejected
  because the cutoff frequency varies with the host audio sample rate
  (44.1 kHz vs 48 kHz vs 96 kHz); using `1 - exp(-2 * pi * fc / fs)` keeps the
  speaker tone consistent across devices.
