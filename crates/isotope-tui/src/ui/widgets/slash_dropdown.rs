//! Unified Fuzzy Autocomplete Dropdown for:
//! 1. Slash commands (`/msg`, `/ttl`, `/verify`, `/anon`, …)
//! 2. Automatic scrollable room-user picker after user-target commands (`/msg `, `/ttl `, `/verify `, `/kick `, `/ban `)
//! 3. Inline `@mention` tagging anywhere in a message (`hey @gh` -> `hey @ghost-e741 `)
//!
//! Adapted from `xai-org/grok-build` (`xai-grok-pager/src/views/slash_dropdown.rs`,
//! Copyright 2023-2026 SpaceXAI, Apache-2.0) and modified for ISOTOPE v6.1.

use fuzzy_matcher::skim::SkimMatcherV2;
use fuzzy_matcher::FuzzyMatcher;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Widget};
use unicode_width::UnicodeWidthStr;

use crate::ui::glyphs;
use crate::ui::theme::Theme;
use crate::ui::widgets::scrollbar::render_scrollbar_styled;

pub const MAX_DROPDOWN_ROWS: usize = 8;

/// Commands whose first argument is a room username (triggers automatic scrollable peer list).
const USER_ARG_COMMANDS: &[(&str, bool)] = &[
    ("/msg ", true),     // /msg <user> <text>  -> append space so user types message immediately
    ("/ttl ", true),     // /ttl <user> <sec> <text>
    ("/verify ", false), // /verify <user>
    ("/kick ", false),   // /kick <user>
    ("/ban ", false),    // /ban <user>
];

#[derive(Debug, Clone)]
pub struct SlashCommandDef {
    pub command: &'static str,
    pub insert: &'static str,
    pub description: &'static str,
    pub category: &'static str,
}

pub const SLASH_COMMANDS: &[SlashCommandDef] = &[
    SlashCommandDef { command: "/anon", insert: "/anon ", description: "Ristretto255 SAG ring-signed anonymous message: /anon <text>", category: "opsec" },
    SlashCommandDef { command: "/verify", insert: "/verify ", description: "Inspect peer 60-digit Safety Number & QR code: /verify <user>", category: "crypto" },
    SlashCommandDef { command: "/join", insert: "/join ", description: "Join or switch to another #channel: /join <channel>", category: "comms" },
    SlashCommandDef { command: "/leave", insert: "/leave", description: "Leave the current secondary #channel (or /leave <channel>)", category: "comms" },
    SlashCommandDef { command: "/pin", insert: "/pin ", description: "Pin or unpin a message ID in the active channel: /pin <id>", category: "comms" },
    SlashCommandDef { command: "/pins", insert: "/pins", description: "Open Pinned Messages Drawer for the active room", category: "comms" },
    SlashCommandDef { command: "/preview", insert: "/preview ", description: "Zero-disk in-RAM Vault preview (Code/Hex/Image): /preview <file>", category: "vault" },
    SlashCommandDef { command: "/backup-shards", insert: "/backup-shards", description: "Generate GF(256) 3-of-5 Shamir identity recovery shards", category: "crypto" },
    SlashCommandDef { command: "/debug fps", insert: "/debug fps", description: "Toggle live Render Telemetry HUD (FPS, frame ms, PTY bytes)", category: "ui" },
    SlashCommandDef { command: "/msg", insert: "/msg ", description: "Send encrypted direct message: /msg <user> <text>", category: "comms" },
    SlashCommandDef { command: "/ttl", insert: "/ttl ", description: "Self-destructing DM: /ttl <user> <sec> <text>", category: "opsec" },
    SlashCommandDef { command: "/react", insert: "/react ", description: "React to a message ID: /react <id> <emoji>", category: "comms" },
    SlashCommandDef { command: "/search", insert: "/search ", description: "Search chat history (Ctrl+F inline search)", category: "comms" },
    SlashCommandDef { command: "/send", insert: "/send ", description: "Offer encrypted file transfer: /send <path>", category: "file" },
    SlashCommandDef { command: "/get", insert: "/get ", description: "Accept offered file transfer: /get <id>", category: "file" },
    SlashCommandDef { command: "/browse", insert: "/browse", description: "Open interactive file picker to send a file", category: "file" },
    SlashCommandDef { command: "/vault_put", insert: "/vault_put ", description: "Encrypt & store file in Vault: /vault_put <path>", category: "vault" },
    SlashCommandDef { command: "/vault_get", insert: "/vault_get ", description: "Extract file from Vault to downloads/: /vault_get <name>", category: "vault" },
    SlashCommandDef { command: "/vault_del", insert: "/vault_del ", description: "Shred & remove file from Vault: /vault_del <name>", category: "vault" },
    SlashCommandDef { command: "/vault_list", insert: "/vault_list", description: "List files inside the unlocked Vault", category: "vault" },
    SlashCommandDef { command: "/rekey", insert: "/rekey", description: "Force immediate Kyber-1024 post-quantum key rotation", category: "crypto" },
    SlashCommandDef { command: "/theme", insert: "/theme ", description: "Switch theme: auto | night | oscura | tokyonight | rosepine | day | terminal", category: "ui" },
    SlashCommandDef { command: "/settings", insert: "/settings", description: "Open interactive Settings & Options modal", category: "ui" },
    SlashCommandDef { command: "/help", insert: "/help", description: "Open searchable keyboard shortcuts cheatsheet", category: "ui" },
    SlashCommandDef { command: "/clear", insert: "/clear", description: "Clear local chat viewport messages", category: "ui" },
    SlashCommandDef { command: "/kick", insert: "/kick ", description: "Admin: kick user from hub: /kick <user>", category: "admin" },
    SlashCommandDef { command: "/ban", insert: "/ban ", description: "Admin: fingerprint-ban user: /ban <user|fp>", category: "admin" },
    SlashCommandDef { command: "/voice_sim", insert: "/voice_sim", description: "Send test encrypted voice packet", category: "comms" },
    SlashCommandDef { command: "/nuke", insert: "/nuke", description: "PANIC: broadcast duress alert & shred all local data", category: "opsec" },
    SlashCommandDef { command: "/quit", insert: "/quit", description: "Safely disconnect and exit ISOTOPE", category: "system" },
];

#[derive(Debug, Clone)]
pub struct SlashMatch {
    pub def: &'static SlashCommandDef,
    pub indices: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct PeerMatch {
    pub username: String,
    pub online: bool,
    pub indices: Vec<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum DropdownMode {
    #[default]
    SlashCommand,
    CommandUserArg {
        cmd_prefix: String,
        append_space: bool,
    },
    Mention {
        at_byte_start: usize,
    },
}

#[derive(Debug, Clone, Default)]
pub struct SlashDropdownState {
    pub open: bool,
    pub mode: DropdownMode,
    pub matches: Vec<SlashMatch>,
    pub peer_matches: Vec<PeerMatch>,
    pub selected: usize,
    pub hovered: Option<usize>,
    pub last_area: Option<Rect>,
    pub scroll_offset: usize,
}

