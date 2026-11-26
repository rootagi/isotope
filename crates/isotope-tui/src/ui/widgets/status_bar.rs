//! Sleek single-row Grok-Build-inspired top header bar with clickable workspace tabs,
//! active room breadcrumb, live connection indicator, cipher/Tor pill, clickable `[Ctrl+K]`
//! quick-palette trigger, and local clock.

use chrono::Local;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;

use crate::ui::app::{AppState, Tab};
use crate::ui::glyphs;

pub fn draw_top_bar(f: &mut Frame, app: &mut AppState, area: Rect) {
    app.hit_areas.palette_btn = None;
    if area.height == 0 || area.width < 16 {
        return;
    }

    let theme = app.theme;
    let buf = f.buffer_mut();
    let bar_bg = theme.bg_dark;
    buf.set_style(area, Style::default().bg(bar_bg));

    let mut x = area.x + 1;

    // 1. Brand mark + live status dot/spinner
    let frames = glyphs::braille_spinner_frames();
    let spin = frames[((app.tick / 3) as usize) % frames.len()];
    let is_online = app.status == "ONLINE" || app.is_demo_mode;
    let (dot, dot_color) = if is_online {
        (glyphs::filled_dot(), theme.accent_success)
    } else if app.status.contains("RETRY") || app.status.contains("FAIL") {
        (glyphs::filled_dot(), theme.accent_error)
    } else {
        (spin, theme.accent_warning)
    };

    let brand_spans = [
        (format!("{} ", dot), Style::default().fg(dot_color).bg(bar_bg)),
        (
            "ISOTOPE".to_string(),
            Style::default()
                .fg(theme.text_primary)
                .bg(bar_bg)
                .add_modifier(Modifier::BOLD),
        ),
        (
            " │ ".to_string(),
            Style::default().fg(theme.bg_highlight).bg(bar_bg),
        ),
    ];
    for (text, style) in brand_spans {
        let w = text.width() as u16;
        if x + w < area.right() {
            buf.set_span(x, area.y, &Span::styled(text, style), w);
            x += w;
        }
    }

