use std::collections::{HashMap, HashSet};

use super::*;

#[derive(Debug)]
pub(super) struct MockHost {
    pub(super) messages: Vec<String>,
    pub(super) oop_errors: Vec<String>,
    pub(super) texts: Vec<(Option<String>, Vec<String>)>,
    pub(super) flags: HashSet<String>,
    pub(super) blocked: HashSet<(i16, i16)>,
    pub(super) pushes: Vec<(i16, i16, i16, i16)>,
    pub(super) shots: Vec<(StatId, i16, i16, i16, i16, ShotKind)>,
    pub(super) tiles: HashMap<(i16, i16), Tile>,
    pub(super) placed: Vec<(i16, i16, Tile)>,
    pub(super) changes: Vec<(Tile, Tile)>,
    pub(super) items: Vec<(Item, i16, bool)>,
    pub(super) sounds: Vec<String>,
    pub(super) end_game: bool,
    pub(super) player: (i16, i16),
    pub(super) energized: bool,
    pub(super) rng: Vec<i16>,
    pub(super) rng_index: usize,
    pub(super) moved: Vec<(StatId, i16, i16)>,
    pub(super) replaced: Vec<(StatId, Tile)>,
    pub(super) removed: Vec<StatId>,
    pub(super) shifts: Vec<StatId>,
    pub(super) take_allowed: bool,
    /// Stats removed by the next `push` call, simulating a stat-array shift.
    pub(super) push_shifts: Vec<StatId>,
    /// Overrides `OopHost::stat_count` for mid-pass stat materialization.
    pub(super) stat_count_override: Option<usize>,
    /// Runtime objects for stats appended mid-pass.
    pub(super) stat_objects: HashMap<usize, Object>,
    /// Shared-data owners for stats appended mid-pass.
    pub(super) stat_shared: HashMap<usize, usize>,
}

impl Default for MockHost {
    fn default() -> Self {
        Self {
            messages: Vec::new(),
            oop_errors: Vec::new(),
            texts: Vec::new(),
            flags: HashSet::new(),
            blocked: HashSet::new(),
            pushes: Vec::new(),
            shots: Vec::new(),
            tiles: HashMap::new(),
            placed: Vec::new(),
            changes: Vec::new(),
            items: Vec::new(),
            sounds: Vec::new(),
            end_game: false,
            player: (0, 0),
            energized: false,
            rng: Vec::new(),
            rng_index: 0,
            moved: Vec::new(),
            replaced: Vec::new(),
            removed: Vec::new(),
            shifts: Vec::new(),
            take_allowed: true,
            push_shifts: Vec::new(),
            stat_count_override: None,
            stat_objects: HashMap::new(),
            stat_shared: HashMap::new(),
        }
    }
}

impl OopHost for MockHost {
    fn player_position(&self) -> (i16, i16) {
        self.player
    }

    fn energized(&self) -> bool {
        self.energized
    }

    fn random(&mut self, max: i16) -> i16 {
        if max <= 0 || self.rng.is_empty() {
            return 0;
        }
        let value = self.rng[self.rng_index % self.rng.len()];
        self.rng_index += 1;
        value.rem_euclid(max)
    }

    fn is_walkable(&self, x: i16, y: i16) -> bool {
        !self.blocked.contains(&(x, y))
    }

    fn push(&mut self, x: i16, y: i16, dx: i16, dy: i16) {
        self.pushes.push((x, y, dx, dy));
        self.shifts.append(&mut self.push_shifts);
    }

    fn tile_at(&self, x: i16, y: i16) -> Tile {
        self.tiles.get(&(x, y)).copied().unwrap_or_default()
    }

    fn shoot(&mut self, stat: StatId, x: i16, y: i16, dx: i16, dy: i16, kind: ShotKind) -> bool {
        self.shots.push((stat, x, y, dx, dy, kind));
        true
    }

    fn place_tile(&mut self, x: i16, y: i16, tile: Tile) {
        self.placed.push((x, y, tile));
        self.tiles.insert((x, y), tile);
    }

    fn change_tiles(&mut self, from: Tile, to: Tile) {
        self.changes.push((from, to));
        let keys: Vec<(i16, i16)> = self
            .tiles
            .iter()
            .filter(|(_, tile)| tile_matches(**tile, from))
            .map(|(key, _)| *key)
            .collect();
        for key in keys {
            self.tiles.insert(key, to);
        }
    }

    fn give(&mut self, item: Item, amount: i16) -> bool {
        self.items.push((item, amount, false));
        true
    }

    fn take(&mut self, item: Item, amount: i16) -> bool {
        self.items.push((item, amount, true));
        self.take_allowed
    }

    fn play(&mut self, sound: &str) {
        self.sounds.push(sound.to_string());
    }

    fn show_text(&mut self, _stat: StatId, title: Option<&str>, lines: &[String]) {
        self.texts.push((title.map(str::to_string), lines.to_vec()));
    }

    fn message(&mut self, text: &str) {
        self.messages.push(text.to_string());
    }

    fn oop_error(&mut self, message: &str) {
        self.oop_errors.push(message.to_string());
    }

    fn end_game(&mut self) {
        self.end_game = true;
    }

    fn set_flag(&mut self, flag: &str) {
        self.flags.insert(flag.to_string());
    }

    fn clear_flag(&mut self, flag: &str) {
        self.flags.remove(flag);
    }

    fn flag_set(&self, flag: &str) -> bool {
        self.flags.contains(flag)
    }

    fn object_moved(&mut self, stat: StatId, x: i16, y: i16) {
        self.moved.push((stat, x, y));
    }

    fn object_replaced(&mut self, stat: StatId, tile: Tile) {
        self.replaced.push((stat, tile));
        self.shifts.push(stat);
    }

    fn object_removed(&mut self, stat: StatId) {
        self.removed.push(stat);
        self.shifts.push(stat);
    }

    fn take_stat_shifts(&mut self) -> Vec<StatId> {
        std::mem::take(&mut self.shifts)
    }

    fn stat_count(&self) -> usize {
        self.stat_count_override.unwrap_or(0)
    }

    fn stat_object(&self, stat_id: StatId) -> Option<Object> {
        self.stat_objects.get(&stat_id).cloned()
    }

    fn stat_shared_from(&self, stat_id: StatId) -> Option<usize> {
        self.stat_shared.get(&stat_id).copied()
    }
}

pub(super) fn run(program: &str, host: MockHost) -> (Interpreter<MockHost>, RunOutcome) {
    let mut interpreter = Interpreter::new(host);
    let stat = interpreter.add_object(Object::new(0, program, 5, 5));
    let outcome = interpreter.execute(stat).unwrap();
    (interpreter, outcome)
}

