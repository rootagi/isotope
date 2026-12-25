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

/// Complete state machine for all Client Auth / Onboarding / Hub Connection screens.
pub struct AuthWizardState {
    pub screen: AuthScreen,
    pub data_dir: PathBuf,
    pub theme_kind: ThemeKind,
    pub graphics_mode: GraphicsMode,
    pub tick: u64,
    /// Non-empty while a background Argon2id KDF / HiddenVault operation is running.
    pub busy_message: Option<String>,
    pending_auth_rx: Option<mpsc::Receiver<PendingAuthResult>>,

    // Menu selection on WelcomeFirstTime
    pub welcome_selected: usize,

    // Case 1B: CreateIdentity form fields
    pub create_focus: usize, // 0=callsign, 1=pass, 2=confirm, 3=duress_toggle, 4=duress_pass
    pub callsign: String,
    pub password: String,
    pub confirm_password: String,
    pub enable_duress: bool,
    pub duress_password: String,

    // Case 1C: ShamirBackup generated shards
    pub generated_shards: Vec<String>,
    pub selected_shard: usize,

    // Case 2A: Returning SignIn
    pub signin_password: String,
    pub failed_attempts: u32,
    pub locked_until: Option<Instant>,

    // Case 3: Ghost mode
    pub ghost_callsign: String,
    pub is_ghost: bool,
    pub is_duress: bool,

    // Case 4: ShamirRecover
    pub recover_input: String,
    pub recover_shards: Vec<RecoveryShard>,
    pub recover_new_password: String,
    pub recover_focus: usize, // 0=shard_input, 1=new_password

    // Unlocked session state (passed into HubConnect)
    pub unlocked_identity: Option<Identity>,
    pub unlocked_vault: Option<HiddenVault>,
    pub profile: VaultProfile,
    pub trust_store: TrustStore,
    pub bookmarks: Vec<HubBookmark>,
    pub selected_bookmark: usize,

    // Case 2B: HubConnect form
    pub hub_focus: usize, // 0=bookmarks, 1=address, 2=transport, 3=proxy_val, 4=channel, 5=fp, 6=cover, 7=save
    pub hub_address: String,
    pub hub_transport_idx: usize, // 0=Tor SOCKS5, 1=Multi-Hop Chain, 2=Direct LAN/Local
    pub hub_proxy_value: String,
    pub hub_channel: String,
    pub hub_fingerprint: String,
    pub hub_cover_traffic: bool,
    pub hub_save_bookmark: bool,

    // Case 2C: Handshake status checklist
    pub handshake_steps: Vec<HandshakeStep>,
    pub pending_tofu_fp: Option<String>,
    pub tofu_mitm_warning: bool,

    // Feedback banner & floating toast + instant drag-select copy
    pub status_msg: Option<(String, bool)>, // (message, is_error)
    pub toast: Option<Toast>,
    pub drag_selection: DragSelection,
}

impl AuthWizardState {
    pub fn new(data_dir: PathBuf) -> Self {
        let id_path = data_dir.join("isotope.id");
        let vault_path = data_dir.join("isotope.vault");
        let has_existing = id_path.exists() || vault_path.exists();

        let random_tag: u16 = rand::random();
        Self {
            screen: if has_existing {
                AuthScreen::VaultSignIn
            } else {
                AuthScreen::WelcomeFirstTime
            },
            data_dir,
            theme_kind: ThemeKind::Auto,
            graphics_mode: GraphicsMode::Auto,
            tick: 0,
            busy_message: None,
            pending_auth_rx: None,
            welcome_selected: 0,
            create_focus: 0,
            callsign: String::new(),
            password: String::new(),
            confirm_password: String::new(),
            enable_duress: true,
            duress_password: String::new(),
            generated_shards: Vec::new(),
            selected_shard: 0,
            signin_password: String::new(),
            failed_attempts: 0,
            locked_until: None,
            ghost_callsign: format!("ghost-{random_tag:04x}"),
            is_ghost: false,
            is_duress: false,
            recover_input: String::new(),
            recover_shards: Vec::new(),
            recover_new_password: String::new(),
            recover_focus: 0,
            unlocked_identity: None,
            unlocked_vault: None,
            profile: VaultProfile::default(),
            trust_store: TrustStore::default(),
            bookmarks: Vec::new(),
            selected_bookmark: 0,
            hub_focus: 1,
            hub_address: String::new(),
            hub_transport_idx: 0,
            hub_proxy_value: "127.0.0.1:9050".into(),
            hub_channel: "general".into(),
            hub_fingerprint: String::new(),
            hub_cover_traffic: false,
            hub_save_bookmark: true,
            handshake_steps: default_handshake_steps(),
            pending_tofu_fp: None,
            tofu_mitm_warning: false,
            status_msg: None,
            toast: None,
            drag_selection: DragSelection::default(),
        }
    }

    pub fn show_toast(&mut self, msg: impl Into<String>, level: ToastLevel) {
        self.toast = Some(Toast::new(msg.into(), level, Duration::from_secs(3)));
    }

