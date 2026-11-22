//! Fluid Workspace Comms chat viewport with 1-row Room Header, floating inline `Ctrl+F`
//! Search Bar, left accent rails (`┃`), quoted reply context, clickable messages &
//! `SelectionBox` pills, smooth text reveal, Hero Welcome Card, Reply Banner, and
//! Mode-Chip Composer.

use chrono::{Local, Utc};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, List, ListItem, Paragraph, Widget};
use ratatui::Frame;
use std::path::Path;
use unicode_width::UnicodeWidthStr;

use crate::ui::app::{ActiveModal, AppState, Focus, MessageKind};
use crate::ui::color::blend_color;
use crate::ui::glyphs;
use crate::ui::theme::{wave_brightness, Theme};
use crate::ui::widgets::logo::render_hero_card;
use crate::ui::widgets::modal_window::{render_modal_window, ModalHitAreas};
use crate::ui::widgets::scrollbar::{render_scrollbar, split_area_for_scrollbar};
use crate::ui::widgets::selection_box::{render_selection_box_overlay, SelectionPillHits};
use crate::ui::widgets::slash_dropdown::truncate_width;
use crate::ui::widgets::toast::render_toast;

/// Draws the main COMMS Room Header + optional inline Search Bar + chat pane +
/// Reply Banner + Mode-Chip Composer + floating dropdown/toast.
/// Returns the active cursor `(x, y)` if an input is focused.
pub fn draw(f: &mut Frame, app: &mut AppState, area: Rect) -> Option<(u16, u16)> {
    let theme = app.theme;
    let bg_style = Style::default().bg(theme.bg_base);
    f.buffer_mut().set_style(area, bg_style);

    // Clear per-frame chat hitboxes
    app.hit_areas.room_pinned_btn = None;
    app.hit_areas.room_search_btn = None;
    app.hit_areas.room_verify_btn = None;
    app.hit_areas.room_lock_btn = None;
    app.hit_areas.search_scope_btn = None;
    app.hit_areas.search_prev_btn = None;
    app.hit_areas.search_next_btn = None;
    app.hit_areas.search_close_btn = None;
    app.hit_areas.message_rects.clear();
    app.hit_areas.reply_jump_rects.clear();
    app.hit_areas.selection_pills = SelectionPillHits::default();

    let header_h = if area.height >= 12 { 2u16 } else { 1u16 };
    let search_h = if app.inline_search_open && area.height >= 14 {
        3u16
    } else if app.inline_search_open {
        1u16
    } else {
        0u16
    };
    let reply_h = if (app.reply_to.is_some() || app.editing_msg_id.is_some()) && area.height >= 10 {
        1u16
    } else {
        0u16
    };
    let min_composer_h = if area.height >= 12 { 4 } else { 3 };
    let composer_h = app
        .composer
        .desired_height()
        .min(area.height.saturating_sub(header_h + search_h + reply_h + 4))
        .max(min_composer_h.min(area.height.saturating_sub(2).max(1)));

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(header_h),   // Room header + hairline divider
            Constraint::Length(search_h),   // Optional inline Ctrl+F search bar
            Constraint::Min(3),             // Scrollback or Hero card
            Constraint::Length(1),          // Activity / Message Action Mode strip
            Constraint::Length(reply_h),    // Optional quoted Reply Banner
            Constraint::Length(composer_h), // Rounded multiline Composer + Mode Chips
        ])
        .split(area);

    let room_header_area = chunks[0];
    let search_area = chunks[1];
    let chat_outer = chunks[2];
    let activity_area = chunks[3];
    let reply_area = chunks[4];
    let composer_area = chunks[5];

    app.hit_areas.chat_area = chat_outer;
    app.hit_areas.composer_rect = composer_area;

    // 1. Clean Room Header (`#ops · 3 peers · ◆ 2 pinned   [⌕ Ctrl+F] [◆ Verify] [Lock]`)
    render_room_header(f, app, room_header_area, &theme);

    // 2. Optional Floating Inline `Ctrl+F` Search Bar
    let search_cursor = if app.inline_search_open && search_area.height > 0 {
        render_inline_search_bar(f, app, search_area, &theme)
    } else {
        None
    };

    // 3. Messages Scrollback OR Hero Welcome Card (filtered to active room!)
    let room_indices = app.active_room_message_indices();
    if room_indices.is_empty() {
        app.hit_areas.scrollbar_rect = None;
        app.hit_areas.chat_total_lines = 0;
        app.hit_areas.chat_viewport_lines = chat_outer.height;
        let room_title = app.active_target.display_name();
        render_hero_card(
            chat_outer,
            f.buffer_mut(),
            &theme,
            &room_title,
            &app.status,
            &app.encryption_level,
            app.active_channel_peer_count(),
            app.is_direct_mode,
            app.is_demo_mode,
            app.tick,
            app.settings.graphics_mode,
        );
    } else {
        render_scrollback(f, app, &room_indices, chat_outer, &theme);
    }

    // 4. Activity / Message Action Mode Strip
    render_activity_strip(f, app, activity_area, &theme);

    // 5. Optional Quoted Reply Banner docked above Composer
    let reply_clear_btn = if reply_area.height > 0 {
        render_reply_banner(f, app, reply_area, &theme)
    } else {
        None
    };

    // 6. Rounded Multiline Composer with Mode-Chip Strip
    let typing_users = app.get_typing_users();
    let room_disp = app.active_target.display_name();
    let active_peer_count = app.active_channel_peer_count();
    let bottom_left = if !typing_users.is_empty() {
        let frames = glyphs::braille_spinner_frames();
        let spin = frames[((app.tick / 3) as usize) % frames.len()];
        format!("{} {} typing", spin, typing_users.join(", "))
    } else if app.anon_mode {
        format!("◈ ANON RING ARMED · {}", room_disp)
    } else if app.active_target.is_direct() {
        format!("{} · E2EE DM", room_disp)
    } else {
        format!(
            "{} · {} {}",
            room_disp,
            active_peer_count,
            if active_peer_count == 1 { "peer" } else { "peers" }
        )
    };
    let bottom_right = format!(
        "{} · epoch #{}",
        app.encryption_level, app.dashboard_state.rekey_epoch
    );
    let placeholder = if app.anon_mode {
        format!("Anonymous ring dispatch to {}...", room_disp)
    } else if app.focus == Focus::Input && !app.inline_search_open {
        format!("Message {} or type / for commands...", room_disp)
    } else if app.selected_msg_index.is_some() {
        "Message selected (y Copy · r Reply · p Pin · o Inspect · Esc to type)...".to_string()
    } else {
        "Press Esc or click here to type...".to_string()
    };

    let composer_focused = app.focus == Focus::Input
        && !app.inline_search_open
        && app.active_modal == ActiveModal::None;
    let ttl_lbl = app.composer_ttl_label();
    let (composer_cursor, mut chip_hits) = app.composer.render(
        composer_area,
        f.buffer_mut(),
        &theme,
        composer_focused,
        &placeholder,
        &bottom_left,
        &bottom_right,
        app.anon_mode,
        ttl_lbl,
        app.mouse_pos,
    );
    chip_hits.reply_clear_btn = reply_clear_btn;
    app.hit_areas.composer_chips = chip_hits;

    // 7. Floating Slash Command Autocomplete Dropdown (right above composer)
    if composer_focused && app.slash_dropdown.open {
        let anchor = if reply_area.height > 0 {
            reply_area
        } else {
            composer_area
        };
        app.slash_dropdown
            .render(anchor, f.buffer_mut(), &theme);
    } else {
        app.slash_dropdown.last_area = None;
    }

    // 8. Floating Toast Notification (above reply/edit banner if visible, otherwise above composer)
    if let Some(ref toast) = app.toast {
        let toast_anchor = if reply_area.height > 0 {
            reply_area
        } else {
            composer_area
        };
        render_toast(f.buffer_mut(), area, toast, toast_anchor, &theme);
    }

    if app.inline_search_open && app.active_modal == ActiveModal::None {
        search_cursor
    } else {
        composer_cursor
    }
}