/// Runs a test closure on a worker thread and fails if it does not finish.
///
/// Several mutation survivors turn a reference-terminating loop into an
/// infinite loop. A bounded runner turns that hang into a normal test failure,
/// which `cargo mutants` records as caught instead of a timeout.
#[allow(dead_code)] // used by the mutation-triage tests
pub(super) fn run_bounded_with<T, F>(run: F) -> T
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(run());
    });
    receiver
        .recv_timeout(std::time::Duration::from_secs(2))
        .expect("interpreter pass did not terminate")
}

#[allow(dead_code)] // used by the mutation-triage tests
pub(super) fn run_bounded(program: &str, host: MockHost) -> (Interpreter<MockHost>, RunOutcome) {
    let program = program.to_string();
    run_bounded_with(move || run(&program, host))
}

#[test]
fn skips_labels_comments_and_object_names_and_shows_text() {
    let program = "@Greeter\r'comment\r:HELLO\rHello!\r#END\r";
    let (interpreter, outcome) = run(program, MockHost::default());

    assert_eq!(outcome.reason, StopReason::End);
    assert_eq!(outcome.text, vec!["Hello!".to_string()]);
    assert_eq!(interpreter.host().messages, vec!["Hello!".to_string()]);
}

#[test]
fn multiple_text_lines_open_a_text_window() {
    let program = "@Talker\rLine one\rLine two\r#END\r";
    let (interpreter, outcome) = run(program, MockHost::default());

    assert_eq!(
        outcome.text,
        vec!["Line one".to_string(), "Line two".to_string()]
    );
    assert_eq!(
        interpreter.host().texts,
        vec![(
            Some("Talker".to_string()),
            vec!["Line one".to_string(), "Line two".to_string()]
        )]
    );
}

#[test]
fn set_clear_and_if_jump_to_labels() {
    let program = "#SET FLAG\r#IF FLAG THEN YES\rNo\r#END\r:YES\rYes\r#END\r";
    let (interpreter, outcome) = run(program, MockHost::default());

    assert!(interpreter.host().flags.contains("FLAG"));
    assert_eq!(outcome.text, vec!["Yes".to_string()]);
    assert_eq!(interpreter.host().messages, vec!["Yes".to_string()]);
}

#[test]
fn clear_makes_if_false_and_runs_next_line() {
    let program = "#SET FLAG\r#CLEAR FLAG\r#IF FLAG THEN YES\rNo\r#END\r:YES\rYes\r#END\r";
    let (interpreter, _) = run(program, MockHost::default());

    assert!(!interpreter.host().flags.contains("FLAG"));
    assert_eq!(interpreter.host().messages, vec!["No".to_string()]);
}

#[test]
fn if_not_inverts_conditions() {
    let program = "#IF NOT FLAG THEN YES\rNo\r#END\r:YES\rYes\r#END\r";
    let (interpreter, _) = run(program, MockHost::default());
    assert_eq!(interpreter.host().messages, vec!["Yes".to_string()]);
}

#[test]
fn if_alligned_contact_and_blocked_use_host_state() {
    let host = MockHost {
        player: (5, 3),
        ..Default::default()
    };
    let program = "#IF ALLIGNED THEN AL\rNo\r#END\r:AL\rAligned\r#END\r";
    let (interpreter, _) = run(program, host);
    assert_eq!(interpreter.host().messages, vec!["Aligned".to_string()]);

    let host = MockHost {
        player: (5, 6),
        ..Default::default()
    };
    let program = "#IF CONTACT THEN CT\rNo\r#END\r:CT\rContact\r#END\r";
    let (interpreter, _) = run(program, host);
    assert_eq!(interpreter.host().messages, vec!["Contact".to_string()]);

    let mut host = MockHost::default();
    host.blocked.insert((5, 4));
    let program = "#IF BLOCKED N THEN BK\rNo\r#END\r:BK\rBlocked\r#END\r";
    let (interpreter, _) = run(program, host);
    assert_eq!(interpreter.host().messages, vec!["Blocked".to_string()]);
}

#[test]
fn if_energized_and_any_tile() {
    let host = MockHost {
        energized: true,
        ..Default::default()
    };
    let program = "#IF ENERGIZED THEN EN\rNo\r#END\r:EN\rEnergized\r#END\r";
    let (interpreter, _) = run(program, host);
    assert_eq!(interpreter.host().messages, vec!["Energized".to_string()]);

    let mut host = MockHost::default();
    host.tiles.insert((2, 2), Tile::new(7, 0));
    let program = "#IF ANY GEM THEN GEMFOUND\rNo\r#END\r:GEMFOUND\rGem\r#END\r";
    let (interpreter, _) = run(program, host);
    assert_eq!(interpreter.host().messages, vec!["Gem".to_string()]);
}

#[test]
fn send_to_named_object_moves_its_position() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let sender = interpreter.add_object(Object::new(
        0,
        "@Sender\r#SEND Receiver:PING\rAfter\r#END\r",
        1,
        1,
    ));
    let receiver = interpreter.add_object(Object::new(0, "@Receiver\r:PING\rPong\r#END\r", 2, 2));

    let outcome = interpreter.execute(sender).unwrap();
    assert_eq!(outcome.text, vec!["After".to_string()]);
    assert!(interpreter.object(receiver).unwrap().position > 0);

    let outcome = interpreter.execute(receiver).unwrap();
    assert_eq!(outcome.text, vec!["Pong".to_string()]);
    assert_eq!(
        interpreter.host().messages,
        vec!["After".to_string(), "Pong".to_string()]
    );
}

// Reference `OopFindString` (`SRC/OOP.PAS:182-215`) requires the whole
// needle to match and rejects a match when the next byte continues the word
// with `A-Z` or `_`. Digits do not continue a word.
#[test]
fn find_string_requires_a_complete_word() {
    let (partial, underscore, exact, position) = run_bounded_with(|| {
        let mut interpreter = Interpreter::new(MockHost::default());
        let stat = interpreter.add_object(Object::new(0, "@O\r:TOUCH\rMatched\r#END\r", 1, 1));
        let partial = interpreter.send(stat as isize, "TOU", false);
        let underscore = interpreter.send(stat as isize, "TOUCH_", false);
        let exact = interpreter.send(stat as isize, "TOUCH", false);
        let position = interpreter.object(stat).unwrap().position;
        (partial, underscore, exact, position)
    });
    assert!(!partial);
    assert!(!underscore);
    assert!(exact);
    assert!(position > 0);

    let matched = run_bounded_with(|| {
        let mut interpreter = Interpreter::new(MockHost::default());
        let stat = interpreter.add_object(Object::new(0, "@O\r:TOUCH1\rMatched\r#END\r", 1, 1));
        let matched = interpreter.send(stat as isize, "TOUCH", false);
        (matched, interpreter.object(stat).unwrap().position)
    });
    assert!(matched.0);
    assert!(matched.1 > 0);
}

