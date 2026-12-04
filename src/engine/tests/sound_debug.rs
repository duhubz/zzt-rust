use super::*;
use crate::sound::{SoundQueue, SoundQueueOutput, SoundStep};

// Reference: SRC/GAME.PAS:1382-1403 GameDebugPrompt.
#[test]
fn debug_command_applies_cheats_and_flags_to_the_engine() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    engine.state_mut().info.board_time_sec = 10;

    assert_eq!(engine.debug_command("+debug").as_deref(), None);
    assert!(engine.debug_enabled());
    assert_eq!(
        engine.debug_command("health").as_deref(),
        Some("Debug: HEALTH")
    );
    assert_eq!(engine.info().health, 150);
    engine.debug_command("AMMO");
    engine.debug_command("KEYS");
    engine.debug_command("TORCHES");
    engine.debug_command("TIME");
    engine.debug_command("GEMS");
    assert_eq!(engine.info().ammo, 5);
    assert_eq!(engine.info().keys, [true; 7]);
    assert_eq!(engine.info().torches, 3);
    assert_eq!(engine.info().board_time_sec, -20);
    assert_eq!(engine.info().gems, 5);

    assert_eq!(engine.debug_command("+UNKNOWN").as_deref(), None);
    assert!(engine.flag_set("UNKNOWN"));
    assert_eq!(engine.debug_command("-UNKNOWN").as_deref(), None);
    assert!(!engine.flag_set("UNKNOWN"));
    assert_eq!(engine.debug_command("-DEBUG").as_deref(), None);
    assert!(!engine.debug_enabled());
}

// Reference: the debug cheats add to the 16-bit `World.Info` fields without a
// guard (`SRC/GAME.PAS:1382-1395`), so Turbo Pascal wraps at 32767; the
// Reference `SRC/GAME.PAS:1382-1395` (`DIV-222`): all five
// 16-bit `integer` debug cheats (`HEALTH`, `AMMO`, `TORCHES`, `TIME`, `GEMS`)
// wrap at the 16-bit boundary; `GameUpdateSidebar` negative-health clamp
// (`GAME.PAS:1105-1106`) then turns a wrapped HEALTH into 0.
#[test]
fn debug_cheats_wrap_at_the_sixteen_bit_limit_in_dos() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    engine.state_mut().info.health = 32760;
    engine.state_mut().info.ammo = 32765;
    engine.state_mut().info.torches = 32766;
    engine.state_mut().info.board_time_sec = -32760;
    engine.state_mut().info.gems = 32765;

    engine.debug_command("HEALTH");
    engine.debug_command("AMMO");
    engine.debug_command("TORCHES");
    engine.debug_command("TIME");
    engine.debug_command("GEMS");

    assert_eq!(
        engine.info().health,
        0,
        "32760 + 50 wraps to -32726, then the sidebar clamps it to 0"
    );
    assert_eq!(engine.info().ammo, -32766, "32765 + 5 wraps to -32766");
    assert_eq!(engine.info().torches, -32767, "32766 + 3 wraps to -32767");
    assert_eq!(
        engine.info().board_time_sec,
        32746,
        "-32760 - 30 wraps to 32746"
    );
    assert_eq!(engine.info().gems, -32766, "32765 + 5 wraps to -32766");
}

// Reference `SRC/ELEMENTS.PAS:1046-1117`: picking up ammo, gems, or
// torches at `i16::MAX` wraps in 16-bit signed arithmetic like Turbo Pascal
// without panicking in debug builds.
#[test]
fn pickup_counters_wrap_without_panic_at_i16_max_r12_s1() {
    let mut board = board_with_player();
    board.tiles[0][1] = Tile {
        element: E_AMMO,
        color: 0x03,
    };
    board.tiles[0][2] = Tile {
        element: E_GEM,
        color: 0x0A,
    };
    board.tiles[0][3] = Tile {
        element: E_TORCH,
        color: 0x06,
    };
    let mut info = empty_info();
    info.ammo = i16::MAX;
    info.gems = i16::MAX;
    info.health = i16::MAX;
    info.score = i16::MAX;
    info.torches = i16::MAX;

    let mut engine = Engine::from_board(board, info);
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().ammo, i16::MAX.wrapping_add(5));
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().gems, i16::MIN);
    assert_eq!(engine.info().health, 0); // wrapped to i16::MIN, then clamped by GameUpdateSidebar
    assert_eq!(engine.info().score, i16::MAX.wrapping_add(10));
    // Revive so player can move onto the torch tile.
    engine.state_mut().info.health = 100;
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().torches, i16::MIN);
}

// Reference `SRC/OOP.PAS:40-47`: `EngineHost::oop_error` preserves raw
// CP437 bytes (including `0xB0`, `0xFF`) directly into `Board.Info.Message`.
#[test]
fn oop_error_preserves_raw_cp437_bytes_r11_u5() {
    let mut engine = Engine::from_board(board_with_player(), empty_info());
    let raw_err = crate::cp437::raw_string(&[b'X', 0xB0, 0xFF]);
    let mut host = EngineHost {
        state: engine.state_mut(),
    };
    host.oop_error(&raw_err);
    assert_eq!(
        engine.board().info.message.as_bytes(),
        &[b'E', b'R', b'R', b':', b' ', b'X', 0xB0, 0xFF]
    );
}

