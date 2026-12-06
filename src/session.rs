//! Process-global session state carried across every TUI/editor handoff.
//!
//! The reference keeps one process-wide `World` and a set of globals across
//! `GameTitleLoop`, `GamePlayLoop`, and `EditorLoop` (`SRC/GAMEVARS.PAS:151`,
//! `163-194`; `SRC/ZZT.PAS:166-169`; `SRC/SOUNDS.PAS:35`, `348`). The port's
//! main loop owns this state so the editor opens the live world instead of
//! re-reading the disk file (ADR 0064).

use std::path::Path;

use crate::editor::{Editor, EditorStatSetting};
use crate::engine::{E_BOARD_EDGE, Engine, EngineError, MAX_ELEMENT, MessageFlags};
use crate::gamepad::ControllerSelection;
use crate::tui::game_flow::GameFlow;
use crate::tui::menu::TitleMenu;
use crate::tui::save_game::DEFAULT_SAVE_NAME;
use crate::world::Tile;

/// The process globals that persist across title/play/editor handoffs.
///
/// The live [`Engine`] carries the runtime board and the same globals while a
/// TUI session runs; this struct captures them at each handoff so rebuilding an
/// engine from the edited world cannot reset them.
#[derive(Debug, Clone)]
pub struct SessionState {
    engine: Engine,
    rng: crate::engine::Rng,
    tick_speed: u8,
    sound_enabled: bool,
    debug_enabled: bool,
    saved_game_name: String,
    saved_board_file_name: String,
    message_flags: MessageFlags,
    player_dir: Option<(i16, i16)>,
    player_character: u8,
    /// Reference `Board.Tiles[0][0]` (`SRC/GAME.PAS:291-298, 907, 945`), which
    /// persists across `WorldLoad` and resets on `WorldCreate`/`BoardCreate`.
    tile_0_0: Tile,
    editor_settings: [EditorStatSetting; MAX_ELEMENT as usize + 1],
    /// Whether an earlier audio device probe or stream failed in this process
    /// (ADR 0064 2026-12-02 amendment, DIV-033). Carried across TUI and
    /// editor handoffs so a missing/failed device is probed at most once.
    audio_probe_failed: bool,
    /// Selected game controller carried across startup, menu, play, and editor
    /// handoffs (ADR 0072).
    controller_selection: ControllerSelection,
}

