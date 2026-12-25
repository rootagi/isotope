// Adapted from grok-build (https://github.com/xai-org/grok-build) under Apache-2.0.
// Modifications: supersampled 2×4 HD Braille logo rasterizer (4× sharper than half-blocks),
// plus TrueColor Half-Block rasterizer for in-RAM Vault photos and Kitty Graphics encoding.

//! Crisp terminal image & logo rendering for ISOTOPE v0.1.0.
//!
//! - **ISOTOPE Orbital Logo**: Uses a supersampled `2×4` Unicode Braille dot matrix
//!   (`U+2800..U+28FF`) resampled from the official `1024×1024` `logo.png` via `Lanczos3` —
//!   providing **4× the spatial resolution** of half-blocks (`▀`) with razor-sharp curved
//!   orbital edges and smooth diagonal metallic sheen in every terminal.
//! - **In-RAM Vault Image Previews**: Uses TrueColor `24-bit` Unicode half-blocks (`▀`)
//!   decoded strictly from zeroized RAM buffers.

use std::sync::{Mutex, OnceLock};

use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, Rgba};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};

use super::color::blend_color;
use super::terminal::{GraphicsMode, GraphicsProtocol, TerminalCaps};
use super::theme::Theme;

/// Embedded official ISOTOPE orbital atom logo PNG (1024×1024).
pub const EMBEDDED_LOGO_PNG: &[u8] = include_bytes!("../../assets/logo.png");

static DECODED_LOGO: OnceLock<Option<DynamicImage>> = OnceLock::new();

/// Access the once-decoded embedded ISOTOPE logo image.
pub fn logo_image() -> Option<&'static DynamicImage> {
    DECODED_LOGO
        .get_or_init(|| image::load_from_memory(EMBEDDED_LOGO_PNG).ok())
        .as_ref()
}

/// Supersampled `2×4` Braille raster cell: exact Unicode Braille glyph + average brightness `[0..1]`.
#[derive(Debug, Clone, Copy)]
pub struct BrailleCell {
    pub ch: char,
    pub intensity: f32,
}

/// High-resolution `2×4` Braille rasterization of a monochrome/logo artwork.
#[derive(Debug, Clone)]
pub struct HdBrailleImage {
    pub cols: u16,
    pub rows: u16,
    pub cells: Vec<BrailleCell>,
}

