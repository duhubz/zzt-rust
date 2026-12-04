//! Reference-cited tests for the OOP interpreter mutation triage.
//!
//! See `docs/spec/mutation-triage.md`. Each test names the reference
//! routine and line that pins the behavior; expectations are derived from
//! `reference/reconstruction-of-zzt/SRC`, not from the port.
//!
//! Shared fixtures live in `super::tests`: `MockHost`, `run`, `run_bounded`,
//! and `run_bounded_with`. Import them with
//! `use super::tests::{MockHost, run, run_bounded, run_bounded_with};`.

use super::tests::{MockHost, run, run_bounded, run_bounded_with};
use super::*;

// Reference `OopError` displays the message and sets `DataPos := -1` but
// returns normally (`SRC/OOP.PAS:40-47`, `831-860`). A bad command or a
// bad `#BECOME` is non-fatal: the program stops at `position = -1` and no
// later line runs.
#[test]
fn execute_error_sets_position_to_minus_one() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let bad_command = interpreter.add_object(Object::new(0, "@Bad\r#BOGUS\r", 5, 5));
    assert_eq!(
        interpreter
            .execute(bad_command)
            .map(|outcome| outcome.reason),
        Ok(StopReason::End)
    );
    assert_eq!(interpreter.object(bad_command).unwrap().position, -1);

    // The -1 sentinel stops the pass: the trailing `OopSkipLine` and the next
    // `OopReadChar` read `#0` (`SRC/OOP.PAS:49-59`, `812-818`), so a following
    // `#SET` never runs.
    let stops = interpreter.add_object(Object::new(0, "@Bad\r#BOGUS\r#SET AFTER\r", 5, 5));
    assert_eq!(
        interpreter.execute(stops).map(|outcome| outcome.reason),
        Ok(StopReason::End)
    );
    assert_eq!(interpreter.object(stops).unwrap().position, -1);
    assert!(!interpreter.host().flags.contains("AFTER"));

    let bad_become = interpreter.add_object(Object::new(
        0,
        "@Bad\r#BECOME NOTATILE\r#SET BECAME\r",
        5,
        5,
    ));
    assert_eq!(
        interpreter
            .execute(bad_become)
            .map(|outcome| outcome.reason),
        Ok(StopReason::End)
    );
    assert_eq!(interpreter.object(bad_become).unwrap().position, -1);
    assert!(!interpreter.host().flags.contains("BECAME"));
}

// Reference `OopSend` reports whether the source stat itself received the
// label: `OopSend := true` only inside `if iStat = statId`
// (`SRC/OOP.PAS:487-515`). A named send that lands on another stat, or a
// label that is not present, returns false.
#[test]
fn send_to_reports_whether_the_source_received() {
    let (no_target, sender_position, named, sender_after_named, other_position, missing) =
        run_bounded_with(|| {
            let mut interpreter = Interpreter::new(MockHost::default());
            let sender =
                interpreter.add_object(Object::new(0, "@Sender\r:PING\rPing\r#END\r", 1, 1));
            let other =
                interpreter.add_object(Object::new(0, "@Other\r:PING\rOther\r#END\r", 2, 2));

            // No-target send: `OopFindLabel` scans the source stat
            // (`iStat < statId`), so the source receives and `OopSend` is true.
            let no_target = interpreter.send_to(sender as isize, "PING");
            let sender_position = interpreter.object(sender).unwrap().position;

            // Named send: the other stat receives, but the source does not, so
            // `OopSend` stays false.
            interpreter.object_mut(sender).unwrap().position = 0;
            let named = interpreter.send_to(sender as isize, "OTHER:PING");
            let sender_after_named = interpreter.object(sender).unwrap().position;
            let other_position = interpreter.object(other).unwrap().position;

            let missing = interpreter.send_to(sender as isize, "MISSING");
            (
                no_target,
                sender_position,
                named,
                sender_after_named,
                other_position,
                missing,
            )
        });

    assert!(no_target);
    assert!(sender_position > 0);
    assert!(!named);
    assert_eq!(sender_after_named, 0);
    assert!(other_position > 0);
    assert!(!missing);
}

// Reference `OopSend` treats only negative stat IDs as world sends
// (`SRC/OOP.PAS:493-500`); stat 0 is non-negative and takes the positive
// branch, so `respectSelfLock` is false. `OopIterateStat` increments `iStat`
// before its range check (`SRC/OOP.PAS:217-260`), so `ALL` sends start at stat
// 1 and never target stat 0; a no-target send only scans when `iStat < statId`
// and `iStat` starts at 0 (`SRC/OOP.PAS:267-274`). The world energizer send
// uses stat ID 0 with `ALL:ENERGIZE` (`SRC/ELEMENTS.PAS:723`), so stat 0's
// lock never blocks the send and the source never receives, leaving the
// return value false.
#[test]
fn send_to_stat_zero_is_positive_and_ignores_its_lock() {
    let (received, stat_zero_position, other_position) = run_bounded_with(|| {
        let mut interpreter = Interpreter::new(MockHost::default());
        let program = b":PING\rPong\r#END\r";
        {
            let stat_zero = interpreter.object_mut(0).unwrap();
            stat_zero.program = program.to_vec();
            stat_zero.labels = Program::parse(program).labels;
            stat_zero.position = 0;
            stat_zero.locked = true;
        }
        let other = interpreter.add_object(Object::new(0, "@Other\r:PING\rOther\r#END\r", 1, 1));

        let received = interpreter.send_to(0, "ALL:PING");
        (
            received,
            interpreter.object(0).unwrap().position,
            interpreter.object(other).unwrap().position,
        )
    });

    assert!(!received);
    assert_eq!(stat_zero_position, 0);
    assert!(other_position > 0);
}

