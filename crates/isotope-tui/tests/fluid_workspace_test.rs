//! Comprehensive Ratatui `TestBackend` snapshot & layout verification suite for
//! ISOTOPE v6.1 Fluid Workspace UI & Unified Shortcuts Redesign.

use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::Terminal;

use isotope_tui::ui::render::draw_ui;
use isotope_tui::ui::widgets::settings_modal::{step_setting, SettingRow, SETTINGS_COUNT};
use isotope_tui::ui::widgets::vault_preview::{VaultPreviewMode, VaultPreviewState};
use isotope_tui::ui::{
    ActiveModal, AppState, ConversationTarget, GraphicsMode, MessageKind, SearchScope,
    SidebarMode, Tab, ThemeKind,
};

fn buffer_text(buf: &Buffer) -> String {
    let area = buf.area;
    let mut out = String::new();
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            out.push_str(buf[(x, y)].symbol());
        }
        out.push('\n');
    }
    out
}

