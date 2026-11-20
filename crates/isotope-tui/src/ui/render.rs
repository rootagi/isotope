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
    f.buffer_mut().set_style(full, Style::default().bg(theme.bg_base));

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

