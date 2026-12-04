//! Software 80x25 CP437 framebuffer renderer and CRT scanline presentation pass.
//!
//! Renders a `ratatui`-style 80x25 cell grid using the embedded 8x14 IBM EGA
//! CP437 bitmap font (`640x350` logical resolution, matching ZZT's `INT 10h`
//! 350-scanline EGA mode in `SRC/VIDEO.PAS:344-346`), then presents it into any
//! window/fullscreen pixel buffer using gamma-correct (linear-light)
//! sharp-bilinear resampling, configurable aspect ratio (`4:3 CRT` or
//! `Native 640x350`), black letterboxing/pillarboxing, and source-locked
//! analytical CRT horizontal scanlines (`Off`, `Light`, `Strong`).

use std::sync::OnceLock;

use crate::engine::{SCREEN_HEIGHT, SCREEN_WIDTH};
use crate::prefs::{AspectMode, Scanlines};

use super::font::{CP437_FONT_8X14, FONT_HEIGHT, FONT_WIDTH};

/// Logical pixel width of an 80-column text screen with an 8-pixel font.
pub const LOGICAL_WIDTH: usize = SCREEN_WIDTH * FONT_WIDTH;
/// Logical pixel height of a 25-row text screen with a 14-pixel EGA font (350 scanlines).
pub const LOGICAL_HEIGHT: usize = SCREEN_HEIGHT * FONT_HEIGHT;

/// Number of virtual CRT vertical sub-rows (2 per logical EGA scanline: lit core + gap).
const CRT_SUBROWS: usize = LOGICAL_HEIGHT * 2;

/// Default windowed physical size for 4:3 CRT aspect ratio (exact 2x horizontal).
pub const DEFAULT_WINDOW_WIDTH: u32 = 1280;
pub const DEFAULT_WINDOW_HEIGHT: u32 = 960;

/// Default windowed physical size for Native 640x350 aspect ratio (exact 2x both axes).
pub const DEFAULT_NATIVE_WINDOW_WIDTH: u32 = (LOGICAL_WIDTH * 2) as u32;
pub const DEFAULT_NATIVE_WINDOW_HEIGHT: u32 = (LOGICAL_HEIGHT * 2) as u32;

/// Minimum sensible window size so text remains legible.
pub const MIN_WINDOW_WIDTH: u32 = 640;
pub const MIN_WINDOW_HEIGHT: u32 = 350;

/// Linear-light lookup precision (`0..=4095`, 12-bit) for exact sRGB round-trip.
const LINEAR_MAX: usize = 4095;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct LinearRgb {
    r: u16,
    g: u16,
    b: u16,
}

fn srgb_to_linear_lut() -> &'static [u16; 256] {
    static LUT: OnceLock<[u16; 256]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut table = [0u16; 256];
        for (i, slot) in table.iter_mut().enumerate() {
            let norm = i as f64 / 255.0;
            let linear = if norm <= 0.04045 {
                norm / 12.92
            } else {
                ((norm + 0.055) / 1.055).powf(2.4)
            };
            *slot = (linear * LINEAR_MAX as f64).round() as u16;
        }
        table
    })
}

fn linear_to_srgb_lut() -> &'static [u8; LINEAR_MAX + 1] {
    static LUT: OnceLock<[u8; LINEAR_MAX + 1]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut table = [0u8; LINEAR_MAX + 1];
        for (i, slot) in table.iter_mut().enumerate() {
            let norm = i as f64 / LINEAR_MAX as f64;
            let srgb = if norm <= 0.0031308 {
                norm * 12.92
            } else {
                1.055 * norm.powf(1.0 / 2.4) - 0.055
            };
            *slot = (srgb * 255.0).round().clamp(0.0, 255.0) as u8;
        }
        table
    })
}

#[inline]
fn rgb_to_linear(pixel: u32, lut: &[u16; 256]) -> LinearRgb {
    LinearRgb {
        r: lut[((pixel >> 16) & 0xFF) as usize],
        g: lut[((pixel >> 8) & 0xFF) as usize],
        b: lut[(pixel & 0xFF) as usize],
    }
}

