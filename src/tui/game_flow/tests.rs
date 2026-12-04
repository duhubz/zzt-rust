use super::*;
use crate::tui::high_scores::HIGH_SCORE_COUNT;
use std::fs;

fn flow(score: i16) -> GameFlow {
    GameFlow::new(None, "TEST", score)
}

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

// Reference: `ElementPlayerTick` updates `PlayerDirX/Y` and shoots when
// Shift is held with a direction (`SRC/ELEMENTS.PAS:1351-1355`).
#[test]
fn shift_arrows_shoot_in_their_direction() {
    let mut flow = flow(0);
    for (code, delta) in [
        (KeyCode::Up, (0, -1)),
        (KeyCode::Down, (0, 1)),
        (KeyCode::Left, (-1, 0)),
        (KeyCode::Right, (1, 0)),
    ] {
        assert_eq!(
            flow.handle_key(KeyEvent::new(code, KeyModifiers::SHIFT), None),
            FlowAction::ShootDir(delta.0, delta.1)
        );
    }
    // Shift without a direction key is not a shot.
    assert_eq!(
        flow.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::SHIFT), None),
        FlowAction::None
    );
}

// Reference: Space also shoots, using the last `PlayerDir`
// (`SRC/ELEMENTS.PAS:1351-1355`).
#[test]
fn space_shoots_in_the_last_direction() {
    let mut flow = flow(0);
    assert_eq!(
        flow.handle_key(key(KeyCode::Char(' ')), Some((0, 1))),
        FlowAction::Shoot
    );
    assert_eq!(
        flow.handle_key(key(KeyCode::Char(' ')), None),
        FlowAction::None
    );
}

// Reference: menu-selected play starts with `GamePaused := true`
// (SRC/GAME.PAS:1680-1682).
#[test]
fn begin_paused_starts_a_menu_game_paused() {
    let mut flow = flow(0);
    flow.begin_paused();
    assert_eq!(flow.mode(), Mode::Paused);
    assert_eq!(flow.status(), Some("Pausing..."));
    assert!(!flow.tick_allowed());
}

// Reference: SRC/GAME.PAS:1519-1568 pauses until a walkable move resumes.
#[test]
fn pause_freezes_ticks_and_a_successful_move_unpauses() {
    let mut flow = flow(0);
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('p')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::Paused);
    assert_eq!(flow.status(), Some("Pausing..."));
    assert!(!flow.tick_allowed());

    assert_eq!(
        flow.handle_key(key(KeyCode::Right), None),
        FlowAction::Move(1, 0)
    );
    assert_eq!(flow.mode(), Mode::Paused);
    flow.note_move_result(true);
    assert_eq!(flow.mode(), Mode::Playing);
    assert_eq!(flow.status(), None);
    assert!(flow.tick_allowed());
}

// Reference: SRC/GAME.PAS:1544-1567 only unpauses when the target is
// walkable; a blocked step keeps GamePaused true.
#[test]
fn blocked_paused_move_stays_paused() {
    let mut flow = flow(0);
    flow.handle_key(key(KeyCode::Char('p')), None);
    assert_eq!(
        flow.handle_key(key(KeyCode::Left), None),
        FlowAction::Move(-1, 0)
    );
    flow.note_move_result(false);
    assert_eq!(flow.mode(), Mode::Paused);
    assert!(!flow.tick_allowed());
}

// Reference: SRC/ELEMENTS.PAS:1302-1313 GamePromptEndPlay.
#[test]
fn end_game_prompt_accepts_yes_and_restores_on_no_or_escape() {
    let mut flow = flow(0);
    assert_eq!(flow.handle_key(key(KeyCode::Esc), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::EndGamePrompt);
    assert!(!flow.tick_allowed());
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('n')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::Playing);

    assert_eq!(
        flow.handle_key(key(KeyCode::Char('Q')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::EndGamePrompt);
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('y')), None),
        FlowAction::EndGame
    );
}

