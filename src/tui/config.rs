//! `Game Configuration` screen (ADR 0030, ADR 0069, ADR 0072).
//!
//! Reference: `GameConfigure` draws the version/registration banner and footer
//! and then calls `InputConfigure` (`SRC/ZZT.PAS:55-127`,
//! `SRC/INPUT.PAS:345-382`) and `VideoConfigure`
//! (`SRC/VIDEO.PAS:316-338`). The port keeps the keyboard always active,
//! lets `J` cycle connected game controllers (or `Off`), and offers
//! color/monochrome video plus graphical display options.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::text::{Line, Span};

use crate::gamepad::{
    ControllerInfo, ControllerSelection, next_controller_selection, resolve_controller_label,
};
use crate::prefs::DisplayPrefs;

use super::render::{RenderOptions, VideoMode, dos_style};

/// The reference text screen is 80x25 (`SRC/ZZT.PAS:88-127`).
pub const CONFIG_WIDTH: usize = 80;
pub const CONFIG_HEIGHT: usize = 25;

/// What the configuration screen wants the menu to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigAction {
    None,
    Accept,
    Cancel,
}

/// Terminal-free state for the `Game Configuration` screen.
pub struct GameConfigScreen {
    video: VideoMode,
    previous: VideoMode,
    registered: bool,
    graphical: bool,
    display: DisplayPrefs,
    previous_display: DisplayPrefs,
    controllers: Vec<ControllerInfo>,
    controller_selection: ControllerSelection,
    previous_controller_selection: ControllerSelection,
}

impl Default for GameConfigScreen {
    fn default() -> Self {
        Self {
            video: VideoMode::Color,
            previous: VideoMode::Color,
            registered: false,
            graphical: false,
            display: DisplayPrefs::default(),
            previous_display: DisplayPrefs::default(),
            controllers: Vec::new(),
            controller_selection: ControllerSelection::Auto,
            previous_controller_selection: ControllerSelection::Auto,
        }
    }
}

impl GameConfigScreen {
    /// Opens the screen with the current session video mode. `registered`
    /// selects the reference `Version  3.2` banner instead of
    /// `Shareware version 3.2` (`SRC/ZZT.PAS:95-98`).
    pub fn open(&mut self, registered: bool, current: VideoMode) {
        self.registered = registered;
        self.previous = current;
        self.video = current;
        self.graphical = false;
        self.previous_controller_selection = self.controller_selection;
    }

    /// Opens the screen in graphical window mode, exposing fullscreen and CRT
    /// scanline options alongside the DOS video mode selection (ADR 0069).
    pub fn open_graphical(&mut self, registered: bool, current: VideoMode, display: DisplayPrefs) {
        self.registered = registered;
        self.previous = current;
        self.video = current;
        self.graphical = true;
        self.display = display;
        self.previous_display = display;
        self.previous_controller_selection = self.controller_selection;
    }

    /// Updates the live list of connected game controllers (ADR 0072).
    pub fn set_controllers(&mut self, controllers: Vec<ControllerInfo>) {
        self.controllers = controllers;
    }

    /// Sets the active controller selection (and saves it as the revert point
    /// for `Esc`).
    pub fn set_controller_selection(&mut self, selection: ControllerSelection) {
        self.controller_selection = selection;
        self.previous_controller_selection = selection;
    }

    /// Currently selected controller mode.
    pub fn controller_selection(&self) -> ControllerSelection {
        self.controller_selection
    }

    /// Human-readable label for the selected controller, or `"None Available"`.
    pub fn controller_label(&self) -> String {
        resolve_controller_label(&self.controllers, self.controller_selection)
    }

    pub fn video(&self) -> VideoMode {
        self.video
    }

    pub fn is_graphical(&self) -> bool {
        self.graphical
    }

    pub fn display_prefs(&self) -> DisplayPrefs {
        self.display
    }

    /// Synchronizes the displayed fullscreen state when the user toggles
    /// fullscreen via the global `Alt+Enter` shortcut while on this screen.
    pub fn sync_fullscreen(&mut self, fullscreen: bool) {
        if self.graphical {
            self.display.fullscreen = fullscreen;
            self.previous_display.fullscreen = fullscreen;
        }
    }

