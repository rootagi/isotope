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

