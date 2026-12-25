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
        self.show_toast(
            format!("Pasted {} chars", clean.chars().count()),
            ToastLevel::Info,
        );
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
            Span::styled("   v0.1.0", Style::default().fg(theme.accent_self)),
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

    Paragraph::new(lines).wrap(Wrap { trim: false }).render(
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

fn render_server_dashboard(
    state: &mut ServerWizardState,
    area: Rect,
    buf: &mut Buffer,
    theme: &Theme,
) {
    let Some(ref hub) = state.hub else {
        return;
    };

    let uptime = hub.state.started_at.elapsed().as_secs();
    let e2ee_cnt = hub.state.e2ee_frames_routed.load(Ordering::Relaxed);
    let anon_cnt = hub.state.anon_frames_routed.load(Ordering::Relaxed);
    let peer_cnt = hub.state.users.len();
    let endpoint_raw = hub
        .onion
        .as_ref()
        .map(|o| o.address())
        .unwrap_or_else(|| hub.local_addr.to_string());
    let endpoint_tag = if hub.onion.is_some() {
        "TOR v3 ONION"
    } else {
        "LOCAL LOOPBACK"
    };
    let hub_fp = hub.fingerprint.clone();
    let invite_uri = hub.invite_uri();

    let mut users: Vec<(String, String, String)> = hub
        .state
        .users
        .iter()
        .map(|r| {
            (
                r.value().username.clone(),
                r.value().group.clone(),
                r.key().chars().take(12).collect(),
            )
        })
        .collect();
    users.sort_by(|a, b| a.0.cmp(&b.0));

    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1), // Top Grok-Build Status Strip
            Constraint::Length(6), // Clean Rounded Connection & Quick-Copy Card
            Constraint::Min(8), // Main Split: Operatives Sidebar + Colored Markdown Stream (+ QR)
            Constraint::Length(1), // Bottom Grok-Build ShortcutsBar
        ])
        .split(area);

    // 1. Top Grok-Build Status Strip (minimal monochrome glyphs only)
    Block::default()
        .style(Style::default().bg(theme.bg_dark))
        .render(root[0], buf);
    Paragraph::new(Line::from(vec![
        Span::styled(
            " ● ONLINE ",
            Style::default()
                .fg(theme.accent_success)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("│ ", Style::default().fg(theme.gray_dim)),
        Span::styled(
            "ISOTOPE HUB v0.1.0",
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("  ·  ", Style::default().fg(theme.gray_dim)),
        Span::styled(
            format!("Peers {peer_cnt}"),
            Style::default().fg(theme.accent_self),
        ),
        Span::styled("  ·  ", Style::default().fg(theme.gray_dim)),
        Span::styled(
            format!("E2EE {e2ee_cnt}"),
            Style::default().fg(theme.accent_quantum),
        ),
        Span::styled("  ·  ", Style::default().fg(theme.gray_dim)),
        Span::styled(
            format!("Anon {anon_cnt}"),
            Style::default().fg(theme.accent_warning),
        ),
        Span::styled("  ·  ", Style::default().fg(theme.gray_dim)),
        Span::styled("Plaintext 0B", Style::default().fg(theme.accent_success)),
        Span::styled(
            format!("  ·  {:02}m {:02}s", uptime / 60, uptime % 60),
            Style::default().fg(theme.gray),
        ),
    ]))
    .render(root[0], buf);

    // 2. Rounded Connection & Instant-Copy Card
    let border_col = blend_color(theme.bg_base, theme.gray_dim, 0.7).unwrap_or(theme.gray_dim);
    let card_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_col))
        .style(Style::default().bg(theme.bg_base));
    let card_inner = card_block.inner(root[1]);
    card_block.render(root[1], buf);

    let card_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(12), Constraint::Min(30)])
        .split(card_inner);
    render_logo_adaptive(card_cols[0], buf, theme, theme.bg_base, state.graphics_mode);

    let info = card_cols[1];
    state.copy_hits = CopyHitAreas {
        endpoint_row: Some(Rect::new(info.x, info.y, info.width, 1)),
        fp_row: Some(Rect::new(info.x, info.y + 1, info.width, 1)),
        invite_row: Some(Rect::new(info.x, info.y + 2, info.width, 1)),
    };

    let copy_pill = |key: &str| -> Span<'static> {
        Span::styled(
            format!(" [{key} copy] "),
            Style::default()
                .fg(theme.bg_base)
                .bg(theme.accent_self)
                .add_modifier(Modifier::BOLD),
        )
    };

    let info_w = info.width as usize;
    let pill_w = " [c copy] ".width();
    let tag_str = format!("  ({endpoint_tag})");
    let ep_max = info_w
        .saturating_sub(10 + tag_str.width() + 2 + pill_w + 1)
        .max(12);
    let ep_disp = truncate_width(&endpoint_raw, ep_max);
    let fp_max = info_w.saturating_sub(10 + 2 + pill_w + 1).max(12);
    let fp_disp = truncate_width(&hub_fp, fp_max);
    let inv_max = info_w.saturating_sub(10 + 2 + pill_w + 1).max(12);
    let inv_disp = truncate_width(&invite_uri, inv_max);

    let card_lines = vec![
        Line::from(vec![
            Span::styled("Endpoint  ", Style::default().fg(theme.gray)),
            Span::styled(
                ep_disp,
                Style::default()
                    .fg(theme.accent_quantum)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("{tag_str}  "), Style::default().fg(theme.gray)),
            copy_pill("e"),
        ]),
        Line::from(vec![
            Span::styled("Hub Key   ", Style::default().fg(theme.gray)),
            Span::styled(fp_disp, Style::default().fg(theme.text_primary)),
            Span::raw("  "),
            copy_pill("f"),
        ]),
        Line::from(vec![
            Span::styled("Invite    ", Style::default().fg(theme.gray)),
            Span::styled(inv_disp, Style::default().fg(theme.accent_self)),
            Span::raw("  "),
            copy_pill("c"),
        ]),
        Line::from(Span::styled(
            "Click any row above or drag-select anywhere to copy instantly to clipboard",
            Style::default().fg(theme.gray_dim),
        )),
    ];
    Paragraph::new(card_lines).render(info, buf);

    // 3. Main Split Workspace (Invite QR renders as a centered modal overlay so it never clips!)
    let sidebar_w = if area.width >= 108 { 30 } else { 26 };
    let body_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(sidebar_w), Constraint::Min(36)])
        .split(root[2]);

    // 3A. Left Sidebar: Connected Operatives
    let peers_block = Block::default()
        .title(Span::styled(
            format!(" Operatives ({peer_cnt}) "),
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_col))
        .style(Style::default().bg(theme.bg_base));
    let peers_inner = peers_block.inner(body_cols[0]);
    peers_block.render(body_cols[0], buf);

    let peer_lines: Vec<Line> = if users.is_empty() {
        vec![
            Line::from(""),
            Line::from(Span::styled(
                "  ○ No operatives yet",
                Style::default().fg(theme.gray),
            )),
            Line::from(Span::styled(
                "    Share the invite URI",
                Style::default().fg(theme.gray_dim),
            )),
        ]
    } else {
        let inner_w = peers_inner.width as usize;
        users
            .iter()
            .enumerate()
            .map(|(i, (name, grp, fp_short))| {
                let sel = i == state.selected_user;
                let bg = if sel {
                    theme.bg_highlight
                } else {
                    theme.bg_base
                };
                let fp_tag: String = fp_short.chars().take(6).collect();
                // Budget: 4 ("┃ ● ") + name + " #" + grp + " " + fp(6)
                let avail_mid = inner_w.saturating_sub(4 + 1 + fp_tag.width());
                let ch_max = avail_mid.saturating_sub(8).min(10);
                let ch_disp = if ch_max >= 3 {
                    format!(" #{}", truncate_width(grp, ch_max.saturating_sub(2)))
                } else {
                    String::new()
                };
                let name_max = avail_mid.saturating_sub(ch_disp.width()).max(4);
                let name_disp = truncate_width(&format!("@{name}"), name_max);
                let used = 4 + name_disp.width() + ch_disp.width() + 1 + fp_tag.width();
                let gap = inner_w.saturating_sub(used);
                Line::from(vec![
                    Span::styled(
                        if sel { "┃ " } else { "  " },
                        Style::default().fg(theme.accent_self).bg(bg),
                    ),
                    Span::styled("● ", Style::default().fg(theme.accent_success).bg(bg)),
                    Span::styled(
                        name_disp,
                        Style::default()
                            .fg(theme.text_primary)
                            .bg(bg)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(ch_disp, Style::default().fg(theme.accent_quantum).bg(bg)),
                    Span::styled(" ".repeat(gap + 1), Style::default().bg(bg)),
                    Span::styled(fp_tag, Style::default().fg(theme.gray_dim).bg(bg)),
                ])
            })
            .collect()
    };
    Paragraph::new(peer_lines).render(peers_inner, buf);

    // 3B. Center Pane: Smooth-Revealing Colored Markdown Operations Log Stream
    let log_block = Block::default()
        .title(Span::styled(
            " Operations Stream (Markdown · Drag to Copy) ",
            Style::default()
                .fg(theme.text_primary)
                .add_modifier(Modifier::BOLD),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_col))
        .style(Style::default().bg(theme.bg_base));
    let log_outer = log_block.inner(body_cols[1]);
    log_block.render(body_cols[1], buf);

    let (log_content, sb_area) = split_area_for_scrollbar(log_outer);
    // Reserve 1 col left margin + 4 cols for `"┃   "` + 1 col right breathing room so wrapping NEVER clips a char
    let body_w = log_content.width.saturating_sub(6).max(16);
    let theme_kind = state.theme_kind;
    let syntax_set = &state.syntax_set;
    let theme_set = &state.theme_set;

    let mut flat_lines: Vec<Line<'static>> = Vec::new();
    for item in &mut state.stream {
        let rail_col = match item.level.as_str() {
            "BOOT" | "JOIN" => theme.accent_success,
            "TOR" | "PREKEY" | "ANON" | "CHAN" => theme.accent_quantum,
            "DOS" | "CAP" | "KICK" => theme.accent_warning,
            "ERR" | "NET" | "BAN" => theme.accent_error,
            _ => theme.gray,
        };

        // Crisp Grok-Build header row: `┃ ● LEVEL · HH:MM:SS`
        flat_lines.push(Line::from(vec![
            Span::styled(
                "┃ ",
                Style::default().fg(rail_col).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{} {} ", item.icon, item.level),
                Style::default().fg(rail_col).add_modifier(Modifier::BOLD),
            ),
            Span::styled("· ", Style::default().fg(theme.gray_dim)),
            Span::styled(item.timestamp.clone(), Style::default().fg(theme.gray)),
        ]));

        // Colored Markdown body rendered via `isotope-markdown` + smooth reveal!
        let md_lines = item.reveal.ensure_rendered(
            &item.markdown,
            body_w,
            theme_kind,
            theme,
            syntax_set,
            theme_set,
        );
        for md_line in md_lines {
            let mut spans = Vec::with_capacity(md_line.spans.len() + 1);
            spans.push(Span::styled("┃   ", Style::default().fg(rail_col)));
            for sp in &md_line.spans {
                spans.push(Span::styled(sp.content.to_string(), sp.style));
            }
            flat_lines.push(Line::from(spans));
        }
        flat_lines.push(Line::from(""));
    }

    let total_lines = flat_lines.len();
    let viewport = log_content.height as usize;
    let max_scroll = total_lines.saturating_sub(viewport);
    if state.follow_tail {
        state.log_scroll = max_scroll;
    } else if state.log_scroll > max_scroll {
        state.log_scroll = max_scroll;
    }

    for vis_y in 0..viewport {
        if let Some(line) = flat_lines.get(state.log_scroll + vis_y) {
            buf.set_line(
                log_content.x + 1,
                log_content.y + vis_y as u16,
                line,
                log_content.width.saturating_sub(1),
            );
        }
    }

    render_scrollbar(
        buf,
        sb_area,
        total_lines.min(u16::MAX as usize) as u16,
        viewport.min(u16::MAX as usize) as u16,
        state.log_scroll.min(u16::MAX as usize) as u16,
        state.follow_tail,
        theme,
    );

    // 3C. Centered Modal Overlay for Terminal Unicode Invite QR (dynamically sized so QR never clips!)
    if state.show_qr {
        let raw_qr = ServerWizardState::render_qr_lines(&invite_uri);
        let qr_w = raw_qr.iter().map(|l| l.width()).max().unwrap_or(32) as u16;
        let qr_h = raw_qr.len() as u16;
        let modal_w = (qr_w + 6).clamp(42, area.width.saturating_sub(2));
        let modal_h = (qr_h + 6).clamp(14, area.height.saturating_sub(2));
        let modal_rect = Rect {
            x: area.x + area.width.saturating_sub(modal_w) / 2,
            y: area.y + area.height.saturating_sub(modal_h) / 2,
            width: modal_w,
            height: modal_h,
        };
        dim_area(buf, area, theme.bg_base, 0.50);
        Clear.render(modal_rect, buf);
        let qr_block = Block::default()
            .title(Span::styled(
                " Hub Invite QR (Scan or Press c to Copy) ",
                Style::default()
                    .fg(theme.accent_quantum)
                    .add_modifier(Modifier::BOLD),
            ))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.accent_quantum))
            .style(Style::default().bg(theme.bg_base));
        let qr_inner = qr_block.inner(modal_rect);
        qr_block.render(modal_rect, buf);

        let qr_rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(4), Constraint::Length(2)])
            .split(qr_inner);

        let qr_lines: Vec<Line> = raw_qr
            .into_iter()
            .map(|l| Line::from(Span::styled(l, Style::default().fg(theme.text_primary))))
            .collect();
        Paragraph::new(qr_lines)
            .alignment(Alignment::Center)
            .render(qr_rows[0], buf);

        let uri_preview = truncate_width(&invite_uri, qr_rows[1].width.saturating_sub(2) as usize);
        Paragraph::new(vec![
            Line::from(Span::styled(
                uri_preview,
                Style::default().fg(theme.accent_self),
            )),
            Line::from(vec![
                Span::styled(
                    "c",
                    Style::default()
                        .fg(theme.text_secondary)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(" copy URI   ", Style::default().fg(theme.gray)),
                Span::styled(
                    "q / Esc",
                    Style::default()
                        .fg(theme.text_secondary)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(" close", Style::default().fg(theme.gray)),
            ]),
        ])
        .alignment(Alignment::Center)
        .render(qr_rows[1], buf);
    }

    // 4. Bottom Grok-Build ShortcutsBar
    let pending_kind = state.pending_quit.map(|_| PendingConfirmKind::Quit);
    let right = format!(
        "Theme: {} · Drag anywhere to copy",
        state.theme_kind.display_name()
    );
    render_shortcuts_bar(
        buf,
        root[3],
        theme,
        &[
            ("c", "copy invite"),
            ("e", "copy addr"),
            ("f", "copy fp"),
            ("q", "QR"),
            ("K/B", "kick/ban"),
            ("Ctrl+T", "theme"),
            ("Ctrl+C", "quit"),
        ],
        pending_kind,
        Some(&right),
    );
}

