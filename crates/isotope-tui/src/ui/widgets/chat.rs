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

