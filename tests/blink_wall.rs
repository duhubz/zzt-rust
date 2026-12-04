// Reference-cited tests for the blink wall REAL GAP groups in
// `docs/spec/mutation-triage.md`. Expectations come from
// `ElementBlinkWallTick` at `reference/reconstruction-of-zzt/SRC/ELEMENTS.PAS:802-876`,
// with the element metadata registered at `SRC/ELEMENTS.PAS:1815`, `:1838`,
// and `:1678` and the `Destructible` default at `:1526`.

use zzt_port::engine::{
    E_BLINK_RAY_EW, E_BLINK_RAY_NS, E_BLINK_WALL, E_EMPTY, E_GEM, E_LION, E_PLAYER, E_SOLID, Engine,
};
use zzt_port::world::Board;

mod common;
use common::{add_stat, board_with_player, set_tile, stat, tick_stat_bounded};

fn add_blink_wall(board: &mut Board, x: u8, y: u8, step_x: i16, step_y: i16, p3: u8) {
    let mut wall = stat(x, y, 1, 0, 0);
    wall.step_x = step_x;
    wall.step_y = step_y;
    wall.p3 = p3;
    add_stat(board, x, y, E_BLINK_WALL, wall);
}

// Reference: `ElementBlinkWallTick` clears a ray tile only while both
// `(Tiles[ix][iy].Element = el)` and
// `(Tiles[ix][iy].Color = Tiles[X][Y].Color)` hold
// (SRC/ELEMENTS.PAS:821-822). The solid tile shares the wall's color, so only
// the element gate keeps it from being retracted.
#[test]
fn blink_wall_retracts_only_matching_rays() {
    let mut board = board_with_player(1, 1);
    add_blink_wall(&mut board, 5, 5, 1, 0, 1);
    set_tile(&mut board, 6, 5, E_BLINK_RAY_EW, 0x0F);
    set_tile(&mut board, 7, 5, E_SOLID, 0x0F);
    let mut engine = Engine::from_board(board, common::world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(6, 5).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(7, 5).unwrap().element, E_SOLID);
}

// Reference: while retracting, `ix := ix + StepX` and `iy := iy + StepY`
// advance along the ray (SRC/ELEMENTS.PAS:826-827). An EW wall walks east past
// the first ray tile.
#[test]
fn blink_wall_retraction_advances_east() {
    let mut board = board_with_player(1, 1);
    add_blink_wall(&mut board, 5, 5, 1, 0, 1);
    set_tile(&mut board, 6, 5, E_BLINK_RAY_EW, 0x0F);
    set_tile(&mut board, 7, 5, E_BLINK_RAY_EW, 0x0F);
    let mut engine = Engine::from_board(board, common::world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(6, 5).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(7, 5).unwrap().element, E_EMPTY);
}

// Reference: the same `iy := iy + StepY` advance walks south for an NS wall
// (SRC/ELEMENTS.PAS:826-827).
#[test]
fn blink_wall_retraction_advances_south() {
    let mut board = board_with_player(1, 1);
    add_blink_wall(&mut board, 5, 5, 0, 1, 1);
    set_tile(&mut board, 5, 6, E_BLINK_RAY_NS, 0x0F);
    set_tile(&mut board, 5, 7, E_BLINK_RAY_NS, 0x0F);
    let mut engine = Engine::from_board(board, common::world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(5, 6).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(5, 7).unwrap().element, E_EMPTY);
}

// Reference: the extend gate is
// `((X + StepX) = ix) and ((Y + StepY) = iy)`, so a tick that retracted a ray
// does not also extend one (SRC/ELEMENTS.PAS:831). For an EW wall the `iy`
// coordinate still matches, so only the `and` keeps the ray retracted.
#[test]
fn blink_wall_does_not_extend_in_the_same_tick_as_a_retraction() {
    let mut board = board_with_player(1, 1);
    add_blink_wall(&mut board, 5, 5, 1, 0, 1);
    set_tile(&mut board, 6, 5, E_BLINK_RAY_EW, 0x0F);
    let mut engine = Engine::from_board(board, common::world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(6, 5).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(7, 5).unwrap().element, E_EMPTY);
}

// Reference: a destructible tile in the ray's path is damaged
// (`(Element <> E_EMPTY) and Destructible`, SRC/ELEMENTS.PAS:834). `E_GEM` is
// destructible (SRC/ELEMENTS.PAS:1678), so the cleared tile becomes a ray.
#[test]
fn blink_wall_damages_a_destructible_tile() {
    let mut board = board_with_player(1, 1);
    add_blink_wall(&mut board, 5, 5, 1, 0, 1);
    set_tile(&mut board, 6, 5, E_GEM, 0x0E);
    let mut engine = Engine::from_board(board, common::world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(6, 5).unwrap().element, E_BLINK_RAY_EW);
}