/// Interactive async runner for `isotope server` (Big-Logo Setup → Grok-Build Operations Dashboard).
pub async fn run_server_tui(data_dir: &Path) -> Result<()> {
    let _caps = probe_terminal_caps();
    set_tui_stdout_suppressed(true);
    enable_raw_mode()?;
    let mut stdout = std::io::stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableBracketedPaste,
        EnableMouseCapture
    )?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let mut state = ServerWizardState::new(data_dir.to_path_buf());

    loop {
        state.tick = state.tick.wrapping_add(1);
        state.sync_and_tick_stream();
        if let Some(at) = state.pending_quit {
            if at.elapsed() > Duration::from_secs(2) {
                state.pending_quit = None;
            }
        }
        let theme = state.theme_kind.resolve();

        terminal.draw(|f| {
            let area = f.area();
            render_server_tui(&mut state, area, f.buffer_mut());
            state.drag_selection.capture_buffer(f.buffer_mut());
            state
                .drag_selection
                .render_highlight(f.buffer_mut(), &theme);
        })?;

        if event::poll(Duration::from_millis(33))? {
            match event::read()? {
                Event::Key(key) => {
                    if key.kind != KeyEventKind::Press {
                        continue;
                    }
                    if key.modifiers.contains(KeyModifiers::CONTROL)
                        && key.code == KeyCode::Char('c')
                    {
                        if state.mode == ServerTuiMode::Setup {
                            break;
                        }
                        if let Some(at) = state.pending_quit {
                            if at.elapsed() <= Duration::from_secs(2) {
                                break;
                            }
                        }
                        state.pending_quit = Some(Instant::now());
                        state.show_toast(
                            "Press Ctrl+C again within 2s to shut down the live Hub",
                            ToastLevel::Warning,
                        );
                        continue;
                    }
                    if key.modifiers.contains(KeyModifiers::CONTROL)
                        && (key.code == KeyCode::Char('t') || key.code == KeyCode::Char(','))
                    {
                        state.theme_kind = state.theme_kind.next();
                        state.show_toast(
                            format!("Theme: {}", state.theme_kind.display_name()),
                            ToastLevel::Info,
                        );
                        continue;
                    }
                    if key.modifiers.contains(KeyModifiers::CONTROL)
                        && key.code == KeyCode::Char('v')
                    {
                        if let Some(clip) = read_from_clipboard() {
                            state.handle_paste(&clip);
                        }
                        continue;
                    }

                    match state.mode {
                        ServerTuiMode::Setup => {
                            if handle_setup_key(&mut state, key).await {
                                break;
                            }
                        }
                        ServerTuiMode::Dashboard => {
                            if handle_dashboard_key(&mut state, key) {
                                break;
                            }
                        }
                    }
                }
                Event::Paste(text) => {
                    state.handle_paste(&text);
                }
                Event::Mouse(mouse) => {
                    handle_server_mouse(&mut state, mouse);
                }
                _ => {}
            }
        }
    }

    if let Some(ref mut hub) = state.hub {
        hub.shutdown();
    }
    set_tui_stdout_suppressed(false);
    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        DisableMouseCapture,
        DisableBracketedPaste,
        LeaveAlternateScreen
    )?;
    terminal.show_cursor()?;
    Ok(())
}

