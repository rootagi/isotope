use chrono::{DateTime, Duration, Utc};
use ratatui::layout::Rect;
use ratatui::widgets::ListState;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Instant;
use syntect::highlighting::ThemeSet;
use syntect::parsing::SyntaxSet;

use crate::ui::smooth_text::{MessageReveal, RevealMode};
use crate::ui::terminal::presenter::FrameTelemetry;
use crate::ui::terminal::GraphicsMode;
use crate::ui::theme::{Theme, ThemeKind};
use crate::ui::widgets::composer::Composer;
use crate::ui::widgets::history_search::{HistoryItem, HistorySearchState};
use crate::ui::widgets::modal_window::ModalHitAreas;
use crate::ui::widgets::palette::{CommandPaletteState, PaletteAction, PaletteEntry};
use crate::ui::widgets::selection_box::SelectionPillHits;
use crate::ui::widgets::shortcuts_bar::PendingConfirmKind;
use crate::ui::widgets::slash_dropdown::SlashDropdownState;
use crate::ui::widgets::toast::{Toast, ToastLevel};
use crate::ui::widgets::vault_preview::{SafetyVerifyModalState, VaultPreviewState};

const MAX_MESSAGES: usize = 10_000;
const MAX_SYSTEM_LOGS: usize = 1_000;
const REPLY_WIRE_PREFIX: &str = "\x1eREPLY|";

/// Encode optional reply metadata into a backward-compatible wire payload string
/// so replies preserve which message was replied to across live hub sessions.
pub fn encode_reply_wire_content(reply: Option<&(u64, String, String)>, body: &str) -> String {
    let Some((id, sender, snippet)) = reply else {
        return body.to_string();
    };
    let clean_sender = sender.replace(['|', '\x1e', '\n', '\r'], " ");
    let clean_snip: String = snippet
        .replace(['|', '\x1e', '\n', '\r'], " ")
        .chars()
        .take(80)
        .collect();
    format!("{REPLY_WIRE_PREFIX}{id}|{clean_sender}|{clean_snip}\x1e{body}")
}

/// Decode optional reply metadata from an inbound wire payload string.
pub fn decode_reply_wire_content(raw: &str) -> (Option<(u64, String, String)>, String) {
    let Some(rest) = raw.strip_prefix(REPLY_WIRE_PREFIX) else {
        return (None, raw.to_string());
    };
    let Some((header, body)) = rest.split_once('\x1e') else {
        return (None, raw.to_string());
    };
    let mut parts = header.splitn(3, '|');
    let (Some(id_s), Some(sender), Some(snippet)) = (parts.next(), parts.next(), parts.next())
    else {
        return (None, raw.to_string());
    };
    let Ok(id) = id_s.parse::<u64>() else {
        return (None, raw.to_string());
    };
    (
        Some((id, sender.to_string(), snippet.to_string())),
        body.to_string(),
    )
}

/// Active conversation stream: either a `#channel` or an E2EE `@DM` thread.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ConversationTarget {
    Channel(String),
    Direct(String),
}

impl ConversationTarget {
    pub fn display_name(&self) -> String {
        match self {
            Self::Channel(ch) => format!("#{ch}"),
            Self::Direct(peer) => format!("@{peer}"),
        }
    }

    pub fn is_direct(&self) -> bool {
        matches!(self, Self::Direct(_))
    }

    pub fn peer_name(&self) -> Option<&str> {
        match self {
            Self::Direct(p) => Some(p.as_str()),
            Self::Channel(_) => None,
        }
    }

    pub fn channel_name(&self) -> Option<&str> {
        match self {
            Self::Channel(c) => Some(c.as_str()),
            Self::Direct(_) => None,
        }
    }
}

/// Scope for the inline `Ctrl+F` search bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchScope {
    #[default]
    Room,
    All,
    Vault,
}

impl SearchScope {
    pub fn label(self) -> &'static str {
        match self {
            Self::Room => "This Room",
            Self::All => "All Rooms",
            Self::Vault => "Vault",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Room => Self::All,
            Self::All => Self::Vault,
            Self::Vault => Self::Room,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageKind {
    Normal,
    DirectMessage,
    System,
    DuressAlert,
    AnonRing,
}

pub struct SecureMessage {
    pub id: u64,
    pub sender: String,
    pub content: String,
    pub timestamp: DateTime<Utc>,
    pub expires_at: Option<DateTime<Utc>>,
    pub read_by: Vec<String>,
    /// Maps reaction badge -> list of usernames who reacted
    pub reactions: HashMap<String, Vec<String>>,
    pub kind: MessageKind,
    pub reveal: MessageReveal,
    /// Which `#channel` or `@DM` room this message belongs to
    pub target: ConversationTarget,
    /// Optional quoted reply context `(message_id, sender, snippet)`
    pub reply_to: Option<(u64, String, String)>,
    /// Optional interactive file-offer ID so users can accept & BLAKE3-verify in one tap (`a` / `[a Accept]`)
    pub file_offer_id: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Sidebar,
    Chat,
    Input,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Comms,
    Vault,
    Intel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveModal {
    None,
    Help,
    Settings,
    FileBrowser { for_vault: bool },
    CommandPalette,
    HistorySearch,
    MessageInspect,
    VaultPreview,
    SafetyVerify,
    PinnedDrawer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarMode {
    Auto,
    Shown,
    Hidden,
}

impl SidebarMode {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Shown => "Shown",
            Self::Hidden => "Hidden",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::Shown,
            Self::Shown => Self::Hidden,
            Self::Hidden => Self::Auto,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Auto => Self::Hidden,
            Self::Shown => Self::Auto,
            Self::Hidden => Self::Shown,
        }
    }
}

#[derive(Debug, Clone)]
pub struct UiSettings {
    pub theme_kind: ThemeKind,
    pub reveal_mode: RevealMode,
    pub sidebar_mode: SidebarMode,
    pub compact_mode: bool,
    pub show_timestamps: bool,
    pub panic_double_press: bool,
    pub cover_traffic: bool,
    pub dead_man_secs: u64,
    pub mouse_capture: bool,
    // v0.1.0 additions
    pub graphics_mode: GraphicsMode,
    pub auto_copy_select: bool,
    pub transcript_logging: bool,
    pub show_fps_hud: bool,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            theme_kind: ThemeKind::GrokNight,
            reveal_mode: RevealMode::Smooth,
            sidebar_mode: SidebarMode::Auto,
            compact_mode: false,
            show_timestamps: true,
            panic_double_press: true,
            cover_traffic: true,
            dead_man_secs: 300,
            mouse_capture: true,
            graphics_mode: GraphicsMode::Auto,
            auto_copy_select: true,
            transcript_logging: false,
            show_fps_hud: false,
        }
    }
}

