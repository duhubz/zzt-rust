//! Reference-cited tests for the editor mutation triage.
//!
//! See `docs/spec/mutation-triage.md`. Each test names the reference routine
//! and line that pins the behavior; expectations are derived from
//! `reference/reconstruction-of-zzt/SRC`, not from the port.

use super::*;

fn editor_with_board() -> Editor {
    let mut editor = Editor::new_world();
    editor.clear_board();
    editor
}

fn template() -> Stat {
    Stat {
        x: 0,
        y: 0,
        step_x: 0,
        step_y: 0,
        cycle: 3,
        p1: 1,
        p2: 0,
        p3: 0,
        follower: -1,
        leader: -1,
        under: Tile::default(),
        data_pointer: [1, 2, 3, 4],
        data_pos: 7,
        data: b"@end\r".to_vec(),
        shared_from: None,
        unk1: [9; 4],
        unk2: [8; 4],
    }
}

// Reference `InitEditorStatSettings` (`SRC/ELEMENTS.PAS:1966-1984`) initializes
// every element to P1=4, P2=4, P3=0, StepX=0, StepY=-1, then overrides
// `E_OBJECT` P1=1 and `E_BEAR` P1=8.
#[test]
fn editor_stat_settings_follow_init_editor_stat_settings() {
    let editor = Editor::new_world();
    assert_eq!(editor.stat_settings(crate::engine::E_OBJECT).p1, 1);
    assert_eq!(editor.stat_settings(crate::engine::E_BEAR).p1, 8);

    let base = editor.stat_settings(crate::engine::E_SOLID);
    assert_eq!(
        (base.p1, base.p2, base.p3, base.step_x, base.step_y),
        (4, 4, 0, 0, -1)
    );
}

// Reference `StatTemplateDefault` (`SRC/GAME.PAS:102-106`) leaves the
// follower/leader links at -1 and the remaining fields zeroed.
#[test]
fn stat_template_default_links_are_unset() {
    let stat = stat_template_default();
    assert_eq!((stat.follower, stat.leader), (-1, -1));
    assert_eq!(
        (
            stat.x,
            stat.y,
            stat.step_x,
            stat.step_y,
            stat.cycle,
            stat.p1,
            stat.p2,
            stat.p3
        ),
        (0, 0, 0, 0, 0, 0, 0, 0)
    );
    assert_eq!(stat.under, Tile::default());
    assert_eq!(stat.data_pos, 0);
    assert_eq!(stat.data_pointer, [0; 4]);
    assert!(stat.data.is_empty());
    assert_eq!(stat.shared_from, None);
}

// Reference `BoardCreate` (`SRC/GAME.PAS:278-325`) fills all four edges with
// `TileBorder` ($0E `E_NORMAL`), leaves the interior empty, and places the
// player at `BOARD_WIDTH div 2`, `BOARD_HEIGHT div 2`.
#[test]
fn board_create_fills_the_reference_border() {
    let board = board_create();
    let border = Tile {
        element: E_NORMAL,
        color: 0x0E,
    };
    for x in 0..BOARD_WIDTH {
        assert_eq!(board.tiles[0][x], border);
        assert_eq!(board.tiles[BOARD_HEIGHT - 1][x], border);
    }
    for row in &board.tiles {
        assert_eq!(row[0], border);
        assert_eq!(row[BOARD_WIDTH - 1], border);
    }
    assert_eq!(board.tiles[5][5], Tile::default());
    assert_eq!(
        board.tiles[BOARD_HEIGHT / 2 - 1][BOARD_WIDTH / 2 - 1].element,
        E_PLAYER
    );
}

// Reference `WorldCreate` (`SRC/GAME.PAS:327-356`) resets the counters, keys,
// flags, save flag, and current board, then names the single board
// `Title screen`.
#[test]
fn world_create_matches_reference_defaults() {
    let world = world_create();
    assert_eq!(world.info.health, 100);
    assert_eq!(
        (world.info.ammo, world.info.gems, world.info.torches),
        (0, 0, 0)
    );
    assert_eq!(world.info.keys, [false; 7]);
    assert_eq!(
        (
            world.info.score,
            world.info.board_time_sec,
            world.info.board_time_hsec
        ),
        (0, 0, 0)
    );
    assert_eq!((world.info.torch_ticks, world.info.energizer_ticks), (0, 0));
    assert!(!world.info.is_save);
    assert_eq!(world.info.current_board, 0);
    assert_eq!(world.info.name.as_bytes(), b"");
    assert!(
        world
            .info
            .flags
            .iter()
            .all(|flag| flag.as_bytes().is_empty())
    );
    assert_eq!(world.boards.len(), 1);
    assert_eq!(world.boards[0].name.as_bytes(), b"Title screen");
}

// Reference `EditorLoop`'s `P` branch cycles the cursor pattern through
// `1..=EditorPatternCount+1`, where the extra slot is the copied tile/stat,
// and wraps back to 1 (`SRC/EDITOR.PAS:718-724`; `docs/adr/0012-world-editor.md`).
#[test]
fn pattern_cycling_wraps_after_the_copied_slot() {
    let mut editor = Editor::new_world();
    editor.pattern = EDITOR_PATTERN_COUNT as u8;
    editor.cycle_pattern();
    assert_eq!(editor.pattern, EDITOR_PATTERN_COUNT as u8 + 1);

    editor.cycle_pattern();
    assert_eq!(editor.pattern, 1);

    editor.cycle_pattern();
    assert_eq!(editor.pattern, 2);
}

// Reference `EditorLoop`'s `C` branch increments the low nibble until `$0F`,
// then wraps the same background to color 9 (`SRC/EDITOR.PAS:725-732`).
#[test]
fn color_cycling_wraps_within_the_reference_palette() {
    let mut editor = Editor::new_world();
    editor.color = 0x0E;
    editor.cycle_color();
    assert_eq!(editor.color, 0x0F);
    editor.cycle_color();
    assert_eq!(editor.color, 0x09);

    editor.color = 0x1A;
    editor.cycle_color();
    assert_eq!(editor.color, 0x1B);
    editor.color = 0x1F;
    editor.cycle_color();
    assert_eq!(editor.color, 0x19);
}

