use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use zzt_port::editor::{
    Editor, EditorError, MAX_STAT, add_stat, remove_stat, stat_template_default, world_create,
};
use zzt_port::engine::E_STAR;
use zzt_port::world::{Tile, parse_world, serialize_world};

const DEMO: &[u8] = include_bytes!("fixtures/DEMO.ZZT");

/// Opens a world for the sidecar tests. The editor resolves `.BRD`/`.HLP`
/// files from the DOS current directory (`SRC/EDITOR.PAS:540`, `567`,
/// `1021-1037`), so tests pin it to the world's temp directory.
fn open_with_sidecars(path: &Path) -> Editor {
    let mut editor = Editor::open(path).expect("world should open");
    editor.working_directory = path.parent().map(Path::to_path_buf);
    editor
}

fn temp_dir() -> PathBuf {
    static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
    let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!(
        "zzt-port-editor-{}-{nanos}-{seq}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn opening_and_saving_demo_unmodified_is_byte_identical() {
    let dir = temp_dir();
    let path = dir.join("DEMO.ZZT");
    // The port's direct `--edit` path starts on board 0 (DIV-201), so use a
    // DEMO copy whose stored `CurrentBoard` is already 0 for the byte-identical
    // unmodified save check.
    let mut world = parse_world(DEMO).expect("parse DEMO");
    world.info.current_board = 0;
    let demo = serialize_world(&world).expect("serialize DEMO");
    fs::write(&path, &demo).unwrap();

    let mut editor = open_with_sidecars(&path);
    assert_eq!(editor.board_index, 0);
    assert_eq!(editor.world.boards.len(), 16);
    editor.save(&path).expect("unmodified save should succeed");

    let saved = fs::read(&path).unwrap();
    assert_eq!(saved, demo);
    assert!(!editor.was_modified);

    fs::remove_dir_all(dir).unwrap();
}

// Round 8 audit E8-1. Reference: `ElementStarDraw` increments the stored tile
// color and wraps 15 -> 9 (`SRC/ELEMENTS.PAS:669-675`); editor entry runs
// `EditorDrawRefresh` (`SRC/EDITOR.PAS:638-641`), whose `TransitionDrawToBoard`
// full pass (`SRC/GAME.PAS:416-425`) draws the star once. The idle-cursor redraw
// remains excluded (DIV-175).
#[test]
fn opening_and_saving_timer_bumps_the_star_color() {
    let dir = temp_dir();
    let path = dir.join("TIMER.ZZT");
    fs::write(&path, include_bytes!("fixtures/TIMER.ZZT")).unwrap();

    let mut editor = Editor::open(&path).expect("TIMER.ZZT should open");
    editor.save(&path).expect("save should succeed");

    let saved = parse_world(&fs::read(&path).unwrap()).expect("saved world parses");
    assert_eq!(saved.boards[0].tiles[11][34].element, E_STAR);
    assert_eq!(
        saved.boards[0].tiles[11][34].color, 0x09,
        "DOS bumps the star color once when the editor draws the board"
    );

    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn edits_round_trip_through_save_and_parse() {
    let dir = temp_dir();
    let path = dir.join("EDITED.ZZT");
    fs::write(&path, DEMO).unwrap();

    let mut editor = open_with_sidecars(&path);

    editor.cursor_x = 5;
    editor.cursor_y = 5;
    editor.pattern = 1;
    editor.color = 0x0E;
    editor.place_tile(5, 5);
    assert_eq!(
        editor.tile(5, 5),
        Some(Tile {
            element: 21,
            color: 0x0E
        })
    );

    editor.set_board_name("Edited Board");
    editor.set_board_max_shots(42);
    editor.toggle_board_dark();
    editor.set_board_neighbor(0, 2).unwrap();
    editor.toggle_board_reenter();
    editor.set_board_time_limit(30);

    editor.copied_tile = Tile {
        element: 36,
        color: 0x0F,
    };
    editor.copied_stat = Some(stat_template_default());
    editor.pattern = 6;
    editor.cursor_x = 6;
    editor.cursor_y = 6;
    editor.place_tile(6, 6);
    let stat_id = editor.board().stats.len() - 1;
    editor.edit_stat_text(stat_id, b"@end\r#end\r".to_vec());

    let template = stat_template_default();
    let removed = add_stat(editor.board_mut(), 7, 6, 36, 0x0F, 3, &template).unwrap();
    remove_stat(editor.board_mut(), removed);

    let new_board = editor.append_board("Second Board").unwrap();
    assert_eq!(new_board, editor.world.boards.len() - 1);
    assert_eq!(editor.board().info.max_shots, 255);
    assert_eq!(editor.board().name.as_bytes(), b"Second Board");

    editor.save(&path).expect("edited save should succeed");
    let parsed = parse_world(&fs::read(&path).unwrap()).expect("saved world should parse");

    let board = &parsed.boards[0];
    assert_eq!(board.name.as_bytes(), b"Edited Board");
    assert_eq!(
        board.tiles[4][4],
        Tile {
            element: 21,
            color: 0x0E
        }
    );
    assert_eq!(board.info.max_shots, 42);
    assert!(board.info.is_dark);
    assert_eq!(board.info.neighbor_boards[0], 2);
    assert!(board.info.reenter_when_zapped);
    assert_eq!(board.info.time_limit_sec, 30);

    let stat = board
        .stats
        .iter()
        .find(|stat| stat.x == 6 && stat.y == 6)
        .expect("edited stat should survive");
    assert_eq!(stat.data, b"@end\r#end\r");
    assert_eq!(stat.data_pointer, [0; 4]);
    assert!(!board.stats.iter().any(|stat| stat.x == 7 && stat.y == 6));

    let last = parsed.boards.last().unwrap();
    assert_eq!(last.name.as_bytes(), b"Second Board");
    assert_eq!(last.info.max_shots, 255);
    assert_eq!(last.stats.len(), 1);
    assert_eq!(last.tiles[11][29].element, 4);

    fs::remove_dir_all(dir).unwrap();
}

// Reference: SRC/EDITOR.PAS:528-586 EditorTransferBoard writes a two-byte
// length plus the board record, and import clears all four neighbors.
#[test]
fn board_export_and_import_round_trip() {
    let dir = temp_dir();
    let path = dir.join("DEMO.ZZT");
    fs::write(&path, DEMO).unwrap();

    let mut editor = open_with_sidecars(&path);
    let exported = editor.board().clone();

    let export_path = editor.export_board("ARENA").expect("export should succeed");
    assert_eq!(export_path, dir.join("ARENA.BRD"));

    let bytes = fs::read(&export_path).unwrap();
    let length = i16::from_le_bytes([bytes[0], bytes[1]]) as usize;
    assert_eq!(bytes.len(), length + 2);
    assert_eq!(
        &bytes[2..],
        zzt_port::world::serialize_board_bytes(&exported)
            .unwrap()
            .as_slice()
    );

    editor.set_board_name("Changed");
    editor.set_board_neighbor(0, 2).unwrap();
    assert_ne!(editor.board().name.as_bytes(), exported.name.as_bytes());

    let import_path = editor
        .import_board("arena")
        .expect("case-insensitive import should succeed");
    assert_eq!(import_path, export_path);
    assert_eq!(editor.board().name.as_bytes(), exported.name.as_bytes());
    assert_eq!(editor.board().info.neighbor_boards, [0; 4]);
    assert!(editor.was_modified);

    // The import must restore the whole board record, not just the name/info.
    let mut expected = exported.clone();
    expected.info.neighbor_boards = [0; 4];
    assert_eq!(
        zzt_port::world::serialize_board_bytes(editor.board()).unwrap(),
        zzt_port::world::serialize_board_bytes(&expected).unwrap()
    );

    fs::remove_dir_all(dir).unwrap();
}

// Reference: SRC/EDITOR.PAS:537-562 rejects a malformed board import. The port
// keeps the current board instead of blanking it.
#[test]
fn malformed_board_import_leaves_the_board_untouched() {
    let dir = temp_dir();
    let path = dir.join("DEMO.ZZT");
    fs::write(&path, DEMO).unwrap();
    let mut editor = open_with_sidecars(&path);
    let name = editor.board().name.as_bytes().to_vec();

    fs::write(dir.join("BAD.BRD"), [0u8, 0u8]).unwrap();
    assert!(matches!(
        editor.import_board("BAD"),
        Err(EditorError::InvalidBoardFile(_))
    ));

    fs::write(dir.join("SHORT.BRD"), [5u8, 0u8, 1u8]).unwrap();
    assert!(matches!(
        editor.import_board("SHORT"),
        Err(EditorError::InvalidBoardFile(_))
    ));

    // A valid length prefix with a truncated/corrupt record is also a typed
    // error and must not touch the board.
    let mut corrupt = Vec::new();
    corrupt.extend_from_slice(&10i16.to_le_bytes());
    corrupt.extend_from_slice(&[0u8; 10]);
    fs::write(dir.join("CORRUPT.BRD"), corrupt).unwrap();
    assert!(matches!(
        editor.import_board("CORRUPT"),
        Err(EditorError::InvalidBoardFile(_))
    ));
    assert_eq!(editor.board().name.as_bytes(), name.as_slice());

    fs::remove_dir_all(dir).unwrap();
}

// Reference: `MAX_STAT = 150` (`SRC/GAMEVARS.PAS:30`); the editor refuses
// boards beyond the stat cap. A `.BRD` carrying more is a typed error.
#[test]
fn board_import_rejects_too_many_stats() {
    let dir = temp_dir();
    let path = dir.join("DEMO.ZZT");
    fs::write(&path, DEMO).unwrap();
    let mut editor = open_with_sidecars(&path);
    let name = editor.board().name.as_bytes().to_vec();

    let mut board = editor.board().clone();
    while board.stats.len() <= MAX_STAT + 1 {
        board.stats.push(board.stats[0].clone());
    }
    let bytes = zzt_port::world::serialize_board_bytes(&board).unwrap();
    let mut file = Vec::new();
    file.extend_from_slice(&(bytes.len() as i16).to_le_bytes());
    file.extend_from_slice(&bytes);
    fs::write(dir.join("BIG.BRD"), file).unwrap();

    assert!(matches!(
        editor.import_board("BIG"),
        Err(EditorError::InvalidBoardFile(_))
    ));
    assert_eq!(editor.board().name.as_bytes(), name.as_slice());

    fs::remove_dir_all(dir).unwrap();
}

// Round 3 audit S3-9. `.ZZT`/`.SAV` load accepts any stat count up to the
// 16-bit record limit (`src/world/mod.rs:216-256`), while `.BRD` import
// enforces `MAX_STAT + 1` (`src/editor/mod.rs:799-808`). The reference
// overflows its fixed stat array for an oversized board
// (`SRC/GAMEVARS.PAS:30`), so the port's safe acceptance is a documented
// choice; the two load paths are inconsistent.
#[test]
fn world_load_accepts_more_stats_than_the_editor_import() {
    let dir = temp_dir();
    let mut world = world_create();
    let board = &mut world.boards[0];
    while board.stats.len() <= MAX_STAT + 1 {
        board.stats.push(board.stats[0].clone());
    }
    let oversized = MAX_STAT + 2;

    let bytes = serialize_world(&world).expect("oversized world serializes");
    let parsed = parse_world(&bytes).expect(".ZZT load accepts the oversized stat table");
    assert_eq!(parsed.boards[0].stats.len(), oversized);

    let path = dir.join("OVERSIZED.ZZT");
    fs::write(&path, &bytes).unwrap();
    let mut editor = open_with_sidecars(&path);
    // The blank `WorldCreate` header has `BoardCount = 0`, so entry appends a
    // board; the loaded board 0 keeps the oversized stat table.
    assert_eq!(editor.world.boards[0].stats.len(), oversized);

    let board_bytes = zzt_port::world::serialize_board_bytes(&editor.world.boards[0]).unwrap();
    let mut file = Vec::new();
    file.extend_from_slice(&(board_bytes.len() as i16).to_le_bytes());
    file.extend_from_slice(&board_bytes);
    fs::write(dir.join("OVERSIZED.BRD"), file).unwrap();

    assert!(matches!(
        editor.import_board("OVERSIZED"),
        Err(EditorError::InvalidBoardFile(_))
    ));

    fs::remove_dir_all(dir).unwrap();
}

// Reference: `MAX_STAT` is the maximum stat index, so `MAX_STAT + 1` records
// (including stat 0) are accepted (`SRC/GAMEVARS.PAS:30`).
#[test]
fn board_import_accepts_the_stat_cap_boundary() {
    let dir = temp_dir();
    let path = dir.join("DEMO.ZZT");
    fs::write(&path, DEMO).unwrap();
    let mut editor = open_with_sidecars(&path);

    let mut board = editor.board().clone();
    while board.stats.len() <= MAX_STAT {
        board.stats.push(board.stats[0].clone());
    }
    assert_eq!(board.stats.len(), MAX_STAT + 1);
    let bytes = zzt_port::world::serialize_board_bytes(&board).unwrap();
    let mut file = Vec::new();
    file.extend_from_slice(&(bytes.len() as i16).to_le_bytes());
    file.extend_from_slice(&bytes);
    fs::write(dir.join("CAP.BRD"), file).unwrap();

    let import_path = editor
        .import_board("CAP")
        .expect("cap boundary should import");
    assert_eq!(import_path, dir.join("CAP.BRD"));
    assert_eq!(editor.board().stats.len(), MAX_STAT + 1);

    fs::remove_dir_all(dir).unwrap();
}

// A non-EOF read failure (for example, a directory named `NAME.BRD`) is an
// I/O error, not a malformed-record error.
#[test]
fn board_import_reports_io_errors_for_non_files() {
    let dir = temp_dir();
    let path = dir.join("DEMO.ZZT");
    fs::write(&path, DEMO).unwrap();
    let mut editor = open_with_sidecars(&path);
    fs::create_dir_all(dir.join("DIR.BRD")).unwrap();

    assert!(matches!(
        editor.import_board("DIR"),
        Err(EditorError::Io(_))
    ));

    fs::remove_dir_all(dir).unwrap();
}

// Reference: SRC/EDITOR.PAS:1021-1037 EditorEditHelpFile opens
// `*<name>.HLP` and saves it after editing.
#[test]
fn help_files_open_case_insensitively_and_save_crlf() {
    let dir = temp_dir();
    let path = dir.join("DEMO.ZZT");
    fs::write(&path, DEMO).unwrap();
    let editor = open_with_sidecars(&path);

    fs::write(dir.join("readme.hlp"), b"One\r\nTwo\r\n").unwrap();
    let (help_path, lines) = editor.read_help_file("README").unwrap();
    assert_eq!(help_path, dir.join("readme.hlp"));
    assert_eq!(lines, vec![b"One".to_vec(), b"Two".to_vec()]);

    editor
        .write_help_file(&help_path, &[b"X".to_vec(), b"Y".to_vec()])
        .unwrap();
    assert_eq!(fs::read(&help_path).unwrap(), b"X\r\nY\r\n");

    let (missing_path, missing_lines) = editor.read_help_file("NEW").unwrap();
    assert_eq!(missing_path, dir.join("NEW.HLP"));
    assert!(missing_lines.is_empty());
    editor
        .write_help_file(&missing_path, &[b"Hello".to_vec()])
        .unwrap();
    assert_eq!(fs::read(&missing_path).unwrap(), b"Hello\r\n");

    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn sidecar_files_resolve_from_the_working_directory_not_beside_the_world() {
    let world_dir = temp_dir();
    let sidecar_dir = temp_dir();
    let path = world_dir.join("DEMO.ZZT");
    fs::write(&path, DEMO).unwrap();

    let mut editor = Editor::open(&path).expect("world should open");
    editor.working_directory = Some(sidecar_dir.clone());

    // A `.BRD` beside the world must not be visible or overwritten.
    let board_bytes = zzt_port::world::serialize_board_bytes(editor.board()).unwrap();
    let mut beside_world = (board_bytes.len() as i16).to_le_bytes().to_vec();
    beside_world.extend_from_slice(&board_bytes);
    fs::write(world_dir.join("ARENA.BRD"), &beside_world).unwrap();

    let export_path = editor.export_board("ARENA").expect("export should succeed");
    assert_eq!(export_path, sidecar_dir.join("ARENA.BRD"));
    assert!(export_path.exists());
    assert_eq!(fs::read(world_dir.join("ARENA.BRD")).unwrap(), beside_world);

    // `read_help_file` opens `<name>.HLP` in the working directory too.
    fs::write(sidecar_dir.join("EDITOR.HLP"), b"Working\r\n").unwrap();
    let (help_path, lines) = editor.read_help_file("EDITOR").unwrap();
    assert_eq!(help_path, sidecar_dir.join("EDITOR.HLP"));
    assert_eq!(lines, vec![b"Working".to_vec()]);
    assert!(!world_dir.join("EDITOR.HLP").exists());

    fs::remove_dir_all(world_dir).unwrap();
    fs::remove_dir_all(sidecar_dir).unwrap();
}

#[test]
fn saved_games_and_secret_worlds_are_refused() {
    let dir = temp_dir();

    let mut save_world = world_create();
    save_world.info.is_save = true;
    let save_path = dir.join("SAVED.ZZT");
    fs::write(&save_path, serialize_world(&save_world).unwrap()).unwrap();

    let editor = Editor::open(&save_path).expect("open returns a new editor");
    assert_eq!(
        editor.world.boards.len(),
        2,
        "EditorAppendBoard adds board 1"
    );
    assert_eq!(editor.board_index, 1);
    assert_eq!(editor.world.info.health, 100);
    assert_eq!(editor.path, None);
    assert!(
        editor
            .notice
            .as_deref()
            .is_some_and(|notice| notice.contains("saved game"))
    );

    let mut secret_world = world_create();
    secret_world.info.flags[0] = zzt_port::world::PascalString::new("SECRET");
    let secret_path = dir.join("SECRET.ZZT");
    fs::write(&secret_path, serialize_world(&secret_world).unwrap()).unwrap();

    let editor = Editor::open(&secret_path).expect("open returns a new editor");
    assert!(
        editor
            .notice
            .as_deref()
            .is_some_and(|notice| notice.contains("SECRET"))
    );

    let mut editor = Editor::new_world();
    assert!(matches!(
        editor.load(&save_path),
        Err(EditorError::SavedGame)
    ));
    assert!(matches!(
        editor.load(&secret_path),
        Err(EditorError::SecretWorld(_))
    ));

    fs::remove_dir_all(dir).unwrap();
}