// Reference: `DebugEnabled` starts false (`SRC/ZZT.PAS:167`) and is only
// recomputed by `GameDebugPrompt` (`SRC/GAME.PAS:1380`). A world's `DEBUG`
// flag or an OOP `#SET`/`#CLEAR` does not refresh the cached value.
#[test]
fn world_flag_changes_do_not_update_debug_enabled_until_the_prompt() {
    let mut info = empty_info();
    info.flags[0] = PascalString::new("DEBUG");
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), info);
    assert!(!engine.debug_enabled());

    engine.debug_command("");
    assert!(engine.debug_enabled());

    engine.set_flag("UNKNOWN");
    engine.clear_flag("DEBUG");
    assert!(engine.debug_enabled());
    engine.debug_command("");
    assert!(!engine.debug_enabled());

    engine.set_flag("DEBUG");
    assert!(!engine.debug_enabled());
    // A non-empty cheat prompt refreshes `DebugEnabled` too (`GAME.PAS:1380`).
    engine.debug_command("HEALTH");
    assert!(engine.debug_enabled());
}

// Reference: `WorldGetFlagPosition` scans `1..MAX_FLAG` and keeps the last
// match (`SRC/OOP.PAS:303-332`); `WorldClearFlag` clears that slot.
#[test]
fn clear_flag_clears_the_last_duplicate() {
    let mut info = empty_info();
    info.flags[0] = PascalString::new("DUP");
    info.flags[1] = PascalString::new("DUP");
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), info);

    assert!(engine.flag_set("DUP"));
    engine.clear_flag("DUP");
    assert_eq!(engine.info().flags[0].as_bytes(), b"DUP");
    assert!(engine.info().flags[1].is_empty());
    assert!(engine.flag_set("DUP"));

    engine.clear_flag("DUP");
    assert!(!engine.flag_set("DUP"));
}

// Reference: Turbo Pascal string assignment copies the length and characters
// but leaves the fixed-width padding bytes untouched (`SRC/OOP.PAS:314-324`).
// The port assigns into the existing slot instead of replacing it, so `.SAV`
// padding bytes survive.
#[test]
fn setting_a_flag_preserves_the_slots_padding_bytes_in_dos() {
    let world = World {
        info: empty_info(),
        boards: vec![board_with_object("@Mover\r#END\r")],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut bytes = serialize_world(&world).unwrap();
    // `WorldInfo` starts at byte 4; the ten 21-byte flags start after the
    // 46-byte scalar/name prefix.
    let first_flag = 4 + 46;
    bytes[first_flag] = 0;
    bytes[first_flag + 1..first_flag + 21].fill(0xAA);

    let mut engine = Engine::new(&parse_world(&bytes).unwrap()).unwrap();
    engine.set_flag("X");

    assert_eq!(engine.info().flags[0].as_bytes(), b"X");
    assert_eq!(
        &engine.info().flags[0].raw()[2..],
        &[0xAA; 19],
        "the DOS assignment keeps the old padding bytes"
    );
}

// Reference: overwriting a full flag array's last slot assigns the shorter
// Turbo Pascal string in place, so the old characters past the new length and
// the slot padding remain (`SRC/OOP.PAS:314-324`).
#[test]
fn overwriting_a_flag_with_a_shorter_name_keeps_the_slot_tail_in_dos() {
    let mut world = World {
        info: empty_info(),
        boards: vec![board_with_object("@Mover\r#END\r")],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    world.info.flags = std::array::from_fn(|_| PascalString::new("F"));
    let mut bytes = serialize_world(&world).unwrap();
    // `WorldInfo` starts at byte 4; the ten 21-byte flags start after the
    // 46-byte scalar/name prefix. Seed the last slot with `LONGER` plus 0xAA
    // padding.
    let first_flag = 4 + 46;
    let last_flag = first_flag + 9 * 21;
    bytes[last_flag] = 6;
    bytes[last_flag + 1..last_flag + 7].copy_from_slice(b"LONGER");
    bytes[last_flag + 7..last_flag + 21].fill(0xAA);

    let mut engine = Engine::new(&parse_world(&bytes).unwrap()).unwrap();
    // Every slot is full, so `WorldSetFlag` overwrites the last slot.
    engine.set_flag("X");

    assert_eq!(engine.info().flags[9].as_bytes(), b"X");
    let mut expected = b"ONGER".to_vec();
    expected.extend_from_slice(&[0xAA; 14]);
    assert_eq!(
        &engine.info().flags[9].raw()[2..],
        expected.as_slice(),
        "the shorter assignment keeps the old characters and padding"
    );
}

// Reference: `WorldSetFlag`/`WorldClearFlag` run for a leading `+`/`-`
// even when `Copy(input, 2, ...)` yields an empty name
// (`SRC/GAME.PAS:1368-1378`). With every flag slot full, `+` overwrites the
// last slot with the empty name, matching `WorldSetFlag` (`SRC/OOP.PAS:314-324`).
#[test]
fn debug_command_applies_prefix_only_flag_changes() {
    let mut info = empty_info();
    info.flags = std::array::from_fn(|_| PascalString::new("F"));
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), info);
    let sounds_before = engine.state.sounds.len();

    assert_eq!(engine.debug_command("+").as_deref(), None);
    let last = engine.info().flags.len() - 1;
    assert_eq!(engine.info().flags[last].as_bytes(), b"");
    // `GameDebugPrompt` queues its completion cue after the prompt
    // (`SRC/GAME.PAS:1405`), including prefix-only input.
    assert_eq!(engine.state.sounds.len(), sounds_before + 1);

    // `-` with every slot full has no empty-name flag to clear, matching
    // `WorldClearFlag` (`SRC/OOP.PAS:326-332`).
    let mut info = empty_info();
    info.flags = std::array::from_fn(|_| PascalString::new("F"));
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), info);
    assert_eq!(engine.debug_command("-").as_deref(), None);
    assert_eq!(engine.info().flags[last].as_bytes(), b"F");
}

