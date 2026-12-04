//! Human-readable, diff-friendly JSON serialization for ZZT worlds (ADR 0070).
//!
//! Element IDs serialize by name (`"Player"`, `"Solid"`, `"Object"`, ...) with
//! numeric fallback for undocumented IDs; CP437 strings map byte-for-byte
//! losslessly (mapping `0x00` to `\u0000` and `0x01..=0xFF` to CP437 glyphs);
//! and ZZT-OOP programs (`Stat::data`) serialize as arrays of `\r`-delimited
//! lines so standard `diff` highlights individual script lines.

use std::fmt;

use serde::de::{self, Deserializer, SeqAccess, Visitor};
use serde::ser::{SerializeSeq, Serializer};
use serde::{Deserialize, Serialize};

use crate::cp437::{CP437, cp437_char};

use super::{
    BOARD_HEIGHT, BOARD_NAME_CAPACITY, BOARD_WIDTH, Board, BoardInfo, FLAG_CAPACITY, FLAG_COUNT,
    MESSAGE_CAPACITY, PascalString, Stat, Tile, WORLD_NAME_CAPACITY, World, WorldInfo,
};

/// Canonical element names matching `src/engine/elements.rs` (`0..=53`, with
/// unused slot `46` left unnamed so it serializes numerically).
const ELEMENT_NAMES: [Option<&str>; 54] = [
    Some("Empty"),            // 0
    Some("BoardEdge"),        // 1
    Some("MessageTimer"),     // 2
    Some("Monitor"),          // 3
    Some("Player"),           // 4
    Some("Ammo"),             // 5
    Some("Torch"),            // 6
    Some("Gem"),              // 7
    Some("Key"),              // 8
    Some("Door"),             // 9
    Some("Scroll"),           // 10
    Some("Passage"),          // 11
    Some("Duplicator"),       // 12
    Some("Bomb"),             // 13
    Some("Energizer"),        // 14
    Some("Star"),             // 15
    Some("Clockwise"),        // 16
    Some("Counter"),          // 17
    Some("Bullet"),           // 18
    Some("Water"),            // 19
    Some("Forest"),           // 20
    Some("Solid"),            // 21
    Some("Normal"),           // 22
    Some("Breakable"),        // 23
    Some("Boulder"),          // 24
    Some("SliderNS"),         // 25
    Some("SliderEW"),         // 26
    Some("Fake"),             // 27
    Some("Invisible"),        // 28
    Some("BlinkWall"),        // 29
    Some("Transporter"),      // 30
    Some("Line"),             // 31
    Some("Ricochet"),         // 32
    Some("BlinkRayEW"),       // 33
    Some("Bear"),             // 34
    Some("Ruffian"),          // 35
    Some("Object"),           // 36
    Some("Slime"),            // 37
    Some("Shark"),            // 38
    Some("SpinningGun"),      // 39
    Some("Pusher"),           // 40
    Some("Lion"),             // 41
    Some("Tiger"),            // 42
    Some("BlinkRayNS"),       // 43
    Some("CentipedeHead"),    // 44
    Some("CentipedeSegment"), // 45
    None,                     // 46 (unused)
    Some("TextBlue"),         // 47
    Some("TextGreen"),        // 48
    Some("TextCyan"),         // 49
    Some("TextRed"),          // 50
    Some("TextPurple"),       // 51
    Some("TextYellow"),       // 52
    Some("TextWhite"),        // 53
];

/// Returns the canonical JSON element name for `id`, if defined.
pub fn element_name(id: u8) -> Option<&'static str> {
    ELEMENT_NAMES.get(usize::from(id)).copied().flatten()
}