// Reference: the destructibility gate means a non-destructible tile stops the
// ray instead of being cleared (SRC/ELEMENTS.PAS:834). `E_SOLID` is not
// destructible (default at SRC/ELEMENTS.PAS:1526, metadata at :1815).
#[test]
fn blink_wall_leaves_an_indestructible_tile() {
    let mut board = board_with_player(1, 1);
    add_blink_wall(&mut board, 5, 5, 1, 0, 1);
    set_tile(&mut board, 6, 5, E_SOLID, 0x0F);
    let mut engine = Engine::from_board(board, common::world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(6, 5).unwrap().element, E_SOLID);
}

// Reference: for an EW wall (`StepX <> 0`) the player on the ray is displaced
// to `iy - 1` when that tile is empty, before the ray fills the vacated tile
// (SRC/ELEMENTS.PAS:839-843). The destructible player tile is damaged once by
// the preceding `BoardDamageTile` (:834), so health drops to 90.
#[test]
fn blink_wall_displaces_the_player_above_an_ew_ray() {
    let mut board = board_with_player(6, 5);
    // The fixture places a message-timer tile at the player position; replace
    // it so the ray reaches an `E_PLAYER` tile (SRC/ELEMENTS.PAS:837).
    set_tile(&mut board, 6, 5, E_PLAYER, 0x1F);
    add_blink_wall(&mut board, 5, 5, 1, 0, 1);
    let mut engine = Engine::from_board(board, common::world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(
        (engine.board().stats[0].x, engine.board().stats[0].y),
        (6, 4)
    );
    assert_eq!(engine.tile(6, 4).unwrap().element, E_PLAYER);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_BLINK_RAY_EW);
    assert_eq!(engine.info().health, 90);
}

// Reference: when `iy - 1` is blocked the EW wall tries `iy + 1`
// (SRC/ELEMENTS.PAS:842-843).
#[test]
fn blink_wall_displaces_the_player_below_an_ew_ray() {
    let mut board = board_with_player(6, 5);
    // The fixture places a message-timer tile at the player position; replace
    // it so the ray reaches an `E_PLAYER` tile (SRC/ELEMENTS.PAS:837).
    set_tile(&mut board, 6, 5, E_PLAYER, 0x1F);
    set_tile(&mut board, 6, 4, E_SOLID, 0x0F);
    add_blink_wall(&mut board, 5, 5, 1, 0, 1);
    let mut engine = Engine::from_board(board, common::world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(
        (engine.board().stats[0].x, engine.board().stats[0].y),
        (6, 6)
    );
    assert_eq!(engine.tile(6, 6).unwrap().element, E_PLAYER);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_BLINK_RAY_EW);
    assert_eq!(engine.info().health, 90);
}