// Reference: `GameDebugPrompt` assigns `input := ''` but Turbo Pascal leaves the
// old data byte at `input[1]`, so a typed `+` that is erased or cancelled still
// runs `WorldSetFlag('')` (`SRC/GAME.PAS:1364-1374`, `560-608`). With every flag
// slot full that clears slot 10.
#[test]
fn a_cancelled_prefix_only_debug_prompt_clears_the_last_flag_in_dos() {
    let mut info = empty_info();
    info.flags = std::array::from_fn(|_| PascalString::new("F"));
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), info);

    // The UI substitutes the stale `input[1]` byte for the empty buffer; only
    // `+`/`-` matter, so a letter or no typing changes nothing.
    assert_eq!(crate::tui::game_flow::effective_debug_input("", b'+'), "+");
    assert_eq!(crate::tui::game_flow::effective_debug_input("", b'H'), "");
    assert_eq!(crate::tui::game_flow::effective_debug_input("", 0), "");
    engine.debug_command(&crate::tui::game_flow::effective_debug_input("", b'+'));

    let last = engine.info().flags.len() - 1;
    assert_eq!(
        engine.info().flags[last].as_bytes(),
        b"",
        "the stale '+' still runs WorldSetFlag('')"
    );
}

// Reference: `WorldSetFlag('')` finds the empty name already present in an open
// slot (`WorldGetFlagPosition`, `SRC/OOP.PAS:303-324`) and returns without
// writing, so the stale `+` only changes a full flag array.
#[test]
fn an_empty_debug_prompt_keeps_an_open_flag_slot() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    engine.set_flag("A");

    engine.debug_command("");

    assert_eq!(engine.info().flags[0].as_bytes(), b"A");
    assert_eq!(engine.info().flags[1].as_bytes(), b"");
}

// Reference: SRC/GAMEVARS.PAS:30 `MAX_STAT = 150` and SRC/GAME.PAS:898-900
// refuse new stats once `StatCount` reaches the cap. `free_stat_slots` feeds
// the debug sidebar's substitute for Turbo Pascal `MemAvail`
// (`SRC/GAME.PAS:1142-1144`).
#[test]
fn free_stat_slots_track_the_max_stat_cap() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    // `MAX_STAT = 150`; the board starts with stat 0 (player) and stat 1.
    assert_eq!(engine.free_stat_slots(), 149);

    let stat_id = engine.state.add_stat(
        10,
        10,
        NewStat {
            element: E_OBJECT,
            color: 0x0F,
            cycle: 1,
            p1: 0,
            p2: 0,
            p3: 0,
            step_x: 0,
            step_y: 0,
        },
    );
    assert_eq!(stat_id, Some(2));
    assert_eq!(engine.free_stat_slots(), 148);

    while engine.board().stats.len() <= MAX_STAT {
        assert!(
            engine
                .state
                .add_stat(
                    10,
                    10,
                    NewStat {
                        element: E_OBJECT,
                        color: 0x0F,
                        cycle: 1,
                        p1: 0,
                        p2: 0,
                        p3: 0,
                        step_x: 0,
                        step_y: 0,
                    },
                )
                .is_some()
        );
    }
    assert_eq!(engine.free_stat_slots(), 0);
    assert_eq!(
        engine.state.add_stat(
            10,
            10,
            NewStat {
                element: E_OBJECT,
                color: 0x0F,
                cycle: 1,
                p1: 0,
                p2: 0,
                p3: 0,
                step_x: 0,
                step_y: 0,
            },
        ),
        None
    );

    // A crafted world can carry more than the cap; the readout saturates
    // instead of underflowing.
    engine.state.board.stats.push(empty_stat(10, 10));
    assert_eq!(engine.free_stat_slots(), 0);
}

