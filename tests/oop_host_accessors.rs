// Reference-cited tests for the OOP host accessor REAL GAP groups in
// `docs/spec/mutation-triage.md`. The `EngineHost` delegations mirror
// `OopCheckCondition` (`SRC/OOP.PAS:442-472`), `OopParseDirection`
// (`SRC/OOP.PAS:114-173`), and `CalcDirectionSeek`/`CalcDirectionRnd`
// (`SRC/GAME.PAS:1274-1299`).

use zzt_port::engine::{E_OBJECT, E_STAR, Engine, Rng};
use zzt_port::world::Board;

mod common;
use common::{add_stat, board_with_player, stat, world_info};

/// A board with the player at `player` and one object at `object`, running
/// `program`. `board_with_player` sets stat 0 (the reference player record) and
/// the player tile; `add_stat` appends the object stat.
fn board_with_object_at(program: &str, player: (u8, u8), object: (u8, u8)) -> Board {
    let mut board = board_with_player(player.0, player.1);
    let mut object_stat = stat(object.0, object.1, 1, 2, 0);
    object_stat.data = program.as_bytes().to_vec();
    add_stat(&mut board, object.0, object.1, E_OBJECT, object_stat);
    board
}

// Reference: `ALLIGNED` is true when the object shares the player's row or
// column (`SRC/OOP.PAS:452-453`). The player position is `Board.Stats[0].X`/
// `.Y`, which the `EngineHost` delegation must return. The player at `(5, 9)`
// shares the object's column, so every constant replacement misses the row and
// column and reports false.
#[test]
fn alligned_uses_the_player_stat_position() {
    let mut engine = Engine::from_board(
        board_with_object_at(
            "#IF ALLIGNED THEN YES\rNo\r#END\r:YES\rYes\r#END\r",
            (5, 9),
            (5, 5),
        ),
        world_info(),
    );

    engine.tick_stat(1).expect("object tick");

    assert_eq!(engine.messages(), &["Yes".to_string()]);
}

// Reference: `ALLIGNED` is false when the object shares neither coordinate
// (`SRC/OOP.PAS:453`). The player at `(9, 9)` is off the object's row and
// column.
#[test]
fn alligned_is_false_when_the_player_is_off_both_axes() {
    let mut engine = Engine::from_board(
        board_with_object_at(
            "#IF ALLIGNED THEN YES\rNo\r#END\r:YES\rYes\r#END\r",
            (9, 9),
            (5, 5),
        ),
        world_info(),
    );

    engine.tick_stat(1).expect("object tick");

    assert_eq!(engine.messages(), &["No".to_string()]);
}

// Reference: `CONTACT` is true when the squared coordinate difference is one
// (`SRC/OOP.PAS:454-455`), i.e. the object is one cardinal step from
// `Board.Stats[0]`. The player at `(5, 6)` is directly below the object at
// `(5, 5)`; a constant player position makes the difference larger than one.
#[test]
fn contact_uses_the_player_stat_position() {
    let mut engine = Engine::from_board(
        board_with_object_at(
            "#IF CONTACT THEN YES\rNo\r#END\r:YES\rYes\r#END\r",
            (5, 6),
            (5, 5),
        ),
        world_info(),
    );

    engine.tick_stat(1).expect("object tick");

    assert_eq!(engine.messages(), &["Yes".to_string()]);
}

// Reference: `#WALK SEEK` delegates to `CalcDirectionSeek`
// (`SRC/OOP.PAS:134-135`), which seeks the player position
// `Board.Stats[0]` (`SRC/GAME.PAS:1289-1293`). The player at `(5, 9)` is below
// the object at `(5, 5)`; with a `Random(2)` draw of `1` the horizontal seek
// does not fire, so the vertical component is `Signum(9 - 5) = 1` and the
// object moves down one tile.
#[test]
fn seek_uses_the_player_stat_position() {
    let mut board = board_with_object_at("#WALK SEEK\r#END\r", (5, 9), (5, 5));
    board.stats[1].step_x = 0;
    board.stats[1].step_y = 0;
    let mut engine = Engine::from_board(board, world_info());
    // Seed 22: `Random(2)` is `1` (TP7 LCG `RandSeed := RandSeed * 134775813
    // + 1`, high 32 bits of `RandSeed * Range`).
    engine.state_mut().rng = Rng::new(22);

    engine.tick_stat(1).expect("object tick");

    let object = engine.object(1).expect("object");
    assert_eq!((object.x, object.y), (5, 6));
    assert_eq!((object.step_x, object.step_y), (0, 1));
    assert_eq!(engine.tile(5, 6).expect("moved tile").element, E_OBJECT);
}

// Reference: `ENERGIZED` is true exactly while `World.Info.EnergizerTicks > 0`
// (`SRC/OOP.PAS:459-460`). A positive countdown takes the true branch and
// jumps to the `:YES` label.
#[test]
fn energized_is_true_while_the_countdown_is_positive() {
    let mut info = world_info();
    info.energizer_ticks = 5;
    let mut engine = Engine::from_board(
        board_with_object_at(
            "#IF ENERGIZED THEN YES\rNo\r#END\r:YES\rYes\r#END\r",
            (5, 9),
            (5, 5),
        ),
        info,
    );

    engine.tick_stat(1).expect("object tick");

    assert_eq!(engine.messages(), &["Yes".to_string()]);
}