#[inline]
fn linear_to_rgb(lin: LinearRgb, lut: &[u8; LINEAR_MAX + 1]) -> u32 {
    let r = u32::from(lut[(lin.r as usize).min(LINEAR_MAX)]);
    let g = u32::from(lut[(lin.g as usize).min(LINEAR_MAX)]);
    let b = u32::from(lut[(lin.b as usize).min(LINEAR_MAX)]);
    (r << 16) | (g << 8) | b
}

#[inline]
fn lerp_linear_fp(a: LinearRgb, b: LinearRgb, w1: u16) -> LinearRgb {
    if w1 == 0 || a == b {
        return a;
    }
    if w1 >= 256 {
        return b;
    }
    let w1 = u32::from(w1);
    let w0 = 256 - w1;
    LinearRgb {
        r: ((u32::from(a.r) * w0 + u32::from(b.r) * w1 + 128) >> 8) as u16,
        g: ((u32::from(a.g) * w0 + u32::from(b.g) * w1 + 128) >> 8) as u16,
        b: ((u32::from(a.b) * w0 + u32::from(b.b) * w1 + 128) >> 8) as u16,
    }
}

/// One rendered character cell in the graphical screen buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuiCell {
    pub glyph: u8,
    pub fg: (u8, u8, u8),
    pub bg: (u8, u8, u8),
    pub blink: bool,
}

impl Default for GuiCell {
    fn default() -> Self {
        Self {
            glyph: b' ',
            fg: (170, 170, 170),
            bg: (0, 0, 0),
            blink: false,
        }
    }
}

/// Complete 80x25 cell grid and optional hardware cursor state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuiScreen {
    cells: Vec<GuiCell>,
    cursor: Option<(u16, u16)>,
}

impl Default for GuiScreen {
    fn default() -> Self {
        Self::new()
    }
}

impl GuiScreen {
    pub fn new() -> Self {
        Self {
            cells: vec![GuiCell::default(); SCREEN_WIDTH * SCREEN_HEIGHT],
            cursor: None,
        }
    }

    pub fn clear(&mut self) {
        self.cells.fill(GuiCell::default());
    }

    pub fn set_cell(&mut self, x: u16, y: u16, cell: GuiCell) {
        let x = usize::from(x);
        let y = usize::from(y);
        if x < SCREEN_WIDTH && y < SCREEN_HEIGHT {
            self.cells[y * SCREEN_WIDTH + x] = cell;
        }
    }

    pub fn cell(&self, x: u16, y: u16) -> Option<GuiCell> {
        let x = usize::from(x);
        let y = usize::from(y);
        if x < SCREEN_WIDTH && y < SCREEN_HEIGHT {
            Some(self.cells[y * SCREEN_WIDTH + x])
        } else {
            None
        }
    }

    pub fn set_cursor(&mut self, cursor: Option<(u16, u16)>) {
        self.cursor = cursor;
    }

    pub fn cursor(&self) -> Option<(u16, u16)> {
        self.cursor
    }
}

/// Centered display rectangle inside an arbitrary window or monitor surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Viewport {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Computes the largest centered 4:3 rectangle that fits inside `(surface_w, surface_h)`.
pub fn fit_viewport(surface_w: u32, surface_h: u32) -> Viewport {
    fit_viewport_for_aspect(surface_w, surface_h, AspectMode::Crt4x3)
}

/// Computes the largest centered rectangle matching `aspect` inside `(surface_w, surface_h)`.
///
/// - [`AspectMode::Crt4x3`]: classic 4:3 monitor proportions.
/// - [`AspectMode::Native`]: exact `640:350` (`64:35`) square-pixel proportions,
///   which naturally lands on exact integer multiples on standard 16:9 screens
///   (`1920x1050` on 1080p, `2560x1400` on 1440p, `3840x2100` on 4K).
pub fn fit_viewport_for_aspect(surface_w: u32, surface_h: u32, aspect: AspectMode) -> Viewport {
    if surface_w == 0 || surface_h == 0 {
        return Viewport {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        };
    }

    let (aspect_w, aspect_h): (u64, u64) = match aspect {
        AspectMode::Crt4x3 => (4, 3),
        AspectMode::Native => (LOGICAL_WIDTH as u64, LOGICAL_HEIGHT as u64),
    };

    let (width, height) = if u64::from(surface_w) * aspect_h >= u64::from(surface_h) * aspect_w {
        let h = surface_h;
        let w = ((u64::from(h) * aspect_w) / aspect_h).min(u64::from(surface_w)) as u32;
        (w.max(1), h)
    } else {
        let w = surface_w;
        let h = ((u64::from(w) * aspect_h) / aspect_w).min(u64::from(surface_h)) as u32;
        (w, h.max(1))
    };

    Viewport {
        x: (surface_w - width) / 2,
        y: (surface_h - height) / 2,
        width,
        height,
    }
}

