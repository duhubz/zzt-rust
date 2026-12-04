//! Parser and writer for ZZT 3.2 world files.
//!
//! The layout follows the Reconstruction of ZZT (`SRC/GAMEVARS.PAS` records and
//! `SRC/GAME.PAS` `BoardOpen`/`BoardClose`). See `docs/spec/world-format.md`.

pub mod json;
pub use json::{world_from_json, world_to_json};

/// Writes serialized `.ZZT`/`.SAV` world bytes atomically, refusing symlinks
/// and non-regular target files (`src/fsutil.rs`, ADR 0070).
pub fn write_world_bytes_atomic(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    crate::fsutil::write_atomic(path, bytes)
}

pub const WORLD_HEADER_SIZE: usize = 512;
pub const WORLD_INFO_SIZE: usize = 275;
pub const BOARD_INFO_SIZE: usize = 86;
pub const STAT_SIZE: usize = 33;
pub const BOARD_WIDTH: usize = 60;
pub const BOARD_HEIGHT: usize = 25;
pub const TILE_COUNT: usize = BOARD_WIDTH * BOARD_HEIGHT;
/// Maximum board-record length the two-byte `.ZZT`/`.SAV`/`.BRD` length field
/// can encode (`i16::MAX`). The reference uses a fixed 20,000-byte `TIoTmpBuf`
/// (`SRC/GAMEVARS.PAS:149`) and `BoardClose` writes into it without a bounds
/// check (`SRC/GAME.PAS:152-213`); the port deliberately supports the full
/// 16-bit record length instead. Boards above 20,000 bytes are a port extension
/// and are not safely savable by the original DOS ZZT.
pub const MAX_BOARD_BYTES: usize = i16::MAX as usize;

const BOARD_NAME_CAPACITY: usize = 51;
const MESSAGE_CAPACITY: usize = 59;
const WORLD_NAME_CAPACITY: usize = 21;
const FLAG_CAPACITY: usize = 21;
const FLAG_COUNT: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WorldError {
    #[error("world file is too short: expected at least {expected} bytes, got {actual}")]
    TooShort { expected: usize, actual: usize },
    #[error(
        "unexpected end of world data at byte {offset}: needed {needed} bytes, file has {actual}"
    )]
    UnexpectedEof {
        offset: usize,
        needed: usize,
        actual: usize,
    },
    #[error("unsupported ZZT world version marker: {0}")]
    UnsupportedVersion(i16),
    #[error("invalid board count: {0}")]
    InvalidBoardCount(i16),
    #[error("invalid board length: {0}")]
    InvalidBoardLength(i16),
    #[error("invalid stat count: {0}")]
    InvalidStatCount(i16),
    #[error("stat {stat} has invalid or inconsistent shared data target {target}")]
    InvalidSharedData { stat: usize, target: i16 },
    #[error("stat {stat} data is too large: {len} bytes")]
    DataTooLarge { stat: usize, len: usize },
    #[error("a board must contain at least stat 0")]
    EmptyBoardStats,
    #[error("board record is {len} bytes, exceeding the 16-bit board length field")]
    BoardTooLarge { len: usize },
    #[error("too many boards: {count}")]
    TooManyBoards { count: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tile {
    pub element: u8,
    pub color: u8,
}

/// A DOS Pascal string, including its fixed-width padding bytes.
///
/// The first byte is the length; the remaining `CAP - 1` bytes are storage.
/// Padding bytes are preserved because ZZT saves can contain nonzero junk there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PascalString<const CAP: usize> {
    bytes: [u8; CAP],
}

impl<const CAP: usize> Default for PascalString<CAP> {
    fn default() -> Self {
        Self { bytes: [0u8; CAP] }
    }
}

impl<const CAP: usize> PascalString<CAP> {
    pub fn new(value: &str) -> Self {
        let mut bytes = [0u8; CAP];
        let raw = value.as_bytes();
        let len = raw.len().min(CAP - 1);
        bytes[0] = len as u8;
        bytes[1..=len].copy_from_slice(&raw[..len]);
        Self { bytes }
    }

    /// Replaces the string contents while preserving the fixed-width padding
    /// bytes, matching a DOS Pascal string assignment.
    pub fn assign(&mut self, value: &str) {
        let raw = value.as_bytes();
        let len = raw.len().min(CAP - 1);
        self.bytes[0] = len as u8;
        self.bytes[1..=len].copy_from_slice(&raw[..len]);
    }

    /// Replaces the string with raw DOS bytes, preserving the fixed-width
    /// padding. Use this for CP437 text such as `Board.Info.Message`, which is
    /// decoded only at the display boundary (`SRC/GAME.PAS:1151-1160`).
    pub fn assign_bytes(&mut self, raw: &[u8]) {
        let len = raw.len().min(CAP - 1);
        self.bytes[0] = len as u8;
        self.bytes[1..=len].copy_from_slice(&raw[..len]);
    }

    pub fn len(&self) -> usize {
        (self.bytes[0] as usize).min(CAP - 1)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn as_bytes(&self) -> &[u8] {
        let len = self.len();
        &self.bytes[1..1 + len]
    }

    pub fn raw(&self) -> &[u8; CAP] {
        &self.bytes
    }

    fn read(reader: &mut Reader<'_>) -> Result<Self, WorldError> {
        Ok(Self {
            bytes: reader.read_array::<CAP>()?,
        })
    }

    fn write_to(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.bytes);
    }
}

#[derive(Debug, Clone)]
pub struct WorldInfo {
    pub ammo: i16,
    pub gems: i16,
    pub keys: [bool; 7],
    /// Raw `Keys` bytes from the file. The reference copies them verbatim
    /// (`SRC/GAME.PAS:734-735`, `247`), so a third-party file may store a
    /// non-canonical boolean byte. The decoded `keys` drive gameplay; these
    /// bytes are preserved while the decoded value still matches them.
    pub keys_raw: [u8; 7],
    pub health: i16,
    pub current_board: i16,
    pub torches: i16,
    pub torch_ticks: i16,
    pub energizer_ticks: i16,
    pub unk1: i16,
    pub score: i16,
    pub name: PascalString<WORLD_NAME_CAPACITY>,
    pub flags: [PascalString<FLAG_CAPACITY>; FLAG_COUNT],
    pub board_time_sec: i16,
    pub board_time_hsec: i16,
    pub is_save: bool,
    /// Raw `IsSave` byte, preserved like `keys_raw` (`SRC/GAME.PAS:734-735`).
    pub is_save_raw: u8,
    pub padding: [u8; 14],
}

// The raw boolean bytes are a serialization hint: they keep non-canonical
// file bytes while the decoded value is unchanged. Semantic equality compares
// the decoded booleans and the rest of the header, not the hint.
impl PartialEq for WorldInfo {
    fn eq(&self, other: &Self) -> bool {
        self.ammo == other.ammo
            && self.gems == other.gems
            && self.keys == other.keys
            && self.health == other.health
            && self.current_board == other.current_board
            && self.torches == other.torches
            && self.torch_ticks == other.torch_ticks
            && self.energizer_ticks == other.energizer_ticks
            && self.unk1 == other.unk1
            && self.score == other.score
            && self.name == other.name
            && self.flags == other.flags
            && self.board_time_sec == other.board_time_sec
            && self.board_time_hsec == other.board_time_hsec
            && self.is_save == other.is_save
            && self.padding == other.padding
    }
}

impl Eq for WorldInfo {}

#[derive(Debug, Clone)]
pub struct BoardInfo {
    pub max_shots: u8,
    pub is_dark: bool,
    /// Raw `IsDark` byte, preserved like `keys_raw` (`SRC/GAME.PAS:247`).
    pub is_dark_raw: u8,
    pub neighbor_boards: [u8; 4],
    pub reenter_when_zapped: bool,
    /// Raw `ReenterWhenZapped` byte, preserved like `keys_raw`
    /// (`SRC/GAME.PAS:247`).
    pub reenter_when_zapped_raw: u8,
    pub message: PascalString<MESSAGE_CAPACITY>,
    pub start_player_x: u8,
    pub start_player_y: u8,
    pub time_limit_sec: i16,
    pub padding: [u8; 16],
}

impl PartialEq for BoardInfo {
    fn eq(&self, other: &Self) -> bool {
        self.max_shots == other.max_shots
            && self.is_dark == other.is_dark
            && self.neighbor_boards == other.neighbor_boards
            && self.reenter_when_zapped == other.reenter_when_zapped
            && self.message == other.message
            && self.start_player_x == other.start_player_x
            && self.start_player_y == other.start_player_y
            && self.time_limit_sec == other.time_limit_sec
            && self.padding == other.padding
    }
}