// Reference: `AddStat` appends to `Board.Stats` and bumps `Board.StatCount`
// immediately (`SRC/GAME.PAS:898-920`), and `OopIterateStat` scans
// `Board.Stats[1..StatCount]` (`SRC/OOP.PAS:217-260`). `OopExecute` works
// against that same array (`SRC/OOP.PAS:544`), so a stat appended earlier in
// the pass is visible to a later `ALL` send. The port must materialize runtime
// objects for appended stats before the send (DIV-147).
#[test]
fn appended_stats_are_materialized_for_all_sends() {
    let (object_count, appended_name, appended_position) = run_bounded_with(|| {
        let host = MockHost {
            // Simulate a `#PUT`/`#CHANGE` that appended a cycling stat mid-pass.
            stat_count_override: Some(3),
            stat_objects: std::collections::HashMap::from([(
                2,
                Object::new(0, "@Appended\r:PING\r#END\r", 9, 9),
            )]),
            ..Default::default()
        };

        let mut interpreter = Interpreter::new(host);
        let sender = interpreter.add_object(Object::new(
            0,
            "@Sender\r#SET READY\r#SEND ALL:PING\r#END\r",
            5,
            5,
        ));

        interpreter.execute(sender).unwrap();

        (
            interpreter.objects().len(),
            interpreter.object(2).unwrap().name.clone(),
            interpreter.object(2).unwrap().position,
        )
    });

    assert_eq!(object_count, 3);
    assert_eq!(appended_name.as_deref(), Some("Appended"));
    assert!(
        appended_position > 0,
        "the appended stat must receive the ALL send"
    );
}

// Reference: `ElementPushablePush` can remove a stat, and `RemoveStat` shifts
// `Board.Stats` down immediately (`SRC/GAME.PAS:927-969`). `OopExecute` runs
// under `with Board.Stats[statId]` and its `position` var aliases that record's
// `DataPos` (`SRC/OOP.PAS:544`), so after the push the `#GO` walkability check
// and the following read use the shifted record (`SRC/OOP.PAS:609-616`,
// DIV-147).
#[test]
fn push_shift_resyncs_the_executing_position() {
    let mut host = MockHost {
        // The push destroys stat 0, shifting the rest down.
        push_shifts: vec![0],
        ..Default::default()
    };
    host.blocked.insert((5, 4));

    let mut interpreter = Interpreter::new(host);
    let mover = interpreter.add_object(Object::new(0, "#GO N\r#END\r", 5, 5));
    let shifted = interpreter.add_object(Object::new(0, "@Shifted\r#END\r", 1, 1));
    interpreter.object_mut(shifted).unwrap().position = 7;

    let outcome = interpreter.execute(mover).unwrap();

    // `Board.Stats[1]` is the shifted stat now, so the post-push walkability
    // check reads its coordinates and moves it north; the mover stays put.
    assert_eq!(interpreter.host().moved, vec![(1, 1, 0)]);
    assert_eq!(
        (
            interpreter.object(1).unwrap().x,
            interpreter.object(1).unwrap().y
        ),
        (1, 0)
    );
    assert_eq!(
        (
            interpreter.object(0).unwrap().x,
            interpreter.object(0).unwrap().y
        ),
        (5, 5)
    );
    // The pass resumes at the shifted record's `DataPos` (7); `#GO` stops the
    // command and `OopSkipLine` then runs to the end of that line (offset 9),
    // matching `SRC/OOP.PAS:812-813`.
    assert_eq!(outcome.reason, StopReason::Stopped);
    assert_eq!(interpreter.object(1).unwrap().position, 9);
}

// Reference `CalcDirectionSeek` (`SRC/GAME.PAS:1284-1299`): the horizontal
// component is taken only when `Random(2) < 1` or the player shares the
// object's row (`Board.Stats[0].Y = y`); when no horizontal component is
// taken, the vertical component follows the player's row. The strict `< 1`
// means a draw of 1 falls through to the row check.
#[test]
fn seek_uses_the_player_row_and_random_gate() {
    // A draw of 0 takes the horizontal component even when the rows differ.
    let host = MockHost {
        player: (2, 1),
        rng: vec![0],
        ..Default::default()
    };
    let (interpreter, _) = run("#GO SEEK\r#END\r", host);
    assert_eq!(
        (
            interpreter.object(1).unwrap().x,
            interpreter.object(1).unwrap().y
        ),
        (4, 5)
    );

    // A draw of 1 skips the horizontal component on a different row, so the
    // object seeks vertically.
    let host = MockHost {
        player: (2, 1),
        rng: vec![1],
        ..Default::default()
    };
    let (interpreter, _) = run("#GO SEEK\r#END\r", host);
    assert_eq!(
        (
            interpreter.object(1).unwrap().x,
            interpreter.object(1).unwrap().y
        ),
        (5, 4)
    );

    // A draw of 1 still takes the horizontal component when the player shares
    // the object's row.
    let host = MockHost {
        player: (2, 5),
        rng: vec![1],
        ..Default::default()
    };
    let (interpreter, _) = run("#GO SEEK\r#END\r", host);
    assert_eq!(
        (
            interpreter.object(1).unwrap().x,
            interpreter.object(1).unwrap().y
        ),
        (4, 5)
    );
}