/// Packs `(r, g, b)` into `softbuffer`'s `0x00_RR_GG_BB` pixel format.
#[inline]
pub const fn pack_rgb(r: u8, g: u8, b: u8) -> u32 {
    ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

/// One precomputed sharp-bilinear (area-weighted) horizontal tap.
///
/// Pixels wholly inside a single source texel have `w1 == 0` (zero blur); only
/// boundary pixels straddling two source texels blend proportionally in linear
/// light.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AxisTap {
    pub idx0: usize,
    pub idx1: usize,
    /// Fixed-point weight (`0..=256`) for `idx1`; `idx0` gets `256 - w1`.
    pub w1: u16,
}

/// Builds a sharp-bilinear resampling table mapping `dst_len` output pixels
/// across `src_len` source pixels.
pub(crate) fn build_axis_table(src_len: usize, dst_len: usize) -> Vec<AxisTap> {
    if src_len == 0 || dst_len == 0 {
        return Vec::new();
    }
    let mut table = Vec::with_capacity(dst_len);
    if dst_len < src_len {
        for d in 0..dst_len {
            let src = (((d as f64 + 0.5) * src_len as f64) / dst_len as f64).floor() as usize;
            let idx = src.min(src_len - 1);
            table.push(AxisTap {
                idx0: idx,
                idx1: idx,
                w1: 0,
            });
        }
        return table;
    }

    let step = src_len as f64 / dst_len as f64;
    for d in 0..dst_len {
        let u0 = d as f64 * step;
        let u1 = (d + 1) as f64 * step;
        let i0 = (u0.floor() as usize).min(src_len - 1);
        let boundary = (i0 + 1) as f64;
        if u1 <= boundary + 1e-9 || i0 + 1 >= src_len {
            table.push(AxisTap {
                idx0: i0,
                idx1: i0,
                w1: 0,
            });
        } else {
            let frac1 = ((u1 - boundary) / step).clamp(0.0, 1.0);
            let w1 = (frac1 * 256.0).round() as u16;
            if w1 == 0 {
                table.push(AxisTap {
                    idx0: i0,
                    idx1: i0,
                    w1: 0,
                });
            } else if w1 >= 256 {
                table.push(AxisTap {
                    idx0: i0 + 1,
                    idx1: i0 + 1,
                    w1: 0,
                });
            } else {
                table.push(AxisTap {
                    idx0: i0,
                    idx1: i0 + 1,
                    w1,
                });
            }
        }
    }
    table
}

/// One precomputed source-locked vertical resampling + CRT scanline tap.
///
/// Integrates the 700-subrow CRT beam (`[lit, gap]` per logical EGA row) over
/// the destination pixel's exact vertical footprint in linear light, so dark
/// scanline gaps always stay aligned to their source rows and never drift onto
/// bright checkerboard dots of dithered ZZT walls (`0xB0`/`0xB1`/`0xB2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VerticalTap {
    pub row0: usize,
    pub row1: usize,
    /// Fixed-point linear-light gain (`256 = 1.0`) for `row0`.
    pub w0_fp: u16,
    /// Fixed-point linear-light gain (`256 = 1.0`) for `row1`.
    pub w1_fp: u16,
}

/// Linear-light `(lit_gain, gap_gain)` beam profile for each scanline preset.
fn scanline_beam_gains(scanlines: Scanlines) -> (f64, f64) {
    match scanlines {
        Scanlines::Off => (1.0, 1.0),
        Scanlines::Light => (1.06, 0.58),
        Scanlines::Strong => (1.15, 0.22),
    }
}

