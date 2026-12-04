// Reference-cited tests for the element-AI REAL GAP groups in
// `docs/spec/mutation-triage.md`. Expectations come from
// `reference/reconstruction-of-zzt/SRC`.

use zzt_port::engine::{
    E_BEAR, E_BOULDER, E_BREAKABLE, E_EMPTY, E_LION, E_PLAYER, E_PUSHER, E_SHARK, E_SLIME, E_SOLID,
    E_STAR, E_WATER, Engine, Rng,
};

mod common;
use common::{add_stat, board_with_player, set_tile, stat, world_info};

// Reference: `ElementLionTick` and `ElementSharkTick` choose the random helper
// only when `P1 < Random(10)` (`SRC/ELEMENTS.PAS:90`, `:785`); a draw exactly
// equal to `P1` takes the seek branch. `Random` is the shared Turbo Pascal LCG
// seeded by `Randomize` (`SRC/ZZT.PAS:146`). Seed 33 draws `Random(10) = 0`.
fn element_engine(element: u8, seed: u32) -> Engine {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 5, 5, element, stat(5, 5, 1, 0, 0));
    let mut engine = Engine::from_board(board, world_info());
    engine.state_mut().rng = Rng::new(seed);
    engine
}

fn stat_position(engine: &Engine) -> (u8, u8) {
    (engine.board().stats[1].x, engine.board().stats[1].y)
}

// Reference: with `P1 = 0` and `Random(10) = 0`, `P1 < Random(10)` is false, so
// `ElementLionTick` calls `CalcDirectionSeek` (`SRC/ELEMENTS.PAS:90-93`). The
// seek's `Random(2) = 0` opens the horizontal branch
// (`SRC/GAME.PAS:1289`), and `Signum(1 - 5) = -1` (`SRC/GAME.PAS:1073-1081`,
// `:1290`) steps the lion from (5, 5) to (4, 5), which is empty and walkable
// (`SRC/ELEMENTS.PAS:95-96`). The `<=` and `==` mutants instead take the random
// branch at equality and step the lion to (5, 4).
#[test]
fn lion_seek_threshold_is_strict_at_the_draw_boundary() {
    let mut engine = element_engine(E_LION, 33);

    engine.tick_stat(1).unwrap();

    assert_eq!(stat_position(&engine), (4, 5));
    assert_eq!(engine.tile(4, 5).unwrap().element, E_LION);
    assert_eq!(engine.tile(5, 4).unwrap().element, E_EMPTY);
}

// Reference: `ElementLionTick` calls `BoardAttack` only when the forward tile
// is `E_PLAYER` (`SRC/ELEMENTS.PAS:97`). `BoardAttack` removes the attacker
// (`SRC/GAME.PAS:1230`) and damages the target tile (`:1241`), and
// `DamageStat(0)` subtracts 10 health (`:1163-1170`). With `P1 = 0` and
// `Random(10) = 0` the lion seeks (`SRC/ELEMENTS.PAS:90-93`); sharing the
// player's row opens the horizontal branch (`SRC/GAME.PAS:1289`), so the
// forward tile is the player at (4, 5). The `== -> !=` mutant skips the attack
// and leaves the lion and the player's health untouched.
#[test]
fn lion_attacks_the_player_tile() {
    let mut board = board_with_player(4, 5);
    // The fixture sets a message-timer tile at the player position; replace it
    // so the lion's forward tile is `E_PLAYER` (`SRC/ELEMENTS.PAS:97`).
    set_tile(&mut board, 4, 5, E_PLAYER, 0x1F);
    add_stat(&mut board, 5, 5, E_LION, stat(5, 5, 1, 0, 0));
    let mut engine = Engine::from_board(board, world_info());
    engine.state_mut().rng = Rng::new(33);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.info().health, 90);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
}