/// Parses an element name (case-insensitive, including common aliases) or
/// decimal ID string into a `u8` element ID.
pub fn parse_element_name(name: &str) -> Option<u8> {
    for (id, entry) in ELEMENT_NAMES.iter().enumerate() {
        if let Some(canonical) = entry
            && canonical.eq_ignore_ascii_case(name)
        {
            return Some(id as u8);
        }
    }
    let alias = match name.to_ascii_lowercase().as_str() {
        "messenger" => Some(2),
        "conveyorcw" => Some(16),
        "conveyorccw" => Some(17),
        "blinkrayhorizontal" => Some(33),
        "blinkrayvertical" => Some(43),
        "head" => Some(44),
        "segment" => Some(45),
        "textbrown" => Some(52),
        "textblack" => Some(53),
        _ => None,
    };
    alias.or_else(|| name.parse::<u8>().ok())
}

/// Lossless CP437-to-UTF-8 encoding for JSON strings: `0x00` maps to `'\0'`
/// (escaped as `\u0000` in JSON) and `0x01..=0xFF` map to their unique CP437
/// Unicode code points.
fn encode_json_cp437(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|&byte| if byte == 0 { '\0' } else { cp437_char(byte) })
        .collect()
}

/// Encodes one Unicode character into its CP437 byte (`'\0'` -> `0x00`,
/// `' '` -> `0x20`, CP437 glyphs -> `1..=255`, unknown -> `?`).
fn encode_cp437_char(ch: char) -> u8 {
    if ch == '\0' {
        return 0;
    }
    if ch == ' ' {
        return 0x20;
    }
    CP437
        .iter()
        .enumerate()
        .skip(1)
        .find_map(|(index, &mapped)| (mapped == ch).then_some(index as u8))
        .unwrap_or(b'?')
}

/// Inverse of [`encode_json_cp437`]. Characters outside CP437 fall back to `?`.
fn decode_json_cp437(text: &str) -> Vec<u8> {
    text.chars().map(encode_cp437_char).collect()
}

fn is_all_zero(bytes: &[u8]) -> bool {
    bytes.iter().all(|&byte| byte == 0)
}

fn is_all_zero_ref<const N: usize>(bytes: &&[u8; N]) -> bool {
    is_all_zero(*bytes)
}

fn is_zero_i16(value: &i16) -> bool {
    *value == 0
}

fn is_empty_slice(bytes: &&[u8]) -> bool {
    bytes.is_empty()
}

mod element_id_serde {
    use super::*;