pub struct DashboardState {
    pub started_at: Instant,
    pub ram_usage_mb: f64,
    pub tor_status: String,
    pub proxy_hops: usize,
    pub upload_bps: f64,
    pub download_bps: f64,
    pub total_tx_bytes: u64,
    pub total_rx_bytes: u64,
    pub rekey_epoch: u64,
    pub msgs_until_rekey: u64,
    pub anomalies: Vec<String>,
}

impl Default for DashboardState {
    fn default() -> Self {
        Self {
            started_at: Instant::now(),
            ram_usage_mb: 0.0,
            tor_status: "CONNECTING".to_string(),
            proxy_hops: 1,
            upload_bps: 0.0,
            download_bps: 0.0,
            total_tx_bytes: 0,
            total_rx_bytes: 0,
            rekey_epoch: 0,
            msgs_until_rekey: 100,
            anomalies: Vec::new(),
        }
    }
}

impl DashboardState {
    pub fn uptime_secs(&self) -> u64 {
        self.started_at.elapsed().as_secs()
    }
}

/// Clickable mode-chip hitboxes along the bottom strip of the composer + reply banner cancel.
#[derive(Debug, Clone, Copy, Default)]
pub struct ComposerChipHits {
    pub anon_chip: Option<Rect>,
    pub ttl_chip: Option<Rect>,
    pub attach_chip: Option<Rect>,
    pub cmds_chip: Option<Rect>,
    pub reply_clear_btn: Option<Rect>,
}

/// Hit-test geometry rebuilt on every frame for mouse support.
#[derive(Debug, Clone, Default)]
pub struct HitAreas {
    pub tab_rects: [(Tab, Rect); 3],
    pub palette_btn: Option<Rect>,
    pub channel_rects: Vec<(String, Rect)>,
    pub channel_close_rects: Vec<(String, Rect)>,
    pub join_channel_btn: Option<Rect>,
    pub dm_rects: Vec<(String, Rect)>,
    pub peer_rects: Vec<(String, Rect)>,
    pub room_pinned_btn: Option<Rect>,
    pub room_search_btn: Option<Rect>,
    pub room_verify_btn: Option<Rect>,
    pub room_lock_btn: Option<Rect>,
    pub pinned_row_rects: Vec<(u64, Rect)>,
    pub search_scope_btn: Option<Rect>,
    pub search_prev_btn: Option<Rect>,
    pub search_next_btn: Option<Rect>,
    pub search_close_btn: Option<Rect>,
    pub chat_area: Rect,
    pub message_rects: Vec<(usize, Rect)>,
    /// Clickable quoted-reply card hitboxes `(parent_message_id, Rect)` for jump-to-parent.
    pub reply_jump_rects: Vec<(u64, Rect)>,
    pub selection_pills: SelectionPillHits,
    pub composer_chips: ComposerChipHits,
    pub scrollbar_rect: Option<Rect>,
    pub chat_total_lines: u16,
    pub chat_viewport_lines: u16,
    pub composer_rect: Rect,
    pub vault_row_rects: Vec<(usize, Rect)>,
    pub vault_mode_btn: Option<Rect>,
    pub vault_add_btn: Option<Rect>,
    pub vault_sys_toggle_btn: Option<Rect>,
    pub vault_extract_btn: Option<Rect>,
    pub vault_shred_btn: Option<Rect>,
    pub modal_hits: ModalHitAreas,
}

pub struct AppState {
    // Core Data
    pub messages: Vec<SecureMessage>,
    pub system_logs: Vec<SecureMessage>,
    pub composer: Composer,
    pub slash_dropdown: SlashDropdownState,
    pub username: String,
    pub identity_fp: String,
    pub status: String,
    pub encryption_level: String,
    pub peers: Vec<String>,
    pub group: String,
    pub file_progress: Option<(String, f64)>,
    pub is_direct_mode: bool,
    pub is_demo_mode: bool,
    pub is_temp_mode: bool,

    // Theme & Settings
    pub settings: UiSettings,
    pub theme: Theme,
    pub mouse_capture_dirty: bool,

    // Navigation & Modals
    pub focus: Focus,
    pub current_tab: Tab,
    pub active_modal: ActiveModal,
    pub settings_selected: usize,
    pub settings_row_rects: Vec<Rect>,
    pub help_search: String,
    pub help_scroll: usize,

    // Scrollback State (visual-line based, smooth & accurate)
    pub scroll_offset: usize,
    pub follow_tail: bool,
    pub selected_msg_index: Option<usize>,

    // Telemetry & Timers
    pub dashboard_state: DashboardState,
    pub tick: u64,
    pub mouse_pos: Option<(u16, u16)>,
    pub hit_areas: HitAreas,

    // Double-press confirmation (`Ctrl+C` quit / `Ctrl+X` panic)
    pub pending_confirm: Option<(PendingConfirmKind, Instant)>,

    // Toast notification
    pub toast: Option<Toast>,

    // File Browser State
    pub current_dir: PathBuf,
    pub dir_entries: Vec<PathBuf>,
    pub browser_state: ListState,

    // Vault UI State
    pub vault_files: Vec<(String, u64)>,
    pub vault_state: ListState,
    pub vault_volume_label: String,
    pub vault_available: bool,

    // Syntax Highlighting Assets
    pub syntax_set: SyntaxSet,
    pub theme_set: ThemeSet,

    // Message ID counter (for local system messages & demo)
    pub next_local_id: u64,

    // B2: Typing Indicators
    pub typing_users: HashMap<String, Instant>,

    // B7: Search State
    pub search_query: String,
    pub search_matches: Vec<usize>,
    pub current_match_index: Option<usize>,
    pub is_searching: bool,

    // v0.1.0 Multi-Channel, Pinboard, Command Palette, History Search, Vault Preview & Telemetry HUD
    pub channels: Vec<String>,
    pub pinned_ids: HashSet<u64>,
    pub reply_to_id: Option<u64>,
    pub graphics_mode: GraphicsMode,
    pub transcript_logging: bool,
    pub show_fps_hud: bool,
    pub frame_telemetry: FrameTelemetry,
    pub palette: CommandPaletteState,
    pub history_search: HistorySearchState,
    pub vault_preview: Option<VaultPreviewState>,
    pub safety_verify: Option<SafetyVerifyModalState>,
    pub inspect_scroll: u16,
    pub sent_command_history: Vec<String>,