fn render_room_header(f: &mut Frame, app: &mut AppState, area: Rect, theme: &Theme) {
    if area.height == 0 || area.width < 12 {
        return;
    }
    let buf = f.buffer_mut();
    let row_rect = Rect {
        x: area.x,
        y: area.y,
        width: area.width,
        height: 1,
    };
    buf.set_style(row_rect, Style::default().bg(theme.bg_base));

    let room_name = app.active_target.display_name();
    let room_color = if app.active_target.is_direct() {
        theme.accent_dm
    } else {
        theme.accent_self
    };

    // Count pinned messages in the active room
    let room_pinned = app
        .messages
        .iter()
        .filter(|m| m.target == app.active_target && app.pinned_ids.contains(&m.id))
        .count();

    let mut left_spans = vec![
        Span::raw(" "),
        Span::styled(
            room_name,
            Style::default()
                .fg(room_color)
                .bg(theme.bg_base)
                .add_modifier(Modifier::BOLD),
        ),
    ];

    if app.active_target.is_direct() {
        left_spans.push(Span::styled(
            "  ·  E2EE Double Ratchet",
            Style::default().fg(theme.gray).bg(theme.bg_base),
        ));
    } else {
        let pc = app.active_channel_peer_count();
        left_spans.push(Span::styled(
            format!("  ·  {} {}", pc, if pc == 1 { "peer" } else { "peers" }),
            Style::default().fg(theme.gray).bg(theme.bg_base),
        ));
    }

    // Right-aligned quick action pills: `[⌕ Ctrl+F]` `[◆ Verify]` `[Lock]`
    let search_lbl = "[⌕ Ctrl+F]";
    let verify_lbl = "[◆ Verify]";
    let lock_lbl = "[Lock]";
    let btns_w = (search_lbl.width() + 1 + verify_lbl.width() + 1 + lock_lbl.width() + 1) as u16;
    let left_avail = area.width.saturating_sub(btns_w + 2);

    if room_pinned > 0 {
        let before_w: usize = left_spans.iter().map(|s| s.content.width()).sum();
        let sep_str = "  ·  ";
        let pin_str = format!("{} {} pinned", glyphs::diamond_filled(), room_pinned);
        let pin_x = area.x + (before_w + sep_str.width()) as u16;
        let pin_w = pin_str.width() as u16;
        let pin_rect = Rect {
            x: pin_x,
            y: area.y,
            width: pin_w,
            height: 1,
        };
        let pin_hov = app.mouse_pos.is_some_and(|(mx, my)| {
            my == area.y && mx >= pin_rect.x && mx < pin_rect.right()
        });
        if pin_rect.right() <= area.x + left_avail {
            app.hit_areas.room_pinned_btn = Some(pin_rect);
        }
        left_spans.push(Span::styled(
            sep_str,
            Style::default().fg(theme.gray_dim).bg(theme.bg_base),
        ));
        left_spans.push(Span::styled(
            pin_str,
            Style::default()
                .fg(if pin_hov { theme.bg_base } else { theme.accent_warning })
                .bg(if pin_hov { theme.accent_warning } else { theme.bg_base })
                .add_modifier(Modifier::BOLD),
        ));
    }

    buf.set_line(area.x, area.y, &Line::from(left_spans), left_avail);

    if area.width > btns_w + 14 {
        let mut bx = area.right().saturating_sub(btns_w);
        let mouse_pos = app.mouse_pos;
        let defs: [(&str, usize, bool); 3] = [
            (search_lbl, 0, app.inline_search_open),
            (verify_lbl, 1, false),
            (lock_lbl, 2, false),
        ];
        for (i, (lbl, idx, active)) in defs.iter().enumerate() {
            if i > 0 {
                bx += 1;
            }
            let w = lbl.width() as u16;
            let rect = Rect {
                x: bx,
                y: area.y,
                width: w,
                height: 1,
            };
            let hovered = mouse_pos
                .is_some_and(|(mx, my)| my == area.y && mx >= rect.x && mx < rect.right());
            let style = if *active {
                Style::default()
                    .fg(theme.bg_base)
                    .bg(theme.accent_self)
                    .add_modifier(Modifier::BOLD)
            } else if hovered {
                Style::default()
                    .fg(theme.text_primary)
                    .bg(theme.bg_hover)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.gray_bright).bg(theme.bg_dark)
            };
            buf.set_span(bx, area.y, &Span::styled(*lbl, style), w);
            match idx {
                0 => app.hit_areas.room_search_btn = Some(rect),
                1 => app.hit_areas.room_verify_btn = Some(rect),
                2 => app.hit_areas.room_lock_btn = Some(rect),
                _ => {}
            }
            bx += w;
        }
    }

    // Hairline bottom divider
    if area.height >= 2 {
        buf.set_string(
            area.x,
            area.y + 1,
            "─".repeat(area.width as usize),
            Style::default().fg(theme.bg_highlight).bg(theme.bg_base),
        );
    }
}