/// Builds the source-locked vertical sharp-bilinear + CRT scanline tap table.
pub(crate) fn build_vertical_taps(viewport_height: u32, scanlines: Scanlines) -> Vec<VerticalTap> {
    let h = viewport_height as usize;
    if h == 0 {
        return Vec::new();
    }

    let (lit_gain, gap_gain) = scanline_beam_gains(scanlines);

    // Sub-1x downscaling (tiny window below 350px tall): pick nearest row with
    // neutral scanline average to avoid aliasing.
    if h < LOGICAL_HEIGHT {
        let avg_fp = (((lit_gain + gap_gain) * 0.5) * 256.0).round() as u16;
        return (0..h)
            .map(|d| {
                let row = ((((d as f64 + 0.5) * LOGICAL_HEIGHT as f64) / h as f64).floor()
                    as usize)
                    .min(LOGICAL_HEIGHT - 1);
                VerticalTap {
                    row0: row,
                    row1: row,
                    w0_fp: avg_fp,
                    w1_fp: 0,
                }
            })
            .collect();
    }

    let step = CRT_SUBROWS as f64 / h as f64;
    let mut taps = Vec::with_capacity(h);
    for d in 0..h {
        let u0 = d as f64 * step;
        let u1 = (d + 1) as f64 * step;
        let s_start = (u0.floor() as usize).min(CRT_SUBROWS - 1);
        let s_end = ((u1 - 1e-9).floor().max(0.0) as usize).min(CRT_SUBROWS - 1);

        let row0 = s_start / 2;
        let row1 = (row0 + 1).min(LOGICAL_HEIGHT - 1);
        let mut acc0 = 0.0;
        let mut acc1 = 0.0;

        for s in s_start..=s_end {
            let lo = u0.max(s as f64);
            let hi = u1.min((s + 1) as f64);
            if hi <= lo {
                continue;
            }
            let coverage = (hi - lo) / step;
            let gain = if s % 2 == 0 { lit_gain } else { gap_gain };
            if s / 2 == row0 {
                acc0 += coverage * gain;
            } else {
                acc1 += coverage * gain;
            }
        }

        let w0_fp = (acc0 * 256.0).round() as u16;
        let w1_fp = (acc1 * 256.0).round() as u16;
        if w1_fp == 0 {
            taps.push(VerticalTap {
                row0,
                row1: row0,
                w0_fp,
                w1_fp: 0,
            });
        } else if w0_fp == 0 {
            taps.push(VerticalTap {
                row0: row1,
                row1,
                w0_fp: w1_fp,
                w1_fp: 0,
            });
        } else {
            taps.push(VerticalTap {
                row0,
                row1,
                w0_fp,
                w1_fp,
            });
        }
    }
    taps
}

/// Computes the effective per-row linear-light brightness factor (`256 = 1.0`)
/// produced by the source-locked CRT scanline profile over `viewport_height`.
pub fn scanline_row_factors(viewport_height: u32, scanlines: Scanlines) -> Vec<u16> {
    build_vertical_taps(viewport_height, scanlines)
        .into_iter()
        .map(|tap| tap.w0_fp + tap.w1_fp)
        .collect()
}

/// Software rasterizer and gamma-correct sharp-bilinear scaler with reusable scratch buffers.
pub struct SoftwareRenderer {
    /// `640 x 350` logical framebuffer in `0x00_RR_GG_BB` format.
    logical: Vec<u32>,
    x_taps: Vec<AxisTap>,
    y_taps: Vec<VerticalTap>,
    /// Horizontally resampled scratch rows in linear light (width = `cached_vp_width`).
    scratch_a: Vec<LinearRgb>,
    scratch_b: Vec<LinearRgb>,
    cached_vp_width: u32,
    cached_vp_height: u32,
    cached_scanlines: Scanlines,
}

impl Default for SoftwareRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl SoftwareRenderer {
    pub fn new() -> Self {
        Self {
            logical: vec![0; LOGICAL_WIDTH * LOGICAL_HEIGHT],
            x_taps: Vec::new(),
            y_taps: Vec::new(),
            scratch_a: Vec::new(),
            scratch_b: Vec::new(),
            cached_vp_width: 0,
            cached_vp_height: 0,
            cached_scanlines: Scanlines::Off,
        }
    }

