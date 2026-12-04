// Reference-cited tests for the bullet REAL GAP groups in
// `docs/spec/mutation-triage.md`. Expectations come from `ElementBulletTick`
// at `reference/reconstruction-of-zzt/SRC/ELEMENTS.PAS:319-387`, registered at
// `SRC/ELEMENTS.PAS:1642-1648`.

use zzt_port::engine::{
    E_BEAR, E_BULLET, E_EMPTY, E_LION, E_OBJECT, E_PLAYER, E_RICOCHET, E_SCROLL, E_SOLID, Engine,
};

mod common;
use common::{add_stat, board_with_player, set_tile, stat, world_info_with};

// Reference: a head-on `E_RICOCHET` flips both step components
// (`StepX := -StepX; StepY := -StepY`, SRC/ELEMENTS.PAS:340-345) and retries the
// move. A downward bullet therefore reverses to `(0, -1)` and lands one row
// above its old position.
#[test]
fn bullet_vertical_head_on_ricochet_reverses_its_step() {
    let mut board = board_with_player(1, 1);
    let mut bullet = stat(5, 5, 1, 0, 100);
    bullet.step_y = 1;
    add_stat(&mut board, 5, 5, E_BULLET, bullet);
    set_tile(&mut board, 5, 6, E_RICOCHET, 0x0A);
    let mut engine = Engine::from_board(board, common::world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 5);
    assert_eq!(engine.object(1).unwrap().y, 4);
    assert_eq!(engine.tile(5, 4).unwrap().element, E_BULLET);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(5, 6).unwrap().element, E_RICOCHET);
}

// Reference: the first perpendicular probe is
// `Board.Tiles[X + StepY][Y + StepX]` (SRC/ELEMENTS.PAS:360). For a downward
// bullet that is the tile to its right; the matched branch rotates with
// `ix := StepX; StepX := -StepY; StepY := -ix` (`:361-363`), producing
// `(-1, 0)` and moving the bullet left.
#[test]
fn bullet_vertical_bullet_turns_left_off_a_right_ricochet() {
    let mut board = board_with_player(1, 1);
    let mut bullet = stat(5, 5, 1, 0, 100);
    bullet.step_y = 1;
    add_stat(&mut board, 5, 5, E_BULLET, bullet);
    set_tile(&mut board, 5, 6, E_SOLID, 0x07);
    set_tile(&mut board, 6, 5, E_RICOCHET, 0x0A);
    let mut engine = Engine::from_board(board, common::world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 4);
    assert_eq!(engine.object(1).unwrap().y, 5);
    assert_eq!(engine.tile(4, 5).unwrap().element, E_BULLET);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_RICOCHET);
}

// Reference: the second perpendicular probe is
// `Board.Tiles[X - StepY][Y - StepX]` (SRC/ELEMENTS.PAS:370). For a downward
// bullet that is the tile to its left; the matched branch rotates with
// `ix := StepX; StepX := StepY; StepY := ix` (`:371-373`), producing
// `(1, 0)` and moving the bullet right.
#[test]
fn bullet_vertical_bullet_turns_right_off_a_left_ricochet() {
    let mut board = board_with_player(1, 1);
    let mut bullet = stat(5, 5, 1, 0, 100);
    bullet.step_y = 1;
    add_stat(&mut board, 5, 5, E_BULLET, bullet);
    set_tile(&mut board, 5, 6, E_SOLID, 0x07);
    set_tile(&mut board, 4, 5, E_RICOCHET, 0x0A);
    let mut engine = Engine::from_board(board, common::world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.object(1).unwrap().x, 6);
    assert_eq!(engine.object(1).unwrap().y, 5);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_BULLET);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(4, 5).unwrap().element, E_RICOCHET);
}

// Reference: a bullet that stops on `E_OBJECT` is removed and
// `OopSend(-iStat, 'SHOT', false)` runs (SRC/ELEMENTS.PAS:380-385). The target
// program stays silent without the send because its sequential path hits
// `#END`; only the `:SHOT` label sets `HIT`. The bullet is appended after the
// object here, so the object's stat id does not shift when the bullet is
// removed.
#[test]
fn bullet_shot_delivers_shot_to_an_object() {
    let mut board = board_with_player(1, 1);
    let mut object = stat(5, 5, 3, 2, 0);
    object.data = b"@Target\r#END\r:SHOT\r#SET HIT\r#END\r".to_vec();
    add_stat(&mut board, 5, 5, E_OBJECT, object);
    let mut bullet = stat(6, 5, 1, 0, 100);
    bullet.step_x = -1;
    add_stat(&mut board, 6, 5, E_BULLET, bullet);
    let mut engine = Engine::from_board(board, common::world_info());

    engine.tick_stat(2).unwrap();
    // `ElementBulletTick` removes the bullet before `OopSend`; the object keeps
    // stat 1 because the bullet was appended after it (`SRC/ELEMENTS.PAS:380-385`).
    engine.tick_stat(1).unwrap();

    assert!(engine.flag_set("HIT"));
}

