//! In-RAM Encrypted Vault File Previewer (Markdown/Code, Hex Dump, Unified Diff, HD Image)
//! AND Out-of-Band Safety Number / QR Peer Verification Modal.
//!
//! Zero-Disk Guarantee: decrypted Vault buffers live strictly in zeroized RAM and are never
//! written to `/tmp` or OS caches during preview.

use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Widget, Wrap};
use similar::{ChangeTag, TextDiff};
use zeroize::Zeroize;

use isotope_crypto::{SafetyNumber, TrustState};

use crate::ui::graphics::HalfBlockImage;
use crate::ui::theme::Theme;
use crate::ui::widgets::modal_window::{render_modal_window, ModalHitAreas};
use crate::ui::wizards::server_tui::ServerWizardState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultPreviewMode {
    TextCode,
    HexDump,
    Image,
    Diff,
}

impl VaultPreviewMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::TextCode => "Text / Code",
            Self::HexDump => "Hex Dump",
            Self::Image => "Native Image",
            Self::Diff => "Unified Diff",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::TextCode => Self::HexDump,
            Self::HexDump => Self::Image,
            Self::Image => Self::TextCode,
            Self::Diff => Self::TextCode,
        }
    }
}

/// Decrypted in-RAM preview payload (auto-zeroized on Drop!).
pub struct VaultPreviewState {
    pub filename: String,
    pub bytes: Vec<u8>,
    pub compare_name: Option<String>,
    pub compare_bytes: Option<Vec<u8>>,
    pub mode: VaultPreviewMode,
    pub scroll: u16,
}

impl Drop for VaultPreviewState {
    fn drop(&mut self) {
        self.bytes.zeroize();
        if let Some(ref mut b) = self.compare_bytes {
            b.zeroize();
        }
    }
}

impl VaultPreviewState {
    pub fn new(filename: String, bytes: Vec<u8>) -> Self {
        let lower = filename.to_ascii_lowercase();
        let mode = if lower.ends_with(".png")
            || lower.ends_with(".jpg")
            || lower.ends_with(".jpeg")
            || lower.ends_with(".webp")
            || lower.ends_with(".gif")
        {
            VaultPreviewMode::Image
        } else if std::str::from_utf8(&bytes).is_ok() {
            VaultPreviewMode::TextCode
        } else {
            VaultPreviewMode::HexDump
        };
        Self {
            filename,
            bytes,
            compare_name: None,
            compare_bytes: None,
            mode,
            scroll: 0,
        }
    }

    pub fn format_hex_lines(&self, max_bytes: usize) -> Vec<Line<'static>> {
        self.format_hex_lines_for_width(max_bytes, 80)
    }

    pub fn format_hex_lines_for_width(&self, max_bytes: usize, width: u16) -> Vec<Line<'static>> {
        let bytes_per_row = if width < 78 { 8usize } else { 16usize };
        let hex_pad = bytes_per_row * 3;
        let slice = &self.bytes[..self.bytes.len().min(max_bytes)];
        slice
            .chunks(bytes_per_row)
            .enumerate()
            .map(|(row, chunk)| {
                let offset = row * bytes_per_row;
                let hex_part: String = chunk
                    .iter()
                    .map(|b| format!("{b:02x} "))
                    .collect();
                let ascii_part: String = chunk
                    .iter()
                    .map(|&b| if (0x20..=0x7e).contains(&b) { b as char } else { '.' })
                    .collect();
                Line::from(format!("{offset:08x}  {hex_part:<hex_pad$}  |{ascii_part}|"))
            })
            .collect()
    }
}