// Reference: `ElementSharkTick` attacks only when the forward tile is
// `E_PLAYER` (`SRC/ELEMENTS.PAS:792-793`), after the `E_WATER` move test at
// `:790-791`. The shark seeks with `P1 = 0` and `Random(10) = 0`
// (`:785-788`); the player's row opens `CalcDirectionSeek`'s horizontal branch
// (`SRC/GAME.PAS:1289`), so the forward tile is the player at (4, 5).
// `BoardAttack` removes the shark and deals 10 damage (`SRC/GAME.PAS:1230`,
// `:1163-1170`). The `== -> !=` mutant skips the attack entirely.
#[test]
fn shark_attacks_the_player_tile() {
    let mut board = board_with_player(4, 5);
    // The fixture sets a message-timer tile at the player position; replace it
    // so the shark's forward tile is `E_PLAYER` (`SRC/ELEMENTS.PAS:792`).
    set_tile(&mut board, 4, 5, E_PLAYER, 0x1F);
    add_stat(&mut board, 5, 5, E_SHARK, stat(5, 5, 1, 0, 0));
    let mut engine = Engine::from_board(board, world_info());
    engine.state_mut().rng = Rng::new(33);

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.info().health, 90);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
}

// Reference: the shark uses the same strict `P1 < Random(10)` gate
// (`SRC/ELEMENTS.PAS:785`) and moves only onto `E_WATER` (`:790-791`). With
// `P1 = 0` and `Random(10) = 0`, the seek branch runs; `Random(2) = 0` yields
// `deltaX = Signum(1 - 5) = -1` (`SRC/GAME.PAS:1289-1290`), so the shark steps
// onto the water tile at (4, 5). The `<=` and `==` mutants take the random
// branch and probe (5, 4), which is empty, so the shark stays put.
#[test]
fn shark_seek_threshold_is_strict_at_the_draw_boundary() {
    let mut board = board_with_player(1, 1);
    set_tile(&mut board, 4, 5, E_WATER, 0x0F);
    add_stat(&mut board, 5, 5, E_SHARK, stat(5, 5, 1, 0, 0));
    let mut engine = Engine::from_board(board, world_info());
    engine.state_mut().rng = Rng::new(33);

    engine.tick_stat(1).unwrap();

    assert_eq!(stat_position(&engine), (4, 5));
    assert_eq!(engine.tile(4, 5).unwrap().element, E_SHARK);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
}

// Reference: `ElementLionTick` moves to `X + deltaX`, `Y + deltaY`
// (`SRC/ELEMENTS.PAS:96`). With the player and lion in the same column,
// `CalcDirectionSeek`'s `deltaX` is `Signum(5 - 5) = 0` and the vertical
// component is `Signum(1 - 5) = -1` (`SRC/GAME.PAS:1289-1293`,
// `:1073-1081`). `P1 = 0` with seed 33 draws `Random(10) = 0`, so the seek
// branch runs (`SRC/ELEMENTS.PAS:90`). The lion steps up to (5, 4). The
// `+ -> -` mutant probes `Y - deltaY = 6`, so it moves down to (5, 6).
#[test]
fn lion_seeks_and_moves_up_the_players_column() {
    let mut board = board_with_player(5, 1);
    add_stat(&mut board, 5, 5, E_LION, stat(5, 5, 2, 0, 0));
    let mut engine = Engine::from_board(board, world_info());
    engine.state_mut().rng = Rng::new(33);

    engine.tick_stat(1).unwrap();

    assert_eq!(stat_position(&engine), (5, 4));
    assert_eq!(engine.tile(5, 4).unwrap().element, E_LION);
    assert_eq!(engine.tile(5, 6).unwrap().element, E_EMPTY);
}