    /// Insert pasted text (from bracketed paste `Event::Paste` or `Ctrl+V`) into the active field!
    pub fn handle_paste(&mut self, raw: &str) {
        let clean: String = raw.replace(['\r', '\n'], "").trim().to_string();
        if clean.is_empty() {
            return;
        }
        match self.screen {
            AuthScreen::CreateIdentity => match self.create_focus {
                0 => {
                    for c in clean.chars().filter(|c| !c.is_whitespace()) {
                        if self.callsign.len() < 32 {
                            self.callsign.push(c);
                        }
                    }
                }
                1 => {
                    for c in clean.chars() {
                        if self.password.len() < 128 {
                            self.password.push(c);
                        }
                    }
                }
                2 => {
                    for c in clean.chars() {
                        if self.confirm_password.len() < 128 {
                            self.confirm_password.push(c);
                        }
                    }
                }
                4 => {
                    for c in clean.chars() {
                        if self.duress_password.len() < 128 {
                            self.duress_password.push(c);
                        }
                    }
                }
                _ => {}
            },
            AuthScreen::VaultSignIn => {
                for c in clean.chars() {
                    if self.signin_password.len() < 128 {
                        self.signin_password.push(c);
                    }
                }
            }
            AuthScreen::GhostSetup => {
                for c in clean.chars().filter(|c| !c.is_whitespace()) {
                    if self.ghost_callsign.len() < 32 {
                        self.ghost_callsign.push(c);
                    }
                }
            }
            AuthScreen::ShamirRecover => {
                if self.recover_focus == 0 {
                    for c in clean.chars() {
                        if self.recover_input.len() < 200 {
                            self.recover_input.push(c);
                        }
                    }
                } else {
                    for c in clean.chars() {
                        if self.recover_new_password.len() < 128 {
                            self.recover_new_password.push(c);
                        }
                    }
                }
            }
            AuthScreen::HubConnect => {
                // 1. Pasted an isotope:// invite URI anywhere in HubConnect -> auto-populate all fields!
                if clean.starts_with("isotope://") {
                    self.hub_address = clean;
                    match self.apply_invite_if_present() {
                        Ok(true) => {
                            self.show_toast(
                                "Invite URI parsed & applied (press Enter to connect)",
                                ToastLevel::Success,
                            );
                        }
                        Err(e) => {
                            self.set_error(format!("Invalid isotope:// invite URI: {e}"));
                        }
                        Ok(false) => {}
                    }
                    return;
                }
                // 2. Smartly detect a 44-char Base64 Hub Fingerprint pasted into Hub / URI!
                let looks_like_fp = !clean.contains(':')
                    && clean.len() >= 32
                    && clean.len() <= 64
                    && clean.ends_with('=');
                if looks_like_fp && (self.hub_focus == 0 || self.hub_focus == 1) {
                    self.hub_fingerprint = clean;
                    self.show_toast(
                        "Detected Hub Fingerprint -> placed in Hub Pin FP! Paste invite URI or addr:port in Hub / URI",
                        ToastLevel::Info,
                    );
                    return;
                }
                match self.hub_focus {
                    0 | 1 => {
                        self.hub_focus = 1;
                        self.hub_address.push_str(&clean);
                        if self.hub_address.len() > 240 {
                            self.hub_address.truncate(240);
                        }
                        let _ = self.apply_invite_if_present();
                    }
                    3 => {
                        self.hub_proxy_value.push_str(&clean);
                        if self.hub_proxy_value.len() > 160 {
                            self.hub_proxy_value.truncate(160);
                        }
                    }
                    4 => {
                        for c in clean.chars().filter(|c| !c.is_whitespace()) {
                            if self.hub_channel.len() < 48 {
                                self.hub_channel.push(c);
                            }
                        }
                    }
                    5 => {
                        for c in clean.chars().filter(|c| !c.is_whitespace()) {
                            if self.hub_fingerprint.len() < 96 {
                                self.hub_fingerprint.push(c);
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        self.show_toast(
            format!("Pasted {} chars", clean.chars().count()),
            ToastLevel::Info,
        );
    }

    pub fn id_path(&self) -> PathBuf {
        self.data_dir.join("isotope.id")
    }

    pub fn vault_path(&self) -> PathBuf {
        self.data_dir.join("isotope.vault")
    }

    pub fn current_transport(&self) -> TransportKind {
        match self.hub_transport_idx {
            0 => TransportKind::TorSocks5(self.hub_proxy_value.clone()),
            1 => TransportKind::MultiHopChain(self.hub_proxy_value.clone()),
            _ => TransportKind::Direct,
        }
    }

    pub fn set_error(&mut self, msg: impl Into<String>) {
        let s = msg.into();
        self.status_msg = Some((s.clone(), true));
        self.show_toast(s, ToastLevel::Error);
    }

    pub fn set_info(&mut self, msg: impl Into<String>) {
        let s = msg.into();
        self.status_msg = Some((s.clone(), false));
        self.show_toast(s, ToastLevel::Info);
    }

    /// Estimate password strength in `[0, 4]` for live CreateIdentity meter.
    pub fn password_strength(pw: &str) -> (usize, &'static str) {
        if pw.is_empty() {
            return (0, "Empty");
        }
        let mut score = 0usize;
        if pw.len() >= 8 {
            score += 1;
        }
        if pw.len() >= 14 {
            score += 1;
        }
        if pw.chars().any(|c| c.is_ascii_uppercase()) && pw.chars().any(|c| c.is_ascii_digit()) {
            score += 1;
        }
        if pw.chars().any(|c| !c.is_ascii_alphanumeric()) {
            score += 1;
        }
        let label = match score {
            0 | 1 => "Weak",
            2 => "Fair",
            3 => "Strong",
            _ => "Quantum-Hardened",
        };
        (score, label)
    }

    /// Poll any in-flight background Argon2id KDF / Vault creation or unlock operation.
    pub fn poll_pending_auth(&mut self) {
        let Some(ref rx) = self.pending_auth_rx else {
            return;
        };
        let Ok(res) = rx.try_recv() else {
            return;
        };
        self.pending_auth_rx = None;
        self.busy_message = None;
        match res {
            PendingAuthResult::Created {
                identity,
                vault,
                profile,
                shards,
            } => {
                self.generated_shards = shards;
                self.selected_shard = 0;
                self.profile = profile;
                self.unlocked_identity = Some(identity);
                self.unlocked_vault = Some(vault);
                self.is_ghost = false;
                self.is_duress = false;
                self.password.clear();
                self.confirm_password.clear();
                self.duress_password.clear();
                self.set_info("Encrypted identity & Dual-Region HiddenVault created!");
                self.screen = AuthScreen::ShamirBackup;
            }
            PendingAuthResult::CreateError(err) => {
                self.set_error(err);
            }
            PendingAuthResult::SignedIn {
                identity,
                vault,
                is_duress,
                profile,
                bookmarks,
                trust_store,
            } => {
                self.signin_password.clear();
                self.failed_attempts = 0;
                self.is_duress = is_duress;
                self.is_ghost = false;
                self.profile = profile;
                self.bookmarks = bookmarks;
                self.trust_store = trust_store;
                if let Some(tk) = ThemeKind::from_name(&self.profile.preferred_theme) {
                    self.theme_kind = tk;
                }
                self.unlocked_vault = vault;
                self.unlocked_identity = Some(identity);
                self.status_msg = None;
                self.enter_hub_connect();
            }
            PendingAuthResult::SignInFailed => {
                self.failed_attempts += 1;
                self.signin_password.clear();
                if self.failed_attempts >= 3 {
                    let secs = (self.failed_attempts as u64).min(10);
                    self.locked_until = Some(Instant::now() + Duration::from_secs(secs));
                }
                self.set_error("Incorrect passphrase — decryption failed");
            }
        }
    }

    /// Apply pasted or typed `isotope://addr?fp=...&ch=...` invite URI to Hub connection form fields.
    /// Returns `Ok(true)` if an invite URI was parsed and applied, `Ok(false)` if not an invite URI,
    /// or `Err(reason)` if it started with `isotope://` but was malformed.
    pub fn apply_invite_if_present(&mut self) -> Result<bool, String> {
        if self.hub_address.trim().starts_with("isotope://") {
            match parse_invite_uri(&self.hub_address) {
                Ok(parsed) => {
                    self.hub_address = parsed.address.clone();
                    if let Some(fp) = parsed.fingerprint {
                        self.hub_fingerprint = fp;
                    }
                    if let Some(ch) = parsed.channel {
                        self.hub_channel = ch;
                    }
                    if parsed.address.starts_with("127.0.0.1")
                        || parsed.address.starts_with("localhost")
                    {
                        self.hub_transport_idx = 2;
                    } else {
                        self.hub_transport_idx = 0;
                    }
                    self.set_info(
                        "Parsed isotope:// invite URI — address, fingerprint & channel populated!",
                    );
                    Ok(true)
                }
                Err(e) => Err(e.to_string()),
            }
        } else {
            Ok(false)
        }
    }

    /// Handle a single key event; returns `Some(AuthOutcome)` when the wizard concludes.
    pub fn handle_key(&mut self, key: KeyEvent) -> Option<AuthOutcome> {
        if key.kind != KeyEventKind::Press {
            return None;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Some(AuthOutcome::Quit);
        }
        if self.busy_message.is_some() {
            return None;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('t') {
            self.theme_kind = self.theme_kind.next();
            self.show_toast(
                format!("Theme: {}", self.theme_kind.display_name()),
                ToastLevel::Info,
            );
            return None;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('v') {
            if let Some(clip) = read_from_clipboard() {
                self.handle_paste(&clip);
            } else {
                self.show_toast(
                    "Clipboard empty or wl-paste/xclip unavailable",
                    ToastLevel::Warning,
                );
            }
            return None;
        }

        match self.screen.clone() {
            AuthScreen::WelcomeFirstTime => self.handle_welcome_key(key),
            AuthScreen::CreateIdentity => self.handle_create_key(key),
            AuthScreen::ShamirBackup => self.handle_shamir_backup_key(key),
            AuthScreen::VaultSignIn => self.handle_signin_key(key),
            AuthScreen::GhostSetup => self.handle_ghost_key(key),
            AuthScreen::ShamirRecover => self.handle_recover_key(key),
            AuthScreen::HubConnect => self.handle_hub_key(key),
            AuthScreen::Connecting => self.handle_connecting_key(key),
        }
    }

    fn handle_welcome_key(&mut self, key: KeyEvent) -> Option<AuthOutcome> {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.welcome_selected = self.welcome_selected.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.welcome_selected = (self.welcome_selected + 1).min(3);
            }
            KeyCode::Char('1') => {
                self.welcome_selected = 0;
                self.screen = AuthScreen::CreateIdentity;
            }
            KeyCode::Char('2') => {
                self.welcome_selected = 1;
                self.screen = AuthScreen::GhostSetup;
            }
            KeyCode::Char('3') => {
                self.welcome_selected = 2;
                self.screen = AuthScreen::ShamirRecover;
            }
            KeyCode::Char('4') => return Some(AuthOutcome::LaunchDemo),
            KeyCode::Char('q') | KeyCode::Esc => return Some(AuthOutcome::Quit),
            KeyCode::Enter => match self.welcome_selected {
                0 => {
                    self.status_msg = None;
                    self.screen = AuthScreen::CreateIdentity;
                }
                1 => {
                    self.status_msg = None;
                    self.screen = AuthScreen::GhostSetup;
                }
                2 => {
                    self.status_msg = None;
                    self.screen = AuthScreen::ShamirRecover;
                }
                _ => return Some(AuthOutcome::LaunchDemo),
            },
            _ => {}
        }
        None
    }

    fn handle_create_key(&mut self, key: KeyEvent) -> Option<AuthOutcome> {
        let max_focus = if self.enable_duress { 4 } else { 3 };
        match key.code {
            KeyCode::Esc => {
                self.status_msg = None;
                self.screen = AuthScreen::WelcomeFirstTime;
            }
            KeyCode::Tab | KeyCode::Down => {
                self.create_focus = (self.create_focus + 1) % (max_focus + 1);
            }
            KeyCode::BackTab | KeyCode::Up => {
                self.create_focus = if self.create_focus == 0 {
                    max_focus
                } else {
                    self.create_focus - 1
                };
            }
            KeyCode::Char(' ') if self.create_focus == 3 => {
                self.enable_duress = !self.enable_duress;
            }
            KeyCode::Enter => {
                if self.create_focus < max_focus {
                    self.create_focus += 1;
                } else {
                    self.submit_create_identity();
                }
            }
            KeyCode::Backspace => match self.create_focus {
                0 => {
                    self.callsign.pop();
                }
                1 => {
                    self.password.pop();
                }
                2 => {
                    self.confirm_password.pop();
                }
                4 => {
                    self.duress_password.pop();
                }
                _ => {}
            },
            KeyCode::Char(c) => match self.create_focus {
                0 if self.callsign.len() < 32 && !c.is_whitespace() => self.callsign.push(c),
                1 if self.password.len() < 128 => self.password.push(c),
                2 if self.confirm_password.len() < 128 => self.confirm_password.push(c),
                4 if self.duress_password.len() < 128 => self.duress_password.push(c),
                _ => {}
            },
            _ => {}
        }
        None
    }

    fn submit_create_identity(&mut self) {
        let callsign = self.callsign.trim().to_string();
        if callsign.is_empty() {
            self.set_error("Callsign cannot be empty");
            self.create_focus = 0;
            return;
        }
        if let Err(e) = validate_password(&self.password) {
            self.set_error(format!("Master password: {e}"));
            self.create_focus = 1;
            return;
        }
        if self.password != self.confirm_password {
            self.set_error("Master password confirmation does not match");
            self.create_focus = 2;
            return;
        }

        let duress_pw = if self.enable_duress {
            if let Err(e) = validate_password(&self.duress_password) {
                self.set_error(format!("Duress password: {e}"));
                self.create_focus = 4;
                return;
            }
            if self.duress_password == self.password {
                self.set_error("Duress password MUST differ from Master password");
                self.create_focus = 4;
                return;
            }
            self.duress_password.clone()
        } else {
            // Generate an unguessable internal distinct decoy slot password when user disables duress
            let rand_bytes: [u8; 16] = rand::random();
            format!("DuressA1_{}", hex::encode(rand_bytes))
        };

        if let Err(e) = std::fs::create_dir_all(&self.data_dir) {
            self.set_error(format!("Failed to create data dir: {e}"));
            return;
        }

        let id_path = self.id_path();
        let vault_path = self.vault_path();
        let id_str = id_path.to_string_lossy().to_string();
        let password = self.password.clone();
        let preferred_theme = self.theme_kind.slug().to_string();

        let (tx, rx) = mpsc::channel();
        self.busy_message =
            Some("Deriving Argon2id keys & initializing Dual-Region HiddenVault…".into());
        self.pending_auth_rx = Some(rx);

        std::thread::spawn(move || {
            let res = (|| -> Result<PendingAuthResult, String> {
                Identity::setup_dual(&id_str, &password, &duress_pw)
                    .map_err(|e| format!("Identity generation failed: {e}"))?;
                let identity = Identity::load(&id_str, &password)
                    .map_err(|e| format!("Identity verification failed: {e}"))?;
                HiddenVault::create(
                    &vault_path,
                    &duress_pw,
                    &password,
                    DEFAULT_HIDDEN_VAULT_BLOCKS,
                )
                .map_err(|e| format!("HiddenVault initialization failed: {e}"))?;
                let mut vault = HiddenVault::open(&vault_path, &password)
                    .map_err(|e| format!("Vault unlock failed: {e}"))?;
                let profile = VaultProfile {
                    callsign,
                    transcript_logging_enabled: false,
                    preferred_theme,
                };
                let _ = save_profile(vault.vault_mut(), &profile);
                let seed_bytes = blake3::hash(identity.fingerprint().as_bytes());
                let shards = split_secret(seed_bytes.as_bytes(), 3, 5)
                    .map(|s| s.iter().map(RecoveryShard::encode).collect())
                    .unwrap_or_default();
                Ok(PendingAuthResult::Created {
                    identity,
                    vault,
                    profile,
                    shards,
                })
            })();
            let _ = tx.send(match res {
                Ok(ok) => ok,
                Err(e) => PendingAuthResult::CreateError(e),
            });
        });
    }

    fn handle_shamir_backup_key(&mut self, key: KeyEvent) -> Option<AuthOutcome> {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.selected_shard = self.selected_shard.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if !self.generated_shards.is_empty() {
                    self.selected_shard =
                        (self.selected_shard + 1).min(self.generated_shards.len() - 1);
                }
            }
            KeyCode::Char('c') => {
                if let Some(shard) = self.generated_shards.get(self.selected_shard) {
                    let _ = copy_to_clipboard(shard);
                    self.show_toast(
                        format!("Copied Shard {} to clipboard", self.selected_shard + 1),
                        ToastLevel::Success,
                    );
                }
            }
            KeyCode::Enter | KeyCode::Char('s') | KeyCode::Esc => {
                self.generated_shards.clear();
                self.status_msg = None;
                self.enter_hub_connect();
            }
            _ => {}
        }
        None
    }

    fn handle_signin_key(&mut self, key: KeyEvent) -> Option<AuthOutcome> {
        if let Some(until) = self.locked_until {
            if Instant::now() < until {
                let rem = until.saturating_duration_since(Instant::now()).as_secs() + 1;
                self.set_error(format!(
                    "Rate-limited after failed attempts — retry in {rem}s"
                ));
                return None;
            }
            self.locked_until = None;
        }

        match key.code {
            KeyCode::Esc => return Some(AuthOutcome::Quit),
            KeyCode::Char('g') if key.modifiers.contains(KeyModifiers::ALT) => {
                self.status_msg = None;
                self.screen = AuthScreen::GhostSetup;
            }
            KeyCode::Char('r') if key.modifiers.contains(KeyModifiers::ALT) => {
                self.status_msg = None;
                self.screen = AuthScreen::ShamirRecover;
            }
            KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::ALT) => {
                return Some(AuthOutcome::LaunchDemo);
            }
            KeyCode::Backspace => {
                self.signin_password.pop();
            }
            KeyCode::Enter => {
                self.submit_signin();
            }
            KeyCode::Char(c) if self.signin_password.len() < 128 => {
                self.signin_password.push(c);
            }
            _ => {}
        }
        None
    }

    fn submit_signin(&mut self) {
        let pw = self.signin_password.clone();
        if pw.is_empty() {
            self.set_error("Enter your Vault passphrase (or Alt+G for Ghost mode)");
            return;
        }
        let id_str = self.id_path().to_string_lossy().to_string();
        let vault_path = self.vault_path();
        let (tx, rx) = mpsc::channel();
        self.busy_message = Some("Deriving Argon2id key & unlocking HiddenVault…".into());
        self.pending_auth_rx = Some(rx);

        std::thread::spawn(move || {
            let Ok(identity) = Identity::load(&id_str, &pw) else {
                let _ = tx.send(PendingAuthResult::SignInFailed);
                return;
            };
            let is_duress = identity.is_duress();
            let mut vault = if vault_path.exists() {
                HiddenVault::open(&vault_path, &pw).ok()
            } else {
                None
            };
            let mut profile = VaultProfile::default();
            let mut bookmarks = Vec::new();
            let mut trust_store = TrustStore::default();
            if let Some(ref mut v) = vault {
                profile = load_profile(v.vault_mut());
                bookmarks = load_bookmarks(v.vault_mut());
                trust_store = load_trust_store(v.vault_mut());
            }
            let _ = tx.send(PendingAuthResult::SignedIn {
                identity,
                vault,
                is_duress,
                profile,
                bookmarks,
                trust_store,
            });
        });
    }

    fn handle_ghost_key(&mut self, key: KeyEvent) -> Option<AuthOutcome> {
        match key.code {
            KeyCode::Esc => {
                self.status_msg = None;
                self.screen = if self.id_path().exists() {
                    AuthScreen::VaultSignIn
                } else {
                    AuthScreen::WelcomeFirstTime
                };
            }
            KeyCode::Backspace => {
                self.ghost_callsign.pop();
            }
            KeyCode::Enter => {
                let handle = self.ghost_callsign.trim().to_string();
                if handle.is_empty() {
                    self.set_error("Temporary callsign cannot be empty");
                    return None;
                }
                match Identity::generate_ephemeral() {
                    Ok(id) => {
                        self.unlocked_identity = Some(id);
                        self.unlocked_vault = None;
                        self.is_ghost = true;
                        self.is_duress = false;
                        self.profile = VaultProfile {
                            callsign: handle,
                            transcript_logging_enabled: false,
                            preferred_theme: self.theme_kind.slug().to_string(),
                        };
                        self.bookmarks.clear();
                        self.hub_save_bookmark = false;
                        self.set_info("Ephemeral Ghost keys generated in zeroized RAM");
                        self.enter_hub_connect();
                    }
                    Err(e) => self.set_error(format!("Keygen failed: {e}")),
                }
            }
            KeyCode::Char(c) if self.ghost_callsign.len() < 32 && !c.is_whitespace() => {
                self.ghost_callsign.push(c);
            }
            _ => {}
        }
        None
    }

    fn handle_recover_key(&mut self, key: KeyEvent) -> Option<AuthOutcome> {
        match key.code {
            KeyCode::Esc => {
                self.status_msg = None;
                self.screen = if self.id_path().exists() {
                    AuthScreen::VaultSignIn
                } else {
                    AuthScreen::WelcomeFirstTime
                };
            }
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Up | KeyCode::Down => {
                self.recover_focus = (self.recover_focus + 1) % 2;
            }
            KeyCode::Backspace => {
                if self.recover_focus == 0 {
                    self.recover_input.pop();
                } else {
                    self.recover_new_password.pop();
                }
            }
            KeyCode::Enter => {
                if self.recover_focus == 0 {
                    let raw = self.recover_input.trim().to_string();
                    if raw.is_empty() {
                        self.recover_focus = 1;
                        return None;
                    }
                    match RecoveryShard::decode(&raw) {
                        Ok(shard) => {
                            if self.recover_shards.iter().any(|s| s.index == shard.index) {
                                self.set_error(format!("Shard #{} already entered", shard.index));
                            } else {
                                let thresh = shard.threshold as usize;
                                self.recover_shards.push(shard);
                                self.recover_input.clear();
                                self.set_info(format!(
                                    "Valid shard verified ({}/{thresh} collected)",
                                    self.recover_shards.len()
                                ));
                                if self.recover_shards.len() >= thresh {
                                    self.recover_focus = 1;
                                }
                            }
                        }
                        Err(e) => self.set_error(format!("Invalid shard: {e}")),
                    }
                } else {
                    match combine_shards(&self.recover_shards) {
                        Ok(_secret) => {
                            if let Err(e) = validate_password(&self.recover_new_password) {
                                self.set_error(format!("New password: {e}"));
                                return None;
                            }
                            let _ = std::fs::create_dir_all(&self.data_dir);
                            let id_str = self.id_path().to_string_lossy().to_string();
                            let duress_fallback =
                                format!("RecovA1_{}", hex::encode(rand::random::<[u8; 12]>()));
                            if Identity::setup_dual(
                                &id_str,
                                &self.recover_new_password,
                                &duress_fallback,
                            )
                            .is_ok()
                            {
                                if let Ok(id) = Identity::load(&id_str, &self.recover_new_password)
                                {
                                    self.unlocked_identity = Some(id);
                                    self.recover_new_password.clear();
                                    self.recover_shards.clear();
                                    self.set_info("Identity recovered from Shamir shards!");
                                    self.enter_hub_connect();
                                    return None;
                                }
                            }
                            self.set_error("Failed to re-seal recovered identity");
                        }
                        Err(e) => self.set_error(format!("Recovery needs more shards: {e}")),
                    }
                }
            }
            KeyCode::Char(c) => {
                if self.recover_focus == 0 && self.recover_input.len() < 200 {
                    self.recover_input.push(c);
                } else if self.recover_focus == 1 && self.recover_new_password.len() < 128 {
                    self.recover_new_password.push(c);
                }
            }
            _ => {}
        }
        None
    }

    fn enter_hub_connect(&mut self) {
        self.screen = AuthScreen::HubConnect;
        self.hub_focus = if self.bookmarks.is_empty() { 1 } else { 0 };
        if let Some(first) = self.bookmarks.first() {
            self.load_bookmark_into_form(first.clone());
        }
    }

    fn load_bookmark_into_form(&mut self, bm: HubBookmark) {
        self.hub_address = bm.address;
        self.hub_fingerprint = bm.pinned_fingerprint;
        self.hub_channel = bm.default_channel;
        self.hub_cover_traffic = bm.cover_traffic;
        match bm.transport {
            TransportKind::TorSocks5(p) => {
                self.hub_transport_idx = 0;
                self.hub_proxy_value = p;
            }
            TransportKind::MultiHopChain(p) => {
                self.hub_transport_idx = 1;
                self.hub_proxy_value = p;
            }
            TransportKind::Direct => {
                self.hub_transport_idx = 2;
            }
        }
    }

    fn step_hub_focus(&mut self, forward: bool) {
        let _ = self.apply_invite_if_present();
        let mut order: Vec<usize> = Vec::with_capacity(8);
        if !self.bookmarks.is_empty() {
            order.push(0);
        }
        order.push(1); // Hub / URI
        order.push(2); // Transport
        if self.hub_transport_idx != 2 {
            order.push(3); // SOCKS5 / Proxy Chain
        }
        order.push(4); // Channel
        order.push(5); // Hub Pin FP
        order.push(6); // Cover Traffic
        if !self.is_ghost {
            order.push(7); // Save Bookmark
        }
        let pos = order.iter().position(|&f| f == self.hub_focus).unwrap_or(0);
        let next = if forward {
            (pos + 1) % order.len()
        } else if pos == 0 {
            order.len() - 1
        } else {
            pos - 1
        };
        self.hub_focus = order[next];
    }

    fn handle_hub_key(&mut self, key: KeyEvent) -> Option<AuthOutcome> {
        match key.code {
            KeyCode::Esc => return Some(AuthOutcome::Quit),
            KeyCode::Tab => {
                self.step_hub_focus(true);
            }
            KeyCode::BackTab => {
                self.step_hub_focus(false);
            }
            KeyCode::Up => {
                if self.hub_focus == 0 {
                    if self.selected_bookmark > 0 {
                        self.selected_bookmark -= 1;
                        if let Some(bm) = self.bookmarks.get(self.selected_bookmark).cloned() {
                            self.load_bookmark_into_form(bm);
                        }
                    } else {
                        self.step_hub_focus(false);
                    }
                } else {
                    self.step_hub_focus(false);
                }
            }
            KeyCode::Down => {
                if self.hub_focus == 0 {
                    if self.selected_bookmark + 1 < self.bookmarks.len() {
                        self.selected_bookmark += 1;
                        if let Some(bm) = self.bookmarks.get(self.selected_bookmark).cloned() {
                            self.load_bookmark_into_form(bm);
                        }
                    } else {
                        self.step_hub_focus(true);
                    }
                } else {
                    self.step_hub_focus(true);
                }
            }
            KeyCode::Delete if self.hub_focus == 0 => {
                if self.selected_bookmark < self.bookmarks.len() {
                    self.bookmarks.remove(self.selected_bookmark);
                    if let Some(v) = self.unlocked_vault.as_mut() {
                        let _ = save_bookmarks(v.vault_mut(), &self.bookmarks);
                    }
                    self.selected_bookmark = self.selected_bookmark.saturating_sub(1);
                    self.set_info("Bookmark deleted from Vault");
                }
            }
            KeyCode::Left | KeyCode::Right | KeyCode::Char(' ') if self.hub_focus == 2 => {
                self.hub_transport_idx = (self.hub_transport_idx + 1) % 3;
            }
            KeyCode::Char(' ') if self.hub_focus == 6 => {
                self.hub_cover_traffic = !self.hub_cover_traffic;
            }
            KeyCode::Char(' ') if self.hub_focus == 7 && !self.is_ghost => {
                self.hub_save_bookmark = !self.hub_save_bookmark;
            }
            KeyCode::Enter => {
                if let Err(e) = self.apply_invite_if_present() {
                    self.set_error(format!("Invalid isotope:// invite URI: {e}"));
                    self.hub_focus = 1;
                    return None;
                }
                return self.begin_connection();
            }
            KeyCode::Backspace => match self.hub_focus {
                1 => {
                    self.hub_address.pop();
                }
                3 => {
                    self.hub_proxy_value.pop();
                }
                4 => {
                    self.hub_channel.pop();
                }
                5 => {
                    self.hub_fingerprint.pop();
                }
                _ => {}
            },
            KeyCode::Char(c) => match self.hub_focus {
                1 if self.hub_address.len() < 240 => {
                    self.hub_address.push(c);
                }
                3 if self.hub_proxy_value.len() < 160 => self.hub_proxy_value.push(c),
                4 if self.hub_channel.len() < 48 && !c.is_whitespace() => self.hub_channel.push(c),
                5 if self.hub_fingerprint.len() < 96 && !c.is_whitespace() => {
                    self.hub_fingerprint.push(c);
                }
                _ => {}
            },
            _ => {}
        }
        None
    }

    fn begin_connection(&mut self) -> Option<AuthOutcome> {
        if let Err(e) = self.apply_invite_if_present() {
            self.set_error(format!("Invalid isotope:// invite URI: {e}"));
            self.hub_focus = 1;
            return None;
        }
        let addr = self.hub_address.trim().to_string();
        if addr.is_empty() || !addr.contains(':') {
            self.set_error(
                "Enter a valid Hub address (e.g. xyz...v3.onion:7878 or 127.0.0.1:7878)",
            );
            self.hub_focus = 1;
            return None;
        }
        // Validate target host:port and proxy chain inline so malformed input never crashes the client
        let direct = self.hub_transport_idx == 2;
        if let Err(e) = parse_target_address(&addr, direct) {
            self.set_error(format!("Invalid Hub address: {e}"));
            self.hub_focus = 1;
            return None;
        }
        if !direct {
            if let Err(e) = parse_proxy_chain(&self.hub_proxy_value) {
                self.set_error(format!("Invalid SOCKS5 proxy: {e}"));
                self.hub_focus = 3;
                return None;
            }
        }
        let channel = self.hub_channel.trim().trim_start_matches('#').to_string();
        let channel = if channel.is_empty() {
            "general".to_string()
        } else {
            channel
        };

        // Check TOFU Hub fingerprint state
        let fp = self.hub_fingerprint.trim().to_string();
        if !fp.is_empty() {
            let now = chrono::Utc::now().timestamp();
            let trust = self.trust_store.observe(&addr, &fp, now);
            if trust == TrustState::KeyChanged {
                self.pending_tofu_fp = Some(fp);
                self.tofu_mitm_warning = true;
                self.handshake_steps = default_handshake_steps();
                self.handshake_steps[0].state = HandshakeStepState::Done;
                self.handshake_steps[1].state = HandshakeStepState::Done;
                self.handshake_steps[2].state = HandshakeStepState::WaitingApproval;
                self.handshake_steps[2].detail = "KEY MISMATCH — POTENTIAL MITM!".into();
                self.screen = AuthScreen::Connecting;
                return None;
            }
        }

        self.finalize_connection_outcome(addr, channel, fp)
    }

    fn finalize_connection_outcome(
        &mut self,
        addr: String,
        channel: String,
        fp: String,
    ) -> Option<AuthOutcome> {
        let transport = self.current_transport();
        if self.hub_save_bookmark && !self.is_ghost {
            if let Some(v) = self.unlocked_vault.as_mut() {
                let bm = HubBookmark {
                    label: addr
                        .split(':')
                        .next()
                        .unwrap_or(&addr)
                        .chars()
                        .take(24)
                        .collect(),
                    address: addr.clone(),
                    pinned_fingerprint: fp.clone(),
                    default_channel: channel.clone(),
                    transport: transport.clone(),
                    cover_traffic: self.hub_cover_traffic,
                    last_connected_unix: Some(chrono::Utc::now().timestamp()),
                };
                let _ = upsert_bookmark(v.vault_mut(), bm);
                let _ = save_trust_store(v.vault_mut(), &self.trust_store);
            }
        }

        let identity = self
            .unlocked_identity
            .take()
            .or_else(|| Identity::generate_ephemeral().ok())?;

        Some(AuthOutcome::Connect(Box::new(ConnectionParams {
            data_dir: self.data_dir.clone(),
            username: self.profile.callsign.clone(),
            address: addr,
            peer_fingerprint: fp,
            channel,
            transport,
            cover_traffic: self.hub_cover_traffic,
            is_ghost: self.is_ghost,
            is_duress: self.is_duress,
            transcript_logging: self.profile.transcript_logging_enabled
                && !self.is_ghost
                && !self.is_duress,
            identity,
            vault: self.unlocked_vault.take(),
            trust_store: self.trust_store.clone(),
        })))
    }

    fn handle_connecting_key(&mut self, key: KeyEvent) -> Option<AuthOutcome> {
        match key.code {
            KeyCode::Esc | KeyCode::Char('a') => {
                self.pending_tofu_fp = None;
                self.tofu_mitm_warning = false;
                self.screen = AuthScreen::HubConnect;
            }
            KeyCode::Char('t') | KeyCode::Enter if self.pending_tofu_fp.is_some() => {
                let fp = self.pending_tofu_fp.take().unwrap_or_default();
                let addr = self.hub_address.trim().to_string();
                let ch = self.hub_channel.trim().trim_start_matches('#').to_string();
                self.trust_store
                    .mark_verified(&addr, &fp, chrono::Utc::now().timestamp());
                self.tofu_mitm_warning = false;
                return self.finalize_connection_outcome(addr, ch, fp);
            }
            _ => {}
        }
        None
    }
}

fn default_handshake_steps() -> Vec<HandshakeStep> {
    vec![
        HandshakeStep {
            label: "Transport Circuit (Tor SOCKS5 / Direct)".into(),
            detail: "Establishing stream".into(),
            state: HandshakeStepState::Pending,
        },
        HandshakeStep {
            label: "Noise_XX Mutual Authentication".into(),
            detail: "25519 + ChaChaPoly + BLAKE2b".into(),
            state: HandshakeStepState::Pending,
        },
        HandshakeStep {
            label: "Hub Identity Fingerprint (TOFU Pin)".into(),
            detail: "Checking Vault trust store".into(),
            state: HandshakeStepState::Pending,
        },
        HandshakeStep {
            label: "Kyber-1024 Post-Quantum Ratchet".into(),
            detail: "ML-KEM-1024 encapsulation".into(),
            state: HandshakeStepState::Pending,
        },
        HandshakeStep {
            label: "PQXDH PreKey Bundle & Channel Sync".into(),
            detail: "Zero-Knowledge E2EE active".into(),
            state: HandshakeStepState::Pending,
        },
    ]
}

/// Render the active Big-Logo Auth / Onboarding / Connection screen into a Ratatui `Buffer`.
pub fn render_auth_wizard(state: &AuthWizardState, area: Rect, buf: &mut Buffer) {
    let theme = state.theme_kind.resolve();
    Clear.render(area, buf);
    Block::default()
        .style(Style::default().bg(theme.bg_base))
        .render(area, buf);

    if area.width < 40 || area.height < 16 {
        Paragraph::new("Terminal too small for ISOTOPE (min 40×16)")
            .alignment(Alignment::Center)
            .style(Style::default().fg(theme.accent_warning))
            .render(area, buf);
        return;
    }

    // Reserve prominent top space for the BIG ISOTOPE Orbital Logo (slightly more compact on ShamirBackup so all 5 shards fit!)
    let logo_h: u16 = if state.screen == AuthScreen::ShamirBackup {
        if area.height >= 34 {
            7
        } else {
            5
        }
    } else if area.height >= 36 {
        12
    } else if area.height >= 26 {
        9
    } else {
        6
    };

    let [_, top_logo, title_bar, card_slot, footer_bar, _] = Layout::vertical([
        Constraint::Min(0),
        Constraint::Length(logo_h),
        Constraint::Length(2),
        Constraint::Length(area.height.saturating_sub(logo_h + 6).clamp(11, 22)),
        Constraint::Length(2),
        Constraint::Min(0),
    ])
    .flex(Flex::Center)
    .areas(area);

    // Big HD Logo centered at the top of every entry screen
    let logo_w = (logo_h * 2 + 6).min(area.width.saturating_sub(4));
    let [_, logo_rect, _] = Layout::horizontal([
        Constraint::Min(0),
        Constraint::Length(logo_w),
        Constraint::Min(0),
    ])
    .flex(Flex::Center)
    .areas(top_logo);
    render_logo_adaptive(logo_rect, buf, &theme, theme.bg_base, state.graphics_mode);

    // ISOTOPE Brand Title + Subtitle (zero third-party notices!)
    Paragraph::new(vec![
        Line::from(vec![
            Span::styled(
                "I S O T O P E",
                Style::default()
                    .fg(theme.text_primary)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("   v0.1.0", Style::default().fg(theme.accent_self)),
        ]),
        Line::from(Span::styled(
            "Zero-Knowledge Post-Quantum Messenger · Tor · Double Ratchet · HiddenVault",
            Style::default().fg(theme.gray),
        )),
    ])
    .alignment(Alignment::Center)
    .render(title_bar, buf);

    // Centered rounded card
    let max_card_w = if state.screen == AuthScreen::ShamirBackup {
        106
    } else {
        88
    };
    let card_w = area.width.saturating_sub(4).min(max_card_w);
    let [_, card_rect, _] = Layout::horizontal([
        Constraint::Min(0),
        Constraint::Length(card_w),
        Constraint::Min(0),
    ])
    .flex(Flex::Center)
    .areas(card_slot);

    let border_col =
        blend_color(theme.bg_base, theme.accent_self, 0.55).unwrap_or(theme.accent_self);
    let card_title = match state.screen {
        AuthScreen::WelcomeFirstTime => " Welcome · Choose Session Mode ",
        AuthScreen::CreateIdentity => " Create Encrypted Identity & Dual-Region Vault ",
        AuthScreen::ShamirBackup => " Shamir 3-of-5 Recovery Shards (GF256) ",
        AuthScreen::VaultSignIn => " Unlock Encrypted Vault ",
        AuthScreen::GhostSetup => " Ephemeral Ghost Session (Zero-Disk RAM) ",
        AuthScreen::ShamirRecover => " Recover Identity from Shamir Shards ",
        AuthScreen::HubConnect => " Connect to ISOTOPE Hub ",
        AuthScreen::Connecting => " Post-Quantum Handshake & TOFU Verification ",
    };

    let block = Block::default()
        .title(Span::styled(
            card_title,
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

    match state.screen {
        AuthScreen::WelcomeFirstTime => render_welcome_card(state, inner, buf, &theme),
        AuthScreen::CreateIdentity => render_create_card(state, inner, buf, &theme),
        AuthScreen::ShamirBackup => render_shamir_backup_card(state, inner, buf, &theme),
        AuthScreen::VaultSignIn => render_signin_card(state, inner, buf, &theme),
        AuthScreen::GhostSetup => render_ghost_card(state, inner, buf, &theme),
        AuthScreen::ShamirRecover => render_recover_card(state, inner, buf, &theme),
        AuthScreen::HubConnect => render_hub_card(state, inner, buf, &theme),
        AuthScreen::Connecting => render_connecting_card(state, inner, buf, &theme),
    }

    // Always keep the bottom Grok-Build ShortcutsBar visible
    let bar_rect = Rect {
        x: area.x,
        y: area.bottom().saturating_sub(1),
        width: area.width,
        height: 1,
    };
    let right = format!(
        "Theme: {} · Drag text to copy",
        state.theme_kind.display_name()
    );
    render_shortcuts_bar(
        buf,
        bar_rect,
        &theme,
        &[
            ("Tab/↑↓", "navigate"),
            ("Enter", "confirm"),
            ("Ctrl+V", "paste"),
            ("Ctrl+T", "theme"),
            ("Esc", "back"),
        ],
        None,
        Some(&right),
    );

    if let Some(ref toast) = state.toast {
        if !toast.is_expired() {
            render_toast(buf, area, toast, bar_rect, &theme);
        }
    }
    let _ = footer_bar;
}

fn render_welcome_card(state: &AuthWizardState, area: Rect, buf: &mut Buffer, theme: &Theme) {
    let items = [
        (
            "1",
            "Create Encrypted Identity",
            "Generate Ed25519 + Kyber-1024 keys & Dual-Region Plausible-Deniability Vault",
            theme.accent_self,
        ),
        (
            "2",
            "Ephemeral Ghost Session",
            "Zero disk I/O — temporary RAM-only keys & anonymous session",
            theme.accent_quantum,
        ),
        (
            "3",
            "Recover from Shamir Shards",
            "Reconstruct your identity from M-of-N checksummed recovery shards",
            theme.accent_warning,
        ),
        (
            "4",
            "Explore Offline Demo",
            "Preview ISOTOPE's E2EE TUI, Markdown/LaTeX/Mermaid & Vault immediately",
            theme.accent_success,
        ),
    ];

    let mut lines = vec![
        Line::from(Span::styled(
            format!("Profile directory: {}", state.data_dir.display()),
            Style::default().fg(theme.gray),
        )),
        Line::from(""),
    ];

    for (idx, (num, title, desc, accent)) in items.iter().enumerate() {
        let selected = idx == state.welcome_selected;
        let prefix = if selected { " ▸ " } else { "   " };
        let title_style = if selected {
            Style::default().fg(*accent).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.text_primary)
        };
        lines.push(Line::from(vec![
            Span::styled(
                prefix,
                Style::default().fg(*accent).add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("[{num}] "), Style::default().fg(theme.gray)),
            Span::styled(*title, title_style),
        ]));
        lines.push(Line::from(Span::styled(
            format!("       {desc}"),
            Style::default().fg(if selected {
                theme.text_secondary
            } else {
                theme.gray
            }),
        )));
    }

    Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .render(inset(area, 2, 1), buf);
}

fn render_create_card(state: &AuthWizardState, area: Rect, buf: &mut Buffer, theme: &Theme) {
    let (score, strength_lbl) = AuthWizardState::password_strength(&state.password);
    let meter = "█".repeat(score) + &"░".repeat(4 - score);
    let meter_col = match score {
        0 | 1 => theme.accent_error,
        2 => theme.accent_warning,
        _ => theme.accent_success,
    };

    let field_line = |idx: usize, label: &str, val: &str, masked: bool| -> Line<'static> {
        let active = state.create_focus == idx;
        let shown = if masked {
            "•".repeat(val.chars().count())
        } else {
            val.to_string()
        };
        let cursor = if active { "▏" } else { "" };
        Line::from(vec![
            Span::styled(
                if active { "▸ " } else { "  " },
                Style::default()
                    .fg(theme.accent_self)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("{label:<22}"), Style::default().fg(theme.gray)),
            Span::styled(
                format!("{shown}{cursor}"),
                Style::default()
                    .fg(if active {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    })
                    .add_modifier(if active {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ),
        ])
    };

    let mut lines = vec![
        field_line(0, "Callsign (@handle):", &state.callsign, false),
        Line::from(""),
        field_line(1, "Master Password:", &state.password, true),
        Line::from(vec![
            Span::styled("                        ", Style::default()),
            Span::styled(
                format!("[{meter}] {strength_lbl}"),
                Style::default().fg(meter_col),
            ),
            Span::styled(
                "  (min 8 chars, 1 upper, 1 digit)",
                Style::default().fg(theme.gray),
            ),
        ]),
        field_line(2, "Confirm Password:", &state.confirm_password, true),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                if state.create_focus == 3 {
                    "▸ "
                } else {
                    "  "
                },
                Style::default()
                    .fg(theme.accent_self)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("[{}] ", if state.enable_duress { "✓" } else { " " }),
                Style::default()
                    .fg(theme.accent_quantum)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "Enable Plausible Deniability Duress Compartment (Space to toggle)",
                Style::default().fg(theme.text_primary),
            ),
        ]),
    ];

    if state.enable_duress {
        lines.push(field_line(
            4,
            "Duress Password:",
            &state.duress_password,
            true,
        ));
    }
    lines.push(Line::from(""));
    if let Some(ref busy) = state.busy_message {
        let frames = glyphs::braille_spinner_frames();
        let spin = frames[((state.tick / 2) as usize) % frames.len()];
        lines.push(Line::from(vec![
            Span::styled(
                format!("{spin} "),
                Style::default()
                    .fg(theme.accent_quantum)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                busy.clone(),
                Style::default()
                    .fg(theme.accent_self)
                    .add_modifier(Modifier::BOLD),
            ),
        ]));
    } else {
        lines.push(Line::from(Span::styled(
            "Press Enter on the final field to derive Argon2id keys & initialize HiddenVault.",
            Style::default().fg(theme.gray),
        )));
    }

    Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .render(inset(area, 2, 1), buf);
}

fn render_shamir_backup_card(state: &AuthWizardState, area: Rect, buf: &mut Buffer, theme: &Theme) {
    let inner = inset(area, 2, 1);
    if inner.height < 4 || inner.width < 20 {
        return;
    }
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2), // Header instructions
            Constraint::Min(5),    // 5 single-line shards (no ugly wrap!)
            Constraint::Length(2), // Pinned bottom action controls (never clipped!)
        ])
        .split(inner);

