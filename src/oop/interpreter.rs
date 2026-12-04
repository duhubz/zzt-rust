use super::parser::{Label, Program};
use super::tokenizer::{
    Direction, Item, OopError, ShotKind, StatId, Tile, color_value, element_id, identifier_word,
    read_char, read_line_to_end, read_value_with_char, read_word_with_char, skip_line,
};
use std::sync::atomic::{AtomicU64, Ordering};

/// Assigns a unique runtime program group. Stats in the same group share one
/// `Data`/`DataLen` in the reference (`SRC/OOP.PAS:791-799`); the port keeps
/// identical byte copies per stat and propagates mutations across the group.
static NEXT_PROGRAM_GROUP: AtomicU64 = AtomicU64::new(1);

/// A ZZT object's program and stat-local state.
#[derive(Debug, Clone)]
pub struct Object {
    pub id: StatId,
    pub name: Option<String>,
    pub program: Vec<u8>,
    pub labels: Vec<Label>,
    /// Runtime shared-data group. `#BIND` joins the target's group, and
    /// `#ZAP`/`#RESTORE` changes propagate to every member
    /// (`SRC/OOP.PAS:702-724`, `791-799`). Loading assigns groups from
    /// negative `DataLen` links; saving writes the earliest live member as the
    /// owner and later members as negative links (`SRC/GAME.PAS:192-208`).
    pub program_group: u64,
    pub x: i16,
    pub y: i16,
    pub step_x: i16,
    pub step_y: i16,
    pub cycle: i16,
    pub ch: u8,
    pub locked: bool,
    /// Raw stat `P2` byte (`SRC/OOP.PAS:508, 725-728`): preserved
    /// verbatim for non-zero values (e.g. a Star's lifetime `P2 = 100` or an
    /// object authored with `P2 = 42`); `#LOCK` writes `1` and `#UNLOCK` writes
    /// `0`.
    pub p2: u8,
    /// Set when OOP execution mutated this stat's fields (`#WALK`/`#CYCLE`/
    /// `#CHAR`/`#LOCK`/`#UNLOCK`/`#BIND`/`position`) so `sync_non_object_objects`
    /// does not wipe the change and `sync_stats` persists it even when
    /// `stat.data.is_empty`.
    pub(crate) oop_dirty: bool,
    pub position: isize,
    pub alive: bool,
}

impl Object {
    pub fn fresh_group() -> u64 {
        NEXT_PROGRAM_GROUP.fetch_add(1, Ordering::Relaxed)
    }

    pub fn new(id: StatId, program: impl Into<Vec<u8>>, x: i16, y: i16) -> Self {
        let program = program.into();
        let parsed = Program::parse(&program);
        Self {
            id,
            name: parsed.object_name,
            program,
            labels: parsed.labels,
            program_group: Self::fresh_group(),
            x,
            y,
            step_x: 0,
            step_y: 0,
            cycle: 3,
            ch: 2,
            locked: false,
            p2: 0,
            oop_dirty: false,
            position: 0,
            alive: true,
        }
    }

    pub fn placeholder(id: StatId) -> Self {
        Self {
            id,
            name: None,
            program: Vec::new(),
            labels: Vec::new(),
            program_group: Self::fresh_group(),
            x: 0,
            y: 0,
            step_x: 0,
            step_y: 0,
            cycle: 0,
            ch: 0,
            locked: false,
            p2: 0,
            oop_dirty: false,
            position: -1,
            alive: true,
        }
    }

    pub fn name_key(&self) -> Option<String> {
        self.name.as_deref().map(identifier_word)
    }
}

/// Why one `OopExecute` pass stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    End,
    Stopped,
    RepeatNextTick,
    Replaced,
    InstructionLimit,
}

/// The result of one interpreter pass over an object's program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutcome {
    pub reason: StopReason,
    pub instructions: usize,
    pub text: Vec<String>,
}

/// Effects the engine will implement. The interpreter never touches the
/// terminal or owns the game loop.
///
/// Methods with defaults are optional callbacks; tests override the ones they
/// need to assert. `board_size`, `player_position`, `is_walkable`, `tile_at`,
/// `flag_set`, `set_flag`, `clear_flag` and `random` should be implemented by
/// the engine.
pub trait OopHost {
    fn board_size(&self) -> (i16, i16) {
        (60, 25)
    }

    fn player_position(&self) -> (i16, i16) {
        (0, 0)
    }

    fn energized(&self) -> bool {
        false
    }

    fn random(&mut self, _max: i16) -> i16 {
        0
    }

    fn is_walkable(&self, _x: i16, _y: i16) -> bool {
        true
    }

    fn push(&mut self, _x: i16, _y: i16, _dx: i16, _dy: i16) {}

    fn tile_at(&self, _x: i16, _y: i16) -> Tile {
        Tile::default()
    }

    /// Matches a board tile against an `#IF ANY` target. The default is raw
    /// color equality; the engine overrides it with `GetColorForTileMatch`
    /// (`SRC/OOP.PAS:377-405`).
    fn tile_matches(&self, found: Tile, target: Tile) -> bool {
        tile_matches(found, target)
    }

    fn shoot(
        &mut self,
        _stat: StatId,
        _x: i16,
        _y: i16,
        _dx: i16,
        _dy: i16,
        _kind: ShotKind,
    ) -> bool {
        false
    }

    fn place_tile(&mut self, _x: i16, _y: i16, _tile: Tile) {}

    fn change_tiles(&mut self, _from: Tile, _to: Tile) {}

    fn give(&mut self, _item: Item, _amount: i16) -> bool {
        true
    }

    fn take(&mut self, _item: Item, _amount: i16) -> bool {
        true
    }

    fn play(&mut self, _sound: &str) {}

    fn show_text(&mut self, _stat: StatId, _title: Option<&str>, _lines: &[String]) {}

    /// Defers a pending `replaceStat` until the blocking text window closes
    /// (`SRC/OOP.PAS:545-552`, `843-860`). The default no-op keeps mock
    /// hosts stateless.
    fn defer_stat_replacement(&mut self, _stat: StatId, _tile: Tile) {}

    /// Whether a blocking text window is open. The object step waits until it
    /// closes (`SRC/ELEMENTS.PAS:936-945`).
    fn text_window_open(&self) -> bool {
        false
    }

    /// Defers the `ElementObjectTick` step until the blocking window and any
    /// link continuation finish (`SRC/ELEMENTS.PAS:936-945`).
    fn defer_object_step(&mut self, _stat: StatId) {}

    fn message(&mut self, _text: &str) {}