// Reference `EditorLoop` clamps the cursor to the board limits after applying
// the input delta (`SRC/EDITOR.PAS:697-708`).
#[test]
fn move_cursor_clamps_to_the_board_edges() {
    let mut editor = editor_with_board();
    editor.cursor_x = BOARD_WIDTH as i16;
    editor.cursor_y = BOARD_HEIGHT as i16;
    editor.move_cursor(1, 1);
    assert_eq!(
        (editor.cursor_x, editor.cursor_y),
        (BOARD_WIDTH as i16, BOARD_HEIGHT as i16)
    );

    editor.cursor_x = 1;
    editor.cursor_y = 1;
    editor.move_cursor(-1, -1);
    assert_eq!((editor.cursor_x, editor.cursor_y), (1, 1));
}

// Reference `EditorLoop` applies `InputDeltaX`/`InputDeltaY` to the cursor
// before clamping (`SRC/EDITOR.PAS:697-708`).
#[test]
fn move_cursor_applies_the_input_delta() {
    let mut editor = editor_with_board();
    editor.cursor_x = 5;
    editor.cursor_y = 5;
    editor.move_cursor(-1, -1);
    assert_eq!((editor.cursor_x, editor.cursor_y), (4, 4));

    editor.move_cursor(2, 3);
    assert_eq!((editor.cursor_x, editor.cursor_y), (6, 7));
}

// Reference draw mode paints the cursor's old tile before moving it
// (`SRC/EDITOR.PAS:647-648`).
#[test]
fn draw_mode_paints_the_old_cursor_tile() {
    let mut editor = editor_with_board();
    editor.pattern = 1;
    editor.color = 0x0E;
    editor.draw_mode = DrawMode::DrawingOn;
    editor.cursor_x = 5;
    editor.cursor_y = 5;
    editor.move_cursor(1, 0);
    assert_eq!(
        editor.tile(5, 5),
        Some(Tile {
            element: EDITOR_PATTERNS[0],
            color: 0x0E,
        })
    );
    assert_eq!((editor.cursor_x, editor.cursor_y), (6, 5));
}

// Reference text entry accepts #32..#127, writes
// `(cursorColor - 9) + E_TEXT_MIN` with the key code as color, and advances the
// cursor (`SRC/EDITOR.PAS:662-671`).
#[test]
fn text_entry_accepts_the_reference_character_range() {
    let mut editor = editor_with_board();
    editor.cursor_x = 10;
    editor.cursor_y = 10;
    editor.color = 0x09;

    editor.enter_text_char('\u{1F}');
    assert_eq!(editor.tile(10, 10), Some(Tile::default()));
    assert_eq!(editor.cursor_x, 10);

    editor.enter_text_char(' ');
    assert_eq!(
        editor.tile(10, 10),
        Some(Tile {
            element: E_TEXT_MIN,
            color: 32,
        })
    );
    assert_eq!(editor.cursor_x, 11);

    editor.enter_text_char('\u{7F}');
    assert_eq!(
        editor.tile(11, 10),
        Some(Tile {
            element: E_TEXT_MIN,
            color: 127,
        })
    );
    assert_eq!(editor.cursor_x, 12);

    editor.enter_text_char('\u{80}');
    assert_eq!(editor.cursor_x, 12);
    assert_eq!(editor.tile(12, 10), Some(Tile::default()));

    editor.color = 0x0F;
    editor.enter_text_char('A');
    assert_eq!(
        editor.tile(12, 10),
        Some(Tile {
            element: E_TEXT_MIN + 6,
            color: b'A',
        })
    );
}

// Reference text entry advances the cursor by one and clamps it at
// `BOARD_WIDTH` (`SRC/EDITOR.PAS:668-671`, `697-702`).
#[test]
fn text_entry_stops_at_the_board_edge() {
    let mut editor = editor_with_board();
    editor.cursor_x = BOARD_WIDTH as i16;
    editor.cursor_y = 10;
    editor.color = 0x0E;
    editor.enter_text_char('Z');
    assert_eq!(editor.cursor_x, BOARD_WIDTH as i16);
    assert_eq!(
        editor.tile(BOARD_WIDTH as i16, 10).map(|tile| tile.color),
        Some(b'Z')
    );
}

// Reference backspace prepares the previous tile (clearing a non-top element
// while keeping its color) and moves the cursor left (`SRC/EDITOR.PAS:672-675`).
#[test]
fn text_backspace_prepares_the_previous_tile() {
    let mut editor = editor_with_board();
    editor.cursor_x = 10;
    editor.cursor_y = 10;
    editor.color = 0x0E;
    editor.enter_text_char('A');
    assert_eq!(editor.cursor_x, 11);

    editor.text_backspace();
    assert_eq!(editor.cursor_x, 10);
    assert_eq!(
        editor.tile(10, 10),
        Some(Tile {
            element: E_EMPTY,
            color: b'A',
        })
    );

    editor.cursor_x = 1;
    editor.text_backspace();
    assert_eq!(editor.cursor_x, 1);
}

// Reference backspace calls `EditorPrepareModifyTile` first, so the player
// tile refuses the move (`SRC/EDITOR.PAS:672-675`, `GAME.PAS:986-1004`).
#[test]
fn text_backspace_refuses_the_player_tile() {
    let mut editor = editor_with_board();
    editor.cursor_x = 31;
    editor.cursor_y = 12;
    editor.text_backspace();
    assert_eq!(editor.cursor_x, 31);
}

// Reference plot/clear places the cursor pattern on an empty tile
// (`SRC/EDITOR.PAS:682-695`).
#[test]
fn plot_or_clear_places_on_empty_tiles() {
    let mut editor = editor_with_board();
    editor.pattern = 1;
    editor.color = 0x0E;
    editor.cursor_x = 5;
    editor.cursor_y = 5;
    editor.plot_or_clear(5, 5, false);
    assert_eq!(
        editor.tile(5, 5),
        Some(Tile {
            element: EDITOR_PATTERNS[0],
            color: 0x0E,
        })
    );
}

