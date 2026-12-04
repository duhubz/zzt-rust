//! Integration coverage for `.HI` high-score files.
//!
//! Reference: `HighScoresLoad`/`HighScoresSave`/`HighScoresAdd`
//! (`reference/reconstruction-of-zzt/SRC/EDITOR.PAS:938-1063`).

use std::fs;
use std::path::PathBuf;

use zzt_port::tui::high_scores::{HighScoreList, high_score_path};

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "zzt-port-high-scores-it-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn high_scores_round_trip_beside_the_world_file() {
    let dir = temp_dir("roundtrip");
    let world_path = dir.join("DEMO.ZZT");
    fs::write(&world_path, b"not a world").expect("write placeholder");
    let path = high_score_path(&world_path, "DEMO");
    assert_eq!(path, dir.join("DEMO.HI"));

    // A missing file loads the reference defaults (empty names, score -1).
    let mut list = HighScoreList::load_or_default(&path);
    assert_eq!(list, HighScoreList::default());
    assert!(list.qualifies(500));

    assert_eq!(list.insert(500, "ACE"), Some(0));
    assert_eq!(list.insert(250, "BOB"), Some(1));
    list.save(&path).expect("save high scores");

    let loaded = HighScoreList::load(&path).expect("load high scores");
    assert_eq!(loaded, list);
    assert_eq!(loaded.entries()[0].name, "ACE");
    assert_eq!(loaded.entries()[0].score, 500);
    assert_eq!(loaded.entries()[1].name, "BOB");
    assert_eq!(loaded.entries()[1].score, 250);
    assert_eq!(fs::metadata(&path).expect("metadata").len(), 1590);

    let _ = fs::remove_dir_all(&dir);
}