    // v0.1.0 Fluid Workspace: Rooms, Unread Counters, Inline Search, Composer Chips & Split Vault
    pub active_target: ConversationTarget,
    pub dm_peers: Vec<String>,
    pub unread_counts: HashMap<ConversationTarget, usize>,
    pub anon_mode: bool,
    pub composer_ttl: Option<u64>,
    pub reply_to: Option<(u64, String, String)>,
    pub inline_search_open: bool,
    pub inline_search_query: String,
    pub inline_search_scope: SearchScope,
    pub vault_filter: String,
    pub vault_filter_active: bool,
    pub vault_confirm_delete: Option<String>,
    pub vault_show_system_files: bool,
    pub vault_live_preview: Option<VaultPreviewState>,
    pub vault_preview_filename: Option<String>,
    /// Per-channel member rosters received from the Hub for accurate per-channel peer counts.
    pub channel_members: HashMap<String, Vec<String>>,
    /// Active inline message edit target `(message_id, channel_or_at_peer)`.
    pub editing_msg_id: Option<(u64, String)>,
    /// Selected index inside the Pinned Messages Drawer modal.
    pub pinned_drawer_selected: usize,
    /// Tracks whether the sidebar was actually visible on the last frame (for `Ctrl+B` toggle).
    pub sidebar_visible_last_frame: bool,
}

impl AppState {
    pub fn new(username: String, identity_fp: String, group: String) -> Self {
        let current_dir = std::env::current_dir()
            .or_else(|_| std::env::var("HOME").map(PathBuf::from))
            .unwrap_or_else(|_| PathBuf::from("/"));

        let settings = UiSettings::default();
        let theme = settings.theme_kind.resolve();
        let active_target = ConversationTarget::Channel(group.clone());
        let channels = vec![group.clone()];

        Self {
            messages: vec![],
            system_logs: vec![],
            composer: Composer::new(),
            slash_dropdown: SlashDropdownState::default(),
            username,
            identity_fp,
            status: "INITIALIZING...".to_string(),
            encryption_level: "HANDSHAKING".to_string(),
            peers: vec![],
            group,
            file_progress: None,
            is_direct_mode: false,
            is_demo_mode: false,
            is_temp_mode: false,

            settings,
            theme,
            mouse_capture_dirty: false,

            focus: Focus::Input,
            current_tab: Tab::Comms,
            active_modal: ActiveModal::None,
            settings_selected: 0,
            settings_row_rects: Vec::new(),
            help_search: String::new(),
            help_scroll: 0,

            scroll_offset: 0,
            follow_tail: true,
            selected_msg_index: None,

            dashboard_state: DashboardState::default(),
            tick: 0,
            mouse_pos: None,
            hit_areas: HitAreas {
                tab_rects: [
                    (Tab::Comms, Rect::default()),
                    (Tab::Vault, Rect::default()),
                    (Tab::Intel, Rect::default()),
                ],
                ..Default::default()
            },

            pending_confirm: None,
            toast: None,

            current_dir,
            dir_entries: vec![],
            browser_state: ListState::default(),

            vault_files: vec![],
            vault_state: ListState::default(),
            vault_volume_label: "LOCKED".to_string(),
            vault_available: false,

            syntax_set: SyntaxSet::load_defaults_newlines(),
            theme_set: ThemeSet::load_defaults(),

            next_local_id: 1_000_000,
            typing_users: HashMap::new(),

            search_query: String::new(),
            search_matches: vec![],
            current_match_index: None,
            is_searching: false,

            channels,
            pinned_ids: HashSet::new(),
            reply_to_id: None,
            graphics_mode: GraphicsMode::Auto,
            transcript_logging: false,
            show_fps_hud: false,
            frame_telemetry: FrameTelemetry::default(),
            palette: CommandPaletteState::default(),
            history_search: HistorySearchState::default(),
            vault_preview: None,
            safety_verify: None,
            inspect_scroll: 0,
            sent_command_history: Vec::new(),

            active_target,
            dm_peers: Vec::new(),
            unread_counts: HashMap::new(),
            anon_mode: false,
            composer_ttl: None,
            reply_to: None,
            inline_search_open: false,
            inline_search_query: String::new(),
            inline_search_scope: SearchScope::Room,
            vault_filter: String::new(),
            vault_filter_active: false,
            vault_confirm_delete: None,
            vault_show_system_files: false,
            vault_live_preview: None,
            vault_preview_filename: None,
            channel_members: HashMap::new(),
            editing_msg_id: None,
            pinned_drawer_selected: 0,
            sidebar_visible_last_frame: true,
        }
    }

