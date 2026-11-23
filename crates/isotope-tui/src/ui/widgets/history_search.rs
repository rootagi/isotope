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

impl HistorySearchState {
    pub fn open(items: Vec<HistoryItem>) -> Self {
        Self {
            query: String::new(),
            selected: 0,
            items,
        }
    }

    pub fn matches(&self) -> Vec<&HistoryItem> {
        let q = self.query.trim();
        if q.is_empty() {
            return self.items.iter().rev().take(40).collect();
        }
        let matcher = SkimMatcherV2::default();
        let mut scored: Vec<(i64, &HistoryItem)> = self
            .items
            .iter()
            .filter_map(|it| {
                let hay = format!("{} {}", it.source, it.text);
                matcher.fuzzy_match(&hay, q).map(|s| (s, it))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0));
        scored.into_iter().take(40).map(|(_, it)| it).collect()
    }

    pub fn move_up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    pub fn move_down(&mut self) {
        let len = self.matches().len();
        if len > 0 {
            self.selected = (self.selected + 1).min(len - 1);
        }
    }

    pub fn selected_item(&self) -> Option<HistoryItem> {
        self.matches().get(self.selected).copied().cloned()
    }
}