// B6. `OopIterateStat` compares the uppercase `@` name read by
// `OopReadWord` to the target as passed (`SRC/OOP.PAS:217-260`); a mixed-case
// hyperlink target therefore does not match an uppercase object name. Labels
// are limited to the `string[20]` fields in `TXTWIND`/`OopFindLabel`
// (`SRC/TXTWIND.PAS:41`, `315`; `SRC/OOP.PAS:262-301`).
#[test]
fn send_labels_are_case_sensitive_in_dos() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let door = interpreter.add_object(Object::new(0, "@door\r:TOUCH\r#SET SENT\r#END\r", 1, 1));

    assert!(
        !interpreter.send(0, "door:TOUCH", false),
        "a mixed-case hyperlink target must not match @door"
    );
    assert_eq!(interpreter.object(door).unwrap().position, 0);
}

// A `#SEND` target is already uppercased by `OopReadWord`, so the same object
// matches when the label arrives uppercase (`SRC/OOP.PAS:61-79`, `217-260`).
#[test]
fn uppercase_send_targets_match_in_dos() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let door = interpreter.add_object(Object::new(0, "@door\r:TOUCH\r#SET SENT\r#END\r", 1, 1));

    interpreter.send(0, "DOOR:TOUCH", false);
    assert!(interpreter.object(door).unwrap().position > 0);
}

// `OopFindLabel` truncates the message to `string[20]`; a label longer than 20
// characters therefore cannot match, because `OopFindString`'s word-boundary
// check sees the 21st character (`SRC/OOP.PAS:262-301`, `SRC/TXTWIND.PAS:41`;
// B6). Exactly 20 characters still matches.
#[test]
fn send_labels_are_truncated_to_twenty_characters_in_dos() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let short = interpreter.add_object(Object::new(
        0,
        "@SHORT\r:ABCDEFGHIJKLMNOPQRST\rMatched\r#END\r",
        1,
        1,
    ));
    let long = interpreter.add_object(Object::new(
        0,
        "@LONG\r:ABCDEFGHIJKLMNOPQRSTUV\rMatched\r#END\r",
        2,
        2,
    ));

    interpreter.send(0, "SHORT:ABCDEFGHIJKLMNOPQRST", false);
    assert!(interpreter.object(short).unwrap().position > 0);

    interpreter.send(0, "LONG:ABCDEFGHIJKLMNOPQRSTUV", false);
    assert_eq!(
        interpreter.object(long).unwrap().position,
        0,
        "the 22-character label is truncated to 20 and must not match"
    );
}

#[test]
fn send_all_others_and_self_respect_target_lookup() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let self_stat = interpreter.add_object(Object::new(
        0,
        "@Self\r:SELFMSG\rSelf\r#END\r:PING\rPing\r#END\r",
        1,
        1,
    ));
    let other_a = interpreter.add_object(Object::new(0, "@OtherA\r:PING\rA\r#END\r", 2, 2));
    let other_b = interpreter.add_object(Object::new(0, "@OtherB\r:PING\rB\r#END\r", 3, 3));

    interpreter.send(self_stat as isize, "ALL:PING", false);
    assert!(interpreter.object(self_stat).unwrap().position > 0);
    assert!(interpreter.object(other_a).unwrap().position > 0);
    assert!(interpreter.object(other_b).unwrap().position > 0);

    interpreter.object_mut(self_stat).unwrap().position = 0;
    interpreter.object_mut(other_a).unwrap().position = 0;
    interpreter.object_mut(other_b).unwrap().position = 0;
    interpreter.send(self_stat as isize, "OTHERS:PING", false);
    assert_eq!(interpreter.object(self_stat).unwrap().position, 0);
    assert!(interpreter.object(other_a).unwrap().position > 0);
    assert!(interpreter.object(other_b).unwrap().position > 0);

    interpreter.object_mut(self_stat).unwrap().position = 0;
    interpreter.send(self_stat as isize, "SELF:SELFMSG", false);
    assert!(interpreter.object(self_stat).unwrap().position > 0);
}

#[test]
fn locks_block_world_and_other_sends_but_not_self() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let locked = interpreter.add_object(Object::new(0, "@Locked\r:PING\rPing\r#END\r", 1, 1));
    interpreter.object_mut(locked).unwrap().locked = true;

    assert!(interpreter.send(locked as isize, "PING", false));
    assert!(!interpreter.send(-(locked as isize), "PING", false));

    let sender = interpreter.add_object(Object::new(0, "@Sender\r#SEND Locked:PING\r#END\r", 2, 2));
    interpreter.object_mut(locked).unwrap().position = 0;
    interpreter.execute(sender).unwrap();
    assert_eq!(interpreter.object(locked).unwrap().position, 0);

    interpreter.object_mut(locked).unwrap().position = 0;
    // `OopReadWord` uppercases `#SEND` targets; this direct call models that
    // uppercase label (B6 target lookup is case-sensitive).
    interpreter.send(sender as isize, "LOCKED:PING", true);
    assert!(interpreter.object(locked).unwrap().position > 0);
}

#[test]
fn zap_and_restore_switch_between_duplicate_labels() {
    let program = concat!(
        "@Zapper\r",
        ":TOUCH\r",
        "First\r",
        "#ZAP TOUCH\r",
        "#END\r",
        ":TOUCH\r",
        "Second\r",
        "#RESTORE TOUCH\r",
        "#END\r",
    );
    let mut interpreter = Interpreter::new(MockHost::default());
    let stat = interpreter.add_object(Object::new(0, program, 1, 1));

    interpreter.execute(stat).unwrap();
    assert_eq!(interpreter.host().messages, vec!["First".to_string()]);
    // Reference `#ZAP` only finds the first matching label in the source
    // stat (`SRC/OOP.PAS:702-711`, `262-301`).
    assert!(!interpreter.object(stat).unwrap().labels[0].enabled);
    assert!(interpreter.object(stat).unwrap().labels[1].enabled);

    interpreter.send(stat as isize, "TOUCH", false);
    interpreter.execute(stat).unwrap();
    assert_eq!(
        interpreter.host().messages,
        vec!["First".to_string(), "Second".to_string()]
    );
    assert!(interpreter.object(stat).unwrap().labels[0].enabled);
    assert!(interpreter.object(stat).unwrap().labels[1].enabled);

    interpreter.send(stat as isize, "TOUCH", false);
    interpreter.execute(stat).unwrap();
    assert_eq!(
        interpreter.host().messages,
        vec![
            "First".to_string(),
            "Second".to_string(),
            "First".to_string()
        ]
    );
}