// Reference plot/clear clears the element of a non-placeable-on-top tile while
// preserving its color (`SRC/EDITOR.PAS:690-694`).
#[test]
fn plot_or_clear_clears_a_non_top_tile() {
    let mut editor = editor_with_board();
    editor.set_tile(
        5,
        5,
        Tile {
            element: E_NORMAL,
            color: 0x4E,
        },
    );
    editor.cursor_x = 5;
    editor.cursor_y = 5;
    editor.pattern = 1;
    editor.color = 0x0E;
    editor.plot_or_clear(5, 5, false);
    assert_eq!(
        editor.tile(5, 5),
        Some(Tile {
            element: E_EMPTY,
            color: 0x4E,
        })
    );
}

// Reference Space-clear runs `EditorPrepareModifyTile`,
// which removes the stat and restores its Under tile, then sets `Element := 0`
// (`SRC/EDITOR.PAS:690-694`, `SRC/GAME.PAS:986-1003`). The cell keeps the Under
// tile's color. The port writes the pre-prepare stat tile's color
// (`src/editor/mod.rs:334-355`).
#[test]
fn space_clear_over_a_stat_keeps_the_under_tile_color_in_dos() {
    let mut editor = editor_with_board();
    editor.set_tile(
        5,
        5,
        Tile {
            element: E_EMPTY,
            color: 0x0F,
        },
    );
    add_stat(
        editor.board_mut(),
        5,
        5,
        crate::engine::E_LION,
        0x0C,
        1,
        &template(),
    )
    .unwrap();
    editor.cursor_x = 5;
    editor.cursor_y = 5;
    editor.plot_or_clear(5, 5, false);

    assert_eq!(
        editor.tile(5, 5),
        Some(Tile {
            element: E_EMPTY,
            color: 0x0F,
        }),
        "DOS restores the Under tile's color"
    );
}

// Reference plot/clear places a copied stat on a placeable-on-top tile when the
// cursor pattern is past the pattern strip (`SRC/EDITOR.PAS:685-689`).
#[test]
fn plot_or_clear_places_a_copied_stat_on_a_top_tile() {
    let mut editor = editor_with_board();
    editor.set_tile(
        5,
        5,
        Tile {
            element: crate::engine::E_WATER,
            color: 0x30,
        },
    );
    editor.copied_tile = Tile {
        element: crate::engine::E_OBJECT,
        color: 0x0F,
    };
    editor.copied_stat = Some(template());
    editor.pattern = (EDITOR_PATTERN_COUNT + 1) as u8;
    editor.cursor_x = 5;
    editor.cursor_y = 5;
    editor.plot_or_clear(5, 5, false);
    assert_eq!(
        editor.tile(5, 5),
        Some(Tile {
            element: crate::engine::E_OBJECT,
            color: 0x3F,
        })
    );
    assert_eq!(editor.board().stats.len(), 2);
}

// Reference plot/clear clears when a copied stat cannot sit on top of the tile
// (`SRC/EDITOR.PAS:685-694`).
#[test]
fn plot_or_clear_clears_when_the_copied_stat_cannot_sit_on_top() {
    let mut editor = editor_with_board();
    editor.set_tile(
        5,
        5,
        Tile {
            element: E_NORMAL,
            color: 0x4E,
        },
    );
    editor.copied_stat = Some(template());
    editor.pattern = (EDITOR_PATTERN_COUNT + 1) as u8;
    editor.cursor_x = 5;
    editor.cursor_y = 5;
    editor.plot_or_clear(5, 5, false);
    assert_eq!(
        editor.tile(5, 5),
        Some(Tile {
            element: E_EMPTY,
            color: 0x4E,
        })
    );
    assert_eq!(editor.board().stats.len(), 1);
}

// Reference plot/clear requires `copiedHasStat` for the placeable-on-top
// branch; without it the tile is cleared even when the pattern is past the
// strip (`SRC/EDITOR.PAS:685-694`).
#[test]
fn plot_or_clear_requires_a_copied_stat_for_the_top_tile_branch() {
    let mut editor = editor_with_board();
    editor.set_tile(
        5,
        5,
        Tile {
            element: crate::engine::E_WATER,
            color: 0x30,
        },
    );
    editor.copied_stat = None;
    editor.copied_tile = Tile {
        element: crate::engine::E_OBJECT,
        color: 0x0F,
    };
    editor.pattern = (EDITOR_PATTERN_COUNT + 1) as u8;
    editor.cursor_x = 5;
    editor.cursor_y = 5;
    editor.plot_or_clear(5, 5, false);
    assert_eq!(
        editor.tile(5, 5),
        Some(Tile {
            element: E_EMPTY,
            color: 0x30,
        })
    );
    assert_eq!(editor.board().stats.len(), 1);
}

// Reference plot/clear places while moving even on a blocking tile
// (`SRC/EDITOR.PAS:687`).
#[test]
fn plot_or_clear_places_while_moving() {
    let mut editor = editor_with_board();
    editor.set_tile(
        5,
        5,
        Tile {
            element: E_NORMAL,
            color: 0x4E,
        },
    );
    editor.pattern = 2;
    editor.color = 0x0E;
    editor.cursor_x = 5;
    editor.cursor_y = 5;
    editor.plot_or_clear(5, 5, true);
    assert_eq!(
        editor.tile(5, 5),
        Some(Tile {
            element: EDITOR_PATTERNS[1],
            color: 0x0E,
        })
    );
}

// Reference `Enter` on a tile without a stat copies the tile and clears the
// copied-stat flag (`SRC/EDITOR.PAS:909-917`). Unlike `EditorSetAndCopyTile`,
// it does not update `copiedX/Y` (`913-916`), so the sidebar preview keeps
// drawing the previous copy position.
#[test]
fn copy_tile_at_cursor_copies_the_tile() {
    let mut editor = editor_with_board();
    editor.set_tile(
        7,
        7,
        Tile {
            element: E_NORMAL,
            color: 0x4E,
        },
    );
    editor.copied_stat = Some(template());
    editor.copied_x = 3;
    editor.copied_y = 4;
    editor.cursor_x = 7;
    editor.cursor_y = 7;
    editor.copy_tile_at_cursor();
    assert!(editor.copied_stat.is_none());
    assert_eq!(
        editor.copied_tile,
        Tile {
            element: E_NORMAL,
            color: 0x4E,
        }
    );
    assert_eq!((editor.copied_x, editor.copied_y), (3, 4));
}

