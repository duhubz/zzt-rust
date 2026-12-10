# zzt-rust

[![CI](https://github.com/duhubz/zzt-rust/actions/workflows/ci.yml/badge.svg)](https://github.com/duhubz/zzt-rust/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/duhubz/zzt-rust)](https://github.com/duhubz/zzt-rust/releases/latest)
[![Play in Browser](https://img.shields.io/badge/Play%20in%20Browser-WebAssembly-0055aa)](https://duhubz.github.io/zzt-rust/)

A modern, cross-platform Rust port of **ZZT** (1991, Tim Sweeney) built for
behavioral and file-format fidelity to ZZT 3.2. Play existing `.ZZT` worlds,
resume `.SAV` games, and edit boards in a native IBM EGA graphical window, a
classic terminal UI on Windows, macOS, and Linux, or directly in your browser
via **[GitHub Pages](https://duhubz.github.io/zzt-rust/)**.

> **Note:** This project was built with AI assistance and verified against
> [The Reconstruction of ZZT](https://github.com/asiekierka/reconstruction-of-zzt)
> and genuine `ZZT.EXE` 3.2 under DOSBox-X (see
> [Fidelity & Verification](#fidelity--verification)).

<p align="center">
  <img src="docs/images/demo.gif" alt="zzt-rust gameplay: the ZZT title screen, then the player walking through Town of ZZT with the native EGA renderer" width="640">
</p>

<table align="center">
  <tr>
    <td align="center"><img src="docs/images/title.png" alt="ZZT title and monitor screen" width="290"></td>
    <td align="center"><img src="docs/images/armory.png" alt="The Armory board" width="290"></td>
    <td align="center"><img src="docs/images/cave.png" alt="The Cave board" width="290"></td>
  </tr>
  <tr>
    <td align="center"><sub>Title / monitor screen</sub></td>
    <td align="center"><sub>The Armory</sub></td>
    <td align="center"><sub>The Cave</sub></td>
  </tr>
</table>

## Features

- **Native graphical EGA window (default):** Pure-Rust `winit` + `softbuffer`
  window rendering the 80×25 screen with the authentic 8×14 IBM EGA Code Page
  437 bitmap font (`640×350` logical framebuffer matching DOS `INT 10h AX=$1201
  BL=$30`), sharp-bilinear scaling in linear light, selectable **4:3 CRT** or
  **Native (`640×350`)** aspect ratios, global **`Alt+Enter`** borderless
  fullscreen, and moiré-free source-locked horizontal CRT scanlines
  (`Off` / `Light` / `Strong`). Display preferences persist automatically in a
  local `prefs.ini` file.
- **Classic terminal mode (`--tui`):** Full 80×25 terminal frontend via
  `ratatui`/`crossterm` with exact IBM CGA 16-color palette, monochrome mode
  (`VideoWriteTextBW80`), and 1.875 Hz hardware-accurate text blink.
- **Browser player (HTML5 / WebAssembly):** Compiles the core engine, 8×14 EGA
  CP437 renderer, CRT scanlines, and 4.5 kHz low-pass-filtered PC-speaker synth
  to `wasm32-unknown-unknown` (`wasm/`, `web/`, `scripts/build-wasm.sh`) with
  WebAudio playback, bundled `DEMO.ZZT`, drag-and-drop `.ZZT`/`.SAV`/`.JSON`
  loading, and `.SAV`/`.JSON` export (ADR 0071).
- **Complete ZZT 3.2 gameplay & ZZT-OOP:** 60×25 boards, 20-column status
  sidebar, all original elements and AI, dark rooms and torch lighting,
  multi-player clones, passages, board-edge transitions, high scores (`.HI`),
  `.ZZT`/`.SAV` round-trip saves, `ZZT.DAT` resource lookup (`GAME.HLP`,
  `ORDER.HLP`, `ABOUT.HLP`), and `?` debug commands.
- **Built-in world editor:** Full board and tile editor (`E` from the title
  menu or `--edit <world.zzt>`) with pattern/color strips, stat & text editing,
  Board Info, `.BRD` import/export, `.HLP` editing, and flood fill.
- **Reference-faithful timing & PC-speaker audio:** 18.2065 Hz PIT-quantized
  game cycles, independent 54.925 ms `#PLAY`/element sound sequencer via `cpal`
  square-wave synthesis with a 4.5 kHz RC speaker low-pass filter, verbatim
  `ZZT.EXE` 3.2 `Real48` frequencies, and Turbo Pascal 5.5 drum RNG, plus a
  silent-stderr ALSA handler and terminal-bell fallback when no audio device is
  present.

## Fidelity & Verification

Because Tim Sweeney's original source code was lost, the behavioral reference is
[The Reconstruction of ZZT](https://github.com/asiekierka/reconstruction-of-zzt)
(byte-for-byte identical to `ZZT.EXE` 3.2), vendored read-only under
`reference/reconstruction-of-zzt/`.

- **285/285 Reconstruction routines audited:** Every procedure and function in
  `reference/reconstruction-of-zzt/SRC/*.PAS` is mapped to port symbols and
  pinned by specific tests in
  [`docs/reference-coverage.md`](docs/reference-coverage.md) (1,195 specific
  citations, 0 weak, 0 seeded — enforced in CI by
  `examples/check_reference_coverage.rs`).
- **Live `ZZT.EXE` 3.2 DOSBox-X differential verification:** Verified against
  genuine `ZZT.EXE` 3.2 across **145+ deterministic cycle-stepped runs**
  (comparing all 2,000 `B800` video-memory cells plus full `World.Info`,
  `Board.Info`, 60×25 tile grids, stat tables, OOP bytecode/pointers, and RNG
  state across official worlds, 28 community/quirk worlds, mechanics gauntlets,
  bidirectional `.SAV` save/restore, `?` debug cheats, and Editor screens), a
  46-world static screen sweep (0 P1 failures, 0 unexplained P2 failures, 0
  port panics), and 25 deterministic Reconstruction oracle traces.
- **Documented divergences:** Every intentional safety, platform, or format
  substitution is tracked in [`docs/divergences.md`](docs/divergences.md) (0
  open, 0 scheduled) and explained in
  [`docs/fidelity-decisions.md`](docs/fidelity-decisions.md).

## Installation

### Prebuilt binaries

Download release archives for Linux (`.tar.gz` and Debian/Ubuntu `.deb`),
Windows, and macOS (Apple Silicon and Intel) from
[GitHub Releases](https://github.com/duhubz/zzt-rust/releases). Linux distro
packaging files (freedesktop `.desktop`/AppStream metadata, AUR `PKGBUILD`,
Flathub manifest, and Nixpkgs recipe) live in [`packaging/`](packaging/README.md).

### Building from source

**Requirements:**
- Rust stable **1.88+** (`edition = "2024"`) with `rustfmt` and `clippy`
- Linux only: ALSA and udev development headers (`sudo apt-get install libasound2-dev libudev-dev`)
- macOS / Windows: no extra system packages required

```sh
git clone https://github.com/duhubz/zzt-rust.git
cd zzt-rust
cargo build --release --locked
```

The compiled binary is at `target/release/zzt-rust` (or
`target\release\zzt-rust.exe` on Windows).

### Nix

A flake is included, so Nix users can run or install it directly:

```sh
nix run github:duhubz/zzt-rust
nix profile install github:duhubz/zzt-rust
```

### Building the HTML5 / WebAssembly browser player

```sh
rustup target add wasm32-unknown-unknown
# Install either wasm-pack or wasm-bindgen-cli once:
cargo install wasm-pack

sh scripts/build-wasm.sh
python3 -m http.server -d web 8080
```

Then open `http://localhost:8080` in any modern browser (see [`web/README.md`](web/README.md)).

## Running

Place `.ZZT` world files (such as *Town of ZZT* or community worlds from the
[Museum of ZZT](https://museumofzzt.com/)) in your working directory or pass a
path directly on the command line. (The browser player bundles `DEMO.ZZT` and
supports dragging and dropping any `.ZZT`, `.SAV`, or `.JSON` file.)

### Finding worlds

Thousands of community-made ZZT worlds are preserved at the
[Museum of ZZT](https://museumofzzt.com/zzt-worlds/) — including *Town of ZZT*,
*City of ZZT*, *Caves of ZZT*, *Dungeons of ZZT*, and decades of community
releases. Download any `.ZZT` file and open it with `zzt-rust <world.zzt>`, or
drag-and-drop it onto the [browser player](https://duhubz.github.io/zzt-rust/).

The native release archives include the shareware `TOWN.ZZT` world and its
`TOWN.HI` score table, plus the MIT-licensed Reconstruction `DEMO.ZZT`, `ZZT.DAT`,
and help resources. Release archives start with `TOWN`; distro packages cannot
ship the shareware `TOWN.ZZT`, so they start with the bundled `DEMO.ZZT` instead.
Both layouts find `ZZT.DAT` and help files in the executable's data directory, so
`H` works for any world you open. Run `zzt-rust DEMO.ZZT` to play the demo
directly.

```sh
# Open the default world from zzt.cfg (or TOWN.ZZT) in a graphical EGA window
zzt-rust

# Open a specific world on the title/monitor screen
zzt-rust <world.zzt>

# Start playing directly (skipping the title menu)
zzt-rust --play <world.zzt>

# Resume a saved game
zzt-rust <saved-game.sav>

# Launch the built-in world editor (optionally on a specific board)
zzt-rust --edit <world.zzt>
zzt-rust --edit <world.zzt> --board 3

# Jump directly into play on a specific board index
zzt-rust --board 3 <world.zzt>
zzt-rust -b 3 <world.zzt>

# Export a .ZZT or .SAV world to readable JSON, or build a .ZZT from JSON
zzt-rust --dump-json <world.zzt> > world.json
zzt-rust --from-json world.json rebuilt.zzt

# Run in classic terminal (TUI) mode instead of a graphical window
zzt-rust --tui <world.zzt>

# Override graphical display options from the CLI
zzt-rust --fullscreen --aspect crt --scanlines light <world.zzt>
zzt-rust --windowed --aspect native --scanlines off <world.zzt>

# Open the startup Game Configuration screen before menu/play
zzt-rust --configure [<world.zzt>]

# Force a deterministic RNG seed (for reproducible runs)
zzt-rust --seed 12345 <world.zzt>

# Show full CLI usage
zzt-rust --help
```

### Controls

- **Movement:** Arrow keys, numpad `8` / `4` / `6` / `2`, or gamepad D-Pad / Left Stick
- **Shoot:** `Shift` + direction, `Space` (last direction), gamepad `A`/`RT` + direction (or centered `A`), or Right Stick (twin-stick shooting)
- **Torch:** `T` (`X`/`RB`) · **Pause:** `P` (`Start`) · **Save:** `S` (`Select`) · **Sound toggle:** `B` (`LB`) · **Help:** `H` (`Y`) · **Quit/Back:** `Q` / `Esc` (`B`)
- **Game Controllers:** XInput, DirectInput/WGI, Linux `evdev`, macOS HID, and HTML5 Gamepad API controllers work simultaneously alongside the keyboard; press `J` on `Game Configuration` to cycle connected controllers or mute (`Off`).
- **Fullscreen (graphical window):** `Alt+Enter` at any time
- **Display settings:** Configure `Windowed`/`Fullscreen`, `4:3 CRT`/`Native (640x350)`, and CRT scanlines (`Off`/`Light`/`Strong`) on the startup `Game Configuration` screen (`Enter` saves to `prefs.ini`, `Esc` reverts).

## Development & Verification

| Task | Command |
| --- | --- |
| Fetch dependencies | `cargo fetch` |
| Run in dev mode | `cargo run -- <world.zzt>` |
| Run test suite | `cargo test --all-features` |
| Lint | `cargo clippy --all-targets --all-features -- -D warnings` |
| Check formatting | `cargo fmt --all -- --check` |
| Verify reference coverage | `cargo run --quiet --example check_reference_coverage` |
| Full local gate | `sh scripts/check.sh` (Windows: `scripts/check.ps1`) |
| Secret-guard self-test | `sh tests/check-guard.sh` |

## Project Layout

- `src/` — Rust crate:
  - `src/engine/` — Game state, element AI, combat/touch, ZZT-OOP host, board travel, player actions, screen log
  - `src/world/` — `.ZZT` / `.SAV` / `.BRD` parser, writer, JSON conversion (`json.rs`), and board/stat model
  - `src/oop/` — ZZT-OOP tokenizer, parser, and interpreter
  - `src/gui/` & `src/frontend.rs` — Native `winit` + `softbuffer` EGA window, CP437 font, CRT scanlines, window icon, unified frontend
  - `src/gamepad.rs` — Cross-platform joystick/gamepad input (`gilrs` + Windows `--tui` XInput fallback)
  - `src/tui/` — Terminal frontend, cycle stepper, renderer, menus, game flow, high scores, text windows
  - `src/editor/` — World editor state machine, renderer, prompts, modals, text editor
  - `src/audio.rs`, `src/sound.rs`, `src/timing.rs` — PC-speaker synthesis, `#PLAY` sequencer, PIT clock
  - `src/web.rs` — Non-blocking, timestamp-driven browser player state machine (compiles on native and `wasm32`)
- `build.rs` — Embeds the ZZT Player Character icon into Windows `.exe` builds
- `wasm/` — Standalone `wasm-bindgen` crate (`zzt-port-wasm`) exporting `ZztWebPlayer`
- `web/` — Static HTML5 `<canvas>` + WebAudio browser player (`index.html`, `app.js`, `audio-worklet.js`, `style.css`)
- `tests/` — Integration tests, trace replay snapshots, editor screen checks, and world fixtures
- `reference/` — Read-only vendored Reconstruction of ZZT 3.2 reference sources
- `docs/` — Documentation index ([`docs/README.md`](docs/README.md)), architecture, specs, fidelity ledgers, and ADRs (`docs/adr/`)
- `scripts/` — Local verification entry points (`check.sh`, `check.ps1`)

## Special Thanks

- **[Asie (Adrian Siekierka)](https://github.com/asiekierka)** for
  **[The Reconstruction of ZZT](https://github.com/asiekierka/reconstruction-of-zzt)**,
  whose byte-exact reconstruction of ZZT 3.2 made faithful behavioral parity
  possible, as well as **[Zeta](https://github.com/asiekierka/zeta)** for the
  IBM EGA CP437 bitmap font.
- **[RuZZT](https://github.com/yokljo/ruzzt)** (`yokljo`) for pioneering ZZT
  engine reimplementation in Rust and inspiring modern Rust ZZT tooling.
- **[The Museum of ZZT](https://museumofzzt.com/)** (Dr. Dos and the Worlds of
  ZZT community) for preserving decades of ZZT worlds, documentation, and
  history.

## License & Attribution

MIT License. See [`LICENSE`](LICENSE) and [`NOTICE`](NOTICE) for attribution to
The Reconstruction of ZZT (`asiekierka/reconstruction-of-zzt`) and Zeta's IBM
EGA CP437 bitmap font (`asiekierka/zeta`). ZZT is copyright Epic MegaGames; this
project is an independent open-source port and is not affiliated with or
endorsed by Epic Games.
