# 0071 — HTML5/WebAssembly (WASM) browser player frontend

- Status: accepted & implemented (2026-12-03)
- Date: 2026-12-03
- Owners: zzt-port contributors
- Extends: ADR 0028, ADR 0062, ADR 0069, ADR 0070

## Context

`zzt-port` already renders the complete 80×25 ZZT screen in software via the
embedded 8×14 IBM EGA CP437 bitmap font (`640×350`), linear-light
sharp-bilinear scaling, and source-locked horizontal CRT scanlines
(`src/gui/font.rs`, `src/gui/renderer.rs`), and synthesizes PC-speaker sound
via a pure-Rust PIT sequencer with verbatim `ZZT.EXE` 3.2 frequency/drum tables
and a 4.5 kHz one-pole RC low-pass filter (`src/audio.rs`, `src/sound.rs`).

Running `zzt-port` directly in a web browser lets players try ZZT worlds and
inspect `.ZZT`/`.SAV`/`.JSON` files with zero native installation, without
affecting desktop (`winit`/`softbuffer`), `--tui`, `--edit`, or native CI
gates (`scripts/check.sh`, `cargo build --release --locked`).

## Decision

1. **Target gating in the root crate (`Cargo.toml`, `src/lib.rs`, `src/gui/`,
   `src/audio.rs`, `src/fsutil.rs`, `src/prefs.rs`, `src/engine/state.rs`):**
   - Move desktop-only crates (`cpal`, `crossterm`, `ratatui`, `softbuffer`,
     `winit`) under `[target.'cfg(not(target_arch = "wasm32"))'.dependencies]`
     (retaining `alsa-sys` under its existing Linux/BSD target table).
   - Keep the entire ZZT core (`world`, `oop`, `engine`, `sound`, `audio` synth
     core, `cp437`, `gui::font`, `gui::renderer`, `prefs`, `timing`, and
     `serde`/`serde_json`) compiling warning-free for `wasm32-unknown-unknown`.
   - Gate `SystemTime::now()` in `Rng::from_clock()` on `wasm32` (browser hosts
     inject JS entropy via `Engine::seed_rng`) and stub `fsutil::write_atomic`
     as `ErrorKind::Unsupported` on `wasm32`.
   - Expose pull-based `audio::PcSpeakerSynth` wrapping the existing
     `AudioState` + `CallbackSequencer` so the browser and native builds share
     100% of the 18.2065 Hz PIT sequencer, `ZZT.EXE` 3.2 frequency/drum tables,
     110 Hz movement blip, and 4.5 kHz RC low-pass filter without duplicating
     DSP math.
2. **Non-blocking browser runner (`src/web.rs`):**
   - Implement `web::BrowserPlayer` inside the main crate with zero
     `wasm-bindgen` dependency so it compiles and runs deterministic unit tests
     natively via `cargo test` as well as on `wasm32-unknown-unknown`.
   - Drive simulation, 18.2065 Hz PIT tick cadence (with grid-snap drift
     prevention and tab-background jump clamping), board wall-clock hundredths,
     1.875 Hz text blink, and text-window open/close animations from
     `requestAnimationFrame(timestamp_ms)`.
   - Maintain a persistent 80×25 screen buffer (`WebScreenBuffer`) and render
     RGBA8 frames via `SoftwareRenderer` with `4:3 CRT` / `Native (640×350)`
     aspect ratios, `Off` / `Light` / `Strong` CRT scanlines, and Color /
     Monochrome video modes.
   - Support bundled `DEMO.ZZT` (`tests/fixtures/DEMO.ZZT`) by default, loading
     arbitrary `.ZZT`, `.SAV` (restoring directly into paused play per ADR
     0063), and `.JSON` (`world_from_json`) worlds, exporting DOS-compatible
     `.SAV` snapshots and pretty JSON (`world_to_json`), full keyboard play
     (arrows/numpad, Shift+arrow / Space shooting, Torch, Pause, Sound toggle,
     Help/About, `?` debug prompt, title speed slider, and OOP text windows
     with `!` hyperlinks).
3. **Standalone `wasm/` crate (`wasm/Cargo.toml`, `wasm/src/lib.rs`):**
   - Package `wasm-bindgen` bindings (`ZztWebPlayer`) in a standalone
     `wasm/` workspace (`[workspace]` table, `crate-type = ["cdylib", "rlib"]`)
     depending on `zzt-port = { path = ".." }`.
   - Keeping `wasm/` isolated ensures native `scripts/check.sh` and
     `cargo build --release --locked` at the repository root do not build a
     native shared library or require `wasm-pack` / `wasm-bindgen-cli`.
4. **Static web assets & build script (`web/`, `scripts/build-wasm.sh`):**
   - Provide static `web/index.html`, `web/style.css`, `web/app.js`,
     `web/audio-worklet.js`, and `web/README.md`, with drag-and-drop and file
     picker loading, `.SAV` and `.JSON` downloads, display/speed/sound toolbar
     controls, `Alt+Enter` fullscreen, and WebAudio `AudioWorklet` playback
     (with `ScriptProcessorNode` fallback) unlocked on the first user gesture
     without requiring COOP/COEP headers.
   - Add `scripts/build-wasm.sh` supporting either `wasm-pack` or
     `cargo build --target wasm32-unknown-unknown` + `wasm-bindgen`, outputting
     to git-ignored `web/pkg/`.

## Consequences

- Native desktop (`winit`/`softbuffer`), `--tui`, `--edit`, CLI flags, `.ZZT`/
  `.SAV` compatibility, ZZT-OOP semantics, and `scripts/check.sh` remain
  unchanged and require no WASM toolchain.
- `cargo clippy --target wasm32-unknown-unknown --lib -- -D warnings` and
  `cargo build --manifest-path wasm/Cargo.toml --target wasm32-unknown-unknown --release`
  produce a ~598 KB self-contained `.wasm` binary with zero `unsafe` code.
- Browser builds omit filesystem-backed `ZZT.DAT` / `.HI` / board editor flows
  by design; built-in Help/About text windows and `.SAV`/`.JSON` file
  downloads replace host disk I/O in the browser sandbox.

## Alternatives considered

- **Adding `crate-type = ["cdylib", "rlib"]` and `wasm-bindgen` to root
  `Cargo.toml`:** Rejected because native CI builds (`cargo build --release --locked`)
  would emit an unused native shared library (`libzzt_port.so`/`.dll`/`.dylib`)
  and pull `wasm-bindgen` into the root lockfile.
- **Running WASM directly inside `AudioWorklet` via `SharedArrayBuffer`:**
  Rejected because `SharedArrayBuffer` requires Cross-Origin Isolation
  (`COOP`/`COEP`) headers that break simple static hosts (`python3 -m http.server`,
  GitHub Pages). Streaming mono `f32` PCM chunks from Rust's `PcSpeakerSynth`
  into a ring-buffered `AudioWorkletProcessor` works on any static HTTP server
  with ~55 ms latency and zero duplicated DSP code.