    /// Populate and open the unified `Ctrl+K` / `Ctrl+P` Quick Switcher & Command Palette.
    pub fn open_command_palette(&mut self) {
        let mut entries = Vec::new();
        // Channels
        if self.channels.is_empty() {
            self.channels.push(self.group.clone());
        }
        for ch in &self.channels {
            let unread = self
                .unread_counts
                .get(&ConversationTarget::Channel(ch.clone()))
                .copied()
                .unwrap_or(0);
            let is_active = self.active_target == ConversationTarget::Channel(ch.clone());
            let detail = if is_active {
                "active room".into()
            } else if unread > 0 {
                format!("{unread} unread")
            } else {
                "switch channel".into()
            };
            entries.push(PaletteEntry {
                section: "Channels",
                title: format!("#{ch}"),
                detail,
                shortcut: String::new(),
                action: PaletteAction::SwitchChannel(ch.clone()),
            });
        }
        // Direct Messages (online peers + existing DM threads)
        for peer in self.sidebar_dm_peers() {
            let unread = self
                .unread_counts
                .get(&ConversationTarget::Direct(peer.clone()))
                .copied()
                .unwrap_or(0);
            let online = self.peers.iter().any(|p| p == &peer);
            let detail = if unread > 0 {
                format!("E2EE DM · {unread} unread")
            } else if online {
                "E2EE DM · online".into()
            } else {
                "E2EE DM · offline".into()
            };
            entries.push(PaletteEntry {
                section: "Direct Messages",
                title: format!("@{peer}"),
                detail,
                shortcut: String::new(),
                action: PaletteAction::OpenDirectMessage(peer),
            });
        }
        // Core OPSEC & Messaging Commands
        for (cmd, desc, key) in [
            (
                "/anon ",
                "Send Ristretto255 ring-signed anonymous message",
                "Ctrl+E",
            ),
            ("/verify ", "Open Safety Number & QR peer verification", ""),
            ("/join ", "Subscribe to another #channel", "Ctrl+N"),
            (
                "/rekey",
                "Force immediate Kyber-1024 PQ ratchet rotation",
                "",
            ),
            (
                "/backup-shards",
                "Generate 3-of-5 GF(256) Shamir recovery shards",
                "",
            ),
            ("/settings", "Open appearance & OPSEC settings", "Ctrl+,"),
            ("/help", "Open keyboard shortcuts & reference", "Ctrl+/"),
        ] {
            entries.push(PaletteEntry {
                section: "Commands",
                title: cmd.trim().to_string(),
                detail: desc.to_string(),
                shortcut: key.to_string(),
                action: PaletteAction::RunCommand(cmd.to_string()),
            });
        }
        // Workspace & Security Actions
        entries.push(PaletteEntry {
            section: "Workspace",
            title: "Toggle Sidebar (Zen Mode)".into(),
            detail: "Collapse or expand the left navigation sidebar".into(),
            shortcut: "Ctrl+B".into(),
            action: PaletteAction::ToggleSidebar,
        });
        entries.push(PaletteEntry {
            section: "Security",
            title: "Lock Vault & Switch Hub".into(),
            detail: "Zeroize unlocked Vault keys & return to Auth screen".into(),
            shortcut: "Ctrl+L".into(),
            action: PaletteAction::SwitchHub,
        });
        // Peers for quick verification
        for peer in &self.peers {
            entries.push(PaletteEntry {
                section: "Verify Peer",
                title: format!("Verify @{peer}"),
                detail: "Inspect 60-digit Safety Number & QR".into(),
                shortcut: String::new(),
                action: PaletteAction::VerifyPeer(peer.clone()),
            });
        }
        // Vault files for zero-disk in-RAM preview (exclude internal system metadata dotfiles)
        for (fname, sz) in &self.vault_files {
            if isotope_vault::is_protected_vault_entry(fname) {
                continue;
            }
            entries.push(PaletteEntry {
                section: "Vault",
                title: fname.clone(),
                detail: format!("In-RAM preview ({sz} B)"),
                shortcut: String::new(),
                action: PaletteAction::OpenVaultFile(fname.clone()),
            });
        }
        // Themes
        for &tk in ThemeKind::ALL {
            entries.push(PaletteEntry {
                section: "Themes",
                title: tk.display_name().to_string(),
                detail: format!("theme: {}", tk.slug()),
                shortcut: String::new(),
                action: PaletteAction::SetTheme(tk),
            });
        }
        // Diagnostics
        entries.push(PaletteEntry {
            section: "Diagnostics",
            title: "Toggle Render Telemetry HUD".into(),
            detail: "Show FPS, frame ms & PTY bytes (/debug fps)".into(),
            shortcut: String::new(),
            action: PaletteAction::ToggleFpsHud,
        });
        entries.push(PaletteEntry {
            section: "OPSEC",
            title: "Toggle Cover-Traffic Padding".into(),
            detail: format!(
                "Currently {}",
                if self.settings.cover_traffic {
                    "ON"
                } else {
                    "OFF"
                }
            ),
            shortcut: String::new(),
            action: PaletteAction::ToggleCoverTraffic,
        });

        self.palette = CommandPaletteState::open(entries);
        self.active_modal = ActiveModal::CommandPalette;
    }

    /// Populate and open `Ctrl+R` Fuzzy Message & Command History Search.
    pub fn open_history_search(&mut self) {
        let mut items = Vec::new();
        for (idx, m) in self.messages.iter().enumerate() {
            items.push(HistoryItem {
                timestamp: m
                    .timestamp
                    .with_timezone(&chrono::Local)
                    .format("%H:%M")
                    .to_string(),
                source: format!("@{}", m.sender),
                text: m.content.clone(),
                message_index: Some(idx),
            });
        }
        for cmd in &self.sent_command_history {
            items.push(HistoryItem {
                timestamp: "CMD".into(),
                source: "history".into(),
                text: cmd.clone(),
                message_index: None,
            });
        }
        self.history_search = HistorySearchState::open(items);
        self.active_modal = ActiveModal::HistorySearch;
    }

    /// Switch active `#channel` (adding to channel list if new).
    pub fn switch_channel(&mut self, ch: &str) {
        let clean = ch.trim().trim_start_matches('#').to_string();
        if clean.is_empty() {
            return;
        }
        if !self.channels.iter().any(|c| c == &clean) {
            self.channels.push(clean.clone());
        }
        self.group = clean.clone();
        self.switch_target(ConversationTarget::Channel(clean));
    }

    /// Open or switch to a dedicated E2EE `@DM` thread.
    pub fn open_dm(&mut self, peer: &str) {
        let clean = peer.trim().trim_start_matches('@').to_string();
        if clean.is_empty() || clean == self.username {
            return;
        }
        if !self.dm_peers.iter().any(|p| p == &clean) {
            self.dm_peers.push(clean.clone());
        }
        self.switch_target(ConversationTarget::Direct(clean));
    }

    /// Switch active conversation room (`#channel` or `@DM`), clearing its unread badge.
    pub fn switch_target(&mut self, target: ConversationTarget) {
        if let ConversationTarget::Channel(ref ch) = target {
            if !self.channels.iter().any(|c| c == ch) {
                self.channels.push(ch.clone());
            }
            self.group = ch.clone();
        } else if let ConversationTarget::Direct(ref peer) = target {
            if !self.dm_peers.iter().any(|p| p == peer) {
                self.dm_peers.push(peer.clone());
            }
        }
        self.active_target = target.clone();
        self.unread_counts.remove(&target);
        self.selected_msg_index = None;
        self.follow_tail = true;
        self.scroll_offset = 0;
        self.current_tab = Tab::Comms;
        if self.inline_search_open && !self.inline_search_query.is_empty() {
            let q = self.inline_search_query.clone();
            self.perform_search(q);
        }
    }

    /// Deduplicated list of DM peers for the sidebar (online peers first, then offline DM threads).
    pub fn sidebar_dm_peers(&self) -> Vec<String> {
        let mut list: Vec<String> = Vec::new();
        for p in &self.peers {
            if p != &self.username && !list.contains(p) {
                list.push(p.clone());
            }
        }
        for p in &self.dm_peers {
            if p != &self.username && !list.contains(p) {
                list.push(p.clone());
            }
        }
        list
    }