// `RemoveStat` shifts immediately, so a removed stat frees its slot right
// away; save and board close do not change the count further
// (`SRC/GAME.PAS:927-969`).
#[test]
fn free_stat_slots_update_immediately_on_removal() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    let before = engine.free_stat_slots();

    engine.state.remove_stat_tile(1);
    engine.apply_stat_shifts();
    assert_eq!(engine.free_stat_slots(), before + 1);

    let _ = engine.snapshot();
    assert_eq!(engine.free_stat_slots(), before + 1);

    engine.change_board(0);
    assert_eq!(engine.free_stat_slots(), before + 1);
}

// Reference: SRC/GAME.PAS:1394-1396 sets `DARK` from the `+`/`-` prefix.
#[test]
fn debug_command_sets_and_clears_dark() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    assert!(!engine.board().info.is_dark);
    assert_eq!(engine.debug_command("DARK").as_deref(), Some("Debug: DARK"));
    assert!(engine.board().info.is_dark);
    engine.debug_command("-DARK");
    assert!(!engine.board().info.is_dark);
    engine.debug_command("+DARK");
    assert!(engine.board().info.is_dark);
}

// Reference: SRC/GAME.PAS:1397-1403 damages and clears the four tiles
// around stat 0.
#[test]
fn debug_zap_clears_the_tiles_around_the_player() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[1][0] = Tile {
        element: E_SOLID,
        color: 0x0E,
    };
    let object_id = add_object_stat(&mut board, "@Target\r#END\r", 2, 1);
    let mut engine = Engine::from_board(board, empty_info());

    assert_eq!(engine.tile(1, 2).unwrap().element, E_SOLID);
    assert_eq!(engine.tile(2, 1).unwrap().element, E_OBJECT);
    assert_eq!(engine.debug_command("ZAP").as_deref(), Some("Debug: ZAP"));

    assert_eq!(engine.tile(1, 2).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(2, 1).unwrap().element, E_EMPTY);
    assert!(engine.object(object_id).is_none());
    assert_eq!(engine.tile(1, 1).unwrap().element, E_PLAYER);
}

// Reference: SRC/ELEMENTS.PAS:1066, 1082, 1111, and 1114 queue pickup and
// door effects with priority 2/3.
#[test]
fn pickup_and_door_touches_queue_reference_sounds() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[0][1] = Tile {
        element: E_AMMO,
        color: 0x03,
    };
    let mut engine = Engine::from_board(board, empty_info());
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_last_sound(&engine, 2, &[48, 1, 49, 1, 50, 1]);

    engine.state_mut().board.tiles[0][2] = Tile {
        element: E_GEM,
        color: 0x04,
    };
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_last_sound(&engine, 2, &[64, 1, 55, 1, 52, 1, 48, 1]);

    engine.state_mut().info.keys[0] = true;
    engine.state_mut().board.tiles[0][3] = Tile {
        element: E_DOOR,
        color: 0x1A,
    };
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_last_sound(
        &engine,
        3,
        &[48, 1, 55, 1, 59, 1, 48, 1, 55, 1, 59, 1, 64, 4],
    );

    engine.state_mut().board.tiles[0][4] = Tile {
        element: E_DOOR,
        color: 0x2A,
    };
    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_last_sound(&engine, 3, &[23, 1, 16, 1]);
}

// Reference: SRC/ELEMENTS.PAS:589 queues the bomb touch at priority 4;
// SRC/ELEMENTS.PAS:1121 queues a push at priority 2.
#[test]
fn bomb_and_push_effects_queue_reference_sounds() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[0][1] = Tile {
        element: E_BOMB,
        color: 0x0B,
    };
    board.stats[1].x = 2;
    board.stats[1].y = 1;
    board.stats[1].p1 = 0;
    let mut engine = Engine::from_board(board, empty_info());
    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_last_sound(&engine, 4, &[48, 1, 53, 1, 64, 1, 69, 1, 80, 1]);
    assert_eq!(engine.state().board.stats[1].p1, 9);

    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[0][1] = Tile {
        element: E_BOULDER,
        color: 0x07,
    };
    let mut engine = Engine::from_board(board, empty_info());
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_last_sound(&engine, 2, &[21, 1]);
    assert_eq!(engine.tile(3, 1).unwrap().element, E_BOULDER);

    // A slider pushed along the wrong axis stays put but still queues the
    // ElementPushableTouch cue (SRC/ELEMENTS.PAS:1118-1122, 899-900).
    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[0][1] = Tile {
        element: E_SLIDER_NS,
        color: 0x08,
    };
    let mut engine = Engine::from_board(board, empty_info());
    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_last_sound(&engine, 2, &[21, 1]);
    assert_eq!(engine.tile(2, 1).unwrap().element, E_SLIDER_NS);
}

