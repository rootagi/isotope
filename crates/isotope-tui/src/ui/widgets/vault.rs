//! Split-Pane Vault Studio (`2 VAULT`):
//! Left pane (38%) provides an inline-filterable encrypted file browser & action strip;
//! Right pane (62%) renders a live Zero-Disk in-RAM Code/Markdown, Hex Dump, or Native
//! Half-Block Image preview that updates automatically as you navigate `↑`/`↓`.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;

use crate::ui::app::AppState;
use crate::ui::glyphs;
use crate::ui::widgets::slash_dropdown::truncate_width;
use crate::ui::widgets::toast::render_toast;
use crate::ui::widgets::vault_preview::render_vault_preview_body;

pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

