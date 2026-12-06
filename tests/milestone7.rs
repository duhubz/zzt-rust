use zzt_port::engine::{
    E_BEAR, E_BLINK_RAY_NS, E_BLINK_WALL, E_BOARD_EDGE, E_BOMB, E_BOULDER, E_BREAKABLE, E_BULLET,
    E_CENTIPEDE_HEAD, E_CENTIPEDE_SEGMENT, E_CONVEYOR_CCW, E_CONVEYOR_CW, E_DUPLICATOR, E_EMPTY,
    E_ENERGIZER, E_GEM, E_LION, E_OBJECT, E_PASSAGE, E_PLAYER, E_PUSHER, E_RICOCHET, E_RUFFIAN,
    E_SCROLL, E_SHARK, E_SLIDER_NS, E_SLIME, E_SOLID, E_SPINNING_GUN, E_STAR, E_TIGER,
    E_TRANSPORTER, E_WATER, Engine, PlayerMove, TickInput,
};
use zzt_port::world::{
    BOARD_HEIGHT, BOARD_WIDTH, Board, BoardInfo, PascalString, Tile, World, WorldInfo,
};

mod common;
use common::{add_stat, move_player_bounded, set_tile, stat, tick_stat_bounded};

fn world_info() -> WorldInfo {
    common::world_info_with("Milestone 7", 10)
}

fn empty_board(name: &str) -> Board {
    Board {
        name: PascalString::new(name),
        tiles: [[Tile::default(); BOARD_WIDTH]; BOARD_HEIGHT],
        info: BoardInfo {
            max_shots: 0,
            is_dark: false,
            is_dark_raw: 0,
            neighbor_boards: [0; 4],
            reenter_when_zapped: false,
            reenter_when_zapped_raw: 0,
            message: PascalString::new(""),
            start_player_x: 1,
            start_player_y: 1,
            time_limit_sec: 0,
            padding: [0; 16],
        },
        stats: vec![stat(1, 1, 1, 2, 0)],
        trailing: Vec::new(),
    }
}

fn board_with_player(x: u8, y: u8) -> Board {
    let mut board = empty_board("Milestone 7");
    board.stats[0].x = x;
    board.stats[0].y = y;
    set_tile(&mut board, x, y, E_PLAYER, 0x1F);
    board
}

// Reference: SRC/ELEMENTS.PAS:165 ElementBearTick seeks the player when the
// player is within 8 - P1 rows.
#[test]
fn bear_seeks_the_player_and_steps_toward_it() {
    let mut board = board_with_player(1, 1);
    let mut bear = stat(5, 1, 3, 8, 0);
    bear.step_x = -1;
    add_stat(&mut board, 5, 1, E_BEAR, bear);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.object(1).unwrap().x, 4);
    assert_eq!(engine.object(1).unwrap().y, 1);
    assert_eq!(engine.tile(4, 1).unwrap().element, E_BEAR);
    assert_eq!(engine.tile(5, 1).unwrap().element, E_EMPTY);
}

// Reference: SRC/ELEMENTS.PAS:103 ElementTigerTick fires a bullet or star along
// the axis shared with the player.
#[test]
fn tiger_fires_a_bullet_toward_the_player() {
    let mut board = board_with_player(1, 1);
    let mut tiger = stat(3, 1, 2, 0, 0x7F);
    tiger.step_x = 0;
    add_stat(&mut board, 3, 1, E_TIGER, tiger);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    let bullet = engine
        .board()
        .stats
        .iter()
        .position(|stat| {
            engine.tile(stat.x as i16, stat.y as i16)
                == Some(Tile {
                    element: E_BULLET,
                    color: 0x0F,
                })
        })
        .expect("tiger should fire a bullet");
    assert_eq!(engine.board().stats[bullet].step_x, -1);
    assert_eq!(engine.board().stats[bullet].step_y, 0);
    assert_eq!(engine.board().stats[bullet].p1, 1);
}

// Reference: SRC/ELEMENTS.PAS:131 ElementRuffianTick re-seeks the player while
// already stepping when aligned and P1 succeeds the direction roll.
#[test]
fn ruffian_seeks_the_player_while_stepping() {
    let mut board = board_with_player(1, 1);
    let mut ruffian = stat(5, 1, 1, 9, 0);
    ruffian.step_x = 1;
    add_stat(&mut board, 5, 1, E_RUFFIAN, ruffian);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.object(1).unwrap().x, 4);
    assert_eq!(engine.object(1).unwrap().y, 1);
    assert_eq!(engine.tile(4, 1).unwrap().element, E_RUFFIAN);
    assert_eq!(engine.tile(5, 1).unwrap().element, E_EMPTY);
}

// Reference: SRC/ELEMENTS.PAS:85 ElementLionTick seeks when P1 fails the
// random-direction roll (P1 < Random(10)).
#[test]
fn lion_seeks_the_player() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 5, 1, E_LION, stat(5, 1, 2, 10, 0));
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.object(1).unwrap().x, 4);
    assert_eq!(engine.object(1).unwrap().y, 1);
    assert_eq!(engine.tile(4, 1).unwrap().element, E_LION);
}

