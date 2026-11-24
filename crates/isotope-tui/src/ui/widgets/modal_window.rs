//! Unified Grok-Build-style modal window chrome with dimmed backdrop, bold inlaid
//! title, clickable `[✗]` close button, and centered footer shortcuts.
//!
//! Adapted from `xai-org/grok-build` (`xai-grok-pager/src/views/modal_window.rs`,
//! Copyright 2023-2026 SpaceXAI, Apache-2.0) and modified for ISOTOPE.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Widget};
use unicode_width::UnicodeWidthStr;

use crate::ui::color::dim_area;
use crate::ui::glyphs;
use crate::ui::theme::Theme;

#[derive(Debug, Clone, Default)]
pub struct ModalHitAreas {
    pub popup_rect: Option<Rect>,
    pub close_rect: Option<Rect>,
}

impl ModalHitAreas {
    pub fn clicked_outside(&self, col: u16, row: u16) -> bool {
        self.popup_rect
            .is_some_and(|r| col < r.x || col >= r.right() || row < r.y || row >= r.bottom())
    }

    pub fn clicked_close(&self, col: u16, row: u16) -> bool {
        self.close_rect
            .is_some_and(|r| col >= r.x && col < r.right() && row >= r.y && row < r.bottom())
    }
}

pub struct ModalFrame {
    pub content: Rect,
    pub hits: ModalHitAreas,
}