    pub fn serialize<S: Serializer>(element_id: &u8, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(name) = element_name(*element_id) {
            serializer.serialize_str(name)
        } else {
            serializer.serialize_u8(*element_id)
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
        struct ElementVisitor;

        impl<'de> Visitor<'de> for ElementVisitor {
            type Value = u8;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a ZZT element name or u8 ID")
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<u8, E> {
                u8::try_from(value)
                    .map_err(|_| E::custom(format!("element ID out of range: {value}")))
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<u8, E> {
                parse_element_name(value)
                    .ok_or_else(|| E::custom(format!("unknown ZZT element: {value:?}")))
            }
        }

        deserializer.deserialize_any(ElementVisitor)
    }
}

mod oop_data_serde {
    use super::*;

    pub fn serialize<S: Serializer>(data: &&[u8], serializer: S) -> Result<S::Ok, S::Error> {
        if data.is_empty() {
            let seq = serializer.serialize_seq(Some(0))?;
            return seq.end();
        }
        let lines: Vec<String> = data
            .split(|&byte| byte == b'\r')
            .map(encode_json_cp437)
            .collect();
        lines.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        struct OopDataVisitor;

        impl<'de> Visitor<'de> for OopDataVisitor {
            type Value = Vec<u8>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("an array of ZZT-OOP lines or a string")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Vec<u8>, E> {
                let mut out = Vec::with_capacity(value.len());
                let mut chars = value.chars().peekable();
                while let Some(ch) = chars.next() {
                    if ch == '\r' {
                        if chars.peek() == Some(&'\n') {
                            chars.next();
                        }
                        out.push(b'\r');
                    } else if ch == '\n' {
                        out.push(b'\r');
                    } else {
                        out.push(encode_cp437_char(ch));
                    }
                }
                Ok(out)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<u8>, A::Error> {
                let mut out = Vec::new();
                let mut first = true;
                while let Some(line) = seq.next_element::<String>()? {
                    if !first {
                        out.push(b'\r');
                    }
                    first = false;
                    out.extend_from_slice(&decode_json_cp437(&line));
                }
                Ok(out)
            }
        }

        deserializer.deserialize_any(OopDataVisitor)
    }
}

mod board_tiles_serde {
    use super::*;

    pub fn serialize<S: Serializer>(
        tiles: &&[[Tile; BOARD_WIDTH]; BOARD_HEIGHT],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut rows = serializer.serialize_seq(Some(BOARD_HEIGHT))?;
        for row in *tiles {
            rows.serialize_element(&row[..])?;
        }
        rows.end()
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<[[Tile; BOARD_WIDTH]; BOARD_HEIGHT], D::Error> {
        let raw_rows: Vec<Vec<Tile>> = Vec::deserialize(deserializer)?;
        if raw_rows.len() != BOARD_HEIGHT {
            return Err(de::Error::invalid_length(raw_rows.len(), &"25 board rows"));
        }
        let mut tiles = [[Tile::default(); BOARD_WIDTH]; BOARD_HEIGHT];
        for (row_index, row) in raw_rows.into_iter().enumerate() {
            if row.len() != BOARD_WIDTH {
                return Err(de::Error::invalid_length(
                    row.len(),
                    &"60 tiles per board row",
                ));
            }
            tiles[row_index].copy_from_slice(&row);
        }
        Ok(tiles)
    }
}

impl<const CAP: usize> Serialize for PascalString<CAP> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&encode_json_cp437(self.as_bytes()))
    }
}

impl<'de, const CAP: usize> Deserialize<'de> for PascalString<CAP> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let bytes = decode_json_cp437(&text);
        let max_len = CAP - 1;
        if bytes.len() > max_len {
            let expected = format!("at most {max_len} CP437 bytes");
            return Err(de::Error::invalid_length(bytes.len(), &expected.as_str()));
        }
        let mut out = PascalString::default();
        out.assign_bytes(&bytes);
        Ok(out)
    }
}

#[derive(Serialize, Deserialize)]
struct TileRepr {
    #[serde(with = "element_id_serde")]
    element: u8,
    color: u8,
}

impl Serialize for Tile {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        TileRepr {
            element: self.element,
            color: self.color,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Tile {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let repr = TileRepr::deserialize(deserializer)?;
        Ok(Self {
            element: repr.element,
            color: repr.color,
        })
    }
}

#[derive(Serialize)]
struct WorldInfoSer<'a> {
    ammo: i16,
    gems: i16,
    keys: &'a [bool; 7],
    health: i16,
    current_board: i16,
    torches: i16,
    torch_ticks: i16,
    energizer_ticks: i16,
    #[serde(skip_serializing_if = "is_zero_i16")]
    unk1: i16,
    score: i16,
    name: &'a PascalString<WORLD_NAME_CAPACITY>,
    flags: &'a [PascalString<FLAG_CAPACITY>; FLAG_COUNT],
    board_time_sec: i16,
    board_time_hsec: i16,
    is_save: bool,
    #[serde(skip_serializing_if = "is_all_zero_ref")]
    padding: &'a [u8; 14],
}

#[derive(Deserialize)]
struct WorldInfoDe {
    ammo: i16,
    gems: i16,
    keys: [bool; 7],
    health: i16,
    current_board: i16,
    torches: i16,
    torch_ticks: i16,
    energizer_ticks: i16,
    #[serde(default)]
    unk1: i16,
    score: i16,
    name: PascalString<WORLD_NAME_CAPACITY>,
    flags: [PascalString<FLAG_CAPACITY>; FLAG_COUNT],
    board_time_sec: i16,
    board_time_hsec: i16,
    is_save: bool,
    #[serde(default)]
    padding: [u8; 14],
}