// Reference: `OopIterateStat` writes the matched object's `@` name into the
// global `OopWord` (`SRC/OOP.PAS:217-260`). `#ZAP` passes `OopWord` to
// `OopFindLabel` on each iteration (`SRC/OOP.PAS:702-711`), so after the
// first `object:label` match the next lookup searches for the object name
// and stops instead of zapping every same-named object.
#[test]
fn zap_with_an_object_target_stops_after_the_first_match() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let zapper = interpreter.add_object(Object::new(
        0,
        "@Zapper\r:TOUCH\r#ZAP OTHER:TOUCH\r#END\r",
        1,
        1,
    ));
    let other_a = interpreter.add_object(Object::new(0, "@Other\r:TOUCH\r#END\r", 2, 2));
    let other_b = interpreter.add_object(Object::new(0, "@Other\r:TOUCH\r#END\r", 3, 3));

    interpreter.execute(zapper).unwrap();

    assert!(!interpreter.object(other_a).unwrap().labels[0].enabled);
    // Without the `OopWord` clobber the port would keep using
    // `OTHER:TOUCH` and zap this second match too.
    assert!(interpreter.object(other_b).unwrap().labels[0].enabled);
}

// Reference: `#ZAP RESTART` rewrites byte 1 of the program (`SRC/OOP.PAS:288-290`,
// `706-710`), so `@door` becomes `@'oor` and no longer matches a `door` lookup.
// The port updates the program byte but keeps the cached `Object.name`
// (`src/oop/interpreter.rs:773-790`), so a later `#SEND door:...` still finds it.
#[test]
fn zap_restart_renames_the_object_in_dos() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let door = interpreter.add_object(Object::new(
        0,
        "@door\r#ZAP RESTART\r#END\r:TOUCH\r#SET SENT\r#END\r",
        1,
        1,
    ));
    let sender = interpreter.add_object(Object::new(0, "@Sender\r#SEND door:TOUCH\r#END\r", 2, 2));

    interpreter.execute(door).unwrap();
    interpreter.execute(sender).unwrap();
    interpreter.execute(door).unwrap();

    assert!(
        !interpreter.host().flags.contains("SENT"),
        "DOS's renamed @'oor must not match the later `door` send"
    );
}

// Reference: when the matched object precedes the zapper, the clobbered
// name makes the next no-colon lookup search the zapper's own program for
// `:object` (`SRC/OOP.PAS:217-301`, `702-711`).
#[test]
fn zap_with_an_object_target_zaps_the_source_label_named_after_the_object() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let other = interpreter.add_object(Object::new(0, "@Other\r:TOUCH\r#END\r", 1, 1));
    let zapper = interpreter.add_object(Object::new(
        0,
        "@Zapper\r:TOUCH\r#ZAP OTHER:TOUCH\r#END\r:OTHER\r#END\r",
        2,
        2,
    ));

    interpreter.execute(zapper).unwrap();

    assert!(!interpreter.object(other).unwrap().labels[0].enabled);
    assert!(!interpreter.object(zapper).unwrap().labels[1].enabled);
    assert!(interpreter.object(zapper).unwrap().labels[0].enabled);
}

// Reference: the `#RESTORE` inner scan uses the global `OopWord`
// (`SRC/OOP.PAS:718-724`), which a named lookup has clobbered with the
// object's name, so only the first zapped label is restored.
#[test]
fn restore_with_an_object_target_restores_only_the_first_label() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let restorer = interpreter.add_object(Object::new(
        0,
        "@Restorer\r#RESTORE OTHER:TOUCH\r#END\r",
        1,
        1,
    ));
    let other = interpreter.add_object(Object::new(
        0,
        "@Other\r'TOUCH\rFirst\r#END\r'TOUCH\rSecond\r#END\r",
        2,
        2,
    ));

    interpreter.execute(restorer).unwrap();

    let program = &interpreter.object(other).unwrap().program;
    // The first `'TOUCH` starts at offset 7; the second starts at 25.
    assert_eq!(program[7], b':');
    assert_eq!(program[25], b'\'');
}

// Reference: `OopFindString` rejects a match only when the next character is
// `A..Z` or `_`; digits do not continue a label word (`SRC/OOP.PAS:182-215`).
// Wiki `Label`: `only1` matches `:only1`, `:only11`, and `:only12`.
#[test]
fn send_ignores_trailing_digits_in_labels() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let target = interpreter.add_object(Object::new(0, "@Target\r:only11\rHit\r#END\r", 1, 1));

    assert!(interpreter.send(target as isize, "ONLY1", false));
    assert!(
        interpreter.object(target).unwrap().position > 0,
        "send ONLY1 must match :only11"
    );
}

#[test]
fn send_rejects_a_label_that_continues_with_a_letter_or_underscore() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let letter = interpreter.add_object(Object::new(0, "@Letter\r:toucha\rHit\r#END\r", 1, 1));
    let underscore =
        interpreter.add_object(Object::new(0, "@Underscore\r:touch_1\rHit\r#END\r", 2, 2));

    assert!(!interpreter.send(letter as isize, "TOUCH", false));
    assert_eq!(interpreter.object(letter).unwrap().position, 0);
    assert!(!interpreter.send(underscore as isize, "TOUCH", false));
    assert_eq!(interpreter.object(underscore).unwrap().position, 0);
}

// Reference: `#RESTORE`'s inner exact scan uses `#13#39 + OopWord + #13`
// (`SRC/OOP.PAS:712-724`), so a numeric label query restores only the first
// occurrence even though the outer `OopFindLabel` accepts trailing digits.
// Wiki `Label` records this exception.
#[test]
fn restore_numeric_label_only_restores_the_first_occurrence() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let stat = interpreter.add_object(Object::new(
        0,
        "@Restorer\r#RESTORE TOUCH\r#END\r'TOUCH1\rFirst\r#END\r'TOUCH1\rSecond\r#END\r",
        1,
        1,
    ));

    interpreter.execute(stat).unwrap();

    let program = &interpreter.object(stat).unwrap().program;
    assert_eq!(
        program
            .windows(b"\r:TOUCH1".len())
            .filter(|window| *window == b"\r:TOUCH1")
            .count(),
        1,
        "only the first `'TOUCH1` becomes `:TOUCH1`"
    );
    assert_eq!(
        program
            .windows(b"\r'TOUCH1".len())
            .filter(|window| *window == b"\r'TOUCH1")
            .count(),
        1,
        "the second `'TOUCH1` stays zapped"
    );
}