// Reference: `ENERGIZED` is false at zero ticks (`SRC/OOP.PAS:459-460`); the
// reference countdown is only decremented while positive
// (`SRC/ELEMENTS.PAS:1470-1471`), so zero is the resting value.
#[test]
fn energized_is_false_at_zero_ticks() {
    let mut info = world_info();
    info.energizer_ticks = 0;
    let mut engine = Engine::from_board(
        board_with_object_at(
            "#IF ENERGIZED THEN YES\rNo\r#END\r:YES\rYes\r#END\r",
            (5, 9),
            (5, 5),
        ),
        info,
    );

    engine.tick_stat(1).expect("object tick");

    assert_eq!(engine.messages(), &["No".to_string()]);
}

// Reference: `CalcDirectionSeek` negates both deltas while
// `World.Info.EnergizerTicks > 0` (`SRC/GAME.PAS:1295-1298`), so an energized
// `#WALK SEEK` flees instead of chasing. The player at `(5, 9)` is below the
// object; the energized object moves up to `(5, 4)`.
#[test]
fn energized_seek_flees_the_player() {
    let mut info = world_info();
    info.energizer_ticks = 5;
    let mut board = board_with_object_at("#WALK SEEK\r#END\r", (5, 9), (5, 5));
    board.stats[1].step_x = 0;
    board.stats[1].step_y = 0;
    let mut engine = Engine::from_board(board, info);
    // Seed 22: `Random(2)` is `1`, so only the vertical component is chosen.
    engine.state_mut().rng = Rng::new(22);

    engine.tick_stat(1).expect("object tick");

    let object = engine.object(1).expect("object");
    assert_eq!((object.x, object.y), (5, 4));
    assert_eq!((object.step_x, object.step_y), (0, -1));
}

// Reference: `Random(n)` returns `0..n-1` from the shared TP7 LCG
// (`SRC/ZZT.PAS:146`), and `CalcDirectionRnd` uses `Random(3) - 1` for the
// horizontal component (`SRC/GAME.PAS:1276-1282`). With seed 22, `Random(3)`
// is `2`, so `#WALK RND` sets `(1, 0)` and moves the object right. Constant
// replacements return `(-1, 0)`, `(0, 1)`, or `(-2, 0)` and never advance the
// shared RNG.
#[test]
fn walk_rnd_uses_the_shared_rng() {
    let mut board = board_with_object_at("#WALK RND\r#END\r", (5, 9), (5, 5));
    board.stats[1].step_x = 0;
    board.stats[1].step_y = 0;
    let mut engine = Engine::from_board(board, world_info());
    engine.state_mut().rng = Rng::new(32);

    engine.tick_stat(1).expect("object tick");

    let object = engine.object(1).expect("object");
    assert_eq!((object.x, object.y), (6, 5));
    assert_eq!((object.step_x, object.step_y), (1, 0));
    assert_eq!(engine.tile(6, 5).expect("moved tile").element, E_OBJECT);
}

// Reference: `#THROWSTAR` calls `BoardShoot(E_STAR, ...)` and queues nothing
// (`SRC/OOP.PAS:650-654`), while `#SHOOT` queues the bullet cue only after a
// successful shot (`:645-649`). The object at `(5, 5)` throws a star east, so
// `BoardShoot` places it on the walkable tile at `(6, 5)` and returns true
// (`SRC/GAME.PAS:1246-1257`); the sound gate must still exclude the star.
#[test]
fn throwstar_fires_a_star_without_the_shoot_sound() {
    let mut engine = Engine::from_board(
        board_with_object_at("@Thrower\r#THROWSTAR E\r#END\r", (1, 1), (5, 5)),
        world_info(),
    );

    engine.tick_stat(1).expect("object tick");

    assert_eq!(engine.tile(6, 5).expect("star tile").element, E_STAR);
    assert!(engine.sounds().is_empty());
}

// Reference: `#IF <flag>` is true exactly when `WorldGetFlagPosition(name) >= 0`
// (`SRC/OOP.PAS:303-312`, `:468-469`), so an unset flag takes the false branch
// and the object prints "No".
#[test]
fn if_flag_is_false_when_the_flag_is_unset() {
    let mut engine = Engine::from_board(
        board_with_object_at(
            "#IF FLAG THEN YES\rNo\r#END\r:YES\rYes\r#END\r",
            (5, 9),
            (5, 5),
        ),
        world_info(),
    );

    engine.tick_stat(1).expect("object tick");

    assert_eq!(engine.messages(), &["No".to_string()]);
}

// Reference: a flag set by `WorldSetFlag` is found by `WorldGetFlagPosition`
// (`SRC/OOP.PAS:314-324`, `:303-312`), so `#IF <flag>` takes the true branch.
#[test]
fn if_flag_is_true_when_the_flag_is_set() {
    let mut engine = Engine::from_board(
        board_with_object_at(
            "#IF FLAG THEN YES\rNo\r#END\r:YES\rYes\r#END\r",
            (5, 9),
            (5, 5),
        ),
        world_info(),
    );
    engine.set_flag("FLAG");

    engine.tick_stat(1).expect("object tick");

    assert_eq!(engine.messages(), &["Yes".to_string()]);
}
