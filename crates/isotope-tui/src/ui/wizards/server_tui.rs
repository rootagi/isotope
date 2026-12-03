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

impl ServerWizardState {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            mode: ServerTuiMode::Setup,
            data_dir,
            theme_kind: ThemeKind::Auto,
            graphics_mode: GraphicsMode::Auto,
            tick: 0,
            focus: 0,
            exposure_idx: 0,
            bind_addr: "127.0.0.1".into(),
            port_str: "7878".into(),
            default_channel: "general".into(),
            admin_fp: String::new(),
            server_password: String::new(),
            tor_control_addr: "127.0.0.1:9051".into(),
            hub: None,
            selected_user: 0,
            show_qr: false,
            pending_quit: None,
            toast: None,
            drag_selection: DragSelection::default(),
            copy_hits: CopyHitAreas::default(),
            stream: Vec::new(),
            synced_log_count: 0,
            log_scroll: 0,
            follow_tail: true,
            syntax_set: SyntaxSet::load_defaults_newlines(),
            theme_set: ThemeSet::load_defaults(),
        }
    }

    pub fn server_id_path(&self) -> PathBuf {
        self.data_dir.join("server.id")
    }

    pub fn show_toast(&mut self, msg: impl Into<String>, level: ToastLevel) {
        self.toast = Some(Toast::new(msg.into(), level, Duration::from_secs(3)));
    }

    /// Handle bracketed paste or `Ctrl+V` in Server Setup form.
    pub fn handle_paste(&mut self, raw: &str) {
        if self.mode != ServerTuiMode::Setup {
            return;
        }
        let clean: String = raw.replace(['\r', '\n'], "").trim().to_string();
        if clean.is_empty() {
            return;
        }
        match self.focus {
            1 => {
                self.bind_addr.push_str(&clean);
                self.bind_addr.truncate(64);
            }
            2 => {
                for c in clean.chars().filter(|c| c.is_ascii_digit()) {
                    if self.port_str.len() < 5 {
                        self.port_str.push(c);
                    }
                }
            }
            3 => {
                for c in clean.chars().filter(|c| !c.is_whitespace()) {
                    if self.default_channel.len() < 48 {
                        self.default_channel.push(c);
                    }
                }
            }
            4 => {
                for c in clean.chars().filter(|c| !c.is_whitespace()) {
                    if self.admin_fp.len() < 96 {
                        self.admin_fp.push(c);
                    }
                }
            }
            5 => {
                for c in clean.chars() {
                    if self.server_password.len() < 128 {
                        self.server_password.push(c);
                    }
                }
            }
            _ => {}
        }
        self.show_toast(format!("Pasted {} chars", clean.chars().count()), ToastLevel::Info);
    }

    /// Pull newly arrived events from `ServerState::event_log` into the smooth-revealing Markdown stream.
    pub fn sync_and_tick_stream(&mut self) {
        if let Some(ref hub) = self.hub {
            if let Ok(log) = hub.state.event_log.lock() {
                if log.len() > self.synced_log_count {
                    for entry in log.iter().skip(self.synced_log_count) {
                        let md = entry.detail.clone();
                        let reveal = MessageReveal::new(&md, RevealMode::Smooth, false);
                        self.stream.push(ServerStreamEntry {
                            timestamp: entry
                                .timestamp
                                .with_timezone(&chrono::Local)
                                .format("%H:%M:%S")
                                .to_string(),
                            icon: entry.icon.clone(),
                            level: entry.level.clone(),
                            markdown: md,
                            reveal,
                        });
                    }
                    self.synced_log_count = log.len();
                    if self.stream.len() > 400 {
                        let drop_n = self.stream.len() - 400;
                        self.stream.drain(..drop_n);
                    }
                }
            }
        }
        let now = Instant::now();
        for item in &mut self.stream {
            item.reveal.tick(RevealMode::Smooth, now);
        }
    }

    /// Render a compact Unicode half-block QR code for an `isotope://` invite URI.
    pub fn render_qr_lines(payload: &str) -> Vec<String> {
        let Ok(code) = QrCode::with_error_correction_level(payload.as_bytes(), EcLevel::L) else {
            return vec!["(QR generation unavailable)".into()];
        };
        let w = code.width();
        let colors = code.to_colors();
        let is_dark = |x: isize, y: isize| -> bool {
            if x < 0 || y < 0 || x >= w as isize || y >= w as isize {
                false
            } else {
                colors[(y as usize) * w + (x as usize)] == qrcode::Color::Dark
            }
        };
        let mut lines = Vec::new();
        let mut y = -1isize;
        while y <= w as isize {
            let mut line = String::with_capacity(w + 2);
            for x in -1..=(w as isize) {
                let top = is_dark(x, y);
                let bot = is_dark(x, y + 1);
                line.push(match (top, bot) {
                    (true, true) => '█',
                    (true, false) => '▀',
                    (false, true) => '▄',
                    (false, false) => ' ',
                });
            }
            lines.push(line);
            y += 2;
        }
        lines
    }
}

/// Render either the Big-Logo Grok-Build Server Setup Wizard or the Live Operations Dashboard.
pub fn render_server_tui(state: &mut ServerWizardState, area: Rect, buf: &mut Buffer) {
    let theme = state.theme_kind.resolve();
    Clear.render(area, buf);
    Block::default()
        .style(Style::default().bg(theme.bg_base))
        .render(area, buf);

    match state.mode {
        ServerTuiMode::Setup => render_server_setup(state, area, buf, &theme),
        ServerTuiMode::Dashboard => render_server_dashboard(state, area, buf, &theme),
    }

    if let Some(ref toast) = state.toast {
        if !toast.is_expired() {
            let anchor = Rect::new(area.x, area.bottom().saturating_sub(1), area.width, 1);
            render_toast(buf, area, toast, anchor, &theme);
        }
    }
}