#[test]
fn end_game_prompt_returns_to_paused_when_cancelled() {
    let mut flow = flow(0);
    flow.handle_key(key(KeyCode::Char('p')), None);
    flow.handle_key(key(KeyCode::Esc), None);
    assert_eq!(flow.mode(), Mode::EndGamePrompt);
    assert_eq!(flow.handle_key(key(KeyCode::Esc), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::Paused);
}

// Reference: SRC/ELEMENTS.PAS:1340-1346 zero health shows the game-over
// message and ignores movement.
#[test]
fn game_over_shows_a_message_and_ignores_movement() {
    let mut flow = flow(100);
    flow.note_game_over(100);
    assert_eq!(flow.mode(), Mode::GameOver);
    assert_eq!(
        flow.game_over_message(),
        Some(" Game over  -  Press ESCAPE")
    );
    assert_eq!(flow.handle_key(key(KeyCode::Right), None), FlowAction::None);
    assert!(flow.tick_allowed());
}

// Reference: SRC/ELEMENTS.PAS:1340-1350 re-checks health every tick, so a
// heal after death resumes play.
#[test]
fn revived_game_returns_to_playing() {
    let mut flow = flow(100);
    flow.note_game_over(100);
    assert_eq!(flow.mode(), Mode::GameOver);
    flow.note_revived();
    assert_eq!(flow.mode(), Mode::Playing);
    assert_eq!(flow.game_over_message(), None);
}

#[test]
fn game_over_keeps_the_latest_score_while_objects_tick() {
    let mut flow = flow(100);
    flow.note_game_over(100);
    flow.note_game_over(300);
    assert_eq!(flow.mode(), Mode::GameOver);
    flow.handle_key(key(KeyCode::Esc), None);
    assert_eq!(flow.mode(), Mode::NameEntry);
    assert_eq!(flow.high_scores().entries()[0].score, -1);
    flow.handle_key(key(KeyCode::Enter), None);
    assert_eq!(flow.high_scores().entries()[0].score, 300);
}

#[test]
fn name_entry_preview_shows_the_pending_rank() {
    let mut flow = flow(250);
    flow.note_game_over(250);
    flow.handle_key(key(KeyCode::Esc), None);
    assert_eq!(flow.mode(), Mode::NameEntry);
    let lines = flow.preview_lines();
    assert!(lines[2].contains("-- You! --"));
    assert!(lines[2].contains("250"));
}

// Reference: `HighScoresAdd` sets `textWindow.LinePos := listPos`, the
// 1-based rank rather than the pending entry's display line
// (`SRC/EDITOR.PAS:1055`), and `TextWindowDraw` centers it with `$1C` arrows
// (`SRC/TXTWIND.PAS:147-157`, `201-210`).
#[test]
fn name_entry_preview_selects_the_reference_line_pos() {
    let mut flow = flow(1);
    for rank in 0..HIGH_SCORE_COUNT {
        let score = (HIGH_SCORE_COUNT - rank) as i16;
        flow.high_scores
            .insert(score, &format!("P{rank}"))
            .expect("table slot");
    }
    // The pending score ties the last entry (score 1), and the reference's
    // `<` scan inserts it before that entry (`listPos = 30`); the reference
    // centers that 1-based line, so the 0-based selection is 29.
    assert_eq!(flow.high_scores.rank_for(1), Some(HIGH_SCORE_COUNT - 1));
    assert_eq!(flow.preview_selected(), Some(HIGH_SCORE_COUNT - 1));

    let lines = flow.preview_lines();
    let title = flow.name_entry_title();
    let view = crate::tui::text_window::View {
        title: &title,
        lines: &lines,
        selected: flow.preview_selected(),
        start: None,
        viewing_file: false,
        without_formatting: false,
    };
    let grid = crate::tui::text_window::cells(&view);
    // `TextWindowDraw` centers `LinePos` on content row 7 (grid row 10). Line
    // 29 is `P27` (score 3); assert the independent expected text.
    assert_eq!(grid[10][2], ('»', 0x1C));
    assert_eq!(grid[10][46], ('«', 0x1C));
    let row: String = grid[10][4..47]
        .iter()
        .map(|(character, _)| *character)
        .collect();
    assert!(row.starts_with("    3  P27"), "selected row: {row:?}");
}

// Reference: `HighScoresInitTextWindow` omits entries with empty names, but
// `HighScoresAdd` computes `listPos` from the full table
// (`SRC/EDITOR.PAS:972-986`, `1045-1055`). When `LinePos` passes `LineCount`,
// `TextWindowDrawLine` still draws the `$1C` arrow row; at
// `LinePos = LineCount + 1` the inner separator overwrites it
// (`SRC/TXTWIND.PAS:154-158`, `189-190`).
#[test]
fn name_entry_preview_follows_an_out_of_range_line_pos() {
    let mut arrow_flow = flow(1);
    for _ in 0..4 {
        arrow_flow.high_scores.insert(10, "").expect("table slot");
    }
    // Four empty-named scores rank above the pending score, so `listPos = 5`
    // while the preview has only the header, separator, and pending entry.
    assert_eq!(arrow_flow.preview_selected(), Some(4));
    let lines = arrow_flow.preview_lines();
    assert_eq!(lines.len(), 3);
    let title = arrow_flow.name_entry_title();
    let view = crate::tui::text_window::View {
        title: &title,
        lines: &lines,
        selected: arrow_flow.preview_selected(),
        start: None,
        viewing_file: false,
        without_formatting: false,
    };
    let grid = crate::tui::text_window::cells(&view);
    // `LinePos = 5 = LineCount + 2`: the centered row is the arrow row.
    assert_eq!(grid[10][2], ('»', 0x1C));
    assert_eq!(grid[10][46], ('«', 0x1C));
    assert_eq!(grid[10][4], (' ', 0x1C));

    // Three empty-named scores give `LinePos = 4 = LineCount + 1`, so the
    // reference's inner separator overwrites the arrow row.
    let mut separator_flow = flow(1);
    for _ in 0..3 {
        separator_flow
            .high_scores
            .insert(10, "")
            .expect("table slot");
    }
    assert_eq!(separator_flow.preview_selected(), Some(3));
    let lines = separator_flow.preview_lines();
    assert_eq!(lines.len(), 3);
    let view = crate::tui::text_window::View {
        title: &title,
        lines: &lines,
        selected: separator_flow.preview_selected(),
        start: None,
        viewing_file: false,
        without_formatting: false,
    };
    let grid = crate::tui::text_window::cells(&view);
    assert_eq!(grid[10][6], (crate::tui::cp437::cp437_char(7), 0x1E));
    assert_eq!(grid[10][11], (crate::tui::cp437::cp437_char(7), 0x1E));
}

// Reference: for a score that ranks first, `listPos = 1` selects the 1-based
// header line, not the pending `-- You! --` entry (`SRC/EDITOR.PAS:1045-1055`,
// `SRC/TXTWIND.PAS:201-210`). This is the DOS `nameentry` checkpoint's layout.
#[test]
fn name_entry_preview_selects_the_header_for_rank_one() {
    let mut flow = flow(500);
    flow.note_game_over(500);
    flow.handle_key(key(KeyCode::Esc), None);
    assert_eq!(flow.mode(), Mode::NameEntry);
    assert_eq!(flow.preview_selected(), Some(0));

    let lines = flow.preview_lines();
    assert_eq!(lines[0], "Score  Name");
    let title = flow.name_entry_title();
    let view = crate::tui::text_window::View {
        title: &title,
        lines: &lines,
        selected: flow.preview_selected(),
        start: None,
        viewing_file: false,
        without_formatting: false,
    };
    let grid = crate::tui::text_window::cells(&view);
    assert_eq!(grid[10][2], ('»', 0x1C));
    assert_eq!(grid[10][46], ('«', 0x1C));
    assert_eq!(grid[10][4], ('S', 0x1E));
}

#[test]
fn qualifying_game_over_opens_name_entry_and_saves() {
    let mut flow = flow(250);
    flow.note_game_over(250);
    assert_eq!(flow.handle_key(key(KeyCode::Esc), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::NameEntry);

    for character in "ACE".chars() {
        flow.handle_key(key(KeyCode::Char(character)), None);
    }
    assert_eq!(flow.name(), "ACE");
    assert_eq!(
        flow.handle_key(key(KeyCode::Backspace), None),
        FlowAction::None
    );
    assert_eq!(flow.name(), "AC");
    flow.handle_key(key(KeyCode::Char('E')), None);
    // `HighScoresAdd` closes the preview after the name prompt and returns to
    // the title (`SRC/EDITOR.PAS:1039-1069`, `SRC/GAME.PAS:1596-1599`).
    assert_eq!(
        flow.handle_key(key(KeyCode::Enter), None),
        FlowAction::EndGame
    );
    assert_eq!(flow.high_scores().entries()[0].name, "ACE");
    assert_eq!(flow.high_scores().entries()[0].score, 250);
}

// Reference: SRC/GAME.PAS:1066-1067 clears the name buffer before the
// prompt, so Escape saves an empty name.
#[test]
fn escaping_name_entry_saves_an_empty_name() {
    let mut flow = flow(50);
    flow.note_game_over(50);
    flow.handle_key(key(KeyCode::Esc), None);
    assert_eq!(flow.mode(), Mode::NameEntry);
    flow.handle_key(key(KeyCode::Char('X')), None);
    assert_eq!(
        flow.handle_key(key(KeyCode::Esc), None),
        FlowAction::EndGame
    );
    assert_eq!(flow.high_scores().entries()[0].score, 50);
    assert!(flow.high_scores().entries()[0].name.is_empty());
}

#[test]
fn non_qualifying_game_over_exits_without_entries() {
    let mut flow = flow(0);
    flow.note_game_over(0);
    assert_eq!(
        flow.handle_key(key(KeyCode::Esc), None),
        FlowAction::EndGame
    );
}

#[test]
fn name_entry_rejects_non_ascii_and_caps_at_the_prompt_width() {
    let mut flow = flow(100);
    flow.note_game_over(100);
    flow.handle_key(key(KeyCode::Esc), None);
    flow.handle_key(key(KeyCode::Char('é')), None);
    assert!(flow.name().is_empty());
    flow.handle_key(
        KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL),
        None,
    );
    assert!(flow.name().is_empty());
    for _ in 0..60 {
        flow.handle_key(key(KeyCode::Char('A')), None);
    }
    assert_eq!(flow.name().len(), NAME_INPUT_LIMIT);
}

#[test]
fn commit_name_writes_a_high_score_file() {
    let dir =
        std::env::temp_dir().join(format!("zzt-port-game-flow-{}-commit", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let world_path = dir.join("DEMO.ZZT");
    std::fs::write(&world_path, b"placeholder").expect("write world");
    let mut flow = GameFlow::new(Some(&world_path), "DEMO", 250);
    flow.note_game_over(250);
    flow.handle_key(key(KeyCode::Esc), None);
    for character in "ACE".chars() {
        flow.handle_key(key(KeyCode::Char(character)), None);
    }
    flow.handle_key(key(KeyCode::Enter), None);
    let path = dir.join("DEMO.HI");
    let loaded = HighScoreList::load(&path).expect("load saved file");
    assert_eq!(loaded.entries()[0].name, "ACE");
    assert_eq!(loaded.entries()[0].score, 250);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn set_world_updates_the_linked_file_directory() {
    let (mut flow, dir) = flow_with_world("set-world");
    let new_path = dir.join("OTHER.ZZT");
    std::fs::write(&new_path, b"placeholder").expect("write world");
    std::fs::write(dir.join("TITLE.HLP"), b"Linked text").expect("write help");

    flow.set_world(Some(&new_path), "OTHER", 0);
    assert_eq!(flow.world_name(), "OTHER");
    let (lines, filename) = flow
        .load_linked_file("TITLE.HLP", false)
        .expect("linked file resolves beside the new world");
    assert_eq!(lines, ["Linked text"]);
    assert_eq!(filename, "TITLE.HLP");
    let _ = std::fs::remove_dir_all(&dir);
}

fn flow_with_world(name: &str) -> (GameFlow, std::path::PathBuf) {
    let dir =
        std::env::temp_dir().join(format!("zzt-port-game-flow-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let world_path = dir.join("DEMO.ZZT");
    std::fs::write(&world_path, b"placeholder").expect("write world");
    let flow = GameFlow::new(Some(&world_path), "DEMO", 0);
    (flow, dir)
}

/// Writes a canonical `ZZT.DAT` beside the world for resource lookup.
fn write_zztdat(dir: &std::path::Path, entries: &[(&str, &[&[u8]])]) {
    use crate::zztdat::{HEADER_SIZE, MAX_RESOURCE_DATA_FILES};

    let mut data = vec![0u8; HEADER_SIZE];
    data[0..2].copy_from_slice(&(entries.len() as i16).to_le_bytes());
    let mut offset = HEADER_SIZE;
    for (index, (name, lines)) in entries.iter().enumerate() {
        let name_start = 2 + index * 51;
        data[name_start] = name.len() as u8;
        data[name_start + 1..name_start + 1 + name.len()].copy_from_slice(name.as_bytes());
        let offset_start = 2 + MAX_RESOURCE_DATA_FILES * 51 + index * 4;
        data[offset_start..offset_start + 4].copy_from_slice(&(offset as u32).to_le_bytes());

        let mut entry = Vec::new();
        for line in *lines {
            entry.push(line.len() as u8);
            entry.extend_from_slice(line);
        }
        entry.push(1);
        entry.push(b'@');
        data.extend_from_slice(&entry);
        offset += entry.len();
    }
    fs::write(dir.join("ZZT.DAT"), data).expect("write ZZT.DAT");
}

// Reference: `UpCase(InputKeyPressed)` selects the `S` save branch
// (`SRC/ELEMENTS.PAS:1407`, `1435`), so lowercase `s` also saves now that
// WASD movement is gone.
#[test]
fn lowercase_s_opens_the_save_prompt() {
    let mut flow = flow(0);
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('s')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::SavePrompt);
    assert_eq!(flow.save_name(), "SAVED");
}

// Reference: SRC/ELEMENTS.PAS:1435 opens GameWorldSave with `.SAV`, and
// SRC/ZZT.PAS:168 defaults SavedGameFileName to `SAVED`.
#[test]
fn save_prompt_opens_with_the_reference_default_and_saves() {
    let (mut flow, dir) = flow_with_world("save-default");
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('S')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::SavePrompt);
    assert_eq!(flow.save_name(), "SAVED");
    assert_eq!(flow.save_input_line(), "SAVED.SAV");
    assert_eq!(flow.save_path(), Some(dir.join("SAVED.SAV")));
    assert!(!flow.tick_allowed());

    // The first printable key clears the default buffer (GAME.PAS:580-581).
    flow.handle_key(key(KeyCode::Char('x')), None);
    flow.handle_key(key(KeyCode::Char('y')), None);
    assert_eq!(flow.save_name(), "XY");
    flow.handle_key(key(KeyCode::Backspace), None);
    assert_eq!(flow.save_name(), "X");

    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::Save);
    flow.note_save_result(Ok(()));
    assert_eq!(flow.mode(), Mode::Playing);
    // `GameWorldSave` shows no notice (`SRC/GAME.PAS:815-826`).
    assert_eq!(flow.status(), None);
    assert!(flow.tick_allowed());

    // The successful name is remembered for the next prompt
    // (`filename := newFilename`, GAME.PAS:822).
    flow.handle_key(key(KeyCode::Char('S')), None);
    assert_eq!(flow.save_name(), "X");
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: SRC/GAME.PAS:606-608 restores oldBuffer on Escape.
#[test]
fn save_prompt_escape_restores_the_default_without_saving() {
    let (mut flow, dir) = flow_with_world("save-escape");
    flow.handle_key(key(KeyCode::Char('S')), None);
    flow.handle_key(key(KeyCode::Char('A')), None);
    assert_eq!(flow.save_name(), "A");
    assert_eq!(flow.handle_key(key(KeyCode::Esc), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::Playing);
    assert_eq!(flow.save_name(), "SAVED");
    assert!(flow.tick_allowed());
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: PROMPT_ALPHANUM accepts A-Z, 0-9, and '-', upper-cases letters,
// and stops at the prompt width (GAME.PAS:591-598, 639).
#[test]
fn save_prompt_filters_input_and_caps_the_stem() {
    let (mut flow, dir) = flow_with_world("save-filter");
    flow.handle_key(key(KeyCode::Char('S')), None);
    flow.handle_key(key(KeyCode::Char('a')), None);
    flow.handle_key(key(KeyCode::Char('1')), None);
    flow.handle_key(key(KeyCode::Char('-')), None);
    flow.handle_key(key(KeyCode::Char('.')), None);
    flow.handle_key(
        KeyEvent::new(KeyCode::Char('b'), KeyModifiers::CONTROL),
        None,
    );
    assert_eq!(flow.save_name(), "A1-");
    for _ in 0..10 {
        flow.handle_key(key(KeyCode::Char('Z')), None);
    }
    assert_eq!(flow.save_name().len(), SAVE_NAME_LIMIT);
    assert_eq!(flow.save_name(), "A1-ZZZZZ");
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: GameWorldSave only saves when the prompted name is non-empty
// (GAME.PAS:821).
#[test]
fn save_prompt_with_an_empty_name_does_not_save() {
    let (mut flow, dir) = flow_with_world("save-empty");
    flow.handle_key(key(KeyCode::Char('S')), None);
    for _ in 0..DEFAULT_SAVE_NAME.len() {
        flow.handle_key(key(KeyCode::Backspace), None);
    }
    assert!(flow.save_name().is_empty());
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::Playing);
    assert!(flow.tick_allowed());
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: a save write error calls `DisplayIOError` and returns to the play
// loop (`SRC/GAME.PAS:652-680`, `815-826`); the prompt does not stay open.
#[test]
fn save_prompt_failure_returns_to_play() {
    let (mut flow, dir) = flow_with_world("save-error");
    flow.handle_key(key(KeyCode::Char('S')), None);
    flow.handle_key(key(KeyCode::Char('A')), None);
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::Save);
    flow.note_save_result(Err("Could not save game: denied".to_string()));
    assert_eq!(flow.mode(), Mode::IoError);
    assert_eq!(flow.save_error(), None);
    assert!(!flow.tick_allowed());
    flow.handle_key(key(KeyCode::Enter), None);
    assert_eq!(flow.mode(), Mode::Playing);
    assert!(flow.tick_allowed());

    // A new `S` reopens the prompt with the remembered name.
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('S')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::SavePrompt);
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: GAME.PAS:579-581 clears the buffer on the first printable key
// before the mode filter runs; GAME.PAS:604 consumes the flag after any key.
#[test]
fn save_prompt_first_printable_key_clears_even_when_rejected() {
    let (mut flow, dir) = flow_with_world("save-first-key");
    flow.handle_key(key(KeyCode::Char('S')), None);
    flow.handle_key(key(KeyCode::Char('.')), None);
    assert_eq!(flow.save_name(), "");
    flow.handle_key(key(KeyCode::Char('x')), None);
    assert_eq!(flow.save_name(), "X");
    flow.handle_key(key(KeyCode::Esc), None);

    // Backspace is not printable, so it consumes the flag without clearing
    // the default; the next printable key appends.
    flow.handle_key(key(KeyCode::Char('S')), None);
    assert_eq!(flow.save_name(), "SAVED");
    flow.handle_key(key(KeyCode::Backspace), None);
    assert_eq!(flow.save_name(), "SAVE");
    flow.handle_key(key(KeyCode::Char('x')), None);
    assert_eq!(flow.save_name(), "SAVEX");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn save_prompt_left_deletes_and_escape_restores_the_remembered_name() {
    let (mut flow, dir) = flow_with_world("save-remember");
    flow.handle_key(key(KeyCode::Char('S')), None);
    for character in "RUN1".chars() {
        flow.handle_key(key(KeyCode::Char(character)), None);
    }
    assert_eq!(flow.save_name(), "RUN1");
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::Save);
    flow.note_save_result(Ok(()));

    flow.handle_key(key(KeyCode::Char('S')), None);
    assert_eq!(flow.save_name(), "RUN1");
    flow.handle_key(key(KeyCode::Left), None);
    assert_eq!(flow.save_name(), "RUN");
    flow.handle_key(key(KeyCode::Esc), None);
    assert_eq!(flow.save_name(), "RUN1");

    // Enter with an emptied remembered name cancels without saving.
    flow.handle_key(key(KeyCode::Char('S')), None);
    for _ in 0.."RUN1".len() {
        flow.handle_key(key(KeyCode::Backspace), None);
    }
    assert!(flow.save_name().is_empty());
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::Playing);
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: a failed save returns to play and a new prompt starts from the
// remembered name (`SRC/GAME.PAS:815-826`).
#[test]
fn a_new_save_prompt_after_a_failure_uses_the_remembered_name() {
    let (mut flow, dir) = flow_with_world("save-cancel-error");
    flow.handle_key(key(KeyCode::Char('S')), None);
    flow.handle_key(key(KeyCode::Char('A')), None);
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::Save);
    flow.note_save_result(Err("Could not save game: denied".to_string()));
    assert_eq!(flow.mode(), Mode::IoError);
    assert_eq!(flow.save_error(), None);
    flow.handle_key(key(KeyCode::Enter), None);
    assert_eq!(flow.mode(), Mode::Playing);
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('S')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::SavePrompt);
    assert_eq!(flow.save_name(), "A");
    flow.handle_key(key(KeyCode::Esc), None);
    assert_eq!(flow.mode(), Mode::Playing);
    assert_eq!(flow.save_name(), "A");
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `?` in `ElementPlayerTick` opens `GameDebugPrompt`
// (SRC/ELEMENTS.PAS:1453-1456) with an eleven-column any-character prompt
// (SRC/GAME.PAS:1364).
#[test]
fn question_mark_opens_a_modal_debug_prompt() {
    let mut flow = flow(0);
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('?')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::DebugPrompt);
    assert!(!flow.tick_allowed());
    assert_eq!(flow.debug_input(), "");

    for character in "HEALTH".chars() {
        flow.handle_key(key(KeyCode::Char(character)), None);
    }
    assert_eq!(flow.debug_input(), "HEALTH");
    for _ in 0..10 {
        flow.handle_key(key(KeyCode::Char('X')), None);
    }
    assert_eq!(flow.debug_input().len(), DEBUG_INPUT_LIMIT);
    assert_eq!(
        flow.handle_key(key(KeyCode::Backspace), None),
        FlowAction::None
    );
    assert_eq!(flow.debug_input().len(), DEBUG_INPUT_LIMIT - 1);

    assert_eq!(
        flow.handle_key(key(KeyCode::Esc), None),
        FlowAction::Debug(String::new())
    );
    assert_eq!(flow.mode(), Mode::Playing);
    assert_eq!(flow.debug_input(), "");
    assert!(flow.tick_allowed());
}

#[test]
fn debug_prompt_accepts_input_and_returns_the_command() {
    let mut flow = flow(0);
    flow.handle_key(key(KeyCode::Char('?')), None);
    for character in "+debug".chars() {
        flow.handle_key(key(KeyCode::Char(character)), None);
    }
    assert_eq!(
        flow.handle_key(key(KeyCode::Enter), None),
        FlowAction::Debug("+debug".to_string())
    );
    assert_eq!(flow.mode(), Mode::Playing);
    assert!(flow.tick_allowed());
}

// Reference: the paused branch of `GamePlayLoop` does not call
// `ElementPlayerTick`, so `?` stays a pause key press (`GAME.PAS:1519-1568`).
#[test]
fn question_mark_does_not_open_the_debug_prompt_while_paused() {
    let mut flow = flow(0);
    flow.handle_key(key(KeyCode::Char('p')), None);
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('?')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::Paused);
    assert_eq!(flow.debug_input(), "");
}

// Reference: `SoundEnabled := true` at startup (`SOUNDS.PAS:348`) and `B`
// toggles it (`ELEMENTS.PAS:1441-1446`).
#[test]
fn b_toggles_the_sound_state() {
    let mut flow = flow(0);
    assert!(flow.sound_enabled());
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('B')), None),
        FlowAction::ToggleSound
    );
    assert!(!flow.sound_enabled());
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('b')), None),
        FlowAction::ToggleSound
    );
    assert!(flow.sound_enabled());
}

