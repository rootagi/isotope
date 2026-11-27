//! Complete Big-Logo Interactive Client Login, Registration, Ghost Mode, Shamir Recovery,
//! Duress Unlock, Encrypted Hub Bookmarks & Animated Handshake TUI Wizard.
//!
//! 100% ISOTOPE-branded (zero third-party notices inside the TUI).

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::Result;
use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Direction, Flex, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Widget, Wrap};
use ratatui::Terminal;
use unicode_width::UnicodeWidthStr;

use isotope_crypto::{
    combine_shards, split_secret, validate_password, Identity, RecoveryShard, SafetyNumber,
    TrustState, TrustStore,
};
use isotope_net::{parse_proxy_chain, parse_target_address};
use isotope_vault::{
    load_bookmarks, load_profile, load_trust_store, parse_invite_uri, save_bookmarks, save_profile,
    save_trust_store, upsert_bookmark, HiddenVault, HubBookmark, TransportKind, VaultProfile,
    DEFAULT_HIDDEN_VAULT_BLOCKS,
};

use crate::ui::color::blend_color;
use crate::ui::glyphs;
use crate::ui::selection::DragSelection;
use crate::ui::terminal::{
    copy_to_clipboard, probe_terminal_caps, read_from_clipboard, GraphicsMode,
};
use crate::ui::theme::{Theme, ThemeKind};
use crate::ui::widgets::logo::render_logo_adaptive;
use crate::ui::widgets::shortcuts_bar::render_shortcuts_bar;
use crate::ui::widgets::slash_dropdown::truncate_width;
use crate::ui::widgets::toast::{render_toast, Toast, ToastLevel};

/// Screen states for the Big-Logo Client Auth & Connection Wizard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthScreen {
    /// Case 1A: First-time welcome (no local Vault found).
    WelcomeFirstTime,
    /// Case 1B: Create encrypted identity + Real & optional Duress passwords.
    CreateIdentity,
    /// Case 1C: Optional Shamir 3-of-5 recovery shards display after creation.
    ShamirBackup,
    /// Case 2A: Returning user masked password unlock (handles Real & Duress identically).
    VaultSignIn,
    /// Case 3: Ephemeral zero-disk Ghost session callsign picker.
    GhostSetup,
    /// Case 4: Shamir M-of-N recovery shard entry + new password reset.
    ShamirRecover,
    /// Case 2B: Saved encrypted Hub bookmarks + new `.onion` / `isotope://` / LAN connection form.
    HubConnect,
    /// Case 2C: Live animated Handshake & TOFU Hub Fingerprint pinning screen.
    Connecting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandshakeStepState {
    Pending,
    Active,
    Done,
    WaitingApproval,
    Failed,
}

#[derive(Debug, Clone)]
pub struct HandshakeStep {
    pub label: String,
    pub detail: String,
    pub state: HandshakeStepState,
}

/// Resolved connection & session bundle returned once the user completes the Wizard.
pub struct ConnectionParams {
    pub data_dir: PathBuf,
    pub username: String,
    pub address: String,
    pub peer_fingerprint: String,
    pub channel: String,
    pub transport: TransportKind,
    pub cover_traffic: bool,
    pub is_ghost: bool,
    pub is_duress: bool,
    pub transcript_logging: bool,
    pub identity: Identity,
    pub vault: Option<HiddenVault>,
    pub trust_store: TrustStore,
}

/// Final outcome of running the interactive Client Auth Wizard.
pub enum AuthOutcome {
    Connect(Box<ConnectionParams>),
    LaunchDemo,
    Quit,
}

/// Background Argon2id KDF & Vault operation result so the TUI stays animated instead of freezing.
enum PendingAuthResult {
    Created {
        identity: Identity,
        vault: HiddenVault,
        profile: VaultProfile,
        shards: Vec<String>,
    },
    SignedIn {
        identity: Identity,
        vault: Option<HiddenVault>,
        is_duress: bool,
        profile: VaultProfile,
        bookmarks: Vec<HubBookmark>,
        trust_store: TrustStore,
    },
    CreateError(String),
    SignInFailed,
}