// Reference: SRC/GAME.PAS:1224 BoardAttack and :1163 DamageStat subtract ten
// health from a non-energized player and destroy the attacker.
#[test]
fn enemy_bullet_damages_the_player() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 2, 1, E_BULLET, stat(2, 1, 1, 1, 100));
    let mut engine = Engine::from_board(board, world_info());
    engine.state_mut().board.stats[1].step_x = -1;

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.info().health, 90);
    assert_eq!(engine.tile(1, 1).unwrap().element, E_PLAYER);
    assert!(!engine.board().stats.iter().any(|s| s.x == 2 && s.y == 1));
}

// Reference: SRC/GAME.PAS:1246 BoardShoot and :1224 BoardAttack score by the
// hit element's score value and remove the monster.
#[test]
fn player_bullet_scores_and_destroys_a_monster() {
    let mut board = board_with_player(1, 1);
    board.info.max_shots = 5;
    add_stat(&mut board, 3, 1, E_BEAR, stat(3, 1, 3, 8, 0));
    let mut engine = Engine::from_board(board, world_info());

    assert!(engine.shoot_player(1, 0));
    assert_eq!(engine.info().ammo, 9);
    let bullet = engine
        .board()
        .stats
        .iter()
        .position(|stat| {
            engine.tile(stat.x as i16, stat.y as i16)
                == Some(Tile {
                    element: E_BULLET,
                    color: 0x0F,
                })
        })
        .expect("bullet should be created");
    engine.tick_stat(bullet).unwrap();

    assert_eq!(engine.info().score, 1);
    assert!(engine.object(1).is_none());
    assert_eq!(engine.tile(3, 1).unwrap().element, E_EMPTY);
}

// Reference: SRC/GAME.PAS:1246 BoardShoot and SRC/ELEMENTS.PAS:1315
// ElementPlayerTick enforce ammo and per-board MaxShots.
#[test]
fn player_shooting_respects_max_shots_and_ammo() {
    let mut board = board_with_player(1, 1);
    board.info.max_shots = 1;
    let mut engine = Engine::from_board(board, world_info());

    assert!(engine.shoot_player(1, 0));
    assert_eq!(engine.info().ammo, 9);
    assert!(!engine.shoot_player(1, 0));
    assert_eq!(engine.info().ammo, 9);

    let mut board = board_with_player(1, 1);
    board.info.max_shots = 5;
    let mut info = world_info();
    info.ammo = 0;
    let mut engine = Engine::from_board(board, info);
    assert!(!engine.shoot_player(1, 0));
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "You don't have any ammo!")
    );
}

// Reference: SRC/ELEMENTS.PAS:319 ElementBulletTick reverses a bullet's step
// when it hits a ricochet tile.
#[test]
fn bullet_ricochets_off_a_ricochet_tile() {
    let mut board = board_with_player(1, 1);
    let mut bullet = stat(5, 5, 1, 0, 100);
    bullet.step_x = 1;
    add_stat(&mut board, 5, 5, E_BULLET, bullet);
    set_tile(&mut board, 6, 5, E_RICOCHET, 0x0A);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.object(1).unwrap().x, 4);
    assert_eq!(engine.object(1).unwrap().y, 5);
    assert_eq!(engine.tile(4, 5).unwrap().element, E_BULLET);
}

// Reference: the third `ElementBulletTick` ricochet branch rotates the step
// with `ix := StepX; StepX := StepY; StepY := ix` (`SRC/ELEMENTS.PAS:370-378`).
// A bullet moving right with a ricochet above turns downward.
#[test]
fn bullet_ricochets_downward_off_a_tile_above_it() {
    let mut board = board_with_player(1, 1);
    let mut bullet = stat(5, 5, 1, 0, 100);
    bullet.step_x = 1;
    add_stat(&mut board, 5, 5, E_BULLET, bullet);
    set_tile(&mut board, 6, 5, E_SOLID, 0x07);
    set_tile(&mut board, 5, 4, E_RICOCHET, 0x0A);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.object(1).unwrap().x, 5);
    assert_eq!(engine.object(1).unwrap().y, 6);
    assert_eq!(engine.tile(5, 6).unwrap().element, E_BULLET);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
}

// Reference: the second `ElementBulletTick` ricochet branch rotates the step
// with `ix := StepX; StepX := -StepY; StepY := -ix`
// (`SRC/ELEMENTS.PAS:360-368`). A bullet moving right with a ricochet below
// turns upward.
#[test]
fn bullet_ricochets_upward_off_a_tile_below_it() {
    let mut board = board_with_player(1, 1);
    let mut bullet = stat(5, 5, 1, 0, 100);
    bullet.step_x = 1;
    add_stat(&mut board, 5, 5, E_BULLET, bullet);
    set_tile(&mut board, 6, 5, E_SOLID, 0x07);
    set_tile(&mut board, 5, 6, E_RICOCHET, 0x0A);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.object(1).unwrap().x, 5);
    assert_eq!(engine.object(1).unwrap().y, 4);
    assert_eq!(engine.tile(5, 4).unwrap().element, E_BULLET);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
}