// Reference `EditorEditStat`'s accept branch copies the stat and the tile at
// the stat's own coordinates (`SRC/EDITOR.PAS:518-524`).
#[test]
fn copy_stat_uses_the_stats_coordinates() {
    let mut editor = editor_with_board();
    let mut stat = template();
    stat.x = 9;
    stat.y = 8;
    editor.board_mut().stats.push(stat);
    editor.set_tile(
        9,
        8,
        Tile {
            element: crate::engine::E_OBJECT,
            color: 0x4F,
        },
    );
    editor.cursor_x = 1;
    editor.cursor_y = 1;

    editor.copy_stat(1);
    assert_eq!(
        editor.copied_tile,
        Tile {
            element: crate::engine::E_OBJECT,
            color: 0x4F,
        }
    );
    assert_eq!(editor.copied_stat.as_ref().map(|stat| stat.x), Some(9));
    assert_eq!((editor.copied_x, editor.copied_y), (9, 8));
}

// Reference `Enter` edits the stat under the cursor, or copies the tile when no
// stat is present (`SRC/EDITOR.PAS:909-917`).
#[test]
fn copy_stat_at_cursor_uses_the_cursor() {
    let mut editor = editor_with_board();
    let mut stat = template();
    stat.x = 9;
    stat.y = 8;
    editor.board_mut().stats.push(stat);
    editor.cursor_x = 9;
    editor.cursor_y = 8;
    editor.copy_stat_at_cursor();
    assert_eq!(editor.copied_stat.as_ref().map(|stat| stat.x), Some(9));

    editor.copied_stat = None;
    editor.copied_tile = Tile::default();
    editor.cursor_x = 1;
    editor.cursor_y = 1;
    editor.copy_stat_at_cursor();
    assert!(editor.copied_stat.is_none());
    assert_eq!(editor.copied_tile, Tile::default());
}

// Reference `EditorEditStatText` only detaches stats that share the edited
// stat's data (`SRC/EDITOR.PAS:352-394`; `GAME.PAS:152-214` shared `DataLen`).
#[test]
fn editing_stat_text_leaves_unrelated_shared_dependents() {
    let mut editor = editor_with_board();
    let mut source = template();
    source.data = b"old\r".to_vec();
    editor.board_mut().stats.push(source);
    let mut other_source = template();
    other_source.data = b"other\r".to_vec();
    editor.board_mut().stats.push(other_source);
    let mut dependent = template();
    dependent.data = b"other\r".to_vec();
    dependent.shared_from = Some(2);
    editor.board_mut().stats.push(dependent);

    editor.edit_stat_text(1, b"new\r".to_vec());
    assert_eq!(editor.board().stats[3].shared_from, Some(2));
    assert_eq!(editor.board().stats[3].data, b"other\r");
}

// Reference `AddStat` captures `Under`, composes a placeable-on-top color from
// `(color and $0F) + (under.color and $70)`, and leaves a normal tile's color
// unchanged (`SRC/GAME.PAS:898-925`).
#[test]
fn add_stat_captures_under_and_composes_colors() {
    let mut board = board_create();
    board.tiles[5][5] = Tile {
        element: crate::engine::E_WATER,
        color: 0x30,
    };
    let template = template();
    let id = add_stat(
        &mut board,
        6,
        6,
        crate::engine::E_OBJECT,
        0x1F,
        3,
        &template,
    )
    .unwrap();
    assert_eq!(
        board.stats[id].under,
        Tile {
            element: crate::engine::E_WATER,
            color: 0x30,
        }
    );
    assert_eq!(
        board.tiles[5][5],
        Tile {
            element: crate::engine::E_OBJECT,
            color: 0x3F,
        }
    );

    board.tiles[5][6] = Tile {
        element: E_NORMAL,
        color: 0x4E,
    };
    let id = add_stat(
        &mut board,
        7,
        6,
        crate::engine::E_OBJECT,
        0x1F,
        3,
        &template,
    )
    .unwrap();
    assert_eq!(
        board.stats[id].under,
        Tile {
            element: E_NORMAL,
            color: 0x4E,
        }
    );
    assert_eq!(
        board.tiles[5][6],
        Tile {
            element: crate::engine::E_OBJECT,
            color: 0x1F,
        }
    );
}

// Reference `AddStat` indexes `Board.Tiles[tx][ty]` without a bounds check
// (`SRC/GAME.PAS:898-925`); the port refuses out-of-grid coordinates instead of
// panicking.
#[test]
fn add_stat_refuses_out_of_bounds() {
    let mut board = board_create();
    let template = template();
    for (x, y) in [(0, 1), (61, 1), (1, 0), (1, 26)] {
        assert!(
            add_stat(
                &mut board,
                x,
                y,
                crate::engine::E_OBJECT,
                0x0F,
                3,
                &template
            )
            .is_none()
        );
    }
    assert!(
        add_stat(
            &mut board,
            1,
            1,
            crate::engine::E_OBJECT,
            0x0F,
            3,
            &template
        )
        .is_some()
    );
}

// Reference `AddStat` appends while `Board.StatCount < MAX_STAT`
// (`SRC/GAME.PAS:898-925`); `MAX_STAT` is the maximum stat index, so a board
// with `MAX_STAT` records (stat 0 plus 149 others) still accepts one more.
#[test]
fn add_stat_accepts_the_last_stat_slot() {
    let mut board = board_create();
    while board.stats.len() < MAX_STAT {
        board.stats.push(template());
    }
    assert_eq!(board.stats.len(), MAX_STAT);

    assert!(
        add_stat(
            &mut board,
            5,
            5,
            crate::engine::E_OBJECT,
            0x0F,
            3,
            &template()
        )
        .is_some()
    );
    assert_eq!(board.stats.len(), MAX_STAT + 1);
    assert!(
        add_stat(
            &mut board,
            6,
            6,
            crate::engine::E_OBJECT,
            0x0F,
            3,
            &template()
        )
        .is_none()
    );
}

// Reference `MoveStat` refuses an out-of-range stat id and coordinates outside
// the board (`SRC/GAME.PAS:1006-1053`).
#[test]
fn move_stat_refuses_invalid_inputs() {
    let mut board = board_create();
    assert!(!move_stat(&mut board, 1, 5, 5));
    assert!(!move_stat(&mut board, 0, 0, 5));
    assert!(!move_stat(&mut board, 0, 5, 0));
    assert!(!move_stat(&mut board, 0, 61, 5));
    assert!(!move_stat(&mut board, 0, 5, 26));

    board.stats[0].x = 0;
    assert!(!move_stat(&mut board, 0, 5, 5));
}

