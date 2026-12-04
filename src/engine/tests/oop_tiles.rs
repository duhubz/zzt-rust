use super::*;

// Reference `OopExecute` writes `Cycle`, `P1`, and `P2` for `#CYCLE`,
// `#CHAR`, and `#LOCK`/`#UNLOCK` (`SRC/OOP.PAS:725-728`, `777-786`).
#[test]
fn oop_cycle_char_and_lock_update_the_stat() {
    let mut engine = Engine::from_board(
        board_with_object("#CYCLE 2\r#CHAR 65\r#LOCK\r#END\r"),
        empty_info(),
    );
    engine.tick_stat(1).unwrap();
    let stat = &engine.state().board.stats[1];
    assert_eq!(stat.cycle, 2);
    assert_eq!(stat.p1, 65);
    assert_eq!(stat.p2, 1);
    assert!(engine.object(1).unwrap().locked);

    let mut board = board_with_object("#UNLOCK\r#END\r");
    board.stats[1].p2 = 1;
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();
    assert_eq!(engine.state().board.stats[1].p2, 0);
    assert!(!engine.object(1).unwrap().locked);
}

// Reference `#GIVE`/`#TAKE` map HEALTH, AMMO, GEMS, TORCHES, SCORE, and TIME
// to the world counters (`SRC/OOP.PAS:655-690`).
#[test]
fn oop_give_take_time_score_and_torches() {
    let mut engine = Engine::from_board(
        board_with_object(
            "@Counters\r#GIVE TORCHES 3\r#GIVE SCORE 10\r#GIVE TIME 5\r#TAKE TIME 2\r#END\r",
        ),
        empty_info(),
    );
    engine.tick_stat(1).unwrap();
    assert_eq!(engine.info().torches, 3);
    assert_eq!(engine.info().score, 10);
    assert_eq!(engine.info().board_time_sec, 3);
}