// Reference: SRC/ELEMENTS.PAS:596 ElementTransporterMove moves a pushed tile
// through an aligned transporter and leaves the transporter in place.
#[test]
fn boulder_pushed_into_a_transporter_moves_through_it() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 2, 1, E_BOULDER, stat(2, 1, 0, 0, 0));
    let mut transporter = stat(3, 1, 2, 0, 0);
    transporter.step_x = 1;
    add_stat(&mut board, 3, 1, E_TRANSPORTER, transporter);
    let engine = Engine::from_board(board, world_info());

    let (outcome, engine) = move_player_bounded(engine, 1, 0);

    assert_eq!(outcome, PlayerMove::Moved);
    assert_eq!(engine.player_position(), (2, 1));
    assert_eq!(engine.tile(4, 1).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(3, 1).unwrap().element, E_TRANSPORTER);
}

// Reference: SRC/ELEMENTS.PAS:894 ElementPushablePush only damages targets
// whose ElementDefs entry is Destructible. E_BREAKABLE sets
// Destructible := false (SRC/ELEMENTS.PAS:1838), so a pushed boulder stays
// blocked instead of breaking the wall.
#[test]
fn boulder_pushed_into_a_breakable_wall_is_blocked() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 2, 1, E_BOULDER, stat(2, 1, 0, 0, 0));
    set_tile(&mut board, 3, 1, E_BREAKABLE, 0x07);
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Blocked);
    assert_eq!(engine.player_position(), (1, 1));
    assert_eq!(engine.tile(2, 1).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(3, 1).unwrap().element, E_BREAKABLE);
}

// Reference: SRC/ELEMENTS.PAS:1214 ElementBoardEdgeTouch enters the linked
// neighbor board when the player touches an interior E_BOARD_EDGE tile.
#[test]
fn interior_board_edge_triggers_the_neighbor_board() {
    let mut first = board_with_player(5, 5);
    set_tile(&mut first, 6, 5, E_BOARD_EDGE, 0x00);
    first.info.neighbor_boards[3] = 1;

    let mut second = empty_board("Second");
    second.stats[0].x = 30;
    second.stats[0].y = 12;
    set_tile(&mut second, 30, 12, E_PLAYER, 0x1F);
    set_tile(&mut second, 1, 5, E_EMPTY, 0x00);

    let world = World {
        info: world_info(),
        boards: vec![first, second],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).unwrap();

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().current_board, 1);
    assert_eq!(engine.player_position(), (1, 5));
    assert_eq!(engine.board().name.as_bytes(), b"Second");
}

// Reference: SRC/ELEMENTS.PAS:702 ElementEnergizerTouch clears the tile and
// grants 75 ticks of invincibility with a one-time message.
#[test]
fn touching_an_energizer_grants_invincibility() {
    let mut board = board_with_player(1, 1);
    set_tile(&mut board, 2, 1, E_ENERGIZER, 0x0F);
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().energizer_ticks, 75);
    assert_eq!(engine.player_position(), (2, 1));
    assert_eq!(engine.tile(2, 1).unwrap().element, E_PLAYER);
    assert!(
        engine
            .messages()
            .iter()
            .any(|message| message == "Energizer - You are invincible")
    );
}

// Reference: SRC/ELEMENTS.PAS:1470 ElementPlayerTick decrements EnergizerTicks
// each tick and restores the player's default color when it expires.
#[test]
fn energizer_expires_after_its_countdown() {
    let mut board = board_with_player(1, 1);
    set_tile(&mut board, 2, 1, E_ENERGIZER, 0x0F);
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().energizer_ticks, 75);
    engine.state_mut().board.tiles[0][1].color = 0x7F;
    for _ in 0..75 {
        engine.tick().unwrap();
    }
    assert_eq!(engine.info().energizer_ticks, 0);
    assert_eq!(engine.tile(2, 1).unwrap().color, 0x1F);
}

// Reference: SRC/GAME.PAS:1163-1192 DamageStat returns stat 0 to the board
// start when ReenterWhenZapped is set and the damage is non-lethal without
// writing `E_PLAYER` into the start tile (`R12-M1`); the same-tick
// `ElementPlayerTick` movement block then retries the delta via `MoveStat`
// (copying the start tile's real element, here `E_EMPTY`), and the next
// unpause move takes the raw branch (`SRC/GAME.PAS:1544-1567`).
#[test]
fn reenter_when_zapped_returns_the_player_to_start() {
    let mut board = board_with_player(1, 1);
    board.info.reenter_when_zapped = true;
    board.info.start_player_x = 5;
    board.info.start_player_y = 5;
    add_stat(&mut board, 2, 1, E_BEAR, stat(2, 1, 3, 8, 0));
    let mut engine = Engine::from_board(board, world_info());

    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.info().health, 90);
    assert_eq!(engine.player_position(), (6, 5));
    assert_eq!(engine.tile(6, 5).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
    assert_eq!(engine.tile(1, 1).unwrap().element, E_EMPTY);
    assert!(!engine.board().stats.iter().any(|s| s.x == 2 && s.y == 1));

    // First unpause move takes the raw branch and writes `E_PLAYER` at `(7, 5)`.
    assert_eq!(engine.move_player(1, 0), PlayerMove::Moved);
    assert_eq!(engine.player_position(), (7, 5));
    assert_eq!(engine.tile(7, 5).unwrap().element, E_PLAYER);
}

