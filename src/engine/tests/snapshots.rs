use super::*;

// Reference: `#ZAP` flips the label marker in the stat's `Data` bytes, and
// `BoardClose` serializes those bytes (`SRC/OOP.PAS:517-800`,
// `SRC/GAME.PAS:152-213`).
#[test]
fn snapshot_persists_zapped_labels() {
    let program = "@Zapper\r:TOUCH\rFirst\r#ZAP TOUCH\r#END\r:TOUCH\rSecond\r#END\r";
    let mut engine = Engine::from_board(board_with_object(program), empty_info());
    engine.tick_stat(1).unwrap();

    let live = engine.object(1).unwrap().program.clone();
    assert!(live.windows(7).any(|window| window == b"\r'TOUCH"));
    let labels = &engine.object(1).unwrap().labels;
    assert_eq!(labels.len(), 2);
    assert!(!labels[0].enabled);
    assert!(labels[1].enabled);

    let snapshot = engine.snapshot();
    assert_eq!(snapshot.boards[0].stats[1].data, live);
    assert_eq!(
        snapshot.boards[0].stats[1].data_pos,
        i16::try_from(engine.object(1).unwrap().position).unwrap()
    );

    let bytes = serialize_world(&snapshot).unwrap();
    let reloaded = Engine::new(&parse_world(&bytes).unwrap()).unwrap();
    assert_eq!(reloaded.object(1).unwrap().program, live);
    assert_eq!(
        reloaded.object(1).unwrap().position,
        engine.object(1).unwrap().position
    );
    let labels = &reloaded.object(1).unwrap().labels;
    assert_eq!(labels.len(), 1, "the zapped label loads as a comment");
    assert_eq!(labels[0].name, "TOUCH");
    assert!(labels[0].enabled);
}

// Reference: `#RESTORE` rewrites a `'` marker back to `:`, so the restored
// label must survive the serialized stat bytes (`SRC/OOP.PAS:517-800`).
#[test]
fn snapshot_persists_restored_labels() {
    let program = "@Zapper\r'TOUCH\r#RESTORE TOUCH\r#END\r:TOUCH\r#SET LATE\r#END\r";
    let mut engine = Engine::from_board(board_with_object(program), empty_info());
    engine.tick_stat(1).unwrap();

    let live = engine.object(1).unwrap().program.clone();
    assert!(live.windows(13).any(|window| window == b"\r:TOUCH\r#REST"));

    let snapshot = engine.snapshot();
    assert_eq!(snapshot.boards[0].stats[1].data, live);

    let bytes = serialize_world(&snapshot).unwrap();
    let reloaded = Engine::new(&parse_world(&bytes).unwrap()).unwrap();
    assert_eq!(reloaded.object(1).unwrap().program, live);
    let labels = &reloaded.object(1).unwrap().labels;
    assert_eq!(labels.len(), 2);
    assert!(
        labels
            .iter()
            .all(|label| label.name == "TOUCH" && label.enabled)
    );
}

