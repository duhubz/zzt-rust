# 0072 — Cross-platform joystick and gamepad input (XInput, DirectInput/WGI, evdev, HID, Web Gamepad)

- Status: accepted
- Date: 2026-12-03
- Owners: zzt-port contributors
- Extends: ADR 0030, ADR 0064, ADR 0069, ADR 0071

## Context

Original DOS ZZT (`SRC/INPUT.PAS:243-272`, `345-382`) supports an analog gameport joystick (`PORT_JOYSTICK = $0201`) alongside keyboard input, selecting dominant-axis 4-way movement above a 50% deadzone (`JoystickXMin/Max div 2`), mapping the fire button to `InputShiftPressed` with the `InputShiftAccepted` latch (`TXTWIND.PAS:292`, `EDITOR.PAS:684`), and pacing non-tick navigation loops (`35 ms` in `TextWindowSelect`, `45 ms` in `SidebarPromptSlider`, `70 ms` in `EditorLoop`).

When the port was terminal-only (ADR 0030), `Game Configuration` printed `"Joystick and mouse are unavailable in this port."` Now that the port ships a native desktop graphical window (ADR 0069) and an HTML5/WebAssembly browser frontend (ADR 0071), showing a dead unavailability banner is unhelpful and modern controllers (XInput, DirectInput/HID, Linux `evdev`, macOS `IOKit`, and browser Standard Gamepads) can be supported cleanly without external C runtime DLLs.

## Decision

1. **Desktop dependency (`Cargo.toml`):**
   - Add `gilrs = "0.11"` under `[target.'cfg(not(target_arch = "wasm32"))'.dependencies]` so `wasm32-unknown-unknown` builds remain completely free of native OS input dependencies.
   - **Windows (graphical window):** `gilrs`'s default Windows Gaming Input (`wgi`) backend covers both XInput (Xbox 360/One/Series) and DirectInput/HID controllers (`RawGameController` + SDL GameControllerDB mappings) without bundling `SDL2.dll`.
   - **Windows (`--tui` console mode):** Because Microsoft's WGI API requires a focused GUI window and drops events in console-only sessions, add a lightweight dynamic `XInputGetState` fallback (`xinput1_4.dll` → `xinput1_3.dll` → `xinput9_1_0.dll`) in `src/gamepad.rs`, gated on `held_keys::terminal_focused()`.
   - **Linux / macOS:** `gilrs` uses `evdev` (Linux; CI installs `libudev-dev`) and `IOKit` HID (macOS) in both graphical and `--tui` modes.
   - If `Gilrs::new()` fails (for example in headless Linux containers without `/dev/input`), `GamepadHost` degrades gracefully to an unavailable no-op backend without aborting startup.

2. **Simultaneous keyboard + controller model & focus gating (`src/gamepad.rs`, `src/frontend.rs`, `src/gui/window.rs`):**
   - Keyboard and the active controller remain usable simultaneously at all times.
   - When both produce input on the same play cycle, keyboard takes precedence (`SRC/INPUT.PAS:239-243`).
   - Window focus (`WindowEvent::FocusGained`/`FocusLost`, terminal `Event::FocusGained`/`FocusLost`, and Win32 `terminal_focused()`) gates controller polling so background windows never receive stray stick or button presses.
   - Session-level `ControllerSelection` (`Auto`, `Device(ControllerId)`, `Off`) lives in `SessionState` (ADR 0064) and carries across startup configuration, title/play, and editor handoffs.