// Reference: SRC/ELEMENTS.PAS:447 ElementConveyorTick moves a pushable tile
// around the conveyor in its rotation direction.
#[test]
fn conveyor_clockwise_moves_a_boulder() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 5, 5, E_CONVEYOR_CW, stat(5, 5, 3, 0, 0));
    set_tile(&mut board, 5, 4, E_BOULDER, 0x0E);
    let engine = Engine::from_board(board, world_info());

    let engine = tick_stat_bounded(engine, 1);
    assert_eq!(engine.tile(6, 4).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(5, 4).unwrap().element, E_EMPTY);
}

// Reference: SRC/ELEMENTS.PAS:538 ElementConveyorCCWTick passes direction -1
// to `ElementConveyorTick`, moving a pushable tile counter-clockwise.
#[test]
fn counter_clockwise_conveyor_moves_a_boulder() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 5, 5, E_CONVEYOR_CCW, stat(5, 5, 2, 0, 0));
    set_tile(&mut board, 5, 4, E_BOULDER, 0x0E);
    let engine = Engine::from_board(board, world_info());

    let engine = tick_stat_bounded(engine, 1);
    assert_eq!(engine.tile(4, 4).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(5, 4).unwrap().element, E_EMPTY);
}

// Reference: `ElementConveyorTick` uses `ElementDefs[Element].Pushable`
// directly (`SRC/ELEMENTS.PAS:472`, `482`). Sliders have `Pushable=false`, so
// the conveyor leaves them in place instead of treating them as pushable.
#[test]
fn conveyor_does_not_move_a_slider() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 5, 5, E_CONVEYOR_CW, stat(5, 5, 3, 0, 0));
    set_tile(&mut board, 5, 4, E_SLIDER_NS, 0x0E);
    let engine = Engine::from_board(board, world_info());

    let engine = tick_stat_bounded(engine, 1);
    assert_eq!(engine.tile(5, 4).unwrap().element, E_SLIDER_NS);
    assert_eq!(engine.tile(6, 4).unwrap().element, E_EMPTY);
}

// Reference: SRC/ELEMENTS.PAS:963 ElementDuplicatorTick copies the tile in
// front of the duplicator to the tile behind it.
#[test]
fn duplicator_copies_the_tile_in_front_to_the_back() {
    let mut board = board_with_player(1, 1);
    let mut duplicator = stat(5, 5, 2, 4, 0);
    duplicator.step_x = 1;
    add_stat(&mut board, 5, 5, E_DUPLICATOR, duplicator);
    set_tile(&mut board, 6, 5, E_GEM, 0x04);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(4, 5).unwrap().element, E_GEM);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_GEM);
}

// Reference: the tile array is padded with `TileBoardEdge` (`E_BOARD_EDGE`,
// `$00`) at `x = 0`/`61` and `y = 0`/`26` (`SRC/GAME.PAS:100-101`, `292-297`),
// so a right-facing duplicator at `x = 60` copies the `x = 61` border tile into
// its back tile (`SRC/ELEMENTS.PAS:990-994`).
#[test]
fn duplicator_copies_the_border_tile_into_the_back_tile() {
    let mut board = board_with_player(1, 1);
    let mut duplicator = stat(60, 5, 2, 4, 0);
    duplicator.step_x = 1;
    add_stat(&mut board, 60, 5, E_DUPLICATOR, duplicator);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    engine.tick_stat(1).unwrap();

    let copied = engine.tile(59, 5).unwrap();
    assert_eq!(copied.element, E_BOARD_EDGE);
    assert_eq!(copied.color, 0);
}