impl HdBrailleImage {
    /// Rasterize `img` into a crisp `2×4` Braille dot grid fitting inside `max_cols × max_rows`.
    /// Tightly crops black borders around the orbital artwork first so the logo fills its frame!
    pub fn from_dynamic_image(img: &DynamicImage, max_cols: u16, max_rows: u16) -> Option<Self> {
        if max_cols < 4 || max_rows < 2 {
            return None;
        }
        let rgba_src = img.to_rgba8();
        let (sw, sh) = rgba_src.dimensions();
        if sw == 0 || sh == 0 {
            return None;
        }

        // Auto-trim empty black margins around the white orbital artwork so it looks bold & crisp
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (sw, sh, 0u32, 0u32);
        for y in 0..sh {
            for x in 0..sw {
                let p = rgba_src.get_pixel(x, y).0;
                if pixel_luma(p) > 0.15 {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
        let cropped = if max_x > min_x && max_y > min_y {
            let pad = ((max_x - min_x) / 24).max(4);
            let cx = min_x.saturating_sub(pad);
            let cy = min_y.saturating_sub(pad);
            let cw = (max_x - cx + 1 + pad).min(sw - cx);
            let ch = (max_y - cy + 1 + pad).min(sh - cy);
            img.crop_imm(cx, cy, cw, ch)
        } else {
            img.clone()
        };

        let (cw, ch) = cropped.dimensions();
        // Terminal cells have ~1:2 width:height aspect ratio, and Braille packs 2×4 dots per cell,
        // meaning the dot grid itself has 1:1 physical aspect ratio!
        let max_dot_w = (max_cols as u32) * 2;
        let max_dot_h = (max_rows as u32) * 4;
        let scale = (max_dot_w as f64 / cw as f64).min(max_dot_h as f64 / ch as f64);

        let cols = (((cw as f64 * scale) / 2.0).round() as u32).clamp(4, max_cols as u32) as u16;
        let rows = (((ch as f64 * scale) / 4.0).round() as u32).clamp(2, max_rows as u32) as u16;

        let dot_w = (cols as u32) * 2;
        let dot_h = (rows as u32) * 4;
        let resized = cropped
            .resize_exact(dot_w, dot_h, FilterType::Lanczos3)
            .to_rgba8();

        // Standard Braille bit positions for (dx, dy) in 2×4 cell:
        // (0,0)=0x01, (0,1)=0x02, (0,2)=0x04, (0,3)=0x40
        // (1,0)=0x08, (1,1)=0x10, (1,2)=0x20, (1,3)=0x80
        const DOT_BITS: [[u8; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];
        const THRESHOLD: f32 = 0.24;

        let mut cells = Vec::with_capacity((cols as usize) * (rows as usize));
        for row in 0..rows {
            for col in 0..cols {
                let mut bits: u8 = 0;
                let mut lum_sum: f32 = 0.0;
                let mut lit_count: u32 = 0;
                for dy in 0..4u32 {
                    for dx in 0..2u32 {
                        let px = *resized.get_pixel((col as u32) * 2 + dx, (row as u32) * 4 + dy);
                        let l = pixel_luma(px.0);
                        if l >= THRESHOLD {
                            bits |= DOT_BITS[dy as usize][dx as usize];
                            lum_sum += l;
                            lit_count += 1;
                        }
                    }
                }
                let ch = char::from_u32(0x2800 + bits as u32).unwrap_or(' ');
                let intensity = if lit_count > 0 {
                    (lum_sum / lit_count as f32).clamp(0.35, 1.0)
                } else {
                    0.0
                };
                cells.push(BrailleCell { ch, intensity });
            }
        }

        Some(Self { cols, rows, cells })
    }

    /// Render razor-sharp HD Braille logo centered in `area` with smooth diagonal shimmer.
    pub fn render_shimmer(&self, area: Rect, buf: &mut Buffer, theme: &Theme, shimmer_secs: f32) {
        let x0 = area.x + area.width.saturating_sub(self.cols) / 2;
        let y0 = area.y + area.height.saturating_sub(self.rows) / 2;
        let cols_f = self.cols.max(1) as f32;
        let rows_f = self.rows.max(1) as f32;

        // Smooth Grok-Build raised-cosine diagonal sheen
        const CYCLE: f32 = 4.2;
        const BAND: f32 = 0.36;
        let p = (shimmer_secs % CYCLE) / CYCLE;
        let sweep = (p / 0.38).min(1.0);
        let band_pos = -BAND + sweep * (1.0 + 2.0 * BAND);
        let breathe = 0.08 * (0.5 - 0.5 * (std::f32::consts::TAU * shimmer_secs / 5.0).cos());

        for row in 0..self.rows {
            let y = y0 + row;
            if y >= area.bottom() {
                break;
            }
            for col in 0..self.cols {
                let x = x0 + col;
                if x >= area.right() {
                    break;
                }
                let cell_data = self.cells[(row as usize) * (self.cols as usize) + (col as usize)];
                if cell_data.ch == '\u{2800}' {
                    continue;
                }
                let diag = (col as f32 + (rows_f - 1.0 - row as f32)) / (cols_f + rows_f);
                let d = (diag - band_pos).abs();
                let sheen = if d < BAND {
                    0.5 * (1.0 + (std::f32::consts::PI * d / BAND).cos())
                } else {
                    0.0
                };
                let t = (0.30 * cell_data.intensity + breathe + 0.62 * sheen).clamp(0.0, 1.0);
                let base = blend_color(theme.gray, theme.accent_self, 0.35).unwrap_or(theme.gray);
                let fg = blend_color(base, theme.text_primary, t).unwrap_or(theme.text_primary);
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.set_char(cell_data.ch)
                        .set_style(Style::default().fg(fg));
                }
            }
        }
    }
}

/// Cached HD Braille logo lookup keyed by `(max_cols, max_rows)` so 120Hz frames do zero resizing.
pub fn cached_hd_braille_logo(max_cols: u16, max_rows: u16) -> Option<HdBrailleImage> {
    static CACHE: OnceLock<Mutex<Option<((u16, u16), HdBrailleImage)>>> = OnceLock::new();
    let img = logo_image()?;
    let lock = CACHE.get_or_init(|| Mutex::new(None));
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let key = (max_cols, max_rows);
    if let Some((k, ref existing)) = *guard {
        if k == key {
            return Some(existing.clone());
        }
    }
    let built = HdBrailleImage::from_dynamic_image(img, max_cols, max_rows)?;
    *guard = Some((key, built.clone()));
    Some(built)
}

/// Pre-rasterized grid of `(top_rgba, bottom_rgba)` pixel pairs for full-color Vault image previews.
#[derive(Debug, Clone)]
pub struct HalfBlockImage {
    pub cols: u16,
    pub rows: u16,
    pub cells: Vec<([u8; 4], [u8; 4])>,
}

impl HalfBlockImage {
    pub fn from_dynamic_image(img: &DynamicImage, max_cols: u16, max_rows: u16) -> Option<Self> {
        if max_cols < 2 || max_rows < 1 {
            return None;
        }
        let (iw, ih) = img.dimensions();
        if iw == 0 || ih == 0 {
            return None;
        }

        let target_px_w = max_cols as f64;
        let target_px_h = (max_rows as f64) * 2.0;
        let scale = (target_px_w / iw as f64).min(target_px_h / ih as f64);

        let px_w = ((iw as f64 * scale).round() as u32)
            .max(2)
            .min(max_cols as u32);
        let px_h = ((ih as f64 * scale).round() as u32)
            .max(2)
            .min((max_rows as u32) * 2);
        let px_h_even = if px_h % 2 == 1 {
            (px_h + 1).min((max_rows as u32) * 2)
        } else {
            px_h
        };

        let resized = img
            .resize_exact(px_w, px_h_even, FilterType::Lanczos3)
            .to_rgba8();
        let cols = px_w as u16;
        let rows = (px_h_even / 2) as u16;
        let mut cells = Vec::with_capacity((cols as usize) * (rows as usize));

        for row in 0..rows {
            let y_top = (row as u32) * 2;
            let y_bot = y_top + 1;
            for col in 0..cols {
                let top: Rgba<u8> = *resized.get_pixel(col as u32, y_top);
                let bot: Rgba<u8> = *resized.get_pixel(col as u32, y_bot);
                cells.push((top.0, bot.0));
            }
        }

        Some(Self { cols, rows, cells })
    }

    /// Decode and rasterize raw image bytes directly from RAM (never touches disk).
    pub fn from_bytes(bytes: &[u8], max_cols: u16, max_rows: u16) -> Option<Self> {
        let img = image::load_from_memory(bytes).ok()?;
        Self::from_dynamic_image(&img, max_cols, max_rows)
    }

    /// Render a full-color image (e.g. decrypted Vault photo) centered inside `area`.
    pub fn render_centered(&self, area: Rect, buf: &mut Buffer, bg: Color) {
        let x0 = area.x + area.width.saturating_sub(self.cols) / 2;
        let y0 = area.y + area.height.saturating_sub(self.rows) / 2;
        for row in 0..self.rows {
            let y = y0 + row;
            if y >= area.bottom() {
                break;
            }
            for col in 0..self.cols {
                let x = x0 + col;
                if x >= area.right() {
                    break;
                }
                let (top, bot) = self.cells[(row as usize) * (self.cols as usize) + (col as usize)];
                let fg = composite_over_bg(top, bg);
                let bg_px = composite_over_bg(bot, bg);
                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.set_char('▀')
                        .set_style(Style::default().fg(fg).bg(bg_px));
                }
            }
        }
    }

    pub fn render_tinted_logo(
        &self,
        area: Rect,
        buf: &mut Buffer,
        theme: &Theme,
        surface_bg: Color,
        shimmer_phase: f32,
    ) {
        let x0 = area.x + area.width.saturating_sub(self.cols) / 2;
        let y0 = area.y + area.height.saturating_sub(self.rows) / 2;

        for row in 0..self.rows {
            let y = y0 + row;
            if y >= area.bottom() {
                break;
            }
            for col in 0..self.cols {
                let x = x0 + col;
                if x >= area.right() {
                    break;
                }
                let (top, bot) = self.cells[(row as usize) * (self.cols as usize) + (col as usize)];
                let top_lum = pixel_luma(top);
                let bot_lum = pixel_luma(bot);
                if top_lum < 0.08 && bot_lum < 0.08 {
                    continue;
                }

                let diag = (col as f32 / self.cols.max(1) as f32) * 0.7
                    + (row as f32 / self.rows.max(1) as f32) * 0.3;
                let wave = ((diag - shimmer_phase).abs() * 6.0).min(1.0);
                let glow = 1.0 - wave;
                let tint = blend_color(theme.accent_self, theme.text_primary, 0.35 + 0.55 * glow)
                    .unwrap_or(theme.text_primary);

                let fg = if top_lum < 0.08 {
                    surface_bg
                } else {
                    blend_color(surface_bg, tint, top_lum).unwrap_or(tint)
                };
                let bg_px = if bot_lum < 0.08 {
                    surface_bg
                } else {
                    blend_color(surface_bg, tint, bot_lum).unwrap_or(tint)
                };

                if let Some(cell) = buf.cell_mut((x, y)) {
                    cell.set_char('▀')
                        .set_style(Style::default().fg(fg).bg(bg_px));
                }
            }
        }
    }
}

/// Encode a PNG byte slice into Kitty Graphics APC escape chunks (`a=T,f=100`).
pub fn encode_kitty_png(png_bytes: &[u8], cols: u16, rows: u16) -> String {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD.encode(png_bytes);
    let mut out = String::with_capacity(b64.len() + 128);
    let chunks: Vec<&[u8]> = b64.as_bytes().chunks(4096).collect();
    for (idx, chunk) in chunks.iter().enumerate() {
        let more = usize::from(idx + 1 < chunks.len());
        let payload = std::str::from_utf8(chunk).unwrap_or("");
        if idx == 0 {
            out.push_str(&format!(
                "\x1b_Ga=T,f=100,c={cols},r={rows},m={more};{payload}\x1b\\"
            ));
        } else {
            out.push_str(&format!("\x1b_Gm={more};{payload}\x1b\\"));
        }
    }
    out
}

pub fn use_native_pixel_graphics(caps: &TerminalCaps, mode: GraphicsMode) -> bool {
    !matches!(caps.resolve_graphics(mode), GraphicsProtocol::Braille)
}

fn pixel_luma(rgba: [u8; 4]) -> f32 {
    let a = rgba[3] as f32 / 255.0;
    let l = (0.299 * rgba[0] as f32 + 0.587 * rgba[1] as f32 + 0.114 * rgba[2] as f32) / 255.0;
    (l * a).clamp(0.0, 1.0)
}

fn composite_over_bg(rgba: [u8; 4], bg: Color) -> Color {
    let alpha = rgba[3] as f32 / 255.0;
    let fg = Color::Rgb(rgba[0], rgba[1], rgba[2]);
    if alpha >= 0.99 {
        fg
    } else {
        blend_color(bg, fg, alpha).unwrap_or(fg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_logo_decodes_and_rasterizes() {
        let img = logo_image().expect("embedded logo.png must decode");
        let hb = HalfBlockImage::from_dynamic_image(img, 32, 16).expect("rasterize halfblock");
        assert!(hb.cols >= 8 && hb.cols <= 32);
        assert!(hb.rows >= 4 && hb.rows <= 16);
        assert_eq!(hb.cells.len(), (hb.cols as usize) * (hb.rows as usize));

        let br = HdBrailleImage::from_dynamic_image(img, 32, 14).expect("rasterize HD braille");
        assert!(br.cols >= 12 && br.rows >= 6);
        assert!(br.cells.iter().any(|c| c.ch != '\u{2800}'));
    }

    #[test]
    fn kitty_encoder_chunks_cleanly() {
        let apc = encode_kitty_png(b"fake-png-data", 20, 10);
        assert!(apc.starts_with("\x1b_Ga=T,f=100,c=20,r=10,m=0;"));
        assert!(apc.ends_with("\x1b\\"));
    }
}