impl Eq for BoardInfo {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stat {
    pub x: u8,
    pub y: u8,
    pub step_x: i16,
    pub step_y: i16,
    pub cycle: i16,
    pub p1: u8,
    pub p2: u8,
    pub p3: u8,
    pub follower: i16,
    pub leader: i16,
    pub under: Tile,
    /// Opaque runtime pointer bytes from the DOS save format; preserved verbatim.
    pub data_pointer: [u8; 4],
    pub data_pos: i16,
    pub data: Vec<u8>,
    /// If set, this stat shares the data of the earlier stat at this 0-based
    /// index; 0 is invalid.
    pub shared_from: Option<u16>,
    pub unk1: [u8; 4],
    pub unk2: [u8; 4],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    pub name: PascalString<BOARD_NAME_CAPACITY>,
    pub tiles: [[Tile; BOARD_WIDTH]; BOARD_HEIGHT],
    pub info: BoardInfo,
    pub stats: Vec<Stat>,
    pub trailing: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct World {
    pub info: WorldInfo,
    pub boards: Vec<Board>,
    pub trailing: Vec<u8>,
    /// Raw board records for boards that failed to decode. Index-aligned with
    /// `boards`; `None` means the decoded board is authoritative.
    pub raw_boards: Vec<Option<Vec<u8>>>,
    /// Decode error for a board that failed to decode. Index-aligned with
    /// `boards`; the engine/editor surface it only when the board is opened.
    pub board_errors: Vec<Option<WorldError>>,
}

impl PartialEq for World {
    fn eq(&self, other: &Self) -> bool {
        self.info == other.info && self.boards == other.boards && self.trailing == other.trailing
    }
}

impl Eq for World {}

impl World {
    /// Builds a world with no raw-board sidecars. Used by tests and by runtime
    /// snapshots whose boards are all decoded.
    pub fn new(info: WorldInfo, boards: Vec<Board>, trailing: Vec<u8>) -> Self {
        let raw_boards = vec![None; boards.len()];
        let board_errors = vec![None; boards.len()];
        Self {
            info,
            boards,
            trailing,
            raw_boards,
            board_errors,
        }
    }

    /// Returns the decode error for `index`, if that board failed to decode.
    pub fn board_error(&self, index: usize) -> Option<&WorldError> {
        self.board_errors.get(index).and_then(Option::as_ref)
    }

    /// Returns the raw bytes for a board that failed to decode.
    pub fn raw_board(&self, index: usize) -> Option<&[u8]> {
        self.raw_boards.get(index).and_then(|raw| raw.as_deref())
    }

