//! Interactive Settings & Options modal adapted from `xai-org/grok-build`.
//!
//! Adapted from `xai-org/grok-build` (`xai-grok-pager/src/views/settings_modal/`,
//! Copyright 2023-2026 SpaceXAI, Apache-2.0) and modified for ISOTOPE v6.1.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use crate::ui::app::{AppState, SidebarMode};
use crate::ui::glyphs;
use crate::ui::widgets::modal_window::{render_modal_window, ModalHitAreas};
use crate::ui::widgets::scrollbar::render_scrollbar_styled;

pub const SETTINGS_COUNT: usize = 13;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingRow {
    Theme,
    TextReveal,
    Sidebar,
    CompactMode,
    Timestamps,
    LogoRendering,
    AutoCopySelect,
    TranscriptLogging,
    RenderHud,
    PanicConfirm,
    CoverTraffic,
    DeadManTimeout,
    MouseCapture,
}

