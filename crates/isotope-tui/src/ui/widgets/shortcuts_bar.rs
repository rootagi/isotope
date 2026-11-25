//! Context-aware bottom shortcuts bar with double-press confirmation banner.
//!
//! Adapted from `xai-org/grok-build` (`xai-grok-pager/src/views/shortcuts_bar.rs`,
//! Copyright 2023-2026 SpaceXAI, Apache-2.0) and modified for ISOTOPE.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use unicode_width::UnicodeWidthStr;

use crate::ui::theme::Theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingConfirmKind {
    Quit,
    PanicNuke,
}

impl PendingConfirmKind {
    pub fn key_display(self) -> &'static str {
        match self {
            Self::Quit => "Ctrl+C",
            Self::PanicNuke => "Ctrl+X",
        }
    }

    pub fn prompt(self) -> &'static str {
        match self {
            Self::Quit => "press again to safely quit",
            Self::PanicNuke => "press again to SHRED ALL DATA & broadcast duress",
        }
    }
}