    /// Rasterizes `screen` into the `640x350` logical framebuffer.
    pub fn rasterize(&mut self, screen: &GuiScreen, blink_on: bool) {
        let cursor = screen.cursor();
        for cell_y in 0..SCREEN_HEIGHT {
            for cell_x in 0..SCREEN_WIDTH {
                let cell = screen.cells[cell_y * SCREEN_WIDTH + cell_x];
                let fg = pack_rgb(cell.fg.0, cell.fg.1, cell.fg.2);
                let bg = pack_rgb(cell.bg.0, cell.bg.1, cell.bg.2);
                let hide_fg = cell.blink && !blink_on;
                let glyph_rows = &CP437_FONT_8X14[usize::from(cell.glyph)];
                let has_cursor = cursor == Some((cell_x as u16, cell_y as u16)) && blink_on;

                let base_px_x = cell_x * FONT_WIDTH;
                let base_px_y = cell_y * FONT_HEIGHT;
                for (row_offset, &bits) in glyph_rows.iter().enumerate() {
                    let row_start = (base_px_y + row_offset) * LOGICAL_WIDTH + base_px_x;
                    // Classic EGA 8x14 underline cursor sits on scanlines 11..=12.
                    let row_bits = if has_cursor && (11..=12).contains(&row_offset) {
                        0xFF
                    } else if hide_fg {
                        0x00
                    } else {
                        bits
                    };
                    let row_slice = &mut self.logical[row_start..row_start + FONT_WIDTH];
                    for (bit_index, pixel) in row_slice.iter_mut().enumerate() {
                        let mask = 0x80u8 >> bit_index;
                        *pixel = if (row_bits & mask) != 0 { fg } else { bg };
                    }
                }
            }
        }
    }

    /// Returns the `640x350` logical framebuffer produced by the last [`rasterize`].
    pub fn logical_pixels(&self) -> &[u32] {
        &self.logical
    }

    /// Scales the logical framebuffer into `dst` (`surface_w x surface_h`) at
    /// 4:3 CRT aspect ratio, clearing pillarbox/letterbox margins to black and
    /// applying `scanlines`.
    pub fn present(
        &mut self,
        dst: &mut [u32],
        surface_w: u32,
        surface_h: u32,
        scanlines: Scanlines,
    ) {
        self.present_with_aspect(dst, surface_w, surface_h, scanlines, AspectMode::Crt4x3);
    }