// Reference: SRC/GAME.PAS:1180/1194/1196 queue re-enter, non-lethal, and
// death damage patterns at priority 4/5.
#[test]
fn damage_effects_queue_reference_sounds() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    engine.state_mut().damage_player();
    assert_last_sound(&engine, 4, &[16, 1, 32, 1, 19, 1, 35, 1]);

    let mut info = empty_info();
    info.health = 5;
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), info);
    engine.state_mut().damage_player();
    assert_last_sound(&engine, 5, SOUND_PLAYER_DEATH);
}

// Reference: SRC/GAME.PAS:1199-1206 queues per-element cues when
// `DamageStat` removes a non-player stat: bullets get `#32#1`, objects are
// silent, and everything else gets the destructible-target chord.
#[test]
fn non_player_damage_queues_reference_sounds() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    engine.state_mut().damage_stat(1);
    assert!(engine.sounds().is_empty());

    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[4][4].element = E_BULLET;
    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().damage_stat(1);
    assert_last_sound(&engine, 3, &[32, 1]);

    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[4][4].element = E_BEAR;
    let mut engine = Engine::from_board(board, empty_info());
    engine.state_mut().damage_stat(1);
    assert_last_sound(&engine, 3, &[64, 1, 16, 1, 80, 1, 48, 1]);
}

// Reference: `ElementSlimeTouch` calls `DamageStat` before queuing the
// priority-2 slime chord (`SRC/ELEMENTS.PAS:771-778`); the priority-3
// damage cue is queued first.
#[test]
fn slime_touch_queues_damage_and_slime_sounds() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[0][1] = Tile {
        element: E_SLIME,
        color: 0x0F,
    };
    board.stats.push(empty_stat(2, 1));
    let mut engine = Engine::from_board(board, empty_info());
    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);

    let first = engine.sounds().first().expect("damage cue");
    assert_eq!(first.priority, 3);
    assert_eq!(
        first.pattern.steps(),
        SoundPattern::from_bytes(&[64, 1, 16, 1, 80, 1, 48, 1]).steps()
    );
    assert_last_sound(&engine, 2, &[32, 1, 35, 1]);
}

// Reference: `ElementBombTick` damages destructible neighbors through
// `BoardDamageTile`/`DamageStat`, whose priority-3 cue replaces the fuse
// sweep (`SRC/ELEMENTS.PAS:565-566`, `1277-1286`, `SRC/GAME.PAS:1199-1206`).
#[test]
fn bomb_explosion_queues_damage_sound() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[4][4] = Tile {
        element: E_BOMB,
        color: 0x0B,
    };
    board.stats[1].p1 = 2;
    board.stats.push(empty_stat(6, 5));
    board.tiles[4][5] = Tile {
        element: E_BEAR,
        color: 0x0C,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();
    let fuse = engine.sounds().first().expect("fuse cue");
    assert_eq!(fuse.priority, 1);
    assert_eq!(
        fuse.pattern.steps(),
        SoundPattern::from_bytes(&[96, 1, 80, 1, 64, 1, 48, 1, 32, 1, 16, 1]).steps()
    );
    assert_last_sound(&engine, 3, &[64, 1, 16, 1, 80, 1, 48, 1]);
}

// Reference: `BoardAttack` runs `DamageStat(0)` for the player, then
// `BoardDamageTile`/`DamageStat` for the monster, then the priority-2 hit
// cue (`SRC/GAME.PAS:1224-1243`, `1199-1206`).
#[test]
fn board_attack_queues_player_then_target_sounds() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[0][1] = Tile {
        element: E_BEAR,
        color: 0x06,
    };
    board.stats.push(empty_stat(2, 1));
    let mut engine = Engine::from_board(board, empty_info());
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);

    let sounds = engine.sounds();
    assert_eq!(sounds[0].priority, 4);
    assert_eq!(sounds[1].priority, 3);
    assert_eq!(
        sounds[1].pattern.steps(),
        SoundPattern::from_bytes(&[64, 1, 16, 1, 80, 1, 48, 1]).steps()
    );
    assert_last_sound(&engine, 2, &[16, 1]);
}

// Reference: SRC/ELEMENTS.PAS:343 queues a ricochet at priority 1;
// SRC/ELEMENTS.PAS:1379 queues the player shot at priority 2.
#[test]
fn projectile_effects_queue_reference_sounds() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[0][1] = Tile {
        element: E_BULLET,
        color: 0x0F,
    };
    board.stats[1].x = 2;
    board.stats[1].y = 1;
    board.stats[1].step_x = 1;
    board.tiles[0][2] = Tile {
        element: E_RICOCHET,
        color: 0x0A,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();
    let request = engine.sounds().first().expect("ricochet sound");
    assert_eq!(request.priority, 1);
    assert_eq!(
        request.pattern.steps(),
        SoundPattern::from_bytes(&[249, 1]).steps()
    );

    let mut board = board_with_object("@Mover\r#END\r");
    board.info.max_shots = 5;
    let mut info = empty_info();
    info.ammo = 5;
    let mut engine = Engine::from_board(board, info);
    assert!(engine.shoot_player(1, 0));
    assert_last_sound(&engine, 2, &[64, 1, 48, 1, 32, 1]);
}