// Reference `CalcDirectionSeek` reverses both components while the energizer
// is active (`SRC/GAME.PAS:1296-1299`: `deltaX := -deltaX; deltaY := -deltaY`).
#[test]
fn seek_reverses_when_energized() {
    // Horizontal seek: the player shares the row, so dx = -1, then the
    // energizer reverses it to +1.
    let host = MockHost {
        player: (2, 5),
        rng: vec![1],
        energized: true,
        ..Default::default()
    };
    let (interpreter, _) = run("#GO SEEK\r#END\r", host);
    assert_eq!(
        (
            interpreter.object(1).unwrap().x,
            interpreter.object(1).unwrap().y
        ),
        (6, 5)
    );

    // Vertical seek: the random gate and differing rows leave dx = 0, so
    // dy = -1 is reversed to +1.
    let host = MockHost {
        player: (5, 1),
        rng: vec![1],
        energized: true,
        ..Default::default()
    };
    let (interpreter, _) = run("#GO SEEK\r#END\r", host);
    assert_eq!(
        (
            interpreter.object(1).unwrap().x,
            interpreter.object(1).unwrap().y
        ),
        (5, 6)
    );
}

// Reference `CalcDirectionRnd` (`SRC/GAME.PAS:1274-1282`): `deltaX` is
// `Random(3) - 1`, and `deltaY := Random(2) * 2 - 1` only when `deltaX = 0`.
// The vertical draw therefore yields exactly -1 or +1.
#[test]
fn rnd_vertical_branch_uses_the_reference_arithmetic() {
    // Random(3) = 1 -> dx = 0, then Random(2) = 1 -> dy = 1.
    let host = MockHost {
        rng: vec![1, 1],
        ..Default::default()
    };
    let (interpreter, _) = run("#GO RND\r#END\r", host);
    assert_eq!(
        (
            interpreter.object(1).unwrap().x,
            interpreter.object(1).unwrap().y
        ),
        (5, 6)
    );

    // Random(3) = 1 -> dx = 0, then Random(2) = 0 -> dy = -1.
    let host = MockHost {
        rng: vec![1, 0],
        ..Default::default()
    };
    let (interpreter, _) = run("#GO RND\r#END\r", host);
    assert_eq!(
        (
            interpreter.object(1).unwrap().x,
            interpreter.object(1).unwrap().y
        ),
        (5, 4)
    );
}

// Reference `OopParseDirection` `RNDP` (`SRC/OOP.PAS:158-165`): the inner
// direction's axes are swapped and then `Random(2) = 0` negates `dx`, else it
// negates `dy`.
#[test]
fn rndp_flips_the_vertical_axis() {
    // Inner `E` is (1, 0); swapping gives (dx, dy) = (0, 1); Random(2) = 1
    // negates dy to (0, -1).
    let host = MockHost {
        rng: vec![1],
        ..Default::default()
    };
    let (interpreter, _) = run("#GO RNDP E\r#END\r", host);
    assert_eq!(
        (
            interpreter.object(1).unwrap().x,
            interpreter.object(1).unwrap().y
        ),
        (5, 4)
    );
}

// Reference `OopParseDirection` `OPP` (`SRC/OOP.PAS:166-170`): both
// components of the inner direction are reversed.
#[test]
fn opp_reverses_the_horizontal_axis() {
    let (interpreter, _) = run("#GO OPP E\r#END\r", MockHost::default());
    assert_eq!(
        (
            interpreter.object(1).unwrap().x,
            interpreter.object(1).unwrap().y
        ),
        (4, 5)
    );
}

// Reference `OopCheckCondition` `CONTACT` (`SRC/OOP.PAS:442-473`, the
// `CONTACT` branch at `:448`): the condition is
// `(Sqr(X - Board.Stats[0].X) + Sqr(Y - Board.Stats[0].Y)) = 1`. Only an
// orthogonal neighbor has squared distance 1; a diagonal neighbor has 2 and
// the same cell has 0. The squared terms also mean a horizontal offset of one
// contributes 1, not 2.
#[test]
fn contact_requires_an_orthogonal_neighbor() {
    let messages = run_bounded_with(|| {
        let program = "#IF CONTACT THEN CT\rNo\r#END\r:CT\rContact\r#END\r";

        // Horizontal neighbor: dx = 1, dy = 0 -> 1 + 0 = 1.
        let host = MockHost {
            player: (6, 5),
            ..Default::default()
        };
        let (interpreter, _) = run(program, host);
        let horizontal = interpreter.host().messages.clone();

        // Vertical neighbor: dx = 0, dy = 1 -> 0 + 1 = 1.
        let host = MockHost {
            player: (5, 6),
            ..Default::default()
        };
        let (interpreter, _) = run(program, host);
        let vertical = interpreter.host().messages.clone();

        // Diagonal neighbor: dx = 1, dy = 1 -> 1 + 1 = 2.
        let host = MockHost {
            player: (6, 6),
            ..Default::default()
        };
        let (interpreter, _) = run(program, host);
        let diagonal = interpreter.host().messages.clone();

        // Same cell: dx = 0, dy = 0 -> 0 + 0 = 0.
        let host = MockHost {
            player: (5, 5),
            ..Default::default()
        };
        let (interpreter, _) = run(program, host);
        let same_cell = interpreter.host().messages.clone();

        (horizontal, vertical, diagonal, same_cell)
    });

    assert_eq!(messages.0, vec!["Contact".to_string()]);
    assert_eq!(messages.1, vec!["Contact".to_string()]);
    assert_eq!(messages.2, vec!["No".to_string()]);
    assert_eq!(messages.3, vec!["No".to_string()]);
}