    /// `OopError`: display `ERR: <message>` and queue the priority-5 cue
    /// (`SRC/OOP.PAS:40-47`). Called at the point of a malformed command so
    /// the caller can continue with the reference's post-error state.
    fn oop_error(&mut self, _message: &str) {}

    fn end_game(&mut self) {}

    /// Mirrors `GameUpdateSidebar`. `#GIVE`/`#TAKE` call it after the command
    /// branch, including for an invalid item or a zero value; the negative
    /// subtraction path jumps past it (`SRC/OOP.PAS:677-691`).
    fn update_sidebar(&mut self) {}

    fn set_flag(&mut self, _flag: &str) {}

    fn clear_flag(&mut self, _flag: &str) {}

    fn flag_set(&self, _flag: &str) -> bool {
        false
    }

    fn object_moved(&mut self, _stat: StatId, _x: i16, _y: i16) {}

    /// `#CHAR` changes the stat's glyph and redraws its cell
    /// (`SRC/OOP.PAS:781-786`).
    fn object_char_changed(&mut self, _stat: StatId, _ch: u8) {}

    fn object_replaced(&mut self, _stat: StatId, _tile: Tile) {}

    fn object_removed(&mut self, _stat: StatId) {}

    /// Returns stat indices removed by the host since the last call, in removal
    /// order. The interpreter removes the matching runtime objects so
    /// `objects[stat_id]` resolves to the shifted stat, matching
    /// `Board.Stats[statId]` after `RemoveStat` (`SRC/GAME.PAS:965-967`).
    fn take_stat_shifts(&mut self) -> Vec<StatId> {
        Vec::new()
    }

    /// Number of live stats in the host's compact array. The interpreter uses
    /// it to materialize runtime objects for stats appended during a pass.
    fn stat_count(&self) -> usize {
        0
    }

    /// Builds a runtime object for a stat that was appended during a pass.
    fn stat_object(&self, _stat_id: StatId) -> Option<Object> {
        None
    }

    /// The saved shared-data owner of a stat, if any.
    fn stat_shared_from(&self, _stat_id: StatId) -> Option<usize> {
        None
    }
}

/// Owns a board's object programs and runs them against an [`OopHost`].
pub struct Interpreter<H: OopHost> {
    host: H,
    objects: Vec<Object>,
    /// The reference `argTile2` stack local (`SRC/OOP.PAS:539`, `760-771`).
    /// A failed second `#CHANGE` parse keeps the previous element and the
    /// color parsed before the failure; DOS reads 0 (empty) on a fresh stack.
    last_change_tile: Tile,
}

impl<H: OopHost> Interpreter<H> {
    /// Creates an interpreter with stat 0 as the player placeholder.
    pub fn new(host: H) -> Self {
        Self {
            host,
            objects: vec![Object::placeholder(0)],
            last_change_tile: Tile::default(),
        }
    }

    pub fn with_objects(host: H, objects: Vec<Object>) -> Self {
        Self {
            host,
            objects,
            last_change_tile: Tile::default(),
        }
    }

    pub fn host(&self) -> &H {
        &self.host
    }

    pub fn host_mut(&mut self) -> &mut H {
        &mut self.host
    }

    pub fn objects(&self) -> &[Object] {
        &self.objects
    }

    pub fn object(&self, id: StatId) -> Option<&Object> {
        self.objects.get(id)
    }

    pub fn object_mut(&mut self, id: StatId) -> Option<&mut Object> {
        self.objects.get_mut(id)
    }

    /// Returns the carried `argTile2` local (`SRC/OOP.PAS:539`, `760-771`).
    pub fn last_change_tile(&self) -> Tile {
        self.last_change_tile
    }

    /// Restores the carried `argTile2` local across a hyperlink `goto
    /// StartParsing` continuation within the same `OopExecute` frame
    /// (`SRC/OOP.PAS:539`, `847-849`).
    pub fn set_last_change_tile(&mut self, tile: Tile) {
        self.last_change_tile = tile;
    }

    /// Adds an object and returns its assigned stat ID.
    pub fn add_object(&mut self, mut object: Object) -> StatId {
        object.id = self.objects.len();
        let id = object.id;
        self.objects.push(object);
        id
    }

    /// Runs one `OopExecute` pass for `stat_id`.
    pub fn execute(&mut self, stat_id: StatId) -> Result<RunOutcome, OopError> {
        let mut executor = Executor {
            objects: &mut self.objects,
            host: &mut self.host,
            oop_char: 0,
            last_change_tile: &mut self.last_change_tile,
        };
        let result = executor.run(stat_id);
        match result {
            Ok(outcome) => Ok(outcome),
            Err(error) => {
                if let Some(object) = self.objects.get_mut(stat_id) {
                    object.position = -1;
                }
                Err(error)
            }
        }
    }

    /// Sends a label to one or more objects, mirroring `OopSend`.
    ///
    /// Positive `stat_id` values come from objects (self is never blocked by
    /// its own lock); negative values come from world events (self respects
    /// its lock). Returns whether the source stat received the label.
    pub fn send(&mut self, stat_id: isize, label: &str, ignore_lock: bool) -> bool {
        let mut executor = Executor {
            objects: &mut self.objects,
            host: &mut self.host,
            oop_char: 0,
            last_change_tile: &mut self.last_change_tile,
        };
        executor.send(stat_id, label, ignore_lock)
    }

    pub fn send_to(&mut self, stat_id: isize, label: &str) -> bool {
        self.send(stat_id, label, false)
    }

    pub fn tick(&mut self, stat_id: StatId) -> Result<RunOutcome, OopError> {
        self.execute(stat_id)
    }
}

struct Executor<'a, H: OopHost> {
    objects: &'a mut Vec<Object>,
    host: &'a mut H,
    /// Mirrors the reference global `OopChar` (`SRC/OOP.PAS:49-79`, `185-215`,
    /// `245-251`, `694`, `828-829`), updated by every `OopReadChar`-based read.
    oop_char: u8,
    /// The reference `argTile2` stack local (`SRC/OOP.PAS:539`, `760-771`),
    /// scoped to an `OopExecute` frame (including hyperlink `goto StartParsing`
    /// continuations).
    last_change_tile: &'a mut Tile,
}