// Reference `MoveStat` keeps the low nibble of the old color when the target is
// empty (`SRC/GAME.PAS:1021-1022`).
#[test]
fn move_stat_strips_the_background_on_an_empty_target() {
    let mut board = board_create();
    let mut stat = template();
    stat.x = 5;
    stat.y = 5;
    stat.under = Tile::default();
    board.stats.push(stat);
    board.tiles[4][4] = Tile {
        element: crate::engine::E_OBJECT,
        color: 0x4F,
    };
    board.tiles[4][5] = Tile {
        element: E_EMPTY,
        color: 0x40,
    };

    assert!(move_stat(&mut board, 1, 6, 5));
    assert_eq!(
        board.tiles[4][5],
        Tile {
            element: crate::engine::E_OBJECT,
            color: 0x0F,
        }
    );
    assert_eq!(board.tiles[4][4], Tile::default());
    assert_eq!(
        board.stats[1].under,
        Tile {
            element: E_EMPTY,
            color: 0x40,
        }
    );
}

// Reference `MoveStat` merges the target's background when it is not empty
// (`SRC/GAME.PAS:1023-1024`).
#[test]
fn move_stat_merges_the_background_on_a_non_empty_target() {
    let mut board = board_create();
    let mut stat = template();
    stat.x = 5;
    stat.y = 5;
    stat.under = Tile::default();
    board.stats.push(stat);
    board.tiles[4][4] = Tile {
        element: crate::engine::E_OBJECT,
        color: 0x4F,
    };
    board.tiles[4][5] = Tile {
        element: E_NORMAL,
        color: 0x40,
    };

    assert!(move_stat(&mut board, 1, 6, 5));
    assert_eq!(
        board.tiles[4][5],
        Tile {
            element: crate::engine::E_OBJECT,
            color: 0x4F,
        }
    );
}

// Reference `BoardPrepareTileForPlacement` removes a non-player stat and
// restores its `Under` tile (`SRC/GAME.PAS:986-1004`, `927-969`).
#[test]
fn board_prepare_removes_a_non_player_stat() {
    let mut board = board_create();
    let mut stat = template();
    stat.x = 5;
    stat.y = 5;
    let id = add_stat(&mut board, 5, 5, crate::engine::E_OBJECT, 0x0F, 3, &stat).unwrap();
    board.stats[id].under = Tile {
        element: E_NORMAL,
        color: 0x4E,
    };

    assert!(board_prepare_tile_for_placement(&mut board, 5, 5));
    assert_eq!(board.stats.len(), 1);
    assert_eq!(
        board.tiles[4][4],
        Tile {
            element: E_NORMAL,
            color: 0x4E,
        }
    );
}

// Reference `BoardPrepareTileForPlacement` clears only non-placeable-on-top
// elements and leaves the color (`SRC/GAME.PAS:995-998`).
#[test]
fn board_prepare_clears_only_non_top_tiles() {
    let mut board = board_create();
    board.tiles[4][4] = Tile {
        element: E_NORMAL,
        color: 0x4E,
    };
    assert!(board_prepare_tile_for_placement(&mut board, 5, 5));
    assert_eq!(
        board.tiles[4][4],
        Tile {
            element: E_EMPTY,
            color: 0x4E,
        }
    );

    board.tiles[4][4] = Tile {
        element: crate::engine::E_WATER,
        color: 0x30,
    };
    assert!(board_prepare_tile_for_placement(&mut board, 5, 5));
    assert_eq!(
        board.tiles[4][4],
        Tile {
            element: crate::engine::E_WATER,
            color: 0x30,
        }
    );
}

// Reference `GetStatIdAt` returns the first stat at the coordinates, including
// stat 0 (`SRC/GAME.PAS:971-984`).
#[test]
fn get_stat_id_at_returns_the_first_match() {
    let mut board = board_create();
    assert_eq!(get_stat_id_at(&board, 30, 12), Some(0));
    assert_eq!(get_stat_id_at(&board, 1, 1), None);

    let mut first = template();
    first.x = 5;
    first.y = 5;
    board.stats.push(first);
    let mut second = template();
    second.x = 5;
    second.y = 5;
    board.stats.push(second);
    assert_eq!(get_stat_id_at(&board, 5, 5), Some(1));
}

// Reference `WorldGetFlagPosition` keeps the last matching slot, so
// `WorldClearFlag` clears the later duplicate (`SRC/OOP.PAS:303-332`).
#[test]
fn flag_lookup_returns_the_last_matching_slot() {
    let mut editor = editor_with_board();
    editor.world.info.flags[0] = PascalString::new("DUP");
    editor.world.info.flags[3] = PascalString::new("DUP");
    assert!(editor.flag_set("DUP"));

    editor.clear_flag("DUP");
    assert_eq!(editor.world.info.flags[0].as_bytes(), b"DUP");
    assert_eq!(editor.world.info.flags[3].as_bytes(), b"");
}

// Reference `WorldSetFlag` fills the first empty slot and does nothing when the
// flag already exists (`SRC/OOP.PAS:314-324`).
#[test]
fn set_flag_fills_the_first_empty_slot() {
    let mut editor = editor_with_board();
    editor.world.info.flags[0] = PascalString::new("A");
    editor.set_flag("B");
    assert_eq!(editor.world.info.flags[1].as_bytes(), b"B");

    editor.set_flag("A");
    assert_eq!(
        editor
            .world
            .info
            .flags
            .iter()
            .filter(|flag| flag.as_bytes() == b"A")
            .count(),
        1
    );
}

// Reference `EditorLoop`'s Tab and F4 branches toggle drawing and text modes
// (`SRC/EDITOR.PAS:802-807`, `890-895`).
#[test]
fn mode_toggles_follow_the_reference() {
    let mut editor = Editor::new_world();
    assert_eq!(editor.draw_mode, DrawMode::DrawingOff);
    editor.toggle_draw_mode();
    assert_eq!(editor.draw_mode, DrawMode::DrawingOn);
    editor.toggle_draw_mode();
    assert_eq!(editor.draw_mode, DrawMode::DrawingOff);

    editor.draw_mode = DrawMode::TextEntry;
    editor.toggle_draw_mode();
    assert_eq!(editor.draw_mode, DrawMode::DrawingOff);

    editor.toggle_text_mode();
    assert_eq!(editor.draw_mode, DrawMode::TextEntry);
    editor.toggle_text_mode();
    assert_eq!(editor.draw_mode, DrawMode::DrawingOff);
}

