use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::Style;
use ratatui::Frame;

use crate::ui::app::{ActiveModal, AppState, MessageKind, SidebarMode, Tab};
use crate::ui::widgets::{
    chat, dashboard,
    fps_hud::{render_fps_hud, render_sticky_header},
    help_overlay,
    history_search::render_history_search,
    modal_window::ModalHitAreas,
    palette::render_command_palette,
    selection_box::render_message_inspect_modal,
    settings_modal,
    shortcuts_bar::render_shortcuts_bar,
    sidebar, status_bar,
    timeline::{render_timeline_rail, TimelineMarkerKind, TimelineTick},
    vault,
    vault_preview::{render_safety_verify_modal, render_vault_preview_modal},
};

/// Render the entire ISOTOPE Grok-Build-inspired interface.
/// Returns the desired terminal cursor position `(x, y)` if an input box is focused.
pub fn draw_ui(f: &mut Frame, app: &mut AppState) -> Option<(u16, u16)> {
    let full = f.area();
    let theme = app.theme;

    // Base canvas fill
    f.buffer_mut()
        .set_style(full, Style::default().bg(theme.bg_base));

    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // Top header bar (tabs + status + cipher + clock)
            Constraint::Min(5),    // Main workspace
            Constraint::Length(1), // Bottom Grok-Build ShortcutsBar
        ])
        .split(full);

    // 1. Top Header Bar
    status_bar::draw_top_bar(f, app, root[0]);

    // 2. Active Workspace
    let mut cursor_pos = None;
    match app.current_tab {
        Tab::Comms => {
            let show_sidebar = match app.settings.sidebar_mode {
                SidebarMode::Shown => root[1].width >= 54,
                SidebarMode::Hidden => false,
                SidebarMode::Auto => root[1].width >= 96,
            };
            app.sidebar_visible_last_frame = show_sidebar;

            if show_sidebar {
                let sidebar_w = (root[1].width / 5).clamp(22, 28);
                let panes = Layout::default()
                    .direction(Direction::Horizontal)
                    .constraints([Constraint::Length(sidebar_w), Constraint::Min(30)])
                    .split(root[1]);
                sidebar::draw(f, app, panes[0]);
                cursor_pos = chat::draw(f, app, panes[1]);
            } else {
                app.hit_areas.channel_rects.clear();
                app.hit_areas.channel_close_rects.clear();
                app.hit_areas.dm_rects.clear();
                app.hit_areas.peer_rects.clear();
                app.hit_areas.join_channel_btn = None;
                cursor_pos = chat::draw(f, app, root[1]);
            }
        }
        Tab::Vault => {
            vault::draw(f, app, root[1]);
        }
        Tab::Intel => {
            dashboard::draw(f, app, root[1]);
        }
    }

    // 2.5 Floating Sticky Room Header (when scrolled up in Comms) + Vertical Timeline Tick Rail
    if app.current_tab == Tab::Comms {
        let room_indices = app.active_room_message_indices();
        if !room_indices.is_empty() {
            let chat_area = app.hit_areas.chat_area;
            let room_pinned = room_indices
                .iter()
                .filter(|&&i| {
                    app.messages
                        .get(i)
                        .is_some_and(|m| app.pinned_ids.contains(&m.id))
                })
                .count();
            if !app.follow_tail
                && app.scroll_offset > 0
                && app.hit_areas.chat_total_lines > app.hit_areas.chat_viewport_lines
                && !app.inline_search_open
                && chat_area.height >= 4
            {
                let room_lbl = app.active_target.display_name();
                render_sticky_header(
                    chat_area,
                    f.buffer_mut(),
                    &theme,
                    &room_lbl,
                    &app.encryption_level,
                    room_pinned,
                );
            }
            if chat_area.width >= 36 && chat_area.height >= 6 {
                let rail_rect = ratatui::layout::Rect {
                    x: chat_area.right().saturating_sub(2),
                    y: chat_area.y + 1,
                    width: 2,
                    height: chat_area.height.saturating_sub(2),
                };
                let ticks: Vec<TimelineTick> = room_indices
                    .iter()
                    .filter_map(|&idx| app.messages.get(idx).map(|m| (idx, m)))
                    .map(|(idx, m)| {
                        let kind = if app.pinned_ids.contains(&m.id) {
                            TimelineMarkerKind::Pinned
                        } else if m.kind == MessageKind::AnonRing {
                            TimelineMarkerKind::AnonRing
                        } else if m.kind == MessageKind::DuressAlert {
                            TimelineMarkerKind::Alert
                        } else if m.content.contains("FILE OFFER") {
                            TimelineMarkerKind::FileOffer
                        } else {
                            TimelineMarkerKind::Standard
                        };
                        TimelineTick {
                            message_idx: idx,
                            kind,
                        }
                    })
                    .collect();
                render_timeline_rail(
                    rail_rect,
                    f.buffer_mut(),
                    &theme,
                    &ticks,
                    app.selected_msg_index,
                );
            }
        }
    }

    // 2.6 Optional `/debug fps` Render Telemetry HUD
    if app.show_fps_hud || app.settings.show_fps_hud {
        render_fps_hud(full, f.buffer_mut(), &theme, &app.frame_telemetry);
    }

    // 3. Bottom ShortcutsBar (with double-press confirmation support)
    let hints: &[(&str, &str)] = match app.current_tab {
        Tab::Comms => &[
            ("Enter", "send"),
            ("Ctrl+K", "switch"),
            ("Ctrl+F", "search"),
            ("Ctrl+E", "anon"),
            ("Ctrl+B", "sidebar"),
            ("Ctrl+/", "help"),
            ("Ctrl+L", "lock"),
        ],
        Tab::Vault => &[
            ("↑/↓", "preview"),
            ("m", "mode"),
            ("a", "add"),
            ("Enter", "extract"),
            ("d", "shred"),
            ("/", "filter"),
            ("Ctrl+L", "lock"),
        ],
        Tab::Intel => &[
            ("Alt+1", "comms"),
            ("Alt+2", "vault"),
            ("Ctrl+K", "switch"),
            ("Ctrl+,", "settings"),
            ("Ctrl+L", "lock"),
            ("Ctrl+C", "quit"),
        ],
    };

    let pending_kind = app.pending_confirm.map(|(k, _)| k);
    let right_hint = format!(
        "{} · {}",
        app.settings.theme_kind.display_name(),
        app.status
    );
    render_shortcuts_bar(
        f.buffer_mut(),
        root[2],
        &theme,
        hints,
        pending_kind,
        Some(&right_hint),
    );

    // 4. Floating Modal Overlays (dim backdrop + ModalWindow chrome)
    app.hit_areas.modal_hits = match app.active_modal {
        ActiveModal::None => ModalHitAreas::default(),
        ActiveModal::Help => {
            cursor_pos = None;
            help_overlay::draw(f.buffer_mut(), full, app)
        }
        ActiveModal::Settings => {
            cursor_pos = None;
            settings_modal::draw(f.buffer_mut(), full, app)
        }
        ActiveModal::FileBrowser { .. } => {
            cursor_pos = None;
            chat::draw_file_browser(f, app, full)
        }
        ActiveModal::CommandPalette => {
            cursor_pos = None;
            render_command_palette(&app.palette, full, f.buffer_mut(), &theme)
        }
        ActiveModal::HistorySearch => {
            cursor_pos = None;
            render_history_search(&app.history_search, full, f.buffer_mut(), &theme)
        }
        ActiveModal::MessageInspect => {
            cursor_pos = None;
            if let Some(m) = app
                .selected_msg_index
                .and_then(|i| app.messages.get(i))
                .or_else(|| app.messages.last())
            {
                let meta = format!(
                    "{} · id #{} · {}",
                    m.timestamp
                        .with_timezone(&chrono::Local)
                        .format("%Y-%m-%d %H:%M:%S"),
                    m.id,
                    m.target.display_name()
                );
                render_message_inspect_modal(
                    "Message Inspector (Markdown · LaTeX · Code)",
                    &m.sender,
                    &meta,
                    &m.content,
                    app.inspect_scroll,
                    full,
                    f.buffer_mut(),
                    &theme,
                )
            } else {
                ModalHitAreas::default()
            }
        }
        ActiveModal::VaultPreview => {
            cursor_pos = None;
            if let Some(ref prev) = app.vault_preview {
                render_vault_preview_modal(prev, full, f.buffer_mut(), &theme)
            } else {
                ModalHitAreas::default()
            }
        }
        ActiveModal::SafetyVerify => {
            cursor_pos = None;
            if let Some(ref sv) = app.safety_verify {
                render_safety_verify_modal(sv, full, f.buffer_mut(), &theme)
            } else {
                ModalHitAreas::default()
            }
        }
        ActiveModal::PinnedDrawer => {
            cursor_pos = None;
            chat::draw_pinned_drawer(f, app, full)
        }
    };

    cursor_pos
}
