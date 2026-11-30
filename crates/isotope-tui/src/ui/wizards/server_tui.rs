//! Grok-Build-Styled `isotope server` Setup Wizard & Live Zero-Knowledge Operations Dashboard.
//!
//! Features:
//! - Razor-sharp supersampled 2×4 HD Braille ISOTOPE Logo with diagonal metallic shimmer
//! - Minimal monochrome geometric glyphs only (`●`, `○`, `◆`, `◈`, `✓`, `✗`, `▸`, `┃`, `!`)
//! - Colored Markdown Operations Log Stream rendered via `isotope-markdown` + smooth grapheme reveal
//! - Instant drag-to-select copy (`DragSelection`) + one-click / one-key Hub Invite/Endpoint/FP copy
//! - Full bracketed paste & `Ctrl+V` clipboard support in Setup fields
//! - Native Wayland/X11 + OSC 52 clipboard integration + floating Grok-Build Toasts & ShortcutsBar

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::Result;
use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use qrcode::{EcLevel, QrCode};
use ratatui::backend::CrosstermBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Direction, Flex, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Widget, Wrap};
use ratatui::Terminal;
use syntect::highlighting::ThemeSet;
use syntect::parsing::SyntaxSet;

use isotope_crypto::{validate_password, Identity};
use isotope_protocol::WireMessage;
use isotope_server::state::ClientOut;
use isotope_server::{set_tui_stdout_suppressed, spawn_hub, HubConfig, HubHandle};

use crate::ui::color::{blend_color, dim_area};
use crate::ui::selection::DragSelection;
use crate::ui::smooth_text::{MessageReveal, RevealMode};
use crate::ui::terminal::{
    copy_to_clipboard, probe_terminal_caps, read_from_clipboard, GraphicsMode,
};
use crate::ui::theme::{Theme, ThemeKind};
use crate::ui::widgets::logo::render_logo_adaptive;
use crate::ui::widgets::scrollbar::{render_scrollbar, split_area_for_scrollbar};
use crate::ui::widgets::shortcuts_bar::{render_shortcuts_bar, PendingConfirmKind};
use crate::ui::widgets::slash_dropdown::truncate_width;
use crate::ui::widgets::toast::{render_toast, Toast, ToastLevel};
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerTuiMode {
    Setup,
    Dashboard,
}

/// Smooth-revealing colored Markdown entry inside the Server Operations Stream.
pub struct ServerStreamEntry {
    pub timestamp: String,
    pub icon: String,
    pub level: String,
    pub markdown: String,
    pub reveal: MessageReveal,
}

#[derive(Debug, Default, Clone)]
struct CopyHitAreas {
    endpoint_row: Option<Rect>,
    fp_row: Option<Rect>,
    invite_row: Option<Rect>,
}

pub struct ServerWizardState {
    pub mode: ServerTuiMode,
    pub data_dir: PathBuf,
    pub theme_kind: ThemeKind,
    pub graphics_mode: GraphicsMode,
    pub tick: u64,

    // Setup form fields
    pub focus: usize, // 0=exposure, 1=bind, 2=port, 3=channel, 4=admin_fp, 5=password
    pub exposure_idx: usize, // 0=Tor Auto-Onion (9051), 1=Localhost Manual Tor, 2=Direct LAN
    pub bind_addr: String,
    pub port_str: String,
    pub default_channel: String,
    pub admin_fp: String,
    pub server_password: String,
    pub tor_control_addr: String,

    // Running Hub Dashboard state
    pub hub: Option<HubHandle>,
    pub selected_user: usize,
    pub show_qr: bool,
    pub pending_quit: Option<Instant>,
    pub toast: Option<Toast>,
    pub drag_selection: DragSelection,
    copy_hits: CopyHitAreas,

    // Smooth-revealing colored Markdown log stream
    pub stream: Vec<ServerStreamEntry>,
    synced_log_count: usize,
    pub log_scroll: usize,
    pub follow_tail: bool,
    syntax_set: SyntaxSet,
    theme_set: ThemeSet,
}