// Reference: `RemoveStat(statId)` shifts the stat array immediately
// (SRC/GAME.PAS:927-969), so `GetStatIdAt(ix, iy)` returns the object's new
// index and `OopSend(-iStat, 'SHOT', false)` sets that stat's `DataPos`
// (SRC/ELEMENTS.PAS:380-385, SRC/OOP.PAS:507-513). The target program stays
// silent without the send because its sequential path hits `#END`.
#[test]
fn bullet_shot_delivers_shot_to_a_later_object() {
    let mut board = board_with_player(1, 1);
    let mut bullet = stat(5, 5, 1, 0, 100);
    bullet.step_x = 1;
    add_stat(&mut board, 5, 5, E_BULLET, bullet);
    let mut object = stat(6, 5, 3, 2, 0);
    object.data = b"@Target\r#END\r:SHOT\r#SET HIT\r#END\r".to_vec();
    add_stat(&mut board, 6, 5, E_OBJECT, object);
    let mut engine = Engine::from_board(board, common::world_info());

    engine.tick_stat(1).unwrap();
    // The bullet is removed first, so the object shifts from stat 2 into slot 1
    // (`SRC/ELEMENTS.PAS:380-385`).
    engine.tick_stat(1).unwrap();

    assert!(engine.flag_set("HIT"));
}

// Reference: `BoardShoot` probes `Board.Tiles[tx + deltaX][ty + deltaY]`
// (SRC/GAME.PAS:1248-1249) and creates the bullet stat there (`:1251-1257`).
// An upward shot (`deltaY = -1`) from (5, 5) must therefore land at (5, 4);
// the `+ -> -` mutant probes `ty - deltaY` and puts it at (5, 6) instead.
#[test]
fn board_shoot_places_an_upward_bullet_above_the_shooter() {
    let mut board = board_with_player(5, 5);
    board.info.max_shots = 1;
    let mut engine = Engine::from_board(board, world_info_with("Test", 10));

    assert!(engine.shoot_player(0, -1));

    assert_eq!(engine.info().ammo, 9);
    assert_eq!(engine.tile(5, 4).unwrap().element, E_BULLET);
    assert_eq!(engine.tile(5, 6).unwrap().element, E_EMPTY);
    let bullet = engine
        .board()
        .stats
        .iter()
        .find(|s| s.p1 == 0 && s.step_y == -1)
        .expect("bullet should be created");
    assert_eq!((bullet.x, bullet.y), (5, 4));
}

// Reference: the SHOT send covers `E_SCROLL` as well as `E_OBJECT`
// (`(iElem = E_OBJECT) or (iElem = E_SCROLL)`, SRC/ELEMENTS.PAS:382). A scroll
// stat carrying a program receives the label and `OopSend` writes the matched
// label position into `DataPos` (SRC/OOP.PAS:507-513).
#[test]
fn bullet_shot_records_the_label_position_on_a_scroll() {
    let mut board = board_with_player(1, 1);
    let mut bullet = stat(5, 5, 1, 0, 100);
    bullet.step_x = 1;
    add_stat(&mut board, 5, 5, E_BULLET, bullet);
    let mut scroll = stat(6, 5, 1, 0, 0);
    scroll.data = b"@Target\r#END\r:SHOT\r#SET HIT\r#END\r".to_vec();
    add_stat(&mut board, 6, 5, E_SCROLL, scroll);
    let mut engine = Engine::from_board(board, common::world_info());

    engine.tick_stat(1).unwrap();
    // The bullet is removed first, so the scroll shifts from stat 2 into slot 1
    // (`SRC/ELEMENTS.PAS:380-385`).
    assert!(
        engine.board().stats[1].data_pos > 0,
        "OopSend must write the :SHOT label position into the scroll's DataPos"
    );
}

// Reference: `ElementPlayerTick` shoots whenever either direction component is
// non-zero (`(PlayerDirX <> 0) or (PlayerDirY <> 0)`, SRC/ELEMENTS.PAS:1357).
// The port's guard rejects only the all-zero direction, so a pure vertical shot
// must fire just like a horizontal one; the `delta_y == 0 -> !=` mutant refuses
// vertical shots and would leave the upward tile empty.
#[test]
fn player_shoot_gate_accepts_vertical_and_horizontal_directions() {
    let mut vertical_board = board_with_player(5, 5);
    vertical_board.info.max_shots = 1;
    let mut vertical = Engine::from_board(vertical_board, world_info_with("Test", 10));

    assert!(vertical.shoot_player(0, -1));
    assert_eq!(vertical.info().ammo, 9);
    assert_eq!(vertical.tile(5, 4).unwrap().element, E_BULLET);

    let mut horizontal_board = board_with_player(5, 5);
    horizontal_board.info.max_shots = 1;
    let mut horizontal = Engine::from_board(horizontal_board, world_info_with("Test", 10));

    assert!(horizontal.shoot_player(1, 0));
    assert_eq!(horizontal.info().ammo, 9);
    assert_eq!(horizontal.tile(6, 5).unwrap().element, E_BULLET);
}