fn render_inline_search_bar(
    f: &mut Frame,
    app: &mut AppState,
    area: Rect,
    theme: &Theme,
) -> Option<(u16, u16)> {
    let buf = f.buffer_mut();
    let inner = if area.height >= 3 && area.width >= 20 {
        let box_rect = Rect {
            x: area.x + 1,
            y: area.y,
            width: area.width.saturating_sub(2),
            height: 3,
        };
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.accent_self))
            .style(Style::default().bg(theme.bg_dark));
        let inner = block.inner(box_rect);
        block.render(box_rect, buf);
        inner
    } else {
        buf.set_style(area, Style::default().bg(theme.bg_dark));
        area
    };

    if inner.width < 12 || inner.height == 0 {
        return None;
    }

    let y = inner.y;
    let mouse_pos = app.mouse_pos;

    // Right-aligned controls: `[This Room ▾]` `[↑ Prev]` `[↓ Next]` `[✗ Esc]`
    let scope_lbl = format!("[{} ▾]", app.inline_search_scope.label());
    let prev_lbl = "[↑ Prev]";
    let next_lbl = "[↓ Next]";
    let close_lbl = "[✗ Esc]";

    let controls_w = (scope_lbl.width() + 1 + prev_lbl.width() + 1 + next_lbl.width() + 1 + close_lbl.width()) as u16;
    let show_controls = inner.width > controls_w + 18;
    let query_max_w = if show_controls {
        inner.width.saturating_sub(controls_w + 2)
    } else {
        inner.width.saturating_sub(1)
    };

    // Match counter
    let count_str = if app.inline_search_query.is_empty() {
        String::new()
    } else if app.search_matches.is_empty() {
        " (0/0)".to_string()
    } else {
        format!(
            " ({}/{})",
            app.current_match_index.map(|i| i + 1).unwrap_or(0),
            app.search_matches.len()
        )
    };

    let prefix = " ⌕ Search: ";
    let query_disp = if app.inline_search_query.is_empty() {
        "type to filter...".to_string()
    } else {
        app.inline_search_query.clone()
    };
    let line = Line::from(vec![
        Span::styled(
            prefix,
            Style::default()
                .fg(theme.accent_self)
                .bg(theme.bg_dark)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            query_disp,
            Style::default()
                .fg(if app.inline_search_query.is_empty() {
                    theme.gray_dim
                } else {
                    theme.text_primary
                })
                .bg(theme.bg_dark),
        ),
        Span::styled(
            count_str,
            Style::default()
                .fg(if app.search_matches.is_empty() && !app.inline_search_query.is_empty() {
                    theme.accent_error
                } else {
                    theme.accent_warning
                })
                .bg(theme.bg_dark)
                .add_modifier(Modifier::BOLD),
        ),
    ]);
    buf.set_line(inner.x, y, &line, query_max_w);

    if show_controls {
        let mut cx = inner.right().saturating_sub(controls_w + 1);
        let btns: [(&str, usize); 4] = [
            (scope_lbl.as_str(), 0),
            (prev_lbl, 1),
            (next_lbl, 2),
            (close_lbl, 3),
        ];
        for (i, (lbl, idx)) in btns.iter().enumerate() {
            if i > 0 {
                cx += 1;
            }
            let w = lbl.width() as u16;
            let rect = Rect {
                x: cx,
                y,
                width: w,
                height: 1,
            };
            let hov = mouse_pos.is_some_and(|(mx, my)| my == y && mx >= rect.x && mx < rect.right());
            let style = if hov {
                Style::default()
                    .fg(theme.bg_base)
                    .bg(theme.accent_self)
                    .add_modifier(Modifier::BOLD)
            } else if *idx == 0 {
                Style::default()
                    .fg(theme.accent_quantum)
                    .bg(theme.bg_highlight)
            } else {
                Style::default().fg(theme.gray_bright).bg(theme.bg_highlight)
            };
            buf.set_span(cx, y, &Span::styled(*lbl, style), w);
            match idx {
                0 => app.hit_areas.search_scope_btn = Some(rect),
                1 => app.hit_areas.search_prev_btn = Some(rect),
                2 => app.hit_areas.search_next_btn = Some(rect),
                3 => app.hit_areas.search_close_btn = Some(rect),
                _ => {}
            }
            cx += w;
        }
    }

    let cur_x = (inner.x + prefix.width() as u16 + app.inline_search_query.width() as u16)
        .min(inner.x + query_max_w.saturating_sub(1));
    Some((cur_x, y))
}