// Reference: `ElementPlayerTick` shows the one-time no-shooting and
// out-of-ammo messages before failing the shot
// (`SRC/ELEMENTS.PAS:1357-1376`).
#[test]
fn shoot_player_reports_no_shooting_and_no_ammo_once() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.info.max_shots = 0;
    let mut engine = Engine::from_board(board, empty_info());
    assert!(!engine.shoot_player(1, 0));
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "Can't shoot in this place!")
    );
    let message_count = engine.messages().len();
    assert!(!engine.shoot_player(1, 0));
    assert_eq!(engine.messages().len(), message_count);

    let mut board = board_with_object("@Mover\r#END\r");
    board.info.max_shots = 5;
    let mut info = empty_info();
    info.ammo = 0;
    let mut engine = Engine::from_board(board, info);
    assert!(!engine.shoot_player(1, 0));
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "You don't have any ammo!")
    );
    let message_count = engine.messages().len();
    assert!(!engine.shoot_player(1, 0));
    assert_eq!(engine.messages().len(), message_count);
}

// Reference: SRC/OOP.PAS:648 queues #SHOOT at priority 2, 773-775 queues
// #PLAY at priority -1, and 40-47 queues OOP errors at priority 5.
#[test]
fn oop_effects_queue_reference_sounds() {
    let mut engine = Engine::from_board(
        board_with_object("@Shooter\r#SHOOT E\r#END\r"),
        empty_info(),
    );
    engine.tick_stat(1).unwrap();
    assert_last_sound(&engine, 2, &[48, 1, 38, 1]);

    let mut engine = Engine::from_board(
        board_with_object("@Player\r#PLAY cde\r#END\r"),
        empty_info(),
    );
    engine.tick_stat(1).unwrap();
    assert_last_sound(&engine, -1, &[48, 1, 50, 1, 52, 1]);

    let mut engine = Engine::from_board(board_with_object("@Bad\r#BOGUS\r#END\r"), empty_info());
    engine.tick_stat(1).unwrap();
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "ERR: Bad command BOGUS")
    );
    assert_last_sound(&engine, 5, &[80, 10]);
}

// Reference: `OopError` sets DataPos -1 but the caller continues. `#PUT`
// with a bad direction queues two priority-5 cues (`SRC/OOP.PAS:40-47`,
// `742-747`). `#GO` with a bad direction sets `repeatInsNextTick` on the
// object's own tile, but the trailing `OopSkipLine` reads `#0` at -1, so
// `:828-829` overrides the rewind and the object stops after one cue
// (`:606-618`, `812-813`, `825-829`).
#[test]
fn malformed_oop_commands_follow_the_reference_cue_counts() {
    let mut engine =
        Engine::from_board(board_with_object("@Bad\r#PUT X GEM\r#END\r"), empty_info());
    engine.tick_stat(1).unwrap();
    assert_eq!(engine.object(1).unwrap().position, -1);
    assert_eq!(
        engine
            .sounds()
            .iter()
            .filter(|request| request.priority == 5)
            .count(),
        2
    );
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "ERR: Bad #PUT")
    );

    let mut engine = Engine::from_board(board_with_object("@Bad\r#GO X\r#END\r"), empty_info());
    engine.tick_stat(1).unwrap();
    assert_eq!(engine.object(1).unwrap().position, -1);
    assert_eq!(
        engine
            .sounds()
            .iter()
            .filter(|request| request.priority == 5)
            .count(),
        1
    );
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "ERR: Bad direction")
    );
    engine.tick_stat(1).unwrap();
    assert_eq!(
        engine
            .sounds()
            .iter()
            .filter(|request| request.priority == 5)
            .count(),
        1,
        "the stopped object does not error again"
    );
}

// Reference: `#PLAY` only queues when `SoundParse` returns a non-empty
// pattern (`SRC/OOP.PAS:772-776`); modifier-only text parses to no steps.
#[test]
fn empty_play_does_not_queue_a_request() {
    for program in ["@Empty\r#PLAY\r#END\r", "@Empty\r#PLAY +\r#END\r"] {
        let mut engine = Engine::from_board(board_with_object(program), empty_info());
        engine.tick_stat(1).unwrap();
        assert!(engine.sounds().is_empty(), "queued for {program:?}");
    }
}

// Reference: SRC/ELEMENTS.PAS:1463 and 1474 queue torch/energizer expiry;
// SRC/GAME.PAS:1405 queues the debug prompt completion cue.
#[test]
fn torch_energizer_and_debug_queue_reference_sounds() {
    let mut engine = Engine::from_board(board_with_object("@Mover\r#END\r"), empty_info());
    engine.state_mut().info.torch_ticks = 1;
    engine.tick().unwrap();
    assert_last_sound(&engine, 3, &[48, 1, 32, 1, 16, 1]);

    engine.state_mut().info.energizer_ticks = 11;
    engine.tick().unwrap();
    assert_last_sound(
        &engine,
        9,
        &[32, 3, 26, 3, 23, 3, 22, 3, 21, 3, 19, 3, 16, 3],
    );

    assert_eq!(
        engine.debug_command("HEALTH").as_deref(),
        Some("Debug: HEALTH")
    );
    assert_last_sound(&engine, 10, &[39, 4]);

    // `GameDebugPrompt` queues the cue even when the accepted input is
    // empty (`SRC/GAME.PAS:1405`).
    assert_eq!(engine.debug_command(""), None);
    assert_last_sound(&engine, 10, &[39, 4]);
}

