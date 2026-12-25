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
            .gauge_style(
                Style::default()
                    .fg(theme.accent_self)
                    .bg(theme.bg_highlight),
            )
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

    // 3. Clickable CHANNELS & DIRECT MESSAGES
    let list_area = chunks[2];
    let mut y = list_area.y;
    let mouse_pos = app.mouse_pos;
    let typing_set = app.get_typing_users();
    let frames = glyphs::braille_spinner_frames();
    let spin = frames[((app.tick / 3) as usize) % frames.len()];

    // CHANNELS header + clickable `[+]` join pill
    if y < list_area.bottom() {
        let plus = "[+]";
        let plus_w = plus.width() as u16;
        let plus_x = list_area.right().saturating_sub(plus_w);
        let plus_rect = Rect {
            x: plus_x,
            y,
            width: plus_w,
            height: 1,
        };
        app.hit_areas.join_channel_btn = Some(plus_rect);
        let plus_hovered = mouse_pos
            .is_some_and(|(mx, my)| my == y && mx >= plus_rect.x && mx < plus_rect.right());
        f.buffer_mut().set_span(
            list_area.x,
            y,
            &Span::styled(
                "CHANNELS",
                Style::default()
                    .fg(theme.gray_bright)
                    .bg(theme.bg_dark)
                    .add_modifier(Modifier::BOLD),
            ),
            list_area.width.saturating_sub(plus_w + 1),
        );
        f.buffer_mut().set_span(
            plus_x,
            y,
            &Span::styled(
                plus,
                Style::default()
                    .fg(if plus_hovered {
                        theme.bg_base
                    } else {
                        theme.accent_self
                    })
                    .bg(if plus_hovered {
                        theme.accent_self
                    } else {
                        theme.bg_dark
                    })
                    .add_modifier(Modifier::BOLD),
            ),
            plus_w,
        );
        y += 1;
    }

    let channels: Vec<String> = if app.channels.is_empty() {
        vec![app.group.clone()]
    } else {
        app.channels.clone()
    };

    // Reserve at least 3 rows for DIRECT MESSAGES if possible
    let dm_reserve = if list_area.height >= 7 { 4u16 } else { 2u16 };
    let max_chan_y = list_area.bottom().saturating_sub(dm_reserve);

    for (ch_idx, ch) in channels.iter().enumerate() {
        if y >= max_chan_y && y >= list_area.y + 2 {
            break;
        }
        if y >= list_area.bottom() {
            break;
        }
        let target = ConversationTarget::Channel(ch.clone());
        let is_active = app.active_target == target;
        let unread = app.unread_counts.get(&target).copied().unwrap_or(0);
        let row_rect = Rect {
            x: list_area.x,
            y,
            width: list_area.width,
            height: 1,
        };
        app.hit_areas.channel_rects.push((ch.clone(), row_rect));

        let hovered =
            mouse_pos.is_some_and(|(mx, my)| my == y && mx >= row_rect.x && mx < row_rect.right());
        let bg = if is_active {
            theme.bg_visual
        } else if hovered {
            theme.bg_hover
        } else {
            theme.bg_dark
        };
        f.buffer_mut().set_style(row_rect, Style::default().bg(bg));

        let is_secondary = ch_idx > 0;
        let show_close =
            is_secondary && unread == 0 && (hovered || is_active) && list_area.width >= 14;
        let badge = if unread > 0 {
            format!(" ({unread})")
        } else if show_close {
            " [x]".to_string()
        } else {
            String::new()
        };
        let badge_w = badge.width();
        let prefix = if is_active {
            format!("{} {} ", glyphs::accent_bar(), glyphs::filled_dot())
        } else {
            "  ".to_string()
        };
        let prefix_w = prefix.width();
        let avail_name = (list_area.width as usize).saturating_sub(prefix_w + badge_w + 1);
        let name_str = truncate_width(&format!("#{ch}"), avail_name);
        let gap = (list_area.width as usize).saturating_sub(prefix_w + name_str.width() + badge_w);

        let mut spans = vec![
            Span::styled(
                prefix,
                Style::default()
                    .fg(if is_active {
                        theme.accent_self
                    } else {
                        theme.gray_dim
                    })
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                name_str,
                Style::default()
                    .fg(if is_active || hovered || unread > 0 {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    })
                    .bg(bg)
                    .add_modifier(if is_active || unread > 0 {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ),
        ];
        if gap > 0 && !badge.is_empty() {
            spans.push(Span::styled(" ".repeat(gap), Style::default().bg(bg)));
        }
        if unread > 0 {
            spans.push(Span::styled(
                badge,
                Style::default()
                    .fg(theme.accent_warning)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ));
        } else if show_close {
            let close_w = 3u16; // `[x]`
            let close_rect = Rect {
                x: row_rect.right().saturating_sub(close_w),
                y,
                width: close_w,
                height: 1,
            };
            let close_hov = mouse_pos
                .is_some_and(|(mx, my)| my == y && mx >= close_rect.x && mx < close_rect.right());
            app.hit_areas
                .channel_close_rects
                .push((ch.clone(), close_rect));
            spans.push(Span::styled(" ", Style::default().bg(bg)));
            spans.push(Span::styled(
                "[x]",
                Style::default()
                    .fg(if close_hov {
                        theme.accent_error
                    } else {
                        theme.gray
                    })
                    .bg(bg)
                    .add_modifier(if close_hov {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ));
        }

        f.buffer_mut()
            .set_line(row_rect.x, y, &Line::from(spans), row_rect.width);
        y += 1;
    }

    // Blank spacer before DIRECT MESSAGES
    if y + 2 < list_area.bottom() {
        y += 1;
    }

    // DIRECT MESSAGES section
    if y < list_area.bottom() {
        f.buffer_mut().set_span(
            list_area.x,
            y,
            &Span::styled(
                "DIRECT MESSAGES",
                Style::default()
                    .fg(theme.gray_bright)
                    .bg(theme.bg_dark)
                    .add_modifier(Modifier::BOLD),
            ),
            list_area.width,
        );
        y += 1;
    }

    let dm_peers = app.sidebar_dm_peers();
    if dm_peers.is_empty() {
        if y < list_area.bottom() {
            f.buffer_mut().set_span(
                list_area.x,
                y,
                &Span::styled(
                    "  No peers online",
                    Style::default().fg(theme.gray_dim).bg(theme.bg_dark),
                ),
                list_area.width,
            );
        }
    } else {
        for peer in &dm_peers {
            if y >= list_area.bottom() {
                break;
            }
            let target = ConversationTarget::Direct(peer.clone());
            let is_active = app.active_target == target;
            let unread = app.unread_counts.get(&target).copied().unwrap_or(0);
            let is_online = app.peers.iter().any(|p| p == peer);
            let is_typing = typing_set.contains(peer);

            let row_rect = Rect {
                x: list_area.x,
                y,
                width: list_area.width,
                height: 1,
            };
            app.hit_areas.dm_rects.push((peer.clone(), row_rect));
            app.hit_areas.peer_rects.push((peer.clone(), row_rect));

            let hovered = mouse_pos
                .is_some_and(|(mx, my)| my == y && mx >= row_rect.x && mx < row_rect.right());
            let bg = if is_active {
                theme.bg_visual
            } else if hovered {
                theme.bg_hover
            } else {
                theme.bg_dark
            };
            f.buffer_mut().set_style(row_rect, Style::default().bg(bg));

            let dot = if is_typing {
                spin
            } else if is_online {
                glyphs::filled_dot()
            } else {
                glyphs::hollow_dot()
            };
            let dot_color = if is_typing {
                theme.accent_warning
            } else if is_online {
                theme.accent_success
            } else {
                theme.gray_dim
            };

            let rail = if is_active {
                format!("{} ", glyphs::accent_bar())
            } else {
                "  ".to_string()
            };
            let badge = if unread > 0 {
                format!(" ({unread})")
            } else {
                String::new()
            };
            let badge_w = badge.width();
            let prefix_w = rail.width() + dot.width() + 1;
            let avail_name = (list_area.width as usize).saturating_sub(prefix_w + badge_w + 1);
            let name_display = truncate_width(&format!("@{peer}"), avail_name);
            let gap = (list_area.width as usize)
                .saturating_sub(prefix_w + name_display.width() + badge_w);

            let mut spans = vec![
                Span::styled(
                    rail,
                    Style::default()
                        .fg(if is_active {
                            theme.accent_dm
                        } else {
                            theme.gray_dim
                        })
                        .bg(bg)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(format!("{dot} "), Style::default().fg(dot_color).bg(bg)),
                Span::styled(
                    name_display,
                    Style::default()
                        .fg(if is_active || hovered || unread > 0 {
                            theme.text_primary
                        } else if is_online {
                            theme.text_secondary
                        } else {
                            theme.gray
                        })
                        .bg(bg)
                        .add_modifier(if is_active || unread > 0 {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                ),
            ];
            if gap > 0 && !badge.is_empty() {
                spans.push(Span::styled(" ".repeat(gap), Style::default().bg(bg)));
            }
            if !badge.is_empty() {
                spans.push(Span::styled(
                    badge,
                    Style::default()
                        .fg(theme.accent_warning)
                        .bg(bg)
                        .add_modifier(Modifier::BOLD),
                ));
            }
            f.buffer_mut()
                .set_line(row_rect.x, y, &Line::from(spans), row_rect.width);
            y += 1;
        }
    }

    // 4. Compact Bottom Cipher Footer
    let foot = chunks[3];
    let enc_color = if app.encryption_level.contains("KYBER") {
        theme.accent_quantum
    } else {
        theme.accent_warning
    };
    let mut fy = foot.y;
    if fy < foot.bottom() {
        f.buffer_mut().set_string(
            foot.x,
            fy,
            "─".repeat(foot.width as usize),
            Style::default().fg(theme.bg_highlight).bg(theme.bg_dark),
        );
        fy += 1;
    }
    if fy < foot.bottom() {
        let line = Line::from(vec![
            Span::styled(
                "CIPHER ",
                Style::default().fg(theme.gray_dim).bg(theme.bg_dark),
            ),
            Span::styled(
                truncate_width(&app.encryption_level, foot.width.saturating_sub(7) as usize),
                Style::default()
                    .fg(enc_color)
                    .bg(theme.bg_dark)
                    .add_modifier(Modifier::BOLD),
            ),
        ]);
        f.buffer_mut().set_line(foot.x, fy, &line, foot.width);
        fy += 1;
    }
    if fy < foot.bottom() {
        let used = REKEY_MESSAGE_THRESHOLD.saturating_sub(app.dashboard_state.msgs_until_rekey);
        let line = Line::from(vec![
            Span::styled(
                "EPOCH  ",
                Style::default().fg(theme.gray_dim).bg(theme.bg_dark),
            ),
            Span::styled(
                format!(
                    "#{} ({}/{})",
                    app.dashboard_state.rekey_epoch, used, REKEY_MESSAGE_THRESHOLD
                ),
                Style::default().fg(theme.gray_bright).bg(theme.bg_dark),
            ),
        ]);
        f.buffer_mut().set_line(foot.x, fy, &line, foot.width);
        fy += 1;
    }
    if fy < foot.bottom() {
        let line = Line::from(vec![
            Span::styled(
                "ID     ",
                Style::default().fg(theme.gray_dim).bg(theme.bg_dark),
            ),
            Span::styled(
                truncate_width(&app.identity_fp, foot.width.saturating_sub(7) as usize),
                Style::default().fg(theme.gray_bright).bg(theme.bg_dark),
            ),
        ]);
        f.buffer_mut().set_line(foot.x, fy, &line, foot.width);
    }

    if app.focus != Focus::Sidebar && foot.height > 1 {
        recede_area(f.buffer_mut(), foot, theme.bg_dark, 0.80);
    }
}
