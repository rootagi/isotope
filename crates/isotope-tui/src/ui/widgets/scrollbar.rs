//! Sub-cell Unicode vertical scrollbar with follow/detached dimming and click mapping.
//!
//! Adapted from `xai-org/grok-build` (`xai-grok-pager-render/src/render/scrollbar.rs`,
//! Copyright 2023-2026 SpaceXAI, Apache-2.0) and modified for ISOTOPE.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui_core::buffer::Buffer as CoreBuffer;
use ratatui_core::layout::Rect as CoreRect;
use ratatui_core::widgets::Widget as _;
use tui_scrollbar::{ScrollBar, ScrollLengths, ScrollMetrics, SUBCELL};

use crate::ui::theme::Theme;

pub const SCROLLBAR_GAP_COLS: u16 = 1;
pub const SCROLLBAR_TRACK_COLS: u16 = 1;
pub const SCROLLBAR_TOTAL_COLS: u16 = SCROLLBAR_GAP_COLS + SCROLLBAR_TRACK_COLS;

pub fn needs_scrollbar(total_lines: u16, viewport_lines: u16) -> bool {
    total_lines > viewport_lines
}

pub fn split_area_for_scrollbar(area: Rect) -> (Rect, Option<Rect>) {
    if area.width <= SCROLLBAR_TOTAL_COLS {
        return (area, None);
    }
    let content_area = Rect {
        x: area.x,
        y: area.y,
        width: area.width.saturating_sub(SCROLLBAR_TOTAL_COLS),
        height: area.height,
    };
    let scrollbar_area = Rect {
        x: area.right().saturating_sub(1),
        y: area.y,
        width: SCROLLBAR_TRACK_COLS,
        height: area.height,
    };
    (content_area, Some(scrollbar_area))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollbarClickResult {
    Top,
    Bottom,
    Offset(usize),
}

