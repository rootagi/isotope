// Adapted from grok-build (https://github.com/xai-org/grok-build) under Apache-2.0.
// Modifications: Ctrl+R fuzzy search across decrypted messages, transcripts & sent commands.

//! Interactive `Ctrl+R` Fuzzy History & Message Search overlay.

use fuzzy_matcher::skim::SkimMatcherV2;
use fuzzy_matcher::FuzzyMatcher;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Widget};

use crate::ui::theme::Theme;
use crate::ui::widgets::modal_window::{render_modal_window, ModalHitAreas};

#[derive(Debug, Clone)]
pub struct HistoryItem {
    pub timestamp: String,
    pub source: String, // "@alice", "CMD", "#ops"
    pub text: String,
    pub message_index: Option<usize>,
}

#[derive(Debug, Default)]
pub struct HistorySearchState {
    pub query: String,
    pub selected: usize,
    pub items: Vec<HistoryItem>,
}