// Reference: `H` displays `GAME.HLP` with the `Playing ZZT` title
// (`ELEMENTS.PAS:1447-1448`, `TXTWIND.PAS:619-632`).
#[test]
fn h_opens_the_game_help_window_from_beside_the_world() {
    let (mut flow, dir) = flow_with_world("help-game");
    // Lowercase on disk exercises DOS-style case-insensitive resolution.
    fs::write(dir.join("game.hlp"), b"Playing ZZT\r\n\xB1Second line\r\n").unwrap();

    assert_eq!(
        flow.handle_key(key(KeyCode::Char('H')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(flow.help_title(), "Playing ZZT");
    assert_eq!(
        flow.help_window_lines(),
        vec!["Playing ZZT", "▒Second line"]
    );
    assert!(!flow.tick_allowed());

    assert_eq!(flow.handle_key(key(KeyCode::Esc), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::Playing);
    assert!(flow.tick_allowed());
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `F` displays `ORDER.HLP` with the `Order form` title
// (`ELEMENTS.PAS:1450-1451`).
#[test]
fn f_opens_the_order_form() {
    let (mut flow, dir) = flow_with_world("help-order");
    fs::write(dir.join("ORDER.HLP"), b"Order ZZT today!\r\n").unwrap();

    assert_eq!(
        flow.handle_key(key(KeyCode::Char('f')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(flow.help_title(), "Order form");
    assert_eq!(flow.help_window_lines(), vec!["Order ZZT today!"]);
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `TextWindowDisplayFile` does nothing when the file has no
// lines (`TXTWIND.PAS:619-632`).
#[test]
fn a_missing_help_file_leaves_play_unchanged() {
    let (mut flow, dir) = flow_with_world("help-missing");
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('H')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::Playing);
    assert!(flow.tick_allowed());

    assert_eq!(
        flow.handle_key(key(KeyCode::Char('F')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::Playing);
    assert!(flow.tick_allowed());
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `TextWindowSelect` moves by one line, pages by
// `TextWindowHeight - 4`, and clamps the selection (`TXTWIND.PAS:273-368`).
#[test]
fn help_window_scrolls_and_clamps() {
    let (mut flow, dir) = flow_with_world("help-scroll");
    let mut content = String::new();
    for line in 0..40 {
        content.push_str(&format!("Line {line}\r\n"));
    }
    fs::write(dir.join("GAME.HLP"), content).unwrap();

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(flow.help_selected(), 0);
    assert_eq!(flow.help_scroll(), 0);
    assert_eq!(flow.help_window_lines().len(), 15);

    flow.handle_key(key(KeyCode::PageDown), None);
    assert_eq!(flow.help_selected(), 14);
    assert_eq!(flow.help_scroll(), 7);
    flow.handle_key(key(KeyCode::PageDown), None);
    assert_eq!(flow.help_selected(), 28);
    assert_eq!(flow.help_scroll(), 21);
    flow.handle_key(key(KeyCode::PageDown), None);
    assert_eq!(flow.help_selected(), 39);
    assert_eq!(flow.help_scroll(), 25);
    assert_eq!(
        flow.help_window_lines().last().map(String::as_str),
        Some("Line 39")
    );
    flow.handle_key(key(KeyCode::Up), None);
    assert_eq!(flow.help_selected(), 38);
    assert_eq!(flow.help_scroll(), 25);
    flow.handle_key(key(KeyCode::PageUp), None);
    assert_eq!(flow.help_selected(), 24);
    assert_eq!(flow.help_scroll(), 17);
    flow.handle_key(key(KeyCode::PageUp), None);
    assert_eq!(flow.help_selected(), 10);
    assert_eq!(flow.help_scroll(), 3);
    flow.handle_key(key(KeyCode::PageUp), None);
    assert_eq!(flow.help_selected(), 0);
    assert_eq!(flow.help_scroll(), 0);

    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::Playing);
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `TextWindowDrawLine` strips `$` headings and the text before
// `;` on `!`/`:` lines (`TXTWIND.PAS:161-187`).
#[test]
fn help_lines_strip_reference_formatting_markers() {
    let (mut flow, dir) = flow_with_world("help-format");
    fs::write(
        dir.join("GAME.HLP"),
        b"$Getting Started.\r\n!-license;License information\r\n:Ov;Overview.\r\n!no-semicolon\r\nplain\r\n",
    )
    .unwrap();

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(
        flow.help_window_lines(),
        vec![
            "Getting Started.",
            "License information",
            "Overview.",
            "!no-semicolon",
            "plain",
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `TextWindowSelect` ignores keys other than scrolling and its
// close keys while the window is open (`TXTWIND.PAS:273-368`).
#[test]
fn help_window_ignores_play_keys() {
    let (mut flow, dir) = flow_with_world("help-keys");
    fs::write(dir.join("GAME.HLP"), b"Help\r\n").unwrap();
    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.mode(), Mode::HelpWindow);

    assert_eq!(
        flow.handle_key(key(KeyCode::Char('B')), None),
        FlowAction::None
    );
    assert!(flow.sound_enabled());
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('H')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::HelpWindow);

    assert_eq!(flow.handle_key(key(KeyCode::Esc), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::Playing);
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: the paused branch of `GamePlayLoop` does not run
// `ElementPlayerTick`, so `H`/`F`/`B` stay pause-time no-ops
// (`GAME.PAS:1519-1568`).
#[test]
fn help_and_sound_keys_do_nothing_while_paused() {
    let mut flow = flow(0);
    flow.handle_key(key(KeyCode::Char('p')), None);
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('H')), None),
        FlowAction::None
    );
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('F')), None),
        FlowAction::None
    );
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('B')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::Paused);
    assert!(flow.sound_enabled());
}

// Reference: `TextWindowSelect` keeps the selected `LinePos` visible while
// the window scrolls (`TXTWIND.PAS:273-368`).
#[test]
fn help_selection_offset_stays_inside_the_window() {
    let (mut flow, dir) = flow_with_world("help-offset");
    let mut content = String::new();
    for line in 0..20 {
        content.push_str(&format!("Line {line}\r\n"));
    }
    fs::write(dir.join("GAME.HLP"), content).unwrap();

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.help_selected_offset(), Some(0));
    flow.handle_key(key(KeyCode::PageDown), None);
    assert_eq!(flow.help_selected(), 14);
    assert_eq!(flow.help_scroll(), 5);
    assert_eq!(flow.help_selected_offset(), Some(9));
    flow.handle_key(key(KeyCode::Down), None);
    assert_eq!(flow.help_selected(), 15);
    assert_eq!(flow.help_scroll(), 5);
    assert_eq!(flow.help_selected_offset(), Some(10));
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: the title changes to `Press ENTER for more info` while a `!`
// line is selected (`TXTWIND.PAS:356-362`).
#[test]
fn help_window_title_hints_at_a_selected_link() {
    let (mut flow, dir) = flow_with_world("help-hint");
    fs::write(
        dir.join("GAME.HLP"),
        b"Plain\r\n!-license;License information\r\n",
    )
    .unwrap();

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.help_title(), "Playing ZZT");
    assert_eq!(flow.help_window_title(), "Playing ZZT");
    flow.handle_key(key(KeyCode::Down), None);
    assert_eq!(flow.help_selected(), 1);
    assert_eq!(flow.help_window_title(), "«Press ENTER for more info»");
    flow.handle_key(key(KeyCode::Up), None);
    assert_eq!(flow.help_window_title(), "Playing ZZT");
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: Enter on `!-file;text` opens the linked help file
// (`TXTWIND.PAS:293-334`, `518-598`). A name without a dot gets `.HLP`, and
// lookup is case-insensitive.
#[test]
fn enter_follows_a_file_link_with_hlp_appending() {
    let (mut flow, dir) = flow_with_world("help-link-file");
    fs::write(dir.join("GAME.HLP"), b"!-license;License information\r\n").unwrap();
    fs::write(dir.join("license.hlp"), b"License terms\r\nSecond line\r\n").unwrap();

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(
        flow.help_window_lines(),
        vec!["License terms", "Second line"]
    );
    // Enter on a plain line closes the window.
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::Playing);
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `TextWindowSelect` accepts on Enter, or on Shift+Left/Right
// because `InputUpdate` sets `InputShiftPressed` only for a horizontal movement
// key (`TXTWIND.PAS:291`, `362`; `INPUT.PAS:239-242`).
#[test]
fn shift_accepts_a_help_link_like_enter() {
    let (mut flow, dir) = flow_with_world("help-shift");
    fs::write(dir.join("GAME.HLP"), b"!-license;License information\r\n").unwrap();
    fs::write(dir.join("license.hlp"), b"License terms\r\n").unwrap();

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(
        flow.handle_key(KeyEvent::new(KeyCode::Left, KeyModifiers::SHIFT), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(flow.help_window_lines(), vec!["License terms"]);
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `TextWindowOpenFile` calls `TextWindowInitState`, which sets
// `LinePos := 1` (`TXTWIND.PAS:542`, `93-100`), so a file link opens on the
// first line regardless of the previous selection.
#[test]
fn following_a_file_link_resets_the_selection_to_the_first_line() {
    let (mut flow, dir) = flow_with_world("help-link-reset");
    fs::write(
        dir.join("GAME.HLP"),
        b"Line 0\r\nLine 1\r\n!-target;Target\r\n",
    )
    .unwrap();
    fs::write(dir.join("TARGET.HLP"), b"Target 0\r\nTarget 1\r\n").unwrap();

    flow.handle_key(key(KeyCode::Char('H')), None);
    flow.handle_key(key(KeyCode::Down), None);
    flow.handle_key(key(KeyCode::Down), None);
    assert_eq!(flow.help_selected(), 2);
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(flow.help_selected(), 0);
    assert_eq!(flow.help_window_lines(), vec!["Target 0", "Target 1"]);
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `TextWindowSelect` only redraws the link hint when the
// selection moves (`TXTWIND.PAS:350-358`); opening a file resets `LinePos`
// to the first line without showing a hint even if that line is a `!` link.
#[test]
fn opening_a_file_from_a_nonzero_selection_does_not_show_the_link_hint() {
    let (mut flow, dir) = flow_with_world("help-file-hint");
    fs::write(
        dir.join("GAME.HLP"),
        b"Line 0\r\nLine 1\r\n!-target;Target\r\n",
    )
    .unwrap();
    fs::write(dir.join("TARGET.HLP"), b"!-next;Next\r\nOther\r\n").unwrap();

    flow.handle_key(key(KeyCode::Char('H')), None);
    flow.handle_key(key(KeyCode::Down), None);
    flow.handle_key(key(KeyCode::Down), None);
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::None);

    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(flow.help_selected(), 0);
    assert_eq!(flow.help_window_title(), "Playing ZZT");
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: an empty `pointerStr` becomes `:` and scans for the first
// matching label (`TXTWIND.PAS:293-334`).
#[test]
fn an_empty_link_pointer_jumps_to_the_first_label() {
    let (mut flow, dir) = flow_with_world("help-empty-link");
    fs::write(
        dir.join("GAME.HLP"),
        b"!\r\nIntro\r\n:first;First label\r\n",
    )
    .unwrap();

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(flow.help_selected(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_empty_link_pointer_closes_without_a_label() {
    let (mut flow, dir) = flow_with_world("help-empty-link-missing");
    fs::write(dir.join("GAME.HLP"), b"!\r\nPlain\r\n").unwrap();

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::Playing);
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `TTextWindowLine` is a `string[50]` (`TXTWIND.PAS:35`), so
// plain-file `ReadLn` (`TXTWIND.PAS:567`) truncates longer lines.
#[test]
fn help_lines_are_truncated_to_the_reference_width() {
    let (mut flow, dir) = flow_with_world("help-truncate");
    let long_line = "A".repeat(60);
    fs::write(dir.join("GAME.HLP"), format!("{long_line}\r\n")).unwrap();

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.help_window_lines(), vec!["A".repeat(50)]);

    assert_eq!(
        flow.handle_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::ALT), None),
        FlowAction::None
    );
    let printed = fs::read(dir.join("GAME.TXT")).unwrap();
    let expected = format!("          {}\r\n\x0C", "A".repeat(50));
    assert_eq!(printed, expected.into_bytes());
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `TextWindowOpenFile` strips a leading `*` and skips the
// `ZZT.DAT` lookup, so the remaining name is always a plain file
// (`TXTWIND.PAS:531-540`).
#[test]
fn enter_follows_a_resource_marked_file_link() {
    let (mut flow, dir) = flow_with_world("help-link-resource");
    fs::write(dir.join("GAME.HLP"), b"!-*extra.hlp;Extra\r\n").unwrap();
    fs::write(dir.join("EXTRA.HLP"), b"Extra help\r\n").unwrap();
    write_zztdat(&dir, &[("EXTRA.HLP", &[b"Resource help"])]);

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(flow.help_window_lines(), vec!["Extra help"]);
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `TextWindowOpenFile` looks in `ZZT.DAT` before falling back to
// a plain file (`TXTWIND.PAS:544-570`). The terminator is kept as a trailing
// empty line (`TXTWIND.PAS:583-592`).
#[test]
fn help_opens_from_zzt_dat_before_a_plain_file() {
    let (mut flow, dir) = flow_with_world("help-dat");
    fs::write(dir.join("GAME.HLP"), b"Plain file\r\n").unwrap();
    write_zztdat(&dir, &[("GAME.HLP", &[b"$Resource help", b"From ZZT.DAT"])]);

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(flow.help_title(), "Playing ZZT");
    assert_eq!(
        flow.help_window_lines(),
        vec!["Resource help", "From ZZT.DAT", ""]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: an unprefixed link name also tries `ZZT.DAT` first
// (`TXTWIND.PAS:535-570`).
#[test]
fn an_unprefixed_link_reads_zzt_dat_when_the_plain_file_is_missing() {
    let (mut flow, dir) = flow_with_world("help-link-dat");
    fs::write(dir.join("GAME.HLP"), b"!-license;License\r\n").unwrap();
    write_zztdat(&dir, &[("LICENSE.HLP", &[b"From ZZT.DAT"])]);

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(flow.help_window_lines(), vec!["From ZZT.DAT", ""]);
    let _ = std::fs::remove_dir_all(&dir);
}

// A malformed or short `ZZT.DAT` is treated as absent; lookup falls back to
// the plain file (`TXTWIND.PAS:544-562`).
#[test]
fn a_malformed_zzt_dat_falls_back_to_the_plain_file() {
    let (mut flow, dir) = flow_with_world("help-dat-malformed");
    fs::write(dir.join("GAME.HLP"), b"Plain help\r\n").unwrap();
    fs::write(dir.join("ZZT.DAT"), b"short").unwrap();

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(flow.help_window_lines(), vec!["Plain help"]);
    let _ = std::fs::remove_dir_all(&dir);
}

// A parseable container without the requested entry falls back to the plain
// file (`TXTWIND.PAS:554-562`).
#[test]
fn a_zzt_dat_without_the_requested_entry_falls_back_to_the_plain_file() {
    let (mut flow, dir) = flow_with_world("help-dat-no-entry");
    fs::write(dir.join("GAME.HLP"), b"Plain help\r\n").unwrap();
    write_zztdat(&dir, &[("ORDER.HLP", &[b"Order form"])]);

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(flow.help_window_lines(), vec!["Plain help"]);
    let _ = std::fs::remove_dir_all(&dir);
}

// The container name resolves case-insensitively beside the world, like the
// other DOS asset lookups.
#[test]
fn a_lowercase_zzt_dat_is_resolved() {
    let (mut flow, dir) = flow_with_world("help-dat-lowercase");
    write_zztdat(&dir, &[("GAME.HLP", &[b"From lowercase container"])]);
    fs::rename(dir.join("ZZT.DAT"), dir.join("zzt.dat")).unwrap();

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(
        flow.help_window_lines(),
        vec!["From lowercase container", ""]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: once a `ZZT.DAT` entry matches, an unreadable entry leaves
// `LineCount = 0`; there is no plain-file fallback (`TXTWIND.PAS:561-595`).
#[test]
fn a_matching_zzt_dat_entry_with_no_readable_lines_closes_the_window() {
    let (mut flow, dir) = flow_with_world("help-dat-empty-entry");
    fs::write(dir.join("GAME.HLP"), b"Plain help\r\n").unwrap();
    write_zztdat(&dir, &[("GAME.HLP", &[b"Resource help"])]);
    let mut data = fs::read(dir.join("ZZT.DAT")).unwrap();
    let offset_start = 2 + 24 * 51;
    data[offset_start..offset_start + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    fs::write(dir.join("ZZT.DAT"), data).unwrap();

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.mode(), Mode::Playing);
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `Alt-P` prints whatever `TextWindowOpenFile` loaded, including
// `ZZT.DAT` entries (`TXTWIND.PAS:232-263`, `340-341`).
#[test]
fn alt_p_prints_a_zzt_dat_help_file() {
    let (mut flow, dir) = flow_with_world("help-dat-print");
    write_zztdat(&dir, &[("GAME.HLP", &[b"$Help", b"plain"])]);

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(
        flow.handle_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::ALT), None),
        FlowAction::None
    );
    let printed = fs::read(dir.join("GAME.TXT")).unwrap();
    let expected = format!(
        "{}{heading}\r\n          plain\r\n\r\n\x0C",
        " ".repeat((80 - "Help".len()) / 2),
        heading = "Help"
    );
    assert_eq!(printed, expected.into_bytes());
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: a missing linked file exits `TextWindowSelect` because
// `LineCount = 0` (`TXTWIND.PAS:619-632`, `304-311`).
#[test]
fn enter_closes_the_window_when_a_linked_file_is_missing() {
    let (mut flow, dir) = flow_with_world("help-link-missing");
    fs::write(dir.join("GAME.HLP"), b"!-missing;Missing file\r\n").unwrap();

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::Playing);
    let _ = std::fs::remove_dir_all(&dir);
}

// A world-supplied link cannot escape the asset directory: path separators
// and drive prefixes are rejected, so the window closes like a missing file.
#[test]
fn enter_rejects_a_linked_name_with_a_path() {
    let (mut flow, dir) = flow_with_world("help-link-path");
    fs::write(dir.join("GAME.HLP"), b"!-../secret;Secret\r\n").unwrap();

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::Playing);
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `!label;text` jumps to the first line whose prefix matches
// `:label` case-insensitively (`TXTWIND.PAS:317-331`).
#[test]
fn enter_jumps_to_a_local_label_case_insensitively() {
    let (mut flow, dir) = flow_with_world("help-link-label");
    fs::write(
        dir.join("GAME.HLP"),
        b"!ov;Overview\r\nSome text\r\n:OV;Overview text\r\n",
    )
    .unwrap();

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::HelpWindow);
    assert_eq!(flow.help_selected(), 2);
    assert_eq!(
        flow.help_window_lines(),
        vec!["Overview", "Some text", "Overview text"]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: an unknown label leaves Enter unconsumed, so the window closes
// (`TXTWIND.PAS:317-331`, `366-368`).
#[test]
fn enter_closes_the_window_for_an_unknown_label() {
    let (mut flow, dir) = flow_with_world("help-link-unknown");
    fs::write(dir.join("GAME.HLP"), b"!nope;No such label\r\n").unwrap();

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::Playing);
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `TextWindowPrint` centers `$` headings, strips the text before
// `;` on `!`/`:` lines, indents other lines by ten spaces, and ends with a
// form feed (`TXTWIND.PAS:232-263`).
#[test]
fn print_text_matches_the_reference_formatting() {
    let lines = vec![
        "$Title".to_string(),
        "!link;Link text".to_string(),
        ":label;Label text".to_string(),
        "plain".to_string(),
        String::new(),
        "!no-semicolon".to_string(),
    ];
    let text = format_print_text(&lines);
    let expected = format!(
        "{}{title}\r\nLink text\r\nLabel text\r\n          plain\r\n\r\n\r\n\x0C",
        " ".repeat((80 - "Title".len()) / 2),
        title = "Title"
    );
    assert_eq!(text, expected);
}

// Reference: `Alt-P` prints the loaded help file (`TXTWIND.PAS:340-341`).
// The port writes `<stem>.TXT` beside the world instead of the DOS printer.
#[test]
fn alt_p_prints_the_help_file_beside_the_world() {
    let (mut flow, dir) = flow_with_world("help-print");
    fs::write(
        dir.join("GAME.HLP"),
        b"$Help\r\n!-license;License\r\nplain\r\n",
    )
    .unwrap();

    flow.handle_key(key(KeyCode::Char('H')), None);
    assert_eq!(
        flow.handle_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::ALT), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::HelpWindow);
    let printed = fs::read(dir.join("GAME.TXT")).unwrap();
    let expected = format!(
        "{}{heading}\r\nLicense\r\n          plain\r\n\x0C",
        " ".repeat((80 - "Help".len()) / 2),
        heading = "Help"
    );
    assert_eq!(printed, expected.into_bytes());
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: OOP `!-file` links use `TextWindowOpenFile`'s DAT-then-plain
// lookup, append `.HLP` when there is no dot, and treat a missing or empty
// resource as absent (`SRC/TXTWIND.PAS:518-598`, `OOP.PAS:845-848`).
#[test]
fn linked_oop_files_resolve_and_reject_missing_or_empty_resources() {
    let (flow, dir) = flow_with_world("oop-file-link");
    fs::write(dir.join("HELP.HLP"), b"line one\rline two\r").unwrap();
    fs::write(dir.join("EMPTY.HLP"), b"").unwrap();

    let (lines, name) = flow
        .load_linked_file("HELP", true)
        .expect("plain file resolves");
    assert_eq!(lines, vec!["line one", "line two"]);
    assert_eq!(name, "HELP.HLP");
    assert!(flow.load_linked_file("MISSING", true).is_none());
    assert!(flow.load_linked_file("EMPTY", true).is_none());

    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `HighScoresAdd` closes the preview window and redraws the board
// after the name prompt (`SRC/EDITOR.PAS:1039-1069`); there is no browse
// window after entry.
#[test]
fn a_qualifying_game_over_does_not_open_the_table_after_name_entry_in_dos() {
    let mut flow = flow(100);
    flow.note_game_over(100);
    assert_eq!(flow.handle_key(key(KeyCode::Esc), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::NameEntry);
    assert_eq!(
        flow.handle_key(key(KeyCode::Enter), None),
        FlowAction::EndGame,
        "DOS closes the table and returns to the title after the name prompt"
    );
}

// Reference: `HighScoresAdd` does nothing for a non-qualifying score
// (`SRC/EDITOR.PAS:1046-1048`), so the game-over exit returns to the title.
#[test]
fn a_non_qualifying_game_over_does_not_open_the_table_in_dos() {
    let mut flow = flow(0);
    flow.high_scores.insert(100, "OLD");
    flow.note_game_over(0);
    assert_eq!(
        flow.handle_key(key(KeyCode::Esc), None),
        FlowAction::EndGame,
        "DOS returns to the title without a table"
    );
}

// Reference: the health-zero branch zeroes movement but the key `case` still
// runs (`SRC/ELEMENTS.PAS:1340-1349`, `1407-1456`), so `?` and `S` work while
// dead.
#[test]
fn a_dead_player_can_still_use_play_keys_in_dos() {
    let mut dead = flow(100);
    dead.note_game_over(100);
    assert_eq!(
        dead.handle_key(key(KeyCode::Char('?')), None),
        FlowAction::None
    );
    assert_eq!(dead.mode(), Mode::DebugPrompt);

    let mut save = GameFlow::new(None, "TEST", 100);
    save.note_game_over(100);
    assert_eq!(
        save.handle_key(key(KeyCode::Char('s')), None),
        FlowAction::None
    );
    assert_eq!(save.mode(), Mode::SavePrompt);
}

// Reference: the paused branch accepts only Esc (`SRC/GAME.PAS:1536-1537`);
// `Q` is ignored.
#[test]
fn q_is_ignored_while_paused_in_dos() {
    let mut flow = flow(0);
    flow.handle_key(key(KeyCode::Char('p')), None);
    assert_eq!(flow.mode(), Mode::Paused);
    assert_eq!(
        flow.handle_key(key(KeyCode::Char('q')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::Paused);
}

// Reference: `GameWorldSave` shows no "Saved" notice (`SRC/GAME.PAS:815-826`,
// `SRC/ELEMENTS.PAS:1435`).
#[test]
fn a_successful_save_does_not_show_a_saved_notice_in_dos() {
    let (mut flow, dir) = flow_with_world("save-no-notice");
    flow.handle_key(key(KeyCode::Char('S')), None);
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::Save);
    flow.note_save_result(Ok(()));
    assert_eq!(flow.mode(), Mode::Playing);
    assert_eq!(flow.status(), None, "DOS does not show a Saved notice");
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: a save write error calls `DisplayIOError` and returns to the play
// loop after the modal closes (`SRC/GAME.PAS:652-680`, `815-826`).
#[test]
fn a_failed_save_opens_the_display_io_error_modal() {
    let (mut flow, dir) = flow_with_world("save-error-notice");
    flow.handle_key(key(KeyCode::Char('S')), None);
    flow.handle_key(key(KeyCode::Char('A')), None);
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::Save);
    flow.note_save_result(Err("Could not save game: denied".to_string()));
    assert_eq!(flow.mode(), Mode::IoError);
    assert_eq!(flow.status(), None);

    // The modal wraps the play loop with `TextWindowSelect` scrolling; plain
    // Right stays open, Down scrolls `LinePos`, and Enter dismisses without moving.
    assert_eq!(flow.io_error_selected(), 0);
    assert_eq!(flow.handle_key(key(KeyCode::Down), None), FlowAction::None);
    assert_eq!(flow.io_error_selected(), 1);
    assert_eq!(flow.mode(), Mode::IoError);
    assert_eq!(flow.handle_key(key(KeyCode::Right), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::IoError);
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::None);
    assert_eq!(flow.mode(), Mode::Playing);
    assert_eq!(
        flow.handle_key(key(KeyCode::Right), None),
        FlowAction::Move(1, 0)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: the zero-health `ElementPlayerTick` key case blocks inside a
// modal; the game-over message stays on the board (`SRC/ELEMENTS.PAS:1340-1456`).
// A modal opened while dead returns to `GameOver`, not `Playing`.
#[test]
fn game_over_modals_return_to_game_over() {
    let (mut flow, dir) = flow_with_world("game-over-modals");
    fs::write(dir.join("GAME.HLP"), b"help\r\n").unwrap();
    flow.note_game_over(100);

    assert_eq!(
        flow.handle_key(key(KeyCode::Char('h')), None),
        FlowAction::None
    );
    assert_eq!(flow.mode(), Mode::HelpWindow);
    flow.handle_key(key(KeyCode::Esc), None);
    assert_eq!(flow.mode(), Mode::GameOver);

    flow.handle_key(key(KeyCode::Char('s')), None);
    assert_eq!(flow.mode(), Mode::SavePrompt);
    flow.handle_key(key(KeyCode::Esc), None);
    assert_eq!(flow.mode(), Mode::GameOver);

    flow.handle_key(key(KeyCode::Char('?')), None);
    assert_eq!(flow.mode(), Mode::DebugPrompt);
    flow.handle_key(key(KeyCode::Esc), None);
    assert_eq!(flow.mode(), Mode::GameOver);
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: a save write error calls `DisplayIOError` and returns to play
// (`SRC/GAME.PAS:652-680`, `815-826`); the prompt does not stay open.
#[test]
fn a_failed_save_returns_to_play_in_dos() {
    let (mut flow, dir) = flow_with_world("save-failure-returns");
    flow.handle_key(key(KeyCode::Char('S')), None);
    assert_eq!(flow.handle_key(key(KeyCode::Enter), None), FlowAction::Save);
    flow.note_save_result(Err("Could not save game: denied".to_string()));
    assert_eq!(flow.mode(), Mode::IoError);
    assert_eq!(flow.save_error(), None);
    flow.handle_key(key(KeyCode::Enter), None);
    assert_eq!(flow.mode(), Mode::Playing);
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference: `PromptString` writes `input := ''` when the buffer is erased, but
// Turbo Pascal keeps the stale `input[1]` byte (`SRC/GAME.PAS:1360`,
// `600-608`). A typed `+` that is erased before Enter/Esc still runs
// `WorldSetFlag('')`; a letter prefix does not.
#[test]
fn erased_debug_prefix_keeps_the_stale_byte() {
    let mut input = String::new();
    let mut first = true;
    let mut stale = 0u8;
    debug_prompt_key(&mut input, &mut first, &mut stale, key(KeyCode::Char('+')));
    debug_prompt_key(&mut input, &mut first, &mut stale, key(KeyCode::Backspace));
    assert!(input.is_empty());
    assert_eq!(effective_debug_input(&input, stale), "+");

    // Esc restores the empty old buffer by copying only its length byte, so
    // the stale `+` survives (`SRC/GAME.PAS:606-608`).
    let mut input = String::new();
    let mut first = true;
    let mut stale = 0u8;
    debug_prompt_key(&mut input, &mut first, &mut stale, key(KeyCode::Char('+')));
    let outcome = debug_prompt_key(&mut input, &mut first, &mut stale, key(KeyCode::Esc));
    assert_eq!(outcome, DebugPromptOutcome::Cancel);
    assert_eq!(effective_debug_input("", stale), "+");

    // A letter written at position 1 replaces the stale byte, but only the
    // `+`/`-` test matters; the reference still matches the empty command.
    let mut input = String::new();
    let mut first = true;
    let mut stale = 0u8;
    debug_prompt_key(&mut input, &mut first, &mut stale, key(KeyCode::Char('+')));
    debug_prompt_key(&mut input, &mut first, &mut stale, key(KeyCode::Backspace));
    debug_prompt_key(&mut input, &mut first, &mut stale, key(KeyCode::Char('H')));
    debug_prompt_key(&mut input, &mut first, &mut stale, key(KeyCode::Backspace));
    assert_eq!(stale, b'H', "position 1 now holds the later character");
    assert_eq!(effective_debug_input(&input, stale), "");

    // No typing at all: no stale prefix, so nothing changes.
    let mut input = String::new();
    let mut first = true;
    let mut stale = 0u8;
    let _ = debug_prompt_key(&mut input, &mut first, &mut stale, key(KeyCode::Enter));
    assert_eq!(effective_debug_input(&input, stale), "");
}

// Reference `SRC/TXTWIND.PAS:288-291`, `362`: in `Mode::HelpWindow`,
// Shift+Up, Shift+Down, Shift+8, and Shift+2 move the selection AND close the
// help window in the same key press.
#[test]
fn help_window_shift_up_down_moves_and_closes_r13_m2() {
    let (mut flow, dir) = flow_with_world("help-shift-vertical");
    fs::write(dir.join("GAME.HLP"), b"Line 0\r\nLine 1\r\nLine 2\r\n").unwrap();

    for (start_downs, code, expected_selected) in [
        (0, KeyCode::Down, 1),
        (2, KeyCode::Up, 1),
        (0, KeyCode::Char('2'), 1),
        (2, KeyCode::Char('8'), 1),
    ] {
        flow.handle_key(key(KeyCode::Char('H')), None);
        assert_eq!(flow.mode(), Mode::HelpWindow);
        for _ in 0..start_downs {
            flow.handle_key(key(KeyCode::Down), None);
        }
        flow.handle_key(KeyEvent::new(code, KeyModifiers::SHIFT), None);
        assert_eq!(flow.help_selected(), expected_selected);
        assert_eq!(
            flow.mode(),
            Mode::Playing,
            "Shift+{code:?} must move selection and close Mode::HelpWindow (R13-M2)"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// Reference `SRC/GAME.PAS:600-601`, `SRC/EDITOR.PAS:1067`: `Left`
// deletes the last character in high-score name entry, matching `Backspace`.
#[test]
fn name_entry_left_key_deletes_like_backspace_r14_l2() {
    let (mut flow, dir) = flow_with_world("name-entry-left");
    flow.note_game_over(100);
    flow.finish_game_over();
    assert_eq!(flow.mode(), Mode::NameEntry);

    flow.handle_key(key(KeyCode::Char('A')), None);
    flow.handle_key(key(KeyCode::Char('B')), None);
    flow.handle_key(key(KeyCode::Char('C')), None);
    assert_eq!(flow.name(), "ABC");

    flow.handle_key(key(KeyCode::Left), None);
    assert_eq!(flow.name(), "AB", "Left must delete in NameEntry (R14-L2)");
    flow.handle_key(key(KeyCode::Backspace), None);
    assert_eq!(flow.name(), "A");

    let _ = std::fs::remove_dir_all(&dir);
}