impl<H: OopHost> Executor<'_, H> {
    fn max_stat(&self) -> isize {
        self.objects.len().saturating_sub(1) as isize
    }

    fn object_pos(&self, stat: StatId) -> (i16, i16) {
        self.objects
            .get(stat)
            .map(|object| (object.x, object.y))
            .unwrap_or((0, 0))
    }

    /// Removes the runtime objects for stats the host shifted out, keeping
    /// `objects[stat_id]` aligned with `Board.Stats[stat_id]`. This is what
    /// makes a `#CHANGE`/`#PUT` that destroys an earlier stat continue on the
    /// shifted stat's program (the Lion/Wardrobe glitch, DIV-147).
    fn apply_stat_shifts(&mut self, stat_id: StatId) -> bool {
        let shifts = self.host.take_stat_shifts();
        let mut replaced_slot = false;
        for removed in shifts {
            if removed <= stat_id {
                replaced_slot = true;
            }
            if removed < self.objects.len() {
                self.objects.remove(removed);
            }
        }
        for (index, object) in self.objects.iter_mut().enumerate() {
            object.id = index;
        }
        // Stats appended mid-pass (`#PUT`/`#CHANGE` cycling targets, `#BECOME`)
        // are visible to `#SEND`/`#BIND`/`ALL` in the reference because they are
        // already in `Board.Stats`. Materialize placeholder runtime objects now.
        let stat_count = self.host.stat_count();
        while self.objects.len() < stat_count {
            let index = self.objects.len();
            let Some(mut object) = self.host.stat_object(index) else {
                break;
            };
            if let Some(target) = self.host.stat_shared_from(index)
                && let Some(owner) = self.objects.get(target)
            {
                object.program_group = owner.program_group;
            }
            object.id = index;
            self.objects.push(object);
        }
        replaced_slot
    }

    fn read_char(&mut self, stat: StatId, pos: &mut isize) -> u8 {
        let ch = self
            .objects
            .get(stat)
            .map_or(0, |object| read_char(&object.program, pos));
        self.oop_char = ch;
        ch
    }

    fn read_word(&mut self, stat: StatId, pos: &mut isize) -> String {
        let (word, ch) = self
            .objects
            .get(stat)
            .map(|object| read_word_with_char(&object.program, pos))
            .unwrap_or_default();
        self.oop_char = ch;
        word
    }

    /// Mirrors `OopError` (`SRC/OOP.PAS:40-47`): calls `DisplayMessage` +
    /// `SoundQueue`, applies any stat shift caused by removing an earlier
    /// `(0, 0)` message timer, and sets `Board.Stats[statId].DataPos := -1`.
    fn oop_error(&mut self, stat_id: StatId, pos: &mut isize, message: &str) {
        self.host.oop_error(message);
        self.apply_stat_shifts(stat_id);
        *pos = -1;
        if let Some(object) = self.objects.get_mut(stat_id) {
            object.position = -1;
            object.oop_dirty = true;
        }
    }

    /// Mirrors `OopReadDirection` (`SRC/OOP.PAS:179-184`): a failed parse
    /// calls `OopError`, which sets `DataPos := -1` through the `var position`
    /// alias (`:40-47`), and leaves the zero deltas from `OopParseDirection`'s
    /// fallback branch (`:170-174`). The caller then continues with them.
    fn read_direction(&mut self, stat: StatId, pos: &mut isize) -> Direction {
        let word = self.read_word(stat, pos);
        match self.parse_direction(&word, stat, pos) {
            Ok(direction) => direction,
            Err(error) => {
                self.oop_error(stat, pos, &error.reference_message());
                Direction::IDLE
            }
        }
    }

    fn read_value(&mut self, stat: StatId, pos: &mut isize) -> i16 {
        let (value, ch) = self
            .objects
            .get(stat)
            .map(|object| read_value_with_char(&object.program, pos))
            .unwrap_or((-1, 0));
        self.oop_char = ch;
        value
    }

    fn skip_line(&mut self, stat: StatId, pos: &mut isize) -> u8 {
        let ch = self
            .objects
            .get(stat)
            .map_or(0, |object| skip_line(&object.program, pos));
        self.oop_char = ch;
        ch
    }

    fn read_line_to_end(&mut self, stat: StatId, pos: &mut isize) -> (String, u8) {
        let (line, ch) = self
            .objects
            .get(stat)
            .map(|object| read_line_to_end(&object.program, pos))
            .unwrap_or_default();
        self.oop_char = ch;
        (line, ch)
    }

    fn move_object(&mut self, stat: StatId, x: i16, y: i16) {
        if let Some(object) = self.objects.get_mut(stat) {
            object.x = x;
            object.y = y;
        }
        self.host.object_moved(stat, x, y);
    }

    fn parse_direction(
        &mut self,
        word: &str,
        stat: StatId,
        pos: &mut isize,
    ) -> Result<Direction, OopError> {
        match word {
            "N" | "NORTH" => Ok(Direction { dx: 0, dy: -1 }),
            "S" | "SOUTH" => Ok(Direction { dx: 0, dy: 1 }),
            "E" | "EAST" => Ok(Direction { dx: 1, dy: 0 }),
            "W" | "WEST" => Ok(Direction { dx: -1, dy: 0 }),
            "I" | "IDLE" => Ok(Direction::IDLE),
            "SEEK" => {
                let (player_x, player_y) = self.host.player_position();
                let (x, y) = self.object_pos(stat);
                let mut dx = 0;
                let mut dy = 0;
                if self.host.random(2) < 1 || player_y == y {
                    dx = (player_x - x).signum();
                }
                if dx == 0 {
                    dy = (player_y - y).signum();
                }
                if self.host.energized() {
                    dx = -dx;
                    dy = -dy;
                }
                Ok(Direction { dx, dy })
            }
            "FLOW" => {
                let (dx, dy) = self
                    .objects
                    .get(stat)
                    .map(|object| (object.step_x, object.step_y))
                    .unwrap_or((0, 0));
                Ok(Direction { dx, dy })
            }
            "RND" => {
                let dx = self.host.random(3) - 1;
                let dy = if dx == 0 {
                    self.host.random(2) * 2 - 1
                } else {
                    0
                };
                Ok(Direction { dx, dy })
            }
            "RNDNS" => Ok(Direction {
                dx: 0,
                dy: self.host.random(2) * 2 - 1,
            }),
            "RNDNE" => {
                let dx = self.host.random(2);
                Ok(Direction {
                    dx,
                    dy: if dx == 0 { -1 } else { 0 },
                })
            }
            "CW" => {
                let inner_word = self.read_word(stat, pos);
                let inner = self.parse_direction(&inner_word, stat, pos)?;
                Ok(Direction {
                    dx: -inner.dy,
                    dy: inner.dx,
                })
            }
            "CCW" => {
                let inner_word = self.read_word(stat, pos);
                let inner = self.parse_direction(&inner_word, stat, pos)?;
                Ok(Direction {
                    dx: inner.dy,
                    dy: -inner.dx,
                })
            }
            "RNDP" => {
                let inner_word = self.read_word(stat, pos);
                let inner = self.parse_direction(&inner_word, stat, pos)?;
                let mut dx = inner.dy;
                let mut dy = inner.dx;
                if self.host.random(2) == 0 {
                    dx = -dx;
                } else {
                    dy = -dy;
                }
                Ok(Direction { dx, dy })
            }
            "OPP" => {
                let inner_word = self.read_word(stat, pos);
                let inner = self.parse_direction(&inner_word, stat, pos)?;
                Ok(Direction {
                    dx: -inner.dx,
                    dy: -inner.dy,
                })
            }
            _ => Err(OopError::BadDirection(word.to_string())),
        }
    }

    /// `OopParseTile` (`SRC/OOP.PAS:350-375`). The color word is stored before
    /// the element lookup, so a failed parse still reports the parsed color
    /// while the caller's element stays stale.
    fn parse_tile_with_color(
        &mut self,
        stat: StatId,
        pos: &mut isize,
    ) -> (Tile, Result<(), OopError>) {
        let mut word = self.read_word(stat, pos);
        let mut color = 0;
        if let Some(value) = color_value(&word) {
            color = value;
            word = self.read_word(stat, pos);
        }
        match element_id(&word) {
            Some(element) => (Tile { element, color }, Ok(())),
            None => (
                Tile { element: 0, color },
                Err(OopError::BadObjectKind(word)),
            ),
        }
    }

    fn parse_tile(&mut self, stat: StatId, pos: &mut isize) -> Result<Tile, OopError> {
        let (tile, result) = self.parse_tile_with_color(stat, pos);
        result.map(|()| tile)
    }

    fn check_condition(
        &mut self,
        word: &str,
        stat: StatId,
        pos: &mut isize,
    ) -> Result<bool, OopError> {
        match word {
            "NOT" => {
                let next = self.read_word(stat, pos);
                Ok(!self.check_condition(&next, stat, pos)?)
            }
            "ALLIGNED" => {
                let (x, y) = self.object_pos(stat);
                let (player_x, player_y) = self.host.player_position();
                Ok(x == player_x || y == player_y)
            }
            "CONTACT" => {
                let (x, y) = self.object_pos(stat);
                let (player_x, player_y) = self.host.player_position();
                let dx = x - player_x;
                let dy = y - player_y;
                Ok(dx * dx + dy * dy == 1)
            }
            "BLOCKED" => {
                // A bad direction leaves zero deltas, so the test reads the
                // object's own tile (`SRC/OOP.PAS:455-457`).
                let direction = self.read_direction(stat, pos);
                let (x, y) = self.object_pos(stat);
                Ok(!self.host.is_walkable(x + direction.dx, y + direction.dy))
            }
            "ENERGIZED" => Ok(self.host.energized()),
            "ANY" => {
                // `Bad object kind` sets `DataPos := -1`; the reference then
                // searches for an uninitialized local `tile` (`SRC/OOP.PAS:
                // 460-466`). Either result stops the program: `true` jumps to
                // `ReadCommand`, which reads an empty word at -1, and `false`
                // skips the line at -1; both then read `#0`. The port reports
                // no match.
                let Ok(tile) = self.parse_tile(stat, pos) else {
                    self.oop_error(stat, pos, "Bad object kind");
                    return Ok(false);
                };
                let (width, height) = self.host.board_size();
                for y in 1..=height {
                    for x in 1..=width {
                        if self.host.tile_matches(self.host.tile_at(x, y), tile) {
                            return Ok(true);
                        }
                    }
                }
                Ok(false)
            }
            _ => Ok(self.host.flag_set(word)),
        }
    }

    /// Truncates a label to the reference's `string[20]` fields
    /// (`SRC/OOP.PAS:262-283`, `SRC/TXTWIND.PAS:41`, `315`).
    fn truncate_label(label: &str) -> String {
        label.chars().take(20).collect()
    }

    fn find_string(&mut self, stat: StatId, needle: &str) -> isize {
        let Some(object) = self.objects.get(stat) else {
            self.oop_char = 0;
            return -1;
        };
        let data = &object.program;
        let needle = needle.as_bytes();
        let mut pos: isize = 0;
        while pos <= data.len() as isize {
            let mut cmp = pos;
            let mut matched = true;
            for &expected in needle {
                let ch = read_char(data, &mut cmp);
                self.oop_char = ch;
                if !ch.eq_ignore_ascii_case(&expected) {
                    matched = false;
                    break;
                }
            }
            if matched {
                let ch = read_char(data, &mut cmp).to_ascii_uppercase();
                self.oop_char = ch;
                if !(ch.is_ascii_uppercase() || ch == b'_') {
                    return pos;
                }
            }
            pos += 1;
        }
        -1
    }

    fn iterate_stat(&mut self, stat_id: StatId, i_stat: &mut isize, lookup: &str) -> bool {
        *i_stat += 1;
        match lookup {
            "ALL" => {
                // `RemoveStat` shifts removed stats out of the reference's
                // iteration range (`SRC/GAME.PAS:927-969`); the port's compact
                // array also excludes them, so `alive` is a harmless guard
                // (`SRC/OOP.PAS:225-227`).
                while *i_stat <= self.max_stat() {
                    if self.objects[*i_stat as usize].alive {
                        return true;
                    }
                    *i_stat += 1;
                }
                false
            }
            "OTHERS" => {
                while *i_stat <= self.max_stat() {
                    let index = *i_stat as usize;
                    if self.objects[index].alive && *i_stat != stat_id as isize {
                        return true;
                    }
                    *i_stat += 1;
                }
                false
            }
            "SELF" => {
                if stat_id > 0 && *i_stat <= stat_id as isize {
                    *i_stat = stat_id as isize;
                    true
                } else {
                    false
                }
            }
            _ => {
                // Removed stats are absent from the compact array; `alive` is a
                // harmless guard. The reference's shifted stats are out of range,
                // so a removed stat must not match (`SRC/OOP.PAS:242-256`).
                while *i_stat <= self.max_stat() {
                    let index = *i_stat as usize;
                    if self.objects[index].alive && !self.objects[index].program.is_empty() {
                        let mut pos = 0;
                        let ch = self.read_char(index, &mut pos);
                        if ch == b'@' {
                            let word = self.read_word(index, &mut pos);
                            if word == lookup {
                                return true;
                            }
                        }
                    }
                    *i_stat += 1;
                }
                false
            }
        }
    }

    /// Mirrors `OopFindLabel` and also returns the value the reference's
    /// global `OopWord` holds afterwards. `OopIterateStat` overwrites it with
    /// the matched object's `@` name for a named lookup; the no-target,
    /// `ALL`, `OTHERS`, and `SELF` branches leave the original word intact
    /// (`SRC/OOP.PAS:217-301`).
    fn find_label(
        &mut self,
        stat_id: StatId,
        send_label: &str,
        i_stat: &mut isize,
        prefix: &str,
    ) -> Option<(isize, String)> {
        // `OopFindLabel` copies the target and message into `string[20]`
        // fields (`SRC/OOP.PAS:262-283`). `OopIterateStat` then compares the
        // program's uppercase `@` name to the target as passed, so a
        // mixed-case hyperlink target is case-sensitive (`SRC/OOP.PAS:217-260`,
        // `SRC/TXTWIND.PAS:41`, `315`).
        let send_label = send_label.to_string();
        if let Some(split) = send_label.find(':') {
            let target = Self::truncate_label(&send_label[..split]);
            let message = Self::truncate_label(&send_label[split + 1..]);
            let named = !matches!(target.as_str(), "ALL" | "OTHERS" | "SELF");
            loop {
                if !self.iterate_stat(stat_id, i_stat, &target) {
                    return None;
                }
                let oop_word = if named {
                    self.objects[*i_stat as usize]
                        .name_key()
                        .unwrap_or_default()
                } else {
                    send_label.clone()
                };
                if message == "RESTART" {
                    return Some((0, oop_word));
                }
                let needle = format!("{prefix}{message}");
                let pos = self.find_string(*i_stat as usize, &needle);
                if pos >= 0 {
                    return Some((pos, oop_word));
                }
            }
        } else if *i_stat < stat_id as isize {
            *i_stat = stat_id as isize;
            if send_label == "RESTART" {
                return Some((0, send_label));
            }
            let message = Self::truncate_label(&send_label);
            let needle = format!("{prefix}{message}");
            let pos = self.find_string(*i_stat as usize, &needle);
            if pos >= 0 {
                Some((pos, send_label))
            } else {
                None
            }
        } else {
            None
        }
    }

    fn send(&mut self, stat_id: isize, label: &str, ignore_lock: bool) -> bool {
        let (stat_id, respect_self_lock) = if stat_id < 0 {
            (stat_id.checked_neg().unwrap_or(0) as StatId, true)
        } else {
            (stat_id as StatId, false)
        };
        if stat_id >= self.objects.len() {
            return false;
        }

        let mut received = false;
        let mut i_stat: isize = 0;
        // `#SEND` ignores the `OopWord` clobber because it never re-reads it
        // (`SRC/OOP.PAS:713-716`).
        while let Some((pos, _)) = self.find_label(stat_id, label, &mut i_stat, "\r:") {
            let index = i_stat as usize;
            let locked = self.objects[index].locked || self.objects[index].p2 != 0;
            if !locked || ignore_lock || (stat_id == index && !respect_self_lock) {
                if index == stat_id {
                    received = true;
                }
                self.objects[index].position = pos;
                self.objects[index].oop_dirty = true;
            }
        }
        received
    }

    fn zap(&mut self, stat_id: StatId, label: &str) {
        let mut i_stat: isize = 0;
        // The reference reads the label into the global `OopWord` once, then
        // passes `OopWord` to `OopFindLabel` on every iteration. A named
        // lookup clobbers it with the matched object's `@` name, so later
        // iterations search for that name instead (`SRC/OOP.PAS:217-260`,
        // `702-711`).
        let mut oop_word = label.to_string();
        loop {
            let query = oop_word.clone();
            let Some((pos, word)) = self.find_label(stat_id, &query, &mut i_stat, "\r:") else {
                break;
            };
            oop_word = word;
            let index = i_stat as usize;
            let offset = (pos + 1) as usize;
            self.mark_group_byte(index, offset, b'\'', false);
        }
    }

    fn restore(&mut self, stat_id: StatId, label: &str) {
        let mut i_stat: isize = 0;
        let mut oop_word = label.to_string();
        loop {
            let query = oop_word.clone();
            let Some((pos, word)) = self.find_label(stat_id, &query, &mut i_stat, "\r'") else {
                break;
            };
            oop_word = word;
            let index = i_stat as usize;
            let mut current = pos;
            loop {
                let offset = (current + 1) as usize;
                self.mark_group_byte(index, offset, b':', true);
                // The inner scan also uses the (possibly clobbered) `OopWord`
                // (`SRC/OOP.PAS:718-724`).
                let needle = format!("\r'{oop_word}\r");
                let next = self.find_string(index, &needle);
                if next <= 0 {
                    break;
                }
                current = next;
            }
        }
    }

    /// Applies a `#ZAP`/`#RESTORE` byte and label-state change to every object
    /// that shares the reference `Data` pointer (`SRC/OOP.PAS:702-724`).
    fn mark_group_byte(&mut self, stat_id: StatId, offset: usize, byte: u8, enabled: bool) {
        let group = self.objects[stat_id].program_group;
        for object in self.objects.iter_mut() {
            if object.program_group != group {
                continue;
            }
            if offset < object.program.len() {
                object.program[offset] = byte;
                // `OopIterateStat` reads the program's `@` name from the live
                // bytes, not a cached field (`SRC/OOP.PAS:217-260`, `288-290`,
                // `706-710`). Refresh the cached name after a `#ZAP`/
                // `#RESTORE` byte edit.
                object.name = Program::parse(&object.program).object_name;
            }
            if let Some(entry) = object
                .labels
                .iter_mut()
                .find(|entry| entry.offset == offset)
            {
                entry.enabled = enabled;
            }
        }
    }

    fn bind(&mut self, stat_id: StatId, name: &str) -> bool {
        let mut i_stat: isize = 0;
        if self.iterate_stat(stat_id, &mut i_stat, name) {
            let index = i_stat as usize;
            let program = self.objects[index].program.clone();
            let labels = self.objects[index].labels.clone();
            let name = self.objects[index].name.clone();
            let group = self.objects[index].program_group;
            self.objects[stat_id].program = program;
            self.objects[stat_id].labels = labels;
            self.objects[stat_id].name = name;
            // `#BIND` adopts the target's `Data` pointer (`SRC/OOP.PAS:791-799`).
            self.objects[stat_id].program_group = group;
            self.objects[stat_id].position = 0;
            self.objects[stat_id].oop_dirty = true;
            true
        } else {
            false
        }
    }

    /// Drains stat shifts caused by a push and resets the executing position
    /// when the shifted record replaced the executing slot.
    fn resync_after_push(&mut self, stat_id: StatId, position: &mut isize) {
        if self.apply_stat_shifts(stat_id)
            && let Some(object) = self.objects.get(stat_id)
        {
            *position = object.position;
        }
    }

    fn run(&mut self, stat_id: StatId) -> Result<RunOutcome, OopError> {
        if stat_id >= self.objects.len() {
            return Err(OopError::MissingObject(stat_id.to_string()));
        }

        let mut position = self.objects[stat_id].position;
        let mut last_position;
        let mut stop_running = false;
        let mut repeat_next_tick = false;
        let mut replace_stat = false;
        let mut end_of_program = false;
        let mut ins_count = 0usize;
        let mut text_lines: Vec<String> = Vec::new();
        let mut replace_tile: Option<Tile> = None;
        let mut stop_reason = StopReason::End;

        'instructions: loop {
            let mut line_finished = true;
            last_position = position;
            let mut ch = self.read_char(stat_id, &mut position);

            while ch == b':' {
                loop {
                    ch = self.read_char(stat_id, &mut position);
                    if ch == 0 || ch == b'\r' {
                        break;
                    }
                }
                ch = self.read_char(stat_id, &mut position);
            }

            if ch == b'\'' || ch == b'@' {
                self.skip_line(stat_id, &mut position);
            } else if ch == b'/' || ch == b'?' {
                if ch == b'/' {
                    repeat_next_tick = true;
                }
                let direction_word = self.read_word(stat_id, &mut position);
                let direction = match self.parse_direction(&direction_word, stat_id, &mut position)
                {
                    Ok(direction) => direction,
                    Err(error) => {
                        // `OopError` sets `DataPos := -1` and the branch ends
                        // without `stopRunning` (`SRC/OOP.PAS:40-47`, `595-596`).
                        // `/` has already set `repeatInsNextTick`, so the loop
                        // exits; the position rewinds to `lastPosition` unless
                        // `OopChar` (left by `OopReadWord`) is `#0` (`:823-829`).
                        // `?` loops again, reads `#0` at -1, and ends.
                        self.oop_error(stat_id, &mut position, &error.reference_message());
                        if stat_id >= self.objects.len() {
                            position = -1;
                            self.oop_char = 0;
                            stop_reason = StopReason::End;
                            break 'instructions;
                        }
                        if repeat_next_tick {
                            break 'instructions;
                        }
                        continue 'instructions;
                    }
                };
                if !direction.is_idle() {
                    let (x, y) = self.object_pos(stat_id);
                    let target_x = x + direction.dx;
                    let target_y = y + direction.dy;
                    if !self.host.is_walkable(target_x, target_y) {
                        self.host
                            .push(target_x, target_y, direction.dx, direction.dy);
                        self.resync_after_push(stat_id, &mut position);
                    }
                    let (x, y) = self.object_pos(stat_id);
                    let target_x = x + direction.dx;
                    let target_y = y + direction.dy;
                    if self.host.is_walkable(target_x, target_y) {
                        self.move_object(stat_id, target_x, target_y);
                        repeat_next_tick = false;
                    }
                } else {
                    repeat_next_tick = false;
                }
                ch = self.read_char(stat_id, &mut position);
                if ch != b'\r' {
                    position -= 1;
                }
                stop_running = true;
                stop_reason = StopReason::Stopped;
            } else if ch == b'#' {
                'commands: loop {
                    let mut continue_commands = false;
                    let mut word = self.read_word(stat_id, &mut position);
                    if word == "THEN" {
                        word = self.read_word(stat_id, &mut position);
                    }
                    if word.is_empty() {
                        // Empty `OopWord` executes `goto ReadInstruction`
                        // directly, bypassing the bottom `insCount > 32` check
                        // (`SRC/OOP.PAS:554`, `602-603`, `823`).
                        continue 'instructions;
                    }
                    ins_count += 1;

                    match word.as_str() {
                        "GO" => {
                            // A bad direction leaves zero deltas, so the object
                            // tests its own non-walkable tile and sets
                            // `repeatInsNextTick`. The trailing `OopSkipLine`
                            // then reads `#0` at -1, so `:828-829` overrides the
                            // `lastPosition` rewind and the object stops
                            // (`SRC/OOP.PAS:40-47`, `606-618`, `812-813`).
                            let direction = self.read_direction(stat_id, &mut position);
                            let (x, y) = self.object_pos(stat_id);
                            let target_x = x + direction.dx;
                            let target_y = y + direction.dy;
                            if !self.host.is_walkable(target_x, target_y) {
                                self.host
                                    .push(target_x, target_y, direction.dx, direction.dy);
                                self.resync_after_push(stat_id, &mut position);
                            }
                            let (x, y) = self.object_pos(stat_id);
                            let target_x = x + direction.dx;
                            let target_y = y + direction.dy;
                            if self.host.is_walkable(target_x, target_y) {
                                self.move_object(stat_id, target_x, target_y);
                            } else {
                                repeat_next_tick = true;
                            }
                            stop_running = true;
                            stop_reason = StopReason::Stopped;
                        }
                        "TRY" => {
                            let direction = self.read_direction(stat_id, &mut position);
                            let (x, y) = self.object_pos(stat_id);
                            let target_x = x + direction.dx;
                            let target_y = y + direction.dy;
                            if !self.host.is_walkable(target_x, target_y) {
                                self.host
                                    .push(target_x, target_y, direction.dx, direction.dy);
                                self.resync_after_push(stat_id, &mut position);
                            }
                            let (x, y) = self.object_pos(stat_id);
                            let target_x = x + direction.dx;
                            let target_y = y + direction.dy;
                            if self.host.is_walkable(target_x, target_y) {
                                self.move_object(stat_id, target_x, target_y);
                                stop_running = true;
                                stop_reason = StopReason::Stopped;
                            } else {
                                continue_commands = true;
                            }
                        }
                        "WALK" => {
                            // A bad direction zeroes `StepX/StepY`; the trailing
                            // skip and the next read see `#0` at -1 and end the
                            // pass (`SRC/OOP.PAS:40-47`, `631-634`).
                            let direction = self.read_direction(stat_id, &mut position);
                            if let Some(object) = self.objects.get_mut(stat_id) {
                                object.step_x = direction.dx;
                                object.step_y = direction.dy;
                                object.oop_dirty = true;
                            }
                        }
                        "SET" => {
                            let flag = self.read_word(stat_id, &mut position);
                            self.host.set_flag(&flag);
                        }
                        "CLEAR" => {
                            let flag = self.read_word(stat_id, &mut position);
                            self.host.clear_flag(&flag);
                        }
                        "IF" => {
                            let condition = self.read_word(stat_id, &mut position);
                            if self.check_condition(&condition, stat_id, &mut position)? {
                                continue_commands = true;
                            }
                        }
                        "SHOOT" => {
                            let direction = self.read_direction(stat_id, &mut position);
                            let (x, y) = self.object_pos(stat_id);
                            self.host.shoot(
                                stat_id,
                                x,
                                y,
                                direction.dx,
                                direction.dy,
                                ShotKind::Bullet,
                            );
                            stop_running = true;
                            stop_reason = StopReason::Stopped;
                        }
                        "THROWSTAR" => {
                            let direction = self.read_direction(stat_id, &mut position);
                            let (x, y) = self.object_pos(stat_id);
                            self.host.shoot(
                                stat_id,
                                x,
                                y,
                                direction.dx,
                                direction.dy,
                                ShotKind::Star,
                            );
                            stop_running = true;
                            stop_reason = StopReason::Stopped;
                        }
                        "GIVE" | "TAKE" => {
                            let is_take = word == "TAKE";
                            let item_word = self.read_word(stat_id, &mut position);
                            let mut applied = true;
                            if let Some(item) = Item::parse(&item_word) {
                                let value = self.read_value(stat_id, &mut position);
                                if value > 0 {
                                    applied = if is_take {
                                        self.host.take(item, value)
                                    } else {
                                        self.host.give(item, value)
                                    };
                                    if !applied {
                                        continue_commands = true;
                                    }
                                }
                            }
                            // The reference reaches `GameUpdateSidebar` unless a
                            // failed counter change jumps to `ReadCommand`
                            // (`SRC/OOP.PAS:683-691`). An invalid item or a zero
                            // value still refreshes the sidebar.
                            if applied {
                                self.host.update_sidebar();
                            }
                        }
                        "END" => {
                            position = -1;
                            self.oop_char = 0;
                            end_of_program = true;
                            stop_reason = StopReason::End;
                        }
                        "ENDGAME" => {
                            self.host.end_game();
                        }
                        "IDLE" => {
                            stop_running = true;
                            stop_reason = StopReason::Stopped;
                        }
                        "RESTART" => {
                            position = 0;
                            line_finished = false;
                        }
                        "ZAP" => {
                            let label = self.read_word(stat_id, &mut position);
                            self.zap(stat_id, &label);
                        }
                        "RESTORE" => {
                            let label = self.read_word(stat_id, &mut position);
                            self.restore(stat_id, &label);
                        }
                        "LOCK" => {
                            if let Some(object) = self.objects.get_mut(stat_id) {
                                object.p2 = 1;
                                object.locked = true;
                                object.oop_dirty = true;
                            }
                        }
                        "UNLOCK" => {
                            if let Some(object) = self.objects.get_mut(stat_id) {
                                object.p2 = 0;
                                object.locked = false;
                                object.oop_dirty = true;
                            }
                        }
                        "SEND" => {
                            let label = self.read_word(stat_id, &mut position);
                            if self.send(stat_id as isize, &label, false) {
                                if let Some(object) = self.objects.get(stat_id) {
                                    position = object.position;
                                }
                                line_finished = false;
                            }
                        }
                        "BECOME" => {
                            // `OopParseTile` failure reports `Bad #BECOME` and
                            // sets `DataPos := -1`; the trailing skip and the
                            // next read see `#0`, so the program stops without
                            // replacing the object (`SRC/OOP.PAS:40-47`,
                            // `733-741`, `812-818`).
                            match self.parse_tile(stat_id, &mut position) {
                                Ok(tile) => {
                                    replace_stat = true;
                                    replace_tile = Some(tile);
                                    stop_reason = StopReason::Replaced;
                                }
                                Err(_) => {
                                    self.oop_error(stat_id, &mut position, "Bad #BECOME");
                                }
                            }
                        }
                        "PUT" => {
                            // The reference reports `Bad direction` first, then
                            // the zero delta triggers `Bad #PUT`, queueing two
                            // cues (`SRC/OOP.PAS:742-747`).
                            let direction = self.read_direction(stat_id, &mut position);
                            if direction.is_idle() {
                                self.oop_error(stat_id, &mut position, "Bad #PUT");
                            } else {
                                // Reference `OopParseTile` failure reports
                                // `Bad #PUT` (`SRC/OOP.PAS:742-747`).
                                match self.parse_tile(stat_id, &mut position) {
                                    Ok(tile) => {
                                        let (x, y) = self.object_pos(stat_id);
                                        let (width, height) = self.host.board_size();
                                        let target_x = x + direction.dx;
                                        let target_y = y + direction.dy;
                                        if target_x > 0
                                            && target_x <= width
                                            && target_y > 0
                                            && target_y < height
                                        {
                                            if !self.host.is_walkable(target_x, target_y) {
                                                self.host.push(
                                                    target_x,
                                                    target_y,
                                                    direction.dx,
                                                    direction.dy,
                                                );
                                                self.resync_after_push(stat_id, &mut position);
                                            }
                                            let (x, y) = self.object_pos(stat_id);
                                            let target_x = x + direction.dx;
                                            let target_y = y + direction.dy;
                                            self.host.place_tile(target_x, target_y, tile);
                                        }
                                    }
                                    Err(_) => {
                                        self.oop_error(stat_id, &mut position, "Bad #PUT");
                                    }
                                }
                            }
                        }
                        "CHANGE" => {
                            // `OopParseTile` failures report `Bad #CHANGE`;
                            // after a failed first parse sets `DataPos := -1`,
                            // the second `OopParseTile` reads `""` which
                            // matches `ElementDefs[0]` (`E_BOARD_EDGE`,
                            // `Name = ''`) and succeeds — so only ONE
                            // `Bad #CHANGE` cue is emitted (`SRC/OOP.PAS:40-47`,
                            // `350-375`, `757-762`). Stop
                            // `change_tiles` safely on a bad first tile instead
                            // of matching uninitialized `argTile` (`DIV-122`).
                            match self.parse_tile(stat_id, &mut position) {
                                Err(_) => {
                                    self.oop_error(stat_id, &mut position, "Bad #CHANGE");
                                    let (to, parsed) =
                                        self.parse_tile_with_color(stat_id, &mut position);
                                    if parsed.is_ok() {
                                        *self.last_change_tile = to;
                                    } else {
                                        self.oop_error(stat_id, &mut position, "Bad #CHANGE");
                                    }
                                }
                                Ok(from_tile) => {
                                    let (to, parsed) =
                                        self.parse_tile_with_color(stat_id, &mut position);
                                    match parsed {
                                        Ok(()) => {
                                            *self.last_change_tile = to;
                                            self.host.change_tiles(from_tile, to);
                                        }
                                        Err(_) => {
                                            // `OopParseTile` stores the parsed color
                                            // and leaves `Element` stale (`:350-375`);
                                            // `#CHANGE` keeps both (`:760-771`).
                                            self.oop_error(stat_id, &mut position, "Bad #CHANGE");
                                            let element = self.last_change_tile.element;
                                            self.host.change_tiles(
                                                from_tile,
                                                Tile {
                                                    element,
                                                    color: to.color,
                                                },
                                            );
                                        }
                                    }
                                }
                            }
                        }
                        "PLAY" => {
                            let (sound, _) = self.read_line_to_end(stat_id, &mut position);
                            self.host.play(sound.trim());
                            line_finished = false;
                        }
                        "CYCLE" => {
                            let value = self.read_value(stat_id, &mut position);
                            if value > 0
                                && let Some(object) = self.objects.get_mut(stat_id)
                            {
                                object.cycle = value;
                                object.oop_dirty = true;
                            }
                        }
                        "CHAR" => {
                            let value = self.read_value(stat_id, &mut position);
                            if value > 0 && value <= 255 {
                                if let Some(object) = self.objects.get_mut(stat_id) {
                                    object.ch = value as u8;
                                    object.oop_dirty = true;
                                }
                                // `OopExecute` draws the object's cell after
                                // `#CHAR` (`SRC/OOP.PAS:781-786`).
                                self.host.object_char_changed(stat_id, value as u8);
                            }
                        }
                        "DIE" => {
                            replace_stat = true;
                            replace_tile = Some(Tile::new(0, 15));
                            stop_reason = StopReason::Replaced;
                        }
                        "BIND" => {
                            let name = self.read_word(stat_id, &mut position);
                            if self.bind(stat_id, &name) {
                                position = 0;
                            }
                        }
                        other => {
                            if self.send(stat_id as isize, other, false) {
                                if let Some(object) = self.objects.get(stat_id) {
                                    position = object.position;
                                }
                                line_finished = false;
                            } else if !other.contains(':') {
                                // `OopError` displays the error and sets
                                // `DataPos := -1`, which is the `var position`
                                // alias. The trailing `OopSkipLine` and the next
                                // `OopReadChar` then read `#0`, so the loop ends
                                // with `endOfProgram` and no later line runs.
                                // The call returns normally, so the pass still
                                // reaches the text/message block and the caller
                                // still applies the step (`SRC/OOP.PAS:40-47`,
                                // `49-59`, `810-819`, `831-860`).
                                self.oop_error(
                                    stat_id,
                                    &mut position,
                                    &format!("Bad command {other}"),
                                );
                            }
                        }
                    }

                    // `RemoveStat` shifts `Board.Stats` immediately, so the
                    // executing `statId` now names the shifted stat. Mirror
                    // that in the runtime object vector before continuing
                    // (`SRC/GAME.PAS:965-967`, `SRC/OOP.PAS:544`). When a stat
                    // at or before the executing index is removed, the
                    // reference's `var position` alias now names the shifted
                    // record's `DataPos`.
                    if self.apply_stat_shifts(stat_id)
                        && let Some(object) = self.objects.get(stat_id)
                    {
                        position = object.position;
                    }
                    if stat_id >= self.objects.len() {
                        // The reference keeps reading the stale record past
                        // `StatCount`; that memory is undefined, so the port
                        // stops the pass safely.
                        position = -1;
                        self.oop_char = 0;
                        stop_reason = StopReason::End;
                        break 'instructions;
                    }

                    if continue_commands {
                        continue 'commands;
                    }
                    if line_finished {
                        self.skip_line(stat_id, &mut position);
                    }
                    break 'commands;
                }
            } else if ch == b'\r' {
                if !text_lines.is_empty() {
                    text_lines.push(String::new());
                }
            } else if ch == 0 {
                end_of_program = true;
                stop_reason = StopReason::End;
            } else {
                let mut text = String::new();
                text.push(ch as char);
                let (rest, _) = self.read_line_to_end(stat_id, &mut position);
                text.push_str(&rest);
                text_lines.push(text);
            }

            if end_of_program || stop_running || repeat_next_tick || replace_stat || ins_count > 32
            {
                if ins_count > 32
                    && !(end_of_program || stop_running || repeat_next_tick || replace_stat)
                {
                    stop_reason = StopReason::InstructionLimit;
                }
                break 'instructions;
            }
        }

        if repeat_next_tick {
            position = last_position;
            stop_reason = StopReason::RepeatNextTick;
        }
        if self.oop_char == 0 {
            position = -1;
        }
        if replace_stat {
            stop_reason = StopReason::Replaced;
        }
        if let Some(object) = self.objects.get_mut(stat_id) {
            object.position = position;
            object.oop_dirty = true;
        }

        if text_lines.len() > 1 {
            // `OopExecute` reads the `@` line into the caller's name; an empty
            // `@` line overwrites it with an empty string, which then becomes
            // `Interaction` (`SRC/OOP.PAS:831-841`). `None` means the program
            // has no `@` line, so the caller's default (`Scroll` or
            // `Interaction`) stays.
            let title = self
                .objects
                .get(stat_id)
                .and_then(|object| object.name.clone());
            self.host.show_text(stat_id, title.as_deref(), &text_lines);
        } else if text_lines.len() == 1 {
            self.host.message(&text_lines[0]);
        }

        if let Some(tile) = replace_tile {
            // `OopExecute` saves `X`/`Y`, runs `DamageStat` (which removes the
            // stat and shifts the array), then `OopPlaceTile` at the saved
            // position (`SRC/OOP.PAS:855-860`). A cycling replacement is
            // appended by `AddStat`; a cycle-less one leaves no stat.
            //
            // A blocking text window is shown first; the reference applies
            // `replaceStat` only after `TextWindowSelect` returns, and a
            // successful self-link's `goto StartParsing` resets it
            // (`SRC/OOP.PAS:545-552`, `843-860`).
            if text_lines.len() > 1 {
                self.host.defer_stat_replacement(stat_id, tile);
            } else {
                if tile.element == 0 {
                    self.host.object_removed(stat_id);
                } else {
                    self.host.object_replaced(stat_id, tile);
                }
                self.apply_stat_shifts(stat_id);
            }
        }

        Ok(RunOutcome {
            reason: stop_reason,
            instructions: ins_count,
            text: text_lines,
        })
    }
}

fn tile_matches(found: Tile, target: Tile) -> bool {
    found.element == target.element && (target.color == 0 || found.color == target.color)
}

#[cfg(test)]
mod mutation_tests;
#[cfg(test)]
mod tests;