// Reference: for an NS wall (`StepX = 0`) the player on the ray is displaced
// to `ix + 1` when the right tile is empty (SRC/ELEMENTS.PAS:844-849).
#[test]
fn blink_wall_displaces_the_player_right_of_an_ns_ray() {
    let mut board = board_with_player(5, 6);
    // The fixture places a message-timer tile at the player position; replace
    // it so the ray reaches an `E_PLAYER` tile (SRC/ELEMENTS.PAS:837).
    set_tile(&mut board, 5, 6, E_PLAYER, 0x1F);
    add_blink_wall(&mut board, 5, 5, 0, 1, 1);
    let mut engine = Engine::from_board(board, common::world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(
        (engine.board().stats[0].x, engine.board().stats[0].y),
        (6, 6)
    );
    assert_eq!(engine.tile(6, 6).unwrap().element, E_PLAYER);
    assert_eq!(engine.tile(5, 6).unwrap().element, E_BLINK_RAY_NS);
    assert_eq!(engine.info().health, 90);
}

// Reference: the NS displacement checks `ix + 1` first and only falls back to
// `ix - 1`; when the right tile is open the left tile is never consulted
// (SRC/ELEMENTS.PAS:845-848).
#[test]
fn blink_wall_displaces_the_player_right_past_a_blocked_left_tile() {
    let mut board = board_with_player(5, 6);
    // The fixture places a message-timer tile at the player position; replace
    // it so the ray reaches an `E_PLAYER` tile (SRC/ELEMENTS.PAS:837).
    set_tile(&mut board, 5, 6, E_PLAYER, 0x1F);
    set_tile(&mut board, 4, 6, E_SOLID, 0x0F);
    add_blink_wall(&mut board, 5, 5, 0, 1, 1);
    let mut engine = Engine::from_board(board, common::world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(
        (engine.board().stats[0].x, engine.board().stats[0].y),
        (6, 6)
    );
    assert_eq!(engine.tile(6, 6).unwrap().element, E_PLAYER);
    assert_eq!(engine.info().health, 90);
}

// Reference: when neither vertical neighbor of an EW ray is empty the player
// stays on the ray and is damaged until dead
// (`while World.Info.Health > 0 do DamageStat`, SRC/ELEMENTS.PAS:851-854).
// The bounded tick turns the `>=` mutant's infinite loop into a failure.
#[test]
fn blink_wall_kills_a_player_that_cannot_be_displaced() {
    let mut board = board_with_player(6, 5);
    // The fixture places a message-timer tile at the player position; replace
    // it so the ray reaches an `E_PLAYER` tile (SRC/ELEMENTS.PAS:837).
    set_tile(&mut board, 6, 5, E_PLAYER, 0x1F);
    set_tile(&mut board, 6, 4, E_SOLID, 0x0F);
    set_tile(&mut board, 6, 6, E_SOLID, 0x0F);
    add_blink_wall(&mut board, 5, 5, 1, 0, 1);
    let engine = Engine::from_board(board, common::world_info());

    let engine = tick_stat_bounded(engine, 1);

    assert_eq!(engine.info().health, 0);
}

// Reference: the boundary repeat advances with `iy := iy + StepY` after each
// tile (SRC/ELEMENTS.PAS:866-867), so a vertical ray fills to the board edge.
#[test]
fn blink_wall_fills_a_vertical_ray_to_the_board_edge() {
    let mut board = board_with_player(1, 1);
    add_blink_wall(&mut board, 5, 5, 0, 1, 1);
    let mut engine = Engine::from_board(board, common::world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(5, 6).unwrap().element, E_BLINK_RAY_NS);
    assert_eq!(engine.tile(5, 7).unwrap().element, E_BLINK_RAY_NS);
    assert_eq!(engine.tile(5, 25).unwrap().element, E_BLINK_RAY_NS);
}

// Round 1 audit BW-1. Reference: `ElementBlinkWallTick` damages a destructible
// stat in the ray (`SRC/ELEMENTS.PAS:834-835`). `RemoveStat` shifts the array,
// so a wall that was the last stat now aliases the stale record at its old
// index; the final `P3 := ...` writes that stale record (`:870`). The live
// wall's shifted record keeps the `P3 = P1 + 1` set at `:810-811` (1 here), so
// the ray retracts next tick. The port caches `stat_id` and writes
// `self.board.stats[stat_id].p3` after the removal
// (`src/engine/mod.rs:3305`), which is out of range when the wall was last.
#[test]
fn blink_wall_ray_killing_a_lower_stat_does_not_panic() {
    let mut board = board_with_player(1, 1);

    let lion = stat(12, 10, 0, 0, 0);
    set_tile(&mut board, 12, 10, E_LION, 0x0A);
    board.stats.push(lion);

    let mut wall = stat(10, 10, 1, 0, 4);
    wall.step_x = 1;
    set_tile(&mut board, 10, 10, E_BLINK_WALL, 0x0F);
    board.stats.push(wall);
    set_tile(&mut board, 13, 10, E_SOLID, 0x0F);

    let mut engine = Engine::from_board(board, common::world_info());

    engine.tick_stat(2).expect("blink wall tick");

    assert_eq!(engine.board().stats.len(), 2, "the lion is removed");
    assert_eq!(engine.tile(11, 10).unwrap().element, E_BLINK_RAY_EW);
    assert_eq!(engine.tile(12, 10).unwrap().element, E_BLINK_RAY_EW);
    assert_eq!(engine.tile(13, 10).unwrap().element, E_SOLID);
}

// DIV-179: the reference's clone-crush loop tests the real player's health
// (`SRC/ELEMENTS.PAS:851-854`), so a clone hit can hang or remove shifted
// stats. The safety fallback removes the player clone and leaves the real
// player's health untouched.
#[test]
fn blink_wall_ray_damages_the_clone_not_the_real_player() {
    let mut board = board_with_player(1, 1);
    set_tile(&mut board, 1, 1, E_PLAYER, 0x1F);
    // A player clone in the ray, boxed in so it cannot be displaced.
    board.stats.push(stat(12, 10, 1, 0, 0));
    set_tile(&mut board, 12, 10, E_PLAYER, 0x1F);
    set_tile(&mut board, 12, 9, E_SOLID, 0x0F);
    set_tile(&mut board, 12, 11, E_SOLID, 0x0F);
    set_tile(&mut board, 13, 10, E_SOLID, 0x0F);
    let mut wall = stat(10, 10, 1, 0, 4);
    wall.step_x = 1;
    set_tile(&mut board, 10, 10, E_BLINK_WALL, 0x0F);
    board.stats.push(wall);
    let mut engine = Engine::from_board(board, common::world_info());

    engine.tick_stat(2).expect("blink wall tick");

    assert_eq!(engine.board().stats.len(), 2, "the clone is removed");
    assert_eq!(engine.info().health, 100, "the real player is untouched");
    assert_eq!(engine.tile(12, 10).unwrap().element, E_BLINK_RAY_EW);
}
