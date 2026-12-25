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

pub fn scrollbar_click_to_offset(
    cell_index: u16,
    track_cells: u16,
    total_lines: u16,
    viewport_lines: u16,
) -> ScrollbarClickResult {
    if track_cells == 0 || cell_index == 0 {
        return ScrollbarClickResult::Top;
    }
    if cell_index >= track_cells.saturating_sub(1) {
        return ScrollbarClickResult::Bottom;
    }
    let lengths = ScrollLengths {
        content_len: total_lines as usize,
        viewport_len: viewport_lines as usize,
    };
    let metrics = ScrollMetrics::new(lengths, 0, track_cells);
    let position = (cell_index as usize)
        .saturating_mul(SUBCELL)
        .saturating_add(SUBCELL / 2);
    let half_thumb = metrics.thumb_len() / 2;
    let thumb_start = position.saturating_sub(half_thumb);
    ScrollbarClickResult::Offset(metrics.offset_for_thumb_start(thumb_start))
}

fn thumb_fill_style(thumb_style: Style) -> Style {
    match thumb_style.fg {
        Some(fg) => thumb_style.bg(fg),
        None => thumb_style,
    }
}

pub fn render_scrollbar(
    buf: &mut Buffer,
    scrollbar_area: Option<Rect>,
    total_lines: u16,
    viewport_lines: u16,
    offset: u16,
    is_following: bool,
    theme: &Theme,
) {
    let (track_style, thumb_style) = if is_following {
        (
            Style::new().bg(theme.scrollbar_bg),
            Style::new().fg(theme.scrollbar_fg).bg(theme.scrollbar_bg),
        )
    } else {
        (
            Style::new().bg(theme.bg_highlight),
            Style::new().fg(theme.gray_bright).bg(theme.bg_highlight),
        )
    };
    render_scrollbar_styled(
        buf,
        scrollbar_area,
        total_lines,
        viewport_lines,
        offset,
        track_style,
        thumb_style,
    );
}

pub fn render_scrollbar_styled(
    buf: &mut Buffer,
    scrollbar_area: Option<Rect>,
    total_lines: u16,
    viewport_lines: u16,
    offset: u16,
    track_style: Style,
    thumb_style: Style,
) {
    let Some(area) = scrollbar_area else { return };
    if area.width == 0 || area.height == 0 || !needs_scrollbar(total_lines, viewport_lines) {
        return;
    }

    let lengths = ScrollLengths {
        content_len: total_lines as usize,
        viewport_len: viewport_lines as usize,
    };
    let scrollbar = ScrollBar::vertical(lengths).offset(offset as usize);

    let core_area = CoreRect {
        x: area.x,
        y: area.y,
        width: area.width,
        height: area.height,
    };
    let mut scratch = CoreBuffer::empty(core_area);
    (&scrollbar).render(core_area, &mut scratch);

    let thumb_fill = thumb_fill_style(thumb_style);
    for row in 0..area.height {
        let x = area.x;
        let y = area.y + row;
        let Some(src) = scratch.cell((x, y)) else {
            continue;
        };
        let Some(dst) = buf.cell_mut((x, y)) else {
            continue;
        };
        if src.symbol() == " " {
            dst.set_symbol(" ");
            dst.set_style(track_style);
        } else {
            dst.set_symbol("\u{2588}");
            dst.set_style(thumb_fill);
        }
    }
}
