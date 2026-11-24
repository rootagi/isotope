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

