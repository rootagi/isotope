// Adapted from grok-build (https://github.com/xai-org/grok-build) under Apache-2.0.
// Modifications: unified Ctrl+P Command Palette & Multi-Section Picker for ISOTOPE v6.0.

//! Unified `Ctrl+P` Command Palette with section headers, fuzzy ranking, and metadata columns.

use fuzzy_matcher::skim::SkimMatcherV2;
use fuzzy_matcher::FuzzyMatcher;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Widget};

use crate::ui::theme::Theme;
use crate::ui::widgets::modal_window::{render_modal_window, ModalHitAreas};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteAction {
    SwitchChannel(String),
    OpenDirectMessage(String),
    RunCommand(String),
    SetTheme(crate::ui::ThemeKind),
    OpenVaultFile(String),
    VerifyPeer(String),
    ToggleFpsHud,
    ToggleCoverTraffic,
    ToggleSidebar,
    SwitchHub,
}

#[derive(Debug, Clone)]
pub struct PaletteEntry {
    pub section: &'static str,
    pub title: String,
    pub detail: String,
    pub shortcut: String,
    pub action: PaletteAction,
}

#[derive(Debug, Default)]
pub struct CommandPaletteState {
    pub query: String,
    pub selected: usize,
    pub entries: Vec<PaletteEntry>,
}

impl CommandPaletteState {
    pub fn open(entries: Vec<PaletteEntry>) -> Self {
        Self {
            query: String::new(),
            selected: 0,
            entries,
        }
    }

    pub fn filtered(&self) -> Vec<(usize, &PaletteEntry)> {
        let q = self.query.trim();
        if q.is_empty() {
            return self.entries.iter().enumerate().collect();
        }
        let matcher = SkimMatcherV2::default();
        let mut scored: Vec<(i64, usize, &PaletteEntry)> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(idx, e)| {
                let hay = format!("{} {} {}", e.section, e.title, e.detail);
                matcher.fuzzy_match(&hay, q).map(|s| (s, idx, e))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0));
        scored.into_iter().map(|(_, i, e)| (i, e)).collect()
    }

    pub fn move_up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    pub fn move_down(&mut self) {
        let count = self.filtered().len();
        if count > 0 {
            self.selected = (self.selected + 1).min(count - 1);
        }
    }

    pub fn confirm(&self) -> Option<PaletteAction> {
        let list = self.filtered();
        list.get(self.selected).map(|(_, e)| e.action.clone())
    }
}