// Reference: the padded border ring also covers `x = 0` and
// `y = 0`/`BOARD_HEIGHT + 1` (`SRC/GAME.PAS:292-297`), and the duplicator
// copies whichever edge tile is in front (`SRC/ELEMENTS.PAS:990-994`).
#[test]
fn duplicator_copies_the_left_top_and_bottom_border_tiles() {
    let mut left = board_with_player(1, 1);
    let mut duplicator = stat(1, 5, 2, 4, 0);
    duplicator.step_x = -1;
    add_stat(&mut left, 1, 5, E_DUPLICATOR, duplicator);
    let mut engine = Engine::from_board(left, world_info());

    engine.tick_stat(1).unwrap();
    engine.tick_stat(1).unwrap();

    let copied = engine.tile(2, 5).unwrap();
    assert_eq!(copied.element, E_BOARD_EDGE);
    assert_eq!(copied.color, 0);

    let mut top = board_with_player(1, 1);
    let mut duplicator = stat(5, 1, 2, 4, 0);
    duplicator.step_y = -1;
    add_stat(&mut top, 5, 1, E_DUPLICATOR, duplicator);
    let mut engine = Engine::from_board(top, world_info());

    engine.tick_stat(1).unwrap();
    engine.tick_stat(1).unwrap();

    let copied = engine.tile(5, 2).unwrap();
    assert_eq!(copied.element, E_BOARD_EDGE);
    assert_eq!(copied.color, 0);

    let mut bottom = board_with_player(1, 1);
    let mut duplicator = stat(5, 25, 2, 4, 0);
    duplicator.step_y = 1;
    add_stat(&mut bottom, 5, 25, E_DUPLICATOR, duplicator);
    let mut engine = Engine::from_board(bottom, world_info());

    engine.tick_stat(1).unwrap();
    engine.tick_stat(1).unwrap();

    let copied = engine.tile(5, 24).unwrap();
    assert_eq!(copied.element, E_BOARD_EDGE);
    assert_eq!(copied.color, 0);
}

// Reference: when the player stands behind a duplicator,
// `ElementDuplicatorTick` calls the front tile's `TouchProc` with the player's
// `InputDeltaX/Y` (`SRC/ELEMENTS.PAS:973-975`), so a front passage teleports the
// player instead of being ignored.
#[test]
fn duplicator_player_front_passage_teleports_with_the_player_delta() {
    let mut first = board_with_player(4, 5);
    first.info.start_player_x = 4;
    first.info.start_player_y = 5;
    let mut duplicator = stat(5, 5, 1, 5, 0);
    duplicator.step_x = 1;
    add_stat(&mut first, 5, 5, E_DUPLICATOR, duplicator);
    let mut passage = stat(6, 5, 0, 2, 0);
    passage.p3 = 1;
    add_stat(&mut first, 6, 5, E_PASSAGE, passage);

    let mut second = board_with_player(30, 12);
    second.info.start_player_x = 30;
    second.info.start_player_y = 12;
    add_stat(&mut second, 10, 10, E_PASSAGE, stat(10, 10, 0, 2, 0));

    let world = World {
        info: world_info(),
        boards: vec![first, second],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).unwrap();
    engine.set_tick_input(TickInput {
        delta_x: 1,
        delta_y: 0,
        ..TickInput::default()
    });

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.info().current_board, 1);
    assert_eq!(engine.player_position(), (10, 10));
    // `BoardPassageTeleport` leaves the destination passage tile in place
    // (`SRC/GAME.PAS:1341-1346`); the next paused move writes `E_PLAYER`
    // (`1548-1556`).
    assert_eq!(engine.tile(10, 10).unwrap().element, E_PASSAGE);
    // Koopo duplicator tail: after the passage changes boards, the reference's
    // `with Board.Stats[statId]` still writes `P1`/`Cycle` to the same index on
    // the resulting board (`SRC/ELEMENTS.PAS:1002-1006`). The duplicator was
    // stat 1 on board 0, so board 1's stat 1 (the passage, `P2 = 0`) is
    // overwritten with `P1 = 0` and `Cycle = (9 - 0) * 3` (DIV-124).
    let koopo = &engine.board().stats[1];
    assert_eq!(koopo.p1, 0);
    assert_eq!(koopo.cycle, 27);
}

// RUNTIME-CONFIRMED against genuine ZZT.EXE 3.2 (`KOOPO2.ZZT`): when the Koopo
// duplicator tail overwrites an `E_OBJECT` stat at the same index on the
// destination board (`SRC/ELEMENTS.PAS:1002-1006`, DIV-124), `sync_stats` must
// not clobber the overwritten `P1` and `Cycle` back from the stale OOP mirror.
#[test]
fn duplicator_koopo_tail_persists_when_destination_stat_is_an_object() {
    let mut first = board_with_player(4, 5);
    first.info.start_player_x = 4;
    first.info.start_player_y = 5;
    let mut duplicator = stat(5, 5, 1, 5, 0);
    duplicator.step_x = 1;
    add_stat(&mut first, 5, 5, E_DUPLICATOR, duplicator);
    let mut passage = stat(6, 5, 0, 2, 0);
    passage.p3 = 1;
    add_stat(&mut first, 6, 5, E_PASSAGE, passage);

    let mut second = board_with_player(30, 12);
    second.info.start_player_x = 30;
    second.info.start_player_y = 12;
    let mut victim = stat(20, 10, 5, b'A', 0);
    victim.data = b"@Victim\r#end\r".to_vec();
    add_stat(&mut second, 20, 10, E_OBJECT, victim);
    add_stat(&mut second, 10, 10, E_PASSAGE, stat(10, 10, 0, 2, 0));

    let world = World {
        info: world_info(),
        boards: vec![first, second],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).unwrap();
    engine.tick_stat(1).unwrap();

    assert_eq!(engine.info().current_board, 1);
    let victim_stat = &engine.board().stats[1];
    assert_eq!(victim_stat.p1, 0, "Koopo tail cleared object P1");
    assert_eq!(
        victim_stat.cycle, 27,
        "Koopo tail set object Cycle = (9-0)*3"
    );
    let victim_obj = engine.object(1).expect("object mirror at stat 1");
    assert_eq!(victim_obj.ch, 0);
    assert_eq!(victim_obj.cycle, 27);

    // Unpause and advance to tick 25: the object must NOT tick on its old
    // cycle 5 (`25 % 5 == 0`), because its live cycle is now 27.
    engine.unpause();
    engine.state_mut().tick = 20;
    for _ in 0..5 {
        engine.tick().unwrap();
    }
    assert_eq!(
        engine.board().stats[1].data_pos,
        0,
        "object must not have executed on old cycle 5"
    );
}

