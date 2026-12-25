//! Split-Pane Vault Studio (`2 VAULT`):
//! Left pane (38%) provides an inline-filterable encrypted file browser & action strip;
//! Right pane (62%) renders a live Zero-Disk in-RAM Code/Markdown, Hex Dump, or Native
//! Half-Block Image preview that updates automatically as you navigate `↑`/`↓`.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use ratatui::Frame;
use unicode_width::UnicodeWidthStr;

use crate::ui::app::AppState;
use crate::ui::glyphs;
use crate::ui::widgets::slash_dropdown::truncate_width;
use crate::ui::widgets::toast::render_toast;
use crate::ui::widgets::vault_preview::render_vault_preview_body;

pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

pub fn draw(f: &mut Frame, app: &mut AppState, area: Rect) {
    let theme = app.theme;
    f.buffer_mut()
        .set_style(area, Style::default().bg(theme.bg_base));

    // Clear per-frame vault hitboxes
    app.hit_areas.vault_row_rects.clear();
    app.hit_areas.vault_mode_btn = None;
    app.hit_areas.vault_add_btn = None;
    app.hit_areas.vault_sys_toggle_btn = None;
    app.hit_areas.vault_extract_btn = None;
    app.hit_areas.vault_shred_btn = None;

    if area.width < 24 || area.height < 6 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2), // Volume header banner + hairline divider
            Constraint::Min(4),    // Split-Pane Studio (left browser | right live RAM preview)
        ])
        .split(area);

    // 1. Volume Header Banner
    let banner_rect = Rect {
        x: chunks[0].x,
        y: chunks[0].y,
        width: chunks[0].width,
        height: 1,
    };
    f.buffer_mut()
        .set_style(banner_rect, Style::default().bg(theme.bg_dark));

    let vol_color = match app.vault_volume_label.as_str() {
        "HIDDEN VOLUME" | "DEMO HIDDEN VOLUME" => theme.accent_quantum,
        "OUTER VOLUME" | "STANDARD VAULT" => theme.accent_success,
        _ => theme.accent_warning,
    };
    let visible_entries: Vec<&(String, u64)> = app
        .vault_files
        .iter()
        .filter(|(n, _)| app.vault_show_system_files || !isotope_vault::is_protected_vault_entry(n))
        .collect();
    let visible_count = visible_entries.len();
    let total_size: u64 = visible_entries.iter().map(|(_, s)| *s).sum();
    let sys_lbl = if app.vault_show_system_files {
        "[. Sys: ON]"
    } else {
        "[. Sys: OFF]"
    };
    let add_lbl = "[+ Add (a)]";
    let sys_w = sys_lbl.width() as u16;
    let add_w = add_lbl.width() as u16;
    let right_btns_w = sys_w + 1 + add_w;
    let header_line = Line::from(vec![
        Span::styled(" ", Style::default().bg(theme.bg_dark)),
        Span::styled(
            format!(" {} {} ", glyphs::diamond_filled(), app.vault_volume_label),
            Style::default()
                .fg(theme.bg_base)
                .bg(vol_color)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(
                " · XChaCha20-Poly1305 · {} {} ({}) · Zero-Disk RAM Preview",
                visible_count,
                if visible_count == 1 { "file" } else { "files" },
                format_bytes(total_size)
            ),
            Style::default().fg(theme.gray_bright).bg(theme.bg_dark),
        ),
    ]);
    f.buffer_mut().set_line(
        banner_rect.x,
        banner_rect.y,
        &header_line,
        banner_rect.width.saturating_sub(right_btns_w + 3),
    );
    if banner_rect.width > right_btns_w + 12 {
        let ax = banner_rect.right().saturating_sub(add_w + 1);
        let sx = ax.saturating_sub(sys_w + 1);
        let sys_rect = Rect {
            x: sx,
            y: banner_rect.y,
            width: sys_w,
            height: 1,
        };
        app.hit_areas.vault_sys_toggle_btn = Some(sys_rect);
        let sys_hov = app
            .mouse_pos
            .is_some_and(|(mx, my)| my == sys_rect.y && mx >= sys_rect.x && mx < sys_rect.right());
        f.buffer_mut().set_span(
            sx,
            banner_rect.y,
            &Span::styled(
                sys_lbl,
                Style::default()
                    .fg(if sys_hov || app.vault_show_system_files {
                        theme.bg_base
                    } else {
                        theme.gray_bright
                    })
                    .bg(if sys_hov {
                        theme.accent_quantum
                    } else if app.vault_show_system_files {
                        theme.accent_warning
                    } else {
                        theme.bg_highlight
                    })
                    .add_modifier(Modifier::BOLD),
            ),
            sys_w,
        );

        let add_rect = Rect {
            x: ax,
            y: banner_rect.y,
            width: add_w,
            height: 1,
        };
        app.hit_areas.vault_add_btn = Some(add_rect);
        let hov = app
            .mouse_pos
            .is_some_and(|(mx, my)| my == add_rect.y && mx >= add_rect.x && mx < add_rect.right());
        f.buffer_mut().set_span(
            ax,
            banner_rect.y,
            &Span::styled(
                add_lbl,
                Style::default()
                    .fg(if hov {
                        theme.bg_base
                    } else {
                        theme.accent_self
                    })
                    .bg(if hov {
                        theme.accent_self
                    } else {
                        theme.bg_highlight
                    })
                    .add_modifier(Modifier::BOLD),
            ),
            add_w,
        );
    }
    if chunks[0].height >= 2 {
        f.buffer_mut().set_string(
            chunks[0].x,
            chunks[0].y + 1,
            "─".repeat(chunks[0].width as usize),
            Style::default().fg(theme.bg_highlight).bg(theme.bg_base),
        );
    }

    // 2. Vault Unavailable State
    if !app.vault_available {
        let msg = if app.is_temp_mode {
            "Ephemeral (--temp / Ghost) mode active: disk vault is intentionally disabled for zero-trace OPSEC."
        } else {
            "Vault unavailable or locked. Check the Intel event log or press Ctrl+L to unlock."
        };
        let p = Paragraph::new(vec![
            Line::from(""),
            Line::from(Span::styled(
                format!("  {msg}"),
                Style::default().fg(theme.gray),
            )),
        ])
        .wrap(Wrap { trim: false });
        f.render_widget(p, chunks[1]);
        return;
    }

    // 3. Responsive Split-Pane Studio (38% left file browser | 62% right live RAM preview)
    let split_mode = chunks[1].width >= 64;
    if split_mode {
        let panes = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(38), Constraint::Percentage(62)])
            .split(chunks[1]);

        draw_file_list_pane(f, app, panes[0], true);
        draw_live_preview_pane(f, app, panes[1]);
    } else {
        draw_file_list_pane(f, app, chunks[1], false);
    }

    // Floating Toast if present
    if let Some(ref toast) = app.toast {
        let bottom_anchor = Rect {
            x: area.x,
            y: area.bottom().saturating_sub(1),
            width: area.width,
            height: 1,
        };
        render_toast(f.buffer_mut(), area, toast, bottom_anchor, &theme);
    }
}