#[test]
fn restore_numeric_label_restores_all_occurrences_when_the_query_is_exact() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let stat = interpreter.add_object(Object::new(
        0,
        "@Restorer\r#RESTORE TOUCH1\r#END\r'TOUCH1\r#END\r'TOUCH1\r#END\r",
        1,
        1,
    ));

    interpreter.execute(stat).unwrap();

    let program = &interpreter.object(stat).unwrap().program;
    assert_eq!(
        program
            .windows(b"\r:TOUCH1".len())
            .filter(|window| *window == b"\r:TOUCH1")
            .count(),
        2,
        "an exact numeric query restores every `'TOUCH1`"
    );
    assert!(
        !program
            .windows(b"\r'TOUCH1".len())
            .any(|window| window == b"\r'TOUCH1"),
        "no zapped `'TOUCH1` remains"
    );
}

// Reference: the inner exact scan uses `OopFindString(#13#39 + OopWord + #13)`
// (`SRC/OOP.PAS:718-724`). After matching the trailing `#13`, `OopFindString`
// rejects the match when the next byte is `A..Z` or `_` (`SRC/OOP.PAS:200-208`),
// so an exact numeric restore skips a label whose following line starts with a
// letter and still restores later exact labels.
#[test]
fn restore_numeric_label_skips_a_label_followed_by_a_letter() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let stat = interpreter.add_object(Object::new(
        0,
        "@Restorer\r#RESTORE TOUCH1\r#END\r'TOUCH1\r#END\r'TOUCH1\rAlpha\r#END\r'TOUCH1\r#END\r",
        1,
        1,
    ));

    interpreter.execute(stat).unwrap();

    let program = &interpreter.object(stat).unwrap().program;
    assert_eq!(
        program
            .windows(b"\r:TOUCH1".len())
            .filter(|window| *window == b"\r:TOUCH1")
            .count(),
        2,
        "the first and third exact labels are restored"
    );
    assert_eq!(
        program
            .windows(b"\r'TOUCH1".len())
            .filter(|window| *window == b"\r'TOUCH1")
            .count(),
        1,
        "the middle label followed by `Alpha` stays zapped"
    );
}

#[test]
fn restart_rewinds_to_the_top() {
    let program = "@Looper\r#IF NOT DONE THEN START\r#END\r:START\r#SET DONE\r#RESTART\r";
    let (interpreter, outcome) = run(program, MockHost::default());
    assert_eq!(outcome.reason, StopReason::End);
    assert!(interpreter.host().flags.contains("DONE"));
}

// Reference `OopFindLabel` returns position 0 for the `RESTART` pseudo-label
// (`SRC/OOP.PAS:288-298`), including a no-target send to the source stat.
#[test]
fn send_restart_rewinds_the_target() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let target = interpreter.add_object(Object::new(0, "@T\r:TOP\rFirst\r#END\r", 1, 1));
    interpreter.object_mut(target).unwrap().position = 5;
    assert!(interpreter.send(target as isize, "RESTART", false));
    assert_eq!(interpreter.object(target).unwrap().position, 0);
}

#[test]
fn go_moves_and_blocks_with_repeat() {
    let (interpreter, outcome) = run("#GO E\r#END\r", MockHost::default());
    assert_eq!(outcome.reason, StopReason::Stopped);
    assert_eq!(interpreter.object(1).unwrap().x, 6);
    assert_eq!(interpreter.object(1).unwrap().y, 5);
    assert_eq!(interpreter.host().moved, vec![(1, 6, 5)]);

    let mut host = MockHost::default();
    host.blocked.insert((5, 4));
    let (interpreter, outcome) = run("#GO N\r#END\r", host);
    assert_eq!(outcome.reason, StopReason::RepeatNextTick);
    assert_eq!(interpreter.object(1).unwrap().y, 5);
    assert_eq!(interpreter.host().pushes, vec![(5, 4, 0, -1)]);
}

#[test]
fn try_continues_to_next_command_when_blocked() {
    let mut host = MockHost::default();
    host.blocked.insert((5, 4));
    let (interpreter, _) = run("#TRY N\r#SET TRIED\r#END\r", host);
    assert!(interpreter.host().flags.contains("TRIED"));
    assert_eq!(interpreter.object(1).unwrap().y, 5);
}

#[test]
fn walk_sets_step_and_direction_modifiers_resolve() {
    let (interpreter, _) = run("#WALK S\r#END\r", MockHost::default());
    let object = interpreter.object(1).unwrap();
    assert_eq!((object.step_x, object.step_y), (0, 1));

    let (interpreter, _) = run("#GO CW NORTH\r#END\r", MockHost::default());
    assert_eq!(
        (
            interpreter.object(1).unwrap().x,
            interpreter.object(1).unwrap().y
        ),
        (6, 5)
    );

    let (interpreter, _) = run("#GO CCW NORTH\r#END\r", MockHost::default());
    assert_eq!(
        (
            interpreter.object(1).unwrap().x,
            interpreter.object(1).unwrap().y
        ),
        (4, 5)
    );

    let (interpreter, _) = run("#GO OPP NORTH\r#END\r", MockHost::default());
    assert_eq!(
        (
            interpreter.object(1).unwrap().x,
            interpreter.object(1).unwrap().y
        ),
        (5, 6)
    );
}

// Reference `OopParseDirection` (`SRC/OOP.PAS:114-173`): `RNDNS` picks a
// vertical direction, `RNDNE` picks a north/east direction, `RNDP` swaps
// the parsed axes and flips one of them, and `FLOW` reuses the stored step.
#[test]
fn direction_modifiers_cover_rndns_rndne_rndp_and_flow() {
    let host = MockHost {
        rng: vec![1],
        ..Default::default()
    };
    let (interpreter, _) = run("#GO RNDNS\r#END\r", host);
    assert_eq!(
        (
            interpreter.object(1).unwrap().x,
            interpreter.object(1).unwrap().y
        ),
        (5, 6)
    );

    let host = MockHost {
        rng: vec![0],
        ..Default::default()
    };
    let (interpreter, _) = run("#GO RNDNE\r#END\r", host);
    assert_eq!(
        (
            interpreter.object(1).unwrap().x,
            interpreter.object(1).unwrap().y
        ),
        (5, 4)
    );

    // Inner `N` parses to (0, -1); the swapped axes make (dx, dy) = (-1, 0),
    // then `Random(2) = 0` negates dx to (1, 0).
    let host = MockHost {
        rng: vec![0],
        ..Default::default()
    };
    let (interpreter, _) = run("#GO RNDP N\r#END\r", host);
    assert_eq!(
        (
            interpreter.object(1).unwrap().x,
            interpreter.object(1).unwrap().y
        ),
        (6, 5)
    );

    let (interpreter, _) = run("#WALK S\r#GO FLOW\r#END\r", MockHost::default());
    assert_eq!(
        (
            interpreter.object(1).unwrap().x,
            interpreter.object(1).unwrap().y
        ),
        (5, 6)
    );
}

