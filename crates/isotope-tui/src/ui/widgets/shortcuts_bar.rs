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

pub fn render_shortcuts_bar(
    buf: &mut Buffer,
    area: Rect,
    theme: &Theme,
    hints: &[(&str, &str)],
    pending: Option<PendingConfirmKind>,
    right_text: Option<&str>,
) {
    if area.height == 0 || area.width == 0 {
        return;
    }

    let bg_style = Style::default().bg(theme.bg_base).fg(theme.gray);
    for x in area.x..area.right() {
        if let Some(cell) = buf.cell_mut((x, area.y)) {
            cell.reset();
            cell.set_style(bg_style);
        }
    }

    let mut x = area.x + 1;

    if let Some(kind) = pending {
        let accent = match kind {
            PendingConfirmKind::Quit => theme.accent_warning,
            PendingConfirmKind::PanicNuke => theme.accent_error,
        };
        let key_style = Style::default()
            .fg(accent)
            .bg(theme.bg_base)
            .add_modifier(Modifier::BOLD);
        let msg_style = Style::default().fg(theme.text_primary).bg(theme.bg_base);

        let k = kind.key_display();
        let kw = k.width() as u16;
        buf.set_span(x, area.y, &Span::styled(k, key_style), kw);
        x += kw;

        let sep = ": ";
        buf.set_span(x, area.y, &Span::styled(sep, msg_style), 2);
        x += 2;

        let msg = kind.prompt();
        let avail = area.right().saturating_sub(x);
        buf.set_span(x, area.y, &Span::styled(msg, msg_style), avail);
        return;
    }

    let key_style = Style::default()
        .fg(theme.text_secondary)
        .bg(theme.bg_base)
        .add_modifier(Modifier::BOLD);
    let label_style = theme.muted().bg(theme.bg_base);
    let sep_style = Style::default()
        .fg(theme.gray_dim)
        .bg(theme.bg_base)
        .add_modifier(Modifier::DIM);

    let right_reserve = right_text.map(|t| t.width() as u16 + 3).unwrap_or(1);
    let limit_x = area.right().saturating_sub(right_reserve);

    let sep = "  │  ";
    let sep_w = sep.width() as u16;
    for (i, (k, label)) in hints.iter().enumerate() {
        let need_sep = if i > 0 { sep_w } else { 0 };
        let kw = k.width() as u16;
        let lw = label.width() as u16;
        if x + need_sep + kw + 1 + lw > limit_x {
            break;
        }
        if i > 0 {
            buf.set_span(x, area.y, &Span::styled(sep, sep_style), sep_w);
            x += sep_w;
        }
        buf.set_span(x, area.y, &Span::styled(*k, key_style), kw);
        x += kw;
        buf.set_span(x, area.y, &Span::styled(":", label_style), 1);
        x += 1;
        buf.set_span(x, area.y, &Span::styled(*label, label_style), lw);
        x += lw;
    }

    if let Some(rt) = right_text {
        let display = format!("{} ", rt);
        let rw = display.width() as u16;
        if rw + 2 < area.width {
            let rx = area.right().saturating_sub(rw);
            if rx > x + 1 {
                buf.set_span(rx, area.y, &Span::styled(display, label_style), rw);
            }
        }
    }
}