impl Serialize for WorldInfo {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        WorldInfoSer {
            ammo: self.ammo,
            gems: self.gems,
            keys: &self.keys,
            health: self.health,
            current_board: self.current_board,
            torches: self.torches,
            torch_ticks: self.torch_ticks,
            energizer_ticks: self.energizer_ticks,
            unk1: self.unk1,
            score: self.score,
            name: &self.name,
            flags: &self.flags,
            board_time_sec: self.board_time_sec,
            board_time_hsec: self.board_time_hsec,
            is_save: self.is_save,
            padding: &self.padding,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for WorldInfo {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let repr = WorldInfoDe::deserialize(deserializer)?;
        Ok(Self {
            ammo: repr.ammo,
            gems: repr.gems,
            keys: repr.keys,
            keys_raw: repr.keys.map(u8::from),
            health: repr.health,
            current_board: repr.current_board,
            torches: repr.torches,
            torch_ticks: repr.torch_ticks,
            energizer_ticks: repr.energizer_ticks,
            unk1: repr.unk1,
            score: repr.score,
            name: repr.name,
            flags: repr.flags,
            board_time_sec: repr.board_time_sec,
            board_time_hsec: repr.board_time_hsec,
            is_save: repr.is_save,
            is_save_raw: u8::from(repr.is_save),
            padding: repr.padding,
        })
    }
}

#[derive(Serialize)]
struct BoardInfoSer<'a> {
    max_shots: u8,
    is_dark: bool,
    neighbor_boards: &'a [u8; 4],
    reenter_when_zapped: bool,
    message: &'a PascalString<MESSAGE_CAPACITY>,
    start_player_x: u8,
    start_player_y: u8,
    time_limit_sec: i16,
    #[serde(skip_serializing_if = "is_all_zero_ref")]
    padding: &'a [u8; 16],
}

#[derive(Deserialize)]
struct BoardInfoDe {
    max_shots: u8,
    is_dark: bool,
    neighbor_boards: [u8; 4],
    reenter_when_zapped: bool,
    message: PascalString<MESSAGE_CAPACITY>,
    start_player_x: u8,
    start_player_y: u8,
    time_limit_sec: i16,
    #[serde(default)]
    padding: [u8; 16],
}

impl Serialize for BoardInfo {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        BoardInfoSer {
            max_shots: self.max_shots,
            is_dark: self.is_dark,
            neighbor_boards: &self.neighbor_boards,
            reenter_when_zapped: self.reenter_when_zapped,
            message: &self.message,
            start_player_x: self.start_player_x,
            start_player_y: self.start_player_y,
            time_limit_sec: self.time_limit_sec,
            padding: &self.padding,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for BoardInfo {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let repr = BoardInfoDe::deserialize(deserializer)?;
        Ok(Self {
            max_shots: repr.max_shots,
            is_dark: repr.is_dark,
            is_dark_raw: u8::from(repr.is_dark),
            neighbor_boards: repr.neighbor_boards,
            reenter_when_zapped: repr.reenter_when_zapped,
            reenter_when_zapped_raw: u8::from(repr.reenter_when_zapped),
            message: repr.message,
            start_player_x: repr.start_player_x,
            start_player_y: repr.start_player_y,
            time_limit_sec: repr.time_limit_sec,
            padding: repr.padding,
        })
    }
}

#[derive(Serialize)]
struct StatSer<'a> {
    x: u8,
    y: u8,
    step_x: i16,
    step_y: i16,
    cycle: i16,
    p1: u8,
    p2: u8,
    p3: u8,
    follower: i16,
    leader: i16,
    under: Tile,
    #[serde(skip_serializing_if = "is_all_zero_ref")]
    data_pointer: &'a [u8; 4],
    data_pos: i16,
    #[serde(
        skip_serializing_if = "is_empty_slice",
        serialize_with = "oop_data_serde::serialize"
    )]
    data: &'a [u8],
    #[serde(skip_serializing_if = "Option::is_none")]
    shared_from: Option<u16>,
    #[serde(skip_serializing_if = "is_all_zero_ref")]
    unk1: &'a [u8; 4],
    #[serde(skip_serializing_if = "is_all_zero_ref")]
    unk2: &'a [u8; 4],
}