// Reference: the duplicator front touch uses the player's `InputDeltaX/Y`, not
// the duplicator's `StepX/StepY` (`SRC/ELEMENTS.PAS:973-975`), and a pushable
// front runs `ElementPushableTouch` (`SRC/ELEMENTS.PAS:1843-1857`). Here the
// duplicator faces right while the player pushes down, so the boulder moves
// down rather than right.
#[test]
fn duplicator_player_front_pushes_with_the_player_delta_not_the_step() {
    let mut board = board_with_player(4, 5);
    let mut duplicator = stat(5, 5, 1, 5, 0);
    duplicator.step_x = 1;
    add_stat(&mut board, 5, 5, E_DUPLICATOR, duplicator);
    add_stat(&mut board, 6, 5, E_BOULDER, stat(6, 5, 0, 0, 0));
    let mut engine = Engine::from_board(board, world_info());
    engine.set_tick_input(TickInput {
        delta_x: 0,
        delta_y: 1,
        ..TickInput::default()
    });

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(6, 6).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_EMPTY);
}

// Reference: a zero player delta reaches `ElementPushablePush` with (0, 0),
// which would recurse on the same tile forever; the port skips the push as a
// safety guard (`engine::tests::zero_delta_push_is_a_no_op`, DIV-134).
#[test]
fn duplicator_player_front_zero_delta_does_not_push() {
    let mut board = board_with_player(4, 5);
    let mut duplicator = stat(5, 5, 1, 5, 0);
    duplicator.step_x = 1;
    add_stat(&mut board, 5, 5, E_DUPLICATOR, duplicator);
    add_stat(&mut board, 6, 5, E_BOULDER, stat(6, 5, 0, 0, 0));
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(6, 5).unwrap().element, E_BOULDER);
    assert!(
        engine.sounds().is_empty(),
        "a skipped push must not queue a cue"
    );
}

// Reference: `ElementDuplicatorTick` calls the front tile's `TouchProc`, so a
// border-facing duplicator front runs `ElementBoardEdgeTouch`
// (`SRC/ELEMENTS.PAS:973-975`, `1214-1258`). The entry coordinate uses stat 0's
// position and the player delta selects neighbor 3.
#[test]
fn duplicator_player_front_board_edge_crosses_to_the_neighbor_board() {
    let mut first = board_with_player(59, 5);
    first.info.start_player_x = 59;
    first.info.start_player_y = 5;
    first.info.neighbor_boards[3] = 1;
    let mut duplicator = stat(60, 5, 1, 5, 0);
    duplicator.step_x = 1;
    add_stat(&mut first, 60, 5, E_DUPLICATOR, duplicator);

    let mut second = board_with_player(1, 5);
    second.info.start_player_x = 1;
    second.info.start_player_y = 5;

    let world = World {
        info: world_info(),
        boards: vec![first, second],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).unwrap();
    engine.set_tick_input(TickInput {
        delta_x: 1,
        delta_y: 0,
        ..TickInput::default()
    });

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.info().current_board, 1);
    assert_eq!(engine.player_position(), (1, 5));
    assert_eq!(engine.tile(1, 5).unwrap().element, E_PLAYER);
}

// Reference: `ElementBoardEdgeTouch` defaults to neighbor 3 with `entryX := 1`
// when the player delta is zero (`SRC/ELEMENTS.PAS:1231-1234`), and zeroes the
// delta only after a successful transition (`1251-1252`). The duplicator
// player-front path passes that zero delta through (`973-975`).
#[test]
fn duplicator_player_front_board_edge_with_zero_delta_defaults_to_neighbor_three() {
    let mut first = board_with_player(59, 5);
    first.info.start_player_x = 59;
    first.info.start_player_y = 5;
    first.info.neighbor_boards[3] = 1;
    let mut duplicator = stat(60, 5, 1, 5, 0);
    duplicator.step_x = 1;
    add_stat(&mut first, 60, 5, E_DUPLICATOR, duplicator);

    let mut second = board_with_player(1, 5);
    second.info.start_player_x = 1;
    second.info.start_player_y = 5;

    let world = World {
        info: world_info(),
        boards: vec![first, second],
        trailing: Vec::new(),
        raw_boards: Vec::new(),
        board_errors: Vec::new(),
    };
    let mut engine = Engine::new(&world).unwrap();

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.info().current_board, 1);
    assert_eq!(engine.player_position(), (1, 5));
}