fn render_reply_banner(f: &mut Frame, app: &AppState, area: Rect, theme: &Theme) -> Option<Rect> {
    if area.height == 0 || area.width < 14 {
        return None;
    }
    let buf = f.buffer_mut();
    buf.set_style(area, Style::default().bg(theme.bg_dark));

    let clear_lbl = "[Esc clear]";
    let clear_w = clear_lbl.width() as u16;
    let clear_x = area.right().saturating_sub(clear_w + 1);
    let clear_rect = Rect {
        x: clear_x,
        y: area.y,
        width: clear_w,
        height: 1,
    };

    let line = if let Some((edit_id, _)) = app.editing_msg_id {
        Line::from(vec![
            Span::styled(
                " ✎ ",
                Style::default()
                    .fg(theme.accent_warning)
                    .bg(theme.bg_dark)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("Editing message #{edit_id}"),
                Style::default()
                    .fg(theme.accent_warning)
                    .bg(theme.bg_dark)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "  ·  Press Enter to save edit",
                Style::default().fg(theme.gray).bg(theme.bg_dark),
            ),
        ])
    } else if let Some((_, ref sender, ref preview)) = app.reply_to {
        let prefix = format!(" ↩ Replying to @{}: ", sender);
        let avail_prev = (area.width as usize).saturating_sub(prefix.width() + clear_lbl.width() + 5);
        let snippet = truncate_width(preview, avail_prev);
        Line::from(vec![
            Span::styled(
                " ↩ ",
                Style::default()
                    .fg(theme.accent_self)
                    .bg(theme.bg_dark)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("Replying to ", Style::default().fg(theme.gray).bg(theme.bg_dark)),
            Span::styled(
                format!("@{sender}"),
                Style::default()
                    .fg(theme.accent_self)
                    .bg(theme.bg_dark)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(": \"{snippet}\""),
                Style::default().fg(theme.text_secondary).bg(theme.bg_dark),
            ),
        ])
    } else {
        return None;
    };
    buf.set_line(area.x, area.y, &line, clear_x.saturating_sub(area.x + 1));

    let hov = app.mouse_pos.is_some_and(|(mx, my)| {
        my == area.y && mx >= clear_rect.x && mx < clear_rect.right()
    });
    buf.set_span(
        clear_x,
        area.y,
        &Span::styled(
            clear_lbl,
            Style::default()
                .fg(if hov { theme.bg_base } else { theme.gray_bright })
                .bg(if hov { theme.accent_warning } else { theme.bg_dark })
                .add_modifier(Modifier::BOLD),
        ),
        clear_w,
    );

    Some(clear_rect)
}