// Reference: `WorldLoad` reports each board read through
// `SidebarAnimateLoading` (`SRC/GAME.PAS:743-748`); saved games load the
// same way.
#[test]
fn load_game_with_progress_reports_each_board() {
    let mut board = board_with_player();
    board.name = PascalString::new("One");
    let world = World {
        info: empty_info(),
        boards: vec![board],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let bytes = serialize_world(&world).unwrap();
    let path = std::env::temp_dir().join(format!("zzt-port-load-{}.sav", std::process::id()));
    std::fs::write(&path, &bytes).unwrap();

    let mut boards = Vec::new();
    let engine = Engine::load_game_with_progress(&path, |index| boards.push(index)).unwrap();
    assert_eq!(boards, vec![0]);
    assert_eq!(engine.info().current_board, 0);

    let _ = std::fs::remove_file(&path);
}

// Reference: the `R` restore path is `GameWorldLoad('.SAV')` ->
// `WorldLoad`/`BoardOpen` -> `BoardChange` -> `GamePlayLoop(true)` and does not
// call `BoardEnter` (`SRC/GAME.PAS:1659-1665`, `691-761`, `270-276`,
// `1416-1509`), so the saved board clock and start position are preserved and
// `BoardChange` resets stat 0's tile (ADR 0063).
#[test]
fn restore_preserves_the_clock_start_and_resets_stat_zero() {
    let mut board = board_with_player();
    board.info.start_player_x = 5;
    board.info.start_player_y = 5;
    board.info.time_limit_sec = 30;
    // The saved stat-0 tile is not the player; `BoardChange` must restore it.
    board.tiles[0][0] = crate::world::Tile::default();
    // A visible star must advance once in `TransitionDrawBoardChange`.
    board.tiles[2][2] = crate::world::Tile {
        element: crate::engine::E_STAR,
        color: 9,
    };
    let mut info = empty_info();
    info.board_time_sec = 12;
    info.board_time_hsec = 950;
    let engine = Engine::from_board(board, info);
    let path = std::env::temp_dir().join(format!("zzt-port-restore-{}.sav", std::process::id()));
    engine.save_game(&path).unwrap();

    let mut loaded = Engine::load_game(&path).unwrap();
    assert_eq!(loaded.board().info.start_player_x, 5);
    assert_eq!(loaded.board().info.start_player_y, 5);
    assert_eq!(loaded.info().board_time_sec, 12);
    assert_eq!(loaded.info().board_time_hsec, 950);
    let (x, y) = loaded.player_position();
    assert_eq!(
        loaded.tile(x, y).map(|tile| tile.element),
        Some(crate::engine::E_PLAYER)
    );
    assert_eq!(loaded.tile(x, y).map(|tile| tile.color), Some(0x1F));
    assert_eq!(
        loaded.tile(3, 3).map(|tile| tile.color),
        Some(10),
        "TransitionDrawBoardChange advances a visible star once"
    );

    let events = loaded.take_screen_events();
    assert_eq!(
        events
            .first()
            .map(|event| (event.appearance.glyph, event.appearance.attribute)),
        Some((219, 0x44)),
        "GameWorldLoad records the $44 fill first"
    );
    assert!(
        events
            .iter()
            .any(|event| event.x >= crate::world::BOARD_WIDTH as u8),
        "GamePlayLoop records the GameUpdateSidebar refresh"
    );

    let _ = std::fs::remove_file(&path);
}

// Reference: the `R` restore path does not call `BoardEnter`
// (`SRC/GAME.PAS:1659-1665`, `1307-1319`), so it must not add the dark-room
// hint even when the saved board is dark (ADR 0063).
#[test]
fn restore_skips_the_dark_room_hint() {
    let mut board = board_with_player();
    board.info.is_dark = true;
    let mut engine = Engine::from_board(board, empty_info());
    // `from_board` shows the initial hint; remove the timer and clear the
    // message bytes (simulating timer expiry; `DisplayMessage(0, '')` alone
    // leaves `Board.Info.Message` untouched per `SRC/GAME.PAS:1151-1160`) so
    // the save has no hint message and the restore must not add a new one.
    engine.clear_message();
    engine.state_mut().board.info.message.assign("");
    let path =
        std::env::temp_dir().join(format!("zzt-port-restore-hint-{}.sav", std::process::id()));
    engine.save_game(&path).unwrap();

    let loaded = Engine::load_game(&path).unwrap();
    assert!(loaded.board().info.message.is_empty());
    assert!(!loaded.has_message_timer());
    assert!(loaded.state().messages.is_empty());

    let _ = std::fs::remove_file(&path);
}

// Reference: `#BIND` replaces the bound stat's `Data` pointer and resets
// `position` to 0 (`SRC/OOP.PAS:791-797`); `BoardClose` writes the bytes.
#[test]
fn snapshot_persists_bound_programs() {
    let mut board = board_with_object("#BIND SOURCE\r#END\r");
    let source_id = add_object_stat(&mut board, "@Source\r#SET BOUND\r#END\r", 8, 8);
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    let bound = engine.object(1).unwrap();
    assert_eq!(bound.program, engine.object(source_id).unwrap().program);
    assert_eq!(bound.name.as_deref(), Some("Source"));

    let snapshot = engine.snapshot();
    assert_eq!(snapshot.boards[0].stats[1].data, bound.program);

    let bytes = serialize_world(&snapshot).unwrap();
    let reloaded = Engine::new(&parse_world(&bytes).unwrap()).unwrap();
    let loaded = reloaded.object(1).unwrap();
    assert_eq!(loaded.program, bound.program);
    assert_eq!(loaded.name.as_deref(), Some("Source"));
    assert_eq!(loaded.position, bound.position);
}

// Reference: `#BIND` adopts the target's `Data` pointer
// (`SRC/OOP.PAS:791-799`), so a later `#ZAP` on the binder also comments
// the target's program, and `BoardClose` writes the later stat as a
// negative `DataLen` link (`SRC/GAME.PAS:192-208`).
#[test]
fn bind_shares_zap_and_saves_a_negative_data_link() {
    let mut board = board_with_object("#BIND SOURCE\r");
    let source_id = add_object_stat(&mut board, "@Source\r:TOUCH\r#ZAP TOUCH\r#END\r", 8, 8);
    let mut engine = Engine::from_board(board, empty_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(
        engine.object(1).unwrap().program_group,
        engine.object(source_id).unwrap().program_group
    );

    engine.tick_stat(1).unwrap();
    let binder_program = engine.object(1).unwrap().program.clone();
    assert_eq!(binder_program, engine.object(source_id).unwrap().program);
    assert!(binder_program.windows(6).any(|window| window == b"'TOUCH"));

    let snapshot = engine.snapshot();
    assert_eq!(snapshot.boards[0].stats[1].shared_from, None);
    assert_eq!(
        snapshot.boards[0].stats[source_id].shared_from,
        Some(1),
        "the later stat records the earlier stat's Data index"
    );
    let bytes = serialize_world(&snapshot).unwrap();
    let reloaded = Engine::new(&parse_world(&bytes).unwrap()).unwrap();
    assert_eq!(
        reloaded.object(1).unwrap().program_group,
        reloaded.object(source_id).unwrap().program_group
    );
}

// Reference: `BoardClose` rewrites `DataLen` to a negative link only when
// `DataLen > 0` (`SRC/GAME.PAS:194-199`). `#BIND ALL` targets the first stat
// after the binder (`SRC/OOP.PAS:225-227`); when that stat is empty the binder
// adopts empty data (`791-799`), so both keep `DataLen 0` and DOS writes 0
// instead of a negative link. `sync_runtime_programs` skips empty programs.
#[test]
fn an_empty_bound_group_member_saves_with_zero_length_in_dos() {
    let mut board = board_with_player();
    // An empty stat with no program is the `#BIND ALL` target.
    board.stats.push(empty_stat(5, 5));
    let binder = add_object_stat(&mut board, "#BIND ALL\r#END\r", 6, 5);
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(binder).unwrap();

    let snapshot = engine.snapshot();
    assert_eq!(
        snapshot.boards[0].stats[binder].shared_from, None,
        "DOS leaves DataLen 0 for an empty shared group"
    );
}

// Reference: `BoardClose`'s dedup scan finds the single earlier sharer in a
// two-member group, so the second stat saves as `-1` (`SRC/GAME.PAS:192-198`).
// This is the control for the three-sharer case below: the latest-sharer rule
// must still produce `-1` when only one earlier sharer exists.
#[test]
fn two_bound_stats_save_the_earlier_sharer_in_dos() {
    let mut board = board_with_object("@Owner\r#END\r");
    let second = add_object_stat(&mut board, "#BIND OWNER\r#END\r", 6, 5);
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(second).unwrap();

    let snapshot = engine.snapshot();
    assert_eq!(
        snapshot.boards[0].stats[second].shared_from,
        Some(1),
        "a two-member group links to the only earlier sharer"
    );
    assert_eq!(snapshot.boards[0].stats[1].shared_from, None);

    let bytes = serialize_world(&snapshot).unwrap();
    let reloaded = Engine::new(&parse_world(&bytes).unwrap()).unwrap();
    assert_eq!(
        reloaded.object(second).unwrap().program,
        reloaded.object(1).unwrap().program
    );
}

// Reference: `BoardClose`'s shared-data dedup loop has no `break`, so the
// largest earlier sharer wins: three sharers save as `[data, -1, -2]`
// (`SRC/GAME.PAS:192-198`). `sync_runtime_programs` tracks the latest member of
// each `program_group` so the third stat links to the second, not the owner.
#[test]
fn three_bound_stats_save_the_largest_earlier_sharer_in_dos() {
    let mut board = board_with_object("@Owner\r#END\r");
    let second = add_object_stat(&mut board, "#BIND OWNER\r#END\r", 6, 5);
    let third = add_object_stat(&mut board, "#BIND OWNER\r#END\r", 7, 5);
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(second).unwrap();
    engine.tick_stat(third).unwrap();

    let snapshot = engine.snapshot();
    assert_eq!(snapshot.boards[0].stats[second].shared_from, Some(1));
    assert_eq!(
        snapshot.boards[0].stats[third].shared_from,
        Some(second as u16),
        "DOS's dedup loop has no break, so the largest earlier sharer wins"
    );
}

// Reference: `BoardClose`'s dedup loop starts at stat 1 (`SRC/GAME.PAS:192-198`),
// so stat 0 is never a shared-data target on either board switch or save. When
// two later stats `#BIND` stat 0, leaving and re-entering the board detaches
// them from stat 0 while keeping the two later stats shared with each other.
#[test]
fn stat_zero_sharing_detaches_on_board_change_in_dos() {
    let mut board0 = board_with_object("@P0\r#END\r");
    board0.stats[0].data = b"@P0\r#END\r".to_vec();
    board0.stats[0].data_pos = 0;
    board0.stats[1].shared_from = Some(0);
    let second = add_object_stat(&mut board0, "@P0\r#END\r", 6, 5);
    board0.stats[second].shared_from = Some(0);
    let board1 = board_with_object("@Other\r#END\r");

    let mut info = empty_info();
    info.current_board = 0;
    let world = World {
        info,
        boards: vec![board0, board1],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };

    let mut engine = Engine::new(&world).unwrap();
    assert_eq!(
        engine.object(1).unwrap().program_group,
        engine.object(0).unwrap().program_group,
        "precondition: crafted board loads stats 0, 1, and 2 in one group"
    );

    // Leave board 0 and return: `BoardClose` breaks sharing with stat 0 on the
    // board switch itself, not only on save (DIV-230).
    assert!(engine.change_board(1));
    assert!(engine.change_board(0));

    let snapshot = engine.snapshot();
    assert_eq!(snapshot.boards[0].stats[1].shared_from, None);
    assert_eq!(snapshot.boards[0].stats[second].shared_from, Some(1));
    assert_ne!(
        engine.object(1).unwrap().program_group,
        engine.object(0).unwrap().program_group,
        "stat 1 detached from stat 0 on board leave"
    );
    assert_eq!(
        engine.object(second).unwrap().program_group,
        engine.object(1).unwrap().program_group,
        "stat 2 re-linked to stat 1 as in BoardClose"
    );
}

// Reference: `OopSend` writes the target's `DataPos` immediately
// (`SRC/OOP.PAS:512`), so a queued label resumes after a save/load.
#[test]
fn snapshot_persists_send_target_position() {
    let program = "@Waiter\r:TOUCH\r#SET WOKE\r#END\r";
    let mut engine = Engine::from_board(board_with_object(program), empty_info());
    engine.send_object_touch(1);

    let position = engine.object(1).unwrap().position;
    assert!(position > 0);

    let snapshot = engine.snapshot();
    assert_eq!(
        snapshot.boards[0].stats[1].data_pos,
        i16::try_from(position).unwrap()
    );

    let bytes = serialize_world(&snapshot).unwrap();
    let mut reloaded = Engine::new(&parse_world(&bytes).unwrap()).unwrap();
    assert_eq!(reloaded.object(1).unwrap().position, position);

    reloaded.tick_stat(1).unwrap();
    assert!(reloaded.flag_set("WOKE"));
}

// Reference: touching a scroll executes its program and `OopSend` writes the
// target's `DataPos` immediately (`SRC/OOP.PAS:512`). A save taken before
// the target's next tick must keep that position.
#[test]
fn snapshot_after_reading_a_scroll_persists_the_send_target_position() {
    let mut board = board_with_object("@Target\r:PING\r#END\r");
    let scroll = add_object_stat(&mut board, "@Scroll\r#SEND Target:PING\r#END\r", 2, 1);
    board.tiles[0][1] = Tile {
        element: E_SCROLL,
        color: 0x0F,
    };
    let mut engine = Engine::from_board(board, empty_info());
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);

    let position = engine.object(1).unwrap().position;
    assert!(position > 0);
    assert_eq!(engine.state().board.stats.len(), 2);
    assert!(engine.object(scroll).is_none());

    let snapshot = engine.snapshot();
    assert_eq!(
        snapshot.boards[0].stats[1].data_pos,
        i16::try_from(position).unwrap()
    );
    let bytes = serialize_world(&snapshot).unwrap();
    let reloaded = Engine::new(&parse_world(&bytes).unwrap()).unwrap();
    assert_eq!(reloaded.object(1).unwrap().position, position);
}

// `RemoveStat` shifts immediately, so a `.SAV` never resurrects a removed
// stat; `Follower`/`Leader` references are adjusted at removal
// (`SRC/GAME.PAS:927-969`).
#[test]
fn snapshot_serializes_the_compact_stat_array() {
    let mut board = board_with_object("@Target\r#END\r");
    let second = add_object_stat(&mut board, "@Second\r#END\r", 6, 5);
    board.stats[second].leader = 1;
    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().remove_stat_tile(1);
    engine.apply_stat_shifts();
    // The removal restored `Under`; a later move may put a different tile
    // there. The save must not write the stale `Under` back.
    engine.state_mut().board.tiles[4][4] = Tile {
        element: E_NORMAL,
        color: 0x0E,
    };

    let snapshot = engine.snapshot();
    assert_eq!(snapshot.boards[0].stats.len(), 2);
    assert_eq!(snapshot.boards[0].stats[1].x, 6);
    assert_eq!(snapshot.boards[0].stats[1].leader, -1);
    assert_eq!(snapshot.boards[0].tiles[4][4].element, E_NORMAL);

    let bytes = serialize_world(&snapshot).unwrap();
    let reloaded = Engine::new(&parse_world(&bytes).unwrap()).unwrap();
    assert_eq!(reloaded.state().stat_at(5, 5), None);
    assert_eq!(reloaded.state().stat_at(6, 5), Some(1));
}

// Reference: `BoardChange` runs `BoardClose` before `BoardOpen`, so runtime
// program edits and positions survive leaving and re-entering a board
// (`SRC/GAME.PAS:270-276`, `152-213`, `216-276`).
#[test]
fn board_change_preserves_runtime_program_state() {
    let mut info = empty_info();
    info.current_board = 0;
    let play = board_with_object("@Zapper\r:TOUCH\r#ZAP TOUCH\r#END\r:TOUCH\rSecond\r#END\r");
    let mut other = board_with_object("@Other\r#END\r");
    other.name = PascalString::new("Other");
    let world = World {
        info,
        boards: vec![play, other],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).unwrap();
    engine.tick_stat(1).unwrap();
    let edited = engine.object(1).unwrap().program.clone();
    let position = engine.object(1).unwrap().position;
    assert!(edited.windows(7).any(|window| window == b"\r'TOUCH"));

    assert!(engine.change_board(1));
    assert!(engine.change_board(0));
    assert_eq!(engine.object(1).unwrap().program, edited);
    assert_eq!(engine.object(1).unwrap().position, position);

    let snapshot = engine.snapshot();
    assert_eq!(snapshot.boards[0].stats[1].data, edited);
}

// A save/load round-trip keeps the compact stat array and the shifted
// program bytes (`SRC/GAME.PAS:152-213`, `927-969`).
#[test]
fn snapshot_round_trips_a_shifted_stat_array() {
    let mut board = board_with_object("@First\r#END\r");
    let second = add_object_stat(&mut board, "@Second\r#END\r", 6, 5);
    board.stats[second].leader = 1;
    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().remove_stat_tile(1);
    engine.apply_stat_shifts();

    let snapshot = engine.snapshot();
    assert_eq!(snapshot.boards[0].stats.len(), 2);
    let bytes = serialize_world(&snapshot).unwrap();
    let reloaded = Engine::new(&parse_world(&bytes).unwrap()).unwrap();
    assert_eq!(reloaded.board().stats.len(), 2);
    assert_eq!(reloaded.object(1).unwrap().program, b"@Second\r#END\r");
    assert_eq!(reloaded.board().stats[1].leader, -1);
}

// A save taken while a message-timer shift is queued must still write the
// shifted stats' programs into the right records. `use_torch` in a lit room
// replaces the timer and leaves the shift pending (`SRC/GAME.PAS:1151-1158`).
#[test]
fn snapshot_aligns_pending_stat_shifts() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.stats.push(empty_stat(0, 0));
    board.stats[2].cycle = 1;
    let later = add_object_stat(&mut board, "@Later\r#END\r", 6, 5);
    assert_eq!(later, 3);
    let mut info = empty_info();
    info.torches = 1;
    let mut engine = Engine::from_board(board, info);

    engine.use_torch();
    // The timer at index 2 is removed; `@Later` shifts from 3 to 2 and a
    // fresh timer is appended at 3.
    assert_eq!(engine.state().board.stats.len(), 4);

    let snapshot = engine.snapshot();
    assert_eq!(snapshot.boards[0].stats.len(), 4);
    assert_eq!(snapshot.boards[0].stats[2].data, b"@Later\r#END\r");
    assert_eq!(snapshot.boards[0].stats[2].x, 6);
    assert_eq!(snapshot.boards[0].stats[3].x, 0);
}

