//! Compact Fluid Workspace left sidebar featuring a 2-row identity header,
//! clickable `#CHANNELS` and `@DIRECT MESSAGES` lists with unread badges,
//! active transfer progress, and a compact post-quantum cipher footer.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Gauge, Paragraph};
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;

use isotope_crypto::noise::REKEY_MESSAGE_THRESHOLD;

use crate::ui::app::{AppState, ConversationTarget, Focus};
use crate::ui::color::recede_area;
use crate::ui::glyphs;
use crate::ui::widgets::slash_dropdown::truncate_width;

pub fn draw(f: &mut Frame, app: &mut AppState, area: Rect) {
    let theme = app.theme;
    let buf = f.buffer_mut();
    buf.set_style(area, Style::default().bg(theme.bg_dark));

    // Hairline vertical divider on the right edge of the sidebar
    let divider_x = area.right().saturating_sub(1);
    let div_color = if app.focus == Focus::Sidebar {
        theme.prompt_border_active
    } else {
        theme.bg_highlight
    };
    for y in area.y..area.bottom() {
        if let Some(cell) = buf.cell_mut((divider_x, y)) {
            cell.set_symbol("│");
            cell.set_style(Style::default().fg(div_color).bg(theme.bg_dark));
        }
    }

    // Clear hitboxes before rebuilding
    app.hit_areas.channel_rects.clear();
    app.hit_areas.channel_close_rects.clear();
    app.hit_areas.dm_rects.clear();
    app.hit_areas.peer_rects.clear();
    app.hit_areas.join_channel_btn = None;

    let inner = Rect {
        x: area.x + 1,
        y: area.y,
        width: area.width.saturating_sub(2),
        height: area.height,
    };
    if inner.width < 10 || inner.height < 8 {
        return;
    }

    let transfer_h = if app.file_progress.is_some() { 3 } else { 0 };
    let footer_h = if inner.height >= 14 { 4 } else { 2 };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),          // Compact 2-row identity header
            Constraint::Length(transfer_h), // Optional file transfer gauge
            Constraint::Min(5),             // Clickable CHANNELS + DIRECT MESSAGES lists
            Constraint::Length(footer_h),   // Compact CIPHER / EPOCH / ID footer
        ])
        .split(inner);

    // 1. Compact 2-row Identity Header (`◈ username` + divider)
    let id_line = Line::from(vec![
        Span::styled(
            "◈ ",
            Style::default()
                .fg(theme.accent_quantum)
                .bg(theme.bg_dark)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            truncate_width(&app.username, inner.width.saturating_sub(3) as usize),
            Style::default()
                .fg(theme.text_primary)
                .bg(theme.bg_dark)
                .add_modifier(Modifier::BOLD),
        ),
    ]);
    f.buffer_mut()
        .set_line(chunks[0].x, chunks[0].y, &id_line, chunks[0].width);
    if chunks[0].height >= 2 {
        f.buffer_mut().set_string(
            chunks[0].x,
            chunks[0].y + 1,
            "─".repeat(chunks[0].width as usize),
            Style::default().fg(theme.bg_highlight).bg(theme.bg_dark),
        );
    }

    // 2. Optional Active File Transfer Gauge
    if let Some((ref name, pct)) = app.file_progress {
        let label = format!("{} {:.0}%", truncate_width(name, 10), pct * 100.0);
        let gauge = Gauge::default()
            .gauge_style(Style::default().fg(theme.accent_self).bg(theme.bg_highlight))
            .ratio(pct.clamp(0.0, 1.0))
            .label(label);
        f.render_widget(
            Paragraph::new(Span::styled("TRANSFER", Style::default().fg(theme.gray))),
            Rect {
                height: 1,
                ..chunks[1]
            },
        );
        if chunks[1].height >= 2 {
            f.render_widget(
                gauge,
                Rect {
                    y: chunks[1].y + 1,
                    height: 1,
                    ..chunks[1]
                },
            );
        }
    }