    /// Ordered list of all navigable conversation rooms (`#channels` then `@DMs`).
    pub fn all_conversation_targets(&self) -> Vec<ConversationTarget> {
        let mut targets = Vec::new();
        if self.channels.is_empty() {
            targets.push(ConversationTarget::Channel(self.group.clone()));
        } else {
            for ch in &self.channels {
                targets.push(ConversationTarget::Channel(ch.clone()));
            }
        }
        for peer in self.sidebar_dm_peers() {
            targets.push(ConversationTarget::Direct(peer));
        }
        targets
    }

    /// Step to the next or previous `#channel` / `@DM` conversation (`Alt+↑/↓` or `Ctrl+[/]`).
    pub fn step_conversation(&mut self, forward: bool) {
        let targets = self.all_conversation_targets();
        if targets.len() <= 1 {
            return;
        }
        let cur = targets
            .iter()
            .position(|t| t == &self.active_target)
            .unwrap_or(0);
        let next = if forward {
            (cur + 1) % targets.len()
        } else if cur == 0 {
            targets.len() - 1
        } else {
            cur - 1
        };
        self.switch_target(targets[next].clone());
    }

    /// Instant Zen Mode toggle (`Ctrl+B`): collapses/expands the left navigation sidebar.
    pub fn toggle_sidebar(&mut self) {
        self.settings.sidebar_mode = if self.sidebar_visible_last_frame {
            SidebarMode::Hidden
        } else {
            SidebarMode::Shown
        };
    }

    /// Cycle composer self-destruct TTL preset (`OFF` -> `30s` -> `5m` -> `1h` -> `OFF`).
    pub fn cycle_composer_ttl(&mut self) {
        self.composer_ttl = match self.composer_ttl {
            None => Some(30),
            Some(30) => Some(300),
            Some(300) => Some(3600),
            _ => None,
        };
    }

