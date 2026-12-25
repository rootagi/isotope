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
                let hex_part: String = chunk.iter().map(|b| format!("{b:02x} ")).collect();
                let ascii_part: String = chunk
                    .iter()
                    .map(|&b| {
                        if (0x20..=0x7e).contains(&b) {
                            b as char
                        } else {
                            '.'
                        }
                    })
                    .collect();
                Line::from(format!(
                    "{offset:08x}  {hex_part:<hex_pad$}  |{ascii_part}|"
                ))
            })
            .collect()
    }
}

/// Render the decrypted in-RAM preview content (`TextCode`, `HexDump`, `Image`, or `Diff`)
/// directly into any target `Rect` (shared by Split-Pane Vault Studio and full-screen modal).
pub fn render_vault_preview_body(
    preview: &VaultPreviewState,
    area: Rect,
    buf: &mut Buffer,
    theme: &Theme,
) {
    if area.width < 4 || area.height == 0 {
        return;
    }
    match preview.mode {
        VaultPreviewMode::Image => {
            if let Some(hb) = HalfBlockImage::from_bytes(&preview.bytes, area.width, area.height) {
                hb.render_centered(area, buf, theme.bg_dark);
            } else {
                Paragraph::new("Not a decodable image (press m to switch to Hex Dump)")
                    .alignment(Alignment::Center)
                    .style(Style::default().fg(theme.accent_warning))
                    .render(area, buf);
            }
        }
        VaultPreviewMode::HexDump => {
            let lines = preview.format_hex_lines_for_width(8192, area.width);
            Paragraph::new(lines)
                .style(Style::default().fg(theme.text_secondary))
                .scroll((preview.scroll, 0))
                .render(area, buf);
        }
        VaultPreviewMode::Diff => {
            let left = String::from_utf8_lossy(&preview.bytes);
            let right = preview
                .compare_bytes
                .as_deref()
                .map(String::from_utf8_lossy)
                .unwrap_or_default();
            let diff = TextDiff::from_lines(left.as_ref(), right.as_ref());
            let mut lines = Vec::new();
            for change in diff.iter_all_changes() {
                let (sign, col) = match change.tag() {
                    ChangeTag::Delete => ("-", theme.accent_error),
                    ChangeTag::Insert => ("+", theme.accent_success),
                    ChangeTag::Equal => (" ", theme.text_secondary),
                };
                lines.push(Line::from(Span::styled(
                    format!("{sign}{}", change.value().trim_end_matches('\n')),
                    Style::default().fg(col),
                )));
            }
            Paragraph::new(lines)
                .scroll((preview.scroll, 0))
                .render(area, buf);
        }
        VaultPreviewMode::TextCode => {
            let text = String::from_utf8_lossy(&preview.bytes);
            let ext = preview.filename.rsplit('.').next().unwrap_or("");
            let wrapped = if ext.eq_ignore_ascii_case("md") {
                text.to_string()
            } else if !ext.is_empty() && ext.len() <= 8 && !ext.eq_ignore_ascii_case("enc") {
                format!("```{ext}\n{text}\n```")
            } else {
                text.to_string()
            };
            let syntect = isotope_markdown::Syntect::default_dark();
            let (rendered, _) = isotope_markdown::render_markdown_ratatui_full(
                &wrapped,
                theme.to_markdown_style(),
                true,
                Some(syntect),
            );
            Paragraph::new(rendered.lines)
                .scroll((preview.scroll, 0))
                .wrap(Wrap { trim: false })
                .render(area, buf);
        }
    }
}

pub fn render_vault_preview_modal(
    preview: &VaultPreviewState,
    area: Rect,
    buf: &mut Buffer,
    theme: &Theme,
) -> ModalHitAreas {
    let title = format!(
        "In-RAM Vault Preview · {} [{}] ({} B · Zeroized on close)",
        preview.filename,
        preview.mode.label(),
        preview.bytes.len()
    );
    let Some(frame) = render_modal_window(
        buf,
        area,
        &title,
        &[("M", "cycle view"), ("↑↓", "scroll"), ("Esc", "close")],
        86,
        84,
        theme,
    ) else {
        return ModalHitAreas::default();
    };
    render_vault_preview_body(preview, frame.content, buf, theme);
    frame.hits
}

/// Out-of-Band Peer Safety Number & QR Verification Modal (`/verify @peer`).
pub struct SafetyVerifyModalState {
    pub peer_handle: String,
    pub peer_fp: String,
    pub safety: SafetyNumber,
    pub trust_state: TrustState,
}

pub fn render_safety_verify_modal(
    state: &SafetyVerifyModalState,
    area: Rect,
    buf: &mut Buffer,
    theme: &Theme,
) -> ModalHitAreas {
    let title = format!("Safety Number Verification · @{}", state.peer_handle);
    let Some(frame) = render_modal_window(
        buf,
        area,
        &title,
        &[("V/Enter", "mark verified"), ("Esc", "close")],
        86,
        86,
        theme,
    ) else {
        return ModalHitAreas::default();
    };
    let inner = frame.content;
    let hit = frame.hits;

    let qr_payload = state.safety.qr_payload(&state.peer_handle);
    let raw_qr = ServerWizardState::render_qr_lines(&qr_payload);
    let qr_w = raw_qr.iter().map(|l| l.chars().count()).max().unwrap_or(30) as u16;
    let qr_col_w = (qr_w + 2).min(inner.width.saturating_sub(32).max(20));

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(32), Constraint::Length(qr_col_w)])
        .split(inner);

    let (badge, badge_col) = match state.trust_state {
        TrustState::Verified => ("✔ VERIFIED OUT-OF-BAND", theme.accent_success),
        TrustState::TofuPinned => ("◈ TOFU PINNED (UNVERIFIED)", theme.accent_warning),
        TrustState::KeyChanged => ("⚠ KEY CHANGED — POTENTIAL MITM!", theme.accent_error),
    };

    let groups: Vec<&str> = state.safety.numeric.split_whitespace().collect();
    let row1 = groups.get(0..4).unwrap_or(&[]).join("   ");
    let row2 = groups.get(4..8).unwrap_or(&[]).join("   ");
    let row3 = groups.get(8..12).unwrap_or(&[]).join("   ");

    let left_lines = vec![
        Line::from(Span::styled(
            badge,
            Style::default().fg(badge_col).add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Visual Glyphs (Compare Voice/In-Person):",
            Style::default().fg(theme.gray),
        )),
        Line::from(Span::styled(
            format!("  {}", state.safety.visual_glyphs),
            Style::default()
                .fg(theme.accent_quantum)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled(
            "60-Digit Safety Number:",
            Style::default().fg(theme.gray),
        )),
        Line::from(Span::styled(
            format!("  {row1}"),
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            format!("  {row2}"),
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(Span::styled(
            format!("  {row3}"),
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        )),
    ];
    Paragraph::new(left_lines)
        .wrap(Wrap { trim: false })
        .render(cols[0], buf);

    let qr_lines: Vec<Line> = raw_qr
        .into_iter()
        .map(|l| Line::from(Span::styled(l, Style::default().fg(theme.text_primary))))
        .collect();
    Paragraph::new(qr_lines)
        .alignment(Alignment::Center)
        .render(cols[1], buf);

    hit
}