// Reference `OopCheckCondition` `BLOCKED` (`SRC/OOP.PAS:442-473`, the
// `BLOCKED` branch at `:452-455`): the direction delta is added to the
// object's position (`Board.Tiles[X + deltaX][Y + deltaY]`) and the condition
// is true when that target tile is not walkable. Checking the opposite
// direction would invert the result.
#[test]
fn blocked_checks_the_target_tile() {
    let messages = run_bounded_with(|| {
        let program = "#IF BLOCKED N THEN BK\rNo\r#END\r:BK\rBlocked\r#END\r";

        // The tile north of the object at (5, 5) is blocked.
        let mut host = MockHost::default();
        host.blocked.insert((5, 4));
        let (interpreter, _) = run(program, host);
        let north_blocked = interpreter.host().messages.clone();

        // Nothing is blocked, so the north target is walkable.
        let (interpreter, _) = run(program, MockHost::default());
        let north_open = interpreter.host().messages.clone();

        // The south direction adds dy = +1; only (5, 6) is blocked, so the
        // opposite cell (5, 4) is walkable and must not satisfy the condition.
        let program = "#IF BLOCKED S THEN BK\rNo\r#END\r:BK\rBlocked\r#END\r";
        let mut host = MockHost::default();
        host.blocked.insert((5, 6));
        let (interpreter, _) = run(program, host);
        let south_blocked = interpreter.host().messages.clone();

        // The east direction adds dx = +1; only (6, 5) is blocked, so the
        // opposite cell (4, 5) is walkable and must not satisfy the condition.
        let program = "#IF BLOCKED E THEN BK\rNo\r#END\r:BK\rBlocked\r#END\r";
        let mut host = MockHost::default();
        host.blocked.insert((6, 5));
        let (interpreter, _) = run(program, host);
        let east_blocked = interpreter.host().messages.clone();

        (north_blocked, north_open, south_blocked, east_blocked)
    });

    assert_eq!(messages.0, vec!["Blocked".to_string()]);
    assert_eq!(messages.1, vec!["No".to_string()]);
    assert_eq!(messages.2, vec!["Blocked".to_string()]);
    assert_eq!(messages.3, vec!["Blocked".to_string()]);
}

// Reference `OopIterateStat` increments `iStat` before every check
// (`SRC/OOP.PAS:222`). Its SELF branch requires
// `(statId > 0) and (iStat <= statId)` (`:237-241`), so stat 0 - the player
// placeholder, whose reference record has no program - never matches a SELF
// lookup, while a source stat with a program still receives its own SELF send.
// The same branch returns false once the incremented `iStat` passes `statId`,
// so a SELF send to a label the source lacks terminates instead of rescanning
// the source.
#[test]
fn self_lookup_excludes_stat_zero_and_terminates() {
    let (
        stat_zero_received,
        stat_zero_position,
        present_received,
        present_position,
        missing_received,
        source_position,
    ) = run_bounded_with(|| {
        let mut interpreter = Interpreter::new(MockHost::default());
        // Give stat 0 a program so the stat-0 exclusion is observable.
        let program = b":PING\rPong\r#END\r";
        {
            let stat_zero = interpreter.object_mut(0).unwrap();
            stat_zero.program = program.to_vec();
            stat_zero.labels = Program::parse(program).labels;
            stat_zero.position = 0;
        }
        let stat_zero_received = interpreter.send(0, "SELF:PING", false);
        let stat_zero_position = interpreter.object(0).unwrap().position;

        let source = interpreter.add_object(Object::new(0, "@Source\r:PING\rPong\r#END\r", 1, 1));
        let present_received = interpreter.send(source as isize, "SELF:PING", false);
        let present_position = interpreter.object(source).unwrap().position;

        interpreter.object_mut(source).unwrap().position = 0;
        let missing_received = interpreter.send(source as isize, "SELF:MISSING", false);
        let source_position = interpreter.object(source).unwrap().position;

        (
            stat_zero_received,
            stat_zero_position,
            present_received,
            present_position,
            missing_received,
            source_position,
        )
    });

    assert!(!stat_zero_received);
    assert_eq!(stat_zero_position, 0);
    assert!(present_received);
    assert_eq!(present_position, 7);
    assert!(!missing_received);
    assert_eq!(source_position, 0);
}