    /// Human-readable label for the composer TTL chip.
    pub fn composer_ttl_label(&self) -> &'static str {
        match self.composer_ttl {
            None => "OFF",
            Some(30) => "30s",
            Some(300) => "5m",
            Some(3600) => "1h",
            Some(_) => "TTL",
        }
    }

    /// Indices into `self.messages` visible in the currently active `#channel` or `@DM` room.
    pub fn active_room_message_indices(&self) -> Vec<usize> {
        self.messages
            .iter()
            .enumerate()
            .filter(|(_, m)| m.target == self.active_target)
            .map(|(i, _)| i)
            .collect()
    }

    /// Step selection upward (older) through messages in the active room (Message Action Mode).
    pub fn select_prev_message(&mut self) -> bool {
        let indices = self.active_room_message_indices();
        if indices.is_empty() {
            return false;
        }
        let next = match self.selected_msg_index {
            None => *indices.last().unwrap(),
            Some(cur) => {
                if let Some(pos) = indices.iter().position(|&i| i == cur) {
                    if pos > 0 {
                        indices[pos - 1]
                    } else {
                        indices[0]
                    }
                } else {
                    *indices.last().unwrap()
                }
            }
        };
        self.selected_msg_index = Some(next);
        self.follow_tail = false;
        true
    }

    /// Step selection downward (newer) through messages in the active room; returns `false` if past newest.
    pub fn select_next_message(&mut self) -> bool {
        let indices = self.active_room_message_indices();
        if indices.is_empty() {
            self.selected_msg_index = None;
            return false;
        }
        match self.selected_msg_index {
            None => false,
            Some(cur) => {
                if let Some(pos) = indices.iter().position(|&i| i == cur) {
                    if pos + 1 < indices.len() {
                        self.selected_msg_index = Some(indices[pos + 1]);
                        self.follow_tail = false;
                        true
                    } else {
                        // Moving past the newest message cleanly exits Message Action Mode
                        self.selected_msg_index = None;
                        self.follow_tail = true;
                        false
                    }
                } else {
                    self.selected_msg_index = None;
                    false
                }
            }
        }
    }

    /// Leave a secondary `#channel` (returns `Some(channel_name)` if left; primary channel cannot be left).
    pub fn leave_channel(&mut self, ch: &str) -> Option<String> {
        let clean = ch.trim().trim_start_matches('#').to_string();
        if clean.is_empty() || self.channels.len() <= 1 {
            return None;
        }
        // Keep primary (first) channel anchored
        if self.channels.first().map(|s| s.as_str()) == Some(clean.as_str()) {
            return None;
        }
        let pos = self.channels.iter().position(|c| c == &clean)?;
        self.channels.remove(pos);
        self.unread_counts
            .remove(&ConversationTarget::Channel(clean.clone()));
        self.channel_members.remove(&clean);
        if self.active_target == ConversationTarget::Channel(clean.clone()) {
            let fallback = self
                .channels
                .first()
                .cloned()
                .unwrap_or_else(|| self.group.clone());
            self.switch_channel(&fallback);
        }
        Some(clean)
    }

    /// Accurate peer count for the currently active `#channel` (excluding self).
    pub fn active_channel_peer_count(&self) -> usize {
        if let ConversationTarget::Channel(ref ch) = self.active_target {
            if let Some(members) = self.channel_members.get(ch) {
                return members
                    .iter()
                    .filter(|m| m.as_str() != self.username)
                    .count();
            }
        }
        self.peers.len()
    }

    /// Pinned messages belonging to the currently active room (in chronological order).
    pub fn active_room_pinned_messages(&self) -> Vec<(usize, &SecureMessage)> {
        self.messages
            .iter()
            .enumerate()
            .filter(|(_, m)| m.target == self.active_target && self.pinned_ids.contains(&m.id))
            .collect()
    }

    /// Attach a quoted reply banner for the given message index in `self.messages`.
    pub fn set_reply_to_message(&mut self, msg_idx: usize) {
        if let Some(m) = self.messages.get(msg_idx) {
            let clean_preview: String = m.content.replace('\n', " ").chars().take(64).collect();
            self.editing_msg_id = None;
            self.reply_to_id = Some(m.id);
            self.reply_to = Some((m.id, m.sender.clone(), clean_preview));
            self.selected_msg_index = None;
            if self.hit_areas.chat_total_lines <= self.hit_areas.chat_viewport_lines {
                self.follow_tail = true;
            }
            self.focus = Focus::Input;
        }
    }

    pub fn clear_reply_to(&mut self) {
        self.reply_to_id = None;
        self.reply_to = None;
    }

    /// Begin editing an existing message authored by the local user.
    pub fn start_edit_message(&mut self, msg_idx: usize) -> bool {
        let Some(m) = self.messages.get(msg_idx) else {
            return false;
        };
        let is_own = (m.sender == self.username || m.sender.starts_with("You -> "))
            && m.kind != MessageKind::System
            && m.kind != MessageKind::AnonRing;
        if !is_own {
            return false;
        }
        let target_key = match &m.target {
            ConversationTarget::Channel(ch) => ch.clone(),
            ConversationTarget::Direct(peer) => format!("@{peer}"),
        };
        let raw_body = m
            .content
            .strip_suffix(" *(edited)*")
            .unwrap_or(&m.content)
            .to_string();
        let mid = m.id;
        self.clear_reply_to();
        self.editing_msg_id = Some((mid, target_key));
        self.composer.set_text(&raw_body);
        self.selected_msg_index = None;
        if self.hit_areas.chat_total_lines <= self.hit_areas.chat_viewport_lines {
            self.follow_tail = true;
        }
        self.focus = Focus::Input;
        true
    }

    pub fn clear_editing(&mut self) {
        self.editing_msg_id = None;
    }

    /// Refresh the unified slash-command / user-argument / `@mention` autocomplete dropdown
    /// for the current composer text and active room peer list.
    pub fn refresh_composer_dropdown(&mut self) {
        let val = self.composer.value();
        self.slash_dropdown.update_for_input_with_peers(
            &val,
            &self.peers,
            &self.dm_peers,
            &self.username,
        );
    }

    /// Jump to and highlight an original message by its `id` (used when clicking a reply quote or pressing `g`).
    pub fn jump_to_message_id(&mut self, msg_id: u64) -> bool {
        if let Some((idx, target)) = self
            .messages
            .iter()
            .enumerate()
            .find(|(_, m)| m.id == msg_id)
            .map(|(i, m)| (i, m.target.clone()))
        {
            if target != self.active_target {
                self.switch_target(target);
            }
            self.selected_msg_index = Some(idx);
            self.follow_tail = false;
            self.focus = Focus::Chat;
            true
        } else {
            false
        }
    }

    pub fn show_toast(&mut self, msg: impl Into<String>, level: ToastLevel) {
        self.toast = Some(Toast::new(msg, level, std::time::Duration::from_secs(3)));
    }

    pub fn has_active_reveal(&self) -> bool {
        self.messages.iter().any(|m| m.reveal.is_animating())
    }

    /// Advance smooth text reveal for all animating messages. Returns true if any message changed.
    pub fn tick_reveals(&mut self, now: Instant) -> bool {
        let mode = self.settings.reveal_mode;
        let mut changed = false;
        for msg in &mut self.messages {
            if msg.reveal.tick(mode, now) {
                changed = true;
            }
        }
        changed
    }

    pub fn expire_transient_ui(&mut self) {
        if let Some(ref toast) = self.toast {
            if toast.is_expired() {
                self.toast = None;
            }
        }
        if let Some((_, at)) = self.pending_confirm {
            if at.elapsed() > std::time::Duration::from_secs(2) {
                self.pending_confirm = None;
            }
        }
        self.cleanup_typing();
        self.cleanup_expired();
    }

    pub fn request_confirm(&mut self, kind: PendingConfirmKind) -> bool {
        if let Some((prev_kind, at)) = self.pending_confirm {
            if prev_kind == kind && at.elapsed() <= std::time::Duration::from_secs(2) {
                self.pending_confirm = None;
                return true;
            }
        }
        self.pending_confirm = Some((kind, Instant::now()));
        false
    }

    pub fn cycle_focus(&mut self, reverse: bool) {
        use Focus::*;
        self.focus = if reverse {
            match self.focus {
                Input => Chat,
                Chat => Sidebar,
                Sidebar => Input,
            }
        } else {
            match self.focus {
                Input => Sidebar,
                Sidebar => Chat,
                Chat => Input,
            }
        };
    }

    /// Add a message explicitly routed to a specific `#channel` or `@DM` conversation target,
    /// with optional quoted reply context and automatic unread-counter tracking.
    #[allow(clippy::too_many_arguments)]
    pub fn add_msg_in_room(
        &mut self,
        id: u64,
        sender: String,
        content: String,
        kind: MessageKind,
        ttl_seconds: Option<u64>,
        target: ConversationTarget,
        reply_to: Option<(u64, String, String)>,
    ) -> u64 {
        let is_local = sender == self.username || sender.starts_with("You ");
        let reveal = MessageReveal::new(&content, self.settings.reveal_mode, is_local);
        let expires_at = ttl_seconds.map(|s| Utc::now() + Duration::seconds(s as i64));

        // Register channel / DM peer in sidebar automatically
        match &target {
            ConversationTarget::Channel(ch) => {
                if !self.channels.iter().any(|c| c == ch) {
                    self.channels.push(ch.clone());
                }
            }
            ConversationTarget::Direct(peer) => {
                if peer != &self.username && !self.dm_peers.iter().any(|p| p == peer) {
                    self.dm_peers.push(peer.clone());
                }
            }
        }

        // Track unread count if arriving in a background room (or while on Vault/Intel tab)
        if !is_local
            && kind != MessageKind::System
            && (target != self.active_target || self.current_tab != Tab::Comms)
        {
            *self.unread_counts.entry(target.clone()).or_insert(0) += 1;
        }

        let same_room = target == self.active_target;
        self.messages.push(SecureMessage {
            id,
            sender,
            content,
            timestamp: Utc::now(),
            expires_at,
            read_by: vec![],
            reactions: HashMap::new(),
            kind,
            reveal,
            target,
            reply_to,
            file_offer_id: None,
        });
        if self.messages.len() > MAX_MESSAGES {
            self.messages.drain(0..self.messages.len() - MAX_MESSAGES);
        }
        if same_room && self.follow_tail {
            self.selected_msg_index = None;
        }
        id
    }

    pub fn add_msg_with_id(
        &mut self,
        id: u64,
        sender: String,
        content: String,
        kind: MessageKind,
        ttl_seconds: Option<u64>,
    ) -> u64 {
        let target = if kind == MessageKind::DirectMessage {
            if let Some(peer) = sender.strip_prefix("You -> ") {
                ConversationTarget::Direct(peer.trim().to_string())
            } else if sender != self.username {
                ConversationTarget::Direct(sender.clone())
            } else {
                self.active_target.clone()
            }
        } else if kind == MessageKind::System {
            self.active_target.clone()
        } else {
            ConversationTarget::Channel(self.group.clone())
        };
        self.add_msg_in_room(id, sender, content, kind, ttl_seconds, target, None)
    }

    pub fn add_msg(&mut self, sender: String, content: String) -> u64 {
        let id = self.next_local_id;
        self.next_local_id += 1;
        let kind = if sender == "SYSTEM" {
            MessageKind::System
        } else {
            MessageKind::Normal
        };
        self.add_msg_with_id(id, sender, content, kind, None)
    }

    pub fn add_ttl_msg(
        &mut self,
        id: u64,
        sender: String,
        content: String,
        ttl_seconds: u64,
    ) -> u64 {
        self.add_msg_with_id(
            id,
            sender,
            content,
            MessageKind::DirectMessage,
            Some(ttl_seconds),
        )
    }

    pub fn add_log(&mut self, log: String) {
        let id = self.next_local_id;
        self.next_local_id += 1;
        let reveal = MessageReveal::new(&log, RevealMode::Instant, true);
        self.system_logs.push(SecureMessage {
            id,
            sender: "SYSTEM".to_string(),
            content: log,
            timestamp: Utc::now(),
            expires_at: None,
            read_by: vec![],
            reactions: HashMap::new(),
            kind: MessageKind::System,
            reveal,
            target: ConversationTarget::Channel(self.group.clone()),
            reply_to: None,
            file_offer_id: None,
        });
        if self.system_logs.len() > MAX_SYSTEM_LOGS {
            self.system_logs
                .drain(0..self.system_logs.len() - MAX_SYSTEM_LOGS);
        }
    }

    pub fn add_reaction(&mut self, message_id: u64, emoji: String, sender: String) {
        if let Some(msg) = self.messages.iter_mut().find(|m| m.id == message_id) {
            let entry = msg.reactions.entry(emoji).or_default();
            if !entry.contains(&sender) {
                entry.push(sender);
            }
        }
    }

    pub fn set_typing(&mut self, user: String, is_typing: bool) {
        if is_typing {
            self.typing_users.insert(user, Instant::now());
        } else {
            self.typing_users.remove(&user);
        }
    }

    pub fn get_typing_users(&self) -> Vec<String> {
        let timeout = std::time::Duration::from_secs(3);
        let mut users: Vec<String> = self
            .typing_users
            .iter()
            .filter(|(_, instant)| instant.elapsed() < timeout)
            .map(|(user, _)| user.clone())
            .collect();
        users.sort();
        users
    }

    pub fn cleanup_typing(&mut self) {
        let timeout = std::time::Duration::from_secs(3);
        self.typing_users
            .retain(|_, instant| instant.elapsed() < timeout);
    }

    pub fn mark_read(&mut self, message_id: u64, reader: String) {
        if let Some(msg) = self.messages.iter_mut().find(|m| m.id == message_id) {
            if !msg.read_by.contains(&reader) {
                msg.read_by.push(reader);
            }
        }
    }

    /// Open the floating inline `Ctrl+F` search bar.
    pub fn open_inline_search(&mut self) {
        self.current_tab = Tab::Comms;
        self.inline_search_open = true;
        self.inline_search_scope = SearchScope::Room;
        let q = self.inline_search_query.clone();
        if !q.is_empty() {
            self.perform_search(q);
        }
    }

    /// Close the inline `Ctrl+F` search bar and clear search highlights.
    pub fn close_inline_search(&mut self) {
        self.inline_search_open = false;
        self.inline_search_query.clear();
        self.perform_search(String::new());
        self.focus = Focus::Input;
    }

    pub fn perform_search(&mut self, query: String) {
        self.search_query = query.clone();
        self.inline_search_query = query.clone();
        if query.is_empty() {
            self.is_searching = false;
            self.search_matches.clear();
            self.current_match_index = None;
            self.selected_msg_index = None;
            return;
        }

        let needle = query.to_lowercase();
        self.is_searching = true;

        match self.inline_search_scope {
            SearchScope::Vault => {
                self.search_matches = self
                    .vault_files
                    .iter()
                    .enumerate()
                    .filter(|(_, (name, _))| name.to_lowercase().contains(&needle))
                    .map(|(i, _)| i)
                    .collect();
                self.current_match_index = if self.search_matches.is_empty() {
                    None
                } else {
                    Some(0)
                };
                self.selected_msg_index = None;
            }
            SearchScope::Room | SearchScope::All => {
                let scope = self.inline_search_scope;
                let active = self.active_target.clone();
                self.search_matches = self
                    .messages
                    .iter()
                    .enumerate()
                    .filter(|(_, msg)| {
                        if scope == SearchScope::Room && msg.target != active {
                            return false;
                        }
                        msg.content.to_lowercase().contains(&needle)
                            || msg.sender.to_lowercase().contains(&needle)
                    })
                    .map(|(i, _)| i)
                    .collect();

                if !self.search_matches.is_empty() {
                    let last = self.search_matches.len() - 1;
                    self.current_match_index = Some(last);
                    let target_msg = self.search_matches[last];
                    if scope == SearchScope::All {
                        if let Some(m) = self.messages.get(target_msg) {
                            self.active_target = m.target.clone();
                        }
                    }
                    self.selected_msg_index = Some(target_msg);
                    self.follow_tail = false;
                } else {
                    self.current_match_index = None;
                    self.selected_msg_index = None;
                }
            }
        }
    }

    pub fn next_match(&mut self) {
        if self.search_matches.is_empty() {
            return;
        }
        if let Some(curr) = self.current_match_index {
            let next = if curr > 0 {
                curr - 1
            } else {
                self.search_matches.len() - 1
            };
            self.current_match_index = Some(next);
            if self.inline_search_scope == SearchScope::Vault {
                let idx = self.search_matches[next];
                self.vault_state.select(Some(idx));
            } else {
                let target_msg = self.search_matches[next];
                if self.inline_search_scope == SearchScope::All {
                    if let Some(m) = self.messages.get(target_msg) {
                        self.active_target = m.target.clone();
                    }
                }
                self.selected_msg_index = Some(target_msg);
                self.follow_tail = false;
            }
        }
    }

    pub fn prev_match(&mut self) {
        if self.search_matches.is_empty() {
            return;
        }
        if let Some(curr) = self.current_match_index {
            let prev = if curr + 1 < self.search_matches.len() {
                curr + 1
            } else {
                0
            };
            self.current_match_index = Some(prev);
            if self.inline_search_scope == SearchScope::Vault {
                let idx = self.search_matches[prev];
                self.vault_state.select(Some(idx));
            } else {
                let target_msg = self.search_matches[prev];
                if self.inline_search_scope == SearchScope::All {
                    if let Some(m) = self.messages.get(target_msg) {
                        self.active_target = m.target.clone();
                    }
                }
                self.selected_msg_index = Some(target_msg);
                self.follow_tail = false;
            }
        }
    }

    pub fn cleanup_expired(&mut self) {
        let now = Utc::now();
        self.messages
            .retain(|msg| msg.expires_at.map_or(true, |expiry| expiry > now));
    }

    pub fn scroll_lines(&mut self, delta: i32) {
        let max_scroll = self
            .hit_areas
            .chat_total_lines
            .saturating_sub(self.hit_areas.chat_viewport_lines) as usize;
        if delta < 0 {
            let step = (-delta) as usize;
            if self.follow_tail {
                self.scroll_offset = max_scroll.saturating_sub(step);
            } else {
                self.scroll_offset = self.scroll_offset.saturating_sub(step);
            }
            self.follow_tail = false;
        } else if delta > 0 {
            let step = delta as usize;
            let next = self.scroll_offset.saturating_add(step);
            if next >= max_scroll {
                self.scroll_offset = max_scroll;
                self.follow_tail = true;
            } else {
                self.scroll_offset = next;
                self.follow_tail = false;
            }
        }
    }

    pub fn jump_to_bottom(&mut self) {
        self.follow_tail = true;
        self.selected_msg_index = None;
    }

    pub fn clear_vault_live_preview(&mut self) {
        // Dropping VaultPreviewState automatically zeroizes decrypted RAM buffers!
        self.vault_live_preview = None;
        self.vault_preview_filename = None;
        self.vault_confirm_delete = None;
    }

    pub fn set_tab(&mut self, tab: Tab) {
        if self.current_tab == Tab::Vault && tab != Tab::Vault {
            self.clear_vault_live_preview();
            self.vault_filter_active = false;
        }
        self.current_tab = tab;
        if tab == Tab::Comms {
            self.unread_counts.remove(&self.active_target);
        } else if tab == Tab::Vault
            && self.vault_state.selected().is_none()
            && !self.vault_files.is_empty()
        {
            self.vault_state.select(Some(0));
        }
    }

    pub fn next_tab(&mut self) {
        let next = match self.current_tab {
            Tab::Comms => Tab::Vault,
            Tab::Vault => Tab::Intel,
            Tab::Intel => Tab::Comms,
        };
        self.set_tab(next);
    }

    pub fn prev_tab(&mut self) {
        let prev = match self.current_tab {
            Tab::Comms => Tab::Intel,
            Tab::Vault => Tab::Comms,
            Tab::Intel => Tab::Vault,
        };
        self.set_tab(prev);
    }

    // --- File Browser Logic ---

    pub fn open_browser(&mut self, for_vault: bool) {
        self.active_modal = ActiveModal::FileBrowser { for_vault };
        self.refresh_dir();
        self.browser_state.select(Some(0));
    }

    pub fn refresh_dir(&mut self) {
        self.dir_entries.clear();
        if self.current_dir.parent().is_some() {
            self.dir_entries.push(PathBuf::from(".."));
        }

        if let Ok(entries) = std::fs::read_dir(&self.current_dir) {
            let mut dirs = vec![];
            let mut files = vec![];

            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                } else {
                    files.push(path);
                }
            }

            dirs.sort();
            files.sort();

            self.dir_entries.extend(dirs);
            self.dir_entries.extend(files);
        }
    }

    pub fn browser_navigate(&mut self, up: bool) {
        if self.dir_entries.is_empty() {
            return;
        }
        let i = match self.browser_state.selected() {
            Some(i) => {
                if up {
                    if i == 0 {
                        self.dir_entries.len() - 1
                    } else {
                        i - 1
                    }
                } else if i >= self.dir_entries.len() - 1 {
                    0
                } else {
                    i + 1
                }
            }
            None => 0,
        };
        self.browser_state.select(Some(i));
    }

    pub fn browser_select(&mut self) -> Option<(String, bool)> {
        let for_vault = matches!(
            self.active_modal,
            ActiveModal::FileBrowser { for_vault: true }
        );
        if let Some(i) = self.browser_state.selected() {
            if let Some(selected) = self.dir_entries.get(i).cloned() {
                if selected == PathBuf::from("..") {
                    if let Some(parent) = self.current_dir.parent() {
                        self.current_dir = parent.to_path_buf();
                        self.refresh_dir();
                        self.browser_state.select(Some(0));
                    }
                    return None;
                }
                if selected.is_dir() {
                    self.current_dir = selected;
                    self.refresh_dir();
                    self.browser_state.select(Some(0));
                    return None;
                } else {
                    self.active_modal = ActiveModal::None;
                    return Some((selected.to_string_lossy().to_string(), for_vault));
                }
            }
        }
        None
    }

    /// Vault files filtered by the inline Vault Studio filter (`/`).
    /// Internal `.isotope_*.json` system metadata files are hidden by default unless
    /// `vault_show_system_files` is toggled on (`.`).
    pub fn filtered_vault_files(&self) -> Vec<(usize, &(String, u64))> {
        let q = self.vault_filter.trim().to_lowercase();
        let show_sys = self.vault_show_system_files;
        self.vault_files
            .iter()
            .enumerate()
            .filter(|(_, (name, _))| {
                if !show_sys && isotope_vault::is_protected_vault_entry(name) {
                    return false;
                }
                q.is_empty() || name.to_lowercase().contains(&q)
            })
            .collect()
    }

    pub fn vault_navigate(&mut self, up: bool) {
        let count = self.filtered_vault_files().len();
        if count == 0 {
            self.vault_state.select(None);
            self.clear_vault_live_preview();
            return;
        }
        let i = match self.vault_state.selected() {
            Some(i) => {
                let cur = i.min(count - 1);
                if up {
                    if cur == 0 {
                        count - 1
                    } else {
                        cur - 1
                    }
                } else if cur >= count - 1 {
                    0
                } else {
                    cur + 1
                }
            }
            None => 0,
        };
        self.vault_state.select(Some(i));
        self.vault_confirm_delete = None;
    }

    pub fn selected_vault_file(&self) -> Option<String> {
        let filtered = self.filtered_vault_files();
        self.vault_state
            .selected()
            .and_then(|i| filtered.get(i))
            .map(|(_, (name, _))| name.clone())
    }
}