    /// Clears any preserved raw record and decode error for `index` once the
    /// board has been replaced or edited in memory (`DIV-192`), so
    /// `serialize_world` writes the live in-memory `Board` instead of stale
    /// corrupt bytes.
    pub fn clear_raw_board(&mut self, index: usize) {
        if let Some(slot) = self.raw_boards.get_mut(index) {
            *slot = None;
        }
        if let Some(slot) = self.board_errors.get_mut(index) {
            *slot = None;
        }
    }
}

pub fn parse_world(data: &[u8]) -> Result<World, WorldError> {
    parse_world_with_progress(data, |_| {})
}

/// Parses a world while invoking `on_board` once per board, in order, before
/// that board is parsed. The reference `WorldLoad` calls `SidebarAnimateLoading`
/// before each board read (`SRC/GAME.PAS:743-748`).
pub fn parse_world_with_progress(
    data: &[u8],
    mut on_board: impl FnMut(usize),
) -> Result<World, WorldError> {
    if data.len() < WORLD_HEADER_SIZE {
        return Err(WorldError::TooShort {
            expected: WORLD_HEADER_SIZE,
            actual: data.len(),
        });
    }

    let mut reader = Reader::new(data);
    let first_word = reader.read_i16()?;
    let board_count = if first_word < 0 {
        if first_word != -1 {
            return Err(WorldError::UnsupportedVersion(first_word));
        }
        reader.read_i16()?
    } else {
        // Legacy format: the first word is the board count and there is no version marker.
        first_word
    };

    if board_count < 0 {
        return Err(WorldError::InvalidBoardCount(board_count));
    }

    let info = parse_world_info(&mut reader)?;
    reader.skip_to(WORLD_HEADER_SIZE)?;

    let count = board_count as usize + 1;
    let mut boards = Vec::with_capacity(count);
    let mut raw_boards = Vec::with_capacity(count);
    let mut board_errors = Vec::with_capacity(count);
    for index in 0..count {
        on_board(index);
        let length = reader.read_i16()?;
        if length < 0 {
            return Err(WorldError::InvalidBoardLength(length));
        }
        let board_data = reader.read_exact(length as usize)?;
        match parse_board(board_data) {
            Ok(board) => {
                boards.push(board);
                raw_boards.push(None);
                board_errors.push(None);
            }
            Err(error) => {
                // `WorldLoad` block-reads every board and decodes only the one
                // it opens (`SRC/GAME.PAS:743-752`). Keep the raw record and a
                // placeholder so an unvisited corrupt board does not reject the
                // world; the error is surfaced only when that board is opened.
                let name = board_name_from_raw(board_data);
                boards.push(placeholder_board(name));
                raw_boards.push(Some(board_data.to_vec()));
                board_errors.push(Some(error));
            }
        }
    }

    let trailing = reader.remaining_slice().to_vec();
    Ok(World {
        info,
        boards,
        trailing,
        raw_boards,
        board_errors,
    })
}

/// Parses only the world header and board 0, mirroring `WorldLoad(..., true)`
/// (`SRC/GAME.PAS:737-752`): it sets `BoardCount := 0`, `CurrentBoard := 0`,
/// and `IsSave := true` before reading only board 0. The later boards are not
/// read; the first `P` reloads the full world from disk (`1636-1638`).
pub fn parse_world_title_only(data: &[u8]) -> Result<World, WorldError> {
    if data.len() < WORLD_HEADER_SIZE {
        return Err(WorldError::TooShort {
            expected: WORLD_HEADER_SIZE,
            actual: data.len(),
        });
    }

    let mut reader = Reader::new(data);
    let first_word = reader.read_i16()?;
    let board_count = if first_word < 0 {
        if first_word != -1 {
            return Err(WorldError::UnsupportedVersion(first_word));
        }
        reader.read_i16()?
    } else {
        first_word
    };
    if board_count < 0 {
        return Err(WorldError::InvalidBoardCount(board_count));
    }

    let mut info = parse_world_info(&mut reader)?;
    reader.skip_to(WORLD_HEADER_SIZE)?;
    info.current_board = 0;
    info.is_save = true;

    let length = reader.read_i16()?;
    if length < 0 {
        return Err(WorldError::InvalidBoardLength(length));
    }
    let board_data = reader.read_exact(length as usize)?;
    let (board, raw, error) = match parse_board(board_data) {
        Ok(board) => (board, None, None),
        Err(error) => (
            placeholder_board(board_name_from_raw(board_data)),
            Some(board_data.to_vec()),
            Some(error),
        ),
    };

    Ok(World {
        info,
        boards: vec![board],
        trailing: Vec::new(),
        raw_boards: vec![raw],
        board_errors: vec![error],
    })
}

/// Reads only the 51-byte board name from a raw record so a corrupt board can
/// still be listed in the editor. Falls back to an empty name on a short record.
fn board_name_from_raw(data: &[u8]) -> PascalString<BOARD_NAME_CAPACITY> {
    let mut reader = Reader::new(data);
    PascalString::<BOARD_NAME_CAPACITY>::read(&mut reader).unwrap_or_default()
}

/// A blank board used in place of a record that failed to decode. The raw bytes
/// remain in `World::raw_boards`, so a save writes them back unchanged; the
/// placeholder is never opened without first checking `World::board_error`.
fn placeholder_board(name: PascalString<BOARD_NAME_CAPACITY>) -> Board {
    Board {
        name,
        tiles: [[Tile {
            element: 0,
            color: 0,
        }; BOARD_WIDTH]; BOARD_HEIGHT],
        info: BoardInfo {
            max_shots: 0,
            is_dark: false,
            is_dark_raw: 0,
            neighbor_boards: [0; 4],
            reenter_when_zapped: false,
            reenter_when_zapped_raw: 0,
            message: PascalString::new(""),
            start_player_x: 30,
            start_player_y: 12,
            time_limit_sec: 0,
            padding: [0; 16],
        },
        stats: vec![Stat {
            x: 30,
            y: 12,
            step_x: 0,
            step_y: 0,
            cycle: 1,
            p1: 0,
            p2: 0,
            p3: 0,
            follower: -1,
            leader: -1,
            under: Tile {
                element: 0,
                color: 0,
            },
            data_pointer: [0; 4],
            data_pos: 0,
            data: Vec::new(),
            shared_from: None,
            unk1: [0; 4],
            unk2: [0; 4],
        }],
        trailing: Vec::new(),
    }
}

pub fn serialize_world(world: &World) -> Result<Vec<u8>, WorldError> {
    if world.boards.is_empty() {
        return Err(WorldError::InvalidBoardCount(-1));
    }

    let board_count = world.boards.len() - 1;
    let board_count_i16 = i16::try_from(board_count).map_err(|_| WorldError::TooManyBoards {
        count: world.boards.len(),
    })?;

    let mut header = vec![0u8; WORLD_HEADER_SIZE];
    header[0..2].copy_from_slice(&(-1i16).to_le_bytes());
    header[2..4].copy_from_slice(&board_count_i16.to_le_bytes());

    let mut info_bytes = Vec::with_capacity(WORLD_INFO_SIZE);
    write_world_info(&world.info, &mut info_bytes);
    debug_assert_eq!(info_bytes.len(), WORLD_INFO_SIZE);
    header[4..4 + WORLD_INFO_SIZE].copy_from_slice(&info_bytes);

    let mut out = Vec::new();
    out.extend_from_slice(&header);

    for (index, board) in world.boards.iter().enumerate() {
        let board_bytes = if let Some(raw) = world.raw_board(index) {
            raw.to_vec()
        } else {
            serialize_board(board)?
        };
        let length = i16::try_from(board_bytes.len()).map_err(|_| WorldError::BoardTooLarge {
            len: board_bytes.len(),
        })?;
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(&board_bytes);
    }

    out.extend_from_slice(&world.trailing);
    Ok(out)
}

/// Parses one board record without its two-byte `.BRD` length prefix.
///
/// The record is the same bytes `serialize_world` writes after each board
/// length: the 51-byte name, RLE tiles, `BoardInfo`, stats, and inline data
/// (`SRC/GAME.PAS:216-278` `BoardOpen`).
pub fn parse_board_bytes(data: &[u8]) -> Result<Board, WorldError> {
    parse_board(data)
}

/// Serializes one board record without its two-byte `.BRD` length prefix
/// (`SRC/GAME.PAS:152-214` `BoardClose`).
pub fn serialize_board_bytes(board: &Board) -> Result<Vec<u8>, WorldError> {
    serialize_board(board)
}

fn parse_world_info(reader: &mut Reader<'_>) -> Result<WorldInfo, WorldError> {
    let ammo = reader.read_i16()?;
    let gems = reader.read_i16()?;

    let mut keys = [false; 7];
    let mut keys_raw = [0u8; 7];
    for (key, raw) in keys.iter_mut().zip(keys_raw.iter_mut()) {
        *raw = reader.read_u8()?;
        *key = *raw != 0;
    }

    let health = reader.read_i16()?;
    let current_board = reader.read_i16()?;
    let torches = reader.read_i16()?;
    let torch_ticks = reader.read_i16()?;
    let energizer_ticks = reader.read_i16()?;
    let unk1 = reader.read_i16()?;
    let score = reader.read_i16()?;

    let name = PascalString::<WORLD_NAME_CAPACITY>::read(reader)?;

    let mut flags = std::array::from_fn(|_| PascalString::<FLAG_CAPACITY>::default());
    for flag in &mut flags {
        *flag = PascalString::<FLAG_CAPACITY>::read(reader)?;
    }

    let board_time_sec = reader.read_i16()?;
    let board_time_hsec = reader.read_i16()?;
    let is_save_raw = reader.read_u8()?;
    let is_save = is_save_raw != 0;
    let padding = reader.read_array::<14>()?;

    Ok(WorldInfo {
        ammo,
        gems,
        keys,
        keys_raw,
        health,
        current_board,
        torches,
        torch_ticks,
        energizer_ticks,
        unk1,
        score,
        name,
        flags,
        board_time_sec,
        board_time_hsec,
        is_save,
        is_save_raw,
        padding,
    })
}

fn write_world_info(info: &WorldInfo, out: &mut Vec<u8>) {
    push_i16(out, info.ammo);
    push_i16(out, info.gems);
    for (key, raw) in info.keys.iter().zip(info.keys_raw) {
        write_flag_byte(out, raw, *key);
    }
    push_i16(out, info.health);
    push_i16(out, info.current_board);
    push_i16(out, info.torches);
    push_i16(out, info.torch_ticks);
    push_i16(out, info.energizer_ticks);
    push_i16(out, info.unk1);
    push_i16(out, info.score);
    info.name.write_to(out);
    for flag in &info.flags {
        flag.write_to(out);
    }
    push_i16(out, info.board_time_sec);
    push_i16(out, info.board_time_hsec);
    write_flag_byte(out, info.is_save_raw, info.is_save);
    out.extend_from_slice(&info.padding);
}

/// Writes a Turbo Pascal `Boolean` byte (`SRC/GAME.PAS:734-735`, `247`).
///
/// `WorldLoad` copies the header bytes verbatim, so a third-party file can
/// store a non-canonical byte such as `2`. While the decoded bool still agrees
/// with the raw byte, keep it for a byte-identical round trip. When game code
/// changes the value, write the canonical `0`/`1` that a Turbo Pascal Boolean
/// assignment produces.
fn write_flag_byte(out: &mut Vec<u8>, raw: u8, value: bool) {
    if (raw != 0) == value {
        out.push(raw);
    } else {
        out.push(u8::from(value));
    }
}

fn parse_board(data: &[u8]) -> Result<Board, WorldError> {
    // The two-byte board length cannot encode a record above `i16::MAX`.
    // The reference's 20,000-byte `TIoTmpBuf` is a DOS memory constraint; the
    // port deliberately accepts the full 16-bit length (see ADR 0037).
    if data.len() > MAX_BOARD_BYTES {
        return Err(WorldError::BoardTooLarge { len: data.len() });
    }

    let mut reader = Reader::new(data);
    let name = PascalString::<BOARD_NAME_CAPACITY>::read(&mut reader)?;
    let tiles = decode_rle(&mut reader)?;
    let info = parse_board_info(&mut reader)?;
    let stat_count = reader.read_i16()?;

    if stat_count < 0 {
        return Err(WorldError::InvalidStatCount(stat_count));
    }

    let mut stats: Vec<Stat> = Vec::new();
    for index in 0..=stat_count as usize {
        let raw = reader.read_array::<STAT_SIZE>()?;
        let data_len = i16::from_le_bytes([raw[23], raw[24]]);

        let mut data = Vec::new();
        let mut shared_from = None;

        if data_len > 0 {
            data = reader.read_exact(data_len as usize)?.to_vec();
        } else if data_len < 0 {
            let target = data_len
                .checked_neg()
                .ok_or(WorldError::InvalidSharedData {
                    stat: index,
                    target: data_len,
                })?;
            let target = target as usize;
            if target == 0 || target >= stats.len() {
                return Err(WorldError::InvalidSharedData {
                    stat: index,
                    target: data_len,
                });
            }
            data = stats[target].data.clone();
            shared_from = Some(target as u16);
        }

        stats.push(Stat {
            x: raw[0],
            y: raw[1],
            step_x: i16::from_le_bytes([raw[2], raw[3]]),
            step_y: i16::from_le_bytes([raw[4], raw[5]]),
            cycle: i16::from_le_bytes([raw[6], raw[7]]),
            p1: raw[8],
            p2: raw[9],
            p3: raw[10],
            follower: i16::from_le_bytes([raw[11], raw[12]]),
            leader: i16::from_le_bytes([raw[13], raw[14]]),
            under: Tile {
                element: raw[15],
                color: raw[16],
            },
            data_pointer: [raw[17], raw[18], raw[19], raw[20]],
            data_pos: i16::from_le_bytes([raw[21], raw[22]]),
            data,
            shared_from,
            unk1: [raw[25], raw[26], raw[27], raw[28]],
            unk2: [raw[29], raw[30], raw[31], raw[32]],
        });
    }

    let trailing = reader.remaining_slice().to_vec();
    Ok(Board {
        name,
        tiles,
        info,
        stats,
        trailing,
    })
}

fn serialize_board(board: &Board) -> Result<Vec<u8>, WorldError> {
    let mut out = Vec::new();
    board.name.write_to(&mut out);
    encode_rle(&board.tiles, &mut out);
    write_board_info(&board.info, &mut out);

    let stat_count = board
        .stats
        .len()
        .checked_sub(1)
        .ok_or(WorldError::EmptyBoardStats)?;
    let stat_count_i16 = i16::try_from(stat_count)
        .map_err(|_| WorldError::InvalidStatCount(stat_count.min(i16::MAX as usize) as i16))?;
    out.extend_from_slice(&stat_count_i16.to_le_bytes());

    // `BoardClose` (`SRC/GAME.PAS:192-198`, DIV-057) scans every
    // earlier stat without `break` when deduplicating shared non-empty data, so
    // each later member of a shared group links to the *largest* earlier member
    // (`-1, -2`, not `-1, -1`), and an empty shared member saves `DataLen 0`.
    let mut group_roots: Vec<usize> = Vec::with_capacity(board.stats.len());
    let mut latest_in_group: Vec<Option<usize>> = vec![None; board.stats.len()];

    for (index, stat) in board.stats.iter().enumerate() {
        let data_len = if let Some(target) = stat.shared_from {
            let target_index = target as usize;
            if target == 0 || target_index >= index {
                return Err(WorldError::InvalidSharedData {
                    stat: index,
                    target: target.min(i16::MAX as u16) as i16,
                });
            }
            if stat.data != board.stats[target_index].data {
                return Err(WorldError::InvalidSharedData {
                    stat: index,
                    target: target.min(i16::MAX as u16) as i16,
                });
            }
            let root = group_roots[target_index];
            group_roots.push(root);
            if stat.data.is_empty() {
                0
            } else {
                let link_index = latest_in_group[root].unwrap_or(target_index);
                latest_in_group[root] = Some(index);
                let link =
                    i16::try_from(link_index).map_err(|_| WorldError::InvalidSharedData {
                        stat: index,
                        target: link_index.min(i16::MAX as usize) as i16,
                    })?;
                -link
            }
        } else {
            group_roots.push(index);
            if index > 0 && !stat.data.is_empty() {
                latest_in_group[index] = Some(index);
            }
            i16::try_from(stat.data.len()).map_err(|_| WorldError::DataTooLarge {
                stat: index,
                len: stat.data.len(),
            })?
        };

        let mut raw = [0u8; STAT_SIZE];
        raw[0] = stat.x;
        raw[1] = stat.y;
        raw[2..4].copy_from_slice(&stat.step_x.to_le_bytes());
        raw[4..6].copy_from_slice(&stat.step_y.to_le_bytes());
        raw[6..8].copy_from_slice(&stat.cycle.to_le_bytes());
        raw[8] = stat.p1;
        raw[9] = stat.p2;
        raw[10] = stat.p3;
        raw[11..13].copy_from_slice(&stat.follower.to_le_bytes());
        raw[13..15].copy_from_slice(&stat.leader.to_le_bytes());
        raw[15] = stat.under.element;
        raw[16] = stat.under.color;
        raw[17..21].copy_from_slice(&stat.data_pointer);
        raw[21..23].copy_from_slice(&stat.data_pos.to_le_bytes());
        raw[23..25].copy_from_slice(&data_len.to_le_bytes());
        raw[25..29].copy_from_slice(&stat.unk1);
        raw[29..33].copy_from_slice(&stat.unk2);

        out.extend_from_slice(&raw);
        if data_len > 0 {
            out.extend_from_slice(&stat.data);
        }
    }

    out.extend_from_slice(&board.trailing);
    // The two-byte board length cannot encode a record above `i16::MAX`. The
    // reference's 20,000-byte `TIoTmpBuf` is a DOS memory constraint; the port
    // supports the full 16-bit length and rejects only records the format
    // cannot encode.
    if out.len() > MAX_BOARD_BYTES {
        return Err(WorldError::BoardTooLarge { len: out.len() });
    }
    Ok(out)
}

fn parse_board_info(reader: &mut Reader<'_>) -> Result<BoardInfo, WorldError> {
    let max_shots = reader.read_u8()?;
    let is_dark_raw = reader.read_u8()?;
    let is_dark = is_dark_raw != 0;
    let neighbor_boards = reader.read_array::<4>()?;
    let reenter_when_zapped_raw = reader.read_u8()?;
    let reenter_when_zapped = reenter_when_zapped_raw != 0;
    let message = PascalString::<MESSAGE_CAPACITY>::read(reader)?;
    let start_player_x = reader.read_u8()?;
    let start_player_y = reader.read_u8()?;
    let time_limit_sec = reader.read_i16()?;
    let padding = reader.read_array::<16>()?;

    Ok(BoardInfo {
        max_shots,
        is_dark,
        is_dark_raw,
        neighbor_boards,
        reenter_when_zapped,
        reenter_when_zapped_raw,
        message,
        start_player_x,
        start_player_y,
        time_limit_sec,
        padding,
    })
}

fn write_board_info(info: &BoardInfo, out: &mut Vec<u8>) {
    out.push(info.max_shots);
    write_flag_byte(out, info.is_dark_raw, info.is_dark);
    out.extend_from_slice(&info.neighbor_boards);
    write_flag_byte(out, info.reenter_when_zapped_raw, info.reenter_when_zapped);
    info.message.write_to(out);
    out.push(info.start_player_x);
    out.push(info.start_player_y);
    push_i16(out, info.time_limit_sec);
    out.extend_from_slice(&info.padding);
}

fn decode_rle(reader: &mut Reader<'_>) -> Result<[[Tile; BOARD_WIDTH]; BOARD_HEIGHT], WorldError> {
    let mut tiles = [[Tile::default(); BOARD_WIDTH]; BOARD_HEIGHT];
    let mut count = 0u8;
    let mut tile = Tile::default();

    for row in &mut tiles {
        for slot in row {
            if count == 0 {
                let run = reader.read_exact(3)?;
                count = run[0];
                tile = Tile {
                    element: run[1],
                    color: run[2],
                };
            }
            *slot = tile;
            count = count.wrapping_sub(1);
        }
    }

    Ok(tiles)
}

fn encode_rle(tiles: &[[Tile; BOARD_WIDTH]; BOARD_HEIGHT], out: &mut Vec<u8>) {
    let mut index = 0;
    while index < TILE_COUNT {
        let tile = tiles[index / BOARD_WIDTH][index % BOARD_WIDTH];
        let mut count = 1u8;

        while count < 255 && index + (count as usize) < TILE_COUNT {
            let next_index = index + count as usize;
            let next = tiles[next_index / BOARD_WIDTH][next_index % BOARD_WIDTH];
            if next != tile {
                break;
            }
            count += 1;
        }

        out.push(count);
        out.push(tile.element);
        out.push(tile.color);
        index += count as usize;
    }
}

fn push_i16(out: &mut Vec<u8>, value: i16) {
    out.extend_from_slice(&value.to_le_bytes());
}

struct Reader<'a> {
    data: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, position: 0 }
    }

    fn read_exact(&mut self, length: usize) -> Result<&'a [u8], WorldError> {
        let end = self
            .position
            .checked_add(length)
            .ok_or(WorldError::UnexpectedEof {
                offset: self.position,
                needed: length,
                actual: self.data.len(),
            })?;

        if end > self.data.len() {
            return Err(WorldError::UnexpectedEof {
                offset: self.position,
                needed: length,
                actual: self.data.len(),
            });
        }

        let bytes = &self.data[self.position..end];
        self.position = end;
        Ok(bytes)
    }

    fn read_u8(&mut self) -> Result<u8, WorldError> {
        Ok(self.read_exact(1)?[0])
    }

    fn read_i16(&mut self) -> Result<i16, WorldError> {
        let bytes = self.read_exact(2)?;
        Ok(i16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn read_array<const N: usize>(&mut self) -> Result<[u8; N], WorldError> {
        let bytes = self.read_exact(N)?;
        let mut array = [0u8; N];
        array.copy_from_slice(bytes);
        Ok(array)
    }

    fn skip_to(&mut self, position: usize) -> Result<(), WorldError> {
        if position > self.data.len() {
            return Err(WorldError::UnexpectedEof {
                offset: self.position,
                needed: position.saturating_sub(self.position),
                actual: self.data.len(),
            });
        }
        self.position = position;
        Ok(())
    }

    fn remaining_slice(&self) -> &'a [u8] {
        &self.data[self.position..]
    }
}