// Reference `OopFindLabel` (`SRC/OOP.PAS:262-301`): a send without a target
// looks only at the source stat when `iStat < statId` (`:273-280`). `iStat`
// starts at 0, so a no-target send from stat 0 (`0 < 0` false) never scans
// stat 0's program.
#[test]
fn no_target_lookup_excludes_stat_zero() {
    let (zero_received, zero_position, one_received, one_position) = run_bounded_with(|| {
        let mut interpreter = Interpreter::new(MockHost::default());
        // Give stat 0 a program whose first bytes are `\r:PING` so the
        // no-target needle can match at offset 0 if the stat-0 guard is lost.
        let program = b"\r:PING\rPong\r#END\r";
        {
            let stat_zero = interpreter.object_mut(0).unwrap();
            stat_zero.program = program.to_vec();
            stat_zero.labels = Program::parse(program).labels;
            stat_zero.position = 0;
        }
        let zero_received = interpreter.send(0, "PING", false);
        let zero_position = interpreter.object(0).unwrap().position;

        // A positive stat must still receive its own no-target send.
        let one = interpreter.add_object(Object::new(0, "\r:PING\rPong\r#END\r", 1, 1));
        let one_received = interpreter.send(one as isize, "PING", false);
        let one_position = interpreter.object(one).unwrap().position;

        (zero_received, zero_position, one_received, one_position)
    });

    assert!(!zero_received);
    assert_eq!(zero_position, 0);
    assert!(one_received);
    assert_eq!(one_position, 0);
}

// Reference `OopFindString` scans to `DataLen` and returns -1 when the needle
// is absent (`SRC/OOP.PAS:182-215`); `OopFindLabel` then reports false, so a
// send to a missing label does not move the object. The port must terminate
// at the same point rather than wrapping, returning a bogus offset, or
// rescanning forever.
#[test]
fn send_to_a_missing_label_terminates() {
    let (received, position) = run_bounded_with(|| {
        let mut interpreter = Interpreter::new(MockHost::default());
        let stat = interpreter.add_object(Object::new(0, "@O\rText\r#END\r", 1, 1));
        let received = interpreter.send(stat as isize, "MISSING", false);
        (received, interpreter.object(stat).unwrap().position)
    });

    assert!(!received);
    assert_eq!(position, 0);
}

// Reference `OopFindString` advances `pos` by one per attempt and stops when
// `pos > DataLen` (`SRC/OOP.PAS:189`, `:211`), returning -1 for a needle that
// never matches. A colon-target send to a missing label must therefore
// terminate with no object moved.
#[test]
fn find_string_terminates_on_a_missing_needle() {
    let received = run_bounded_with(|| {
        let mut interpreter = Interpreter::new(MockHost::default());
        let stat = interpreter.add_object(Object::new(0, "@O\rText\r#END\r", 1, 1));
        interpreter.send(stat as isize, "ALL:MISSING", false)
    });

    assert!(!received);
}

// Reference `OopFindString` returns the byte offset of the complete-word
// match (`SRC/OOP.PAS:205-207`) and compares the needle in order
// (`:193-197`). For `@O\r:TOUCH\r...` the `\r:TOUCH` needle matches at offset
// 2, so a no-target `TOUCH` send sets `DataPos` to 2.
#[test]
fn find_string_returns_the_label_offset() {
    let (received, position) = run_bounded_with(|| {
        let mut interpreter = Interpreter::new(MockHost::default());
        let stat = interpreter.add_object(Object::new(0, "@O\r:TOUCH\rText\r#END\r", 1, 1));
        let received = interpreter.send(stat as isize, "TOUCH", false);
        (received, interpreter.object(stat).unwrap().position)
    });

    assert!(received);
    assert_eq!(position, 2);
}

// Reference `OopIterateStat` advances `iStat` past non-matching stats
// (`SRC/OOP.PAS:243-256`); ALL returns true while `iStat <= Board.StatCount`
// (`:225-227`) and OTHERS skips the source stat before the range check
// (`:228-236`). `RemoveStat` shifts a removed stat out of range
// (`SRC/GAME.PAS:927-969`), so the port's `alive` guard must skip the dead
// slot and the scan must still terminate.
#[test]
fn iterate_stat_terminates_for_dead_slots() {
    let (all_received, others_received) = run_bounded_with(|| {
        let mut interpreter = Interpreter::new(MockHost::default());
        let dead = interpreter.add_object(Object::new(0, "@Dead\r#END\r", 1, 1));
        interpreter.object_mut(dead).unwrap().alive = false;
        let live = interpreter.add_object(Object::new(0, "@Live\r#END\r", 2, 2));

        let all_received = interpreter.send(live as isize, "ALL:MISSING", false);
        let others_received = interpreter.send(live as isize, "OTHERS:MISSING", false);
        (all_received, others_received)
    });

    assert!(!all_received);
    assert!(!others_received);
}

