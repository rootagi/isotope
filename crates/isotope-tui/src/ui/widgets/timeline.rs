// Adapted from grok-build (https://github.com/xai-org/grok-build) under Apache-2.0.
// Modifications: vertical message timeline tick rail marking pinned, /anon, and file events.

//! Vertical right-edge Timeline Navigation Rail (`━━` active, `──` inactive, `▴`/`▾` chevrons).

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

use crate::ui::theme::Theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimelineMarkerKind {
    Standard,
    Pinned,
    AnonRing,
    FileOffer,
    Alert,
}

#[derive(Debug, Clone)]
pub struct TimelineTick {
    pub message_idx: usize,
    pub kind: TimelineMarkerKind,
}

/// Render a subtle 2-column vertical timeline tick rail on the right edge of the chat area.
pub fn render_timeline_rail(
    area: Rect,
    buf: &mut Buffer,
    theme: &Theme,
    ticks: &[TimelineTick],
    active_idx: Option<usize>,
) {
    if area.width < 2 || area.height < 4 || ticks.is_empty() {
        return;
    }

    let usable_rows = area.height.saturating_sub(2) as usize;
    let total = ticks.len();
    let active_pos = active_idx
        .and_then(|m| ticks.iter().position(|t| t.message_idx == m))
        .unwrap_or(total.saturating_sub(1));

    let window_start = if total <= usable_rows {
        0
    } else {
        active_pos
            .saturating_sub(usable_rows / 2)
            .min(total.saturating_sub(usable_rows))
    };
    let window_end = (window_start + usable_rows).min(total);

    // Top overflow chevron
    if window_start > 0 {
        if let Some(cell) = buf.cell_mut((area.x, area.y)) {
            cell.set_char('▴')
                .set_style(Style::default().fg(theme.gray));
        }
    }

    // Tick marks
    for (row_offset, tick) in ticks[window_start..window_end].iter().enumerate() {
        let y = area.y + 1 + row_offset as u16;
        let is_active = Some(tick.message_idx) == active_idx;
        let glyph = if is_active { "━━" } else { "──" };
        let color = if is_active {
            theme.accent_self
        } else {
            match tick.kind {
                TimelineMarkerKind::Pinned => theme.accent_warning,
                TimelineMarkerKind::AnonRing => theme.accent_quantum,
                TimelineMarkerKind::FileOffer => theme.accent_success,
                TimelineMarkerKind::Alert => theme.accent_error,
                TimelineMarkerKind::Standard => theme.gray_dim,
            }
        };
        let style = Style::default().fg(color).add_modifier(if is_active {
            Modifier::BOLD
        } else {
            Modifier::empty()
        });
        for (dx, ch) in glyph.chars().enumerate() {
            if let Some(cell) = buf.cell_mut((area.x + dx as u16, y)) {
                cell.set_char(ch).set_style(style);
            }
        }
    }

    // Bottom overflow chevron
    if window_end < total {
        let y_bot = area.y + area.height - 1;
        if let Some(cell) = buf.cell_mut((area.x, y_bot)) {
            cell.set_char('▾')
                .set_style(Style::default().fg(theme.gray));
        }
    }
}