    /// `VideoConfigure` accepts `C`, `M`, and Esc (`SRC/VIDEO.PAS:316-338`);
    /// `InputConfigure` accepts `J` (`SRC/INPUT.PAS:363`). The port adds Enter
    /// as an explicit accept and uses `J` to cycle connected controllers (or
    /// `Off`) while keeping keyboard input active simultaneously (ADR 0072).
    /// Esc restores the selections active before the screen opened. In
    /// graphical mode, `W`/`F` select windowed/fullscreen, `A` toggles aspect
    /// ratio, and `S` cycles CRT scanlines (`Off`/`Light`/`Strong`) (ADR 0069).
    pub fn handle_key(&mut self, key: KeyEvent) -> ConfigAction {
        match key.code {
            KeyCode::Char('j') | KeyCode::Char('J') => {
                self.controller_selection =
                    next_controller_selection(&self.controllers, self.controller_selection);
            }
            KeyCode::Char('c') | KeyCode::Char('C') => self.video = VideoMode::Color,
            KeyCode::Char('m') | KeyCode::Char('M') => self.video = VideoMode::Monochrome,
            KeyCode::Char('w') | KeyCode::Char('W') if self.graphical => {
                self.display.fullscreen = false;
            }
            KeyCode::Char('f') | KeyCode::Char('F') if self.graphical => {
                self.display.fullscreen = true;
            }
            KeyCode::Char('a') | KeyCode::Char('A') if self.graphical => {
                self.display.aspect = self.display.aspect.toggle();
            }
            KeyCode::Char('s') | KeyCode::Char('S') if self.graphical => {
                self.display.scanlines = self.display.scanlines.next();
            }
            KeyCode::Esc => {
                self.video = self.previous;
                self.display = self.previous_display;
                self.controller_selection = self.previous_controller_selection;
                return ConfigAction::Cancel;
            }
            KeyCode::Enter => return ConfigAction::Accept,
            _ => {}
        }
        ConfigAction::None
    }

    /// The screen text without styling, one string per 80-column row.
    pub fn text_lines(&self) -> Vec<String> {
        self.rows()
            .iter()
            .map(|row| row.chars.iter().map(|(character, _)| *character).collect())
            .collect()
    }