#[derive(Deserialize)]
struct StatDe {
    x: u8,
    y: u8,
    step_x: i16,
    step_y: i16,
    cycle: i16,
    p1: u8,
    p2: u8,
    p3: u8,
    follower: i16,
    leader: i16,
    under: Tile,
    #[serde(default)]
    data_pointer: [u8; 4],
    data_pos: i16,
    #[serde(default, deserialize_with = "oop_data_serde::deserialize")]
    data: Vec<u8>,
    #[serde(default)]
    shared_from: Option<u16>,
    #[serde(default)]
    unk1: [u8; 4],
    #[serde(default)]
    unk2: [u8; 4],
}

impl Serialize for Stat {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        StatSer {
            x: self.x,
            y: self.y,
            step_x: self.step_x,
            step_y: self.step_y,
            cycle: self.cycle,
            p1: self.p1,
            p2: self.p2,
            p3: self.p3,
            follower: self.follower,
            leader: self.leader,
            under: self.under,
            data_pointer: &self.data_pointer,
            data_pos: self.data_pos,
            data: &self.data,
            shared_from: self.shared_from,
            unk1: &self.unk1,
            unk2: &self.unk2,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Stat {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let repr = StatDe::deserialize(deserializer)?;
        Ok(Self {
            x: repr.x,
            y: repr.y,
            step_x: repr.step_x,
            step_y: repr.step_y,
            cycle: repr.cycle,
            p1: repr.p1,
            p2: repr.p2,
            p3: repr.p3,
            follower: repr.follower,
            leader: repr.leader,
            under: repr.under,
            data_pointer: repr.data_pointer,
            data_pos: repr.data_pos,
            data: repr.data,
            shared_from: repr.shared_from,
            unk1: repr.unk1,
            unk2: repr.unk2,
        })
    }
}

#[derive(Serialize)]
struct BoardSer<'a> {
    name: &'a PascalString<BOARD_NAME_CAPACITY>,
    info: &'a BoardInfo,
    #[serde(serialize_with = "board_tiles_serde::serialize")]
    tiles: &'a [[Tile; BOARD_WIDTH]; BOARD_HEIGHT],
    stats: &'a [Stat],
    #[serde(skip_serializing_if = "is_empty_slice")]
    trailing: &'a [u8],
}

#[derive(Deserialize)]
struct BoardDe {
    name: PascalString<BOARD_NAME_CAPACITY>,
    info: BoardInfo,
    #[serde(deserialize_with = "board_tiles_serde::deserialize")]
    tiles: [[Tile; BOARD_WIDTH]; BOARD_HEIGHT],
    stats: Vec<Stat>,
    #[serde(default)]
    trailing: Vec<u8>,
}

impl Serialize for Board {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        BoardSer {
            name: &self.name,
            info: &self.info,
            tiles: &self.tiles,
            stats: &self.stats,
            trailing: &self.trailing,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Board {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let repr = BoardDe::deserialize(deserializer)?;
        if repr.stats.is_empty() {
            return Err(de::Error::custom("board must contain at least stat 0"));
        }
        Ok(Self {
            name: repr.name,
            info: repr.info,
            tiles: repr.tiles,
            stats: repr.stats,
            trailing: repr.trailing,
        })
    }
}

#[derive(Serialize)]
struct WorldSer<'a> {
    info: &'a WorldInfo,
    boards: &'a [Board],
    #[serde(skip_serializing_if = "is_empty_slice")]
    trailing: &'a [u8],
}

#[derive(Deserialize)]
struct WorldDe {
    info: WorldInfo,
    boards: Vec<Board>,
    #[serde(default)]
    trailing: Vec<u8>,
}

impl Serialize for World {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        WorldSer {
            info: &self.info,
            boards: &self.boards,
            trailing: &self.trailing,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for World {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let repr = WorldDe::deserialize(deserializer)?;
        if repr.boards.is_empty() {
            return Err(de::Error::custom("world must contain at least one board"));
        }
        Ok(Self::new(repr.info, repr.boards, repr.trailing))
    }
}

/// Serializes a parsed [`World`] to pretty-printed JSON (ADR 0070).
pub fn world_to_json(world: &World) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(world)
}