#[test]
fn seek_and_random_directions_use_host() {
    let host = MockHost {
        player: (5, 1),
        rng: vec![0],
        ..Default::default()
    };
    let (interpreter, _) = run("#GO SEEK\r#END\r", host);
    assert_eq!(interpreter.object(1).unwrap().y, 4);

    let host = MockHost {
        rng: vec![0],
        ..Default::default()
    };
    let (interpreter, _) = run("#GO RND\r#END\r", host);
    assert_eq!(
        (
            interpreter.object(1).unwrap().x,
            interpreter.object(1).unwrap().y
        ),
        (4, 5)
    );
}

#[test]
fn shoot_and_throwstar_call_the_host() {
    let (interpreter, outcome) = run("#SHOOT E\r#END\r", MockHost::default());
    assert_eq!(outcome.reason, StopReason::Stopped);
    assert_eq!(
        interpreter.host().shots,
        vec![(1, 5, 5, 1, 0, ShotKind::Bullet)]
    );

    let (interpreter, outcome) = run("#THROWSTAR W\r#END\r", MockHost::default());
    assert_eq!(outcome.reason, StopReason::Stopped);
    assert_eq!(
        interpreter.host().shots,
        vec![(1, 5, 5, -1, 0, ShotKind::Star)]
    );
}

#[test]
fn give_take_and_failed_take_continue() {
    let (interpreter, _) = run("#GIVE AMMO 10\r#TAKE GEMS 2\r#END\r", MockHost::default());
    assert_eq!(
        interpreter.host().items,
        vec![(Item::Ammo, 10, false), (Item::Gems, 2, true),]
    );

    let host = MockHost {
        take_allowed: false,
        ..Default::default()
    };
    let (interpreter, outcome) = run("#TAKE GEMS 2\r#END\r", host);
    assert_eq!(outcome.reason, StopReason::End);
    assert_eq!(interpreter.host().items, vec![(Item::Gems, 2, true)]);
}

#[test]
fn put_and_change_route_tiles_to_the_host() {
    let (interpreter, _) = run("#PUT N GEM\r#CHANGE GEM AMMO\r#END\r", MockHost::default());
    assert_eq!(interpreter.host().placed, vec![(5, 4, Tile::new(7, 0))]);
    assert_eq!(
        interpreter.host().changes,
        vec![(Tile::new(7, 0), Tile::new(5, 0))]
    );
}

#[test]
fn put_with_idle_direction_stops_with_bad_put() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let stat = interpreter.add_object(Object::new(0, "#PUT I GEM\r", 5, 5));
    let outcome = interpreter.execute(stat).unwrap();
    assert_eq!(outcome.reason, StopReason::End);
    assert_eq!(interpreter.object(stat).unwrap().position, -1);
    assert_eq!(interpreter.host().oop_errors, vec!["Bad #PUT".to_string()]);
}

#[test]
fn play_endgame_char_cycle_and_idle() {
    let (interpreter, _) = run("#PLAY ABC\r#END\r", MockHost::default());
    assert_eq!(interpreter.host().sounds, vec!["ABC".to_string()]);

    let (interpreter, _) = run("#ENDGAME\r#END\r", MockHost::default());
    assert!(interpreter.host().end_game);

    let (interpreter, _) = run("#CHAR 65\r#CYCLE 7\r#END\r", MockHost::default());
    let object = interpreter.object(1).unwrap();
    assert_eq!(object.ch, 65);
    assert_eq!(object.cycle, 7);

    let (_, outcome) = run("#IDLE\r#END\r", MockHost::default());
    assert_eq!(outcome.reason, StopReason::Stopped);
}

#[test]
fn become_and_die_replace_or_remove_the_object() {
    let (interpreter, outcome) = run("#BECOME LION\r#END\r", MockHost::default());
    assert_eq!(outcome.reason, StopReason::Replaced);
    assert_eq!(interpreter.host().replaced, vec![(1, Tile::new(41, 0))]);
    // `DamageStat` removes the stat; a cycling replacement is appended by
    // the engine's `AddStat`, not by the interpreter
    // (`SRC/OOP.PAS:855-860`, `SRC/GAME.PAS:898-920`).
    assert!(interpreter.object(1).is_none());

    let (interpreter, outcome) = run("#DIE\r#END\r", MockHost::default());
    assert_eq!(outcome.reason, StopReason::Replaced);
    assert_eq!(interpreter.host().removed, vec![1]);
    assert!(interpreter.object(1).is_none());
}

#[test]
fn bind_copies_another_program_and_skips_its_first_line() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let target = interpreter.add_object(Object::new(0, "@Source\r#SET BOUND\r#END\r", 2, 2));
    let binder = interpreter.add_object(Object::new(0, "#BIND SOURCE\r", 1, 1));

    interpreter.execute(binder).unwrap();
    assert!(interpreter.host().flags.contains("BOUND"));
    assert_eq!(
        interpreter.object(binder).unwrap().program,
        interpreter.object(target).unwrap().program
    );
}

#[test]
fn bind_shares_zap_with_the_target() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let target =
        interpreter.add_object(Object::new(0, "@Source\r:TOUCH\r#ZAP TOUCH\r#END\r", 2, 2));
    let binder = interpreter.add_object(Object::new(0, "#BIND SOURCE\r", 1, 1));

    interpreter.execute(binder).unwrap();
    assert_eq!(
        interpreter.object(binder).unwrap().program_group,
        interpreter.object(target).unwrap().program_group
    );

    interpreter.execute(binder).unwrap();
    let binder_program = interpreter.object(binder).unwrap().program.clone();
    let target_program = interpreter.object(target).unwrap().program.clone();
    assert_eq!(binder_program, target_program);
    assert!(binder_program.windows(6).any(|window| window == b"'TOUCH"));
    for stat in [binder, target] {
        let label = interpreter
            .object(stat)
            .unwrap()
            .labels
            .iter()
            .find(|label| label.name.eq_ignore_ascii_case("TOUCH"))
            .expect("TOUCH label");
        assert!(!label.enabled);
    }
}

#[test]
fn bind_leaves_the_old_group_sharing_intact() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let target = interpreter.add_object(Object::new(0, "@Target\r#END\r", 2, 2));
    let old = interpreter.add_object(Object::new(0, "#BIND TARGET\r", 3, 3));
    let binder = interpreter.add_object(Object::new(0, "#BIND TARGET\r", 1, 1));

    // Make the binder and `old` share, then rebind the binder to `target`.
    let old_program = interpreter.object(old).unwrap().program.clone();
    let old_labels = interpreter.object(old).unwrap().labels.clone();
    let old_group = interpreter.object(old).unwrap().program_group;
    {
        let binder_object = interpreter.object_mut(binder).unwrap();
        binder_object.program = old_program;
        binder_object.labels = old_labels;
        binder_object.program_group = old_group;
    }

    assert_eq!(interpreter.object(binder).unwrap().program_group, old_group);

    interpreter.execute(binder).unwrap();
    assert_eq!(
        interpreter.object(binder).unwrap().program_group,
        interpreter.object(target).unwrap().program_group
    );
    assert_eq!(
        interpreter.object(old).unwrap().program_group,
        old_group,
        "rebinding must not drag the old sharers into the new group"
    );
}

