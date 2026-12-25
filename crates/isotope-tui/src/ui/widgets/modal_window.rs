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

/// Renders a dimmed full-screen backdrop + centered rounded modal window.
pub fn render_modal_window(
    buf: &mut Buffer,
    full_area: Rect,
    title: &str,
    footer_hints: &[(&str, &str)],
    width_pct: u16,
    height_pct: u16,
    theme: &Theme,
) -> Option<ModalFrame> {
    if full_area.width < 28 || full_area.height < 10 {
        return None;
    }

    // Dim the underlying workspace so the modal pops visually
    dim_area(buf, full_area, theme.bg_base, 0.45);

    let modal_w = ((full_area.width as u32 * width_pct as u32) / 100).clamp(
        42.min(full_area.width as u32),
        108.min(full_area.width as u32),
    ) as u16;
    let modal_h = ((full_area.height as u32 * height_pct as u32) / 100).clamp(
        12.min(full_area.height as u32),
        full_area.height.saturating_sub(2) as u32,
    ) as u16;

    let modal_rect = Rect {
        x: full_area.x + full_area.width.saturating_sub(modal_w) / 2,
        y: full_area.y + full_area.height.saturating_sub(modal_h) / 2,
        width: modal_w,
        height: modal_h,
    };

    Clear.render(modal_rect, buf);

    let border_style = Style::default()
        .fg(theme.prompt_border_active)
        .bg(theme.bg_base);
    let title_style = Style::default()
        .fg(theme.text_primary)
        .bg(theme.bg_base)
        .add_modifier(Modifier::BOLD);

    let title_line = Line::from(vec![
        Span::styled("─ ", border_style),
        Span::styled(title, title_style),
        Span::styled(" ─", border_style),
    ]);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(border_style)
        .style(Style::default().bg(theme.bg_base).fg(theme.text_primary))
        .title(title_line);

    let inner = block.inner(modal_rect);
    block.render(modal_rect, buf);

    // Top-right clickable `[✗]` close button inlaid on border
    let close_str = format!(" {} ", glyphs::ballot_x_button());
    let close_w = close_str.width() as u16;
    let close_rect = Rect {
        x: modal_rect.right().saturating_sub(close_w + 1),
        y: modal_rect.y,
        width: close_w,
        height: 1,
    };
    buf.set_span(
        close_rect.x,
        close_rect.y,
        &Span::styled(
            close_str,
            Style::default().fg(theme.gray_bright).bg(theme.bg_base),
        ),
        close_w,
    );

    // Centered footer shortcuts row
    let footer_h = if footer_hints.is_empty() { 0 } else { 2 };
    if footer_h > 0 && inner.height > 3 {
        let div_y = inner.bottom().saturating_sub(2);
        let rule = "─".repeat(inner.width as usize);
        buf.set_string(
            inner.x,
            div_y,
            &rule,
            Style::default().fg(theme.bg_highlight).bg(theme.bg_base),
        );

        let footer_y = inner.bottom().saturating_sub(1);
        let mut spans: Vec<Span> = Vec::new();
        for (i, (k, label)) in footer_hints.iter().enumerate() {
            if i > 0 {
                spans.push(Span::styled("   ", Style::default().bg(theme.bg_base)));
            }
            spans.push(Span::styled(
                *k,
                Style::default()
                    .fg(theme.text_secondary)
                    .bg(theme.bg_base)
                    .add_modifier(Modifier::BOLD),
            ));
            spans.push(Span::styled(
                format!(" {}", label),
                Style::default().fg(theme.gray).bg(theme.bg_base),
            ));
        }
        let line = Line::from(spans);
        let line_w = line.width() as u16;
        let fx = inner.x + inner.width.saturating_sub(line_w) / 2;
        buf.set_line(fx, footer_y, &line, inner.width);
    }

    let content = Rect {
        x: inner.x + 2,
        y: inner.y + 1,
        width: inner.width.saturating_sub(4),
        height: inner.height.saturating_sub(1 + footer_h),
    };

    Some(ModalFrame {
        content,
        hits: ModalHitAreas {
            popup_rect: Some(modal_rect),
            close_rect: Some(close_rect),
        },
    })
}