// Reference: SRC/GAME.PAS:152-213 BoardClose writes the live board before
// WorldSave, and GAME.PAS:1566 marks the world as a saved game.
#[test]
fn snapshot_writes_the_live_board_and_sets_the_save_flag() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    engine.state_mut().info.score = 250;
    engine.state_mut().info.health = 40;
    engine.state_mut().info.flags[0] = PascalString::new("DONE");
    engine.state_mut().set_tile(
        5,
        5,
        Tile {
            element: E_SOLID,
            color: 0x07,
        },
    );

    let snapshot = engine.snapshot();
    assert!(snapshot.info.is_save);
    assert_eq!(snapshot.info.current_board, 0);
    assert_eq!(snapshot.info.score, 250);
    assert_eq!(snapshot.info.health, 40);
    assert_eq!(snapshot.boards.len(), 1);
    assert_eq!(
        snapshot.boards[0].tiles[4][4],
        Tile {
            element: E_SOLID,
            color: 0x07,
        }
    );
}

// Runtime stat removal clears data in place; the snapshot must not emit a
// sharing link that serialize_world would reject (world/mod.rs:433-452).
#[test]
fn snapshot_detaches_shared_data_that_no_longer_matches() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.stats.push(empty_stat(3, 3));
    board.stats[2].data = board.stats[1].data.clone();
    board.stats[2].shared_from = Some(1);
    let mut engine = Engine::from_board(board, empty_info());

    let valid = engine.snapshot();
    assert_eq!(valid.boards[0].stats[2].shared_from, Some(1));

    // Clearing the sharing stat's runtime program detaches it: the
    // snapshot must not emit a link whose bytes no longer match.
    engine.objects[2].program.clear();
    let detached = engine.snapshot();
    assert_eq!(detached.boards[0].stats[2].shared_from, None);
    serialize_world(&detached).expect("detached snapshot serializes");

    // Clearing the target's data (the runtime removal path) detaches every
    // dependent whose copy no longer matches. Runtime removal also clears
    // the object program and marks it dead, so the snapshot must not copy
    // the old program back into the stat.
    let mut board = board_with_object("@Mover\r#END\r");
    board.stats.push(empty_stat(3, 3));
    board.stats[2].data = board.stats[1].data.clone();
    board.stats[2].shared_from = Some(1);
    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().board.stats[1].data.clear();
    engine.objects[1].program.clear();
    engine.objects[1].alive = false;
    let detached = engine.snapshot();
    assert_eq!(detached.boards[0].stats[2].shared_from, None);
    assert_eq!(detached.boards[0].stats[2].data, b"@Mover\r#END\r");
    serialize_world(&detached).expect("detached snapshot serializes");
}