// Reference: `GameDebugPrompt` applies `ZAP` before queuing its
// completion cue (`SRC/GAME.PAS:1397-1405`).
#[test]
fn debug_zap_queues_damage_before_completion_cue() {
    let mut board = board_with_object("@Mover\r#END\r");
    board.tiles[0][1] = Tile {
        element: E_BEAR,
        color: 0x06,
    };
    board.stats.push(empty_stat(2, 1));
    let mut engine = Engine::from_board(board, empty_info());
    engine.debug_command("ZAP");

    let sounds = engine.sounds();
    assert_eq!(sounds[0].priority, 3);
    assert_eq!(
        sounds[0].pattern.steps(),
        SoundPattern::from_bytes(&[64, 1, 16, 1, 80, 1, 48, 1]).steps()
    );
    assert_last_sound(&engine, 10, &[39, 4]);
}

#[test]
fn engine_rejects_an_out_of_range_current_board() {
    let mut info = empty_info();
    info.current_board = 3;
    let world = World {
        info,
        boards: vec![board_with_object("@Mover\r#END\r")],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };

    assert!(matches!(
        Engine::new(&world),
        Err(EngineError::BoardOutOfRange { index: 3, count: 1 })
    ));
}

// Reference: a title-only startup load forces `CurrentBoard := 0` before
// `BoardOpen` (`SRC/GAME.PAS:737-740`), so an out-of-range stored current board
// still shows the title screen. `Engine::new_title_only` implements the
// title-only load (ADR 0065).
#[test]
fn a_title_only_load_opens_board_zero_for_an_out_of_range_current_board_in_dos() {
    let mut info = empty_info();
    info.current_board = 50;
    let world = World {
        info,
        boards: vec![
            board_with_object("@Title\r#END\r"),
            board_with_object("@Two\r#END\r"),
            board_with_object("@Three\r#END\r"),
        ],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };

    let engine = Engine::new_title_only(&world).expect("DOS title-only load forces board 0");
    assert_eq!(engine.info().current_board, 0);
    assert!(engine.info().is_save);
}

#[test]
fn malformed_object_program_reports_error_and_continues() {
    let mut board = board_with_object("#BOGUS\r");
    add_object_stat(
        &mut board,
        "@Counter\r#SET READY\r#GIVE GEMS 3\r#END\r",
        10,
        10,
    );
    let mut engine = Engine::from_board(board, empty_info());

    let outcomes = engine.tick().unwrap();
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message.starts_with("ERR: "))
    );
    assert!(engine.flag_set("READY"));
    assert_eq!(engine.info().gems, 3);
    // A bad command is a non-fatal `OopError`, so both object passes run
    // and both report an outcome; the malformed object continues to the end.
    assert_eq!(outcomes.len(), 2);
}

/// Records the `SoundQueue` replace/append calls in request order so the
/// same-tick death sequence can be asserted without touching real audio.
#[derive(Default)]
struct OrderingLog {
    events: Vec<(&'static str, Vec<SoundStep>)>,
    playing: bool,
}

impl SoundQueueOutput for OrderingLog {
    fn replace(&mut self, _generation: u32, _priority: i32, steps: &[SoundStep]) {
        self.events.push(("replace", steps.to_vec()));
        self.playing = !steps.is_empty();
    }

    fn append(&mut self, steps: &[SoundStep]) {
        self.events.push(("append", steps.to_vec()));
    }

    fn clear_program(&mut self) {
        self.events.push(("clear", Vec::new()));
        self.playing = false;
    }

    fn is_playing(&self) -> bool {
        self.playing
    }

