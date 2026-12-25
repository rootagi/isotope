//! Unified Fuzzy Autocomplete Dropdown for:
//! 1. Slash commands (`/msg`, `/ttl`, `/verify`, `/anon`, …)
//! 2. Automatic scrollable room-user picker after user-target commands (`/msg `, `/ttl `, `/verify `, `/kick `, `/ban `)
//! 3. Inline `@mention` tagging anywhere in a message (`hey @gh` -> `hey @ghost-e741 `)
//!
//! Adapted from `xai-org/grok-build` (`xai-grok-pager/src/views/slash_dropdown.rs`,
//! Copyright 2023-2026 SpaceXAI, Apache-2.0) and modified for ISOTOPE v0.1.0.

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
    ("/msg ", true), // /msg <user> <text>  -> append space so user types message immediately
    ("/ttl ", true), // /ttl <user> <sec> <text>
    ("/verify ", false), // /verify <user>
    ("/kick ", false), // /kick <user>
    ("/ban ", false), // /ban <user>
];

#[derive(Debug, Clone)]
pub struct SlashCommandDef {
    pub command: &'static str,
    pub insert: &'static str,
    pub description: &'static str,
    pub category: &'static str,
}

pub const SLASH_COMMANDS: &[SlashCommandDef] = &[
    SlashCommandDef {
        command: "/anon",
        insert: "/anon ",
        description: "Ristretto255 SAG ring-signed anonymous message: /anon <text>",
        category: "opsec",
    },
    SlashCommandDef {
        command: "/verify",
        insert: "/verify ",
        description: "Inspect peer 60-digit Safety Number & QR code: /verify <user>",
        category: "crypto",
    },
    SlashCommandDef {
        command: "/join",
        insert: "/join ",
        description: "Join or switch to another #channel: /join <channel>",
        category: "comms",
    },
    SlashCommandDef {
        command: "/leave",
        insert: "/leave",
        description: "Leave the current secondary #channel (or /leave <channel>)",
        category: "comms",
    },
    SlashCommandDef {
        command: "/pin",
        insert: "/pin ",
        description: "Pin or unpin a message ID in the active channel: /pin <id>",
        category: "comms",
    },
    SlashCommandDef {
        command: "/pins",
        insert: "/pins",
        description: "Open Pinned Messages Drawer for the active room",
        category: "comms",
    },
    SlashCommandDef {
        command: "/preview",
        insert: "/preview ",
        description: "Zero-disk in-RAM Vault preview (Code/Hex/Image): /preview <file>",
        category: "vault",
    },
    SlashCommandDef {
        command: "/backup-shards",
        insert: "/backup-shards",
        description: "Generate GF(256) 3-of-5 Shamir identity recovery shards",
        category: "crypto",
    },
    SlashCommandDef {
        command: "/debug fps",
        insert: "/debug fps",
        description: "Toggle live Render Telemetry HUD (FPS, frame ms, PTY bytes)",
        category: "ui",
    },
    SlashCommandDef {
        command: "/msg",
        insert: "/msg ",
        description: "Send encrypted direct message: /msg <user> <text>",
        category: "comms",
    },
    SlashCommandDef {
        command: "/ttl",
        insert: "/ttl ",
        description: "Self-destructing DM: /ttl <user> <sec> <text>",
        category: "opsec",
    },
    SlashCommandDef {
        command: "/react",
        insert: "/react ",
        description: "React to a message ID: /react <id> <emoji>",
        category: "comms",
    },
    SlashCommandDef {
        command: "/search",
        insert: "/search ",
        description: "Search chat history (Ctrl+F inline search)",
        category: "comms",
    },
    SlashCommandDef {
        command: "/send",
        insert: "/send ",
        description: "Offer encrypted file transfer: /send <path>",
        category: "file",
    },
    SlashCommandDef {
        command: "/get",
        insert: "/get ",
        description: "Accept offered file transfer: /get <id>",
        category: "file",
    },
    SlashCommandDef {
        command: "/browse",
        insert: "/browse",
        description: "Open interactive file picker to send a file",
        category: "file",
    },
    SlashCommandDef {
        command: "/vault_put",
        insert: "/vault_put ",
        description: "Encrypt & store file in Vault: /vault_put <path>",
        category: "vault",
    },
    SlashCommandDef {
        command: "/vault_get",
        insert: "/vault_get ",
        description: "Extract file from Vault to downloads/: /vault_get <name>",
        category: "vault",
    },
    SlashCommandDef {
        command: "/vault_del",
        insert: "/vault_del ",
        description: "Shred & remove file from Vault: /vault_del <name>",
        category: "vault",
    },
    SlashCommandDef {
        command: "/vault_list",
        insert: "/vault_list",
        description: "List files inside the unlocked Vault",
        category: "vault",
    },
    SlashCommandDef {
        command: "/rekey",
        insert: "/rekey",
        description: "Force immediate Kyber-1024 post-quantum key rotation",
        category: "crypto",
    },
    SlashCommandDef {
        command: "/theme",
        insert: "/theme ",
        description: "Switch theme: auto | night | oscura | tokyonight | rosepine | day | terminal",
        category: "ui",
    },
    SlashCommandDef {
        command: "/settings",
        insert: "/settings",
        description: "Open interactive Settings & Options modal",
        category: "ui",
    },
    SlashCommandDef {
        command: "/help",
        insert: "/help",
        description: "Open searchable keyboard shortcuts cheatsheet",
        category: "ui",
    },
    SlashCommandDef {
        command: "/clear",
        insert: "/clear",
        description: "Clear local chat viewport messages",
        category: "ui",
    },
    SlashCommandDef {
        command: "/kick",
        insert: "/kick ",
        description: "Admin: kick user from hub: /kick <user>",
        category: "admin",
    },
    SlashCommandDef {
        command: "/ban",
        insert: "/ban ",
        description: "Admin: fingerprint-ban user: /ban <user|fp>",
        category: "admin",
    },
    SlashCommandDef {
        command: "/voice_sim",
        insert: "/voice_sim",
        description: "Send test encrypted voice packet",
        category: "comms",
    },
    SlashCommandDef {
        command: "/nuke",
        insert: "/nuke",
        description: "PANIC: broadcast duress alert & shred all local data",
        category: "opsec",
    },
    SlashCommandDef {
        command: "/quit",
        insert: "/quit",
        description: "Safely disconnect and exit ISOTOPE",
        category: "system",
    },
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

impl SlashDropdownState {
    /// Update slash-command autocomplete only (preserved for backward compatibility).
    pub fn update_for_input(&mut self, input: &str) {
        self.update_for_input_with_peers(input, &[], &[], "");
    }

    /// Update the unified dropdown for:
    /// - `/command` fuzzy matching
    /// - `/msg <user>`, `/ttl <user>`, `/verify <user>`, `/kick <user>`, `/ban <user>` scrollable room-user picker
    /// - `@mention` peer tagging anywhere in a message
    pub fn update_for_input_with_peers(
        &mut self,
        input: &str,
        online_peers: &[String],
        dm_peers: &[String],
        self_name: &str,
    ) {
        // 1. Check user-argument commands (`/msg <q>`, `/ttl <q>`, `/verify <q>`, `/kick <q>`, `/ban <q>`)
        if !input.contains('\n') {
            for &(prefix, append_space) in USER_ARG_COMMANDS {
                if let Some(rest) = input.strip_prefix(prefix) {
                    if !rest.contains(' ') {
                        let query = rest.trim_start_matches('@');
                        self.populate_peer_matches(query, online_peers, dm_peers, self_name);
                        self.mode = DropdownMode::CommandUserArg {
                            cmd_prefix: prefix.to_string(),
                            append_space,
                        };
                        self.matches.clear();
                        self.open = !self.peer_matches.is_empty();
                        self.clamp_selection();
                        return;
                    }
                }
            }
        }

        // 2. Check trailing `@mention` token anywhere in the composer (e.g. `hey @gh` or `@`)
        if let Some((at_start, query)) = find_trailing_mention(input) {
            self.populate_peer_matches(query, online_peers, dm_peers, self_name);
            self.mode = DropdownMode::Mention {
                at_byte_start: at_start,
            };
            self.matches.clear();
            self.open = !self.peer_matches.is_empty();
            self.clamp_selection();
            return;
        }

        // 3. Slash command autocomplete (single line starting with `/` and no space yet)
        if !input.starts_with('/') || input.contains(' ') || input.contains('\n') {
            self.close();
            return;
        }

        self.mode = DropdownMode::SlashCommand;
        self.peer_matches.clear();

        let query = &input[1..];
        let matcher = SkimMatcherV2::default();
        let mut scored: Vec<(i64, SlashMatch)> = Vec::new();

        for def in SLASH_COMMANDS {
            if query.is_empty() {
                scored.push((
                    0,
                    SlashMatch {
                        def,
                        indices: Vec::new(),
                    },
                ));
            } else if let Some((score, indices)) = matcher.fuzzy_indices(&def.command[1..], query) {
                let shifted = indices.into_iter().map(|i| i + 1).collect();
                scored.push((
                    score,
                    SlashMatch {
                        def,
                        indices: shifted,
                    },
                ));
            }
        }

        if !query.is_empty() {
            scored.sort_by(|a, b| b.0.cmp(&a.0));
        }

        self.matches = scored.into_iter().map(|(_, m)| m).collect();
        self.open = !self.matches.is_empty();
        self.clamp_selection();
    }

    fn populate_peer_matches(
        &mut self,
        query: &str,
        online_peers: &[String],
        dm_peers: &[String],
        self_name: &str,
    ) {
        let mut candidates: Vec<(String, bool)> = Vec::new();
        for p in online_peers {
            if p != self_name && !candidates.iter().any(|(n, _)| n == p) {
                candidates.push((p.clone(), true));
            }
        }
        for p in dm_peers {
            if p != self_name && !candidates.iter().any(|(n, _)| n == p) {
                candidates.push((p.clone(), false));
            }
        }

        let matcher = SkimMatcherV2::default();
        let mut scored: Vec<(i64, PeerMatch)> = Vec::new();
        for (username, online) in candidates {
            if query.is_empty() {
                scored.push((
                    if online { 100 } else { 0 },
                    PeerMatch {
                        username,
                        online,
                        indices: Vec::new(),
                    },
                ));
            } else if let Some((score, indices)) = matcher.fuzzy_indices(&username, query) {
                let boost = if online { 20 } else { 0 };
                scored.push((
                    score + boost,
                    PeerMatch {
                        username,
                        online,
                        indices,
                    },
                ));
            }
        }

        if !query.is_empty() {
            scored.sort_by(|a, b| b.0.cmp(&a.0));
        }

        self.peer_matches = scored.into_iter().map(|(_, pm)| pm).collect();
    }

    pub fn close(&mut self) {
        self.open = false;
        self.matches.clear();
        self.peer_matches.clear();
        self.selected = 0;
        self.scroll_offset = 0;
        self.hovered = None;
    }

    pub fn item_count(&self) -> usize {
        match self.mode {
            DropdownMode::SlashCommand => self.matches.len(),
            DropdownMode::CommandUserArg { .. } | DropdownMode::Mention { .. } => {
                self.peer_matches.len()
            }
        }
    }

    fn clamp_selection(&mut self) {
        let count = self.item_count();
        if count == 0 || self.selected >= count {
            self.selected = 0;
            self.scroll_offset = 0;
        }
    }

    pub fn move_up(&mut self) {
        let count = self.item_count();
        if count == 0 {
            return;
        }
        if self.selected == 0 {
            self.selected = count - 1;
        } else {
            self.selected -= 1;
        }
    }

    pub fn move_down(&mut self) {
        let count = self.item_count();
        if count == 0 {
            return;
        }
        self.selected = (self.selected + 1) % count;
    }

    pub fn selected_insert(&self) -> Option<&'static str> {
        if self.mode == DropdownMode::SlashCommand {
            self.matches.get(self.selected).map(|m| m.def.insert)
        } else {
            None
        }
    }

    /// Apply the currently selected dropdown entry to `current_input`.
    /// Returns `Some((new_composer_text, execute_immediately))`.
    pub fn apply_selected(&self, current_input: &str) -> Option<(String, bool)> {
        match &self.mode {
            DropdownMode::SlashCommand => {
                let ins = self.matches.get(self.selected)?.def.insert;
                Some((ins.to_string(), !ins.ends_with(' ')))
            }
            DropdownMode::CommandUserArg {
                cmd_prefix,
                append_space,
            } => {
                let peer = self.peer_matches.get(self.selected)?;
                let suffix = if *append_space { " " } else { "" };
                let rest = current_input
                    .strip_prefix(cmd_prefix.as_str())
                    .unwrap_or("")
                    .trim_start_matches('@');
                let exec_now = !*append_space && rest.eq_ignore_ascii_case(&peer.username);
                Some((format!("{cmd_prefix}{}{suffix}", peer.username), exec_now))
            }
            DropdownMode::Mention { at_byte_start } => {
                let peer = self.peer_matches.get(self.selected)?;
                let prefix = current_input.get(..*at_byte_start).unwrap_or("");
                Some((format!("{prefix}@{} ", peer.username), false))
            }
        }
    }

    pub fn hit_test(&self, col: u16, row: u16) -> Option<usize> {
        let area = self.last_area?;
        let inner = Rect {
            x: area.x + 1,
            y: area.y + 1,
            width: area.width.saturating_sub(2),
            height: area.height.saturating_sub(2),
        };
        if col >= inner.x && col < inner.right() && row >= inner.y && row < inner.bottom() {
            let idx = self.scroll_offset + (row - inner.y) as usize;
            if idx < self.item_count() {
                return Some(idx);
            }
        }
        None
    }

    pub fn contains_point(&self, col: u16, row: u16) -> bool {
        self.last_area
            .is_some_and(|a| col >= a.x && col < a.right() && row >= a.y && row < a.bottom())
    }

    pub fn render(&mut self, anchor_above: Rect, buf: &mut Buffer, theme: &Theme) {
        let total = self.item_count();
        if !self.open || total == 0 || anchor_above.width < 20 || anchor_above.y < 4 {
            self.last_area = None;
            return;
        }

        let visible_rows = total
            .min(MAX_DROPDOWN_ROWS)
            .min((anchor_above.y as usize).saturating_sub(3));
        if visible_rows == 0 {
            self.last_area = None;
            return;
        }

        let box_h = visible_rows as u16 + 2;
        let area = Rect {
            x: anchor_above.x,
            y: anchor_above.y.saturating_sub(box_h),
            width: anchor_above.width,
            height: box_h,
        };
        self.last_area = Some(area);

        Clear.render(area, buf);

        let title = match &self.mode {
            DropdownMode::SlashCommand => " Slash Commands (↑/↓ · Enter) ".to_string(),
            DropdownMode::CommandUserArg { cmd_prefix, .. } => {
                format!(" Select Room User for {} (↑/↓ · Enter) ", cmd_prefix.trim())
            }
            DropdownMode::Mention { .. } => " Tag User @Mention (↑/↓ · Enter) ".to_string(),
        };

        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(theme.prompt_border_active))
            .title(Span::styled(
                title,
                Style::default()
                    .fg(theme.accent_self)
                    .add_modifier(Modifier::BOLD),
            ))
            .style(Style::default().bg(theme.bg_light));
        let inner = block.inner(area);
        block.render(area, buf);

        let needs_sb = total > visible_rows;
        if self.selected < self.scroll_offset {
            self.scroll_offset = self.selected;
        } else if self.selected >= self.scroll_offset + visible_rows {
            self.scroll_offset = self.selected + 1 - visible_rows;
        }

        let row_w = if needs_sb {
            inner.width.saturating_sub(2) as usize
        } else {
            inner.width as usize
        };

        match self.mode {
            DropdownMode::SlashCommand => {
                let label_col_w = self
                    .matches
                    .iter()
                    .map(|m| m.def.command.width())
                    .max()
                    .unwrap_or(10)
                    .clamp(10, 18);

                for vis in 0..visible_rows {
                    let idx = self.scroll_offset + vis;
                    let Some(item) = self.matches.get(idx) else {
                        break;
                    };
                    let y = inner.y + vis as u16;
                    let is_sel = idx == self.selected;
                    let is_hov = self.hovered == Some(idx) && !is_sel;

                    let row_bg = if is_sel {
                        theme.bg_visual
                    } else if is_hov {
                        theme.bg_hover
                    } else {
                        theme.bg_light
                    };
                    let bg_style = Style::default().bg(row_bg);
                    let row_rect = Rect {
                        x: inner.x,
                        y,
                        width: row_w as u16,
                        height: 1,
                    };
                    buf.set_style(row_rect, bg_style);

                    let bold = if is_sel {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    };
                    let normal_style = Style::default()
                        .fg(theme.text_primary)
                        .bg(row_bg)
                        .add_modifier(bold);
                    let match_style = Style::default()
                        .fg(theme.fuzzy_accent)
                        .bg(row_bg)
                        .add_modifier(Modifier::BOLD);
                    let desc_style = Style::default().fg(theme.gray).bg(row_bg);
                    let cat_style = Style::default().fg(theme.accent_system).bg(row_bg);

                    let prefix = if is_sel { glyphs::prompt_arrow() } else { "  " };
                    let mut spans = vec![Span::styled(
                        prefix,
                        if is_sel {
                            Style::default()
                                .fg(theme.accent_self)
                                .bg(row_bg)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            bg_style
                        },
                    )];

                    spans.extend(build_highlighted_spans(
                        item.def.command,
                        &item.indices,
                        normal_style,
                        match_style,
                    ));

                    let pad = label_col_w.saturating_sub(item.def.command.width()) + 2;
                    spans.push(Span::styled(" ".repeat(pad), bg_style));

                    let badge = format!("[{}]", item.def.category);
                    let used_left = 2 + label_col_w + 2;
                    let avail_desc = row_w.saturating_sub(used_left + badge.width() + 2);
                    let desc = truncate_width(item.def.description, avail_desc);
                    spans.push(Span::styled(desc.clone(), desc_style));

                    let used = used_left + desc.width();
                    let gap = row_w.saturating_sub(used + badge.width());
                    if gap > 0 {
                        spans.push(Span::styled(" ".repeat(gap), bg_style));
                    }
                    if row_w > used_left + badge.width() {
                        spans.push(Span::styled(badge, cat_style));
                    }

                    buf.set_line(inner.x, y, &Line::from(spans), row_w as u16);
                }
            }
            DropdownMode::CommandUserArg { .. } | DropdownMode::Mention { .. } => {
                let is_mention = matches!(self.mode, DropdownMode::Mention { .. });
                for vis in 0..visible_rows {
                    let idx = self.scroll_offset + vis;
                    let Some(peer) = self.peer_matches.get(idx) else {
                        break;
                    };
                    let y = inner.y + vis as u16;
                    let is_sel = idx == self.selected;
                    let is_hov = self.hovered == Some(idx) && !is_sel;

                    let row_bg = if is_sel {
                        theme.bg_visual
                    } else if is_hov {
                        theme.bg_hover
                    } else {
                        theme.bg_light
                    };
                    let bg_style = Style::default().bg(row_bg);
                    let row_rect = Rect {
                        x: inner.x,
                        y,
                        width: row_w as u16,
                        height: 1,
                    };
                    buf.set_style(row_rect, bg_style);

                    let bold = if is_sel {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    };
                    let normal_style = Style::default()
                        .fg(theme.text_primary)
                        .bg(row_bg)
                        .add_modifier(bold);
                    let match_style = Style::default()
                        .fg(theme.fuzzy_accent)
                        .bg(row_bg)
                        .add_modifier(Modifier::BOLD);

                    let prefix = if is_sel { glyphs::prompt_arrow() } else { "  " };
                    let dot = if peer.online {
                        glyphs::filled_dot()
                    } else {
                        glyphs::hollow_dot()
                    };
                    let dot_color = if peer.online {
                        theme.accent_success
                    } else {
                        theme.gray_dim
                    };

                    let mut spans = vec![
                        Span::styled(
                            prefix,
                            if is_sel {
                                Style::default()
                                    .fg(theme.accent_self)
                                    .bg(row_bg)
                                    .add_modifier(Modifier::BOLD)
                            } else {
                                bg_style
                            },
                        ),
                        Span::styled(format!("{dot} "), Style::default().fg(dot_color).bg(row_bg)),
                        Span::styled(
                            "@",
                            Style::default()
                                .fg(if is_mention {
                                    theme.accent_self
                                } else {
                                    theme.gray
                                })
                                .bg(row_bg)
                                .add_modifier(bold),
                        ),
                    ];
                    spans.extend(build_highlighted_spans(
                        &peer.username,
                        &peer.indices,
                        normal_style,
                        match_style,
                    ));

                    let badge = if peer.online { "[online]" } else { "[offline]" };
                    let badge_color = if peer.online {
                        theme.accent_success
                    } else {
                        theme.gray_dim
                    };
                    let used = 2 + 2 + 1 + peer.username.width();
                    let gap = row_w.saturating_sub(used + badge.width());
                    if gap > 0 {
                        spans.push(Span::styled(" ".repeat(gap), bg_style));
                    }
                    if row_w > used + badge.width() {
                        spans.push(Span::styled(
                            badge,
                            Style::default().fg(badge_color).bg(row_bg),
                        ));
                    }

                    buf.set_line(inner.x, y, &Line::from(spans), row_w as u16);
                }
            }
        }

        if needs_sb {
            let sb_area = Rect {
                x: inner.right().saturating_sub(1),
                y: inner.y,
                width: 1,
                height: inner.height,
            };
            render_scrollbar_styled(
                buf,
                Some(sb_area),
                total as u16,
                visible_rows as u16,
                self.scroll_offset as u16,
                Style::default().bg(theme.bg_dark),
                Style::default().fg(theme.gray_bright).bg(theme.bg_dark),
            );
        }
    }
}

