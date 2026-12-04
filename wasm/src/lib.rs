//! `wasm-bindgen` bindings exposing `zzt_port::web::BrowserPlayer` to the
//! HTML5 `<canvas>` + WebAudio browser frontend (ADR 0071).

use wasm_bindgen::prelude::*;
use zzt_port::prefs::{AspectMode, Scanlines};
use zzt_port::web::{
    BrowserAction, BrowserKey, BrowserMode, BrowserPlayer, KeyPress, WebVideoMode,
};

/// Browser-callable handle wrapping [`BrowserPlayer`].
#[wasm_bindgen]
pub struct ZztWebPlayer {
    inner: BrowserPlayer,
    last_rgba_len: usize,
}

#[wasm_bindgen]
impl ZztWebPlayer {
    /// Creates a new player loaded with the bundled `DEMO.ZZT` world.
    #[wasm_bindgen(constructor)]
    pub fn new(seed: u32) -> Result<ZztWebPlayer, JsValue> {
        let inner =
            BrowserPlayer::new_demo(seed).map_err(|err| JsValue::from_str(&err.to_string()))?;
        Ok(Self {
            inner,
            last_rgba_len: 0,
        })
    }

    /// Reloads the bundled `DEMO.ZZT` world.
    pub fn load_demo(&mut self, seed: u32) -> Result<(), JsValue> {
        self.inner
            .load_world_bytes(zzt_port::web::DEFAULT_DEMO_ZZT, "DEMO.ZZT", seed)
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    /// Loads any `.ZZT` or `.SAV` world from raw bytes.
    pub fn load_world_bytes(
        &mut self,
        bytes: &[u8],
        file_name: &str,
        seed: u32,
    ) -> Result<(), JsValue> {
        self.inner
            .load_world_bytes(bytes, file_name, seed)
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    /// Loads a JSON-encoded world (`world_from_json`, ADR 0070).
    pub fn load_world_json(
        &mut self,
        json: &str,
        file_name: &str,
        seed: u32,
    ) -> Result<(), JsValue> {
        self.inner
            .load_world_json(json, file_name, seed)
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    /// Exports the live game state as a DOS-compatible `.SAV` byte buffer.
    pub fn save_game_bytes(&self) -> Result<Vec<u8>, JsValue> {
        self.inner
            .save_game_bytes()
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    /// Exports the live world snapshot as pretty JSON (ADR 0070).
    pub fn export_world_json(&self) -> Result<String, JsValue> {
        self.inner
            .export_world_json()
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    /// Starts gameplay from the title screen, or unpauses if paused.
    pub fn start_play(&mut self) {
        self.inner.start_play();
    }

    /// Returns to the Title/Monitor screen.
    pub fn return_to_title(&mut self) {
        self.inner.return_to_title();
    }

    /// Jumps directly into play on board `board_id`.
    pub fn select_board(&mut self, board_id: i16) -> Result<(), JsValue> {
        self.inner
            .select_board(board_id)
            .map_err(|err| JsValue::from_str(&err.to_string()))
    }

    pub fn world_name(&self) -> String {
        self.inner.world_name().to_string()
    }

    pub fn board_title(&self) -> String {
        self.inner.current_board_title()
    }

    pub fn board_index(&self) -> i16 {
        self.inner.current_board_index()
    }

    pub fn board_count(&self) -> usize {
        self.inner.board_count()
    }

    pub fn mode_name(&self) -> String {
        match self.inner.mode() {
            BrowserMode::Monitor => "monitor",
            BrowserMode::SpeedPrompt { .. } => "speed",
            BrowserMode::Playing => "playing",
            BrowserMode::Paused => "paused",
            BrowserMode::EndGamePrompt { .. } => "end_prompt",
            BrowserMode::DebugPrompt { .. } => "debug",
            BrowserMode::HelpWindow { .. } => "help",
            BrowserMode::GameOver => "game_over",
        }
        .to_string()
    }

    pub fn text_window_open(&self) -> bool {
        self.inner.text_window_open()
    }

    pub fn speed(&self) -> u8 {
        self.inner.speed()
    }

    pub fn set_speed(&mut self, speed: u8) {
        self.inner.set_speed(speed);
    }

    pub fn sound_enabled(&self) -> bool {
        self.inner.sound_enabled()
    }

    pub fn set_sound_enabled(&mut self, enabled: bool) {
        self.inner.set_sound_enabled(enabled);
    }

    pub fn toggle_sound(&mut self) -> bool {
        self.inner.toggle_sound()
    }

    pub fn aspect(&self) -> String {
        self.inner.aspect().as_config_str().to_string()
    }

    pub fn set_aspect(&mut self, mode: &str) {
        if let Some(parsed) = AspectMode::parse(mode) {
            self.inner.set_aspect(parsed);
        }
    }

    pub fn scanlines(&self) -> String {
        self.inner.scanlines().as_config_str().to_string()
    }

    pub fn set_scanlines(&mut self, mode: &str) {
        if let Some(parsed) = Scanlines::parse(mode) {
            self.inner.set_scanlines(parsed);
        }
    }

    pub fn video_mode(&self) -> String {
        match self.inner.video_mode() {
            WebVideoMode::Color => "color",
            WebVideoMode::Monochrome => "mono",
        }
        .to_string()
    }

    pub fn set_video_mode(&mut self, mode: &str) {
        match mode.trim().to_ascii_lowercase().as_str() {
            "mono" | "monochrome" | "bw" => self.inner.set_video_mode(WebVideoMode::Monochrome),
            "color" | "colour" | "cga" => self.inner.set_video_mode(WebVideoMode::Color),
            _ => {}
        }
    }

    /// Delivers a browser `keydown` event (`KeyboardEvent.code` and `.key`).
    pub fn key_down(&mut self, code: &str, key: &str, shift: bool, repeat: bool) {
        if code == "ShiftLeft" || code == "ShiftRight" || key == "Shift" {
            self.inner.set_shift_held(true);
            return;
        }
        if let Some(mapped) = map_dom_key(code, key) {
            self.inner.key_down(KeyPress {
                key: mapped,
                shift,
                repeat,
            });
        }
    }

    /// Delivers a browser `keyup` event.
    pub fn key_up(&mut self, code: &str, key: &str, shift_still_held: bool) {
        if code == "ShiftLeft" || code == "ShiftRight" || key == "Shift" {
            self.inner.set_shift_held(shift_still_held);
            return;
        }
        if let Some(mapped) = map_dom_key(code, key) {
            self.inner.key_up(mapped, shift_still_held);
        }
    }

    /// Clears held keys on window/canvas blur.
    pub fn blur(&mut self) {
        self.inner.blur();
    }

    /// Advances simulation and animations to `timestamp_ms` (`requestAnimationFrame`).
    pub fn step_frame(&mut self, timestamp_ms: f64) {
        self.inner.step_frame(timestamp_ms);
    }

    /// Drains any pending host UI action (`""`, `"open_world"`, `"open_restore"`,
    /// or `"download_save"`).
    pub fn take_action(&mut self) -> String {
        match self.inner.take_action() {
            BrowserAction::None => "",
            BrowserAction::OpenWorldPicker => "open_world",
            BrowserAction::OpenRestorePicker => "open_restore",
            BrowserAction::DownloadSave => "download_save",
        }
        .to_string()
    }

    /// Rasterizes the screen into the internal RGBA8 buffer and returns a raw
    /// pointer into WASM linear memory for zero-copy `ImageData` creation.
    pub fn render_rgba_ptr(&mut self, width: u32, height: u32) -> *const u8 {
        let bytes = self.inner.render_rgba(width, height);
        self.last_rgba_len = bytes.len();
        bytes.as_ptr()
    }

    /// Byte length of the buffer produced by the last [`Self::render_rgba_ptr`].
    pub fn render_rgba_len(&self) -> usize {
        self.last_rgba_len
    }

    /// Copies the rendered `width × height` RGBA8 frame into a caller-supplied
    /// buffer, returning the number of bytes written.
    pub fn render_rgba_into(&mut self, width: u32, height: u32, dst: &mut [u8]) -> usize {
        let src = self.inner.render_rgba(width, height);
        let len = src.len().min(dst.len());
        dst[..len].copy_from_slice(&src[..len]);
        len
    }

    /// Fills `out` with mono `f32` PC-speaker PCM samples at `sample_rate` Hz.
    pub fn fill_audio_samples(&mut self, out: &mut [f32], sample_rate: u32) {
        self.inner.render_audio_samples(out, sample_rate);
    }

    /// Clears any queued PC-speaker audio (called when WebAudio unlocks).
    pub fn clear_audio(&mut self) {
        self.inner.clear_audio();
    }
}

/// Maps DOM `KeyboardEvent.code` / `KeyboardEvent.key` to [`BrowserKey`],
/// including ZZT's classic numpad `8`/`4`/`6`/`2` movement keys.
fn map_dom_key(code: &str, key: &str) -> Option<BrowserKey> {
    match code {
        "ArrowUp" | "Numpad8" => return Some(BrowserKey::Up),
        "ArrowDown" | "Numpad2" => return Some(BrowserKey::Down),
        "ArrowLeft" | "Numpad4" => return Some(BrowserKey::Left),
        "ArrowRight" | "Numpad6" => return Some(BrowserKey::Right),
        "PageUp" | "Numpad9" => return Some(BrowserKey::PageUp),
        "PageDown" | "Numpad3" => return Some(BrowserKey::PageDown),
        "Home" | "Numpad7" => return Some(BrowserKey::Home),
        "End" | "Numpad1" => return Some(BrowserKey::End),
        "Enter" | "NumpadEnter" => return Some(BrowserKey::Enter),
        "Escape" => return Some(BrowserKey::Escape),
        "Backspace" => return Some(BrowserKey::Backspace),
        "Space" => return Some(BrowserKey::Space),
        _ => {}
    }

    match key {
        "ArrowUp" => Some(BrowserKey::Up),
        "ArrowDown" => Some(BrowserKey::Down),
        "ArrowLeft" => Some(BrowserKey::Left),
        "ArrowRight" => Some(BrowserKey::Right),
        "PageUp" => Some(BrowserKey::PageUp),
        "PageDown" => Some(BrowserKey::PageDown),
        "Home" => Some(BrowserKey::Home),
        "End" => Some(BrowserKey::End),
        "Enter" => Some(BrowserKey::Enter),
        "Escape" => Some(BrowserKey::Escape),
        "Backspace" => Some(BrowserKey::Backspace),
        " " => Some(BrowserKey::Space),
        single => {
            let mut chars = single.chars();
            let ch = chars.next()?;
            if chars.next().is_none() && ch.is_ascii() && !ch.is_ascii_control() {
                Some(BrowserKey::Char(ch))
            } else {
                None
            }
        }
    }
}
