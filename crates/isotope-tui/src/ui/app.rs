use chrono::{DateTime, Duration, Utc};
use ratatui::layout::Rect;
use ratatui::widgets::ListState;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Instant;
use syntect::highlighting::ThemeSet;
use syntect::parsing::SyntaxSet;

use crate::ui::smooth_text::{MessageReveal, RevealMode};
use crate::ui::terminal::presenter::FrameTelemetry;
use crate::ui::terminal::GraphicsMode;
use crate::ui::theme::{Theme, ThemeKind};
use crate::ui::widgets::composer::Composer;
use crate::ui::widgets::history_search::{HistoryItem, HistorySearchState};
use crate::ui::widgets::modal_window::ModalHitAreas;
use crate::ui::widgets::palette::{CommandPaletteState, PaletteAction, PaletteEntry};
use crate::ui::widgets::selection_box::SelectionPillHits;
use crate::ui::widgets::shortcuts_bar::PendingConfirmKind;
use crate::ui::widgets::slash_dropdown::SlashDropdownState;
use crate::ui::widgets::toast::{Toast, ToastLevel};
use crate::ui::widgets::vault_preview::{SafetyVerifyModalState, VaultPreviewState};

const MAX_MESSAGES: usize = 10_000;
const MAX_SYSTEM_LOGS: usize = 1_000;
const REPLY_WIRE_PREFIX: &str = "\x1eREPLY|";

/// Encode optional reply metadata into a backward-compatible wire payload string
/// so replies preserve which message was replied to across live hub sessions.
pub fn encode_reply_wire_content(reply: Option<&(u64, String, String)>, body: &str) -> String {
    let Some((id, sender, snippet)) = reply else {
        return body.to_string();
    };
    let clean_sender = sender.replace(['|', '\x1e', '\n', '\r'], " ");
    let clean_snip: String = snippet
        .replace(['|', '\x1e', '\n', '\r'], " ")
        .chars()
        .take(80)
        .collect();
    format!("{REPLY_WIRE_PREFIX}{id}|{clean_sender}|{clean_snip}\x1e{body}")
}