// Reference: `ElementBearTick` takes the vertical chase when the bear shares
// the player's column, with `deltaY := Signum(Board.Stats[0].Y - Y)`
// (`SRC/ELEMENTS.PAS:179`), and moves to `Y + deltaY` (`:189`). The bear at
// (5, 5) and the player at (5, 1) give `deltaY = -1`, so the reference moves
// the bear to (5, 4). The `+ -> -` mutant probes `Y - deltaY = 6` and moves
// the bear down to (5, 6).
#[test]
fn bear_chases_up_the_players_column() {
    let mut board = board_with_player(5, 1);
    add_stat(&mut board, 5, 5, E_BEAR, stat(5, 5, 3, 0, 0));
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(stat_position(&engine), (5, 4));
    assert_eq!(engine.tile(5, 4).unwrap().element, E_BEAR);
    assert_eq!(engine.tile(5, 6).unwrap().element, E_EMPTY);
}

// Reference: `ElementBearTick` takes the vertical chase when the bear shares
// the player's column (`SRC/ELEMENTS.PAS:178`) and sets
// `deltaY := Signum(Board.Stats[0].Y - Y)` (`:179`), then moves to
// `Y + deltaY` (`:189`). With the bear at (7, 6) and the player at (7, 2),
// `Signum(2 - 6) = -1` (`SRC/GAME.PAS:1073-1081`), so the reference moves the
// bear up to (7, 5). The `- -> +` mutant computes `Signum(2 + 6) = +1` and
// moves the bear down to (7, 7); the `- -> /` mutant computes
// `Signum(2 / 6) = 0` and leaves the bear at (7, 6).
#[test]
fn bear_vertical_chase_subtracts_the_bear_row() {
    let mut board = board_with_player(7, 2);
    add_stat(&mut board, 7, 6, E_BEAR, stat(7, 6, 3, 0, 0));
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(stat_position(&engine), (7, 5));
    assert_eq!(engine.tile(7, 5).unwrap().element, E_BEAR);
    assert_eq!(engine.tile(7, 7).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(7, 6).unwrap().element, E_EMPTY);
}

// Reference: `ElementBearTick` attacks when the forward tile is
// `(Element = E_PLAYER) or (Element = E_BREAKABLE)` (`SRC/ELEMENTS.PAS:190`).
// The bear at (5, 5) shares the player's column at (5, 4), so the vertical
// chase sets `deltaY = Signum(4 - 5) = -1` (`:178-179`) and probes (5, 4).
// `BoardAttack` removes the bear (`SRC/GAME.PAS:1230`) and `DamageStat(0)`
// subtracts 10 health (`:1163-1170`). The `|| -> &&` mutant requires the tile
// to be both a player and a breakable, so it skips the attack and leaves the
// bear and the player untouched.
#[test]
fn bear_attacks_the_player_tile() {
    let mut board = board_with_player(5, 4);
    // The fixture sets a message-timer tile at the player position; replace it
    // so the bear's forward tile is `E_PLAYER` (`SRC/ELEMENTS.PAS:190`).
    set_tile(&mut board, 5, 4, E_PLAYER, 0x1F);
    add_stat(&mut board, 5, 5, E_BEAR, stat(5, 5, 3, 0, 0));
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.info().health, 90);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(5, 4).unwrap().element, E_PLAYER);
}

// Reference: the bear's attack predicate is an `or` over `E_PLAYER` and
// `E_BREAKABLE` (`SRC/ELEMENTS.PAS:190`), so a breakable forward tile is
// attacked too. The bear at (5, 5) chases the player at (5, 1) and probes the
// breakable at (5, 4) (`:178-179`). `BoardAttack` removes the bear
// (`SRC/GAME.PAS:1230`) and `BoardDamageTile` clears the breakable (`:1241`,
// `SRC/GAME.PAS:1209-1214`). The `|| -> &&` mutant sees a breakable but not a
// player, so it skips the attack and both tiles remain.
#[test]
fn bear_attacks_a_breakable_tile() {
    let mut board = board_with_player(5, 1);
    set_tile(&mut board, 5, 4, E_BREAKABLE, 0x0F);
    add_stat(&mut board, 5, 5, E_BEAR, stat(5, 5, 3, 0, 0));
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(5, 4).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
    assert_eq!(engine.info().health, 100);
}

