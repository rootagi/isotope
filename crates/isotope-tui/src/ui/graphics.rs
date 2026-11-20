// Adapted from grok-build (https://github.com/xai-org/grok-build) under Apache-2.0.
// Modifications: supersampled 2×4 HD Braille logo rasterizer (4× sharper than half-blocks),
// plus TrueColor Half-Block rasterizer for in-RAM Vault photos and Kitty Graphics encoding.

//! Crisp terminal image & logo rendering for ISOTOPE v6.0.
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