// The reference board is 60x25 inside the 80x25 screen; `in_bounds` rejects the
// row/column zero border and anything past `BOARD_WIDTH`/`BOARD_HEIGHT`
// (`SRC/GAMEVARS.PAS:36-37`, `EDITOR.PAS:697-708`).
#[test]
fn in_bounds_matches_the_board_limits() {
    assert!(in_bounds(1, 1));
    assert!(in_bounds(BOARD_WIDTH as i16, BOARD_HEIGHT as i16));
    assert!(!in_bounds(0, 1));
    assert!(!in_bounds(BOARD_WIDTH as i16 + 1, 1));
    assert!(!in_bounds(1, 0));
    assert!(!in_bounds(1, BOARD_HEIGHT as i16 + 1));
}

// Reference `EditorLoop` starts on `World.Info.CurrentBoard` after clamping it
// to a valid board (`SRC/EDITOR.PAS:638-639`).
#[test]
fn board_index_clamps_the_stored_current_board() {
    let mut world = world_create();
    world.boards.push(board_create());
    world.info.current_board = 999;
    assert_eq!(Editor::from_world(world, None).board_index, 1);

    let mut world = world_create();
    world.info.current_board = -5;
    assert_eq!(Editor::from_world(world, None).board_index, 0);

    let mut world = world_create();
    world.boards.clear();
    world.info.current_board = 5;
    assert_eq!(Editor::from_world(world, None).board_index, 0);
}

// Reference: `EditorLoop` runs `BoardChange(World.Info.CurrentBoard)` on entry
// when the live world is not on board 0 (`SRC/EDITOR.PAS:638-639`), and
// `BoardChange` writes `E_PLAYER`/`$1F` into the tile at stat 0 on the board
// being left (`SRC/GAME.PAS:270-276`, `SRC/ELEMENTS.PAS:1578-1579`).
#[test]
fn entering_the_editor_stamps_the_player_tile_when_current_board_is_not_zero() {
    let mut world = world_create();
    world.boards.push(board_create());
    world.boards[1].name = PascalString::new("Second");
    world.info.current_board = 1;
    let (x, y) = {
        let stat = &world.boards[1].stats[0];
        (stat.x, stat.y)
    };
    world.boards[1].tiles[(y - 1) as usize][(x - 1) as usize] = Tile {
        element: E_EMPTY,
        color: 0x0E,
    };

    let editor = Editor::from_world(world, None);

    assert_eq!(editor.board_index, 1);
    assert_eq!(
        editor.board().tiles[(y - 1) as usize][(x - 1) as usize],
        Tile {
            element: E_PLAYER,
            color: 0x1F,
        },
        "DOS stamps the player tile on the live board before entering the editor"
    );
}

// Reference `EditorAppendBoard` appends only while `BoardCount < MAX_BOARD`
// (`SRC/EDITOR.PAS:51-69`); `MAX_BOARD` is the maximum board index.
#[test]
fn append_board_stops_at_the_board_limit() {
    let mut editor = Editor::new_world();
    while editor.world.boards.len() <= MAX_BOARD {
        editor.append_board("B").unwrap();
    }
    assert_eq!(editor.world.boards.len(), MAX_BOARD + 1);
    assert!(matches!(
        editor.append_board("X"),
        Err(EditorError::BoardLimit)
    ));
}

// Reference `EditorSelectBoard` rejects an index past the board count
// (`SRC/EDITOR.PAS:1087-1113`).
#[test]
fn select_board_rejects_out_of_range_indices() {
    let mut editor = Editor::new_world();
    assert!(matches!(
        editor.select_board(1),
        Err(EditorError::InvalidBoardIndex(1))
    ));
    editor.append_board("B").unwrap();
    editor.select_board(0).unwrap();
    assert_eq!(editor.world.info.current_board, 0);
}

// Reference `EditorEditBoardInfo` edits neighbor slots 0..=3
// (`SRC/EDITOR.PAS:317-327`); the port rejects out-of-range slots instead of
// indexing past the array.
#[test]
fn board_neighbor_edits_reject_out_of_range_slots() {
    let mut editor = Editor::new_world();
    assert!(matches!(
        editor.set_board_neighbor(4, 1),
        Err(EditorError::InvalidBoardIndex(4))
    ));
    assert!(matches!(
        editor.set_board_neighbor_on(0, 4, 1),
        Err(EditorError::InvalidBoardIndex(4))
    ));
    assert!(matches!(
        editor.set_board_neighbor_on(5, 0, 1),
        Err(EditorError::InvalidBoardIndex(5))
    ));

    editor.set_board_neighbor(3, 2).unwrap();
    assert_eq!(editor.board().info.neighbor_boards[3], 2);
}

// Reference `EditorEditStatSettings` updates the P2 slider as
// `(P2 and $80) + promptByte` (`SRC/EDITOR.PAS:436-440`).
#[test]
fn stat_p2_slider_preserves_the_bullet_bit() {
    let mut editor = editor_with_board();
    let mut stat = template();
    stat.x = 5;
    stat.y = 5;
    editor.board_mut().stats.push(stat);
    editor.set_tile(
        5,
        5,
        Tile {
            element: crate::engine::E_OBJECT,
            color: 0x0F,
        },
    );

    editor.board_mut().stats[1].p2 = 0x00;
    editor.set_stat_p2_low(1, 0x05);
    assert_eq!(editor.board().stats[1].p2, 0x05);
    editor.set_stat_p2_low(1, 0xFF);
    assert_eq!(editor.board().stats[1].p2, 0x7F);

    editor.board_mut().stats[1].p2 = 0x80;
    editor.set_stat_p2_low(1, 0x05);
    assert_eq!(editor.board().stats[1].p2, 0x85);
    assert_eq!(editor.stat_settings(crate::engine::E_OBJECT).p2, 0x85);
}

