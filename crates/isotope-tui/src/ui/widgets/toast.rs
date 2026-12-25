//! Floating single-row toast notification pill right-aligned above the composer.
//!
//! Adapted from `xai-org/grok-build` (`xai-grok-pager/src/views/welcome/toast.rs`,
//! Copyright 2023-2026 SpaceXAI, Apache-2.0) and modified for ISOTOPE.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthStr;

use crate::ui::theme::Theme;
use crate::ui::widgets::slash_dropdown::truncate_width;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastLevel {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub message: String,
    pub level: ToastLevel,
    pub expires_at: Instant,
}

impl Toast {
    pub fn new(message: impl Into<String>, level: ToastLevel, ttl: Duration) -> Self {
        Self {
            message: message.into(),
            level,
            expires_at: Instant::now() + ttl,
        }
    }

    pub fn is_expired(&self) -> bool {
        Instant::now() >= self.expires_at
    }
}

pub fn render_toast(buf: &mut Buffer, area: Rect, toast: &Toast, anchor_rect: Rect, theme: &Theme) {
    if area.width < 12 || area.height < 2 {
        return;
    }
    let max_body = (area.width as usize).saturating_sub(6);
    let body = truncate_width(&toast.message, max_body);
    let pill = format!(" {} ", body);
    let w = pill.width() as u16;

    let y = anchor_rect.y.saturating_sub(1).max(area.y);
    let x = anchor_rect.right().saturating_sub(w + 1).max(area.x);

    let fg = match toast.level {
        ToastLevel::Info => theme.accent_self,
        ToastLevel::Success => theme.accent_success,
        ToastLevel::Warning => theme.accent_warning,
        ToastLevel::Error => theme.accent_error,
    };

    let style = Style::default()
        .fg(fg)
        .bg(theme.bg_highlight)
        .add_modifier(Modifier::BOLD);

    buf.set_span(
        x,
        y,
        &Span::styled(pill, style),
        w.min(area.right().saturating_sub(x)),
    );
}
