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
        .min(
            area.height
                .saturating_sub(header_h + search_h + reply_h + 4),
        )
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
            if active_peer_count == 1 {
                "peer"
            } else {
                "peers"
            }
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
        app.slash_dropdown.render(anchor, f.buffer_mut(), &theme);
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
        let pin_hov = app
            .mouse_pos
            .is_some_and(|(mx, my)| my == area.y && mx >= pin_rect.x && mx < pin_rect.right());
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
                .fg(if pin_hov {
                    theme.bg_base
                } else {
                    theme.accent_warning
                })
                .bg(if pin_hov {
                    theme.accent_warning
                } else {
                    theme.bg_base
                })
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
            let hovered =
                mouse_pos.is_some_and(|(mx, my)| my == area.y && mx >= rect.x && mx < rect.right());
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

    let controls_w =
        (scope_lbl.width() + 1 + prev_lbl.width() + 1 + next_lbl.width() + 1 + close_lbl.width())
            as u16;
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
                .fg(
                    if app.search_matches.is_empty() && !app.inline_search_query.is_empty() {
                        theme.accent_error
                    } else {
                        theme.accent_warning
                    },
                )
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
            let hov =
                mouse_pos.is_some_and(|(mx, my)| my == y && mx >= rect.x && mx < rect.right());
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
                Style::default()
                    .fg(theme.gray_bright)
                    .bg(theme.bg_highlight)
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
        let avail_prev =
            (area.width as usize).saturating_sub(prefix.width() + clear_lbl.width() + 5);
        let snippet = truncate_width(preview, avail_prev);
        Line::from(vec![
            Span::styled(
                " ↩ ",
                Style::default()
                    .fg(theme.accent_self)
                    .bg(theme.bg_dark)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "Replying to ",
                Style::default().fg(theme.gray).bg(theme.bg_dark),
            ),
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

    let hov = app
        .mouse_pos
        .is_some_and(|(mx, my)| my == area.y && mx >= clear_rect.x && mx < clear_rect.right());
    buf.set_span(
        clear_x,
        area.y,
        &Span::styled(
            clear_lbl,
            Style::default()
                .fg(if hov {
                    theme.bg_base
                } else {
                    theme.gray_bright
                })
                .bg(if hov {
                    theme.accent_warning
                } else {
                    theme.bg_dark
                })
                .add_modifier(Modifier::BOLD),
        ),
        clear_w,
    );

    Some(clear_rect)
}

fn render_scrollback(
    f: &mut Frame,
    app: &mut AppState,
    room_indices: &[usize],
    outer: Rect,
    theme: &Theme,
) {
    let (content_area, sb_area) = split_area_for_scrollbar(outer);
    app.hit_areas.scrollbar_rect = sb_area;

    let inner_x = content_area.x + 1;
    let inner_w = content_area.width.saturating_sub(2).max(12);
    // Reserve 2 columns on left for `┃ ` accent rail
    let body_w = inner_w.saturating_sub(2).max(8);

    let compact = app.settings.compact_mode;
    let show_ts = app.settings.show_timestamps;
    let theme_kind = app.settings.theme_kind;
    let my_name = app.username.clone();
    let tick = app.tick;
    let mouse_pos = app.mouse_pos;
    let search_matches = app.search_matches.clone();
    let current_match_msg = app
        .current_match_index
        .and_then(|idx| search_matches.get(idx).copied());
    let pinned_ids = app.pinned_ids.clone();
    // If a reply message is currently selected, remember which parent message ID it points to
    // so we can highlight that parent message with a `◄ REPLIED TO` indicator!
    let active_reply_parent_id: Option<u64> = app
        .selected_msg_index
        .and_then(|idx| app.messages.get(idx))
        .and_then(|m| m.reply_to.as_ref().map(|(pid, _, _)| *pid));

    // Flatten room messages into visual lines while recording each message's
    // `(global_idx, start_row, end_row, optional_reply_card: (parent_id, quote_start_row, quote_end_row))`
    let mut flat_lines: Vec<Line<'static>> = Vec::new();
    let mut msg_spans: Vec<(usize, usize, usize, Option<(u64, usize, usize)>)> =
        Vec::with_capacity(room_indices.len());

    let now_utc = Utc::now();

    for &msg_idx in room_indices {
        let Some(msg) = app.messages.get_mut(msg_idx) else {
            continue;
        };
        let start_row = flat_lines.len();

        let is_self = msg.sender == my_name || msg.sender.starts_with("You ");
        let is_match = search_matches.contains(&msg_idx);
        let is_cur_match = current_match_msg == Some(msg_idx);
        let is_anim = msg.reveal.is_animating();
        let is_pinned = pinned_ids.contains(&msg.id);
        let is_reply = msg.reply_to.is_some();
        let is_replied_parent = active_reply_parent_id == Some(msg.id);
        let mentions_me = !is_self && content_mentions_user(&msg.content, &my_name);

        let base_rail_color = match msg.kind {
            MessageKind::DuressAlert => theme.accent_error,
            MessageKind::System => theme.accent_system,
            MessageKind::DirectMessage => theme.accent_dm,
            MessageKind::AnonRing => theme.accent_quantum,
            MessageKind::Normal if is_self => theme.accent_self,
            MessageKind::Normal => theme.accent_peer,
        };

        let header_fg = if is_cur_match {
            theme.bg_base
        } else {
            base_rail_color
        };
        let header_bg = if is_cur_match {
            theme.accent_warning
        } else if is_match || is_replied_parent {
            theme.bg_visual
        } else {
            theme.bg_base
        };

        let display_sender = if msg.sender == my_name
            || (msg.target.is_direct() && msg.sender.starts_with("You -> "))
        {
            "You".to_string()
        } else {
            msg.sender.clone()
        };

        // Monochrome TTL countdown pill if self-destructing (no color emoji!)
        let ttl_badge = msg.expires_at.map(|exp| {
            let rem = (exp - now_utc).num_seconds().max(0);
            format!(" ◷ {}s", rem)
        });

        let id_tag = if msg.kind != MessageKind::System && msg.id < 1_000_000 {
            format!(" #{}", msg.id)
        } else {
            String::new()
        };

        let read_badge = if is_self && !msg.read_by.is_empty() {
            format!(" {}{}", glyphs::check_mark(), glyphs::check_mark())
        } else {
            String::new()
        };

        let local_ts = msg.timestamp.with_timezone(&Local);
        let short_ts = local_ts.format("%H:%M").to_string();
        let full_ts = local_ts.format("%H:%M:%S · %b %d").to_string();

        let rendered_body = msg.reveal.ensure_rendered(
            &msg.content,
            body_w,
            theme_kind,
            theme,
            &app.syntax_set,
            &app.theme_set,
        );

        let rail_color_for = |row_offset: u16| -> Color {
            if is_anim {
                let w = wave_brightness(tick, row_offset, 12, 0.22);
                blend_color(theme.bg_base, base_rail_color, 0.45 + 0.55 * w)
                    .unwrap_or(base_rail_color)
            } else {
                base_rail_color
            }
        };

        // Distinct 2-row tinted Quoted Reply Card above reply messages!
        let mut reply_card_span: Option<(u64, usize, usize)> = None;
        if let Some((parent_id, ref r_sender, ref r_snippet)) = msg.reply_to {
            let quote_start = flat_lines.len();
            let approx_top_y = quote_start
                .checked_sub(app.scroll_offset)
                .map(|rel| content_area.y + rel as u16);
            let quote_hovered = mouse_pos.is_some_and(|(mx, my)| {
                approx_top_y.is_some_and(|qy| my >= qy && my <= qy + 1)
                    && mx >= content_area.x
                    && mx < content_area.right()
            });
            let q_bg = if quote_hovered {
                theme.bg_hover
            } else {
                theme.bg_dark
            };
            let id_ref = if parent_id < 1_000_000 {
                format!(" (#{parent_id})")
            } else {
                String::new()
            };
            let jump_hint = if quote_hovered { " [↗ Jump]" } else { "" };

            let left_prefix = format!("╭─ ↩ Reply to @{r_sender}{id_ref}");
            let fill_w =
                (body_w as usize).saturating_sub(left_prefix.width() + jump_hint.width() + 1);
            let mut top_spans = vec![
                Span::styled(
                    format!("{} ", glyphs::accent_bar()),
                    Style::default().fg(base_rail_color),
                ),
                Span::styled("╭─ ", Style::default().fg(theme.accent_self).bg(q_bg)),
                Span::styled(
                    "↩ Reply to ",
                    Style::default().fg(theme.gray_bright).bg(q_bg),
                ),
                Span::styled(
                    format!("@{r_sender}"),
                    Style::default()
                        .fg(theme.accent_self)
                        .bg(q_bg)
                        .add_modifier(Modifier::BOLD),
                ),
            ];
            if !id_ref.is_empty() {
                top_spans.push(Span::styled(
                    id_ref,
                    Style::default().fg(theme.accent_quantum).bg(q_bg),
                ));
            }
            if fill_w > 0 {
                top_spans.push(Span::styled(" ".repeat(fill_w), Style::default().bg(q_bg)));
            }
            if !jump_hint.is_empty() {
                top_spans.push(Span::styled(
                    jump_hint,
                    Style::default()
                        .fg(theme.accent_self)
                        .bg(q_bg)
                        .add_modifier(Modifier::BOLD),
                ));
            }
            flat_lines.push(Line::from(top_spans));

            // Row 2 of Quoted Reply Card: `┃ │  "Quoted original text..."`
            let max_snip = (body_w as usize).saturating_sub(7);
            let snip = truncate_width(r_snippet, max_snip);
            let pad_snip = (body_w as usize).saturating_sub(6 + snip.width());
            flat_lines.push(Line::from(vec![
                Span::styled(
                    format!("{} ", glyphs::accent_bar()),
                    Style::default().fg(base_rail_color),
                ),
                Span::styled("│ ", Style::default().fg(theme.accent_self).bg(q_bg)),
                Span::styled(
                    format!("\"{snip}\""),
                    Style::default()
                        .fg(theme.text_secondary)
                        .bg(q_bg)
                        .add_modifier(Modifier::ITALIC),
                ),
                Span::styled(" ".repeat(pad_snip), Style::default().bg(q_bg)),
            ]));

            reply_card_span = Some((parent_id, quote_start, flat_lines.len()));
        }

        // Header line: `┃ Sender [↩ REPLY] #id [DM] [◈ ANON ✓] [◆ PIN] [◷ 30s]          HH:MM`
        let mut header_spans: Vec<Span<'static>> = vec![
            Span::styled(
                format!("{} ", glyphs::accent_bar()),
                Style::default().fg(rail_color_for(0)),
            ),
            Span::styled(
                display_sender,
                Style::default()
                    .fg(header_fg)
                    .bg(header_bg)
                    .add_modifier(Modifier::BOLD),
            ),
        ];

        if is_reply {
            header_spans.push(Span::raw(" "));
            header_spans.push(Span::styled(
                " ↩ REPLY ",
                Style::default()
                    .fg(theme.accent_self)
                    .bg(theme.bg_highlight)
                    .add_modifier(Modifier::BOLD),
            ));
        }

        if is_replied_parent {
            header_spans.push(Span::raw(" "));
            header_spans.push(Span::styled(
                " ◄ REPLIED TO ",
                Style::default()
                    .fg(theme.bg_base)
                    .bg(theme.accent_quantum)
                    .add_modifier(Modifier::BOLD),
            ));
        }

        if mentions_me {
            header_spans.push(Span::raw(" "));
            header_spans.push(Span::styled(
                " @ YOU ",
                Style::default()
                    .fg(theme.bg_base)
                    .bg(theme.accent_warning)
                    .add_modifier(Modifier::BOLD),
            ));
        }

        if msg.kind == MessageKind::DirectMessage {
            header_spans.push(Span::styled(
                " DM",
                Style::default()
                    .fg(theme.accent_dm)
                    .add_modifier(Modifier::BOLD),
            ));
        } else if msg.kind == MessageKind::DuressAlert {
            header_spans.push(Span::styled(
                " ! DURESS",
                Style::default()
                    .fg(theme.accent_error)
                    .add_modifier(Modifier::BOLD),
            ));
        } else if msg.kind == MessageKind::AnonRing {
            header_spans.push(Span::styled(
                " ◈ ANON · RING ✓",
                Style::default()
                    .fg(theme.accent_quantum)
                    .add_modifier(Modifier::BOLD),
            ));
        }

        if is_pinned {
            header_spans.push(Span::styled(
                format!(" {} PIN", glyphs::diamond_filled()),
                Style::default()
                    .fg(theme.accent_warning)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        if !id_tag.is_empty() {
            header_spans.push(Span::styled(id_tag, Style::default().fg(theme.gray_dim)));
        }
        if let Some(ttl) = ttl_badge {
            header_spans.push(Span::styled(
                ttl,
                Style::default()
                    .fg(theme.accent_warning)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        if !read_badge.is_empty() {
            header_spans.push(Span::styled(
                read_badge,
                Style::default().fg(theme.accent_self),
            ));
        }

        if show_ts {
            let left_w: usize = header_spans.iter().map(|s| s.content.width()).sum();
            let approx_screen_y = flat_lines
                .len()
                .checked_sub(app.scroll_offset)
                .map(|rel| content_area.y + rel as u16);
            let hovered = mouse_pos.is_some_and(|(mx, my)| {
                approx_screen_y == Some(my) && mx >= content_area.x && mx < content_area.right()
            });
            let ts_str = if hovered { full_ts } else { short_ts };
            let gap = (inner_w as usize).saturating_sub(left_w + ts_str.width());
            if gap > 1 {
                header_spans.push(Span::raw(" ".repeat(gap)));
                header_spans.push(Span::styled(
                    ts_str,
                    Style::default().fg(if hovered {
                        theme.gray_bright
                    } else {
                        theme.gray_dim
                    }),
                ));
            }
        }
        flat_lines.push(Line::from(header_spans));

        // Body lines with left vertical accent rail `┃ ` + `@mention` tag highlighting
        for (body_row, body_line) in rendered_body.iter().enumerate() {
            let mut spans = Vec::with_capacity(body_line.spans.len() + 1);
            let rail_c = if mentions_me {
                theme.accent_warning
            } else if msg.kind == MessageKind::System {
                blend_color(theme.bg_base, base_rail_color, 0.55).unwrap_or(base_rail_color)
            } else {
                rail_color_for(body_row as u16 + 1)
            };
            spans.push(Span::styled(
                format!("{} ", glyphs::accent_bar()),
                Style::default().fg(rail_c),
            ));
            for sp in &body_line.spans {
                spans.extend(highlight_mentions_in_span(sp, &my_name, theme));
            }
            flat_lines.push(Line::from(spans));
        }

        // Reaction chips row
        if !msg.reactions.is_empty() {
            let mut r_spans =
                vec![Span::styled(
                    format!("{} ", glyphs::accent_bar()),
                    Style::default()
                        .fg(blend_color(theme.bg_base, base_rail_color, 0.45)
                            .unwrap_or(theme.gray_dim)),
                )];
            let mut sorted: Vec<(&String, &Vec<String>)> = msg.reactions.iter().collect();
            sorted.sort_by(|a, b| a.0.cmp(b.0));
            for (emoji, users) in sorted {
                r_spans.push(Span::styled(
                    format!(" {} {} ", emoji, users.len()),
                    Style::default()
                        .fg(theme.text_primary)
                        .bg(theme.bg_highlight),
                ));
                r_spans.push(Span::raw(" "));
            }
            flat_lines.push(Line::from(r_spans));
        }

        let end_row = flat_lines.len();
        msg_spans.push((msg_idx, start_row, end_row, reply_card_span));

        if !compact {
            flat_lines.push(Line::from(""));
        }
    }

    let total_lines = flat_lines.len();
    let viewport_lines = content_area.height as usize;
    app.hit_areas.chat_total_lines = total_lines.min(u16::MAX as usize) as u16;
    app.hit_areas.chat_viewport_lines = viewport_lines.min(u16::MAX as usize) as u16;

    let max_scroll = total_lines.saturating_sub(viewport_lines);

    // Keep selected message cleanly in view (and restore follow_tail when everything fits!)
    if let Some(sel_msg) = app.selected_msg_index {
        if let Some(&(_, start_row, _, _)) = msg_spans.iter().find(|(idx, _, _, _)| *idx == sel_msg)
        {
            if start_row < app.scroll_offset || start_row >= app.scroll_offset + viewport_lines {
                app.scroll_offset = start_row.saturating_sub(viewport_lines / 3).min(max_scroll);
            }
            if max_scroll > 0 {
                app.follow_tail = false;
            }
        }
    } else if max_scroll == 0 {
        app.scroll_offset = 0;
        app.follow_tail = true;
    } else if app.follow_tail {
        app.scroll_offset = max_scroll;
    } else if app.scroll_offset > max_scroll {
        app.scroll_offset = max_scroll;
    }

    // Paint visible slice directly into buffer
    let buf = f.buffer_mut();
    for vis_row in 0..viewport_lines {
        let line_idx = app.scroll_offset + vis_row;
        let Some(line) = flat_lines.get(line_idx) else {
            break;
        };
        let y = content_area.y + vis_row as u16;
        buf.set_line(inner_x, y, line, inner_w);
    }

    // Record exact visible screen Rects for every rendered message AND every clickable reply quote card!
    for &(msg_idx, start_row, end_row, reply_card) in &msg_spans {
        if let Some((parent_id, q_start, q_end)) = reply_card {
            if q_end > app.scroll_offset && q_start < app.scroll_offset + viewport_lines {
                let q_top = q_start.saturating_sub(app.scroll_offset) as u16;
                let q_bot = q_end.saturating_sub(app.scroll_offset).min(viewport_lines) as u16;
                let q_h = q_bot.saturating_sub(q_top).max(1);
                let q_rect = Rect {
                    x: inner_x,
                    y: content_area.y + q_top,
                    width: inner_w,
                    height: q_h.min(content_area.height.saturating_sub(q_top)),
                };
                app.hit_areas.reply_jump_rects.push((parent_id, q_rect));
            }
        }

        if end_row > app.scroll_offset && start_row < app.scroll_offset + viewport_lines {
            let vis_top = start_row.saturating_sub(app.scroll_offset) as u16;
            let vis_bot = end_row
                .saturating_sub(app.scroll_offset)
                .min(viewport_lines) as u16;
            let box_h = vis_bot.saturating_sub(vis_top).max(1);
            let rect = Rect {
                x: content_area.x,
                y: content_area.y + vis_top,
                width: content_area.width,
                height: box_h.min(content_area.height.saturating_sub(vis_top)),
            };
            app.hit_areas.message_rects.push((msg_idx, rect));

            if app.selected_msg_index == Some(msg_idx) {
                let (is_pinned, is_own_msg, has_file_offer) = app
                    .messages
                    .get(msg_idx)
                    .map(|m| {
                        let own = (m.sender == my_name || m.sender.starts_with("You -> "))
                            && m.kind != MessageKind::System
                            && m.kind != MessageKind::AnonRing;
                        (
                            app.pinned_ids.contains(&m.id),
                            own,
                            m.file_offer_id.is_some(),
                        )
                    })
                    .unwrap_or((false, false, false));
                let sel_rect = Rect {
                    height: rect
                        .height
                        .max(2)
                        .min(content_area.height.saturating_sub(vis_top)),
                    ..rect
                };
                app.hit_areas.selection_pills = render_selection_box_overlay(
                    sel_rect,
                    buf,
                    theme,
                    is_pinned,
                    is_own_msg,
                    has_file_offer,
                    app.mouse_pos,
                );
            }
        }
    }

    // Render smooth Grok-Build sub-cell Unicode scrollbar
    render_scrollbar(
        buf,
        sb_area,
        total_lines.min(u16::MAX as usize) as u16,
        viewport_lines.min(u16::MAX as usize) as u16,
        app.scroll_offset.min(u16::MAX as usize) as u16,
        app.follow_tail,
        theme,
    );
}

fn render_activity_strip(f: &mut Frame, app: &AppState, area: Rect, theme: &Theme) {
    if area.height == 0 || area.width < 8 {
        return;
    }
    let mut spans: Vec<Span> = vec![Span::raw(" ")];

    if let Some(sel_idx) = app.selected_msg_index {
        if !app.inline_search_open {
            let (has_parent, is_own, has_offer) = app
                .messages
                .get(sel_idx)
                .map(|m| {
                    let own = (m.sender == app.username || m.sender.starts_with("You -> "))
                        && m.kind != MessageKind::System
                        && m.kind != MessageKind::AnonRing;
                    (m.reply_to.is_some(), own, m.file_offer_id.is_some())
                })
                .unwrap_or((false, false, false));
            spans.push(Span::styled(
                " MSG ACTION ",
                Style::default()
                    .fg(theme.bg_base)
                    .bg(theme.accent_self)
                    .add_modifier(Modifier::BOLD),
            ));
            let accept_hint = if has_offer { " · a Accept" } else { "" };
            let parent_hint = if has_parent { " · g Parent" } else { "" };
            let own_hint = if is_own { " · e Edit · x Del" } else { "" };
            spans.push(Span::styled(
                format!("  ↑/↓ step{accept_hint} · y Copy · r Reply{parent_hint}{own_hint} · p Pin · o Inspect · v Verify · Esc composer"),
                Style::default().fg(theme.gray_bright),
            ));
        }
    } else if app.is_searching && !app.inline_search_open {
        let match_info = if app.search_matches.is_empty() {
            "0 matches".to_string()
        } else {
            format!(
                "{}/{} matches",
                app.current_match_index.map(|i| i + 1).unwrap_or(0),
                app.search_matches.len()
            )
        };
        spans.push(Span::styled(
            format!(" SEARCH '{}' ", app.search_query),
            Style::default()
                .fg(theme.bg_base)
                .bg(theme.accent_warning)
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(
            format!("  {}  (n/N jump · Ctrl+F edit · Esc clear)", match_info),
            Style::default().fg(theme.gray_bright),
        ));
    } else if !app.follow_tail
        && app.hit_areas.chat_total_lines > app.hit_areas.chat_viewport_lines
        && !app.active_room_message_indices().is_empty()
    {
        spans.push(Span::styled(
            " ⇣ Scrolled up ",
            Style::default()
                .fg(theme.accent_warning)
                .bg(theme.bg_highlight)
                .add_modifier(Modifier::BOLD),
        ));
        spans.push(Span::styled(
            "  Press End or scroll down to resume live tail",
            Style::default().fg(theme.gray),
        ));
    }

    let para = Paragraph::new(Line::from(spans)).style(Style::default().bg(theme.bg_base));
    f.render_widget(para, area);
}

pub fn draw_file_browser(f: &mut Frame, app: &mut AppState, area: Rect) -> ModalHitAreas {
    let theme = app.theme;
    let for_vault = matches!(
        app.active_modal,
        ActiveModal::FileBrowser { for_vault: true }
    );
    let title = if for_vault {
        format!("Store in Vault · {}", app.current_dir.to_string_lossy())
    } else {
        format!("Send File · {}", app.current_dir.to_string_lossy())
    };
    let footer = &[
        ("↑/↓", "navigate"),
        (
            "Enter",
            if for_vault {
                "encrypt & store"
            } else {
                "select file"
            },
        ),
        ("Esc", "cancel"),
    ];

    let Some(frame) = render_modal_window(f.buffer_mut(), area, &title, footer, 66, 68, &theme)
    else {
        return ModalHitAreas::default();
    };

    let items: Vec<ListItem> = app
        .dir_entries
        .iter()
        .map(|path| {
            let is_parent = path == Path::new("..");
            let name = if is_parent {
                ".. (parent directory)".to_string()
            } else {
                path.file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.to_string_lossy().to_string())
            };
            let is_dir = is_parent || path.is_dir();
            let icon = if is_dir { "▸ " } else { "  " };
            let style = if is_dir {
                Style::default()
                    .fg(theme.accent_self)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.text_primary)
            };

            ListItem::new(Line::from(vec![
                Span::styled(icon, Style::default().fg(theme.gray_bright)),
                Span::styled(name, style),
            ]))
        })
        .collect();

    let list = List::new(items)
        .style(Style::default().bg(theme.bg_base))
        .highlight_style(
            Style::default()
                .bg(theme.bg_visual)
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol(glyphs::prompt_arrow());

    f.render_stateful_widget(list, frame.content, &mut app.browser_state);
    frame.hits
}

/// Compact Pinned Messages Drawer modal opened by clicking `◆ N pinned` in the Room Header or `/pins`.
pub fn draw_pinned_drawer(f: &mut Frame, app: &mut AppState, area: Rect) -> ModalHitAreas {
    app.hit_areas.pinned_row_rects.clear();
    let theme = app.theme;
    let room_name = app.active_target.display_name();
    let pinned: Vec<(u64, String, String, String)> = app
        .active_room_pinned_messages()
        .into_iter()
        .map(|(_, m)| {
            let ts = m
                .timestamp
                .with_timezone(&Local)
                .format("%H:%M")
                .to_string();
            let snippet = m.content.replace('\n', " ");
            (m.id, m.sender.clone(), ts, snippet)
        })
        .collect();

    let title = format!("Pinned Messages · {} ({})", room_name, pinned.len());
    let footer = &[
        ("↑/↓", "select"),
        ("Enter", "jump"),
        ("u", "unpin"),
        ("Esc", "close"),
    ];
    let Some(frame) = render_modal_window(f.buffer_mut(), area, &title, footer, 72, 68, &theme)
    else {
        return ModalHitAreas::default();
    };
    let inner = frame.content;
    if inner.height == 0 || inner.width < 16 {
        return frame.hits;
    }

    let buf = f.buffer_mut();
    if pinned.is_empty() {
        buf.set_span(
            inner.x,
            inner.y,
            &Span::styled(
                "  No pinned messages in this room yet. Select a message and press 'p' to pin it.",
                Style::default().fg(theme.gray).bg(theme.bg_base),
            ),
            inner.width,
        );
        return frame.hits;
    }

    let sel = app
        .pinned_drawer_selected
        .min(pinned.len().saturating_sub(1));
    app.pinned_drawer_selected = sel;
    let vis = inner.height as usize;
    let scroll = sel
        .saturating_sub(vis / 2)
        .min(pinned.len().saturating_sub(vis));
    let mouse_pos = app.mouse_pos;

    for (idx, (mid, sender, ts, snippet)) in pinned.iter().enumerate().skip(scroll).take(vis) {
        let y = inner.y + (idx - scroll) as u16;
        let row_rect = Rect {
            x: inner.x,
            y,
            width: inner.width,
            height: 1,
        };
        app.hit_areas.pinned_row_rects.push((*mid, row_rect));

        let is_sel = idx == sel;
        let hovered =
            mouse_pos.is_some_and(|(mx, my)| my == y && mx >= row_rect.x && mx < row_rect.right());
        let bg = if is_sel {
            theme.bg_visual
        } else if hovered {
            theme.bg_hover
        } else {
            theme.bg_base
        };
        buf.set_style(row_rect, Style::default().bg(bg));

        let prefix = if is_sel { " ▸ " } else { "   " };
        let id_str = format!("#{mid} ");
        let sender_str = format!("@{sender} ");
        let ts_str = format!("{ts} ");
        let fixed_w = prefix.width() + id_str.width() + sender_str.width() + ts_str.width() + 2;
        let snip_disp = truncate_width(snippet, (inner.width as usize).saturating_sub(fixed_w));

        let line = Line::from(vec![
            Span::styled(
                prefix,
                Style::default()
                    .fg(theme.accent_warning)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(ts_str, Style::default().fg(theme.gray).bg(bg)),
            Span::styled(
                id_str,
                Style::default()
                    .fg(theme.accent_quantum)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                sender_str,
                Style::default()
                    .fg(theme.accent_self)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                snip_disp,
                Style::default()
                    .fg(if is_sel {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    })
                    .bg(bg),
            ),
        ]);
        buf.set_line(row_rect.x, y, &line, row_rect.width);
    }

    frame.hits
}

/// Returns true if `content` contains a standalone `@username` tag (case-insensitive).
pub fn content_mentions_user(content: &str, username: &str) -> bool {
    if username.is_empty() {
        return false;
    }
    let needle = format!("@{}", username.to_lowercase());
    let lower = content.to_lowercase();
    for (idx, _) in lower.match_indices(&needle) {
        let before_ok = idx == 0
            || !lower[..idx]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-');
        let end = idx + needle.len();
        let after_ok = end == lower.len()
            || !lower[end..]
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-');
        if before_ok && after_ok {
            return true;
        }
    }
    false
}

/// Highlight `@username` tags inside a rendered body span:
/// - `@<my_username>` -> high-contrast warning mention pill (`@you`)
/// - `@<other_peer>`  -> crisp accent-colored mention (`@peer`)
fn highlight_mentions_in_span(
    span: &Span<'static>,
    my_name: &str,
    theme: &Theme,
) -> Vec<Span<'static>> {
    let text = span.content.as_ref();
    if !text.contains('@') {
        return vec![span.clone()];
    }

    let mut out: Vec<Span<'static>> = Vec::new();
    let bytes = text.as_bytes();
    let mut cursor = 0usize;
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b'@' {
            let before_ok = i == 0
                || !text[..i]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-');
            if before_ok {
                let mut end = i + 1;
                for ch in text[i + 1..].chars() {
                    if ch.is_alphanumeric() || ch == '_' || ch == '-' || ch == '.' {
                        end += ch.len_utf8();
                    } else {
                        break;
                    }
                }
                if end > i + 1 {
                    if i > cursor {
                        out.push(Span::styled(text[cursor..i].to_string(), span.style));
                    }
                    let mention = &text[i..end];
                    let handle = &mention[1..];
                    let is_self_mention =
                        !my_name.is_empty() && handle.eq_ignore_ascii_case(my_name);
                    let m_style = if is_self_mention {
                        Style::default()
                            .fg(theme.bg_base)
                            .bg(theme.accent_warning)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default()
                            .fg(theme.accent_self)
                            .bg(theme.bg_highlight)
                            .add_modifier(Modifier::BOLD)
                    };
                    out.push(Span::styled(mention.to_string(), m_style));
                    cursor = end;
                    i = end;
                    continue;
                }
            }
        }
        i += text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
    }

    if cursor < text.len() {
        out.push(Span::styled(text[cursor..].to_string(), span.style));
    }
    if out.is_empty() {
        out.push(span.clone());
    }
    out
}