// Reference `EditorEditStatSettings` writes the full P2 and the bullet-type bit
// as `(P2 mod $80) + (promptByte * $80)` (`SRC/EDITOR.PAS:436-456`).
#[test]
fn stat_p2_full_and_bullet_type_update_settings() {
    let mut editor = editor_with_board();
    let mut stat = template();
    stat.x = 5;
    stat.y = 5;
    editor.board_mut().stats.push(stat);
    editor.set_tile(
        5,
        5,
        Tile {
            element: crate::engine::E_OBJECT,
            color: 0x0F,
        },
    );

    editor.set_stat_p2_full(1, 0x8A);
    assert_eq!(editor.board().stats[1].p2, 0x8A);
    assert_eq!(editor.stat_settings(crate::engine::E_OBJECT).p2, 0x8A);

    editor.set_stat_bullet_type(1, true);
    assert_eq!(editor.board().stats[1].p2, 0x0A);
    assert_eq!(editor.stat_settings(crate::engine::E_OBJECT).p2, 0x0A);

    editor.set_stat_bullet_type(1, false);
    assert_eq!(editor.board().stats[1].p2, 0x8A);
}

// Reference `EditorEditStatSettings` updates P1, the direction, and the board
// selector together with the per-element editor settings
// (`SRC/EDITOR.PAS:411-424`, `458-468`, `470-492`).
#[test]
fn stat_p1_direction_and_board_update_settings() {
    let mut editor = editor_with_board();
    let mut stat = template();
    stat.x = 5;
    stat.y = 5;
    editor.board_mut().stats.push(stat);
    editor.set_tile(
        5,
        5,
        Tile {
            element: crate::engine::E_OBJECT,
            color: 0x0F,
        },
    );

    editor.set_stat_p1(1, 7);
    assert_eq!(editor.board().stats[1].p1, 7);
    assert_eq!(editor.stat_settings(crate::engine::E_OBJECT).p1, 7);

    editor.set_stat_direction(1, 1, -1);
    assert_eq!(
        (
            editor.board().stats[1].step_x,
            editor.board().stats[1].step_y
        ),
        (1, -1)
    );
    let setting = editor.stat_settings(crate::engine::E_OBJECT);
    assert_eq!((setting.step_x, setting.step_y), (1, -1));

    editor.set_stat_board(1, 4);
    assert_eq!(editor.board().stats[1].p3, 4);
    assert_eq!(editor.stat_settings(crate::engine::E_OBJECT).p3, 4);

    editor.was_modified = false;
    editor.set_stat_p1(99, 9);
    assert!(!editor.was_modified);
}

// Reference `EditorEditStatSettings` reads the element from
// `Board.Tiles[X][Y]` and mirrors P3 into the editor settings
// (`SRC/EDITOR.PAS:470-492`).
#[test]
fn set_stat_board_on_uses_the_stat_tile_element() {
    let mut editor = editor_with_board();
    let mut stat = template();
    stat.x = 5;
    stat.y = 5;
    editor.board_mut().stats.push(stat);
    editor.set_tile(
        5,
        5,
        Tile {
            element: crate::engine::E_OBJECT,
            color: 0x0F,
        },
    );
    editor.set_tile(
        5,
        6,
        Tile {
            element: crate::engine::E_BEAR,
            color: 0x0F,
        },
    );

    editor.set_stat_board_on(0, 1, 4);
    assert_eq!(editor.board().stats[1].p3, 4);
    assert_eq!(editor.stat_settings(crate::engine::E_OBJECT).p3, 4);
    assert_eq!(editor.stat_settings(crate::engine::E_BEAR).p3, 0);
}

// Reference stats live at valid board coordinates
// (`SRC/GAME.PAS:1006-1053`); the port skips a stat with off-board X/Y instead
// of indexing `Tiles[(x - 1)][(y - 1)]` out of range.
#[test]
fn set_stat_board_on_skips_invalid_stat_coordinates() {
    let mut editor = editor_with_board();
    for (x, y) in [(0u8, 5u8), (61, 5), (5, 0), (5, 26)] {
        let mut stat = template();
        stat.x = x;
        stat.y = y;
        editor.board_mut().stats.push(stat);
        let id = editor.board().stats.len() - 1;
        editor.set_stat_board_on(0, id, 4);
        assert_eq!(editor.board().stats[id].p3, 0);
    }
}

// The port accepts stats on the four board edges; the reference indexes
// `Tiles[X][Y]` for valid 1..=60/1..=25 coordinates (`SRC/EDITOR.PAS:470-492`).
#[test]
fn set_stat_board_on_accepts_board_edges() {
    for (x, y) in [(1u8, 1u8), (60, 25), (1, 25), (60, 1)] {
        let mut editor = editor_with_board();
        let mut stat = template();
        stat.x = x;
        stat.y = y;
        editor.board_mut().stats.push(stat);
        editor.set_tile(
            x as i16,
            y as i16,
            Tile {
                element: crate::engine::E_OBJECT,
                color: 0x0F,
            },
        );
        editor.set_stat_board_on(0, 1, 4);
        assert_eq!(editor.board().stats[1].p3, 4);
        assert_eq!(editor.stat_settings(crate::engine::E_OBJECT).p3, 4);
    }
}

// Reference `EditorPrepareModifyTile` sets `wasModified` before asking
// `BoardPrepareTileForPlacement`, so even a refused player tile marks the world
// modified (`SRC/EDITOR.PAS:210-215`).
#[test]
fn prepare_modify_tile_marks_modified_on_refusal() {
    let mut editor = editor_with_board();
    editor.was_modified = false;
    assert!(!editor.prepare_modify_tile(30, 12));
    assert!(editor.was_modified);
}

// Reference `GameDebugPrompt`'s `ZAP` clears the four orthogonal neighbors of
// stat 0 (`SRC/GAME.PAS:1397-1403`).
#[test]
fn debug_zap_clears_all_four_neighbors() {
    let mut editor = editor_with_board();
    let template = template();
    for (x, y) in [(30, 11), (30, 13), (29, 12), (31, 12)] {
        editor.set_tile(
            x,
            y,
            Tile {
                element: E_NORMAL,
                color: 0x0E,
            },
        );
        add_stat(
            editor.board_mut(),
            x,
            y,
            crate::engine::E_OBJECT,
            0x0F,
            3,
            &template,
        )
        .unwrap();
    }
    assert_eq!(editor.board().stats.len(), 5);

    editor.debug_command("ZAP");
    for (x, y) in [(30, 11), (30, 13), (29, 12), (31, 12)] {
        assert_eq!(editor.tile(x, y).map(|tile| tile.element), Some(E_EMPTY));
        assert!(get_stat_id_at(editor.board(), x, y).is_none());
    }
    assert_eq!(editor.board().stats.len(), 1);
}