// Reference `OopIterateStat`'s named branch scans from stat 1 and advances
// past stats whose `@` name does not match (`SRC/OOP.PAS:242-256`). A named
// send must skip a non-matching first stat and find the label on a later stat
// with that name.
#[test]
fn named_lookup_skips_non_matching_names() {
    let (received, source_position, target_position) = run_bounded_with(|| {
        let mut interpreter = Interpreter::new(MockHost::default());
        let source = interpreter.add_object(Object::new(0, "@Other\rText\r#END\r", 1, 1));
        let target = interpreter.add_object(Object::new(0, "@Target\r:PING\rPong\r#END\r", 2, 2));
        let received = interpreter.send(source as isize, "TARGET:PING", false);
        (
            received,
            interpreter.object(source).unwrap().position,
            interpreter.object(target).unwrap().position,
        )
    });

    assert!(!received);
    assert_eq!(source_position, 0);
    assert_eq!(target_position, 7);
}

// Reference `#RESTORE` writes `:` at `labelDataPos + 1` and scans for the
// next zapped duplicate with `OopFindString(labelStatId, #13#39 + OopWord +
// #13)` (`SRC/OOP.PAS:712-724`). The first zapped duplicate is restored; the
// later live duplicate stays enabled.
#[test]
fn restore_restores_every_zapped_duplicate_label() {
    let (first_offset, second_offset, first_byte, second_byte, first_enabled, second_enabled) =
        run_bounded_with(|| {
            let program = concat!(
                "@Zapper\r",
                ":TOUCH\r",
                "First\r",
                "#ZAP TOUCH\r",
                "#RESTORE TOUCH\r",
                "#END\r",
                ":TOUCH\r",
                "Second\r",
                "#END\r",
            );
            let mut interpreter = Interpreter::new(MockHost::default());
            let stat = interpreter.add_object(Object::new(0, program, 1, 1));
            interpreter.execute(stat).unwrap();
            let object = interpreter.object(stat).unwrap();
            (
                object.labels[0].offset,
                object.labels[1].offset,
                object.program[object.labels[0].offset],
                object.program[object.labels[1].offset],
                object.labels[0].enabled,
                object.labels[1].enabled,
            )
        });

    assert_eq!(first_byte, b':');
    assert_eq!(second_byte, b':');
    assert!(first_enabled);
    assert!(second_enabled);
    assert!(second_offset > first_offset);
}

// Reference `#ZAP` marks the matched label byte and the shared program group
// (`SRC/OOP.PAS:702-711`, `:791-799`). A match must terminate the zap loop.
#[test]
fn zap_without_a_match_terminates() {
    let (enabled, position) = run_bounded_with(|| {
        let mut interpreter = Interpreter::new(MockHost::default());
        let stat = interpreter.add_object(Object::new(0, "@O\r:TOUCH\r#ZAP TOUCH\r#END\r", 1, 1));
        interpreter.execute(stat).unwrap();
        let object = interpreter.object(stat).unwrap();
        (object.labels[0].enabled, object.position)
    });

    assert!(!enabled);
    assert_eq!(position, -1);
}

// Reference `#BIND` adopts the target's `Data` pointer (`SRC/OOP.PAS:791-799`),
// and `#ZAP`/`#RESTORE` mutate every stat that shares it (`:702-724`). A
// `#ZAP` on one member must therefore disable the label on every member.
#[test]
fn zap_updates_every_member_of_the_sharing_group() {
    let (binder_enabled, target_enabled) = run_bounded_with(|| {
        let mut interpreter = Interpreter::new(MockHost::default());
        let target = interpreter.add_object(Object::new(0, "@B\r:TOUCH\r#ZAP TOUCH\r#END\r", 2, 2));
        let binder = interpreter.add_object(Object::new(0, "#BIND B\r", 1, 1));

        // First pass binds the shared program; the second runs it from offset 0.
        interpreter.execute(binder).unwrap();
        interpreter.execute(binder).unwrap();

        (
            interpreter.object(binder).unwrap().labels[0].enabled,
            interpreter.object(target).unwrap().labels[0].enabled,
        )
    });

    assert!(!binder_enabled);
    assert!(!target_enabled);
}

// Reference `/` sets `repeatInsNextTick := true` before parsing the direction,
// while `?` does not (`SRC/OOP.PAS:571-573`). A blocked slash therefore repeats
// the instruction next tick; a blocked question mark stops the pass.
#[test]
fn slash_repeats_but_question_does_not() {
    let mut host = MockHost::default();
    host.blocked.insert((6, 5));
    let (_, outcome) = run("/E\r#END\r", host);
    assert_eq!(outcome.reason, StopReason::RepeatNextTick);

    let mut host = MockHost::default();
    host.blocked.insert((6, 5));
    let (_, outcome) = run("?E\r#END\r", host);
    assert_eq!(outcome.reason, StopReason::Stopped);
}

// Reference short-form movement targets `X + deltaX` and `Y + deltaY`
// (`SRC/OOP.PAS:575-584`).
#[test]
fn short_movement_uses_the_direction_delta() {
    for (direction, x, y) in [("E", 6, 5), ("S", 5, 6), ("N", 5, 4), ("W", 4, 5)] {
        let (interpreter, _) = run(&format!("/{direction}\r#END\r"), MockHost::default());
        let object = interpreter.object(1).unwrap();
        assert_eq!((object.x, object.y), (x, y), "direction {direction}");
    }
}