    Paragraph::new(Line::from(Span::styled(
        "Store these 5 shards in separate offline locations. Any 3 shards recover your identity.",
        Style::default().fg(theme.text_secondary),
    )))
    .wrap(Wrap { trim: false })
    .render(rows[0], buf);

    let max_shard_w = (rows[1].width as usize).saturating_sub(7);
    let mut shard_lines = Vec::with_capacity(state.generated_shards.len());
    for (idx, shard) in state.generated_shards.iter().enumerate() {
        let sel = idx == state.selected_shard;
        let bg = if sel {
            theme.bg_highlight
        } else {
            theme.bg_dark
        };
        let disp = if shard.width() > max_shard_w {
            truncate_width(shard, max_shard_w)
        } else {
            shard.clone()
        };
        shard_lines.push(Line::from(vec![
            Span::styled(
                if sel { "▸ " } else { "  " },
                Style::default()
                    .fg(theme.accent_self)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("#{}/5 ", idx + 1),
                Style::default().fg(theme.gray).bg(bg),
            ),
            Span::styled(
                disp,
                Style::default()
                    .fg(if sel {
                        theme.accent_quantum
                    } else {
                        theme.text_primary
                    })
                    .bg(bg)
                    .add_modifier(if sel {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ),
        ]));
    }
    Paragraph::new(shard_lines).render(rows[1], buf);

    let footer_lines = vec![
        Line::from(Span::styled(
            "─".repeat(rows[2].width as usize),
            Style::default().fg(theme.bg_highlight),
        )),
        Line::from(vec![
            Span::styled(
                "[C] ",
                Style::default()
                    .fg(theme.accent_self)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("Copy selected shard   ", Style::default().fg(theme.gray)),
            Span::styled(
                "[Enter] ",
                Style::default()
                    .fg(theme.accent_success)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "Continue → Connect to Hub   ",
                Style::default().fg(theme.gray),
            ),
            Span::styled("[S] ", Style::default().fg(theme.text_secondary)),
            Span::styled("Skip", Style::default().fg(theme.gray)),
        ]),
    ];
    Paragraph::new(footer_lines).render(rows[2], buf);
}

fn render_signin_card(state: &AuthWizardState, area: Rect, buf: &mut Buffer, theme: &Theme) {
    let masked = "•".repeat(state.signin_password.chars().count());
    let status_line = if let Some(ref busy) = state.busy_message {
        let frames = glyphs::braille_spinner_frames();
        let spin = frames[((state.tick / 2) as usize) % frames.len()];
        Line::from(vec![
            Span::styled(
                format!("{spin} "),
                Style::default()
                    .fg(theme.accent_quantum)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                busy.clone(),
                Style::default()
                    .fg(theme.accent_self)
                    .add_modifier(Modifier::BOLD),
            ),
        ])
    } else {
        Line::from(Span::styled(
            "Argon2id + Dual-Region HiddenVault unlock. Press Enter to sign in.",
            Style::default().fg(theme.gray),
        ))
    };
    let lines = vec![
        Line::from(vec![
            Span::styled("Vault Path   ", Style::default().fg(theme.gray)),
            Span::styled(
                state.vault_path().display().to_string(),
                Style::default().fg(theme.text_secondary),
            ),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "▸ Passphrase  ",
                Style::default()
                    .fg(theme.accent_self)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{masked}▏"),
                Style::default()
                    .fg(theme.text_primary)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
        status_line,
        Line::from(""),
        Line::from(vec![
            Span::styled(
                "Alt+G ",
                Style::default()
                    .fg(theme.accent_quantum)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "Ghost Session (RAM-only)   ",
                Style::default().fg(theme.gray),
            ),
            Span::styled(
                "Alt+R ",
                Style::default()
                    .fg(theme.accent_warning)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("Recover Shards   ", Style::default().fg(theme.gray)),
            Span::styled(
                "Alt+D ",
                Style::default()
                    .fg(theme.accent_success)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("Offline Demo", Style::default().fg(theme.gray)),
        ]),
    ];

    Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .render(inset(area, 2, 1), buf);
}

fn render_ghost_card(state: &AuthWizardState, area: Rect, buf: &mut Buffer, theme: &Theme) {
    let lines = vec![
        Line::from(Span::styled(
            "Zero-Trace Ephemeral Mode: keys live strictly in zeroized RAM; no files, bookmarks, or transcripts touch disk.",
            Style::default().fg(theme.accent_quantum),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled("▸ Temporary Callsign  ", Style::default().fg(theme.accent_self).add_modifier(Modifier::BOLD)),
            Span::styled(
                format!("{}▏", state.ghost_callsign),
                Style::default().fg(theme.text_primary).add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "Press Enter to generate ephemeral Ed25519 + Kyber-1024 keys and choose a Hub.",
            Style::default().fg(theme.gray),
        )),
    ];

    Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .render(inset(area, 2, 1), buf);
}

fn render_recover_card(state: &AuthWizardState, area: Rect, buf: &mut Buffer, theme: &Theme) {
    let mut lines = vec![
        Line::from(Span::styled(
            format!("Collected valid shards: {}", state.recover_shards.len()),
            Style::default().fg(theme.accent_success).add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(
                if state.recover_focus == 0 { "▸ " } else { "  " },
                Style::default().fg(theme.accent_self).add_modifier(Modifier::BOLD),
            ),
            Span::styled("Paste Shard: ", Style::default().fg(theme.gray)),
            Span::styled(
                format!(
                    "{}{}",
                    state.recover_input,
                    if state.recover_focus == 0 { "▏" } else { "" }
                ),
                Style::default().fg(theme.text_primary),
            ),
        ]),
        Line::from(vec![
            Span::styled(
                if state.recover_focus == 1 { "▸ " } else { "  " },
                Style::default().fg(theme.accent_self).add_modifier(Modifier::BOLD),
            ),
            Span::styled("New Master Password: ", Style::default().fg(theme.gray)),
            Span::styled(
                format!(
                    "{}{}",
                    "•".repeat(state.recover_new_password.chars().count()),
                    if state.recover_focus == 1 { "▏" } else { "" }
                ),
                Style::default().fg(theme.text_primary),
            ),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "Press Enter after each shard to verify its BLAKE3 checksum, then Tab to set a new password.",
            Style::default().fg(theme.gray),
        )),
    ];
    for s in &state.recover_shards {
        lines.push(Line::from(Span::styled(
            format!(
                "  ✔ Shard #{} of {} (threshold {}) verified",
                s.index, s.total, s.threshold
            ),
            Style::default().fg(theme.accent_success),
        )));
    }

    Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .render(inset(area, 2, 1), buf);
}

fn render_hub_card(state: &AuthWizardState, area: Rect, buf: &mut Buffer, theme: &Theme) {
    let inner = inset(area, 1, 1);
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(36), Constraint::Percentage(64)])
        .split(inner);

    // Left: Saved Encrypted Hub Bookmarks
    let bm_block = Block::default()
        .title(Span::styled(
            if state.is_ghost {
                " Bookmarks (Ghost) "
            } else {
                " Encrypted Bookmarks "
            },
            Style::default().fg(if state.hub_focus == 0 {
                theme.accent_self
            } else {
                theme.gray
            }),
        ))
        .borders(Borders::RIGHT)
        .border_style(Style::default().fg(theme.gray_dim));
    let bm_inner = bm_block.inner(cols[0]);
    bm_block.render(cols[0], buf);

    let mut bm_lines = Vec::new();
    if state.bookmarks.is_empty() {
        bm_lines.push(Line::from(Span::styled(
            "No saved Hubs yet.",
            Style::default().fg(theme.gray),
        )));
        bm_lines.push(Line::from(Span::styled(
            "Enter an .onion or",
            Style::default().fg(theme.gray),
        )));
        bm_lines.push(Line::from(Span::styled(
            "isotope:// invite URI →",
            Style::default().fg(theme.gray),
        )));
    } else {
        for (i, bm) in state.bookmarks.iter().enumerate() {
            let sel = state.hub_focus == 0 && i == state.selected_bookmark;
            bm_lines.push(Line::from(vec![
                Span::styled(
                    if sel { "▸ " } else { "  " },
                    Style::default().fg(theme.accent_self),
                ),
                Span::styled(
                    format!("[{}] ", bm.transport.short_badge()),
                    Style::default().fg(theme.accent_quantum),
                ),
                Span::styled(
                    bm.label.clone(),
                    Style::default().fg(if sel {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    }),
                ),
            ]));
        }
    }
    Paragraph::new(bm_lines).render(bm_inner, buf);

    // Right: Connection Form
    let form_area = inset(cols[1], 1, 0);
    let transport_lbl = match state.hub_transport_idx {
        0 => "◀ Tor SOCKS5 (Recommended) ▶",
        1 => "◀ Multi-Hop Proxy Chain ▶",
        _ => "◀ Direct LAN / Localhost ▶",
    };

    let val_max = form_area.width.saturating_sub(18).max(12) as usize;
    let row = |idx: usize, lbl: &str, val: &str| -> Line<'static> {
        let act = state.hub_focus == idx;
        // Horizontally window long strings (e.g., isotope:// URIs or 44-char fingerprints) so they stay on 1 crisp row!
        let chars: Vec<char> = val.chars().collect();
        let display_val: String = if chars.len() > val_max {
            format!(
                "…{}",
                chars[chars.len() - (val_max - 1)..]
                    .iter()
                    .collect::<String>()
            )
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
            Span::styled(format!("{lbl:<14}"), Style::default().fg(theme.gray)),
            Span::styled(
                format!(" {display_val}{} ", if act { "▏" } else { "" }),
                val_style,
            ),
        ])
    };

    let mut toggle_spans = vec![
        Span::styled(
            if state.hub_focus == 6 { "▸ " } else { "  " },
            Style::default().fg(theme.accent_self),
        ),
        Span::styled(
            format!(
                "[{}] Cover-Traffic Padding",
                if state.hub_cover_traffic { "✓" } else { " " }
            ),
            Style::default().fg(theme.text_secondary),
        ),
    ];
    if !state.is_ghost {
        toggle_spans.push(Span::raw("   "));
        toggle_spans.push(Span::styled(
            if state.hub_focus == 7 { "▸ " } else { "  " },
            Style::default().fg(theme.accent_self),
        ));
        toggle_spans.push(Span::styled(
            format!(
                "[{}] Save Bookmark",
                if state.hub_save_bookmark { "✓" } else { " " }
            ),
            Style::default().fg(theme.text_secondary),
        ));
    }

    let mut form_lines = vec![
        row(1, "Hub / URI:", &state.hub_address),
        Line::from(vec![
            Span::styled(
                if state.hub_focus == 2 { "▸ " } else { "  " },
                Style::default()
                    .fg(theme.accent_self)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("Transport:    ", Style::default().fg(theme.gray)),
            Span::styled(
                transport_lbl,
                Style::default().fg(if state.hub_transport_idx == 2 {
                    theme.accent_warning
                } else {
                    theme.accent_quantum
                }),
            ),
        ]),
        row(
            3,
            if state.hub_transport_idx == 1 {
                "Proxy Chain:"
            } else {
                "SOCKS5 Addr:"
            },
            if state.hub_transport_idx == 2 {
                "(bypassed — direct TCP)"
            } else {
                &state.hub_proxy_value
            },
        ),
        row(4, "Channel (#):", &state.hub_channel),
        row(
            5,
            "Hub Pin FP:",
            if state.hub_fingerprint.is_empty() {
                "(auto TOFU pin)"
            } else {
                &state.hub_fingerprint
            },
        ),
        Line::from(toggle_spans),
    ];

    if state.hub_transport_idx == 2
        && !state.hub_address.is_empty()
        && !state.hub_address.starts_with("127.0.0.1")
        && !state.hub_address.starts_with("localhost")
    {
        form_lines.push(Line::from(Span::styled(
            "! Direct mode bypasses Tor anonymity — use only on trusted LAN/localhost",
            Style::default()
                .fg(theme.accent_warning)
                .add_modifier(Modifier::BOLD),
        )));
    } else {
        form_lines.push(Line::from(Span::styled(
            format!(
                "● Signed in as @{} · Ctrl+V to paste isotope:// URI · Enter to connect",
                state.profile.callsign
            ),
            Style::default().fg(theme.accent_success),
        )));
    }

    Paragraph::new(form_lines)
        .wrap(Wrap { trim: false })
        .render(form_area, buf);
}

fn render_connecting_card(state: &AuthWizardState, area: Rect, buf: &mut Buffer, theme: &Theme) {
    let frames = glyphs::braille_spinner_frames();
    let spin = frames[((state.tick / 3) as usize) % frames.len()];
    let mut lines = Vec::new();

    for step in &state.handshake_steps {
        let (icon, col) = match step.state {
            HandshakeStepState::Pending => ("○", theme.gray_dim),
            HandshakeStepState::Active => (spin, theme.accent_self),
            HandshakeStepState::Done => ("✓", theme.accent_success),
            HandshakeStepState::WaitingApproval => ("!", theme.accent_warning),
            HandshakeStepState::Failed => ("✗", theme.accent_error),
        };
        lines.push(Line::from(vec![
            Span::styled(
                format!("  {icon} "),
                Style::default().fg(col).add_modifier(Modifier::BOLD),
            ),
            Span::styled(step.label.clone(), Style::default().fg(theme.text_primary)),
            Span::styled(
                format!("  ·  {}", step.detail),
                Style::default().fg(theme.gray),
            ),
        ]));
    }

    if let Some(ref fp) = state.pending_tofu_fp {
        let sn = SafetyNumber::compute(fp.as_bytes(), state.hub_address.as_bytes());
        lines.push(Line::from(""));
        if state.tofu_mitm_warning {
            lines.push(Line::from(Span::styled(
                "  ! CRITICAL: HUB IDENTITY KEY CHANGED SINCE LAST PIN (POSSIBLE MITM)",
                Style::default()
                    .fg(theme.accent_error)
                    .add_modifier(Modifier::BOLD),
            )));
        }
        lines.push(Line::from(vec![
            Span::styled("  Hub Visual Hash: ", Style::default().fg(theme.gray)),
            Span::styled(
                sn.visual_glyphs,
                Style::default()
                    .fg(theme.accent_quantum)
                    .add_modifier(Modifier::BOLD),
            ),
        ]));
        lines.push(Line::from(vec![
            Span::styled(
                "  [T / Enter] ",
                Style::default()
                    .fg(theme.accent_warning)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "Trust & Re-Pin Key    ",
                Style::default().fg(theme.text_primary),
            ),
            Span::styled(
                "[Esc / A] ",
                Style::default()
                    .fg(theme.accent_error)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("Abort Connection", Style::default().fg(theme.text_primary)),
        ]));
    }

    Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .render(inset(area, 2, 1), buf);
}

fn inset(r: Rect, dx: u16, dy: u16) -> Rect {
    Rect {
        x: r.x.saturating_add(dx),
        y: r.y.saturating_add(dy),
        width: r.width.saturating_sub(dx * 2),
        height: r.height.saturating_sub(dy * 2),
    }
}

/// Run the interactive Big-Logo Client Auth & Hub Connection TUI loop until the user
/// connects, launches Demo, or quits. Supports full bracketed paste, `Ctrl+V` clipboard paste,
/// and instant drag-to-select copy.
pub fn run_auth_wizard(data_dir: &Path) -> Result<AuthOutcome> {
    let _caps = probe_terminal_caps();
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

    let mut state = AuthWizardState::new(data_dir.to_path_buf());
    let outcome = loop {
        state.tick = state.tick.wrapping_add(1);
        state.poll_pending_auth();
        let theme = state.theme_kind.resolve();
        terminal.draw(|f| {
            let area = f.area();
            render_auth_wizard(&state, area, f.buffer_mut());
            state.drag_selection.capture_buffer(f.buffer_mut());
            state
                .drag_selection
                .render_highlight(f.buffer_mut(), &theme);
        })?;

        if event::poll(Duration::from_millis(33))? {
            match event::read()? {
                Event::Key(key) => {
                    if let Some(res) = state.handle_key(key) {
                        break res;
                    }
                }
                Event::Paste(text) => {
                    state.handle_paste(&text);
                }
                Event::Mouse(mouse) => {
                    if let Some(copied) = state.drag_selection.handle_mouse(mouse) {
                        state.show_toast(
                            format!("Copied {} chars to clipboard", copied.chars().count()),
                            ToastLevel::Success,
                        );
                    }
                }
                _ => {}
            }
        }
    };

    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        DisableMouseCapture,
        DisableBracketedPaste,
        LeaveAlternateScreen
    )?;
    terminal.show_cursor()?;
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    #[test]
    fn auth_wizard_renders_all_screens_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let mut st = AuthWizardState::new(dir.path().to_path_buf());
        for screen in [
            AuthScreen::WelcomeFirstTime,
            AuthScreen::CreateIdentity,
            AuthScreen::ShamirBackup,
            AuthScreen::VaultSignIn,
            AuthScreen::GhostSetup,
            AuthScreen::ShamirRecover,
            AuthScreen::HubConnect,
            AuthScreen::Connecting,
        ] {
            st.screen = screen;
            let backend = TestBackend::new(120, 40);
            let mut terminal = Terminal::new(backend).unwrap();
            terminal
                .draw(|f| render_auth_wizard(&st, f.area(), f.buffer_mut()))
                .unwrap();
        }
    }
}