    /// The styled screen rows for the selected (pending) video mode.
    pub fn lines(&self, options: RenderOptions) -> Vec<Line<'static>> {
        self.rows()
            .into_iter()
            .map(|row| {
                let mut spans: Vec<Span<'static>> = Vec::new();
                let mut current = String::new();
                let mut current_attribute = None;
                for (character, attribute) in row.chars {
                    if current_attribute != Some(attribute) {
                        if let Some(previous) = current_attribute {
                            spans.push(Span::styled(
                                std::mem::take(&mut current),
                                dos_style(options, previous),
                            ));
                        }
                        current_attribute = Some(attribute);
                    }
                    current.push(character);
                }
                if let Some(attribute) = current_attribute {
                    spans.push(Span::styled(current, dos_style(options, attribute)));
                }
                Line::from(spans)
            })
            .collect()
    }

    fn rows(&self) -> Vec<Row> {
        let mut rows = vec![Row::blank(); CONFIG_HEIGHT];

        // `GameConfigure` banner (`SRC/ZZT.PAS:88-127`).
        rows[1].put(33, "<=-  ZZT  -=>", 0x0F);
        if self.registered {
            rows[2].put(34, "Version  3.2", 0x0E);
        } else {
            rows[2].put(29, "Shareware version 3.2", 0x0E);
        }
        rows[3].put(28, "Created by Tim Sweeney", 0x0E);

        // Blue separators with the white ` Game Configuration ` label. The
        // reference writes the label at 1-based column 30 (`GotoXY(30, 7)`,
        // `SRC/ZZT.PAS:106-107`), which is 0-based index 29.
        rows[6].put(0, &"=".repeat(CONFIG_WIDTH), 0x01);
        rows[6].put(29, " Game Configuration ", 0x0F);
        rows[23].put(0, &"=".repeat(CONFIG_WIDTH), 0x01);

        // Reference footer, with `ESC` highlighted like `GotoXY(66, 25)`
        // (`SRC/ZZT.PAS:124-126`).
        let footer =
            " Copyright (c) 1991 Epic MegaGames                         Press ... to abort";
        rows[24].put(0, footer, 0x0F);
        rows[24].put(65, "ESC", 0x70);

        // `InputConfigure` (`SRC/INPUT.PAS:345-382`) adapted for simultaneous
        // keyboard + gamepad play (ADR 0072): `J` cycles connected controllers
        // (and `Off`), showing `None Available` when nothing is plugged in.
        rows[7].put(2, "Game controller:  J)oystick", 0x0E);
        rows[7].put(32, "(Keyboard always active)", 0x07);
        let controller = truncate_label(&self.controller_label(), 66);
        rows[8].put(2, &format!("Current:  {controller}"), 0x0F);

        // `GameConfigure` sets LightGreen before `VideoConfigure`
        // (`SRC/ZZT.PAS:122`, `SRC/VIDEO.PAS:326`).
        rows[10].put(2, "Video mode:  C)olor,  M)onochrome?", 0x0A);
        let current = match self.video {
            VideoMode::Color => "Color",
            VideoMode::Monochrome => "Monochrome",
        };
        rows[11].put(2, &format!("Current:  {current}"), 0x0F);

        if self.graphical {
            rows[13].put(2, "Display mode:  W)indowed,  F)ullscreen?", 0x0A);
            rows[13].put(44, "(Alt+Enter toggles anytime)", 0x07);
            let display_mode = if self.display.fullscreen {
                "Fullscreen"
            } else {
                "Windowed"
            };
            rows[14].put(2, &format!("Current:  {display_mode}"), 0x0F);

            rows[16].put(
                2,
                "Aspect ratio:  A)spect (4:3 CRT / Native 640x350)?",
                0x0A,
            );
            rows[17].put(
                2,
                &format!("Current:  {}", self.display.aspect.label()),
                0x0F,
            );

            rows[19].put(
                2,
                "CRT scanlines:  S)canlines (Off / Light / Strong)?",
                0x0A,
            );
            rows[20].put(
                2,
                &format!("Current:  {}", self.display.scanlines.label()),
                0x0F,
            );

            rows[22].put(
                2,
                "C/M:video  W/F:display  A:aspect  S:scanlines  J:joy  Enter:ok  ESC:abort",
                0x0F,
            );
        } else {
            rows[13].put(
                2,
                "J)oystick   C)olor   M)onochrome   Enter: accept   ESC: abort",
                0x0F,
            );
        }

        rows
    }
}

fn truncate_label(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for ch in text.chars().take(max_chars) {
        out.push(ch);
    }
    out
}

/// A row of characters with a DOS text attribute per character, so the
/// separator and footer overlays keep their reference colors.
#[derive(Clone)]
struct Row {
    chars: Vec<(char, u8)>,
}

impl Row {
    fn blank() -> Self {
        Self {
            chars: vec![(' ', 0x0F); CONFIG_WIDTH],
        }
    }