/// Removes one stat and shifts later stats down, mirroring `RemoveStat`
/// (`SRC/GAME.PAS:927-969`). The removed stat's `Under` tile is restored and
/// every `Follower`/`Leader`/`shared_from` reference is adjusted to the new
/// indices. This is the editor's immediate-removal path.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn remove_stat(board: &mut Board, stat_id: usize) {
    if stat_id >= board.stats.len() {
        return;
    }

    let under = board.stats[stat_id].under;
    let x = board.stats[stat_id].x as i16;
    let y = board.stats[stat_id].y as i16;
    if (1..=BOARD_WIDTH as i16).contains(&x) && (1..=BOARD_HEIGHT as i16).contains(&y) {
        board.tiles[(y - 1) as usize][(x - 1) as usize] = under;
    }

    shift_stats(board, stat_id);
}

/// Returns the owner index of `stat_id`'s shared `Data` buffer by walking its
/// `shared_from` chain to the root. DOS shares one pointer (`SRC/GAME.PAS:933-941`),
/// so every member of the group has the same root; the port's `shared_from`
/// chain records that pointer identity.
pub(crate) fn shared_data_root(stats: &[Stat], stat_id: usize) -> usize {
    let mut root = stat_id;
    while let Some(target) = stats[root].shared_from {
        let target = target as usize;
        // The parser only accepts earlier targets, so the chain is acyclic.
        if target >= root || target >= stats.len() {
            break;
        }
        root = target;
    }
    root
}