// Reference: `OopIterateStat` scans `Board.Stats[1..StatCount]`; `RemoveStat`
// shifts removed stats out of range, so a named `#BIND` cannot match a
// removed object (`SRC/OOP.PAS:242-256`, `SRC/GAME.PAS:927-969`).
#[test]
fn bind_by_name_skips_a_runtime_dead_slot() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let dead = interpreter.add_object(Object::new(0, "@Dead\r#SET DEAD\r#END\r", 3, 3));
    interpreter.object_mut(dead).unwrap().alive = false;
    let binder = interpreter.add_object(Object::new(0, "#BIND DEAD\r", 1, 1));
    let original = interpreter.object(binder).unwrap().program.clone();

    interpreter.execute(binder).unwrap();
    assert_eq!(interpreter.object(binder).unwrap().program, original);
    assert!(!interpreter.host().flags.contains("DEAD"));

    // A live object with the same name still binds.
    let live = interpreter.add_object(Object::new(0, "@Dead\r#SET LIVE\r#END\r", 4, 4));
    let live_binder = interpreter.add_object(Object::new(0, "#BIND DEAD\r", 1, 2));
    interpreter.execute(live_binder).unwrap();
    assert_eq!(
        interpreter.object(live_binder).unwrap().program,
        interpreter.object(live).unwrap().program
    );
    assert!(interpreter.host().flags.contains("LIVE"));
}

// Reference: `ALL` and `OTHERS` iterate only live stats
// (`SRC/OOP.PAS:225-236`); removed stats are shifted out of range
// (`SRC/GAME.PAS:927-969`).
#[test]
fn bind_all_and_others_skip_runtime_dead_slots() {
    let mut interpreter = Interpreter::new(MockHost::default());
    let dead = interpreter.add_object(Object::new(0, "@Dead\r#SET DEAD\r#END\r", 3, 3));
    interpreter.object_mut(dead).unwrap().alive = false;
    let live = interpreter.add_object(Object::new(0, "@Live\r#SET LIVE\r#END\r", 4, 4));

    for command in ["#BIND ALL\r", "#BIND OTHERS\r"] {
        let binder = interpreter.add_object(Object::new(0, command, 1, 1));
        interpreter.execute(binder).unwrap();
        assert_eq!(
            interpreter.object(binder).unwrap().program,
            interpreter.object(live).unwrap().program,
            "expected {command} to bind the live slot"
        );
        assert!(interpreter.host().flags.contains("LIVE"));
    }
}

// Reference: `SELF` resolves to the executing stat and is not affected by
// the dead-slot skip (`SRC/OOP.PAS:237-241`).
#[test]
fn bind_self_selects_the_executing_object() {
    let mut interpreter = Interpreter::new(MockHost::default());
    interpreter.add_object(Object::new(0, "@Other\r#SET OTHER\r#END\r", 4, 4));
    let binder = interpreter.add_object(Object::new(0, "@Binder\r#BIND SELF\r#END\r", 1, 1));
    let original = interpreter.object(binder).unwrap().program.clone();

    let outcome = interpreter.execute(binder).unwrap();
    assert_eq!(interpreter.object(binder).unwrap().program, original);
    assert_eq!(
        interpreter.object(binder).unwrap().name.as_deref(),
        Some("Binder")
    );
    assert!(!interpreter.host().flags.contains("OTHER"));
    // The self-bind restarts the program until the instruction guard stops it.
    assert_eq!(outcome.reason, StopReason::InstructionLimit);
}

// Reference: `OopParseTile` compares the raw `OopWord`, which keeps `:` and
// `_`, to the normalized element/color name (`SRC/OOP.PAS:350-375`), so
// punctuated spellings that the port used to normalize are rejected.
#[test]
fn parse_tile_rejects_punctuated_element_spellings() {
    let mut interpreter = Interpreter::new(MockHost::default());
    for spelling in ["SLIDER_NS", "SLIDER:NS", ":"] {
        let stat = interpreter.add_object(Object::new(0, format!("#BECOME {spelling}\r"), 5, 5));
        assert_eq!(
            interpreter.execute(stat).map(|outcome| outcome.reason),
            Ok(StopReason::End),
            "expected {spelling} to be rejected"
        );
        assert_eq!(
            interpreter.host().oop_errors.last().map(String::as_str),
            Some("Bad #BECOME")
        );
    }

    // The punctuation-free spellings still resolve.
    let stat = interpreter.add_object(Object::new(0, "#BECOME SLIDERNS\r", 5, 5));
    let outcome = interpreter.execute(stat).unwrap();
    assert_eq!(outcome.reason, StopReason::Replaced);
    assert_eq!(interpreter.host().replaced, vec![(stat, Tile::new(25, 0))]);
}

#[test]
fn malformed_programs_return_typed_errors() {
    let mut interpreter = Interpreter::new(MockHost::default());
    // A bad command is a non-fatal `OopError`; the pass ends normally at
    // the program's end.
    let stat = interpreter.add_object(Object::new(0, "#BOGUS\r", 5, 5));
    assert_eq!(
        interpreter.execute(stat).map(|outcome| outcome.reason),
        Ok(StopReason::End)
    );
    assert_eq!(interpreter.object(stat).unwrap().position, -1);

    // `Bad #BECOME` is a non-fatal `OopError` too: the program stops at -1
    // without replacing the object (`SRC/OOP.PAS:40-47`, `733-741`).
    let stat = interpreter.add_object(Object::new(0, "#BECOME NOTATILE\r", 5, 5));
    assert_eq!(
        interpreter.execute(stat).map(|outcome| outcome.reason),
        Ok(StopReason::End)
    );
    assert_eq!(interpreter.object(stat).unwrap().position, -1);
    assert!(interpreter.host().replaced.is_empty());

    assert_eq!(
        interpreter.execute(999),
        Err(OopError::MissingObject("999".to_string()))
    );
}

