//! Multiline Grok-Build-style prompt composer with rounded borders, history,
//! full cursor navigation, paste support, and bottom info/typing chrome.
//!
//! Adapted from `xai-org/grok-build` (`xai-grok-pager/src/views/prompt_widget/`,
//! Copyright 2023-2026 SpaceXAI, Apache-2.0) and modified for ISOTOPE.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use ratatui::widgets::{Block, BorderType, Borders, Widget};
use unicode_width::UnicodeWidthStr;

use crate::ui::app::ComposerChipHits;
use crate::ui::color::recede_area;
use crate::ui::glyphs;
use crate::ui::theme::Theme;

const MAX_HISTORY: usize = 200;
const MAX_VISIBLE_LINES: usize = 6;

#[derive(Debug, Clone)]
pub struct Composer {
    lines: Vec<String>,
    /// Line index (`0..lines.len()`)
    row: usize,
    /// Character (char) column index within `lines[row]`
    col: usize,
    history: Vec<String>,
    history_idx: Option<usize>,
    draft_backup: String,
    scroll_row: usize,
}

impl Default for Composer {
    fn default() -> Self {
        Self::new()
    }
}