    /// Scales the logical framebuffer into `dst` (`surface_w x surface_h`) with
    /// the requested `aspect` ratio and `scanlines` filter.
    pub fn present_with_aspect(
        &mut self,
        dst: &mut [u32],
        surface_w: u32,
        surface_h: u32,
        scanlines: Scanlines,
        aspect: AspectMode,
    ) {
        let sw = surface_w as usize;
        let sh = surface_h as usize;
        if sw == 0 || sh == 0 || dst.len() < sw.saturating_mul(sh) {
            return;
        }

        let vp = fit_viewport_for_aspect(surface_w, surface_h, aspect);
        if vp.width == 0 || vp.height == 0 {
            dst[..sw * sh].fill(0);
            return;
        }

        self.ensure_tables(vp.width, vp.height, scanlines);

        let to_lin = srgb_to_linear_lut();
        let to_srgb = linear_to_srgb_lut();

        let vp_x = vp.x as usize;
        let vp_y = vp.y as usize;
        let vp_w = vp.width as usize;
        let vp_h = vp.height as usize;

        // Clear top and bottom letterbox bands.
        if vp_y > 0 {
            dst[..vp_y * sw].fill(0);
        }
        let bottom_start = vp_y + vp_h;
        if bottom_start < sh {
            dst[bottom_start * sw..sh * sw].fill(0);
        }

        let left_margin = vp_x;
        let right_start = vp_x + vp_w;

        let mut loaded_a: Option<usize> = None;
        let mut loaded_b: Option<usize> = None;

        for rel_y in 0..vp_h {
            let dst_y = vp_y + rel_y;
            let dst_row = &mut dst[dst_y * sw..(dst_y + 1) * sw];
            if left_margin > 0 {
                dst_row[..left_margin].fill(0);
            }
            if right_start < sw {
                dst_row[right_start..sw].fill(0);
            }

            let y_tap = self.y_taps[rel_y];
            if loaded_a != Some(y_tap.row0) {
                if loaded_b == Some(y_tap.row0) {
                    std::mem::swap(&mut self.scratch_a, &mut self.scratch_b);
                    std::mem::swap(&mut loaded_a, &mut loaded_b);
                } else {
                    resample_row_h_linear(
                        &self.logical[y_tap.row0 * LOGICAL_WIDTH..(y_tap.row0 + 1) * LOGICAL_WIDTH],
                        &self.x_taps,
                        to_lin,
                        &mut self.scratch_a,
                    );
                    loaded_a = Some(y_tap.row0);
                }
            }

            let target = &mut dst_row[vp_x..vp_x + vp_w];

            if y_tap.w1_fp == 0 {
                let w0 = u32::from(y_tap.w0_fp);
                if w0 == 256 {
                    for (out_px, &lin) in target.iter_mut().zip(&self.scratch_a) {
                        *out_px = linear_to_rgb(lin, to_srgb);
                    }
                } else {
                    for (out_px, &lin) in target.iter_mut().zip(&self.scratch_a) {
                        let scaled = LinearRgb {
                            r: ((u32::from(lin.r) * w0 + 128) >> 8).min(LINEAR_MAX as u32) as u16,
                            g: ((u32::from(lin.g) * w0 + 128) >> 8).min(LINEAR_MAX as u32) as u16,
                            b: ((u32::from(lin.b) * w0 + 128) >> 8).min(LINEAR_MAX as u32) as u16,
                        };
                        *out_px = linear_to_rgb(scaled, to_srgb);
                    }
                }
            } else {
                if loaded_b != Some(y_tap.row1) {
                    resample_row_h_linear(
                        &self.logical[y_tap.row1 * LOGICAL_WIDTH..(y_tap.row1 + 1) * LOGICAL_WIDTH],
                        &self.x_taps,
                        to_lin,
                        &mut self.scratch_b,
                    );
                    loaded_b = Some(y_tap.row1);
                }
                let w0 = u32::from(y_tap.w0_fp);
                let w1 = u32::from(y_tap.w1_fp);
                for ((out_px, &lin_a), &lin_b) in
                    target.iter_mut().zip(&self.scratch_a).zip(&self.scratch_b)
                {
                    let combined = LinearRgb {
                        r: ((u32::from(lin_a.r) * w0 + u32::from(lin_b.r) * w1 + 128) >> 8)
                            .min(LINEAR_MAX as u32) as u16,
                        g: ((u32::from(lin_a.g) * w0 + u32::from(lin_b.g) * w1 + 128) >> 8)
                            .min(LINEAR_MAX as u32) as u16,
                        b: ((u32::from(lin_a.b) * w0 + u32::from(lin_b.b) * w1 + 128) >> 8)
                            .min(LINEAR_MAX as u32) as u16,
                    };
                    *out_px = linear_to_rgb(combined, to_srgb);
                }
            }
        }
    }

    fn ensure_tables(&mut self, vp_width: u32, vp_height: u32, scanlines: Scanlines) {
        if self.cached_vp_width != vp_width {
            let w = vp_width as usize;
            self.x_taps = build_axis_table(LOGICAL_WIDTH, w);
            self.scratch_a.resize(w, LinearRgb::default());
            self.scratch_b.resize(w, LinearRgb::default());
            self.cached_vp_width = vp_width;
        }
        if self.cached_vp_height != vp_height || self.cached_scanlines != scanlines {
            self.y_taps = build_vertical_taps(vp_height, scanlines);
            self.cached_vp_height = vp_height;
            self.cached_scanlines = scanlines;
        }
    }
}

