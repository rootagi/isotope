//! Searchable Keyboard Shortcuts & Command Cheatsheet Modal.
//!
//! Adapted from `xai-org/grok-build` (`xai-grok-pager/src/views/shortcuts_help.rs`,
//! Copyright 2023-2026 SpaceXAI, Apache-2.0) and modified for ISOTOPE.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use crate::ui::app::AppState;
use crate::ui::widgets::modal_window::{render_modal_window, ModalHitAreas};
use crate::ui::widgets::scrollbar::render_scrollbar_styled;

struct HelpItem {
    section: &'static str,
    key: &'static str,
    desc: &'static str,
}

