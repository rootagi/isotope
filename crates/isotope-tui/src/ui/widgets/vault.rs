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
        let sys_hov = app.mouse_pos.is_some_and(|(mx, my)| {
            my == sys_rect.y && mx >= sys_rect.x && mx < sys_rect.right()
        });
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
        let hov = app.mouse_pos.is_some_and(|(mx, my)| {
            my == add_rect.y && mx >= add_rect.x && mx < add_rect.right()
        });
        f.buffer_mut().set_span(
            ax,
            banner_rect.y,
            &Span::styled(
                add_lbl,
                Style::default()
                    .fg(if hov { theme.bg_base } else { theme.accent_self })
                    .bg(if hov { theme.accent_self } else { theme.bg_highlight })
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