impl SessionState {
    /// Creates the process session around a freshly loaded engine. The
    /// engine's live `RandSeed` and other globals are captured immediately.
    pub fn new(engine: Engine) -> Self {
        let mut session = Self {
            rng: engine.state().rng.clone(),
            tick_speed: tick_speed(&engine),
            sound_enabled: engine.state().sound_enabled,
            debug_enabled: engine.debug_enabled(),
            saved_game_name: DEFAULT_SAVE_NAME.to_string(),
            // `SavedBoardFileName := 'TEMP'` (`SRC/ZZT.PAS:169`).
            saved_board_file_name: "TEMP".to_string(),
            message_flags: engine.state().message_flags(),
            player_dir: engine.player_dir(),
            player_character: engine.player_character(),
            tile_0_0: engine.state().tile_0_0(),
            editor_settings: crate::editor::init_editor_stat_settings(),
            audio_probe_failed: false,
            controller_selection: ControllerSelection::Auto,
            engine,
        };
        session.sync_from_engine();
        session
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    pub fn engine_mut(&mut self) -> &mut Engine {
        &mut self.engine
    }

    /// The live `RandSeed`/generator carried across the handoff (DIV-104).
    pub fn rng(&self) -> &crate::engine::Rng {
        &self.rng
    }

    /// The reference `TickSpeed` (`SRC/ZZT.PAS:166`).
    pub fn tick_speed(&self) -> u8 {
        self.tick_speed
    }

    pub fn set_tick_speed(&mut self, speed: u8) {
        self.tick_speed = speed.min(8);
        self.engine.set_tick_speed(self.tick_speed);
    }

    /// The reference process-global `SoundEnabled` (`SRC/SOUNDS.PAS:348`).
    pub fn sound_enabled(&self) -> bool {
        self.sound_enabled
    }

    pub fn set_sound_enabled(&mut self, enabled: bool) {
        self.sound_enabled = enabled;
        self.engine.set_sound_enabled(enabled);
    }

    /// The reference process-global `DebugEnabled` (`SRC/ZZT.PAS:167`).
    pub fn debug_enabled(&self) -> bool {
        self.debug_enabled
    }

    pub fn set_debug_enabled(&mut self, enabled: bool) {
        self.debug_enabled = enabled;
        self.engine.set_debug_enabled(enabled);
    }

    /// The reference `SavedGameFileName` (`SRC/ZZT.PAS:168`).
    pub fn saved_game_name(&self) -> &str {
        &self.saved_game_name
    }

    pub fn set_saved_game_name(&mut self, name: impl Into<String>) {
        self.saved_game_name = name.into();
    }

    /// The reference `SavedBoardFileName` (`SRC/ZZT.PAS:169`), which persists
    /// for the process across editor entries.
    pub fn saved_board_file_name(&self) -> &str {
        &self.saved_board_file_name
    }

    pub fn editor_settings(&self) -> [EditorStatSetting; MAX_ELEMENT as usize + 1] {
        self.editor_settings
    }

    /// The reference `ElementDefs[E_PLAYER].Character` process-global.
    pub fn player_character(&self) -> u8 {
        self.player_character
    }

    /// The reference `PlayerDirX/Y` process-global.
    pub fn player_dir(&self) -> Option<(i16, i16)> {
        self.player_dir
    }

    pub fn set_player_dir(&mut self, x: i16, y: i16) {
        self.player_dir = (x != 0 || y != 0).then_some((x, y));
        self.engine.set_player_dir(x, y);
    }

    /// Whether an earlier audio probe/stream failed in this process.
    pub fn audio_probe_failed(&self) -> bool {
        self.audio_probe_failed
    }

    pub fn set_audio_probe_failed(&mut self, failed: bool) {
        self.audio_probe_failed = failed;
    }

    /// Selected game controller carried across startup, menu, play, and editor
    /// handoffs (ADR 0072).
    pub fn controller_selection(&self) -> ControllerSelection {
        self.controller_selection
    }

    pub fn set_controller_selection(&mut self, selection: ControllerSelection) {
        self.controller_selection = selection;
    }

    /// Captures the globals that live in the engine after a TUI session.
    pub fn sync_from_engine(&mut self) {
        self.rng = self.engine.state().rng.clone();
        self.tick_speed = tick_speed(&self.engine);
        self.sound_enabled = self.engine.state().sound_enabled;
        self.debug_enabled = self.engine.debug_enabled();
        self.message_flags = self.engine.state().message_flags();
        self.player_dir = self.engine.player_dir();
        self.player_character = self.engine.player_character();
        self.tile_0_0 = self.engine.state().tile_0_0();
    }

    /// Captures the globals changed by a TUI session, including the flow's
    /// `SavedGameFileName` (`SRC/ZZT.PAS:168`) and the menu's `TickSpeed`.
    pub(crate) fn capture_from_tui(&mut self, flow: &GameFlow, menu: &TitleMenu) {
        self.sync_from_engine();
        self.tick_speed = menu.speed();
        self.sound_enabled = flow.sound_enabled();
        self.saved_game_name = flow.saved_game_name().to_string();
    }

    /// Opens the editor on the live process world (`SRC/EDITOR.PAS:621-643`)
    /// with the carried editor settings and globals.
    pub fn open_editor(&self, path: Option<&Path>) -> Editor {
        Editor::from_live_world(
            self.engine.to_world(),
            path.map(Path::to_path_buf),
            self.editor_settings,
            self.saved_board_file_name.clone(),
            self.debug_enabled,
        )
    }

    /// Installs a newly loaded engine while carrying the process globals
    /// (`WorldLoad` does not reset them; `SRC/GAME.PAS:691-761`). Used for the
    /// delayed startup world load after `JustStarted`/About (`1488-1497`).
    pub fn install_engine(&mut self, mut engine: Engine) {
        engine.state_mut().rng = self.rng.clone();
        engine.set_tick_speed(self.tick_speed);
        engine.set_sound_enabled(self.sound_enabled);
        engine.set_debug_enabled(self.debug_enabled);
        if let Some((dir_x, dir_y)) = self.player_dir {
            engine.set_player_dir(dir_x, dir_y);
        }
        engine.state_mut().set_message_flags(self.message_flags);
        engine.set_player_character(self.player_character);
        engine.state_mut().set_tile_0_0(self.tile_0_0);
        self.engine = engine;
    }

    /// Rebuilds the live engine from the edited world without re-reading disk
    /// (`SRC/EDITOR.PAS:925-937`, `SRC/GAME.PAS:1650-1654`). The editor ends
    /// with `InitElementsGame`, so the player glyph resets to `#2`; the other
    /// process globals are carried.
    pub fn resume_from_editor(&mut self, editor: &Editor) -> Result<(), EngineError> {
        self.debug_enabled = editor.debug_enabled;
        self.saved_board_file_name = editor.saved_board_file_name.clone();
        self.editor_settings = editor.settings;
        // `EditorLoop` ends with `InitElementsGame` (`SRC/EDITOR.PAS:935`),
        // which resets `ElementDefs[E_PLAYER].Character` to `#2`.
        self.player_character = 2;
        if editor.world_created {
            // `WorldCreate` runs `ResetMessageNotShownFlags` and
            // `InitEditorStatSettings`, which resets `PlayerDirX/Y` to `(0, 0)`
            // (`SRC/GAME.PAS:331-335`, `SRC/ELEMENTS.PAS:1966-1971`).
            self.message_flags = MessageFlags {
                ammo: true,
                gem: true,
                torch: true,
                forest: true,
                fake: true,
                energizer: true,
                no_shooting: true,
                out_of_ammo: true,
                out_of_torches: true,
                room_not_dark: true,
                hint_torch: true,
            };
            self.player_dir = None;
            self.tile_0_0 = Tile {
                element: E_BOARD_EDGE,
                color: 0,
            };
        }
        let engine = Engine::new_without_initial_hint(&editor.world)?;
        self.install_engine(engine);
        Ok(())
    }
}

/// Derives `TickSpeed` from the engine's `TickTimeDuration := TickSpeed * 2`
/// (`SRC/GAME.PAS:1511`).
fn tick_speed(engine: &Engine) -> u8 {
    (engine.state().tick_time_duration / 2).clamp(0, 8) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::world_create;
    use crate::engine::E_BEAR;

    // C2: the `Message*NotShown` process globals are reset only by `WorldCreate`
    // (`SRC/GAME.PAS:331-335`), so the editor handoff must carry them.
    #[test]
    fn editor_handoff_carries_the_message_not_shown_flags() {
        let mut engine = Engine::new(&world_create()).expect("build engine");
        let flags = MessageFlags {
            ammo: false,
            gem: false,
            torch: false,
            forest: false,
            fake: false,
            energizer: false,
            no_shooting: false,
            out_of_ammo: false,
            out_of_torches: false,
            room_not_dark: false,
            hint_torch: false,
        };
        engine.state_mut().set_message_flags(flags);
        let mut session = SessionState::new(engine);

        let editor = session.open_editor(None);
        session
            .resume_from_editor(&editor)
            .expect("resume edited world");

        assert_eq!(session.engine().state().message_flags(), flags);
    }

    // ADR 0064: `EditorStatSettings` are process state and are not reset by a
    // world load; only `WorldCreate`/`InitEditorStatSettings` resets them.
    // `WorldCreate` inside the editor (`N`, or a saved/`SECRET` entry) resets
    // `Message*NotShown` and `PlayerDirX/Y` (`SRC/GAME.PAS:331-335`,
    // `SRC/ELEMENTS.PAS:1966-1971`).
    #[test]
    fn world_create_in_the_editor_resets_message_flags_and_player_dir() {
        let mut engine = Engine::new(&world_create()).expect("build engine");
        let flags = MessageFlags {
            ammo: false,
            gem: false,
            torch: false,
            forest: false,
            fake: false,
            energizer: false,
            no_shooting: false,
            out_of_ammo: false,
            out_of_torches: false,
            room_not_dark: false,
            hint_torch: false,
        };
        engine.state_mut().set_message_flags(flags);
        let mut session = SessionState::new(engine);
        session.set_player_dir(1, 0);

        let mut editor = session.open_editor(None);
        editor.new_world_state();
        session
            .resume_from_editor(&editor)
            .expect("resume edited world");

        let defaults = MessageFlags {
            ammo: true,
            gem: true,
            torch: true,
            forest: true,
            fake: true,
            energizer: true,
            no_shooting: true,
            out_of_ammo: true,
            out_of_torches: true,
            room_not_dark: true,
            hint_torch: true,
        };
        assert_eq!(session.engine().state().message_flags(), defaults);
        assert_eq!(session.player_dir(), None);
        assert_eq!(session.engine().player_dir(), None);
    }

    #[test]
    fn editor_stat_settings_persist_across_editor_opens() {
        let engine = Engine::new(&world_create()).expect("build engine");
        let mut session = SessionState::new(engine);

        let mut editor = session.open_editor(None);
        let setting = editor.stat_settings(E_BEAR);
        editor.set_stat_settings(
            E_BEAR,
            crate::editor::EditorStatSetting { p1: 9, ..setting },
        );
        session
            .resume_from_editor(&editor)
            .expect("resume edited world");

        let next = session.open_editor(None);
        assert_eq!(next.stat_settings(E_BEAR).p1, 9);
    }

    // `Board.Tiles[0][0]` survives `WorldLoad` (`SRC/GAME.PAS:216-245, 691-761`)
    // and is reset to `TileBoardEdge` only on `WorldCreate`/`BoardCreate`
    // (`SRC/GAME.PAS:291-298, 336`).
    #[test]
    fn tile_0_0_persists_across_install_engine_and_resets_on_world_create() {
        let mut engine = Engine::new(&world_create()).expect("build engine");
        let timer_tile = Tile {
            element: crate::engine::E_MESSAGE_TIMER,
            color: 0,
        };
        engine.state_mut().set_tile_0_0(timer_tile);
        let mut session = SessionState::new(engine);

        let reloaded = Engine::new_without_initial_hint(&world_create()).expect("reload");
        session.install_engine(reloaded);
        assert_eq!(session.engine().state().tile_0_0(), timer_tile);

        let mut editor = session.open_editor(None);
        editor.new_world_state();
        session
            .resume_from_editor(&editor)
            .expect("resume new world");
        assert_eq!(
            session.engine().state().tile_0_0(),
            Tile {
                element: E_BOARD_EDGE,
                color: 0,
            }
        );
    }
}