    fn position_for(&self, _generation: u32) -> usize {
        0
    }
}

/// Builds expected steps independently of the engine's sound constants.
fn sound_steps(pairs: &[(u8, u8)]) -> Vec<SoundStep> {
    pairs
        .iter()
        .map(|&(tone, duration)| SoundStep { tone, duration })
        .collect()
}

// Reference: `ElementPlayerTick` checks health at the top of the stat-0 tick,
// before the movement, and sets `SoundBlockQueueing` in the health-zero branch
// (`SRC/ELEMENTS.PAS:1340-1349`). `SoundQueue` drops requests while it is set
// (`SRC/SOUNDS.PAS:62`), and the `GamePlayLoop` exit clears the queue and
// resets the flag (`SRC/GAME.PAS:1594`, `1607`). In the tick where a later stat
// kills the player, stat 0 saw live health, so the death cue and that tick's
// later-stat cues still play; only the next stat-0 tick blocks them.
#[test]
fn death_tick_keeps_same_tick_sounds_then_blocks_the_next_cycle() {
    let mut board = board_with_player();
    // A bear adjacent to the player kills with one hit at health 10; the
    // noise object's `#PLAY` is the later-stat cue in the same tick.
    let bear = add_tile_stat(&mut board, E_BEAR, 0x06, 2, 1, Tile::default());
    board.stats[bear].p1 = 0;
    add_object_stat(&mut board, "@Noise\r#PLAY c\r#END\r", 10, 10);
    let mut info = empty_info();
    info.health = 10;
    let mut engine = Engine::from_board(board, info);
    assert!(!engine.state().sound_block_queueing);

    engine.tick().expect("death tick");
    assert!(!engine.state().sound_block_queueing);
    let requests = engine.sounds().to_vec();
    assert_eq!(
        requests
            .iter()
            .map(|request| request.priority)
            .collect::<Vec<_>>(),
        vec![3, 5, 2, -1],
        "bear cue, death cue, attack hit, then the later stat's #PLAY"
    );

    let mut log = OrderingLog::default();
    let mut queue = SoundQueue::default();
    for request in &requests {
        queue.enqueue(request, &mut log);
    }
    let death = sound_steps(&[
        (32, 3),
        (35, 3),
        (39, 3),
        (48, 3),
        (39, 3),
        (42, 3),
        (50, 3),
        (55, 3),
        (53, 3),
        (56, 3),
        (64, 3),
        (69, 3),
        (16, 10),
    ]);
    assert_eq!(
        log.events,
        vec![
            (
                "replace",
                sound_steps(&[(64, 1), (16, 1), (80, 1), (48, 1)])
            ),
            ("replace", death),
            ("append", sound_steps(&[(48, 1)])),
        ],
        "the priority-2 hit is dropped; the priority-5 death cue is replaced \
         and the later #PLAY appends"
    );

    // The next stat-0 tick sees dead health at cycle start and blocks the
    // noise object's `#PLAY` before it reaches the queue.
    engine.state_mut().sounds.clear();
    engine.tick().expect("blocked tick");
    assert!(engine.state().sound_block_queueing);
    assert!(engine.sounds().is_empty());

    // Leaving play clears the queue and resets the global.
    assert!(engine.enter_monitor());
    assert!(!engine.state().sound_block_queueing);
    assert!(engine.sounds().is_empty());
    engine.debug_command("HEALTH");
    assert!(!engine.sounds().is_empty());
}

// Reference: the stat-0 health check runs before the torch/energizer and time
// blocks (`SRC/ELEMENTS.PAS:1340-1349`, `1459-1493`), so a time-limit death in
// this tick queues its death cue and still lets later stats queue sounds. The
// next stat-0 tick sets `SoundBlockQueueing` and drops them
// (`SRC/SOUNDS.PAS:62`).
#[test]
fn stat_zero_death_tick_keeps_later_stat_sounds_and_blocks_the_next_cycle() {
    let mut board = board_with_player();
    board.info.time_limit_sec = 1;
    add_object_stat(&mut board, "@Noise\r#PLAY c\r#END\r", 10, 10);
    let mut info = empty_info();
    info.health = 10;
    // Already past the limit; the next board-clock fire damages the player.
    info.board_time_sec = 2;
    info.board_time_hsec = 0;
    let mut engine = Engine::from_board(board, info);

    engine.tick_with_board_time(100).expect("death tick");
    assert!(!engine.state().sound_block_queueing);
    assert!(engine.is_game_over());
    assert_eq!(
        engine
            .sounds()
            .iter()
            .map(|request| request.priority)
            .collect::<Vec<_>>(),
        vec![5, -1],
        "time-limit death cue, then the later stat's #PLAY"
    );

    engine.state_mut().sounds.clear();
    engine.tick().expect("blocked tick");
    assert!(engine.state().sound_block_queueing);
    assert!(engine.sounds().is_empty());
}

// Reference: every `E_PLAYER` stat runs `ElementPlayerTick`
// (`SRC/ELEMENTS.PAS:1315-1349`), so a clone that ticks after a death sets
// `SoundBlockQueueing` before the remaining stats (`SRC/SOUNDS.PAS:62`).
#[test]
fn player_clone_sets_the_block_before_later_stats() {
    let mut board = board_with_player();
    add_object_stat(&mut board, "@End\r#ENDGAME\r#END\r", 5, 5);
    add_tile_stat(&mut board, E_PLAYER, 0x1F, 10, 10, Tile::default());
    add_object_stat(&mut board, "@Noise\r#PLAY c\r#END\r", 15, 15);
    let mut engine = Engine::from_board(board, empty_info());
    assert!(!engine.state().sound_block_queueing);

    engine.tick().expect("clone block tick");
    assert!(engine.state().sound_block_queueing);
    assert!(engine.sounds().is_empty());
}
