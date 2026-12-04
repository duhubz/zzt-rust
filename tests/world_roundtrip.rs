use zzt_port::editor::{board_create, stat_template_default, world_create};
use zzt_port::world::{
    BOARD_HEIGHT, BOARD_INFO_SIZE, BOARD_WIDTH, PascalString, WORLD_HEADER_SIZE, parse_world,
    serialize_world,
};

const DEMO: &[u8] = include_bytes!("fixtures/DEMO.ZZT");

#[test]
fn demo_round_trips_byte_identical() {
    let world = parse_world(DEMO).expect("DEMO.ZZT should parse");

    assert_eq!(world.info.name.as_bytes(), b"DEMO");
    assert_eq!(world.info.current_board, 1);
    assert_eq!(world.boards.len(), 16);
    assert_eq!(world.boards[0].name.as_bytes(), b"Demonstration Screen");
    assert_eq!(world.boards[0].stats.len(), 1);

    let serialized = serialize_world(&world).expect("world should serialize");
    assert_eq!(serialized, DEMO);
}

/// Byte offset just past the board's 51-byte name and RLE tile run.
fn board_rle_end(board_bytes: &[u8]) -> usize {
    let mut offset = 51;
    let mut tiles = 0usize;
    while tiles < BOARD_WIDTH * BOARD_HEIGHT {
        let count = board_bytes[offset] as usize;
        offset += 3;
        tiles += count;
    }
    offset
}

/// Offset of `stat_index`'s `DataLen` field inside a serialized board record.
fn stat_data_len_offset(board_bytes: &[u8], stat_index: usize) -> usize {
    let stat_count_offset = board_rle_end(board_bytes) + BOARD_INFO_SIZE;
    let stat_count = i16::from_le_bytes([
        board_bytes[stat_count_offset],
        board_bytes[stat_count_offset + 1],
    ]);
    assert!(stat_index as i16 <= stat_count);
    stat_count_offset + 2 + stat_index * 33 + 23
}

// Round 3 audit S3-1. Reference: `WorldLoad` only block-reads each board's raw
// bytes (`SRC/GAME.PAS:743-748`); a board is decoded only when `BoardOpen`
// enters it. The port's `parse_world` decodes every board up front
// (`src/world/mod.rs:247-255`), so one bad `DataLen` on a board the player never
// visits rejects the whole world. DOS loads the world and plays the title.
#[test]
fn one_corrupt_unreachable_board_does_not_block_the_world_load() {
    let mut world = world_create();
    let mut corrupt = board_create();
    corrupt.name = PascalString::new("Corrupt");
    let mut extra = stat_template_default();
    extra.x = 5;
    extra.y = 5;
    corrupt.stats.push(extra);
    world.boards.push(corrupt);

    let mut bytes = serialize_world(&world).expect("valid world serializes");

    // The first board is the title board; the second is the corrupt one.
    let first_len =
        i16::from_le_bytes([bytes[WORLD_HEADER_SIZE], bytes[WORLD_HEADER_SIZE + 1]]) as usize;
    let second_len_offset = WORLD_HEADER_SIZE + 2 + first_len;
    let second_len =
        i16::from_le_bytes([bytes[second_len_offset], bytes[second_len_offset + 1]]) as usize;
    let second_data_offset = second_len_offset + 2;
    let board_bytes = bytes[second_data_offset..second_data_offset + second_len].to_vec();
    let patch_offset = stat_data_len_offset(&board_bytes, 1);
    let patch = second_data_offset + patch_offset;
    // `-(its own index)`: stat 1 gets DataLen -1, an invalid shared-data link.
    bytes[patch..patch + 2].copy_from_slice(&(-1i16).to_le_bytes());

    let parsed = parse_world(&bytes).expect("DOS loads the world and decodes only the title board");
    assert_eq!(parsed.boards.len(), 2);
    assert_eq!(parsed.boards[1].name.as_bytes(), b"Corrupt");
    assert!(
        parsed.board_error(1).is_some(),
        "the corrupt board is recorded"
    );
    // The raw record survives a save; the corrupt board is not rewritten from
    // the placeholder.
    assert_eq!(serialize_world(&parsed).unwrap(), bytes);

    // Opening the corrupt board is refused safely; the title board still loads.
    let mut corrupt_current = parsed.clone();
    corrupt_current.info.current_board = 1;
    assert!(zzt_port::engine::Engine::new(&corrupt_current).is_err());
    assert!(zzt_port::engine::Engine::new(&parsed).is_ok());
}
