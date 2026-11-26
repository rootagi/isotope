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