/// Detect a trailing `@mention` token at the end of `input` (e.g. `"hey @gh"` -> `Some((4, "gh"))`,
/// `"@"` -> `Some((0, ""))`). Ignores email-like tokens where `@` is preceded by an alphanumeric char.
fn find_trailing_mention(input: &str) -> Option<(usize, &str)> {
    if input.is_empty() {
        return None;
    }
    let last_ws = input.rfind(|c: char| c.is_whitespace());
    let token_start = match last_ws {
        Some(idx) => {
            idx + input[idx..]
                .chars()
                .next()
                .map(|c| c.len_utf8())
                .unwrap_or(1)
        }
        None => 0,
    };
    let token = &input[token_start..];
    let query = token.strip_prefix('@')?;
    // Stop triggering if the user already inserted another `@` inside the token
    if query.contains('@') {
        return None;
    }
    Some((token_start, query))
}

fn build_highlighted_spans(
    text: &str,
    indices: &[usize],
    normal: Style,
    matched: Style,
) -> Vec<Span<'static>> {
    if indices.is_empty() {
        return vec![Span::styled(text.to_string(), normal)];
    }
    let mut spans = Vec::new();
    let mut run = String::new();
    let mut run_is_match = false;
    for (i, ch) in text.chars().enumerate() {
        let is_m = indices.contains(&i);
        if i == 0 {
            run_is_match = is_m;
            run.push(ch);
        } else if is_m == run_is_match {
            run.push(ch);
        } else {
            spans.push(Span::styled(
                std::mem::take(&mut run),
                if run_is_match { matched } else { normal },
            ));
            run_is_match = is_m;
            run.push(ch);
        }
    }
    if !run.is_empty() {
        spans.push(Span::styled(
            run,
            if run_is_match { matched } else { normal },
        ));
    }
    spans
}

pub fn truncate_width(s: &str, max_w: usize) -> String {
    if max_w == 0 {
        return String::new();
    }
    if s.width() <= max_w {
        return s.to_string();
    }
    let mut out = String::new();
    let mut w = 0usize;
    let target = max_w.saturating_sub(1);
    for ch in s.chars() {
        let cw = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if w + cw > target {
            break;
        }
        out.push(ch);
        w += cw;
    }
    out.push('…');
    out
}
