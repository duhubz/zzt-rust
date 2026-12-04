# zzt-port Browser Player (HTML5 / WebAssembly)

Static browser player for `zzt-port` (ADR 0071), running the exact Rust ZZT 3.2 engine, 8×14 IBM EGA CP437 framebuffer renderer (`640×350`), CRT scanlines, and 4.5 kHz low-pass-filtered PC-speaker synth in any modern browser.

## Prerequisites

- Rust stable 1.88+ with the `wasm32-unknown-unknown` target:
  ```sh
  rustup target add wasm32-unknown-unknown
  ```
- Either `wasm-pack` (`cargo install wasm-pack`) **or** `wasm-bindgen-cli` (`cargo install wasm-bindgen-cli`).

## Build & Run Locally

```sh
# 1. Build the WebAssembly package into web/pkg/
sh scripts/build-wasm.sh

# 2. Serve web/ over HTTP (required for ES modules, WASM streaming, and AudioWorklet)
python3 -m http.server -d web 8080
```

Then open <http://localhost:8080> in your browser.

## Features

- **Bundled `DEMO.ZZT`** loads automatically on the live Title/Monitor screen (`P` to play, `S` for game speed).
- **Load any `.ZZT`, `.SAV`, or `.JSON` world** via **Open File**, title screen `W`/`R`, or drag-and-drop onto the canvas.
- **Download `.SAV` snapshots** via **Save .SAV** or in-play `S` (byte-compatible with DOS ZZT 3.2 and desktop `zzt-port`).
- **Export world JSON** via **Export JSON** (`world_to_json`, ADR 0070).
- **Authentic display:** 8×14 IBM EGA CP437 font, linear-light sharp-bilinear scaling, `4:3 CRT` / `Native (640×350)` aspect ratios, CRT scanlines (`Off`/`Light`/`Strong`), Color/Monochrome modes, 1.875 Hz text blink, and `Alt+Enter` fullscreen.
- **WebAudio PC-speaker sound:** 18.2065 Hz PIT sequencer with verbatim `ZZT.EXE` 3.2 frequencies, Turbo Pascal 5.5 drum RNG, 110 Hz movement blip, and 4.5 kHz RC low-pass filter (`AudioWorklet` with `ScriptProcessorNode` fallback), unlocked automatically on first user gesture.