// Reference `GameDebugPrompt` indexes the neighbors of stat 0 without a bounds
// check (`SRC/GAME.PAS:1397-1403`); the port skips off-board neighbors.
#[test]
fn debug_zap_at_the_board_edge_does_not_panic() {
    let mut editor = editor_with_board();
    editor.board_mut().stats[0].x = 1;
    editor.board_mut().stats[0].y = 1;
    editor.debug_command("ZAP");
    assert_eq!(editor.board().stats.len(), 1);
}

// `EditorFloodFill` calls `EditorPlaceTile` for every
// filled cell (`SRC/EDITOR.PAS:588-618`); with a copied stat, `EditorPlaceTile`
// calls `AddStat` (`:233-235`), so every filled cell receives a copy up to the
// `MAX_STAT` guard. This is deterministic, not a reference hang.
#[test]
fn flood_fill_places_the_copied_stat_on_every_filled_cell() {
    let mut editor = Editor::new_world();
    editor.clear_board();
    {
        let board = editor.board_mut();
        for row in board.tiles.iter_mut() {
            for tile in row.iter_mut() {
                *tile = Tile {
                    element: crate::engine::E_SOLID,
                    color: 0x0F,
                };
            }
        }
        // A 2x2 pocket of `E_EMPTY`; flood fill cannot leave it.
        for (x, y) in [(5, 5), (6, 5), (5, 6), (6, 6)] {
            board.tiles[(y - 1) as usize][(x - 1) as usize] = Tile::default();
        }
    }
    // Move off the player (a new board's stat 0 starts at 30,12) and put a
    // stat on the cursor tile. The reference's copied-stat branch prepares
    // `cursorX/cursorY` for every filled cell (`SRC/EDITOR.PAS:217-222`,
    // `233-235`), so the fill removes this one instead of preparing the cell
    // it is filling.
    editor.cursor_x = 40;
    editor.cursor_y = 12;
    let mut on_cursor = stat_template_default();
    on_cursor.x = 40;
    on_cursor.y = 12;
    add_stat(
        editor.board_mut(),
        40,
        12,
        crate::engine::E_OBJECT,
        0x0F,
        1,
        &on_cursor,
    );

    editor.copied_tile = Tile {
        element: crate::engine::E_PASSAGE,
        color: 0x0F,
    };
    editor.copied_stat = Some(stat_template_default());
    editor.pattern = 7; // Beyond `EDITOR_PATTERN_COUNT`: use the copied stat.
    let before = editor.board().stats.len();

    editor.flood_fill(5, 5);

    // The reference's byte queue enqueues `(6,6)` from both `(5,6)` and
    // `(6,5)` and processes it twice, so five `AddStat` calls cover the four
    // cells; the cursor stat is removed once.
    assert_eq!(
        editor.board().stats.len(),
        before + 4,
        "four filled cells, one visited twice, minus the removed cursor stat"
    );
    assert_eq!(
        editor
            .board()
            .stats
            .iter()
            .filter(|stat| (stat.x, stat.y) == (6, 6))
            .count(),
        2,
        "the reference visits the doubly queued cell twice"
    );
    assert!(
        !editor
            .board()
            .stats
            .iter()
            .any(|stat| (stat.x, stat.y) == (40, 12)),
        "the reference prepares the cursor tile, not the filled cell"
    );
    for (x, y) in [(5, 5), (6, 5), (5, 6), (6, 6)] {
        assert_eq!(
            editor.board().tiles[(y - 1) as usize][(x - 1) as usize].element,
            crate::engine::E_PASSAGE
        );
    }
}

// With the cursor on the player, `EditorPrepareModifyStatAtCursor` returns
// false (`SRC/GAME.PAS:1006-1013`), so a copied-stat flood fill places nothing.
#[test]
fn flood_fill_with_the_cursor_on_the_player_places_nothing() {
    let mut editor = Editor::new_world();
    editor.clear_board();
    {
        let board = editor.board_mut();
        for row in board.tiles.iter_mut() {
            for tile in row.iter_mut() {
                *tile = Tile::default();
            }
        }
    }
    editor.copied_tile = Tile {
        element: crate::engine::E_PASSAGE,
        color: 0x0F,
    };
    editor.copied_stat = Some(stat_template_default());
    editor.pattern = 7;
    let before = editor.board().stats.len();

    editor.flood_fill(5, 5);

    assert_eq!(editor.board().stats.len(), before);
    assert_eq!(editor.board().tiles[4][4].element, crate::engine::E_EMPTY);
}

// Reference `EditorEditHelpFile` (`SRC/EDITOR.PAS:1021-1037`) treats a missing
// file as empty; any other I/O error is surfaced. The port's `read_help_file`
// maps only `NotFound` to an empty file.
#[test]
fn read_help_file_reports_non_not_found_errors() {
    let directory =
        std::env::temp_dir().join(format!("zzt-port-editor-help-{}-dir", std::process::id()));
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).unwrap();
    fs::create_dir_all(directory.join("DIR.HLP")).unwrap();

    let mut editor = Editor::new_world();
    editor.path = Some(directory.join("WORLD.ZZT"));
    editor.working_directory = Some(directory.clone());
    assert!(matches!(
        editor.read_help_file("DIR"),
        Err(EditorError::Io(_))
    ));

    let _ = fs::remove_dir_all(&directory);
}

// Reference `EditorLoop`'s initial refusal checks `IsSave` before the `SECRET`
// flag (`SRC/EDITOR.PAS:621-624`).
#[test]
fn cannot_edit_reason_prefers_a_saved_game() {
    let mut world = world_create();
    world.info.is_save = true;
    world.info.flags[0] = PascalString::new("SECRET");
    assert!(matches!(
        cannot_edit_reason(&world),
        Some(EditorError::SavedGame)
    ));
}