fn draw_file_list_pane(f: &mut Frame, app: &mut AppState, area: Rect, draw_right_divider: bool) {
    let theme = app.theme;
    let buf = f.buffer_mut();
    buf.set_style(area, Style::default().bg(theme.bg_dark));

    if draw_right_divider && area.width > 2 {
        let div_x = area.right().saturating_sub(1);
        for y in area.y..area.bottom() {
            if let Some(cell) = buf.cell_mut((div_x, y)) {
                cell.set_symbol("│");
                cell.set_style(Style::default().fg(theme.bg_highlight).bg(theme.bg_dark));
            }
        }
    }

    let inner = Rect {
        x: area.x + 1,
        y: area.y,
        width: area
            .width
            .saturating_sub(if draw_right_divider { 3 } else { 2 }),
        height: area.height,
    };
    if inner.width < 10 || inner.height < 4 {
        return;
    }

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2), // Inline `/` Filter bar + divider
            Constraint::Min(2),    // Clickable encrypted file list
            Constraint::Length(2), // Action bar / shred confirmation
        ])
        .split(inner);

    // Inline `/` Filter Bar
    let filter_line = if app.vault_filter_active {
        Line::from(vec![
            Span::styled(
                "⌕ ",
                Style::default()
                    .fg(theme.accent_self)
                    .bg(theme.bg_dark)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{}▏", app.vault_filter),
                Style::default().fg(theme.text_primary).bg(theme.bg_dark),
            ),
        ])
    } else if !app.vault_filter.is_empty() {
        Line::from(vec![
            Span::styled(
                "⌕ ",
                Style::default().fg(theme.accent_self).bg(theme.bg_dark),
            ),
            Span::styled(
                format!("{}  (Esc clear)", app.vault_filter),
                Style::default().fg(theme.text_secondary).bg(theme.bg_dark),
            ),
        ])
    } else {
        Line::from(vec![
            Span::styled("⌕ ", Style::default().fg(theme.gray).bg(theme.bg_dark)),
            Span::styled(
                "Press / to filter files...",
                Style::default().fg(theme.gray_dim).bg(theme.bg_dark),
            ),
        ])
    };
    buf.set_line(rows[0].x, rows[0].y, &filter_line, rows[0].width);
    if rows[0].height >= 2 {
        buf.set_string(
            rows[0].x,
            rows[0].y + 1,
            "─".repeat(rows[0].width as usize),
            Style::default().fg(theme.bg_highlight).bg(theme.bg_dark),
        );
    }

    // Filtered File List
    let filtered: Vec<(usize, String, u64)> = app
        .filtered_vault_files()
        .into_iter()
        .map(|(orig_idx, (n, s))| (orig_idx, n.clone(), *s))
        .collect();

    if filtered.is_empty() {
        let empty_msg = if app.vault_filter.is_empty() {
            "No user files yet. Press 'a' to add (or '.' for system files)."
        } else {
            "No files match filter."
        };
        buf.set_span(
            rows[1].x,
            rows[1].y,
            &Span::styled(empty_msg, Style::default().fg(theme.gray).bg(theme.bg_dark)),
            rows[1].width,
        );
    } else {
        let sel = app
            .vault_state
            .selected()
            .unwrap_or(0)
            .min(filtered.len().saturating_sub(1));
        app.vault_state.select(Some(sel));

        let vis = rows[1].height as usize;
        let scroll = sel
            .saturating_sub(vis / 2)
            .min(filtered.len().saturating_sub(vis));
        let mouse_pos = app.mouse_pos;

        for (vis_i, (_, name, size)) in filtered.iter().enumerate().skip(scroll).take(vis) {
            let y = rows[1].y + (vis_i - scroll) as u16;
            let row_rect = Rect {
                x: rows[1].x,
                y,
                width: rows[1].width,
                height: 1,
            };
            app.hit_areas.vault_row_rects.push((vis_i, row_rect));

            let is_sel = vis_i == sel;
            let hovered = mouse_pos
                .is_some_and(|(mx, my)| my == y && mx >= row_rect.x && mx < row_rect.right());
            let bg = if is_sel {
                theme.bg_visual
            } else if hovered {
                theme.bg_hover
            } else {
                theme.bg_dark
            };
            buf.set_style(row_rect, Style::default().bg(bg));

            let is_protected = isotope_vault::is_protected_vault_entry(name);
            let size_str = if is_protected {
                format!("[SYS] {}", format_bytes(*size))
            } else {
                format_bytes(*size)
            };
            let prefix = if is_sel {
                format!("{} ▸ ", glyphs::accent_bar())
            } else {
                "    ".to_string()
            };
            let prefix_w = prefix.width();
            let size_w = size_str.width();
            let avail_name = (rows[1].width as usize).saturating_sub(prefix_w + size_w + 2);
            let name_disp = truncate_width(name, avail_name);
            let gap =
                (rows[1].width as usize).saturating_sub(prefix_w + name_disp.width() + size_w);

            let line = Line::from(vec![
                Span::styled(
                    prefix,
                    Style::default()
                        .fg(if is_sel {
                            theme.accent_self
                        } else {
                            theme.gray_dim
                        })
                        .bg(bg)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    name_disp,
                    Style::default()
                        .fg(if is_sel || hovered {
                            theme.text_primary
                        } else {
                            theme.text_secondary
                        })
                        .bg(bg)
                        .add_modifier(if is_sel {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                ),
                Span::styled(" ".repeat(gap), Style::default().bg(bg)),
                Span::styled(size_str, Style::default().fg(theme.gray).bg(bg)),
            ]);
            buf.set_line(row_rect.x, y, &line, row_rect.width);
        }
    }

    // Bottom Action Bar (or Shred Confirmation Banner)
    let act_y = rows[2].bottom().saturating_sub(1);
    if rows[2].height >= 2 {
        buf.set_string(
            rows[2].x,
            rows[2].y,
            "─".repeat(rows[2].width as usize),
            Style::default().fg(theme.bg_highlight).bg(theme.bg_dark),
        );
    }

    if let Some(ref target_name) = app.vault_confirm_delete {
        let warn = format!(
            "SHRED '{}'? Press d again or Esc",
            truncate_width(target_name, 14)
        );
        buf.set_span(
            rows[2].x,
            act_y,
            &Span::styled(
                warn,
                Style::default()
                    .fg(theme.bg_base)
                    .bg(theme.accent_error)
                    .add_modifier(Modifier::BOLD),
            ),
            rows[2].width,
        );
    } else {
        let mut bx = rows[2].x;
        let mouse_pos = app.mouse_pos;
        let btns: [(&str, ratatui::style::Color, usize); 3] = [
            ("[a Add]", theme.accent_self, 0),
            ("[↓ Extract]", theme.text_secondary, 1),
            ("[d Shred]", theme.accent_error, 2),
        ];
        for (i, (lbl, fg, idx)) in btns.iter().enumerate() {
            if i > 0 {
                bx += 1;
            }
            let w = lbl.width() as u16;
            if bx + w > rows[2].right() {
                break;
            }
            let rect = Rect {
                x: bx,
                y: act_y,
                width: w,
                height: 1,
            };
            let hov =
                mouse_pos.is_some_and(|(mx, my)| my == act_y && mx >= rect.x && mx < rect.right());
            buf.set_span(
                bx,
                act_y,
                &Span::styled(
                    *lbl,
                    Style::default()
                        .fg(if hov { theme.bg_base } else { *fg })
                        .bg(if hov { *fg } else { theme.bg_highlight })
                        .add_modifier(Modifier::BOLD),
                ),
                w,
            );
            match idx {
                0 => {
                    if app.hit_areas.vault_add_btn.is_none() {
                        app.hit_areas.vault_add_btn = Some(rect);
                    }
                }
                1 => app.hit_areas.vault_extract_btn = Some(rect),
                2 => app.hit_areas.vault_shred_btn = Some(rect),
                _ => {}
            }
            bx += w;
        }
    }
}

fn draw_live_preview_pane(f: &mut Frame, app: &mut AppState, area: Rect) {
    let theme = app.theme;
    let buf = f.buffer_mut();
    buf.set_style(area, Style::default().bg(theme.bg_base));

    let inner = Rect {
        x: area.x + 1,
        y: area.y,
        width: area.width.saturating_sub(2),
        height: area.height,
    };
    if inner.width < 12 || inner.height < 4 {
        return;
    }

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2), // Preview header + clickable `[m Mode]` `[↓ Extract]`
            Constraint::Min(2),    // Live RAM preview body
            Constraint::Length(1), // Zeroized RAM status strip
        ])
        .split(inner);

    if let Some(ref prev) = app.vault_live_preview {
        let mode_lbl = "[m Mode]";
        let ext_lbl = "[↓ Extract]";
        let btns_w = (mode_lbl.width() + 1 + ext_lbl.width()) as u16;

        let hdr_line = Line::from(vec![
            Span::styled(
                truncate_width(
                    &prev.filename,
                    rows[0].width.saturating_sub(btns_w + 22) as usize,
                ),
                Style::default()
                    .fg(theme.text_primary)
                    .bg(theme.bg_base)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  [{}]", prev.mode.label()),
                Style::default()
                    .fg(theme.accent_quantum)
                    .bg(theme.bg_base)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  ({})", format_bytes(prev.bytes.len() as u64)),
                Style::default().fg(theme.gray).bg(theme.bg_base),
            ),
        ]);
        buf.set_line(
            rows[0].x,
            rows[0].y,
            &hdr_line,
            rows[0].width.saturating_sub(btns_w + 1),
        );

        if rows[0].width > btns_w + 16 {
            let mut bx = rows[0].right().saturating_sub(btns_w);
            let mouse_pos = app.mouse_pos;
            for (i, (lbl, is_mode)) in [(mode_lbl, true), (ext_lbl, false)].iter().enumerate() {
                if i > 0 {
                    bx += 1;
                }
                let w = lbl.width() as u16;
                let rect = Rect {
                    x: bx,
                    y: rows[0].y,
                    width: w,
                    height: 1,
                };
                let hov = mouse_pos
                    .is_some_and(|(mx, my)| my == rect.y && mx >= rect.x && mx < rect.right());
                buf.set_span(
                    bx,
                    rows[0].y,
                    &Span::styled(
                        *lbl,
                        Style::default()
                            .fg(if hov {
                                theme.bg_base
                            } else {
                                theme.accent_self
                            })
                            .bg(if hov {
                                theme.accent_self
                            } else {
                                theme.bg_highlight
                            })
                            .add_modifier(Modifier::BOLD),
                    ),
                    w,
                );
                if *is_mode {
                    app.hit_areas.vault_mode_btn = Some(rect);
                } else {
                    app.hit_areas.vault_extract_btn = Some(rect);
                }
                bx += w;
            }
        }

        if rows[0].height >= 2 {
            buf.set_string(
                rows[0].x,
                rows[0].y + 1,
                "─".repeat(rows[0].width as usize),
                Style::default().fg(theme.bg_highlight).bg(theme.bg_base),
            );
        }

        // Live decrypted RAM preview body (Code/MD, Hex Dump, or Native Half-Block Image)
        render_vault_preview_body(prev, rows[1], buf, &theme);

        // Zero-disk RAM footer
        let foot = Line::from(vec![
            Span::styled("◈ ", Style::default().fg(theme.accent_quantum)),
            Span::styled(
                "Zero-Disk RAM Preview · PgUp/PgDn scroll · m switch mode · auto-zeroized on leave",
                Style::default().fg(theme.gray_dim),
            ),
        ]);
        buf.set_line(rows[2].x, rows[2].y, &foot, rows[2].width);
    } else {
        buf.set_span(
            rows[0].x,
            rows[0].y,
            &Span::styled(
                "Live Zero-Disk Preview",
                Style::default()
                    .fg(theme.gray_bright)
                    .add_modifier(Modifier::BOLD),
            ),
            rows[0].width,
        );
        if rows[0].height >= 2 {
            buf.set_string(
                rows[0].x,
                rows[0].y + 1,
                "─".repeat(rows[0].width as usize),
                Style::default().fg(theme.bg_highlight).bg(theme.bg_base),
            );
        }
        let empty = Paragraph::new(vec![
            Line::from(""),
            Line::from(Span::styled(
                "Select an encrypted file on the left to inspect it live in zeroized RAM.",
                Style::default().fg(theme.gray),
            )),
            Line::from(Span::styled(
                "Supports syntax-highlighted Code/Markdown, Hex Dump, and Native Half-Block Images.",
                Style::default().fg(theme.gray_dim),
            )),
        ])
        .wrap(Wrap { trim: false });
        f.render_widget(empty, rows[1]);
    }
}
