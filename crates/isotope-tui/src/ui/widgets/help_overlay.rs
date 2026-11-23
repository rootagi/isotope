//! Searchable Keyboard Shortcuts & Command Cheatsheet Modal.
//!
//! Adapted from `xai-org/grok-build` (`xai-grok-pager/src/views/shortcuts_help.rs`,
//! Copyright 2023-2026 SpaceXAI, Apache-2.0) and modified for ISOTOPE.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use crate::ui::app::AppState;
use crate::ui::widgets::modal_window::{render_modal_window, ModalHitAreas};
use crate::ui::widgets::scrollbar::render_scrollbar_styled;

struct HelpItem {
    section: &'static str,
    key: &'static str,
    desc: &'static str,
}

const HELP_ITEMS: &[HelpItem] = &[
    // Quick Jump & Search
    HelpItem { section: "Quick Jump & Search", key: "Ctrl+K / Ctrl+P", desc: "Quick Switcher & Command Palette (#rooms, @DMs, Vault, themes)" },
    HelpItem { section: "Quick Jump & Search", key: "Ctrl+F", desc: "Inline Search Bar (Enter/Shift+Enter next/prev, Tab scope)" },
    HelpItem { section: "Quick Jump & Search", key: "Ctrl+R", desc: "Fuzzy Command & Transcript History Search modal" },
    // Workspaces & Rooms
    HelpItem { section: "Workspaces & Rooms", key: "Alt+1/2/3 · Ctrl+1/2/3", desc: "Switch workspace: 1 COMMS · 2 VAULT · 3 INTEL (clickable)" },
    HelpItem { section: "Workspaces & Rooms", key: "Alt+↑/↓ · Ctrl+[/]", desc: "Previous / Next #channel or @DM conversation in sidebar" },
    HelpItem { section: "Workspaces & Rooms", key: "Ctrl+B", desc: "Toggle Left Sidebar (Instant Zen Mode)" },
    HelpItem { section: "Workspaces & Rooms", key: "Ctrl+N / /join / /leave", desc: "Join or leave a secondary #channel (or click [x])" },
    HelpItem { section: "Workspaces & Rooms", key: "/pins / Click pinned", desc: "Open Pinned Messages Drawer for active room (Enter to jump)" },
    HelpItem { section: "Workspaces & Rooms", key: "Tab / Shift+Tab", desc: "Cycle panel focus (Input → Sidebar → Chat)" },
    HelpItem { section: "Workspaces & Rooms", key: "PgUp / PgDn / Wheel", desc: "Smooth scroll chat history (End resumes live tail)" },
    // Composer & Sending
    HelpItem { section: "Composer & Sending", key: "Enter", desc: "Send message or execute slash command" },
    HelpItem { section: "Composer & Sending", key: "Shift+Enter / Alt+Enter", desc: "Insert newline (multiline composer)" },
    HelpItem { section: "Composer & Sending", key: "Ctrl+E", desc: "Toggle Anonymous Ring Mode (ANON 1/N · Ristretto255 SAG)" },
    HelpItem { section: "Composer & Sending", key: "Ctrl+T", desc: "Cycle Self-Destruct TTL pill (OFF → 30s → 5m → 1h)" },
    HelpItem { section: "Composer & Sending", key: "Ctrl+U", desc: "Open File Picker to attach/send an encrypted file" },
    HelpItem { section: "Composer & Sending", key: "Ctrl+V", desc: "Native Wayland/X11 + Bracketed Paste" },
    HelpItem { section: "Composer & Sending", key: "↑ (empty composer)", desc: "Enter Message Action Mode on the latest message" },
    HelpItem { section: "Composer & Sending", key: "/", desc: "Slash commands + room-user picker (/msg, /ttl, /verify)" },
    HelpItem { section: "Composer & Sending", key: "@", desc: "Tag a room peer with scrollable @mention autocomplete" },
    // Message Action Mode
    HelpItem { section: "Message Action Mode", key: "↑/↓ or j/k (or Click)", desc: "Step between messages with dashed SelectionBox" },
    HelpItem { section: "Message Action Mode", key: "y / [Copy]", desc: "Copy selected message text to OS clipboard + OSC 52" },
    HelpItem { section: "Message Action Mode", key: "r / [Reply]", desc: "Attach quoted Reply Banner above composer & focus input" },
    HelpItem { section: "Message Action Mode", key: "g / Click quote", desc: "Jump to & highlight the original message being replied to" },
    HelpItem { section: "Message Action Mode", key: "p / [Pin]", desc: "Pin / Unpin message in current room" },
    HelpItem { section: "Message Action Mode", key: "e / x (own msgs)", desc: "Edit or retract/delete your own selected message" },
    HelpItem { section: "Message Action Mode", key: "a / [Accept]", desc: "Accept & BLAKE3-verify a selected file offer in one tap" },
    HelpItem { section: "Message Action Mode", key: "o / Enter / [Inspect]", desc: "Open full-screen Markdown/LaTeX/Code Inspector" },
    HelpItem { section: "Message Action Mode", key: "v", desc: "Open 60-Digit Safety Number + QR modal for sender" },
    HelpItem { section: "Message Action Mode", key: "Esc or i", desc: "Clear selection & return cleanly to Composer" },
    // Vault Studio
    HelpItem { section: "Vault Studio (2 VAULT)", key: "↑/↓ or j/k", desc: "Browse encrypted files with live right-pane RAM preview" },
    HelpItem { section: "Vault Studio (2 VAULT)", key: "m", desc: "Cycle live preview mode (Text/Code → Hex Dump → Image)" },
    HelpItem { section: "Vault Studio (2 VAULT)", key: "a", desc: "Encrypt & add local file into Vault" },
    HelpItem { section: "Vault Studio (2 VAULT)", key: "Enter / e", desc: "Extract selected file to downloads/" },
    HelpItem { section: "Vault Studio (2 VAULT)", key: "d", desc: "Cryptographically shred selected user file (double-press)" },
    HelpItem { section: "Vault Studio (2 VAULT)", key: "/ · .", desc: "Filter Vault files inline · toggle hidden system dotfiles" },
    // Security & System
    HelpItem { section: "Security & System", key: "Ctrl+, / /settings", desc: "Open Settings (Theme, Logo, Auto-Copy, Transcripts, HUD)" },
    HelpItem { section: "Security & System", key: "Ctrl+/ or F1", desc: "Open this searchable Shortcuts & Commands cheatsheet" },
    HelpItem { section: "Security & System", key: "Ctrl+L", desc: "Lock Vault & Return to Big-Logo Sign-In / Hub Switcher" },
    HelpItem { section: "Security & System", key: "/rekey / /backup-shards", desc: "Force Kyber-1024 rotation · Generate 3-of-5 Shamir shards" },
    HelpItem { section: "Security & System", key: "Ctrl+X / /nuke", desc: "PANIC: broadcast duress & shred local data (double-press)" },
    HelpItem { section: "Security & System", key: "Ctrl+C / /quit", desc: "Safely disconnect and exit ISOTOPE (double-press)" },
];