fn handle_server_mouse(state: &mut ServerWizardState, mouse: MouseEvent) {
    match mouse.kind {
        MouseEventKind::ScrollUp => {
            state.follow_tail = false;
            state.log_scroll = state.log_scroll.saturating_sub(3);
            return;
        }
        MouseEventKind::ScrollDown => {
            state.log_scroll = state.log_scroll.saturating_add(3);
            return;
        }
        _ => {}
    }

    // Instant drag-to-select copy anywhere on screen!
    if let Some(copied) = state.drag_selection.handle_mouse(mouse) {
        state.show_toast(
            format!("Copied {} chars to clipboard", copied.chars().count()),
            ToastLevel::Success,
        );
        return;
    }

    // One-click copy on Endpoint, Hub Key, or Invite URI rows in Dashboard!
    if state.mode == ServerTuiMode::Dashboard
        && matches!(mouse.kind, MouseEventKind::Up(MouseButton::Left))
    {
        let (x, y) = (mouse.column, mouse.row);
        let in_rect = |opt: Option<Rect>| -> bool {
            opt.is_some_and(|r| x >= r.x && x < r.right() && y >= r.y && y < r.bottom())
        };
        if let Some(ref hub) = state.hub {
            if in_rect(state.copy_hits.invite_row) {
                let uri = hub.invite_uri();
                let _ = copy_to_clipboard(&uri);
                state.show_toast(
                    "Copied isotope:// invite URI to clipboard",
                    ToastLevel::Success,
                );
            } else if in_rect(state.copy_hits.fp_row) {
                let fp = hub.fingerprint.clone();
                let _ = copy_to_clipboard(&fp);
                state.show_toast("Copied Hub fingerprint to clipboard", ToastLevel::Success);
            } else if in_rect(state.copy_hits.endpoint_row) {
                let ep = hub
                    .onion
                    .as_ref()
                    .map(|o| o.address())
                    .unwrap_or_else(|| hub.local_addr.to_string());
                let _ = copy_to_clipboard(&ep);
                state.show_toast(format!("Copied endpoint {ep}"), ToastLevel::Success);
            }
        }
    }
}

