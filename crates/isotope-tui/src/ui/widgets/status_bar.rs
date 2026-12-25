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
        (
            format!("{} ", dot),
            Style::default().fg(dot_color).bg(bar_bg),
        ),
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

    // 2. Clickable Workspace Tabs
    let total_unread: usize = app.unread_counts.values().sum();
    let comms_lbl = if total_unread > 0 && app.current_tab != Tab::Comms {
        format!(" 1 COMMS ({}) ", total_unread)
    } else {
        " 1 COMMS ".to_string()
    };
    let tabs: [(Tab, &str); 3] = [
        (Tab::Comms, comms_lbl.as_str()),
        (Tab::Vault, " 2 VAULT "),
        (Tab::Intel, " 3 INTEL "),
    ];
    for (idx, (tab, label)) in tabs.iter().enumerate() {
        let active = app.current_tab == *tab;
        let w = label.width() as u16;
        if x + w >= area.right() {
            break;
        }
        let rect = Rect {
            x,
            y: area.y,
            width: w,
            height: 1,
        };
        app.hit_areas.tab_rects[idx] = (*tab, rect);

        let hovered = app
            .mouse_pos
            .is_some_and(|(mx, my)| my == area.y && mx >= rect.x && mx < rect.right());
        let style = if active {
            Style::default()
                .fg(theme.text_primary)
                .bg(theme.bg_visual)
                .add_modifier(Modifier::BOLD)
        } else if hovered {
            Style::default().fg(theme.text_primary).bg(theme.bg_hover)
        } else {
            Style::default().fg(theme.gray).bg(bar_bg)
        };
        buf.set_span(x, area.y, &Span::styled(*label, style), w);
        x += w + 1;
    }

    // 3. Right-aligned Room Breadcrumb · Cipher · Transport · [Ctrl+K] · Clock
    let time_str = Local::now().format("%H:%M").to_string();
    let mode_str = if app.is_demo_mode {
        "DEMO"
    } else if app.is_direct_mode {
        "DIRECT"
    } else {
        "TOR"
    };
    let room_str = app.active_target.display_name();
    let palette_lbl = "[Ctrl+K]";

    // Decide whether we have room for full right metadata or compact metadata
    let full_badge = format!(
        "{} · {} · {} · {} · {} ",
        room_str, app.encryption_level, mode_str, palette_lbl, time_str
    );
    let compact_badge = format!("{} · {} · {} ", mode_str, palette_lbl, time_str);

    let use_full = (full_badge.width() as u16) + x + 2 < area.right();
    let chosen_w = if use_full {
        full_badge.width() as u16
    } else {
        compact_badge.width() as u16
    };

    if chosen_w + x + 1 < area.right() {
        let mut cx = area.right().saturating_sub(chosen_w);
        let sep_style = Style::default().fg(theme.gray_dim).bg(bar_bg);

        if use_full {
            let room_color = if app.active_target.is_direct() {
                theme.accent_dm
            } else {
                theme.accent_self
            };
            let rw = room_str.width() as u16;
            buf.set_span(
                cx,
                area.y,
                &Span::styled(
                    &room_str,
                    Style::default()
                        .fg(room_color)
                        .bg(bar_bg)
                        .add_modifier(Modifier::BOLD),
                ),
                rw,
            );
            cx += rw;

            buf.set_span(cx, area.y, &Span::styled(" · ", sep_style), 3);
            cx += 3;

            let ew = app.encryption_level.width() as u16;
            buf.set_span(
                cx,
                area.y,
                &Span::styled(
                    app.encryption_level.as_str(),
                    Style::default()
                        .fg(if app.encryption_level.contains("KYBER") {
                            theme.accent_quantum
                        } else {
                            theme.accent_warning
                        })
                        .bg(bar_bg),
                ),
                ew,
            );
            cx += ew;

            buf.set_span(cx, area.y, &Span::styled(" · ", sep_style), 3);
            cx += 3;
        }

        let mw = mode_str.width() as u16;
        buf.set_span(
            cx,
            area.y,
            &Span::styled(
                mode_str,
                Style::default()
                    .fg(if app.is_direct_mode || app.is_demo_mode {
                        theme.accent_warning
                    } else {
                        theme.accent_success
                    })
                    .bg(bar_bg)
                    .add_modifier(Modifier::BOLD),
            ),
            mw,
        );
        cx += mw;

        buf.set_span(cx, area.y, &Span::styled(" · ", sep_style), 3);
        cx += 3;

        // Clickable `[Ctrl+K]` Quick Switcher button
        let pw = palette_lbl.width() as u16;
        let pal_rect = Rect {
            x: cx,
            y: area.y,
            width: pw,
            height: 1,
        };
        app.hit_areas.palette_btn = Some(pal_rect);
        let pal_hov = app
            .mouse_pos
            .is_some_and(|(mx, my)| my == area.y && mx >= pal_rect.x && mx < pal_rect.right());
        buf.set_span(
            cx,
            area.y,
            &Span::styled(
                palette_lbl,
                Style::default()
                    .fg(if pal_hov {
                        theme.bg_base
                    } else {
                        theme.text_secondary
                    })
                    .bg(if pal_hov {
                        theme.accent_self
                    } else {
                        theme.bg_highlight
                    })
                    .add_modifier(Modifier::BOLD),
            ),
            pw,
        );
        cx += pw;

        buf.set_span(cx, area.y, &Span::styled(" · ", sep_style), 3);
        cx += 3;

        let tw = time_str.width() as u16;
        buf.set_span(
            cx,
            area.y,
            &Span::styled(
                time_str.as_str(),
                Style::default().fg(theme.gray_bright).bg(bar_bg),
            ),
            tw,
        );
    }
}