// `OopPlaceTile` uses the element default when it is below
// `COLOR_SPECIAL_MIN` (`SRC/OOP.PAS:407-440`).
#[test]
fn oop_put_uses_element_default_colors() {
    let mut board = board_with_object("#PUT E EMPTY\r#END\r");
    board.tiles[4][5] = Tile {
        element: E_NORMAL,
        color: 0x1E,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(
        engine.tile(6, 5).unwrap(),
        Tile {
            element: E_EMPTY,
            color: 0x70,
        }
    );
}

// Passages and doors apply `((color - 8) * $10) + $0F`
// (`SRC/OOP.PAS:422-423`).
#[test]
fn oop_put_applies_white_on_choice_colors() {
    let mut board = board_with_object("#PUT E PASSAGE\r#END\r");
    board.tiles[4][5] = Tile {
        element: E_NORMAL,
        color: 0x09,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(
        engine.tile(6, 5).unwrap(),
        Tile {
            element: E_PASSAGE,
            color: 0x1F,
        }
    );
}

// `#CHANGE` matches through `GetColorForTileMatch`: a named color does not
// match an element whose default is below `COLOR_SPECIAL_MIN`
// (`SRC/OOP.PAS:387-405`, `757-771`).
#[test]
fn oop_change_uses_reference_color_matching() {
    let mut board = board_with_object("#CHANGE RED LION TIGER\r#END\r");
    board.tiles[4][5] = Tile {
        element: E_LION,
        color: 0x0C,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(6, 5).unwrap().element, E_LION);
}

// `#CHANGE` normalizes a zero target color to the element default, then
// `OopPlaceTile` uses that default (`SRC/OOP.PAS:757-771`, `407-440`).
#[test]
fn oop_change_normalizes_the_target_color() {
    let mut board = board_with_object("#CHANGE EMPTY BULLET\r#END\r");
    board.tiles[4][5] = Tile {
        element: E_EMPTY,
        color: 0x1E,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    // The scan fills stat slots up to `MAX_STAT`; the first empty tile in
    // row-major order pins the normalized color.
    assert_eq!(
        engine.tile(2, 1).unwrap(),
        Tile {
            element: E_BULLET,
            color: 0x0F,
        }
    );
}

// `#IF ANY` uses `GetColorForTileMatch`; a passage's background nibble
// maps to a named color (`SRC/OOP.PAS:377-405`).
#[test]
fn oop_if_any_matches_white_on_choice_colors() {
    let mut board = board_with_object("#IF ANY BLUE PASSAGE THEN YES\rNo\r#END\r:YES\rYes\r#END\r");
    board.tiles[4][5] = Tile {
        element: E_PASSAGE,
        color: 0x1F,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(engine.messages(), &["Yes".to_string()]);
}

// `#IF ANY` does not match a named color against a concrete element
// default (`GetColorForTileMatch`, `SRC/OOP.PAS:377-385`).
#[test]
fn oop_if_any_rejects_raw_color_matches_for_concrete_elements() {
    let mut board = board_with_object("#IF ANY RED LION THEN YES\rNo\r#END\r:YES\rYes\r#END\r");
    board.tiles[4][5] = Tile {
        element: E_LION,
        color: 0x0C,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(engine.messages(), &["No".to_string()]);
}

// `#BECOME` removes the executing stat and appends a fresh
// `StatTemplateDefault` replacement with the new element's cycle
// (`SRC/OOP.PAS:734-737`, `855-860`; `AddStat`, `SRC/GAME.PAS:898-920`).
#[test]
fn become_appends_a_reset_stat() {
    let mut board = board_with_object("#WALK E\r#BECOME LION\r#END\r");
    board.stats[1].cycle = 1;
    board.stats[1].p1 = 2;
    board.stats[1].p2 = 9;
    board.stats[1].p3 = 7;
    board.stats[1].data_pointer = [1, 2, 3, 4];
    board.stats[1].unk1 = [4, 3, 2, 1];
    board.stats[1].unk2 = [5, 6, 7, 8];
    board.stats[1].shared_from = Some(0);
    board.stats[1].under = Tile {
        element: E_NORMAL,
        color: 0x0E,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    // The stale `#WALK` step must not move the new lion.
    assert_eq!(
        engine.tile(5, 5).unwrap(),
        Tile {
            element: E_LION,
            color: 0x0C,
        }
    );
    assert_eq!(engine.state().board.stats.len(), 2);
    let stat = &engine.state().board.stats[1];
    assert_eq!(stat.cycle, 2);
    assert_eq!(stat.step_x, 0);
    assert_eq!(stat.step_y, 0);
    assert_eq!(stat.p1, 0);
    assert_eq!(stat.p2, 0);
    assert_eq!(stat.p3, 0);
    assert_eq!(stat.follower, -1);
    assert_eq!(stat.leader, -1);
    // `DamageStat` restores `Under`, then `OopPlaceTile`'s
    // `BoardDamageTile` clears the element to `E_EMPTY` before `AddStat`
    // (`SRC/OOP.PAS:429-435`, `SRC/GAME.PAS:898-920`, `1211`).
    assert_eq!(
        stat.under,
        Tile {
            element: E_EMPTY,
            color: 0x0E,
        }
    );
    assert_eq!(stat.data_pointer, [0; 4]);
    assert_eq!(stat.data_pos, 0);
    assert!(stat.data.is_empty());
    assert_eq!(stat.shared_from, None);
    assert_eq!(stat.unk1, [0; 4]);
    assert_eq!(stat.unk2, [0; 4]);
    let object = engine.object(1).unwrap();
    assert!(object.alive);
    assert_eq!(object.cycle, 2);
    assert_eq!(object.ch, 0);
    assert_eq!(object.step_x, 0);
    assert_eq!(object.step_y, 0);
    assert!(!object.locked);
    assert!(object.name.is_none());
}

// `#BECOME OBJECT` must not let `sync_stats` restore the old object's
// cycle, character, lock, step, or name (`AddStat`,
// `SRC/GAME.PAS:898-920`).
#[test]
fn become_object_resets_stale_object_fields() {
    let board = board_with_object("#CYCLE 7\r#CHAR 65\r#LOCK\r#BECOME OBJECT\r#END\r");
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    let stat = &engine.state().board.stats[1];
    assert_eq!(stat.cycle, 3);
    assert_eq!(stat.p1, 0);
    assert_eq!(stat.p2, 0);
    assert_eq!(stat.step_x, 0);
    assert_eq!(stat.step_y, 0);
    assert_eq!(stat.data_pos, 0);
    let object = engine.object(1).unwrap();
    assert!(object.alive);
    assert_eq!(object.cycle, 3);
    assert_eq!(object.ch, 0);
    assert!(!object.locked);
    assert_eq!(object.step_x, 0);
    assert_eq!(object.step_y, 0);
    assert_eq!(object.position, 0);
    assert!(object.program.is_empty());
    assert!(object.name.is_none());
}

// `#CHANGE` skips the player tile like `OopPlaceTile`
// (`SRC/OOP.PAS:411`).
#[test]
fn oop_change_leaves_the_player_tile_alone() {
    let board = board_with_object("#CHANGE PLAYER SOLID\r#END\r");
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(1, 1).unwrap().element, E_PLAYER);
}

// `#CHANGE` positively matches a white-on-choice passage through
// `GetColorForTileMatch` (`SRC/OOP.PAS:377-405`).
#[test]
fn oop_change_matches_white_on_choice_colors() {
    let mut board = board_with_object("#CHANGE BLUE PASSAGE NORMAL\r#END\r");
    board.tiles[4][5] = Tile {
        element: E_PASSAGE,
        color: 0x1F,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(6, 5).unwrap().element, E_NORMAL);
}

// `#BECOME` runs `DamageStat` then `OopPlaceTile`. `BoardDamageTile` clears
// the restored `Under` element to `E_EMPTY`, so `AddStat` sees an `E_EMPTY`
// under tile and does not compose the old water background
// (`SRC/OOP.PAS:429-435`, `SRC/GAME.PAS:898-920`, `1211`).
#[test]
fn become_clears_the_restored_under_tile() {
    let mut board = board_with_object("#BECOME LION\r#END\r");
    board.stats[1].under = Tile {
        element: E_WATER,
        color: 0xF9,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(
        engine.tile(5, 5).unwrap(),
        Tile {
            element: E_LION,
            color: 0x0C,
        }
    );
    assert_eq!(
        engine.state().board.stats[1].under,
        Tile {
            element: E_EMPTY,
            color: 0xF9,
        }
    );
}

// `OopPlaceTile`'s same-element branch only recolors the tile and does not
// call `AddStat`, so no stat remains (`SRC/OOP.PAS:426-435`).
#[test]
fn become_onto_the_same_under_element_leaves_no_stat() {
    let mut board = board_with_object("#BECOME LION\r#END\r");
    board.stats[1].under = Tile {
        element: E_LION,
        color: 0x0C,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(
        engine.tile(5, 5).unwrap(),
        Tile {
            element: E_LION,
            color: 0x0C,
        }
    );
    assert_eq!(engine.state().board.stats.len(), 1);
    assert!(engine.object(1).is_none());
}

// `OopPlaceTile` with a cycle-less element removes the executing stat and
// writes the tile directly (`SRC/OOP.PAS:430-435`, `SRC/GAME.PAS:927-969`).
#[test]
fn become_into_a_cycleless_element_leaves_no_stat() {
    let mut board = board_with_object("#BECOME SOLID\r#END\r");
    board.stats[1].under = Tile {
        element: E_NORMAL,
        color: 0x0E,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(
        engine.tile(5, 5).unwrap(),
        Tile {
            element: E_SOLID,
            color: 0x0E,
        }
    );
    assert_eq!(engine.state().board.stats.len(), 1);
    assert!(engine.object(1).is_none());
}

// `#DIE` and `#BECOME EMPTY` place `E_EMPTY` with the reference `$70`
// color after `DamageStat` (`SRC/OOP.PAS:429-435`, `857-860`).
#[test]
fn die_and_become_empty_place_the_empty_default_color() {
    for program in ["#DIE\r#END\r", "#BECOME EMPTY\r#END\r"] {
        let mut board = board_with_object(program);
        board.stats[1].under = Tile {
            element: E_NORMAL,
            color: 0x0E,
        };
        let mut engine = Engine::from_board(board, empty_info());
        engine.tick_stat(1).unwrap();

        assert_eq!(
            engine.tile(5, 5).unwrap(),
            Tile {
                element: E_EMPTY,
                color: 0x70,
            }
        );
        assert_eq!(engine.state().board.stats.len(), 1);
        assert!(engine.object(1).is_none());
    }
}

// `#PUT` calls `OopPlaceTile`, which runs `BoardDamageTile` on the target
// tile before placing the new element (`SRC/OOP.PAS:407-440`,
// `SRC/GAME.PAS:1211`). A stat-backed target is removed.
#[test]
fn oop_put_damages_the_stat_on_the_target_tile() {
    let mut board = board_with_object("#PUT E EMPTY\r#END\r");
    let target = add_tile_stat(
        &mut board,
        E_OBJECT,
        0x0F,
        6,
        5,
        Tile {
            element: E_NORMAL,
            color: 0x0E,
        },
    );
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(
        engine.tile(6, 5).unwrap(),
        Tile {
            element: E_EMPTY,
            color: 0x70,
        }
    );
    assert_eq!(engine.state().board.stats.len(), 2);
    assert!(engine.object(target).is_none());
}

// `OopPlaceTile` calls `AddStat` for a cycling target, so `#PUT` creates a
// ticking stat instead of only changing the tile (`SRC/OOP.PAS:429-435`,
// `SRC/GAME.PAS:898-920`).
#[test]
fn oop_put_cycling_target_appends_a_stat() {
    let board = board_with_object("#PUT E LION\r#END\r");
    let mut engine = Engine::from_board(board, empty_info());
    let before = engine.state().board.stats.len();
    engine.tick_stat(1).unwrap();

    let after = engine.state().board.stats.len();
    assert_eq!(after, before + 1);
    let new_stat = after - 1;
    let stat = &engine.state().board.stats[new_stat];
    assert_eq!(stat.cycle, 2);
    assert_eq!((stat.x, stat.y), (6, 5));
    assert_eq!(stat.under, Tile::default());
    assert!(new_stat < engine.state().board.stats.len());
    assert!(engine.object(new_stat).unwrap().alive);
    assert_eq!(
        engine.tile(6, 5).unwrap(),
        Tile {
            element: E_LION,
            color: 0x0C,
        }
    );
}

// `#CHANGE` routes each matching tile through `OopPlaceTile`
// (`SRC/OOP.PAS:757-771`), so a stat-backed tile is damaged and a
// cycle-less target leaves no stat behind.
#[test]
fn oop_change_damages_the_stat_on_a_changed_tile() {
    let mut board = board_with_object("#CHANGE LION NORMAL\r#END\r");
    let lion = add_tile_stat(
        &mut board,
        E_LION,
        0x0C,
        7,
        5,
        Tile {
            element: E_NORMAL,
            color: 0x0E,
        },
    );
    let mut engine = Engine::from_board(board, empty_info());
    let before = engine.state().board.stats.len();
    engine.tick_stat(1).unwrap();

    assert_eq!(engine.state().board.stats.len(), before - 1);
    assert!(engine.object(lion).is_none());
    assert_eq!(
        engine.tile(7, 5).unwrap(),
        Tile {
            element: E_NORMAL,
            color: 0x0C,
        }
    );
}

// `#CHANGE` onto a stat-backed tile restores the stat's `Under` through
// `BoardDamageTile`; `AddStat` then composes the new cycling element's
// foreground with the placeable-on-top under background
// (`SRC/OOP.PAS:429-435`, `SRC/GAME.PAS:916-919`, `1211`).
#[test]
fn oop_change_composes_placeable_on_top_under_colors() {
    let mut board = board_with_object("#CHANGE LION TIGER\r#END\r");
    let _lion = add_tile_stat(
        &mut board,
        E_LION,
        0x0C,
        7,
        5,
        Tile {
            element: E_WATER,
            color: 0xF9,
        },
    );
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(
        engine.tile(7, 5).unwrap(),
        Tile {
            element: E_TIGER,
            color: 0x7B,
        }
    );
    let new_stat = engine.state().board.stats.len() - 1;
    assert_eq!(
        engine.state().board.stats[new_stat].under,
        Tile {
            element: E_WATER,
            color: 0xF9,
        }
    );
}

// `#BECOME` runs `DamageStat` then `OopPlaceTile`; the restored `Under`
// tile is passed through `BoardDamageTile`, so another stat at that
// position is removed too (`SRC/OOP.PAS:857-860`, `SRC/GAME.PAS:1211`).
#[test]
fn become_damages_an_under_stat() {
    let mut board = board_with_object("#BECOME LION\r#END\r");
    let other = add_tile_stat(
        &mut board,
        E_LION,
        0x0C,
        5,
        5,
        Tile {
            element: E_NORMAL,
            color: 0x0E,
        },
    );
    // `add_tile_stat` overwrites the tile; keep the executing object visible
    // at (5, 5) so `tick_stat` dispatches the OOP program.
    board.tiles[4][4] = Tile {
        element: E_OBJECT,
        color: 0x0F,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert!(engine.object(other).is_none());
    assert_eq!(
        engine.tile(5, 5).unwrap(),
        Tile {
            element: E_LION,
            color: 0x0C,
        }
    );
    let stat = &engine.state().board.stats[1];
    assert_eq!(stat.cycle, 2);
    assert_eq!(
        stat.under,
        Tile {
            element: E_NORMAL,
            color: 0x0E,
        }
    );
}

// `RemoveStat` clears `Follower`/`Leader` links equal to the removed stat
// and decrements links above it (`SRC/GAME.PAS:949-963`). A centipede
// segment's leader link to a replaced head must not point at the new
// element.
#[test]
fn become_clears_follower_and_leader_links_to_the_removed_stat() {
    let mut board = board_with_object("#BECOME LION\r#END\r");
    let follower = add_object_stat(&mut board, "@Follower\r#END\r", 7, 5);
    let leader = add_object_stat(&mut board, "@Leader\r#END\r", 9, 5);
    board.stats[follower].leader = 1;
    board.stats[leader].follower = 1;
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    // Removing stat 1 shifts the follower from 2 to 1 and the leader from
    // 3 to 2; the appended lion occupies 3.
    assert_eq!(engine.state().board.stats[follower - 1].leader, -1);
    assert_eq!(engine.state().board.stats[leader - 1].follower, -1);
}

// `#DIE` also runs `DamageStat` -> `RemoveStat`, which clears links equal to
// the removed stat and decrements links above it (`SRC/OOP.PAS:787-791`,
// `SRC/GAME.PAS:927-969`).
#[test]
fn die_clears_follower_and_leader_links() {
    let mut board = board_with_object("#DIE\r#END\r");
    let follower = add_object_stat(&mut board, "@Follower\r#END\r", 7, 5);
    let leader = add_object_stat(&mut board, "@Leader\r#END\r", 9, 5);
    board.stats[follower].leader = 1;
    board.stats[leader].follower = 1;
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(engine.state().board.stats[follower - 1].leader, -1);
    assert_eq!(engine.state().board.stats[leader - 1].follower, -1);
}

// `#PUT` onto a stat-backed tile runs `BoardDamageTile`, restores that
// stat's placeable-on-top `Under`, and `AddStat` composes the background
// (`SRC/OOP.PAS:429-435`, `SRC/GAME.PAS:916-919`, `1211`).
#[test]
fn oop_put_composes_from_a_damaged_stats_placeable_on_top_under() {
    let mut board = board_with_object("#PUT E TIGER\r#END\r");
    let other = add_tile_stat(
        &mut board,
        E_OBJECT,
        0x0F,
        6,
        5,
        Tile {
            element: E_WATER,
            color: 0xF9,
        },
    );
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(engine.state().board.stats[other].cycle, 2);
    assert!(engine.object(other).unwrap().program.is_empty());
    assert_eq!(
        engine.tile(6, 5).unwrap(),
        Tile {
            element: E_TIGER,
            color: 0x7B,
        }
    );
    let new_stat = engine.state().board.stats.len() - 1;
    assert_eq!(
        engine.state().board.stats[new_stat].under,
        Tile {
            element: E_WATER,
            color: 0xF9,
        }
    );
}

// `RemoveStat` keeps shared data alive for other stats and transfers save
// ownership to the earliest remaining member (`SRC/GAME.PAS:927-969`,
// ADR 0043), and the snapshot still serializes.
#[test]
fn become_transfers_shared_data_ownership() {
    let mut board = board_with_object("#BECOME LION\r#END\r");
    let shared = add_object_stat(&mut board, "@Shared\r#END\r", 7, 5);
    board.stats[shared].data = board.stats[1].data.clone();
    board.stats[shared].shared_from = Some(1);
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(engine.state().board.stats[shared - 1].shared_from, None);
    assert_eq!(
        engine.state().board.stats[shared - 1].data,
        b"#BECOME LION\r#END\r"
    );
    let bytes = serialize_world(&engine.snapshot()).unwrap();
    let reloaded = Engine::new(&parse_world(&bytes).unwrap()).unwrap();
    let reloaded_shared = reloaded
        .state()
        .board
        .stats
        .iter()
        .find(|stat| stat.x == 7 && stat.y == 5)
        .unwrap();
    assert_eq!(reloaded_shared.shared_from, None);
    assert_eq!(reloaded_shared.data, b"#BECOME LION\r#END\r");
}

// `AddStat` composes a cycling element's foreground with the under tile's
// background when the under element is placeable on top
// (`SRC/GAME.PAS:916-919`).
#[test]
fn add_stat_composes_under_placeable_on_top() {
    let mut board = board_with_object("@Object\r#END\r");
    board.tiles[9][9] = Tile {
        element: E_WATER,
        color: 0xF9,
    };
    let mut engine = Engine::from_board(board, empty_info());
    let stat_id = engine
        .state
        .add_stat(
            10,
            10,
            NewStat {
                element: E_LION,
                color: 0x0C,
                cycle: 2,
                p1: 0,
                p2: 0,
                p3: 0,
                step_x: 0,
                step_y: 0,
            },
        )
        .unwrap();

    assert_eq!(
        engine.tile(10, 10).unwrap(),
        Tile {
            element: E_LION,
            color: 0x7C,
        }
    );
    assert_eq!(
        engine.state().board.stats[stat_id].under,
        Tile {
            element: E_WATER,
            color: 0xF9,
        }
    );
}

// `ElementScrollTouch` removes `GetStatIdAt(x, y)` after `OopExecute`
// (`SRC/ELEMENTS.PAS:1035-1037`), so a scroll that changes its own tile
// removes the replacement stat instead of leaving it behind.
#[test]
fn scroll_change_of_its_own_tile_removes_the_created_stat() {
    let mut board = board_with_object("@Unused\r#END\r");
    let scroll = add_tile_stat(
        &mut board,
        E_SCROLL,
        0x0F,
        7,
        5,
        Tile {
            element: E_NORMAL,
            color: 0x0E,
        },
    );
    board.stats[scroll].data = b"#CHANGE SCROLL LION\r#END\r".to_vec();
    let mut engine = Engine::from_board(board, empty_info());
    engine.run_scroll(scroll);

    assert_eq!(
        engine.tile(7, 5).unwrap(),
        Tile {
            element: E_NORMAL,
            color: 0x0E,
        }
    );
    assert_eq!(engine.state().stat_at(7, 5), None);
}

// A scroll that moves with `#GO` leaves no stat at the original position;
// the reference then calls `RemoveStat(-1)`, which is undefined. The port
// leaves the moved scroll in place as the safety fallback (DIV-024).
#[test]
fn moved_scroll_is_left_in_place() {
    let mut board = board_with_object("@Unused\r#END\r");
    let scroll = add_tile_stat(
        &mut board,
        E_SCROLL,
        0x0F,
        7,
        5,
        Tile {
            element: E_NORMAL,
            color: 0x0E,
        },
    );
    board.stats[scroll].data = b"#GO E\r#END\r".to_vec();
    let mut engine = Engine::from_board(board, empty_info());
    engine.run_scroll(scroll);

    assert_eq!(engine.tile(8, 5).unwrap().element, E_SCROLL);
    assert_eq!(engine.state().stat_at(8, 5), Some(scroll));
}

// `#PUT` pushes a boulder into a lower-index destructible stat; the push
// removes it and shifts the executing stat. The reference re-evaluates
// `X`/`Y` from the shifted record before `OopPlaceTile`
// (`SRC/OOP.PAS:747-756`).
#[test]
fn oop_put_after_a_push_removes_an_earlier_stat() {
    let mut board = board_with_object("#PUT E EMPTY\r#END\r");
    board.stats[1].x = 2;
    board.stats[1].y = 2;
    board.tiles[1][1] = Tile {
        element: E_OBJECT,
        color: 0x0F,
    };
    board.tiles[1][2] = Tile {
        element: E_BOULDER,
        color: 0x0E,
    };
    // A solid wall stops the bear from being pushed, so the push damages it
    // and removes the lower-index stat.
    board.tiles[1][4] = Tile {
        element: E_SOLID,
        color: 0x07,
    };
    let _bear = add_tile_stat(
        &mut board,
        E_BEAR,
        0x06,
        4,
        2,
        Tile {
            element: E_NORMAL,
            color: 0x0E,
        },
    );
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(4, 2).unwrap().element, E_NORMAL);
    assert_eq!(engine.tile(3, 2).unwrap().element, E_EMPTY);
    assert_eq!(engine.state().board.stats.len(), 2);
}

// A duplicator front touch can remove an earlier stat; the reference's
// post-touch `with Board.Stats[statId]` then writes `P1`/`Cycle` to the
// shifted stat (`SRC/ELEMENTS.PAS:1002-1006`).
#[test]
fn duplicator_resets_the_shifted_stat_after_a_front_touch() {
    let mut board = board_with_player();
    board.stats[0].x = 4;
    board.stats[0].y = 5;
    board.tiles[0][0] = Tile::default();
    board.tiles[4][3] = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    // The bullet is before the duplicator in the stat array, so removing it
    // shifts the duplicator into slot 1 and the lion into slot 2.
    let _bullet = add_tile_stat(
        &mut board,
        E_BULLET,
        0x0F,
        6,
        5,
        Tile {
            element: E_NORMAL,
            color: 0x0E,
        },
    );
    let duplicator = add_tile_stat(
        &mut board,
        E_DUPLICATOR,
        0x0F,
        5,
        5,
        Tile {
            element: E_NORMAL,
            color: 0x0E,
        },
    );
    board.stats[duplicator].p1 = 5;
    board.stats[duplicator].step_x = 1;
    let lion = add_tile_stat(
        &mut board,
        E_LION,
        0x0C,
        7,
        5,
        Tile {
            element: E_NORMAL,
            color: 0x0E,
        },
    );
    board.stats[lion].p2 = 1;
    let mut engine = Engine::from_board(board, empty_info());
    engine.set_tick_input(TickInput {
        delta_x: 1,
        delta_y: 0,
        ..TickInput::default()
    });

    engine.tick_stat(duplicator).unwrap();

    // Removing the bullet shifts the duplicator to slot 1 and the lion to
    // slot 2; the player damage appends a timer at slot 3. The post-touch
    // reset lands on the lion.
    assert_eq!(engine.state().board.stats.len(), 4);
    assert_eq!(engine.state().board.stats[2].cycle, (9 - 1) * 3);
    assert_eq!(engine.state().board.stats[2].p1, 0);
}

// A scroll that `#BECOME`s removes its stat and appends a cycling
// replacement; `ElementScrollTouch` then removes whatever is left at the
// original position (`SRC/ELEMENTS.PAS:1035-1039`, `SRC/OOP.PAS:855-860`).
#[test]
fn scroll_become_removes_the_replacement_stat() {
    let mut board = board_with_object("@Unused\r#END\r");
    let scroll = add_tile_stat(
        &mut board,
        E_SCROLL,
        0x0F,
        7,
        5,
        Tile {
            element: E_NORMAL,
            color: 0x0E,
        },
    );
    board.stats[scroll].data = b"#BECOME LION\r#END\r".to_vec();
    let mut engine = Engine::from_board(board, empty_info());
    engine.run_scroll(scroll);

    assert_eq!(
        engine.tile(7, 5).unwrap(),
        Tile {
            element: E_EMPTY,
            color: 0x0E,
        }
    );
    assert_eq!(engine.state().stat_at(7, 5), None);
}

// A scroll that `#DIE`s removes its slot; the port leaves the `E_EMPTY`
// tile the reference would write before its undefined `RemoveStat(-1)`
// (ADR 0033).
#[test]
fn scroll_die_leaves_the_empty_default_tile() {
    let mut board = board_with_object("@Unused\r#END\r");
    let scroll = add_tile_stat(
        &mut board,
        E_SCROLL,
        0x0F,
        7,
        5,
        Tile {
            element: E_NORMAL,
            color: 0x0E,
        },
    );
    board.stats[scroll].data = b"#DIE\r#END\r".to_vec();
    let mut engine = Engine::from_board(board, empty_info());
    engine.run_scroll(scroll);

    assert_eq!(
        engine.tile(7, 5).unwrap(),
        Tile {
            element: E_EMPTY,
            color: 0x70,
        }
    );
    assert_eq!(engine.state().stat_at(7, 5), None);
}

// `#DIE` also runs `DamageStat` then `OopPlaceTile`; when the restored
// `Under` differs from `E_EMPTY`, `BoardDamageTile` removes another stat at
// that position (`SRC/OOP.PAS:787-791`, `857-860`, `SRC/GAME.PAS:1211`).
#[test]
fn die_damages_an_under_stat() {
    let mut board = board_with_object("#DIE\r#END\r");
    board.stats[1].under = Tile {
        element: E_NORMAL,
        color: 0x0E,
    };
    let _other = add_tile_stat(
        &mut board,
        E_LION,
        0x0C,
        5,
        5,
        Tile {
            element: E_NORMAL,
            color: 0x0E,
        },
    );
    board.tiles[4][4] = Tile {
        element: E_OBJECT,
        color: 0x0F,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(engine.state().board.stats.len(), 1);
    assert!(engine.object(1).is_none());
    assert_eq!(
        engine.tile(5, 5).unwrap(),
        Tile {
            element: E_EMPTY,
            color: 0x70,
        }
    );
}

// `#PUT` onto a plain placeable-on-top tile clears it to `E_EMPTY` through
// `BoardDamageTile`, so `AddStat` does not compose the old background
// (`SRC/OOP.PAS:429-435`, `SRC/GAME.PAS:916-919`, `1211`).
#[test]
fn oop_put_onto_plain_placeable_on_top_does_not_compose() {
    let mut board = board_with_object("#PUT E TIGER\r#END\r");
    board.tiles[4][5] = Tile {
        element: E_WATER,
        color: 0xF9,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(
        engine.tile(6, 5).unwrap(),
        Tile {
            element: E_TIGER,
            color: 0x0B,
        }
    );
    let new_stat = engine.state().board.stats.len() - 1;
    assert_eq!(
        engine.state().board.stats[new_stat].under,
        Tile {
            element: E_EMPTY,
            color: 0xF9,
        }
    );
}

// `OopPlaceTile` skips a player tile; `#BECOME` onto a player `Under`
// removes the executing stat and leaves the restored player tile
// (`SRC/OOP.PAS:411`, `857-860`).
#[test]
fn become_onto_a_player_under_leaves_no_stat() {
    let mut board = board_with_object("#BECOME LION\r#END\r");
    board.stats[1].under = Tile {
        element: E_PLAYER,
        color: 0x1F,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(
        engine.tile(5, 5).unwrap(),
        Tile {
            element: E_PLAYER,
            color: 0x1F,
        }
    );
    assert_eq!(engine.state().board.stats.len(), 1);
    assert!(engine.object(1).is_none());
}

// `AddStat` refuses a cycling placement at the cap when no slot was freed;
// a plain (statless) `#PUT` target leaves the cleared tile
// (`SRC/GAME.PAS:898-900`, `927-969`).
#[test]
fn oop_put_at_the_stat_cap_leaves_the_cleared_tile() {
    let mut board = board_with_object("#PUT E LION\r#END\r");
    while board.stats.len() <= MAX_STAT {
        board.stats.push(empty_stat(0, 0));
    }
    let before = board.stats.len();
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(engine.state().board.stats.len(), before);
    assert_eq!(engine.tile(6, 5).unwrap(), Tile::default());
}

// At the cap, a stat-backed `#PUT` target is removed first, freeing its
// slot, so `AddStat` can append the cycling replacement immediately
// (`SRC/GAME.PAS:898-900`, `927-969`).
#[test]
fn oop_put_at_the_stat_cap_on_a_stat_backed_tile_appends_the_replacement() {
    let mut board = board_with_object("#PUT E LION\r#END\r");
    let _target = add_tile_stat(
        &mut board,
        E_OBJECT,
        0x0F,
        6,
        5,
        Tile {
            element: E_NORMAL,
            color: 0x0E,
        },
    );
    while board.stats.len() <= MAX_STAT {
        board.stats.push(empty_stat(0, 0));
    }
    let before = board.stats.len();
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(engine.state().board.stats.len(), before);
    let new_stat = engine.state().board.stats.len() - 1;
    assert_eq!(engine.state().board.stats[new_stat].cycle, 2);
    assert_eq!(
        engine.tile(6, 5).unwrap(),
        Tile {
            element: E_LION,
            color: 0x0C,
        }
    );
}

// `RemoveStat` decrements `Follower`/`Leader` links above the removed index
// (`SRC/GAME.PAS:949-960`).
#[test]
fn become_decrements_links_to_higher_stat_indices() {
    let mut board = board_with_object("#BECOME LION\r#END\r");
    let first = add_object_stat(&mut board, "@First\r#END\r", 7, 5);
    let second = add_object_stat(&mut board, "@Second\r#END\r", 9, 5);
    board.stats[first].leader = second as i16;
    board.stats[second].follower = first as i16;
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(
        engine.state().board.stats[first - 1].leader,
        (second - 1) as i16
    );
    assert_eq!(
        engine.state().board.stats[second - 1].follower,
        (first - 1) as i16
    );
}

// `OopPlaceTile`'s same-element branch only recolors the tile and does not
// run `BoardDamageTile`/`AddStat` (`SRC/OOP.PAS:426-428`), so a stat-backed
// target keeps its stat.
#[test]
fn oop_put_same_element_recolors_and_keeps_the_stat() {
    let mut board = board_with_object("#PUT E LION\r#END\r");
    let lion = add_tile_stat(
        &mut board,
        E_LION,
        0x0C,
        6,
        5,
        Tile {
            element: E_NORMAL,
            color: 0x0E,
        },
    );
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert!(engine.object(lion).is_some());
    assert!(engine.object(lion).unwrap().alive);
    assert_eq!(
        engine.tile(6, 5).unwrap(),
        Tile {
            element: E_LION,
            color: 0x0C,
        }
    );
}

// `#BECOME` runs `DamageStat` then `OopPlaceTile`. When `BoardDamageTile`
// removes another stat at the position, the appended replacement's `Under`
// is that stat's restored `Under`; `AddStat` composes a placeable-on-top
// background (`SRC/OOP.PAS:857-860`, `SRC/GAME.PAS:898-920`, `1211`).
#[test]
fn become_composes_from_another_stats_placeable_on_top_under() {
    let mut board = board_with_object("#BECOME TIGER\r#END\r");
    let _other = add_tile_stat(
        &mut board,
        E_LION,
        0x0C,
        5,
        5,
        Tile {
            element: E_WATER,
            color: 0xF9,
        },
    );
    // `add_tile_stat` overwrites the tile; keep the executing object visible
    // at (5, 5) so `tick_stat` dispatches the OOP program.
    board.tiles[4][4] = Tile {
        element: E_OBJECT,
        color: 0x0F,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(engine.state().board.stats.len(), 2);
    assert_eq!(
        engine.tile(5, 5).unwrap(),
        Tile {
            element: E_TIGER,
            color: 0x7B,
        }
    );
    assert_eq!(
        engine.state().board.stats[1].under,
        Tile {
            element: E_WATER,
            color: 0xF9,
        }
    );
}

// `#BECOME SCROLL` appends a replacement from `StatTemplateDefault`
// (`AddStat`, `SRC/GAME.PAS:898-920`), so the old object program and name
// do not survive on the new scroll.
#[test]
fn become_into_a_scroll_clears_the_program() {
    let board = board_with_object("#BECOME SCROLL\r#END\r");
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(5, 5).unwrap().element, E_SCROLL);
    let stat = &engine.state().board.stats[1];
    assert_eq!(stat.cycle, 1);
    assert_eq!(stat.data_pos, 0);
    assert!(stat.data.is_empty());
    let object = engine.object(1).unwrap();
    assert!(object.alive);
    assert!(object.program.is_empty());
    assert!(object.name.is_none());
    assert_eq!(object.position, 0);
}

// `FindTileOnBoard` scans row-major from `(1, 1)` and `#CHANGE` routes every
// match through `OopPlaceTile` (`SRC/OOP.PAS:387-405`, `757-771`).
#[test]
fn oop_change_replaces_every_match_in_scan_order() {
    let mut board = board_with_object("#CHANGE NORMAL EMPTY\r#END\r");
    board.tiles[0][1] = Tile {
        element: E_NORMAL,
        color: 0x0E,
    };
    board.tiles[4][6] = Tile {
        element: E_NORMAL,
        color: 0x0E,
    };
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    for (x, y) in [(2, 1), (7, 5)] {
        assert_eq!(
            engine.tile(x, y).unwrap(),
            Tile {
                element: E_EMPTY,
                color: 0x70,
            }
        );
    }
}

// `RemoveStat` leaves other stats' data alive and transfers save ownership
// to the earliest remaining member, so the snapshot still serializes
// (`SRC/GAME.PAS:927-969`, ADR 0043).
#[test]
fn oop_put_transfers_shared_data_ownership() {
    let mut board = board_with_object("#PUT E EMPTY\r#END\r");
    let target = add_tile_stat(
        &mut board,
        E_OBJECT,
        0x0F,
        6,
        5,
        Tile {
            element: E_NORMAL,
            color: 0x0E,
        },
    );
    board.stats[target].data = b"@Target\r#END\r".to_vec();
    let dependent = add_object_stat(&mut board, "@Dependent\r#END\r", 7, 5);
    board.stats[dependent].data = board.stats[target].data.clone();
    board.stats[dependent].shared_from = Some(target as u16);
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(engine.state().board.stats.len(), 3);
    assert_eq!(engine.state().board.stats[dependent - 1].shared_from, None);
    assert_eq!(
        engine.state().board.stats[dependent - 1].data,
        b"@Target\r#END\r"
    );
    let bytes = serialize_world(&engine.snapshot()).unwrap();
    let reloaded = Engine::new(&parse_world(&bytes).unwrap()).unwrap();
    let reloaded_dependent = reloaded
        .state()
        .board
        .stats
        .iter()
        .find(|stat| stat.x == 7 && stat.y == 5)
        .unwrap();
    assert_eq!(reloaded_dependent.shared_from, None);
    assert_eq!(reloaded_dependent.data, b"@Target\r#END\r");
}

// A self-`#CHANGE` removes the executing stat; `AddStat` appends the lion
// at the same index, whose empty program ends the pass, so the following
// `#BECOME` never runs (`SRC/OOP.PAS:757-771`, `823`, `SRC/GAME.PAS:942-943`).
#[test]
fn change_of_the_executing_object_stops_before_the_next_command() {
    let board = board_with_object("#CHANGE OBJECT LION\r#BECOME TIGER\r#END\r");
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(
        engine.tile(5, 5).unwrap(),
        Tile {
            element: E_LION,
            color: 0x0C,
        }
    );
    assert_eq!(engine.state().board.stats.len(), 2);
    assert_eq!(engine.state().board.stats[1].cycle, 2);
    assert!(engine.object(1).unwrap().alive);
    assert_eq!(engine.object(1).unwrap().cycle, 2);
}

// Same self-`#CHANGE` case with `#DIE`: the lion appended at the executing
// index has no program, so `#DIE` never runs.
#[test]
fn change_of_the_executing_object_stops_before_die() {
    let board = board_with_object("#CHANGE OBJECT LION\r#DIE\r#END\r");
    let mut engine = Engine::from_board(board, empty_info());
    engine.tick_stat(1).unwrap();

    assert_eq!(
        engine.tile(5, 5).unwrap(),
        Tile {
            element: E_LION,
            color: 0x0C,
        }
    );
    assert_eq!(engine.state().board.stats.len(), 2);
    assert!(engine.object(1).unwrap().alive);
}

// Reference: `ElementDuplicatorTick` passes the player's input delta to
// `ElementBoardEdgeTouch`, which zeroes it only after a successful
// transition (`SRC/ELEMENTS.PAS:973-975`, `1251-1252`).
#[test]
fn duplicator_board_edge_clears_the_shared_input_only_on_success() {
    let mut engine = border_duplicator_engine(1, Tile::default());
    let mut input = TickInput {
        delta_x: 1,
        delta_y: 0,
        ..TickInput::default()
    };
    engine.tick_stat_with_input(1, &mut input).unwrap();
    assert_eq!(engine.info().current_board, 1);
    assert_eq!(engine.player_position(), (1, 5));
    assert_eq!(input.delta_x, 0);
    assert_eq!(input.delta_y, 0);
    // `ELEMENTS.PAS:1002`/`1006` mutate the stat at the duplicator's index
    // on the new board; that stat has `P2 = 1`, so its cycle becomes 24.
    assert_eq!(engine.board().stats[1].p1, 0);
    assert_eq!(engine.board().stats[1].cycle, 24);

    let mut engine = border_duplicator_engine(
        1,
        Tile {
            element: E_SOLID,
            color: 0x07,
        },
    );
    let mut input = TickInput {
        delta_x: 1,
        delta_y: 0,
        ..TickInput::default()
    };
    engine.tick_stat_with_input(1, &mut input).unwrap();
    assert_eq!(engine.info().current_board, 0);
    assert_eq!(input.delta_x, 1);
    assert_eq!(input.delta_y, 0);

    let mut engine = border_duplicator_engine(0, Tile::default());
    let mut input = TickInput {
        delta_x: 1,
        delta_y: 0,
        ..TickInput::default()
    };
    engine.tick_stat_with_input(1, &mut input).unwrap();
    assert_eq!(engine.info().current_board, 0);
    assert_eq!(input.delta_x, 1);
    assert_eq!(input.delta_y, 0);
}

#[test]
fn oop_if_sees_the_remaining_duplicate_flag() {
    let mut info = empty_info();
    info.flags[0] = PascalString::new("DUP");
    info.flags[1] = PascalString::new("DUP");
    let mut engine = Engine::from_board(
        board_with_object("@Check\r#IF DUP\r#SET SEEN\r#END\r"),
        info,
    );

    engine.clear_flag("DUP");
    engine.tick_stat(1).unwrap();
    assert!(engine.flag_set("SEEN"));
}

// Reference: `ElementScrollTouch` queues `SoundParse('c-c+d-d+e-e+f-f+g-g')`
// at priority 2 (`SRC/ELEMENTS.PAS:1033`).
#[test]
fn scroll_touch_queues_reference_sound() {
    let mut board = board_with_object("@Scroll\r#END\r");
    board.tiles[0][1] = Tile {
        element: E_SCROLL,
        color: 0x0F,
    };
    board.stats[1].x = 2;
    board.stats[1].y = 1;
    board.stats[1].data = b"@Scroll\r#END\r".to_vec();
    let mut engine = Engine::from_board(board, empty_info());
    engine.run_scroll(1);
    let request = engine.sounds().first().expect("scroll sound");
    assert_eq!(request.priority, 2);
    assert_eq!(
        request.pattern.steps(),
        SoundPattern::from_bytes(&[
            48, 1, 32, 1, 50, 1, 34, 1, 52, 1, 36, 1, 53, 1, 37, 1, 55, 1, 39, 1,
        ])
        .steps()
    );
}
