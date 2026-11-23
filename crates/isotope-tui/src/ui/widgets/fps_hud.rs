//! Floating Sticky Channel Header with fade + Toggleable `/debug fps` Render Telemetry HUD.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Widget};

use crate::ui::color::blend_color;
use crate::ui::terminal::presenter::FrameTelemetry;
use crate::ui::theme::Theme;

/// Render a subtle floating sticky header bar at the top of the chat viewport when scrolled.
pub fn render_sticky_header(
    area: Rect,
    buf: &mut Buffer,
    theme: &Theme,
    channel: &str,
    cipher_badge: &str,
    pinned_count: usize,
) {
    if area.width < 28 || area.height < 1 {
        return;
    }
    let bg = blend_color(theme.bg_base, theme.bg_highlight, 0.85).unwrap_or(theme.bg_highlight);
    let row = Rect {
        x: area.x,
        y: area.y,
        width: area.width,
        height: 1,
    };
    Block::default().style(Style::default().bg(bg)).render(row, buf);

    let room_label = if channel.starts_with('#') || channel.starts_with('@') {
        format!(" {channel} ")
    } else {
        format!(" #{channel} ")
    };
    let mut spans = vec![
        Span::styled(
            room_label,
            Style::default()
                .fg(theme.accent_self)
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("· ", Style::default().fg(theme.gray_dim).bg(bg)),
        Span::styled(
            format!("{cipher_badge} "),
            Style::default().fg(theme.accent_quantum).bg(bg),
        ),
    ];
    if pinned_count > 0 {
        spans.push(Span::styled(
            format!("· ◆ {pinned_count} pinned"),
            Style::default().fg(theme.accent_warning).bg(bg),
        ));
    }
    Paragraph::new(Line::from(spans)).render(row, buf);
}