async fn handle_setup_key(state: &mut ServerWizardState, key: KeyEvent) -> bool {
    match key.code {
        KeyCode::Esc => return true,
        KeyCode::Tab | KeyCode::Down => state.focus = (state.focus + 1) % 6,
        KeyCode::BackTab | KeyCode::Up => {
            state.focus = if state.focus == 0 { 5 } else { state.focus - 1 };
        }
        KeyCode::Left | KeyCode::Right | KeyCode::Char(' ') if state.focus == 0 => {
            state.exposure_idx = (state.exposure_idx + 1) % 3;
            state.bind_addr = if state.exposure_idx == 2 {
                "0.0.0.0".into()
            } else {
                "127.0.0.1".into()
            };
        }
        KeyCode::Backspace => match state.focus {
            1 => {
                state.bind_addr.pop();
            }
            2 => {
                state.port_str.pop();
            }
            3 => {
                state.default_channel.pop();
            }
            4 => {
                state.admin_fp.pop();
            }
            5 => {
                state.server_password.pop();
            }
            _ => {}
        },
        KeyCode::Char(c) => match state.focus {
            1 if state.bind_addr.len() < 64 => state.bind_addr.push(c),
            2 if c.is_ascii_digit() && state.port_str.len() < 5 => state.port_str.push(c),
            3 if !c.is_whitespace() && state.default_channel.len() < 48 => {
                state.default_channel.push(c);
            }
            4 if !c.is_whitespace() && state.admin_fp.len() < 96 => state.admin_fp.push(c),
            5 if state.server_password.len() < 128 => state.server_password.push(c),
            _ => {}
        },
        KeyCode::Enter => {
            let port: u16 = match state.port_str.trim().parse() {
                Ok(p) if p > 0 => p,
                _ => {
                    state.show_toast("Invalid TCP port (1–65535)", ToastLevel::Error);
                    return false;
                }
            };
            let _ = std::fs::create_dir_all(&state.data_dir);
            let id_path = state.server_id_path();
            let id_str = id_path.to_string_lossy().to_string();

            let identity = if state.server_password.is_empty() {
                match Identity::generate_ephemeral() {
                    Ok(id) => id,
                    Err(e) => {
                        state.show_toast(format!("Keygen error: {e}"), ToastLevel::Error);
                        return false;
                    }
                }
            } else if id_path.exists() {
                match Identity::load(&id_str, &state.server_password) {
                    Ok(id) => id,
                    Err(_) => {
                        state.show_toast("Incorrect server.id password", ToastLevel::Error);
                        state.server_password.clear();
                        return false;
                    }
                }
            } else {
                if let Err(e) = validate_password(&state.server_password) {
                    state.show_toast(format!("Password: {e}"), ToastLevel::Error);
                    return false;
                }
                let duress = format!("SrvDurA1_{}", hex::encode(rand::random::<[u8; 10]>()));
                if let Err(e) = Identity::setup_dual(&id_str, &state.server_password, &duress) {
                    state.show_toast(format!("Failed saving server.id: {e}"), ToastLevel::Error);
                    return false;
                }
                match Identity::load(&id_str, &state.server_password) {
                    Ok(id) => id,
                    Err(e) => {
                        state.show_toast(format!("Reload error: {e}"), ToastLevel::Error);
                        return false;
                    }
                }
            };

            let cfg = HubConfig {
                bind_addr: state.bind_addr.trim().to_string(),
                port,
                admin_fps: if state.admin_fp.trim().is_empty() {
                    Vec::new()
                } else {
                    vec![state.admin_fp.trim().to_string()]
                },
                persist_state: true,
                auto_onion: state.exposure_idx == 0,
                tor_control_addr: state.tor_control_addr.clone(),
                tor_control_password: None,
                default_channel: state
                    .default_channel
                    .trim()
                    .trim_start_matches('#')
                    .to_string(),
            };

            match spawn_hub(cfg, identity).await {
                Ok(handle) => {
                    let welcome_md = format!(
                        "**Zero-Knowledge Hub Ready** · Copy invite URI (`c` or click/drag) and paste into any ISOTOPE client:\n`{}`",
                        handle.invite_uri()
                    );
                    handle.state.push_log("◆", "READY", welcome_md);
                    if let Some(ref warn) = handle.tor_warning {
                        state.show_toast(
                            format!("Hub online locally · {warn}"),
                            ToastLevel::Warning,
                        );
                    } else {
                        state.show_toast("Zero-Knowledge Hub ONLINE", ToastLevel::Success);
                    }
                    state.server_password.clear();
                    state.hub = Some(handle);
                    state.mode = ServerTuiMode::Dashboard;
                }
                Err(e) => state.show_toast(format!("Failed to bind Hub: {e}"), ToastLevel::Error),
            }
        }
        _ => {}
    }
    false
}