fn render_server_setup(state: &ServerWizardState, area: Rect, buf: &mut Buffer, theme: &Theme) {
    let logo_h: u16 = if area.height >= 34 { 11 } else { 7 };
    let [_, logo_slot, title_slot, card_slot, _] = Layout::vertical([
        Constraint::Min(0),
        Constraint::Length(logo_h),
        Constraint::Length(2),
        Constraint::Length(17.min(area.height.saturating_sub(logo_h + 5))),
        Constraint::Min(2),
    ])
    .flex(Flex::Center)
    .areas(area);

    let logo_w = (logo_h * 2 + 8).min(area.width.saturating_sub(4));
    let [_, logo_rect, _] = Layout::horizontal([
        Constraint::Min(0),
        Constraint::Length(logo_w),
        Constraint::Min(0),
    ])
    .flex(Flex::Center)
    .areas(logo_slot);
    render_logo_adaptive(logo_rect, buf, theme, theme.bg_base, state.graphics_mode);

    Paragraph::new(vec![
        Line::from(vec![
            Span::styled(
                "I S O T O P E   H U B",
                Style::default()
                    .fg(theme.text_primary)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("   v6.1.0", Style::default().fg(theme.accent_self)),
        ]),
        Line::from(Span::styled(
            "Zero-Knowledge Post-Quantum Relay · Tor v3 Auto-Onion · Blind E2EE Routing",
            Style::default().fg(theme.gray),
        )),
    ])
    .alignment(Alignment::Center)
    .render(title_slot, buf);

    let card_w = area.width.saturating_sub(6).min(84);
    let [_, card_rect, _] = Layout::horizontal([
        Constraint::Min(0),
        Constraint::Length(card_w),
        Constraint::Min(0),
    ])
    .flex(Flex::Center)
    .areas(card_slot);

    let border_col =
        blend_color(theme.bg_base, theme.accent_self, 0.55).unwrap_or(theme.accent_self);
    let block = Block::default()
        .title(Span::styled(
            " Configure & Launch ISOTOPE Hub ",
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_col))
        .style(Style::default().bg(theme.bg_dark));
    let inner = block.inner(card_rect);
    block.render(card_rect, buf);

    let exposure_lbl = match state.exposure_idx {
        0 => "◀ Auto-Provision Tor v3 .onion (ControlPort 9051) ▶",
        1 => "◀ Localhost Only (Manual Tor HiddenService) ▶",
        _ => "◀ Direct LAN / Localhost (0.0.0.0) ▶",
    };

    let row = |idx: usize, lbl: &str, val: &str, masked: bool| -> Line<'static> {
        let act = state.focus == idx;
        let shown = if masked {
            "•".repeat(val.chars().count())
        } else {
            val.to_string()
        };
        let val_style = if act {
            Style::default()
                .fg(theme.text_primary)
                .bg(theme.bg_highlight)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.text_secondary)
        };
        Line::from(vec![
            Span::styled(
                if act { "▸ " } else { "  " },
                Style::default()
                    .fg(theme.accent_self)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("{lbl:<20}"), Style::default().fg(theme.gray)),
            Span::styled(
                format!(" {shown}{} ", if act { "▏" } else { "" }),
                val_style,
            ),
        ])
    };

    let id_exists = state.server_id_path().exists();
    let lines = vec![
        Line::from(vec![
            Span::styled(
                if state.focus == 0 { "▸ " } else { "  " },
                Style::default()
                    .fg(theme.accent_self)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("Exposure Mode:      ", Style::default().fg(theme.gray)),
            Span::styled(
                exposure_lbl,
                Style::default().fg(if state.exposure_idx == 2 {
                    theme.accent_warning
                } else {
                    theme.accent_quantum
                }),
            ),
        ]),
        row(1, "Bind Address:", &state.bind_addr, false),
        row(2, "Listen Port:", &state.port_str, false),
        row(3, "Default Channel:", &state.default_channel, false),
        row(
            4,
            "Admin FP (opt):",
            if state.admin_fp.is_empty() {
                "(none — local dashboard admin)"
            } else {
                &state.admin_fp
            },
            false,
        ),
        row(
            5,
            if id_exists {
                "Hub Key Password:"
            } else {
                "New Key Password:"
            },
            &state.server_password,
            true,
        ),
        Line::from(""),
        Line::from(Span::styled(
            if id_exists {
                "· Existing server.id detected — leave blank for ephemeral key or enter password."
            } else {
                "· Leave password blank for ephemeral Hub key, or set password to persist server.id."
            },
            Style::default().fg(theme.gray),
        )),
        Line::from(Span::styled(
            "● Press Enter to start the Zero-Knowledge Hub and open the Operations Dashboard.",
            Style::default().fg(theme.accent_success),
        )),
    ];

    Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .render(
            Rect {
                x: inner.x + 2,
                y: inner.y + 1,
                width: inner.width.saturating_sub(4),
                height: inner.height.saturating_sub(2),
            },
            buf,
        );

    let bar_rect = Rect {
        x: area.x,
        y: area.bottom().saturating_sub(1),
        width: area.width,
        height: 1,
    };
    let right = format!("Theme: {}", state.theme_kind.display_name());
    render_shortcuts_bar(
        buf,
        bar_rect,
        theme,
        &[
            ("Tab/↑↓", "navigate"),
            ("Space/←→", "mode"),
            ("Ctrl+V", "paste"),
            ("Enter", "launch"),
            ("Ctrl+T", "theme"),
            ("Esc", "quit"),
        ],
        None,
        Some(&right),
    );
}