// Reference short-form movement pushes only a non-walkable target
// (`SRC/OOP.PAS:575-580`).
#[test]
fn short_movement_pushes_only_blocked_tiles() {
    let (interpreter, _) = run("/E\r#END\r", MockHost::default());
    assert!(interpreter.host().pushes.is_empty());

    let mut host = MockHost::default();
    host.blocked.insert((6, 5));
    let (interpreter, _) = run("/E\r#END\r", host);
    assert_eq!(interpreter.host().pushes, vec![(6, 5, 1, 0)]);

    let mut host = MockHost::default();
    host.blocked.insert((5, 6));
    let (interpreter, _) = run("/S\r#END\r", host);
    assert_eq!(interpreter.host().pushes, vec![(5, 6, 0, 1)]);
}

// Reference `#GO` checks `X + deltaX`/`Y + deltaY` before pushing and moving
// (`SRC/OOP.PAS:606-618`). A blocked east target must push before repeating.
#[test]
fn go_pushes_only_a_blocked_target() {
    let mut host = MockHost::default();
    host.blocked.insert((6, 5));
    let (interpreter, outcome) = run("#GO E\r#END\r", host);
    assert_eq!(interpreter.host().pushes, vec![(6, 5, 1, 0)]);
    assert_eq!(outcome.reason, StopReason::RepeatNextTick);
}

// Reference `#TRY` pushes a blocked target and continues when the move still
// fails (`SRC/OOP.PAS:619-629`). The second target is recomputed after the
// push, so the object must stay put and the next command must run.
#[test]
fn try_pushes_only_a_blocked_target() {
    let mut host = MockHost::default();
    host.blocked.insert((6, 5));
    let (interpreter, _) = run("#TRY E\r#SET TRIED\r#END\r", host);
    assert_eq!(interpreter.host().pushes, vec![(6, 5, 1, 0)]);
    assert!(interpreter.host().flags.contains("TRIED"));
    assert_eq!(
        (
            interpreter.object(1).unwrap().x,
            interpreter.object(1).unwrap().y
        ),
        (5, 5)
    );

    let mut host = MockHost::default();
    host.blocked.insert((5, 6));
    let (interpreter, _) = run("#TRY S\r#SET TRIED\r#END\r", host);
    assert_eq!(interpreter.host().pushes, vec![(5, 6, 0, 1)]);
    assert!(interpreter.host().flags.contains("TRIED"));

    let (interpreter, _) = run("#TRY E\r#SET TRIED\r#END\r", MockHost::default());
    assert!(interpreter.host().pushes.is_empty());
    assert!(!interpreter.host().flags.contains("TRIED"));
}

// Reference `#GIVE`/`#TAKE` only applies a positive `OopValue`
// (`SRC/OOP.PAS:678-687`); a zero amount is a no-op.
#[test]
fn zero_amount_counter_commands_are_ignored() {
    let (interpreter, _) = run("#GIVE AMMO 0\r#END\r", MockHost::default());
    assert!(interpreter.host().items.is_empty());

    let (interpreter, _) = run("#TAKE GEMS 0\r#END\r", MockHost::default());
    assert!(interpreter.host().items.is_empty());
}

// Reference `#TAKE` continues to the next command only when the counter would
// go negative (`SRC/OOP.PAS:681-687`). A successful take skips the rest of the
// line; a failed take continues on the same line.
#[test]
fn successful_take_does_not_continue() {
    let (interpreter, _) = run("#TAKE GEMS 1 SET FLAG\r#END\r", MockHost::default());
    assert!(!interpreter.host().flags.contains("FLAG"));

    let host = MockHost {
        take_allowed: false,
        ..Default::default()
    };
    let (interpreter, _) = run("#TAKE GEMS 1 SET FLAG\r#END\r", host);
    assert!(interpreter.host().flags.contains("FLAG"));
}

// Reference `#PUT` places only when `(X + deltaX) > 0`,
// `(X + deltaX) <= BOARD_WIDTH`, `(Y + deltaY) > 0`, and
// `(Y + deltaY) < BOARD_HEIGHT` (`SRC/OOP.PAS:741-756`).
#[test]
fn put_refuses_the_board_edges() {
    for (program, x, y) in [
        ("#PUT W GEM\r#END\r", 1, 5),
        ("#PUT N GEM\r#END\r", 5, 1),
        ("#PUT E GEM\r#END\r", 60, 5),
        ("#PUT S GEM\r#END\r", 5, 24),
    ] {
        let mut interpreter = Interpreter::new(MockHost::default());
        let stat = interpreter.add_object(Object::new(0, program, x, y));
        interpreter.execute(stat).unwrap();
        assert!(
            interpreter.host().placed.is_empty(),
            "{program} from ({x}, {y}) must not place a tile"
        );
    }
}

// Reference `#CYCLE` ignores a non-positive value (`SRC/OOP.PAS:777-780`).
#[test]
fn cycle_zero_is_ignored() {
    let (interpreter, _) = run("#CYCLE 0\r#END\r", MockHost::default());
    assert_eq!(interpreter.object(1).unwrap().cycle, 3);
}

// Reference `#CHAR` accepts only `1..=255` (`SRC/OOP.PAS:781-786`).
#[test]
fn char_zero_and_overflow_are_ignored() {
    for value in [0, 300] {
        let (interpreter, _) = run(&format!("#CHAR {value}\r#END\r"), MockHost::default());
        assert_eq!(interpreter.object(1).unwrap().ch, 2, "value {value}");
    }
}