// Reference: SRC/ELEMENTS.PAS:1138 ElementPusherTick pushes the tile ahead of
// the pusher and advances into its old position.
#[test]
fn pusher_pushes_a_boulder_ahead_of_it() {
    let mut board = board_with_player(1, 1);
    let mut pusher = stat(5, 5, 4, 0, 0);
    pusher.step_x = 1;
    add_stat(&mut board, 5, 5, E_PUSHER, pusher);
    add_stat(&mut board, 6, 5, E_BOULDER, stat(6, 5, 0, 0, 0));
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(7, 5).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_PUSHER);
}

// Reference: SRC/ELEMENTS.PAS:1157 ElementPusherTick ticks the pusher behind
// the moved position, so a chain of aligned pushers advances together.
#[test]
fn pusher_chain_ticks_the_pusher_behind() {
    let mut board = board_with_player(1, 1);
    let mut front = stat(5, 5, 4, 0, 0);
    front.step_x = 1;
    add_stat(&mut board, 5, 5, E_PUSHER, front);
    let mut back = stat(4, 5, 4, 0, 0);
    back.step_x = 1;
    add_stat(&mut board, 4, 5, E_PUSHER, back);
    add_stat(&mut board, 6, 5, E_BOULDER, stat(6, 5, 0, 0, 0));
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(7, 5).unwrap().element, E_BOULDER);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_PUSHER);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_PUSHER);
    assert_eq!(engine.tile(4, 5).unwrap().element, E_EMPTY);
}

// Reference: SRC/ELEMENTS.PAS:555 ElementBombTick damages surrounding
// destructible tiles and turns the bomb into a breakable tile.
#[test]
fn bomb_explodes_and_damages_destructible_neighbors() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 5, 5, E_BOMB, stat(5, 5, 6, 2, 0));
    add_stat(&mut board, 6, 5, E_BEAR, stat(6, 5, 3, 8, 0));
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    assert!(!engine.board().stats.iter().any(|s| s.x == 6 && s.y == 5));
    assert_eq!(engine.tile(6, 5).unwrap().element, E_BREAKABLE);
}

// Reference: SRC/ELEMENTS.PAS:726 ElementSlimeTick splits a slime into
// walkable neighbors and leaves a breakable tile behind.
#[test]
fn slime_moves_and_splits_into_walkable_neighbors() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 5, 5, E_SLIME, stat(5, 5, 3, 0, 1));
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(5, 5).unwrap().element, E_SLIME);
    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(5, 5).unwrap().element, E_BREAKABLE);
    for (x, y) in [(5, 4), (5, 6), (4, 5), (6, 5)] {
        assert_eq!(engine.tile(x, y).unwrap().element, E_SLIME);
    }
}

// Reference: SRC/ELEMENTS.PAS:198 ElementCentipedeHeadTick and :307
// ElementCentipedeSegmentTick promote a leaderless segment to a head.
#[test]
fn centipede_head_moves_and_segments_promote_when_leader_is_gone() {
    let mut board = board_with_player(1, 1);
    let mut head = stat(5, 5, 2, 0, 0);
    head.step_x = 1;
    add_stat(&mut board, 5, 5, E_CENTIPEDE_HEAD, head);
    let mut segment = stat(6, 6, 2, 0, 0);
    segment.leader = -2;
    add_stat(&mut board, 6, 6, E_CENTIPEDE_SEGMENT, segment);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.object(1).unwrap().x, 6);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_CENTIPEDE_HEAD);

    engine.tick_stat(2).unwrap();
    assert_eq!(engine.tile(6, 6).unwrap().element, E_CENTIPEDE_HEAD);
}

// Reference: SRC/ELEMENTS.PAS:215 ElementCentipedeHeadTick turns to a
// perpendicular direction when its chosen direction is blocked, and must move
// using the adjusted target rather than the original one.
#[test]
fn centipede_head_turns_when_blocked() {
    let mut board = board_with_player(1, 1);
    let mut head = stat(5, 5, 2, 0, 0);
    head.step_x = 1;
    add_stat(&mut board, 5, 5, E_CENTIPEDE_HEAD, head);
    set_tile(&mut board, 6, 5, E_SOLID, 0x0F);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(6, 5).unwrap().element, E_SOLID);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
    let (x, y) = (engine.object(1).unwrap().x, engine.object(1).unwrap().y);
    assert_eq!(x, 5);
    assert!(
        y == 4 || y == 6,
        "head should turn onto a perpendicular tile"
    );
}