/// Returns every stat that shares `stat_id`'s `Data` buffer, including the
/// owner. The group is the whole chain rooted at the same owner, not only the
/// stats that point directly at `stat_id`.
pub(crate) fn shared_data_group(stats: &[Stat], stat_id: usize) -> Vec<usize> {
    let root = shared_data_root(stats, stat_id);
    (0..stats.len())
        .filter(|&index| shared_data_root(stats, index) == root)
        .collect()
}

/// Re-links the surviving members of a shared-data group after one member is
/// removed, mirroring `BoardClose`'s largest-earlier-sharer scan
/// (`SRC/GAME.PAS:192-198`): the earliest survivor owns the buffer and each
/// later survivor links to the immediately preceding one. `group` holds the
/// pre-removal indices; the stats slice is already compacted.
pub(crate) fn relink_shared_group(stats: &mut [Stat], group: &[usize], removed: usize) {
    let mut survivors: Vec<usize> = group
        .iter()
        .copied()
        .filter(|&index| index != removed)
        .map(|index| if index > removed { index - 1 } else { index })
        .collect();
    survivors.sort_unstable();
    for (position, &index) in survivors.iter().enumerate() {
        stats[index].shared_from = if position == 0 {
            None
        } else {
            Some(survivors[position - 1] as u16)
        };
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn shift_stats(board: &mut Board, stat_id: usize) {
    // `RemoveStat` keeps a shared `Data` buffer alive while another stat still
    // points at it (`SRC/GAME.PAS:933-941`). Removing a middle sharer must
    // therefore keep the whole group sharing, not just the direct dependents.
    let group = shared_data_group(&board.stats, stat_id);
    let mut in_group = vec![false; board.stats.len()];
    for &index in &group {
        in_group[index] = true;
    }

    let removed = stat_id as i16;
    for index in 1..board.stats.len() {
        let follower = board.stats[index].follower;
        if follower >= removed {
            board.stats[index].follower = if follower == removed {
                -1
            } else {
                follower - 1
            };
        }
        let leader = board.stats[index].leader;
        if leader >= removed {
            board.stats[index].leader = if leader == removed { -1 } else { leader - 1 };
        }
    }

    // Group members are re-linked after the shift; every other stat only needs
    // its target decremented.
    for (index, stat) in board.stats.iter_mut().enumerate() {
        if in_group[index] {
            continue;
        }
        if let Some(target) = stat.shared_from
            && target as usize > stat_id
        {
            stat.shared_from = Some(target - 1);
        }
    }

    for index in (stat_id + 1)..board.stats.len() {
        board.stats[index - 1] = board.stats[index].clone();
    }
    board.stats.pop();

    relink_shared_group(&mut board.stats, &group, stat_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rle_zero_count_decodes_as_256_tiles() {
        let mut data = vec![0, 5, 3];
        let mut remaining = TILE_COUNT - 256;

        while remaining > 0 {
            let count = remaining.min(255) as u8;
            data.extend_from_slice(&[count, 5, 3]);
            remaining -= count as usize;
        }

        let mut reader = Reader::new(&data);
        let tiles = decode_rle(&mut reader).unwrap();

        assert_eq!(reader.remaining_slice().len(), 0);
        for row in tiles {
            for tile in row {
                assert_eq!(
                    tile,
                    Tile {
                        element: 5,
                        color: 3
                    }
                );
            }
        }
    }

    #[test]
    fn rle_encoding_splits_runs_at_255() {
        let tiles = [[Tile {
            element: 1,
            color: 2,
        }; BOARD_WIDTH]; BOARD_HEIGHT];
        let mut encoded = Vec::new();
        encode_rle(&tiles, &mut encoded);

        assert_eq!(encoded.len(), 6 * 3);
        assert_eq!(&encoded[0..3], &[255, 1, 2]);
        assert_eq!(&encoded[3..6], &[255, 1, 2]);
    }

    fn empty_world_info() -> WorldInfo {
        WorldInfo {
            ammo: 0,
            gems: 0,
            keys: [false; 7],
            keys_raw: [0; 7],
            health: 100,
            current_board: 0,
            torches: 0,
            torch_ticks: 0,
            energizer_ticks: 0,
            unk1: 0,
            score: 0,
            name: PascalString::new("Legacy"),
            flags: std::array::from_fn(|_| PascalString::new("")),
            board_time_sec: 0,
            board_time_hsec: 0,
            is_save: false,
            is_save_raw: 0,
            padding: [0; 14],
        }
    }

    fn empty_stat() -> Stat {
        Stat {
            x: 30,
            y: 12,
            step_x: 0,
            step_y: 0,
            cycle: 1,
            p1: 0,
            p2: 0,
            p3: 0,
            follower: 0,
            leader: 0,
            under: Tile::default(),
            data_pointer: [0; 4],
            data_pos: 0,
            data: Vec::new(),
            shared_from: None,
            unk1: [0; 4],
            unk2: [0; 4],
        }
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
                start_player_x: 30,
                start_player_y: 12,
                time_limit_sec: 0,
                padding: [0; 16],
            },
            stats: vec![empty_stat()],
            trailing: Vec::new(),
        }
    }

    #[test]
    fn legacy_header_is_upgraded_to_canonical_format() {
        let canonical_world = World {
            info: empty_world_info(),
            boards: vec![empty_board("Legacy")],
            trailing: Vec::new(),
            raw_boards: Vec::new(),
            board_errors: Vec::new(),
        };
        let canonical = serialize_world(&canonical_world).unwrap();

        let mut legacy = canonical.clone();
        legacy.copy_within(4..4 + WORLD_INFO_SIZE, 2);
        legacy[0..2].copy_from_slice(&0i16.to_le_bytes());
        legacy[2 + WORLD_INFO_SIZE..WORLD_HEADER_SIZE].fill(0);

        let parsed = parse_world(&legacy).unwrap();
        assert_eq!(parsed.boards.len(), 1);
        assert_eq!(parsed.boards[0].name.as_bytes(), b"Legacy");
        assert_eq!(serialize_world(&parsed).unwrap(), canonical);
    }

    // Reference: `WorldLoad` calls `SidebarAnimateLoading` before each board
    // read (`SRC/GAME.PAS:743-748`). The callback fires once per board, in
    // order, before parsing.
    #[test]
    fn progress_callback_fires_once_per_board_in_order() {
        let world = World {
            info: empty_world_info(),
            boards: vec![empty_board("One"), empty_board("Two"), empty_board("Three")],
            trailing: Vec::new(),
            raw_boards: Vec::new(),
            board_errors: Vec::new(),
        };
        let bytes = serialize_world(&world).unwrap();

        let mut seen = Vec::new();
        let parsed = parse_world_with_progress(&bytes, |index| seen.push(index)).unwrap();
        assert_eq!(seen, vec![0, 1, 2]);
        assert_eq!(parsed, world);
    }

    #[test]
    fn negative_data_len_shares_earlier_stat_data() {
        let mut board = empty_board("Shared");
        let mut source = empty_stat();
        source.data = b"hello".to_vec();
        board.stats.push(source);

        let mut shared = empty_stat();
        shared.data = b"hello".to_vec();
        shared.shared_from = Some(1);
        board.stats.push(shared);

        let world = World {
            info: empty_world_info(),
            boards: vec![board],
            trailing: Vec::new(),
            raw_boards: Vec::new(),
            board_errors: Vec::new(),
        };
        let bytes = serialize_world(&world).unwrap();

        let parsed = parse_world(&bytes).unwrap();
        let stats = &parsed.boards[0].stats;
        assert_eq!(stats.len(), 3);
        assert_eq!(stats[1].data, b"hello");
        assert_eq!(stats[2].data, b"hello");
        assert_eq!(stats[2].shared_from, Some(1));
        assert_eq!(serialize_world(&parsed).unwrap(), bytes);
    }

    // Reference: `WorldLoad` copies the `WorldInfo`/`BoardInfo` bytes verbatim
    // (`SRC/GAME.PAS:734-735`, `247`), so a third-party boolean byte of 2 is
    // preserved on an unedited round trip. The decoded bool still drives
    // gameplay; `write_flag_byte` keeps the raw byte while the two agree.
    #[test]
    fn noncanonical_boolean_bytes_round_trip_in_dos() {
        let mut world = World {
            info: empty_world_info(),
            boards: vec![empty_board("Bools")],
            trailing: Vec::new(),
            raw_boards: Vec::new(),
            board_errors: Vec::new(),
        };
        world.info.is_save = true;
        world.info.keys[2] = true;
        world.boards[0].info.is_dark = true;
        world.boards[0].info.reenter_when_zapped = true;
        let mut bytes = serialize_world(&world).unwrap();

        let board_info = board_stat_count_offset(&world.boards[0]) - BOARD_INFO_SIZE;
        let board_start = WORLD_HEADER_SIZE + 2;
        bytes[4 + 4 + 2] = 2; // keys[2]
        bytes[4 + 260] = 2; // IsSave
        bytes[board_start + board_info + 1] = 2; // IsDark
        bytes[board_start + board_info + 6] = 2; // ReenterWhenZapped

        let parsed = parse_world(&bytes).unwrap();
        assert!(parsed.info.is_save);
        assert!(parsed.info.keys[2]);
        assert!(parsed.boards[0].info.is_dark);
        assert!(parsed.boards[0].info.reenter_when_zapped);

        let round = serialize_world(&parsed).unwrap();
        assert_eq!(round[4 + 4 + 2], 2, "DOS preserves the Keys byte");
        assert_eq!(round[4 + 260], 2, "DOS preserves the IsSave byte");
        assert_eq!(
            round[board_start + board_info + 1],
            2,
            "DOS preserves the IsDark byte"
        );
        assert_eq!(
            round[board_start + board_info + 6],
            2,
            "DOS preserves the ReenterWhenZapped byte"
        );

        // A Boolean assignment in Turbo Pascal writes the canonical byte, so
        // changing the decoded value replaces the preserved raw byte.
        let mut edited = parsed.clone();
        edited.info.keys[2] = false;
        edited.boards[0].info.is_dark = false;
        let edited_bytes = serialize_world(&edited).unwrap();
        assert_eq!(
            edited_bytes[4 + 4 + 2],
            0,
            "a cleared Keys entry writes the canonical 0"
        );
        assert_eq!(
            edited_bytes[board_start + board_info + 1],
            0,
            "a cleared IsDark writes the canonical 0"
        );
    }

    // Control: canonical 0/1 boolean bytes still round-trip.
    #[test]
    fn canonical_boolean_bytes_round_trip_as_zero_and_one() {
        let mut world = World {
            info: empty_world_info(),
            boards: vec![empty_board("Canonical")],
            trailing: Vec::new(),
            raw_boards: Vec::new(),
            board_errors: Vec::new(),
        };
        world.info.is_save = true;
        world.info.keys[2] = true;
        world.boards[0].info.is_dark = true;
        world.boards[0].info.reenter_when_zapped = true;
        let bytes = serialize_world(&world).unwrap();

        let board_info = board_stat_count_offset(&world.boards[0]) - BOARD_INFO_SIZE;
        let board_start = WORLD_HEADER_SIZE + 2;
        assert_eq!(bytes[4 + 4 + 2], 1, "a set Keys entry writes 1");
        assert_eq!(bytes[4 + 260], 1, "a set IsSave writes 1");
        assert_eq!(
            bytes[board_start + board_info + 1],
            1,
            "a set IsDark writes 1"
        );
        assert_eq!(
            bytes[board_start + board_info + 6],
            1,
            "a set ReenterWhenZapped writes 1"
        );

        let parsed = parse_world(&bytes).unwrap();
        assert_eq!(serialize_world(&parsed).unwrap(), bytes);
    }

    // Reference: `WorldLoad` copies the Pascal string header and reads its
    // stored length, so an overlong length byte reads into the neighboring
    // bytes (`SRC/GAME.PAS:734-735`). The port clamps `PascalString::len()` to
    // `CAP - 1` (`src/world/mod.rs:108-119`), a safety choice analogous to
    // DIV-127. This pins the clamp.
    #[test]
    fn overlong_pascal_string_lengths_are_clamped() {
        let board = empty_board("Name");
        let mut bytes = serialize_board(&board).unwrap();
        bytes[0] = 200; // Board name length; `BOARD_NAME_CAPACITY` is 51.

        let parsed = parse_board(&bytes).unwrap();
        assert_eq!(
            parsed.name.as_bytes().len(),
            BOARD_NAME_CAPACITY - 1,
            "the decoded name stops at the fixed-width capacity"
        );
        assert_eq!(
            parsed.name.raw()[0],
            200,
            "the raw length byte is preserved for byte-identical round trips"
        );
    }

    // Reference: `Flags` is `array[1..MAX_FLAG] of string[20]`
    // (`SRC/GAMEVARS.PAS:120`), so a corrupt length byte above 20 reads into the
    // next flag in DOS. The port clamps the decoded length to 20 as a safety
    // choice, analogous to DIV-127.
    #[test]
    fn overlong_flag_lengths_are_clamped() {
        let world = World {
            info: empty_world_info(),
            boards: vec![empty_board("Flag")],
            trailing: Vec::new(),
            raw_boards: Vec::new(),
            board_errors: Vec::new(),
        };
        let mut bytes = serialize_world(&world).unwrap();
        // `WorldInfo` starts at byte 4; the ten 21-byte flags start after the
        // 46-byte scalar/name prefix.
        let first_flag = 4 + 46;
        bytes[first_flag] = 200;

        let parsed = parse_world(&bytes).unwrap();
        assert_eq!(
            parsed.info.flags[0].as_bytes().len(),
            FLAG_CAPACITY - 1,
            "the decoded flag stops at the fixed-width capacity"
        );
        assert_eq!(
            parsed.info.flags[0].raw()[0],
            200,
            "the raw length byte is preserved for byte-identical round trips"
        );
    }

    fn board_stat_count_offset(board: &Board) -> usize {
        let mut rle = Vec::new();
        encode_rle(&board.tiles, &mut rle);
        BOARD_NAME_CAPACITY + rle.len() + BOARD_INFO_SIZE
    }

    fn stat_offset(board: &Board, index: usize) -> usize {
        let inline_data: usize = board.stats[..index]
            .iter()
            .filter(|stat| stat.shared_from.is_none())
            .map(|stat| stat.data.len())
            .sum();
        board_stat_count_offset(board) + 2 + index * STAT_SIZE + inline_data
    }

    fn raw_stat(x: u8, y: u8, cycle: i16, data_len: i16) -> [u8; STAT_SIZE] {
        let mut raw = [0u8; STAT_SIZE];
        raw[0] = x;
        raw[1] = y;
        raw[6..8].copy_from_slice(&cycle.to_le_bytes());
        raw[23..25].copy_from_slice(&data_len.to_le_bytes());
        raw
    }

    #[test]
    fn too_short_world_is_rejected() {
        let data = vec![0u8; WORLD_HEADER_SIZE - 1];
        assert_eq!(
            parse_world(&data),
            Err(WorldError::TooShort {
                expected: WORLD_HEADER_SIZE,
                actual: WORLD_HEADER_SIZE - 1,
            })
        );
    }

    #[test]
    fn unsupported_version_and_negative_board_count_are_rejected() {
        let mut data = vec![0u8; WORLD_HEADER_SIZE];
        data[0..2].copy_from_slice(&(-2i16).to_le_bytes());
        assert_eq!(parse_world(&data), Err(WorldError::UnsupportedVersion(-2)));

        data[0..2].copy_from_slice(&(-1i16).to_le_bytes());
        data[2..4].copy_from_slice(&(-1i16).to_le_bytes());
        assert_eq!(parse_world(&data), Err(WorldError::InvalidBoardCount(-1)));
    }

    #[test]
    fn truncated_world_is_rejected() {
        let world = World {
            info: empty_world_info(),
            boards: vec![empty_board("Truncated")],
            trailing: Vec::new(),
            raw_boards: Vec::new(),
            board_errors: Vec::new(),
        };
        let bytes = serialize_world(&world).unwrap();
        let truncated = &bytes[..bytes.len() - 1];
        assert!(matches!(
            parse_world(truncated),
            Err(WorldError::UnexpectedEof { .. })
        ));
    }

    #[test]
    fn negative_board_length_is_rejected() {
        let world = World {
            info: empty_world_info(),
            boards: vec![empty_board("Bad")],
            trailing: Vec::new(),
            raw_boards: Vec::new(),
            board_errors: Vec::new(),
        };
        let mut bytes = serialize_world(&world).unwrap();
        bytes[WORLD_HEADER_SIZE..WORLD_HEADER_SIZE + 2].copy_from_slice(&(-1i16).to_le_bytes());
        assert_eq!(parse_world(&bytes), Err(WorldError::InvalidBoardLength(-1)));
    }

    #[test]
    fn negative_stat_count_is_rejected() {
        let board = empty_board("BadStats");
        let mut bytes = serialize_board(&board).unwrap();
        let offset = board_stat_count_offset(&board);
        bytes[offset..offset + 2].copy_from_slice(&(-1i16).to_le_bytes());
        assert_eq!(parse_board(&bytes), Err(WorldError::InvalidStatCount(-1)));
    }

    #[test]
    fn invalid_shared_target_is_rejected() {
        let mut board = empty_board("BadShare");
        let mut source = empty_stat();
        source.data = b"hello".to_vec();
        board.stats.push(source);
        let mut shared = empty_stat();
        shared.data = b"hello".to_vec();
        shared.shared_from = Some(1);
        board.stats.push(shared);

        let mut bytes = serialize_board(&board).unwrap();
        let offset = stat_offset(&board, 2) + 23;
        bytes[offset..offset + 2].copy_from_slice(&(-5i16).to_le_bytes());

        assert_eq!(
            parse_board(&bytes),
            Err(WorldError::InvalidSharedData {
                stat: 2,
                target: -5,
            })
        );
    }

    #[test]
    fn i16_min_data_len_is_rejected() {
        let mut board = empty_board("MinShare");
        let mut source = empty_stat();
        source.data = b"hello".to_vec();
        board.stats.push(source);
        let mut shared = empty_stat();
        shared.data = b"hello".to_vec();
        shared.shared_from = Some(1);
        board.stats.push(shared);

        let mut bytes = serialize_board(&board).unwrap();
        let offset = stat_offset(&board, 2) + 23;
        bytes[offset..offset + 2].copy_from_slice(&i16::MIN.to_le_bytes());

        assert_eq!(
            parse_board(&bytes),
            Err(WorldError::InvalidSharedData {
                stat: 2,
                target: i16::MIN,
            })
        );
    }

    #[test]
    fn inconsistent_shared_data_is_rejected() {
        let mut board = empty_board("Mismatch");
        let mut source = empty_stat();
        source.data = b"hello".to_vec();
        board.stats.push(source);
        let mut shared = empty_stat();
        shared.data = b"world".to_vec();
        shared.shared_from = Some(1);
        board.stats.push(shared);

        assert_eq!(
            serialize_board(&board),
            Err(WorldError::InvalidSharedData { stat: 2, target: 1 })
        );
    }

    #[test]
    fn oversized_stat_data_is_rejected() {
        let mut board = empty_board("BigData");
        let mut big = empty_stat();
        big.data = vec![0u8; i16::MAX as usize + 1];
        board.stats.push(big);

        assert_eq!(
            serialize_board(&board),
            Err(WorldError::DataTooLarge {
                stat: 1,
                len: i16::MAX as usize + 1,
            })
        );
    }

    #[test]
    fn board_without_stat_zero_is_rejected() {
        let mut board = empty_board("NoStats");
        board.stats.clear();
        assert_eq!(serialize_board(&board), Err(WorldError::EmptyBoardStats));
    }

    /// Builds a board whose serialized record is exactly `limit` bytes.
    fn board_at_limit(limit: usize) -> Board {
        let mut board = empty_board("Limit");
        let base = serialize_board(&board).unwrap().len();
        let mut filler = empty_stat();
        filler.data = vec![0u8; limit - base - STAT_SIZE];
        board.stats.push(filler);
        board
    }

    // The reference's 20,000-byte `TIoTmpBuf` (`SRC/GAMEVARS.PAS:149`) is a
    // DOS memory constraint, not a format limit. The port deliberately accepts
    // the full 16-bit board record length (ADR 0037).
    #[test]
    fn board_over_the_dos_buffer_limit_round_trips() {
        let board = board_at_limit(20_001);
        let bytes = serialize_board(&board).unwrap();
        assert_eq!(bytes.len(), 20_001);
        assert_eq!(parse_board(&bytes), Ok(board));
    }

    #[test]
    fn board_at_the_format_limit_round_trips() {
        let board = board_at_limit(MAX_BOARD_BYTES);
        let bytes = serialize_board(&board).unwrap();
        assert_eq!(bytes.len(), MAX_BOARD_BYTES);
        assert_eq!(parse_board(&bytes), Ok(board));
    }

    #[test]
    fn board_one_byte_over_the_format_limit_is_rejected() {
        let mut board = board_at_limit(MAX_BOARD_BYTES);
        let last = board.stats.last_mut().unwrap();
        last.data.push(0);

        assert_eq!(
            serialize_board(&board),
            Err(WorldError::BoardTooLarge {
                len: MAX_BOARD_BYTES + 1
            })
        );
        assert_eq!(
            parse_board(&vec![0u8; MAX_BOARD_BYTES + 1]),
            Err(WorldError::BoardTooLarge {
                len: MAX_BOARD_BYTES + 1
            })
        );
    }

    #[test]
    fn oversized_board_is_rejected() {
        let mut board = empty_board("TooBig");
        let mut big = empty_stat();
        big.data = vec![0u8; i16::MAX as usize];
        board.stats.push(big);
        let world = World {
            info: empty_world_info(),
            boards: vec![board],
            trailing: Vec::new(),
            raw_boards: Vec::new(),
            board_errors: Vec::new(),
        };

        match serialize_world(&world) {
            Err(WorldError::BoardTooLarge { len }) => {
                assert!(len > MAX_BOARD_BYTES);
            }
            other => panic!("expected BoardTooLarge, got {other:?}"),
        }
    }

    #[test]
    fn legacy_board_over_the_dos_buffer_limit_loads() {
        let bytes = serialize_board(&board_at_limit(20_001)).unwrap();
        let mut world = vec![0u8; WORLD_HEADER_SIZE];
        world[0..2].copy_from_slice(&(-1i16).to_le_bytes());
        world[2..4].copy_from_slice(&0i16.to_le_bytes());
        world.extend_from_slice(&(bytes.len() as i16).to_le_bytes());
        world.extend_from_slice(&bytes);

        let parsed = parse_world(&world).expect("a 20,001-byte board loads");
        assert_eq!(parsed.boards.len(), 1);
        assert_eq!(serialize_world(&parsed).unwrap(), world);
    }

    #[test]
    fn raw_negative_data_len_layout_parses_and_round_trips() {
        let mut board = Vec::new();
        let mut name = [0u8; BOARD_NAME_CAPACITY];
        name[0] = 1;
        name[1] = b'B';
        board.extend_from_slice(&name);
        for _ in 0..5 {
            board.extend_from_slice(&[255, 0, 0]);
        }
        board.extend_from_slice(&[225, 0, 0]);
        board.extend_from_slice(&[0u8; BOARD_INFO_SIZE]);
        board.extend_from_slice(&2i16.to_le_bytes());
        board.extend_from_slice(&raw_stat(30, 12, 1, 0));
        board.extend_from_slice(&raw_stat(0, 0, 1, 5));
        board.extend_from_slice(b"hello");
        board.extend_from_slice(&raw_stat(0, 0, 1, -1));

        let mut bytes = vec![0u8; WORLD_HEADER_SIZE];
        bytes[0..2].copy_from_slice(&(-1i16).to_le_bytes());
        bytes[2..4].copy_from_slice(&0i16.to_le_bytes());
        bytes.extend_from_slice(&(board.len() as i16).to_le_bytes());
        bytes.extend_from_slice(&board);

        let world = parse_world(&bytes).unwrap();
        let stats = &world.boards[0].stats;
        assert_eq!(stats.len(), 3);
        assert_eq!(stats[1].data, b"hello");
        assert_eq!(stats[2].data, b"hello");
        assert_eq!(stats[2].shared_from, Some(1));
        assert_eq!(serialize_world(&world).unwrap(), bytes);
    }

    // Reference: SRC/GAME.PAS:927-969 RemoveStat restores `Under` and shifts
    // later stats while adjusting Follower/Leader.
    #[test]
    fn remove_stat_restores_under_and_shifts_later_stats() {
        let mut board = empty_board("Remove");
        let mut first = empty_stat();
        first.x = 5;
        first.y = 5;
        first.under = Tile {
            element: 1,
            color: 0x0E,
        };
        board.stats.push(first);
        let mut second = empty_stat();
        second.x = 6;
        second.y = 5;
        second.follower = 2;
        second.leader = 2;
        board.stats.push(second);
        board.tiles[4][4] = Tile {
            element: 36,
            color: 0x0F,
        };

        remove_stat(&mut board, 1);
        assert_eq!(
            board.tiles[4][4],
            Tile {
                element: 1,
                color: 0x0E
            }
        );
        assert_eq!(board.stats.len(), 2);
        assert_eq!(board.stats[1].x, 6);
        assert_eq!(board.stats[1].follower, 1);
        assert_eq!(board.stats[1].leader, 1);
    }

    #[test]
    fn remove_stat_transfers_shared_data_ownership_to_the_first_dependent() {
        let mut board = empty_board("Shared");
        let mut source = empty_stat();
        source.data = b"source\r".to_vec();
        board.stats.push(source);
        let mut first = empty_stat();
        first.data = b"source\r".to_vec();
        first.shared_from = Some(1);
        board.stats.push(first);
        let mut second = empty_stat();
        second.data = b"source\r".to_vec();
        second.shared_from = Some(1);
        board.stats.push(second);

        remove_stat(&mut board, 1);
        assert_eq!(board.stats.len(), 3);
        assert_eq!(board.stats[1].shared_from, None);
        assert_eq!(board.stats[2].shared_from, Some(1));
        assert_eq!(board.stats[2].data, b"source\r");
    }

    // Reference: `RemoveStat` keeps a shared `Data` pointer alive when another
    // stat still points at it (`SRC/GAME.PAS:927-969`), so removing the middle
    // member of a DOS chain `[data, -1, -2]` leaves the first and last stats
    // sharing. `BoardClose` then writes the largest earlier sharer
    // (`SRC/GAME.PAS:192-198`), so the survivors save as `[data, -1]`.
    #[test]
    fn removing_a_middle_sharer_keeps_the_dos_chain() {
        let mut board = empty_board("Chain");
        let mut owner = empty_stat();
        owner.data = b"@A\r:TOUCH\r#SET HIT\r#END\r".to_vec();
        board.stats.push(owner);
        let mut second = empty_stat();
        second.data = b"@A\r:TOUCH\r#SET HIT\r#END\r".to_vec();
        second.shared_from = Some(1);
        board.stats.push(second);
        let mut third = empty_stat();
        third.data = b"@A\r:TOUCH\r#SET HIT\r#END\r".to_vec();
        third.shared_from = Some(2);
        board.stats.push(third);

        remove_stat(&mut board, 2);

        assert_eq!(board.stats.len(), 3);
        assert_eq!(
            board.stats[2].shared_from,
            Some(1),
            "DOS keeps the old third stat sharing the first stat's Data"
        );
    }

    // Reference: a four-sharer DOS chain `[data, -1, -2, -3]` keeps every
    // surviving member sharing after a middle removal (`SRC/GAME.PAS:933-941`);
    // `BoardClose` then re-numbers the chain as the largest earlier sharer
    // (`SRC/GAME.PAS:192-198`). Removing index 3 leaves the stats at indices 1,
    // 2, and 4 sharing, saved as `[data, -1, -2]`.
    #[test]
    fn removing_a_middle_sharer_of_a_four_member_chain_keeps_the_dos_order() {
        let mut board = empty_board("Chain");
        for index in 1..=4 {
            let mut stat = empty_stat();
            stat.data = b"@A\r:TOUCH\r#SET HIT\r#END\r".to_vec();
            stat.shared_from = match index {
                1 => None,
                _ => Some(index as u16 - 1),
            };
            board.stats.push(stat);
        }

        remove_stat(&mut board, 3);

        assert_eq!(board.stats.len(), 4);
        assert_eq!(board.stats[1].shared_from, None);
        assert_eq!(
            board.stats[2].shared_from,
            Some(1),
            "the second survivor still links to the owner"
        );
        assert_eq!(
            board.stats[3].shared_from,
            Some(2),
            "the old fourth stat re-links to the largest earlier survivor"
        );
        for index in 1..=3 {
            assert_eq!(
                board.stats[index].data, board.stats[1].data,
                "every survivor keeps the shared bytes"
            );
        }
    }

    #[test]
    fn remove_stat_adjusts_shared_data_targets() {
        let mut board = empty_board("Shared");
        let mut source = empty_stat();
        source.data = b"source\r".to_vec();
        board.stats.push(source);
        let mut shared = empty_stat();
        shared.data = b"source\r".to_vec();
        shared.shared_from = Some(1);
        board.stats.push(shared);

        remove_stat(&mut board, 1);
        assert_eq!(board.stats.len(), 2);
        assert_eq!(board.stats[1].shared_from, None);
        assert_eq!(board.stats[1].data, b"source\r");
    }

    #[test]
    fn shift_stats_decrements_links_above_the_removed_stat() {
        let mut board = empty_board("Shift");
        let mut removed = empty_stat();
        removed.x = 5;
        removed.y = 5;
        board.stats.push(removed);
        let mut second = empty_stat();
        second.x = 6;
        second.y = 5;
        second.leader = 1;
        board.stats.push(second);

        shift_stats(&mut board, 1);
        assert_eq!(board.stats.len(), 2);
        assert_eq!(board.stats[1].x, 6);
        assert_eq!(board.stats[1].leader, -1);
    }

    // Reference `SRC/GAME.PAS:192-198` (`DIV-057`): `serialize_board`
    // normalizes a three-sharer group with `[-1, -1]` to `[-1, -2]` (largest
    // earlier sharer) so editor save and `.BRD` export match `BoardClose`.
    #[test]
    fn serialize_board_normalizes_shared_links_to_largest_earlier_sharer_r14_l6() {
        let mut board = empty_board("ShareNorm");
        let mut owner = empty_stat();
        owner.x = 5;
        owner.y = 5;
        owner.data = b"@shared\r#end\r".to_vec();
        let mut second = owner.clone();
        second.x = 6;
        second.shared_from = Some(1);
        let mut third = owner.clone();
        third.x = 7;
        third.shared_from = Some(1); // intentionally unnormalized `[-1, -1]`
        board.stats.push(owner);
        board.stats.push(second);
        board.stats.push(third);

        let bytes = serialize_board_bytes(&board).expect("serialize board");
        let reparsed = parse_board_bytes(&bytes).expect("reparse board");
        assert_eq!(reparsed.stats[1].shared_from, None);
        assert_eq!(
            reparsed.stats[2].shared_from,
            Some(1),
            "second sharer links to stat 1 (-1)"
        );
        assert_eq!(
            reparsed.stats[3].shared_from,
            Some(2),
            "third sharer must normalize to largest earlier sharer stat 2 (-2) (R14-L6)"
        );
        assert_eq!(reparsed.stats[3].data, b"@shared\r#end\r");
    }
}