// Reference `OopExecute` skips `:` labels, `'` comments, and `@` object names
// (`SRC/OOP.PAS:545-570`); `#` starts a command (`:597`). A mixed program must
// parse all of them and terminate.
#[test]
fn label_and_comment_skipping_terminates() {
    let (reason, messages, flags) = run_bounded_with(|| {
        let mut interpreter = Interpreter::new(MockHost::default());
        let stat = interpreter.add_object(Object::new(
            0,
            "@Name\r'comment\r:LABEL\rHello\r#SET FLAG\r#END\r",
            1,
            1,
        ));
        let outcome = interpreter.execute(stat).unwrap();
        (
            outcome.reason,
            interpreter.host().messages.clone(),
            interpreter.host().flags.clone(),
        )
    });

    assert_eq!(reason, StopReason::End);
    assert_eq!(messages, vec!["Hello".to_string()]);
    assert!(flags.contains("FLAG"));
}

// Reference `Inc(insCount)` runs once per command (`SRC/OOP.PAS:604`), so the
// 33-instruction limit stops a self-restarting program instead of looping.
#[test]
fn instruction_count_advances() {
    let (reason, instructions) = run_bounded_with(|| {
        let mut interpreter = Interpreter::new(MockHost::default());
        let stat = interpreter.add_object(Object::new(0, "#RESTART\r", 1, 1));
        let outcome = interpreter.execute(stat).unwrap();
        (outcome.reason, outcome.instructions)
    });

    assert_eq!(reason, StopReason::InstructionLimit);
    assert_eq!(instructions, 33);
}

// Reference `replaceStat` is one of the pass-exit conditions
// (`SRC/OOP.PAS:823`); `#BECOME` stops after the replacement command.
#[test]
fn become_stops_the_pass_at_the_replacement() {
    let (_, outcome) = run("#BECOME LION\r#END\r", MockHost::default());
    assert_eq!(outcome.reason, StopReason::Replaced);
    assert_eq!(outcome.instructions, 1);
}

// Reference `endOfProgram` is one of the pass-exit conditions
// (`SRC/OOP.PAS:823`); `#END` must terminate the pass.
#[test]
fn end_stops_the_pass() {
    let (_, outcome) = run_bounded("#END\r", MockHost::default());
    assert_eq!(outcome.reason, StopReason::End);
}

// Reference the loop exits when `insCount > 32` (`SRC/OOP.PAS:823`); the
// 33rd command triggers the instruction limit.
#[test]
fn instruction_limit_triggers_after_33_instructions() {
    let program = "#SET F\r".repeat(33) + "#END\r";
    let (_, outcome) = run(&program, MockHost::default());
    assert_eq!(outcome.reason, StopReason::InstructionLimit);
    assert_eq!(outcome.instructions, 33);
}

// Reference the instruction-limit reason is only set when no other exit
// condition fired (`SRC/OOP.PAS:823-829`); an END on the 33rd instruction is
// a normal end, not an instruction limit.
#[test]
fn end_after_33_instructions_is_not_an_instruction_limit() {
    let program = "#SET F\r".repeat(32) + "#END\r";
    let (_, outcome) = run(&program, MockHost::default());
    assert_eq!(outcome.reason, StopReason::End);
    assert_eq!(outcome.instructions, 33);
}

// Reference the instruction-limit reason is suppressed when the pass stopped
// or repeated (`SRC/OOP.PAS:823-829`). `#IDLE` on the 33rd instruction is a
// normal stop, not an instruction limit.
#[test]
fn idle_after_33_instructions_is_not_an_instruction_limit() {
    let program = "#SET F\r".repeat(32) + "#IDLE\r";
    let (_, outcome) = run(&program, MockHost::default());
    assert_eq!(outcome.reason, StopReason::Stopped);
    assert_eq!(outcome.instructions, 33);
}

// Reference the instruction-limit reason is suppressed when the pass replaced
// the stat (`SRC/OOP.PAS:823-829`). `#BECOME` on the 33rd instruction is a
// normal replacement, not an instruction limit.
#[test]
fn become_after_33_instructions_is_not_an_instruction_limit() {
    let program = "#SET F\r".repeat(32) + "#BECOME LION\r";
    let (_, outcome) = run(&program, MockHost::default());
    assert_eq!(outcome.reason, StopReason::Replaced);
    assert_eq!(outcome.instructions, 33);
}

// Reference `GetColorForTileMatch` (`SRC/OOP.PAS:377-405`) treats color 0 as a
// wildcard and otherwise requires the same element and color. The interpreter's
// default matcher is the host fallback used when a host does not override it.
#[test]
fn default_tile_matching_requires_the_element_and_color() {
    assert!(tile_matches(Tile::new(7, 5), Tile::new(7, 0)));
    assert!(tile_matches(Tile::new(7, 5), Tile::new(7, 5)));
    assert!(!tile_matches(Tile::new(7, 5), Tile::new(7, 6)));
    assert!(!tile_matches(Tile::new(5, 0), Tile::new(7, 0)));
    assert!(!tile_matches(Tile::new(5, 5), Tile::new(7, 5)));
}