// Reference: `ElementSharkTick` moves onto `X + deltaX`, `Y + deltaY` only
// when that tile is `E_WATER` (`SRC/ELEMENTS.PAS:790-791`). With the player
// and shark in the same column the seek yields `(0, -1)`
// (`SRC/GAME.PAS:1289-1293`), and the water at (5, 4) is directly above the
// shark at (5, 5). `P1 = 0` with seed 33 draws `Random(10) = 0`, so the seek
// branch runs (`SRC/ELEMENTS.PAS:785`). The `+ -> -` mutant probes (5, 6),
// which is empty, so the shark stays put.
#[test]
fn shark_seeks_onto_the_water_above_the_players_column() {
    let mut board = board_with_player(5, 1);
    set_tile(&mut board, 5, 4, E_WATER, 0x0F);
    add_stat(&mut board, 5, 5, E_SHARK, stat(5, 5, 3, 0, 0));
    let mut engine = Engine::from_board(board, world_info());
    engine.state_mut().rng = Rng::new(33);

    engine.tick_stat(1).unwrap();

    assert_eq!(stat_position(&engine), (5, 4));
    assert_eq!(engine.tile(5, 4).unwrap().element, E_SHARK);
    assert_eq!(engine.tile(5, 6).unwrap().element, E_EMPTY);
}

// Reference: `ElementStarTick` seeks on even `P2` and moves to
// `X + StepX`, `Y + StepY` when that tile is walkable
// (`SRC/ELEMENTS.PAS:692-693`). `P2 = 3` decrements to 2 (even), and the
// player sharing the star's column makes the seek `(0, -1)`
// (`SRC/GAME.PAS:1289-1293`). The star at (5, 5) moves up to (5, 4). The
// `+ -> -` mutant probes (5, 6) and moves the star down.
#[test]
fn star_seeks_and_moves_up_the_players_column() {
    let mut board = board_with_player(5, 1);
    add_stat(&mut board, 5, 5, E_STAR, stat(5, 5, 1, 1, 3));
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(stat_position(&engine), (5, 4));
    assert_eq!(engine.tile(5, 4).unwrap().element, E_STAR);
    assert_eq!(engine.tile(5, 6).unwrap().element, E_EMPTY);
}

// Reference: `ElementStarTick` attacks when the forward tile is
// `(Element = E_PLAYER) or (Element = E_BREAKABLE)` (`SRC/ELEMENTS.PAS:686`).
// With `P2 = 3` the countdown reaches 2 (even) and the seek runs
// (`SRC/ELEMENTS.PAS:681-684`). The player at (5, 4) shares the star's column,
// so `CalcDirectionSeek` yields `(0, -1)` (`SRC/GAME.PAS:1289-1293`), and the
// forward tile (5, 4) is `E_PLAYER`. `BoardAttack` removes the star
// (`SRC/GAME.PAS:1230`) and `DamageStat(0)` subtracts 10 health (`:1163-1170`).
// The `|| -> &&` mutant requires the tile to be both a player and a breakable,
// so it skips the attack and leaves the star and the player's health untouched.
#[test]
fn star_attacks_the_player_tile() {
    let mut board = board_with_player(5, 4);
    // The fixture sets a message-timer tile at the player position; replace it
    // so the star's forward tile is `E_PLAYER` (`SRC/ELEMENTS.PAS:686`).
    set_tile(&mut board, 5, 4, E_PLAYER, 0x1F);
    add_stat(&mut board, 5, 5, E_STAR, stat(5, 5, 1, 1, 3));
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.info().health, 90);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(5, 4).unwrap().element, E_PLAYER);
}

