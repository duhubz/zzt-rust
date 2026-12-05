//! Embeds the ZZT Player Character icon (white CP437 `0x02` smiley on IBM CGA
//! dark blue `#0000AA`) into the Windows `zzt-rust.exe` binary without adding
//! external build dependencies.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

/// Rows 2..=10 of IBM EGA CP437 glyph `0x02` (`CP437_FONT_8X14[0x02]`).
const PLAYER_SMILEY_8X9: [u8; 9] = [
    0x7E, // .######.
    0xFF, // ########
    0xDB, // ##.##.##
    0xFF, // ########
    0xFF, // ########
    0xC3, // ##....##
    0xE7, // ###..###
    0xFF, // ########
    0x7E, // .######.
];

/// Symmetric 12x12 hand-aligned version for the small 16x16 taskbar size.
const PLAYER_SMILEY_12X12: [u16; 12] = [
    0x03FC, // ..########..
    0x0FFF, // ############
    0x0FFF, // ############
    0x0E67, // ###..##..###
    0x0E67, // ###..##..###
    0x0FFF, // ############
    0x0FFF, // ############
    0x0C03, // ##........##
    0x0F0F, // ####....####
    0x0FFF, // ############
    0x0FFF, // ############
    0x03FC, // ..########..
];

const BG_BGRA: [u8; 4] = [0xAA, 0x00, 0x00, 0xFF]; // CGA Dark Blue (#0000AA)
const FG_BGRA: [u8; 4] = [0xFF, 0xFF, 0xFF, 0xFF]; // Pure White (#FFFFFF)

const ICON_SIZES: [usize; 5] = [16, 32, 48, 64, 256];

fn main() {
    println!("cargo::rerun-if-changed=build.rs");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR must be set"));
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    let dibs: Vec<(usize, Vec<u8>)> = ICON_SIZES
        .iter()
        .map(|&size| (size, render_icon_dib(size)))
        .collect();

    if target_env == "msvc" {
        let res_path = out_dir.join("zzt_player_icon.res");
        let res_bytes = build_win32_res(&dibs);
        fs::write(&res_path, res_bytes).expect("write Win32 .res icon resource");
        println!("cargo::rustc-link-arg-bin=zzt-rust={}", res_path.display());
    } else if target_env == "gnu" {
        let ico_path = out_dir.join("zzt_player.ico");
        let rc_path = out_dir.join("zzt_player.rc");
        let obj_path = out_dir.join("zzt_player_icon.o");
        fs::write(&ico_path, build_ico(&dibs)).expect("write .ico file");
        fs::write(&rc_path, "1 ICON \"zzt_player.ico\"\n").expect("write .rc file");
        if let Ok(status) = Command::new("windres")
            .current_dir(&out_dir)
            .args([
                "-i",
                "zzt_player.rc",
                "-o",
                "zzt_player_icon.o",
                "-O",
                "coff",
            ])
            .status()
            && status.success()
        {
            println!("cargo::rustc-link-arg-bin=zzt-rust={}", obj_path.display());
        }
    }
}

fn pixel_is_fg(size: usize, x: usize, y: usize) -> bool {
    if size == 16 {
        if (2..14).contains(&x) && (2..14).contains(&y) {
            let gx = x - 2;
            let gy = y - 2;
            return ((PLAYER_SMILEY_12X12[gy] >> (11 - gx)) & 1) != 0;
        }
        return false;
    }
    let scale = match size {
        32 => 3,
        48 => 5,
        64 => 6,
        256 => 24,
        _ => (size / 10).max(1),
    };
    let gw = 8 * scale;
    let gh = 9 * scale;
    let ox = (size - gw) / 2;
    let oy = (size - gh) / 2;
    if x >= ox && x < ox + gw && y >= oy && y < oy + gh {
        let gx = (x - ox) / scale;
        let gy = (y - oy) / scale;
        return ((PLAYER_SMILEY_8X9[gy] >> (7 - gx)) & 1) != 0;
    }
    false
}

/// Renders a 32-bit uncompressed BGRA DIB payload suitable for both `.ico`
/// entries and Win32 `RT_ICON` resources (`biHeight = size * 2`, bottom-up XOR
/// bitmap followed by a zeroed 1-bpp AND mask).
fn render_icon_dib(size: usize) -> Vec<u8> {
    let xor_bytes = size * size * 4;
    let and_row_stride = size.div_ceil(32) * 4;
    let and_bytes = size * and_row_stride;
    let mut buf = Vec::with_capacity(40 + xor_bytes + and_bytes);

    // BITMAPINFOHEADER (40 bytes)
    buf.extend_from_slice(&40u32.to_le_bytes()); // biSize
    buf.extend_from_slice(&(size as i32).to_le_bytes()); // biWidth
    buf.extend_from_slice(&((size * 2) as i32).to_le_bytes()); // biHeight (XOR + AND)
    buf.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
    buf.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
    buf.extend_from_slice(&0u32.to_le_bytes()); // biCompression = BI_RGB
    buf.extend_from_slice(&(xor_bytes as u32).to_le_bytes()); // biSizeImage
    buf.extend_from_slice(&0i32.to_le_bytes()); // biXPelsPerMeter
    buf.extend_from_slice(&0i32.to_le_bytes()); // biYPelsPerMeter
    buf.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
    buf.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant

    // Bottom-up 32-bit BGRA XOR pixels.
    for y in (0..size).rev() {
        for x in 0..size {
            let px = if pixel_is_fg(size, x, y) {
                FG_BGRA
            } else {
                BG_BGRA
            };
            buf.extend_from_slice(&px);
        }
    }

    // 1-bpp AND mask (all 0 = fully opaque).
    buf.resize(buf.len() + and_bytes, 0);
    buf
}