/// Deserializes a [`World`] from JSON previously produced by [`world_to_json`]
/// (or hand-authored in the same schema, ADR 0070).
pub fn world_from_json(json: &str) -> Result<World, serde_json::Error> {
    serde_json::from_str(json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{parse_world, serialize_world};
    use std::fs;
    use std::path::Path;

    fn sample_stat() -> Stat {
        Stat {
            x: 10,
            y: 12,
            step_x: 0,
            step_y: 0,
            cycle: 3,
            p1: 2,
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
        }
    }

    // ADR 0070: all 256 CP437 bytes (including 0x00, 0x20, and 0xFF) round-trip
    // losslessly through JSON strings.
    #[test]
    fn json_cp437_round_trips_every_byte() {
        let all_bytes: Vec<u8> = (0u8..=255).collect();
        let encoded = encode_json_cp437(&all_bytes);
        let decoded = decode_json_cp437(&encoded);
        assert_eq!(decoded, all_bytes);
    }

    // ADR 0070: known element IDs serialize by name, unused/unknown IDs
    // serialize numerically, and deserialization accepts names, aliases, and
    // numeric IDs while rejecting out-of-range or unknown values.
    #[test]
    fn tile_element_names_and_numeric_fallback_round_trip() {
        let player = Tile {
            element: 4,
            color: 0x1F,
        };
        let json = serde_json::to_string(&player).expect("serialize player tile");
        assert!(json.contains("\"Player\""), "json was {json}");
        assert_eq!(serde_json::from_str::<Tile>(&json).unwrap(), player);

        let gap = Tile {
            element: 46,
            color: 0x07,
        };
        let gap_json = serde_json::to_string(&gap).expect("serialize unused element 46");
        assert!(gap_json.contains("46"), "gap_json was {gap_json}");
        assert_eq!(serde_json::from_str::<Tile>(&gap_json).unwrap(), gap);

        let custom = Tile {
            element: 200,
            color: 0x0E,
        };
        let custom_json = serde_json::to_string(&custom).expect("serialize element 200");
        assert_eq!(serde_json::from_str::<Tile>(&custom_json).unwrap(), custom);

        // Case-insensitive name, alias, and stringified number all deserialize.
        assert_eq!(
            serde_json::from_str::<Tile>(r#"{"element":"centipedehead","color":12}"#)
                .unwrap()
                .element,
            44
        );
        assert_eq!(
            serde_json::from_str::<Tile>(r#"{"element":"Head","color":12}"#)
                .unwrap()
                .element,
            44
        );
        assert_eq!(
            serde_json::from_str::<Tile>(r#"{"element":"46","color":7}"#)
                .unwrap()
                .element,
            46
        );

        // Out-of-range, negative, and unknown element identifiers fail.
        assert!(serde_json::from_str::<Tile>(r#"{"element":256,"color":7}"#).is_err());
        assert!(serde_json::from_str::<Tile>(r#"{"element":-1,"color":7}"#).is_err());
        assert!(serde_json::from_str::<Tile>(r#"{"element":"Unknown","color":7}"#).is_err());
    }

    // ADR 0070: Stat OOP data serializes as an array of `\r`-separated lines
    // for readable diffs and accepts both line arrays and `\n`/`\r\n`/`\r`
    // plain strings on deserialization.
    #[test]
    fn stat_oop_data_round_trips_as_lines_and_accepts_plain_strings() {
        let mut stat = sample_stat();
        stat.data = b"@Guard\r#end\r:touch\rHalt!\r".to_vec();

        let json = serde_json::to_string_pretty(&stat).expect("serialize stat");
        assert!(json.contains("\"@Guard\""), "json was {json}");
        assert!(json.contains("\"Halt!\""), "json was {json}");
        assert!(!json.contains("shared_from"), "None shared_from omitted");
        assert!(!json.contains("data_pointer"), "zero data_pointer omitted");
        let parsed: Stat = serde_json::from_str(&json).expect("deserialize stat");
        assert_eq!(parsed, stat);

        // Single-CR and raw NUL bytes also round-trip losslessly.
        stat.data = b"\r\x00\xFF".to_vec();
        let edge_json = serde_json::to_string(&stat).expect("serialize edge data");
        assert_eq!(serde_json::from_str::<Stat>(&edge_json).unwrap(), stat);

        // Plain strings with LF, CRLF, or raw CR normalize to ZZT's CR.
        for encoded_lines in [
            r#"@Guard\n#end\n"#,
            r#"@Guard\r\n#end\r\n"#,
            r#"@Guard\r#end\r"#,
        ] {
            let string_form = format!(
                r#"{{
                    "x": 10, "y": 12, "step_x": 0, "step_y": 0, "cycle": 3,
                    "p1": 2, "p2": 0, "p3": 0, "follower": -1, "leader": -1,
                    "under": {{"element": "Empty", "color": 0}},
                    "data_pos": 0,
                    "data": "{encoded_lines}"
                }}"#
            );
            let from_str: Stat =
                serde_json::from_str(&string_form).expect("deserialize string data");
            assert_eq!(from_str.data, b"@Guard\r#end\r");
        }
    }

    // ADR 0070: non-zero padding, unknown fields, data_pointer, shared_from,
    // and trailing bytes survive JSON round-trips intact.
    #[test]
    fn nonzero_metadata_shared_from_and_trailing_bytes_survive_json_round_trip() {
        let mut stat0 = sample_stat();
        stat0.x = 1;
        stat0.y = 1;
        let mut stat1 = sample_stat();
        stat1.data_pointer = [1, 2, 3, 4];
        stat1.unk1 = [5, 6, 7, 8];
        stat1.unk2 = [9, 10, 11, 12];
        stat1.data = b"@Base\r#end\r".to_vec();
        let mut stat2 = sample_stat();
        stat2.shared_from = Some(1);
        stat2.data = stat1.data.clone();

        let board = Board {
            name: PascalString::new("Vault"),
            tiles: [[Tile::default(); BOARD_WIDTH]; BOARD_HEIGHT],
            info: BoardInfo {
                max_shots: 255,
                is_dark: true,
                is_dark_raw: 1,
                neighbor_boards: [1, 2, 3, 4],
                reenter_when_zapped: true,
                reenter_when_zapped_raw: 1,
                message: PascalString::new("Hi"),
                start_player_x: 1,
                start_player_y: 1,
                time_limit_sec: 30,
                padding: [7; 16],
            },
            stats: vec![stat0, stat1, stat2],
            trailing: vec![0xDE, 0xAD],
        };
        let world = World::new(
            WorldInfo {
                ammo: 10,
                gems: 2,
                keys: [true, false, true, false, false, false, true],
                keys_raw: [1, 0, 1, 0, 0, 0, 1],
                health: 100,
                current_board: 0,
                torches: 3,
                torch_ticks: 40,
                energizer_ticks: 0,
                unk1: 42,
                score: 500,
                name: PascalString::new("TEST"),
                flags: [PascalString::default(); FLAG_COUNT],
                board_time_sec: 5,
                board_time_hsec: 120,
                is_save: true,
                is_save_raw: 1,
                padding: [9; 14],
            },
            vec![board],
            vec![0xBE, 0xEF],
        );

        let json = world_to_json(&world).expect("serialize world");
        assert!(json.contains("\"shared_from\": 1"));
        assert!(json.contains("\"unk1\": 42"));
        let decoded = world_from_json(&json).expect("deserialize world");
        assert_eq!(decoded, world);
        assert_eq!(decoded.info.keys_raw, [1, 0, 1, 0, 0, 0, 1]);
        assert_eq!(decoded.info.is_save_raw, 1);
        assert_eq!(decoded.boards[0].info.is_dark_raw, 1);
        assert_eq!(decoded.boards[0].info.reenter_when_zapped_raw, 1);
        assert_eq!(decoded.boards[0].stats[2].shared_from, Some(1));
    }

    // ADR 0070: JSON deserialization rejects structural invariants that would
    // violate World/Board/PascalString constraints (overlong strings, wrong
    // board grid dimensions, empty boards, and empty stats).
    #[test]
    fn json_deserialization_rejects_invalid_structures() {
        // Overlong PascalString (WORLD_NAME_CAPACITY = 21 -> max 20 bytes).
        assert!(
            serde_json::from_str::<PascalString<WORLD_NAME_CAPACITY>>("\"123456789012345678901\"")
                .is_err()
        );
        // Exact max length succeeds.
        assert!(
            serde_json::from_str::<PascalString<WORLD_NAME_CAPACITY>>("\"12345678901234567890\"")
                .is_ok()
        );

        let demo_path = Path::new("reference/reconstruction-of-zzt/RES/DEMO.ZZT");
        let world = parse_world(&fs::read(demo_path).expect("read DEMO.ZZT")).expect("parse DEMO");
        let mut value = serde_json::to_value(&world).expect("world to serde_json::Value");

        // Empty boards array rejected.
        let mut empty_boards = value.clone();
        empty_boards["boards"] = serde_json::json!([]);
        assert!(serde_json::from_value::<World>(empty_boards).is_err());

        // Empty stats array on board 0 rejected.
        let mut empty_stats = value.clone();
        empty_stats["boards"][0]["stats"] = serde_json::json!([]);
        assert!(serde_json::from_value::<World>(empty_stats).is_err());

        // Wrong row count rejected.
        let mut bad_rows = value.clone();
        bad_rows["boards"][0]["tiles"].as_array_mut().unwrap().pop();
        assert!(serde_json::from_value::<World>(bad_rows).is_err());

        // Wrong column count rejected.
        value["boards"][0]["tiles"][0].as_array_mut().unwrap().pop();
        assert!(serde_json::from_value::<World>(value).is_err());
    }

    // ADR 0070: DEMO.ZZT round-trips through JSON and back to a valid `.ZZT`
    // file preserving all gameplay data (tiles, board/world metadata, stats,
    // shared_from links, and OOP programs).
    #[test]
    fn demo_world_round_trips_through_json_and_binary() {
        let demo_path = Path::new("reference/reconstruction-of-zzt/RES/DEMO.ZZT");
        let bytes = fs::read(demo_path).expect("read DEMO.ZZT");
        let world = parse_world(&bytes).expect("parse DEMO.ZZT");

        let json = world_to_json(&world).expect("serialize DEMO.ZZT to JSON");
        assert!(json.contains("\"Player\""));
        assert!(json.contains("\"Object\""));

        let from_json = world_from_json(&json).expect("deserialize DEMO.ZZT from JSON");
        assert_eq!(from_json.info.ammo, world.info.ammo);
        assert_eq!(from_json.info.health, world.info.health);
        assert_eq!(from_json.info.current_board, world.info.current_board);
        assert_eq!(from_json.info.name.as_bytes(), world.info.name.as_bytes());
        assert_eq!(from_json.boards.len(), world.boards.len());
        for (actual, expected) in from_json.boards.iter().zip(world.boards.iter()) {
            assert_eq!(actual.name.as_bytes(), expected.name.as_bytes());
            assert_eq!(actual.tiles, expected.tiles);
            assert_eq!(actual.info.max_shots, expected.info.max_shots);
            assert_eq!(actual.info.is_dark, expected.info.is_dark);
            assert_eq!(actual.info.neighbor_boards, expected.info.neighbor_boards);
            assert_eq!(actual.info.time_limit_sec, expected.info.time_limit_sec);
            assert_eq!(actual.stats, expected.stats);
        }

        // Re-serialize to binary `.ZZT` and re-parse cleanly.
        let rebuilt_bytes = serialize_world(&from_json).expect("serialize JSON world to .ZZT");
        let reparsed = parse_world(&rebuilt_bytes).expect("reparse rebuilt .ZZT");
        assert_eq!(reparsed, from_json);
    }
}
