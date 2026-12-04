//! Integration coverage for the in-game `?` debug prompt.
//!
//! Reference: `GameDebugPrompt` (`SRC/GAME.PAS:1354-1409`) and its `?` binding
//! in `ElementPlayerTick` (`SRC/ELEMENTS.PAS:1453-1456`).

use zzt_port::engine::{E_EMPTY, E_PLAYER, E_SOLID, Engine};
use zzt_port::world::{BOARD_HEIGHT, BOARD_WIDTH, parse_world};

mod common;
use common::{board_with_player, set_tile};

const DEMO: &[u8] = include_bytes!("fixtures/DEMO.ZZT");

// Reference: SRC/GAME.PAS:1382-1403 applies the cheat commands to the live
// world state.
#[test]
fn debug_commands_apply_cheats_and_flags_to_the_live_engine() {
    let world = parse_world(DEMO).expect("DEMO.ZZT should parse");
    let mut engine = Engine::new(&world).expect("build engine");

    let health = engine.info().health;
    let ammo = engine.info().ammo;
    let gems = engine.info().gems;
    let torches = engine.info().torches;
    engine.state_mut().info.board_time_sec = 10;

    assert_eq!(
        engine.debug_command("HEALTH").as_deref(),
        Some("Debug: HEALTH")
    );
    assert_eq!(engine.info().health, health.saturating_add(50));
    engine.debug_command("AMMO");
    engine.debug_command("KEYS");
    engine.debug_command("TORCHES");
    engine.debug_command("TIME");
    engine.debug_command("GEMS");
    assert_eq!(engine.info().ammo, ammo.saturating_add(5));
    assert_eq!(engine.info().keys, [true; 7]);
    assert_eq!(engine.info().torches, torches.saturating_add(3));
    assert_eq!(engine.info().board_time_sec, -20);
    assert_eq!(engine.info().gems, gems.saturating_add(5));

    assert_eq!(engine.debug_command("+debug").as_deref(), None);
    assert!(engine.debug_enabled());
    assert_eq!(engine.debug_command("-DEBUG").as_deref(), None);
    assert!(!engine.debug_enabled());
}

// Reference: SRC/GAME.PAS:1394-1396 sets or clears `Board.Info.IsDark` from the
// `+`/`-` prefix.
#[test]
fn debug_command_sets_and_clears_the_current_board_darkness() {
    let world = parse_world(DEMO).expect("DEMO.ZZT should parse");
    let mut engine = Engine::new(&world).expect("build engine");
    let was_dark = engine.board().info.is_dark;

    engine.debug_command("DARK");
    assert!(engine.board().info.is_dark);
    engine.debug_command("-DARK");
    assert!(!engine.board().info.is_dark);
    engine.debug_command("+DARK");
    assert!(engine.board().info.is_dark);
    engine.debug_command("-DARK");
    assert_eq!(engine.board().info.is_dark, was_dark);
}

// Reference: SRC/GAME.PAS:1397-1403 clears the four tiles around stat 0 and
// removes their stats.
#[test]
fn debug_zap_clears_the_player_neighbors_on_a_real_world() {
    let world = parse_world(DEMO).expect("DEMO.ZZT should parse");
    let mut engine = Engine::new(&world).expect("build engine");
    let (x, y) = engine.player_position();
    let neighbors = [(x, y - 1), (x, y + 1), (x - 1, y), (x + 1, y)]
        .into_iter()
        .filter(|&(tile_x, tile_y)| {
            (1..=BOARD_WIDTH as i16).contains(&tile_x)
                && (1..=BOARD_HEIGHT as i16).contains(&tile_y)
        })
        .collect::<Vec<_>>();
    assert!(!neighbors.is_empty());

    assert_eq!(engine.debug_command("ZAP").as_deref(), Some("Debug: ZAP"));
    for (tile_x, tile_y) in neighbors {
        assert_eq!(engine.tile(tile_x, tile_y).unwrap().element, E_EMPTY);
    }
    assert_eq!(engine.tile(x, y).unwrap().element, E_PLAYER);
}

// Reference: `ZAP` iterates `NeighborDeltaX/Y`
// `(0, 0, -1, 1)` / `(-1, 1, 0, 0)` and clears each cardinal neighbor
// (SRC/GAME.PAS:97-98, :1398-1401). The DEMO start sits on the top-left edge,
// so the `x - 1` and `y - 1` neighbors are out of grid and a mutant that
// duplicates the `+1` neighbor is indistinguishable there. This board places
// the player at (5, 5), where all four neighbors exist and must be cleared.
#[test]
fn debug_zap_clears_all_four_cardinal_neighbors() {
    let mut board = board_with_player(5, 5);
    set_tile(&mut board, 5, 5, E_PLAYER, 0x1F);
    let neighbors = [(5, 4), (5, 6), (4, 5), (6, 5)];
    for (tile_x, tile_y) in neighbors {
        set_tile(&mut board, tile_x, tile_y, E_SOLID, 0x0F);
    }
    let mut engine = Engine::from_board(board, common::world_info());

    assert_eq!(engine.debug_command("ZAP").as_deref(), Some("Debug: ZAP"));

    for (tile_x, tile_y) in neighbors {
        assert_eq!(
            engine
                .tile(i16::from(tile_x), i16::from(tile_y))
                .unwrap()
                .element,
            E_EMPTY,
            "neighbor ({tile_x}, {tile_y}) should be cleared"
        );
    }
    assert_eq!(engine.tile(5, 5).unwrap().element, E_PLAYER);
}