// Reference: SRC/ELEMENTS.PAS:780 ElementSharkTick moves through water toward
// the player.
#[test]
fn shark_moves_through_water_toward_the_player() {
    let mut board = board_with_player(10, 5);
    add_stat(&mut board, 5, 5, E_SHARK, stat(5, 5, 3, 9, 0));
    set_tile(&mut board, 6, 5, E_WATER, 0xF9);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.object(1).unwrap().x, 6);
    assert_eq!(engine.tile(6, 5).unwrap().element, E_SHARK);
}

// Reference: SRC/ELEMENTS.PAS:413 ElementSpinningGunTick fires at the player
// when they share a row or column.
#[test]
fn spinning_gun_fires_at_an_aligned_player() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 3, 1, E_SPINNING_GUN, stat(3, 1, 2, 9, 0x7F));
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(2, 1).unwrap().element, E_BULLET);
}

// Reference: SRC/ELEMENTS.PAS:802 ElementBlinkWallTick emits a ray in the
// wall's step direction and retracts it after P2 ticks.
#[test]
fn blink_wall_emits_and_retracts_a_ray() {
    let mut board = board_with_player(1, 1);
    let mut wall = stat(5, 5, 1, 0, 2);
    wall.step_x = 1;
    add_stat(&mut board, 5, 5, E_BLINK_WALL, wall);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(6, 5).unwrap().element, 33);
    assert_eq!(engine.tile(7, 5).unwrap().element, 33);
    assert_eq!(engine.tile(8, 5).unwrap().element, 33);
}

// Reference: `ElementBlinkWallTick` checks `ix - 1` but moves the player to
// `ix + 1` (`SRC/ELEMENTS.PAS:844-849`). When the right side is blocked and the
// left side is empty, the reference displaces the player into the blocked tile.
#[test]
fn blink_wall_moves_the_player_to_the_right_after_checking_the_left() {
    let mut board = board_with_player(5, 6);
    set_tile(&mut board, 6, 6, E_BREAKABLE, 0x0E);
    let mut wall = stat(5, 5, 1, 0, 2);
    wall.step_x = 0;
    wall.step_y = 1;
    add_stat(&mut board, 5, 5, E_BLINK_WALL, wall);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();

    assert_eq!(engine.tile(6, 6).unwrap().element, E_PLAYER);
    assert_eq!(engine.board().stats[0].under.element, E_BREAKABLE);
    assert_eq!(engine.tile(5, 6).unwrap().element, E_BLINK_RAY_NS);
    assert_eq!(engine.tile(4, 6).unwrap().element, E_EMPTY);
}

// Reference: SRC/ELEMENTS.PAS:677 ElementStarTick expires after P2 ticks.
#[test]
fn star_expires_after_its_lifetime() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 5, 5, E_STAR, stat(5, 5, 1, 1, 2));
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(5, 5).unwrap().element, E_STAR);
    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(5, 5).unwrap().element, E_EMPTY);
    assert!(engine.object(1).is_none());
}

// Reference: `P2` is a byte, so `P2 := P2 - 1` wraps 0 to 255
// (`SRC/ELEMENTS.PAS:677-682`); a star with `P2=0` survives and does not move
// that tick.
#[test]
fn star_with_zero_lifetime_wraps_to_255() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 5, 5, E_STAR, stat(5, 5, 1, 1, 0));
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.board().stats[1].p2, 255);
    assert!(engine.object(1).unwrap().alive);
    assert_eq!(engine.tile(5, 5).unwrap().element, E_STAR);
}

// Reference: SRC/ELEMENTS.PAS:1013 ElementScrollTick increments the color byte;
// a malformed 0xFF color must wrap instead of panicking.
#[test]
fn scroll_color_wraps_without_panicking() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 5, 5, E_SCROLL, stat(5, 5, 1, 0, 0));
    set_tile(&mut board, 5, 5, E_SCROLL, 0xFF);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    assert_eq!(engine.tile(5, 5).unwrap().color, 0);
}

// Reference: SRC/GAME.PAS:1246 BoardShoot and SRC/ELEMENTS.PAS:319
// ElementBulletTick deliver SHOT to an object hit by a bullet.
#[test]
fn object_shot_receives_a_shot_send() {
    let mut board = board_with_player(1, 1);
    add_stat(&mut board, 5, 5, E_BULLET, {
        let mut bullet = stat(5, 5, 1, 0, 100);
        bullet.step_x = 1;
        bullet
    });
    let mut object = stat(6, 5, 3, 2, 0);
    object.data = b"@Target\r:SHOT\r#SET HIT\r#END\r".to_vec();
    add_stat(&mut board, 6, 5, E_OBJECT, object);
    let mut engine = Engine::from_board(board, world_info());

    engine.tick_stat(1).unwrap();
    // `ElementBulletTick` removes the bullet before `OopSend`, so the object
    // shifts from stat 2 into slot 1 (`SRC/ELEMENTS.PAS:380-385`).
    engine.tick_stat(1).unwrap();
    assert!(engine.flag_set("HIT"));
}