    fn put(&mut self, column: usize, text: &str, attribute: u8) {
        for (offset, character) in text.chars().enumerate() {
            let column = column + offset;
            if column < CONFIG_WIDTH {
                self.chars[column] = (character, attribute);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn screen(registered: bool, current: VideoMode) -> GameConfigScreen {
        let mut screen = GameConfigScreen::default();
        screen.open(registered, current);
        screen
    }

    // Reference: `GameConfigure` prints `Shareware version 3.2` when
    // `ConfigRegistration` is empty and `Version  3.2` otherwise
    // (`SRC/ZZT.PAS:95-98`).
    #[test]
    fn banner_switches_on_registration() {
        let shareware = screen(false, VideoMode::Color).text_lines();
        assert_eq!(shareware.len(), CONFIG_HEIGHT);
        assert!(shareware[1].contains("<=-  ZZT  -=>"));
        assert!(shareware[2].contains("Shareware version 3.2"));
        assert!(!shareware[2].contains("Version  3.2"));
        assert!(shareware[3].contains("Created by Tim Sweeney"));

        let registered = screen(true, VideoMode::Color).text_lines();
        assert!(registered[2].contains("Version  3.2"));
        assert!(!registered[2].contains("Shareware"));
    }

    // Reference: `GameConfigure` draws the blue separators, the white
    // ` Game Configuration ` label, and the `Copyright ... Press ... to abort`
    // footer (`SRC/ZZT.PAS:99-126`).
    #[test]
    fn banner_has_the_reference_separators_and_footer() {
        let lines = screen(false, VideoMode::Color).text_lines();
        assert_eq!(lines[6].chars().count(), 80);
        assert_eq!(
            lines[6]
                .chars()
                .filter(|character| *character == '=')
                .count(),
            60
        );
        assert_eq!(
            lines[6].chars().skip(29).take(20).collect::<String>(),
            " Game Configuration "
        );
        assert_eq!(lines[23].chars().count(), 80);
        assert_eq!(
            lines[23]
                .chars()
                .filter(|character| *character == '=')
                .count(),
            80
        );
        assert!(lines[24].contains("Copyright (c) 1991 Epic MegaGames"));
        assert!(lines[24].contains("Press ESC to abort"));
        assert!(lines[7].contains("Game controller:  J)oystick"));
        assert!(lines[8].contains("Current:  None Available"));
        assert!(!lines[8].contains("unavailable"));
        assert!(lines[10].contains("Video mode:  C)olor,  M)onochrome?"));
    }

    // ADR 0072: `J` cycles connected controllers and `Off`, showing
    // `None Available` when none are connected; `Esc` restores the prior choice.
    #[test]
    fn controller_selector_cycles_connected_devices_and_reverts_on_escape() {
        use crate::gamepad::ControllerId;

        let mut screen = screen(false, VideoMode::Color);
        assert!(screen.text_lines()[8].contains("None Available"));
        // Pressing J with no controllers keeps Auto / None Available.
        screen.handle_key(key(KeyCode::Char('j')));
        assert_eq!(screen.controller_selection(), ControllerSelection::Auto);
        assert!(screen.text_lines()[8].contains("None Available"));

        // Plug in two controllers.
        screen.set_controllers(vec![
            ControllerInfo {
                id: ControllerId(1),
                name: "Xbox Wireless Controller".to_string(),
            },
            ControllerInfo {
                id: ControllerId(2),
                name: "USB Arcade Stick".to_string(),
            },
        ]);
        assert!(screen.text_lines()[8].contains("Xbox Wireless Controller"));

        screen.handle_key(key(KeyCode::Char('j')));
        assert_eq!(
            screen.controller_selection(),
            ControllerSelection::Device(ControllerId(2))
        );
        assert!(screen.text_lines()[8].contains("USB Arcade Stick"));

        screen.handle_key(key(KeyCode::Char('J')));
        assert_eq!(screen.controller_selection(), ControllerSelection::Off);
        assert!(screen.text_lines()[8].contains("Off (Keyboard only)"));

        // Esc reverts back to Auto.
        assert_eq!(screen.handle_key(key(KeyCode::Esc)), ConfigAction::Cancel);
        assert_eq!(screen.controller_selection(), ControllerSelection::Auto);
    }

    // Reference: `VideoConfigure` maps C/M to the video choice
    // (`SRC/VIDEO.PAS:316-338`); the port adds Enter as accept.
    #[test]
    fn color_and_monochrome_selection_updates_immediately() {
        let mut screen = screen(false, VideoMode::Color);
        assert_eq!(
            screen.handle_key(key(KeyCode::Char('m'))),
            ConfigAction::None
        );
        assert_eq!(screen.video(), VideoMode::Monochrome);
        assert!(screen.text_lines()[11].contains("Monochrome"));

        assert_eq!(
            screen.handle_key(key(KeyCode::Char('C'))),
            ConfigAction::None
        );
        assert_eq!(screen.video(), VideoMode::Color);
        assert!(screen.text_lines()[11].contains("Color"));

        assert_eq!(screen.handle_key(key(KeyCode::Enter)), ConfigAction::Accept);
        assert_eq!(screen.video(), VideoMode::Color);
    }

    // Reference: Esc restores the pre-screen mode
    // (`VideoMonochrome := (LastMode = 7)`, `SRC/VIDEO.PAS:333`); the port
    // restores the session's previous choice.
    #[test]
    fn escape_restores_the_previous_mode_and_cancels() {
        let mut screen = screen(false, VideoMode::Monochrome);
        assert_eq!(
            screen.handle_key(key(KeyCode::Char('c'))),
            ConfigAction::None
        );
        assert_eq!(screen.video(), VideoMode::Color);
        assert_eq!(screen.handle_key(key(KeyCode::Esc)), ConfigAction::Cancel);
        assert_eq!(screen.video(), VideoMode::Monochrome);
    }

    #[test]
    fn unrelated_keys_leave_the_selection_alone() {
        let mut screen = screen(false, VideoMode::Color);
        assert_eq!(
            screen.handle_key(key(KeyCode::Char('k'))),
            ConfigAction::None
        );
        assert_eq!(screen.handle_key(key(KeyCode::Up)), ConfigAction::None);
        assert_eq!(screen.video(), VideoMode::Color);
    }

    // Reference: `GameConfigure` sets LightGreen before `VideoConfigure`
    // (`SRC/ZZT.PAS:122`, `SRC/VIDEO.PAS:326`).
    #[test]
    fn video_prompt_uses_the_reference_light_green() {
        let screen = screen(false, VideoMode::Color);
        let lines = screen.lines(RenderOptions::default());
        let prompt = lines[10]
            .spans
            .iter()
            .find(|span| span.content.contains("Video mode:"))
            .expect("video prompt span");
        assert_eq!(prompt.style.fg, Some(crate::tui::render::dos_color(10)));
        assert_eq!(prompt.style.bg, Some(crate::tui::render::dos_color(0)));
    }

    // Reference: monochrome uses `VideoWriteTextBW80` (`SRC/VIDEO.PAS:174-186`);
    // the yellow body text becomes white on black, the blue separator becomes
    // light gray on black, and the highlighted ESC becomes black on light gray.
    #[test]
    fn config_lines_follow_the_monochrome_mapping() {
        let screen = screen(false, VideoMode::Monochrome);
        let lines = screen.lines(RenderOptions::portable(VideoMode::Monochrome));
        let yellow = lines[2]
            .spans
            .iter()
            .find(|span| span.content.contains("Shareware version"))
            .expect("shareware span");
        assert_eq!(
            yellow.style.fg,
            Some(ratatui::style::Color::Rgb(255, 255, 255))
        );
        assert_eq!(yellow.style.bg, Some(ratatui::style::Color::Rgb(0, 0, 0)));

        let separator = &lines[6].spans[0].style;
        assert_eq!(
            separator.fg,
            Some(ratatui::style::Color::Rgb(170, 170, 170))
        );
        assert_eq!(separator.bg, Some(ratatui::style::Color::Rgb(0, 0, 0)));

        // `0x0A` (LightGreen) is bright with no background -> `0x0F`.
        let prompt = lines[10]
            .spans
            .iter()
            .find(|span| span.content.contains("Video mode:"))
            .expect("video prompt span");
        assert_eq!(
            prompt.style.fg,
            Some(ratatui::style::Color::Rgb(255, 255, 255))
        );
        assert_eq!(prompt.style.bg, Some(ratatui::style::Color::Rgb(0, 0, 0)));

        let esc = lines[24]
            .spans
            .iter()
            .find(|span| span.content.as_ref() == "ESC")
            .expect("ESC span");
        assert_eq!(esc.style.fg, Some(ratatui::style::Color::Rgb(0, 0, 0)));
        assert_eq!(
            esc.style.bg,
            Some(ratatui::style::Color::Rgb(170, 170, 170))
        );
    }

    // ADR 0030: color mode keeps the reference palette for the banner and the
    // LightGreen video prompt.
    #[test]
    fn config_lines_keep_the_reference_colors_in_color_mode() {
        let screen = screen(false, VideoMode::Color);
        let lines = screen.lines(RenderOptions::default());
        let separator = &lines[6].spans[0].style;
        assert_eq!(separator.fg, Some(crate::tui::render::dos_color(1)));
        assert_eq!(separator.bg, Some(crate::tui::render::dos_color(0)));

        let banner = lines[2]
            .spans
            .iter()
            .find(|span| span.content.contains("Shareware version"))
            .expect("shareware span");
        assert_eq!(banner.style.fg, Some(crate::tui::render::dos_color(14)));
    }

    // ADR 0069: graphical mode adds Windowed/Fullscreen (W/F), aspect ratio
    // (A: 4:3 CRT / Native), and CRT scanlines (S: Off/Light/Strong), with Esc
    // reverting pending choices.
    #[test]
    fn graphical_config_updates_fullscreen_and_scanlines_and_reverts_on_escape() {
        use crate::prefs::{AspectMode, Scanlines};

        let initial = DisplayPrefs {
            fullscreen: false,
            scanlines: Scanlines::Off,
            aspect: AspectMode::Crt4x3,
        };
        let mut screen = GameConfigScreen::default();
        screen.open_graphical(false, VideoMode::Color, initial);
        assert!(screen.is_graphical());

        let lines = screen.text_lines();
        assert!(lines[13].contains("Display mode:  W)indowed,  F)ullscreen?"));
        assert!(lines[13].contains("Alt+Enter"));
        assert!(lines[14].contains("Windowed"));
        assert!(lines[16].contains("Aspect ratio:  A)spect"));
        assert!(lines[17].contains("4:3 CRT"));
        assert!(lines[19].contains("CRT scanlines:  S)canlines"));
        assert!(lines[20].contains("Off"));

        assert_eq!(
            screen.handle_key(key(KeyCode::Char('f'))),
            ConfigAction::None
        );
        assert!(screen.display_prefs().fullscreen);
        assert!(screen.text_lines()[14].contains("Fullscreen"));

        assert_eq!(
            screen.handle_key(key(KeyCode::Char('a'))),
            ConfigAction::None
        );
        assert_eq!(screen.display_prefs().aspect, AspectMode::Native);
        assert!(screen.text_lines()[17].contains("Native (640x350)"));

        assert_eq!(
            screen.handle_key(key(KeyCode::Char('s'))),
            ConfigAction::None
        );
        assert_eq!(screen.display_prefs().scanlines, Scanlines::Light);
        assert!(screen.text_lines()[20].contains("Light"));

        assert_eq!(
            screen.handle_key(key(KeyCode::Char('S'))),
            ConfigAction::None
        );
        assert_eq!(screen.display_prefs().scanlines, Scanlines::Strong);
        assert!(screen.text_lines()[20].contains("Strong"));

        assert_eq!(
            screen.handle_key(key(KeyCode::Char('s'))),
            ConfigAction::None
        );
        assert_eq!(screen.display_prefs().scanlines, Scanlines::Off);

        // Select Strong + Fullscreen + Native then cancel with Esc -> reverts all.
        screen.handle_key(key(KeyCode::Char('s')));
        screen.handle_key(key(KeyCode::Char('s')));
        assert_eq!(screen.handle_key(key(KeyCode::Esc)), ConfigAction::Cancel);
        assert_eq!(screen.display_prefs(), initial);

        // Reopen, toggle W/F, A, S and accept.
        screen.open_graphical(false, VideoMode::Color, initial);
        screen.handle_key(key(KeyCode::Char('f')));
        screen.handle_key(key(KeyCode::Char('w')));
        assert!(!screen.display_prefs().fullscreen);
        screen.handle_key(key(KeyCode::Char('f')));
        screen.handle_key(key(KeyCode::Char('a')));
        screen.handle_key(key(KeyCode::Char('s')));
        assert_eq!(screen.handle_key(key(KeyCode::Enter)), ConfigAction::Accept);
        assert_eq!(
            screen.display_prefs(),
            DisplayPrefs {
                fullscreen: true,
                scanlines: Scanlines::Light,
                aspect: AspectMode::Native,
            }
        );
    }

    #[test]
    fn graphical_config_syncs_with_global_alt_enter_toggle() {
        let mut screen = GameConfigScreen::default();
        screen.open_graphical(false, VideoMode::Color, DisplayPrefs::default());
        screen.sync_fullscreen(true);
        assert!(screen.display_prefs().fullscreen);
        assert!(screen.text_lines()[14].contains("Fullscreen"));
        // Canceling keeps the global Alt+Enter state rather than snapping back.
        assert_eq!(screen.handle_key(key(KeyCode::Esc)), ConfigAction::Cancel);
        assert!(screen.display_prefs().fullscreen);
    }
}