// Reference: a zero direction fails the `(PlayerDirX <> 0) or (PlayerDirY <> 0)`
// gate at SRC/ELEMENTS.PAS:1357, so `BoardShoot` never runs: no bullet is
// created and no ammo is spent.
#[test]
fn player_shoot_gate_rejects_a_zero_direction() {
    let mut board = board_with_player(5, 5);
    board.info.max_shots = 1;
    let mut engine = Engine::from_board(board, world_info_with("Test", 10));
    let start_tile = engine.tile(5, 5).unwrap();

    assert!(!engine.shoot_player(0, 0));

    assert_eq!(engine.info().ammo, 10);
    assert_eq!(engine.tile(5, 5).unwrap(), start_tile);
    assert!(!engine.board().stats.iter().any(|stat| {
        engine
            .tile(stat.x as i16, stat.y as i16)
            .map(|tile| tile.element)
            == Some(E_BULLET)
    }));
}

// Reference: the `MaxShots` budget counts only stats whose tile is `E_BULLET`
// and whose `P1` equals `SHOT_SOURCE_PLAYER` (SRC/ELEMENTS.PAS:1367-1372,
// SRC/GAMEVARS.PAS:283). A non-bullet stat with `P1 = 0`, such as a lion, is not
// a bullet and must not consume the budget; the `&& -> ||` mutant counts it and
// refuses the shot.
#[test]
fn bullet_count_ignores_non_bullet_stats_with_p1_zero() {
    let mut board = board_with_player(5, 5);
    board.info.max_shots = 1;
    add_stat(&mut board, 8, 8, E_LION, stat(8, 8, 1, 0, 0));
    let mut engine = Engine::from_board(board, world_info_with("Test", 10));

    assert!(engine.shoot_player(1, 0));

    assert_eq!(engine.info().ammo, 9);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_BULLET);
}

// Reference: enemy shots use `P1 = 1` (`BoardShoot(..., 1)` at
// SRC/ELEMENTS.PAS:1998), and the player's `MaxShots` budget counts only
// `P1 = SHOT_SOURCE_PLAYER` bullets (SRC/ELEMENTS.PAS:1369-1370). An enemy
// bullet already on the board must not block the player's shot; the
// `&& -> ||` mutant counts it and refuses.
#[test]
fn bullet_count_ignores_enemy_bullets() {
    let mut board = board_with_player(5, 5);
    board.info.max_shots = 1;
    let mut enemy_bullet = stat(8, 8, 1, 1, 100);
    enemy_bullet.step_x = 1;
    add_stat(&mut board, 8, 8, E_BULLET, enemy_bullet);
    let mut engine = Engine::from_board(board, world_info_with("Test", 10));

    assert!(engine.shoot_player(1, 0));

    assert_eq!(engine.info().ammo, 9);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_BULLET);
}

// Control for the A2 fixture: without a bullet, the same bear steps left in one
// cycle. This proves the ignored A2 test fails because of the bullet removal,
// not because the bear was misconfigured.
#[test]
fn bear_fixture_steps_left_without_a_bullet() {
    let mut board = board_with_player(1, 1);
    set_tile(&mut board, 1, 1, E_PLAYER, 0x1F);
    let bear = stat(5, 5, 1, 0, 0);
    add_stat(&mut board, 5, 5, E_BEAR, bear);

    let mut engine = Engine::from_board(board, world_info_with("Test", 0));

    engine.tick().expect("bear cycle");

    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(4, 5).unwrap().element, E_BEAR);
}

// Round 0 audit A2. Reference: after `RemoveStat` the bullet tick explicitly
// runs `CurrentStatTicked := CurrentStatTicked - 1` (`SRC/ELEMENTS.PAS:380-381`)
// because `RemoveStat` only decrements when `statId < CurrentStatTicked`
// (`SRC/GAME.PAS:942-943`). The stat that shifts into the bullet's slot therefore
// ticks in the same cycle. The port's `tick_bullet` calls `remove_stat_tile`
// without the extra decrement (`src/engine/mod.rs:2772`), and the cycle loop
// resumes at `current + 1`, skipping the shifted stat.
#[test]
fn bullet_dying_on_a_wall_does_not_skip_the_next_stat() {
    let mut board = board_with_player(1, 1);
    // `board_with_player` writes the message-timer element on the player cell;
    // this fixture needs a real `E_PLAYER` tile for the bear's target check.
    set_tile(&mut board, 1, 1, E_PLAYER, 0x1F);
    let mut bullet = stat(2, 1, 1, 0, 0);
    bullet.step_x = 1;
    add_stat(&mut board, 2, 1, E_BULLET, bullet);
    set_tile(&mut board, 3, 1, E_SOLID, 0x07);
    // A bear with `P1 = 0` and the player at (1, 1) deterministically steps left
    // to (4, 5) when it ticks (`SRC/ELEMENTS.PAS:171-190`).
    let bear = stat(5, 5, 1, 0, 0);
    add_stat(&mut board, 5, 5, E_BEAR, bear);

    let mut engine = Engine::from_board(board, world_info_with("Test", 0));

    engine.tick().expect("bullet cycle");

    assert_eq!(engine.tile(3, 1).unwrap().element, E_SOLID);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(4, 5).unwrap().element, E_BEAR);
}