// Reference: `ElementStarTick` pushes the forward tile when it is not walkable
// (`SRC/ELEMENTS.PAS:689-690`) and then moves onto it when the tile became
// walkable (`:692-693`). The star at (5, 5) seeks up the player's column at
// (5, 1) (`SRC/GAME.PAS:1289-1293`), and the boulder at (5, 4) is non-walkable
// but pushable (`SRC/ELEMENTS.PAS:1844`), so the reference pushes it to (5, 3)
// and moves the star into (5, 4). Deleting the `!` pushes only walkable tiles,
// so the mutant leaves the boulder and the star in place.
#[test]
fn star_pushes_a_non_walkable_target_and_moves_into_it() {
    let mut board = board_with_player(5, 1);
    add_stat(&mut board, 5, 5, E_STAR, stat(5, 5, 1, 1, 3));
    add_stat(&mut board, 5, 4, E_BOULDER, stat(5, 4, 0, 0, 0));
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(5, 3).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(5, 4).unwrap().element, E_STAR);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
}

// Reference: `ElementStarTick` moves onto the forward tile when it is walkable
// `or (Element = E_WATER)` (`SRC/ELEMENTS.PAS:692-693`). The star at (5, 5)
// seeks up the player's column at (5, 1) (`SRC/GAME.PAS:1289-1293`), and the
// water at (5, 4) is not walkable (`SRC/ELEMENTS.PAS:192`) but is explicitly
// accepted, so the reference moves the star onto it. The `== -> !=` mutant
// requires the tile to be anything but water, so it leaves the star at (5, 5).
#[test]
fn star_moves_onto_water() {
    let mut board = board_with_player(5, 1);
    set_tile(&mut board, 5, 4, E_WATER, 0x0F);
    add_stat(&mut board, 5, 5, E_STAR, stat(5, 5, 1, 1, 3));
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(stat_position(&engine), (5, 4));
    assert_eq!(engine.tile(5, 4).unwrap().element, E_STAR);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
}

// Reference: `ElementStarDraw` increments the star tile color and wraps to 9
// only when the result is `> 15` (`SRC/ELEMENTS.PAS:669-675`). `ElementStarTick`
// takes the odd-`P2` draw branch (`:696-697`); with `P2 = 2` the countdown
// reaches 1 (odd), so the port advances the color once. A starting color of 14
// increments to 15, which the reference keeps. The `> -> >=` mutant resets it
// to 9 at the boundary.
#[test]
fn star_draw_keeps_color_fifteen() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 5, 5, E_STAR, stat(5, 5, 1, 1, 2));
    set_tile(&mut board, 5, 5, E_STAR, 14);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(5, 5).unwrap().color, 15);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_STAR);
}

// Reference: `ElementPusherTick` pushes the tile at
// `X + StepX`, `Y + StepY` when it is not walkable
// (`SRC/ELEMENTS.PAS:1146-1147`). The pusher at (5, 5) faces up
// (`StepY = -1`), so it pushes the boulder at (5, 4) to (5, 3) and then moves
// into (5, 4) (`:1153-1154`). The `+ -> -` mutant probes (5, 6), finds it
// empty, and never pushes or moves.
#[test]
fn pusher_pushes_a_boulder_above_it() {
    let mut board = board_with_player(1, 1);
    let mut pusher = stat(5, 5, 4, 0, 0);
    pusher.step_y = -1;
    add_stat(&mut board, 5, 5, E_PUSHER, pusher);
    add_stat(&mut board, 5, 4, E_BOULDER, stat(5, 4, 0, 0, 0));
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(5, 3).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(5, 4).unwrap().element, E_PUSHER);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
}

// Reference: `ElementPusherTick` moves the pusher to
// `X + StepX`, `Y + StepY` when that tile is walkable
// (`SRC/ELEMENTS.PAS:1153-1154`). The pusher at (5, 5) faces up with the
// forward tile (5, 4) empty and a solid tile behind it at (5, 6). The
// reference moves the pusher to (5, 4). The `+ -> -` mutant checks (5, 6),
// which is solid, so the pusher stays at (5, 5).
#[test]
fn pusher_moves_up_when_the_tile_behind_is_blocked() {
    let mut board = board_with_player(1, 1);
    let mut pusher = stat(5, 5, 4, 0, 0);
    pusher.step_y = -1;
    add_stat(&mut board, 5, 5, E_PUSHER, pusher);
    set_tile(&mut board, 5, 6, E_SOLID, 0x0F);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(5, 4).unwrap().element, E_PUSHER);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(5, 6).unwrap().element, E_SOLID);
}