3. **Reference joystick semantics + couch-playable bindings (`GamepadMapper`):**
   - **4-way movement:** D-pad (including hat-switch `Axis::DPadX`/`DPadY`) or Left Analog Stick using dominant-axis selection (`|x| > |y|`, 50% deadzone matching `SRC/INPUT.PAS:249-265`). Brief inter-tick taps during slow game speeds are latched for the next `GamePlayLoop` cycle boundary; speed `0` (`TickTimeDuration == 0`) caps continuous held-stick steps to one 18.2 Hz PIT tick (`55 ms`).
   - **Twin-stick shooting:** Right Analog Stick cardinal push emits `Shift + arrow` (shoot in that direction).
   - **Fire / Action (`A` / South / `RT`):** Hold + direction shoots in that direction; tap centered shoots in last facing direction (`Space`); accepts text windows, pickers, sliders, prompts, and config with ZZT's `InputShiftAccepted` latch (`SRC/INPUT.PAS:267-272`, `TXTWIND.PAS:292`) so holding `A` across a transition never bleeds into the next screen; places/clears tiles in the editor (`EDITOR.PAS:683-695`).
   - **Couch-playable buttons:** `B` → `Esc`/`N`; `X` → `T` (Torch in play), `W` (World picker on title), `C`/`M` toggle (Config), `Tab` (Draw mode in editor); `Y` → `H` (Help in play/editor), `R` (Restore on title), `J` (Cycle controller in Config); `Start` → `P` (Pause/Play), `Enter`/`Y` in modals; `Select`/`Back` → `S` (Save/Speed); `LB`/`RB` → `B` (Sound) / `T` (Torch) in play, `PageUp`/`PageDown` in text windows, `H`/`A` on title, `A`/`S` (Aspect/Scanlines) in Config, `P`/`C` (Pattern/Color) in editor.
   - Non-tick navigation loops use the reference joystick pacing delays (`35 ms` text windows, `45 ms` slider, `70 ms` editor) after a `220 ms` initial hold delay.

4. **`Game Configuration` screen cleanup (`src/tui/config.rs`, `src/tui/menu.rs`):**
   - Remove `"Joystick and mouse are unavailable in this port."` and all mentions of mouse.
   - Display `Game controller:  J)oystick` `(Keyboard always active)` on row 7 and `Current:  <name>` on row 8, showing `None Available` when no controller is connected (updated live on hotplug). Pressing `J` cycles through connected controllers and `Off (Keyboard only)`; `Esc` reverts pending changes.
   - Modern HID/XInput/WGI/evdev axes are pre-normalized, so DOS's 3-point gameport calibration (`InputCalibrateJoystick`) is not needed.

5. **HTML5/WebAssembly browser frontend (`web/app.js`, `src/web.rs`, `wasm/src/lib.rs`):**
   - Expose `text_window_open()` on `BrowserPlayer` / `ZztWebPlayer` so the browser host can distinguish in-game OOP text windows from active play.
   - Poll `navigator.getGamepads()` inside `requestAnimationFrame` in `web/app.js` using the same couch-playable layout, unlocking WebAudio on the first controller press and showing the active controller name in the status bar on connect/disconnect.

## Consequences

- Players can play ZZT worlds end-to-end from a gamepad or joystick on Windows (XInput & DirectInput/WGI), Linux (`evdev`), macOS (`IOKit`), and the browser (HTML5 Gamepad API) while still using the keyboard seamlessly at any time.
- The `Game Configuration` screen no longer prints a dead unavailability message and lets players toggle between multiple plugged-in controllers or mute a drifting stick (`Off`).
- Pure hardware-free unit tests in `src/gamepad.rs` and `src/tui/config.rs` pin deadzone/dominant-axis math, play/twin-stick/centered fire, `InputShiftAccepted` latching, inter-tick tap latching, speed-0 pacing, menu pacing, XInput raw decoding, and controller cycling without requiring physical hardware in CI.
- DOS mouse support (`INT 33h` relative mickeys) and 40-column/CGA hardware modes remain `PLATFORM` in `DIV-067`.
- Linux source builds now require `libudev-dev` alongside `libasound2-dev` (added to `.github/workflows/ci.yml` and `release.yml`).
- No `.ZZT`/`.SAV`/`.HI` file format or ZZT-OOP semantics change.

## Alternatives considered

- **SDL2 (`sdl2` crate):** Supports XInput/DirectInput well, but introduces a heavy native C library/DLL dependency incompatible with this project's pure-Rust, self-contained binary build.
- **Hand-rolled DirectInput8 COM + XInput on Windows:** Avoids WGI's window-focus requirement in `--tui`, but adds substantial Windows-only `unsafe` COM code and loses SDL GameControllerDB mappings. Combining `gilrs` (WGI) for GUI with a ~60-line dynamic `XInputGetState` fallback for Windows `--tui` captures both worlds cleanly.
- **Keyboard-or-Joystick exclusive toggle (DOS style):** Forcing players to choose either keyboard or joystick adds friction for modern setups where players use a gamepad for movement/shooting and occasionally press keyboard shortcuts (or `?` debug / typing filenames).
