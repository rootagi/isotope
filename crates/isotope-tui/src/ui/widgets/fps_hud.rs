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
    Block::default()
        .style(Style::default().bg(bg))
        .render(row, buf);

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

/// Render the toggleable `/debug fps` floating Telemetry HUD in the top-right corner.
pub fn render_fps_hud(area: Rect, buf: &mut Buffer, theme: &Theme, telemetry: &FrameTelemetry) {
    let w = 36u16;
    let h = 6u16;
    if area.width < w + 4 || area.height < h + 4 {
        return;
    }
    let rect = Rect {
        x: area.right().saturating_sub(w + 2),
        y: area.y + 1,
        width: w,
        height: h,
    };
    Clear.render(rect, buf);
    let block = Block::default()
        .title(Span::styled(
            " Render HUD (/debug fps) ",
            Style::default()
                .fg(theme.accent_quantum)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.accent_self))
        .style(Style::default().bg(theme.bg_dark));
    let inner = block.inner(rect);
    block.render(rect, buf);

    let avg_ms = telemetry.avg_frame_us as f32 / 1000.0;
    let last_ms = telemetry.last_frame_us as f32 / 1000.0;
    let lines = vec![
        Line::from(vec![
            Span::styled("FPS     ", Style::default().fg(theme.gray)),
            Span::styled(
                format!(
                    "{:5.1} / {}Hz",
                    telemetry.effective_fps, telemetry.target_hz
                ),
                Style::default()
                    .fg(theme.accent_success)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled("Frame   ", Style::default().fg(theme.gray)),
            Span::styled(
                format!("{last_ms:.2}ms (avg {avg_ms:.2}ms)"),
                Style::default().fg(theme.text_primary),
            ),
        ]),
        Line::from(vec![
            Span::styled("PTY     ", Style::default().fg(theme.gray)),
            Span::styled(
                format!(
                    "{} B  (skip {})",
                    telemetry.last_pty_bytes, telemetry.skipped_empty_frames
                ),
                Style::default().fg(theme.accent_self),
            ),
        ]),
        Line::from(vec![
            Span::styled("Frames  ", Style::default().fg(theme.gray)),
            Span::styled(
                format!(
                    "{} (drop {})",
                    telemetry.total_frames, telemetry.dropped_backpressure_frames
                ),
                Style::default().fg(theme.text_secondary),
            ),
        ]),
    ];
    Paragraph::new(lines).render(inner, buf);
}
