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
    let (Some(id_s), Some(sender), Some(snippet)) = (parts.next(), parts.next(), parts.next()) else {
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
    // v6.1 additions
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

    // v6.0 Multi-Channel, Pinboard, Command Palette, History Search, Vault Preview & Telemetry HUD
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

    // v6.1 Fluid Workspace: Rooms, Unread Counters, Inline Search, Composer Chips & Split Vault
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