// Reference: `OopError` sets `DataPos := -1` but the caller continues with
// zeroed locals: `#GO` stops after one cue (its trailing skip reads `#0` at
// -1), `#WALK` zeroes the step, `#PUT` queues two cues, and `#CHANGE` runs the
// second parse after the first failure (`SRC/OOP.PAS:40-47`, `594-596`,
// `606-618`, `641-644`, `738-762`, `812-813`, `825-829`).
#[test]
fn malformed_movement_and_tile_commands_follow_the_reference() {
    // GO: one cue; the zero delta tests the object's own (non-walkable) tile
    // and sets `repeatInsNextTick`, but the trailing skip reads `#0` at -1,
    // so the position stays -1 (`SRC/OOP.PAS:606-618`, `812-813`, `825-829`).
    let mut interpreter = Interpreter::new(MockHost::default());
    interpreter.host_mut().blocked.insert((5, 5));
    let stat = interpreter.add_object(Object::new(0, "#GO X\r#SET AFTER\r", 5, 5));
    let outcome = interpreter.execute(stat).unwrap();
    assert_eq!(outcome.reason, StopReason::RepeatNextTick);
    assert_eq!(interpreter.object(stat).unwrap().position, -1);
    assert!(!interpreter.host().flags.contains("AFTER"));
    assert_eq!(
        interpreter.host().oop_errors,
        vec!["Bad direction".to_string()]
    );

    // WALK: the zero delta zeroes the step and the NUL read ends the pass.
    let mut interpreter = Interpreter::new(MockHost::default());
    let stat = interpreter.add_object(Object::new(0, "#WALK X\r", 5, 5));
    interpreter.object_mut(stat).unwrap().step_x = 3;
    let outcome = interpreter.execute(stat).unwrap();
    assert_eq!(outcome.reason, StopReason::End);
    assert_eq!(interpreter.object(stat).unwrap().step_x, 0);
    assert_eq!(interpreter.object(stat).unwrap().step_y, 0);
    assert_eq!(interpreter.object(stat).unwrap().position, -1);
    assert_eq!(
        interpreter.host().oop_errors,
        vec!["Bad direction".to_string()]
    );

    // PUT bad direction: `Bad direction` then the zero delta's `Bad #PUT`.
    let mut interpreter = Interpreter::new(MockHost::default());
    let stat = interpreter.add_object(Object::new(0, "#PUT X GEM\r", 5, 5));
    let outcome = interpreter.execute(stat).unwrap();
    assert_eq!(outcome.reason, StopReason::End);
    assert_eq!(interpreter.object(stat).unwrap().position, -1);
    assert_eq!(
        interpreter.host().oop_errors,
        vec!["Bad direction".to_string(), "Bad #PUT".to_string()]
    );

    // PUT bad tile: one `Bad #PUT`.
    let mut interpreter = Interpreter::new(MockHost::default());
    let stat = interpreter.add_object(Object::new(0, "#PUT N NOTATILE\r", 5, 5));
    let outcome = interpreter.execute(stat).unwrap();
    assert_eq!(outcome.reason, StopReason::End);
    assert_eq!(interpreter.host().oop_errors, vec!["Bad #PUT".to_string()]);

    // CHANGE bad first tile: after `OopError` sets `DataPos := -1`, the second
    // `OopParseTile` reads `""`, which matches `ElementDefs[0]` (`E_BOARD_EDGE`,
    // `Name = ''`) and returns true, so DOS emits only ONE `Bad #CHANGE` cue
    // (`SRC/OOP.PAS:350-375`, `757-762`).
    let mut interpreter = Interpreter::new(MockHost::default());
    let stat = interpreter.add_object(Object::new(0, "#CHANGE NOTATILE GEM\r", 5, 5));
    let outcome = interpreter.execute(stat).unwrap();
    assert_eq!(outcome.reason, StopReason::End);
    assert_eq!(interpreter.object(stat).unwrap().position, -1);
    assert_eq!(
        interpreter.host().oop_errors,
        vec!["Bad #CHANGE".to_string()]
    );
}

#[test]
fn thirty_third_command_if_chain_runs_movement_in_same_tick_r13_l1() {
    // Reference `SRC/OOP.PAS:554`, `599-604`, `823`: an empty `OopWord` after
    // `#IF` / `#TRY` / `#TAKE` jumps directly to `ReadInstruction`, bypassing
    // the bottom `until ... or (insCount > 32)` check.
    let mut program = String::new();
    for _ in 0..32 {
        program.push_str("#SET A\r");
    }
    program.push_str("#IF A /e\r");

    let mut interpreter = Interpreter::new(MockHost::default());
    let stat = interpreter.add_object(Object::new(0, program.as_str(), 5, 5));
    let outcome = interpreter.execute(stat).unwrap();
    assert_eq!(outcome.reason, StopReason::Stopped);
    let obj = interpreter.object(stat).unwrap();
    assert_eq!(
        (obj.x, obj.y),
        (6, 5),
        "33rd command `#IF A /e` must execute `/e` in the same tick"
    );
}

#[test]
fn thirty_third_command_restart_or_eof_send_halts_at_eof_r13_l7a() {
    // Reference `SRC/OOP.PAS:699-701`, `729-732`, `812-829`: when `#RESTART`
    // or `#SEND RESTART` is the 33rd command at EOF (no trailing CR),
    // `OopReadWord` leaves `OopChar = #0`, `lineFinished = false` skips
    // `OopSkipLine`, `insCount > 32` exits the loop, and `if OopChar = #0`
    // forces `DataPos := -1`.
    let mut restart_prog = String::from("@r\r");
    for _ in 0..32 {
        restart_prog.push_str("#SET A\r");
    }
    restart_prog.push_str("#RESTART");
    let mut interpreter = Interpreter::new(MockHost::default());
    let stat = interpreter.add_object(Object::new(0, restart_prog.as_str(), 5, 5));
    let outcome = interpreter.execute(stat).unwrap();
    assert_eq!(outcome.reason, StopReason::InstructionLimit);
    assert_eq!(interpreter.object(stat).unwrap().position, -1);

    let mut send_restart_prog = String::from("@r\r");
    for _ in 0..32 {
        send_restart_prog.push_str("#SET A\r");
    }
    send_restart_prog.push_str("#SEND RESTART");
    let mut interpreter = Interpreter::new(MockHost::default());
    let stat = interpreter.add_object(Object::new(0, send_restart_prog.as_str(), 5, 5));
    let outcome = interpreter.execute(stat).unwrap();
    assert_eq!(outcome.reason, StopReason::InstructionLimit);
    assert_eq!(interpreter.object(stat).unwrap().position, -1);

    // With a trailing `\r`, `OopChar` is `#13`, so `#RESTART` jumps to 0.
    restart_prog.push('\r');
    let mut interpreter = Interpreter::new(MockHost::default());
    let stat = interpreter.add_object(Object::new(0, restart_prog.as_str(), 5, 5));
    let outcome = interpreter.execute(stat).unwrap();
    assert_eq!(outcome.reason, StopReason::InstructionLimit);
    assert_eq!(interpreter.object(stat).unwrap().position, 0);
}