fn handle_dashboard_key(state: &mut ServerWizardState, key: KeyEvent) -> bool {
    match key.code {
        KeyCode::Esc => {
            if state.show_qr {
                state.show_qr = false;
            } else {
                state.show_toast(
                    "Hub is live — press Ctrl+C twice to shut down safely",
                    ToastLevel::Info,
                );
            }
            return false;
        }
        KeyCode::Char('q') | KeyCode::Char('Q') => {
            state.show_qr = !state.show_qr;
        }
        KeyCode::Char('c') | KeyCode::Char('C') => {
            if let Some(ref hub) = state.hub {
                let uri = hub.invite_uri();
                let _ = copy_to_clipboard(&uri);
                state.show_toast(
                    "Copied isotope:// invite URI to clipboard",
                    ToastLevel::Success,
                );
            }
        }
        KeyCode::Char('e') | KeyCode::Char('E') => {
            if let Some(ref hub) = state.hub {
                let ep = hub
                    .onion
                    .as_ref()
                    .map(|o| o.address())
                    .unwrap_or_else(|| hub.local_addr.to_string());
                let _ = copy_to_clipboard(&ep);
                state.show_toast(format!("Copied endpoint {ep}"), ToastLevel::Success);
            }
        }
        KeyCode::Char('f') | KeyCode::Char('F') => {
            if let Some(ref hub) = state.hub {
                let fp = hub.fingerprint.clone();
                let _ = copy_to_clipboard(&fp);
                state.show_toast("Copied Hub fingerprint to clipboard", ToastLevel::Success);
            }
        }
        KeyCode::PageUp => {
            state.follow_tail = false;
            state.log_scroll = state.log_scroll.saturating_sub(8);
        }
        KeyCode::PageDown => {
            state.log_scroll = state.log_scroll.saturating_add(8);
        }
        KeyCode::End => {
            state.follow_tail = true;
        }
        KeyCode::Up | KeyCode::Char('k') if key.modifiers.is_empty() => {
            state.selected_user = state.selected_user.saturating_sub(1);
        }
        KeyCode::Down | KeyCode::Char('j') => {
            if let Some(ref hub) = state.hub {
                let len = hub.state.users.len();
                if len > 0 {
                    state.selected_user = (state.selected_user + 1).min(len - 1);
                }
            }
        }
        KeyCode::Char('K') => {
            if let Some(ref hub) = state.hub {
                let mut fps: Vec<(String, String)> = hub
                    .state
                    .users
                    .iter()
                    .map(|r| (r.value().username.clone(), r.key().clone()))
                    .collect();
                fps.sort_by(|a, b| a.0.cmp(&b.0));
                if let Some((uname, fp)) = fps.get(state.selected_user) {
                    hub.state.send_to_fp(
                        fp,
                        ClientOut::Kick(WireMessage::System {
                            content: "Disconnected by Hub operator".into(),
                        }),
                    );
                    hub.state
                        .push_log("!", "KICK", format!("Operator disconnected **@{uname}**"));
                    state.show_toast(format!("Kicked @{uname}"), ToastLevel::Warning);
                }
            }
        }
        KeyCode::Char('B') | KeyCode::Char('b') => {
            if let Some(ref hub) = state.hub {
                let mut fps: Vec<(String, String)> = hub
                    .state
                    .users
                    .iter()
                    .map(|r| (r.value().username.clone(), r.key().clone()))
                    .collect();
                fps.sort_by(|a, b| a.0.cmp(&b.0));
                if let Some((uname, fp)) = fps.get(state.selected_user) {
                    hub.state
                        .blacklist
                        .insert(fp.clone(), "Banned by Hub operator".into());
                    hub.state.send_to_fp(
                        fp,
                        ClientOut::Kick(WireMessage::System {
                            content: "Your identity fingerprint has been banned".into(),
                        }),
                    );
                    hub.state.push_log(
                        "✗",
                        "BAN",
                        format!(
                            "Operator banned **@{uname}** (`{}…`)",
                            &fp[..fp.len().min(12)]
                        ),
                    );
                    state.show_toast(format!("Banned @{uname}'s fingerprint"), ToastLevel::Error);
                }
            }
        }
        _ => {}
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    #[test]
    fn server_setup_and_qr_render_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = ServerWizardState::new(dir.path().to_path_buf());
        let backend = TestBackend::new(120, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|f| render_server_tui(&mut st, f.area(), f.buffer_mut()))
            .unwrap();

        let qr = ServerWizardState::render_qr_lines("isotope://abc.onion:7878?fp=123&ch=ops");
        assert!(qr.len() >= 10);
    }

    #[test]
    fn dashboard_esc_closes_qr_and_never_kills_hub() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = ServerWizardState::new(dir.path().to_path_buf());
        st.mode = ServerTuiMode::Dashboard;
        st.show_qr = true;

        // First Esc closes the QR overlay without exiting
        let should_exit = handle_dashboard_key(&mut st, KeyEvent::from(KeyCode::Esc));
        assert!(!should_exit, "Esc must close QR instead of killing the Hub");
        assert!(!st.show_qr, "Esc must dismiss the QR overlay");

        // Second Esc on Dashboard still does NOT kill the Hub
        let should_exit2 = handle_dashboard_key(&mut st, KeyEvent::from(KeyCode::Esc));
        assert!(
            !should_exit2,
            "Esc on Dashboard must never kill the live Hub"
        );
    }
}
