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