/// Packs `RT_ICON` (type 3) and `RT_GROUP_ICON` (type 14) records into a
/// standard 32-bit Win32 `.res` file directly accepted by MSVC `link.exe`.
fn build_win32_res(dibs: &[(usize, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();

    // Standard 32-byte empty RES header record.
    append_res_record(&mut out, 0, 0, 0, 0, &[]);

    // Individual RT_ICON records (IDs 1..=N).
    for (idx, (_, dib)) in dibs.iter().enumerate() {
        let icon_id = (idx + 1) as u16;
        append_res_record(&mut out, 3, icon_id, 0x1030, 0x0409, dib);
    }

    // RT_GROUP_ICON record (ID 1) referencing RT_ICON IDs 1..=N.
    let mut group = Vec::with_capacity(6 + dibs.len() * 14);
    group.extend_from_slice(&0u16.to_le_bytes()); // idReserved
    group.extend_from_slice(&1u16.to_le_bytes()); // idType = RES_ICON
    group.extend_from_slice(&(dibs.len() as u16).to_le_bytes()); // idCount
    for (idx, &(size, ref dib)) in dibs.iter().enumerate() {
        let dim = if size >= 256 { 0u8 } else { size as u8 };
        group.push(dim); // bWidth
        group.push(dim); // bHeight
        group.push(0); // bColorCount
        group.push(0); // bReserved
        group.extend_from_slice(&1u16.to_le_bytes()); // wPlanes
        group.extend_from_slice(&32u16.to_le_bytes()); // wBitCount
        group.extend_from_slice(&(dib.len() as u32).to_le_bytes()); // dwBytesInRes
        group.extend_from_slice(&((idx + 1) as u16).to_le_bytes()); // nID
    }
    append_res_record(&mut out, 14, 1, 0x1030, 0x0409, &group);

    out
}

fn append_res_record(
    out: &mut Vec<u8>,
    res_type: u16,
    res_name: u16,
    mem_flags: u16,
    lang_id: u16,
    data: &[u8],
) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes()); // DataSize
    out.extend_from_slice(&32u32.to_le_bytes()); // HeaderSize
    out.extend_from_slice(&0xFFFFu16.to_le_bytes()); // TYPE ordinal marker
    out.extend_from_slice(&res_type.to_le_bytes()); // TYPE
    out.extend_from_slice(&0xFFFFu16.to_le_bytes()); // NAME ordinal marker
    out.extend_from_slice(&res_name.to_le_bytes()); // NAME
    out.extend_from_slice(&0u32.to_le_bytes()); // DataVersion
    out.extend_from_slice(&mem_flags.to_le_bytes()); // MemoryFlags
    out.extend_from_slice(&lang_id.to_le_bytes()); // LanguageId
    out.extend_from_slice(&0u32.to_le_bytes()); // Version
    out.extend_from_slice(&0u32.to_le_bytes()); // Characteristics
    out.extend_from_slice(data);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

/// Builds a standard `.ico` file for MinGW `windres`.
fn build_ico(dibs: &[(usize, Vec<u8>)]) -> Vec<u8> {
    let header_len = 6 + dibs.len() * 16;
    let total_len: usize = header_len + dibs.iter().map(|(_, d)| d.len()).sum::<usize>();
    let mut out = Vec::with_capacity(total_len);

    out.extend_from_slice(&0u16.to_le_bytes()); // idReserved
    out.extend_from_slice(&1u16.to_le_bytes()); // idType = ICO
    out.extend_from_slice(&(dibs.len() as u16).to_le_bytes()); // idCount

    let mut offset = header_len as u32;
    for &(size, ref dib) in dibs {
        let dim = if size >= 256 { 0u8 } else { size as u8 };
        out.push(dim); // bWidth
        out.push(dim); // bHeight
        out.push(0); // bColorCount
        out.push(0); // bReserved
        out.extend_from_slice(&1u16.to_le_bytes()); // wPlanes
        out.extend_from_slice(&32u16.to_le_bytes()); // wBitCount
        out.extend_from_slice(&(dib.len() as u32).to_le_bytes()); // dwBytesInRes
        out.extend_from_slice(&offset.to_le_bytes()); // dwImageOffset
        offset += dib.len() as u32;
    }

    for (_, dib) in dibs {
        out.extend_from_slice(dib);
    }
    out
}