// Reference: after `MoveStat`, `ElementPusherTick` ticks the pusher behind the
// moved position at `X - (StepX * 2)`, `Y - (StepY * 2)`
// (`SRC/ELEMENTS.PAS:1157`), which is the old position minus one step. With a
// vertical chain facing up, the front pusher at (5, 5) moves to (5, 4) and
// ticks the rear pusher at (5, 6), which moves into (5, 5). The `behind_y`
// `- -> +` mutant probes `y + step_y` = the front pusher's new tile, so it
// ticks the front pusher again and repeats: the front walks up through (5, 3)
// and (5, 2) to (5, 1), leaving the rear pusher at (5, 6).
#[test]
fn pusher_chain_ticks_the_vertical_pusher_behind() {
    let mut board = board_with_player(1, 1);
    let mut front = stat(5, 5, 4, 0, 0);
    front.step_y = -1;
    add_stat(&mut board, 5, 5, E_PUSHER, front);
    let mut rear = stat(5, 6, 4, 0, 0);
    rear.step_y = -1;
    add_stat(&mut board, 5, 6, E_PUSHER, rear);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(5, 4).unwrap().element, E_PUSHER);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_PUSHER);
    assert_eq!(engine.tile(5, 6).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(5, 1).unwrap().element, E_EMPTY);
}

// Reference: `ElementSlimeTick` probes its neighbors in direction order 0..3
// with `startX + NeighborDeltaX[dir]` / `startY + NeighborDeltaY[dir]`
// (`SRC/ELEMENTS.PAS:741-742`), where `NeighborDeltaX = (0, 0, -1, 1)` and
// `NeighborDeltaY = (-1, 1, 0, 0)` (`SRC/GAME.PAS:97-98`). The first walkable
// neighbor receives `MoveStat` (`SRC/ELEMENTS.PAS:743-747`), later walkable
// neighbors receive `AddStat(E_SLIME)` (`:748-752`). With the up/down neighbors
// blocked and both horizontal neighbors empty, the reference walks left to
// (4, 5) and spawns the copy at (6, 5). The `x + dx -> x - dx` mutant probes the
// right tile on the left iteration, so it moves the slime to (6, 5) and spawns
// the copy at (4, 5).
#[test]
fn slime_moves_left_when_both_horizontal_neighbors_are_walkable() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 5, 5, E_SLIME, stat(5, 5, 3, 0, 0));
    set_tile(&mut board, 5, 4, E_SOLID, 0x0F);
    set_tile(&mut board, 5, 6, E_SOLID, 0x0F);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(stat_position(&engine), (4, 5));
    assert_eq!(engine.tile(4, 5).unwrap().element, E_SLIME);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_SLIME);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_BREAKABLE);
}

// Reference: the slime walks the four cardinal neighbors in the same direction
// order (`SRC/ELEMENTS.PAS:741-742`, `SRC/GAME.PAS:97-98`). With the left/right
// neighbors blocked and both vertical neighbors empty, the first walkable
// neighbor is up (direction 0), so the reference moves the slime to (5, 4) and
// spawns the copy at (5, 6) (`SRC/ELEMENTS.PAS:743-752`). The `y + dy -> y - dy`
// mutant probes the down tile first, so it moves the slime to (5, 6) and spawns
// the copy at (5, 4).
#[test]
fn slime_moves_up_when_both_vertical_neighbors_are_walkable() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 5, 5, E_SLIME, stat(5, 5, 3, 0, 0));
    set_tile(&mut board, 4, 5, E_SOLID, 0x0F);
    set_tile(&mut board, 6, 5, E_SOLID, 0x0F);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(stat_position(&engine), (5, 4));
    assert_eq!(engine.tile(5, 4).unwrap().element, E_SLIME);
    assert_eq!(engine.tile(5, 6).unwrap().element, E_SLIME);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_BREAKABLE);
}