#[inline]
fn resample_row_h_linear(
    src_row: &[u32],
    x_taps: &[AxisTap],
    to_lin: &[u16; 256],
    dst_row: &mut [LinearRgb],
) {
    for (out_px, tap) in dst_row.iter_mut().zip(x_taps) {
        let a = rgb_to_linear(src_row[tap.idx0], to_lin);
        *out_px = if tap.w1 == 0 {
            a
        } else {
            let b = rgb_to_linear(src_row[tap.idx1], to_lin);
            lerp_linear_fp(a, b, tap.w1)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srgb_linear_luts_round_trip_every_byte_losslessly() {
        let to_lin = srgb_to_linear_lut();
        let to_srgb = linear_to_srgb_lut();
        for c in 0u8..=255 {
            assert_eq!(to_srgb[to_lin[c as usize] as usize], c);
        }
    }

    #[test]
    fn fit_viewport_preserves_four_by_three_and_centers() {
        assert_eq!(
            fit_viewport(1920, 1080),
            Viewport {
                x: 240,
                y: 0,
                width: 1440,
                height: 1080,
            }
        );
        assert_eq!(
            fit_viewport(1280, 960),
            Viewport {
                x: 0,
                y: 0,
                width: 1280,
                height: 960,
            }
        );
        assert_eq!(
            fit_viewport(800, 900),
            Viewport {
                x: 0,
                y: 150,
                width: 800,
                height: 600,
            }
        );
        assert_eq!(
            fit_viewport(0, 100),
            Viewport {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            }
        );
    }

    #[test]
    fn fit_viewport_native_hits_exact_integer_scales_on_standard_displays() {
        assert_eq!(
            fit_viewport_for_aspect(1280, 700, AspectMode::Native),
            Viewport {
                x: 0,
                y: 0,
                width: 1280,
                height: 700,
            }
        );
        assert_eq!(
            fit_viewport_for_aspect(1920, 1080, AspectMode::Native),
            Viewport {
                x: 0,
                y: 15,
                width: 1920,
                height: 1050,
            }
        );
        assert_eq!(
            fit_viewport_for_aspect(2560, 1440, AspectMode::Native),
            Viewport {
                x: 0,
                y: 20,
                width: 2560,
                height: 1400,
            }
        );
    }

    #[test]
    fn sharp_bilinear_is_exact_at_integer_scales_and_blends_only_boundaries_otherwise() {
        let exact_2x = build_axis_table(LOGICAL_HEIGHT, LOGICAL_HEIGHT * 2);
        assert!(exact_2x.iter().all(|tap| tap.w1 == 0));

        let exact_3x = build_axis_table(LOGICAL_WIDTH, LOGICAL_WIDTH * 3);
        assert!(exact_3x.iter().all(|tap| tap.w1 == 0));

        let frac = build_axis_table(LOGICAL_HEIGHT, 960);
        let sharp_count = frac.iter().filter(|tap| tap.w1 == 0).count();
        let blend_count = frac.iter().filter(|tap| tap.w1 > 0).count();
        assert!(sharp_count > blend_count);
        assert!(blend_count > 0);
    }

    #[test]
    fn normal_wall_linear_light_scaling_has_minimal_tile_banding_at_4_3() {
        // Fill screen with 0xB2 Normal Wall (dense 1px checkerboard) and verify
        // tile-to-tile physical light stays uniform in both 960p and 1080p 4:3,
        // both with scanlines Off and Strong.
        let mut screen = GuiScreen::new();
        for y in 0..SCREEN_HEIGHT as u16 {
            for x in 0..SCREEN_WIDTH as u16 {
                screen.set_cell(
                    x,
                    y,
                    GuiCell {
                        glyph: 0xB2,
                        fg: (0, 170, 170),
                        bg: (0, 0, 0),
                        blink: false,
                    },
                );
            }
        }

        let to_lin = srgb_to_linear_lut();
        let mut renderer = SoftwareRenderer::new();
        renderer.rasterize(&screen, true);

        for (w, h) in [(1280u32, 960u32), (1440u32, 1080u32)] {
            for scanlines in [Scanlines::Off, Scanlines::Strong] {
                let mut dst = vec![0u32; (w * h) as usize];
                renderer.present_with_aspect(&mut dst, w, h, scanlines, AspectMode::Crt4x3);

                let mut tile_lights = Vec::with_capacity(SCREEN_HEIGHT);
                for tile_row in 0..SCREEN_HEIGHT {
                    let y0 = (tile_row * h as usize) / SCREEN_HEIGHT;
                    let y1 = ((tile_row + 1) * h as usize) / SCREEN_HEIGHT;
                    let mut sum = 0u64;
                    let mut count = 0u64;
                    for y in y0..y1 {
                        for x in 100..200 {
                            let g = ((dst[y * w as usize + x] >> 8) & 0xFF) as usize;
                            sum += u64::from(to_lin[g]);
                            count += 1;
                        }
                    }
                    tile_lights.push(sum as f64 / count as f64);
                }
                let min_l = tile_lights.iter().copied().fold(f64::INFINITY, f64::min);
                let max_l = tile_lights.iter().copied().fold(0.0, f64::max);
                let mean_l = tile_lights.iter().sum::<f64>() / tile_lights.len() as f64;
                let spread_pct = (max_l - min_l) / mean_l * 100.0;
                assert!(
                    spread_pct < 6.0,
                    "excessive wall banding at {w}x{h} ({scanlines:?}): {spread_pct:.2}%"
                );
            }
        }
    }

    #[test]
    fn rasterize_draws_solid_block_and_cursor() {
        let mut screen = GuiScreen::new();
        screen.set_cell(
            0,
            0,
            GuiCell {
                glyph: 0xDB,
                fg: (255, 85, 85),
                bg: (0, 0, 170),
                blink: false,
            },
        );
        screen.set_cell(
            1,
            0,
            GuiCell {
                glyph: b' ',
                fg: (255, 255, 255),
                bg: (0, 0, 170),
                blink: false,
            },
        );
        screen.set_cursor(Some((1, 0)));

        let mut renderer = SoftwareRenderer::new();
        renderer.rasterize(&screen, true);
        let pixels = renderer.logical_pixels();

        assert_eq!(pixels[0], pack_rgb(255, 85, 85));
        assert_eq!(pixels[13 * LOGICAL_WIDTH + 7], pack_rgb(255, 85, 85));
        assert_eq!(pixels[8], pack_rgb(0, 0, 170));
        assert_eq!(pixels[11 * LOGICAL_WIDTH + 8], pack_rgb(255, 255, 255));
    }

    #[test]
    fn scanlines_off_light_and_strong_produce_distinct_contrast() {
        let mut screen = GuiScreen::new();
        for y in 0..SCREEN_HEIGHT as u16 {
            for x in 0..SCREEN_WIDTH as u16 {
                screen.set_cell(
                    x,
                    y,
                    GuiCell {
                        glyph: 0xDB,
                        fg: (200, 200, 200),
                        bg: (0, 0, 0),
                        blink: false,
                    },
                );
            }
        }

        let w = 934u32;
        let h = 700u32; // exact 2x vertical scale of 350 logical EGA rows
        let mut renderer = SoftwareRenderer::new();
        renderer.rasterize(&screen, true);

        let mut buf_off = vec![0u32; (w * h) as usize];
        let mut buf_light = vec![0u32; (w * h) as usize];
        let mut buf_strong = vec![0u32; (w * h) as usize];

        renderer.present(&mut buf_off, w, h, Scanlines::Off);
        renderer.present(&mut buf_light, w, h, Scanlines::Light);
        renderer.present(&mut buf_strong, w, h, Scanlines::Strong);

        let vp = fit_viewport(w, h);
        let sample = |buf: &[u32], row: u32| -> u8 {
            let px = buf[(row * w + vp.x + 10) as usize];
            (px & 0xFF) as u8
        };

        assert_eq!(sample(&buf_off, 0), 200);
        assert_eq!(sample(&buf_off, 1), 200);

        let light_lit = sample(&buf_light, 0);
        let light_gap = sample(&buf_light, 1);
        assert!(light_lit > light_gap);

        let strong_lit = sample(&buf_strong, 0);
        let strong_gap = sample(&buf_strong, 1);
        assert!(strong_lit > strong_gap);
        assert!(strong_gap < light_gap);
    }

    #[test]
    fn present_clears_pillarbox_margins_to_black() {
        let mut screen = GuiScreen::new();
        screen.set_cell(
            0,
            0,
            GuiCell {
                glyph: 0xDB,
                fg: (255, 255, 255),
                bg: (255, 255, 255),
                blink: false,
            },
        );
        let mut renderer = SoftwareRenderer::new();
        renderer.rasterize(&screen, true);

        let w = 1600u32;
        let h = 900u32;
        let mut dst = vec![0x00FF00FF; (w * h) as usize];
        renderer.present(&mut dst, w, h, Scanlines::Off);

        // 16:9 -> 1200x900 viewport centered at x=200.
        assert_eq!(dst[0], 0);
        assert_eq!(dst[199], 0);
        assert_eq!(dst[200], pack_rgb(255, 255, 255));
        assert_eq!(dst[1400], 0);
    }
}
