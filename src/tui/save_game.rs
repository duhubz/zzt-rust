//! Saved-game path resolution for the terminal frontend.
//!
//! Reference: `GameWorldSave` appends the `.SAV` extension to the prompted name
//! (`reference/reconstruction-of-zzt/SRC/GAME.PAS:815-827`); the initial name
//! is `SAVED` (`SRC/ZZT.PAS:168`).

use std::path::{Path, PathBuf};

/// The reference saved-game extension (`GAME.PAS:815-827`).
pub const SAVE_EXTENSION: &str = ".SAV";

/// The reference default saved-game name (`SRC/ZZT.PAS:168`).
pub const DEFAULT_SAVE_NAME: &str = "SAVED";

/// Resolves `<name>.SAV` beside the loaded world. The reference writes in the
/// current directory; the port keeps saved games beside their world, like `.HI`
/// high scores (ADR 0013).
pub fn saved_game_path(world_path: &Path, name: &str) -> PathBuf {
    let name = if name.is_empty() {
        DEFAULT_SAVE_NAME
    } else {
        name
    };
    let parent = world_path.parent().unwrap_or_else(|| Path::new(""));
    parent.join(format!("{name}{SAVE_EXTENSION}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_resolve_beside_the_world_with_the_reference_extension() {
        let path = saved_game_path(Path::new("/worlds/DEMO.ZZT"), "SAVED");
        assert_eq!(path, Path::new("/worlds/SAVED.SAV"));
    }

    #[test]
    fn nested_world_paths_keep_their_directory() {
        let path = saved_game_path(Path::new("/worlds/demo/DEMO.ZZT"), "RUN1");
        assert_eq!(path, Path::new("/worlds/demo/RUN1.SAV"));
    }

    #[test]
    fn an_empty_name_falls_back_to_the_reference_default() {
        let path = saved_game_path(Path::new("DEMO.ZZT"), "");
        assert_eq!(path, Path::new("SAVED.SAV"));
    }
}