// Reference: `RemoveStat` shifts the stat array immediately
// (`SRC/GAME.PAS:927-969`), and `BoardClose` writes the compact array
// (`SRC/GAME.PAS:152-213`). A save taken before the queued shift is applied
// must write the shifted stat's program into its new record, not the removed
// stat's program.
#[test]
fn snapshot_applies_a_pending_stat_shift_before_writing_programs() {
    let mut board = board_with_object("@First\r#END\r");
    let second = add_object_stat(&mut board, "@Second\r#END\r", 6, 5);
    assert_eq!(second, 2);
    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().remove_stat_tile(1);
    // Deliberately do not call `apply_stat_shifts`: the removal is queued.
    assert_eq!(engine.state().board.stats.len(), 2);

    let snapshot = engine.snapshot();
    assert_eq!(snapshot.boards[0].stats.len(), 2);
    assert_eq!(snapshot.boards[0].stats[1].data, b"@Second\r#END\r");
    assert_eq!(snapshot.boards[0].stats[1].x, 6);

    let bytes = serialize_world(&snapshot).unwrap();
    let reloaded = Engine::new(&parse_world(&bytes).unwrap()).unwrap();
    assert_eq!(reloaded.object(1).unwrap().program, b"@Second\r#END\r");
}

// Reference: `BoardClose` writes the compact stat array (`SRC/GAME.PAS:152-213`),
// and `RemoveStat` shifts immediately (`SRC/GAME.PAS:927-969`). A stat appended
// after the last runtime-object sync (for example a message timer) must be
// materialized in the snapshot's object mirror before programs are written, so
// the mirror matches the compact array.
#[test]
fn aligned_objects_materializes_a_stat_appended_after_the_last_object_sync() {
    let mut board = board_with_object("@First\r#END\r");
    let appended = add_object_stat(&mut board, "@Appended\r#END\r", 8, 8);
    assert_eq!(appended, 2);
    let mut engine = Engine::from_board(board, empty_info());
    // Drop the runtime object for the appended stat, as when `AddStat` appends
    // a stat before `apply_stat_shifts` reconciles the object vector.
    engine.objects.pop();
    assert_eq!(engine.objects.len(), 2);
    assert_eq!(engine.state().board.stats.len(), 3);

    let aligned = engine.aligned_objects();
    assert_eq!(aligned.len(), 3);
    assert_eq!(aligned[appended].program, b"@Appended\r#END\r");
}

// Reference: SRC/GAME.PAS:1307-1319 BoardEnter copies the player position
// into the board start position and resets the board time.
#[test]
fn begin_play_updates_the_start_position_and_board_time() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    engine.state_mut().info.board_time_sec = 12;

    engine.begin_play();
    assert_eq!(engine.board().info.start_player_x, 2);
    assert_eq!(engine.board().info.start_player_y, 1);
    assert_eq!(engine.info().board_time_sec, 0);
}
