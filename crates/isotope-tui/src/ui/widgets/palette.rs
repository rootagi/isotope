// Adapted from grok-build (https://github.com/xai-org/grok-build) under Apache-2.0.
// Modifications: unified Ctrl+P Command Palette & Multi-Section Picker for ISOTOPE v0.1.0.

//! Unified `Ctrl+P` Command Palette with section headers, fuzzy ranking, and metadata columns.

use fuzzy_matcher::skim::SkimMatcherV2;
use fuzzy_matcher::FuzzyMatcher;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Widget};

use crate::ui::theme::Theme;
use crate::ui::widgets::modal_window::{render_modal_window, ModalHitAreas};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteAction {
    SwitchChannel(String),
    OpenDirectMessage(String),
    RunCommand(String),
    SetTheme(crate::ui::ThemeKind),
    OpenVaultFile(String),
    VerifyPeer(String),
    ToggleFpsHud,
    ToggleCoverTraffic,
    ToggleSidebar,
    SwitchHub,
}

#[derive(Debug, Clone)]
pub struct PaletteEntry {
    pub section: &'static str,
    pub title: String,
    pub detail: String,
    pub shortcut: String,
    pub action: PaletteAction,
}

#[derive(Debug, Default)]
pub struct CommandPaletteState {
    pub query: String,
    pub selected: usize,
    pub entries: Vec<PaletteEntry>,
}

impl CommandPaletteState {
    pub fn open(entries: Vec<PaletteEntry>) -> Self {
        Self {
            query: String::new(),
            selected: 0,
            entries,
        }
    }

    pub fn filtered(&self) -> Vec<(usize, &PaletteEntry)> {
        let q = self.query.trim();
        if q.is_empty() {
            return self.entries.iter().enumerate().collect();
        }
        let matcher = SkimMatcherV2::default();
        let mut scored: Vec<(i64, usize, &PaletteEntry)> = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(idx, e)| {
                let hay = format!("{} {} {}", e.section, e.title, e.detail);
                matcher.fuzzy_match(&hay, q).map(|s| (s, idx, e))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0));
        scored.into_iter().map(|(_, i, e)| (i, e)).collect()
    }

    pub fn move_up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    pub fn move_down(&mut self) {
        let count = self.filtered().len();
        if count > 0 {
            self.selected = (self.selected + 1).min(count - 1);
        }
    }

    pub fn confirm(&self) -> Option<PaletteAction> {
        let list = self.filtered();
        list.get(self.selected).map(|(_, e)| e.action.clone())
    }
}

pub fn render_command_palette(
    state: &CommandPaletteState,
    area: Rect,
    buf: &mut Buffer,
    theme: &Theme,
) -> ModalHitAreas {
    let Some(frame) = render_modal_window(
        buf,
        area,
        "Quick Switcher & Palette (Ctrl+K / Ctrl+P)",
        &[("↑↓", "select"), ("Enter", "run"), ("Esc", "close")],
        74,
        78,
        theme,
    ) else {
        return ModalHitAreas::default();
    };
    let inner = frame.content;
    let hit = frame.hits;

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(2), Constraint::Min(4)])
        .split(inner);

    // Search prompt
    Paragraph::new(Line::from(vec![
        Span::styled(
            " ⌕ ",
            Style::default()
                .fg(theme.accent_self)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            if state.query.is_empty() {
                "Jump to #channel, @DM, Vault file, peer verify, theme, or command…".to_string()
            } else {
                format!("{}▏", state.query)
            },
            Style::default().fg(if state.query.is_empty() {
                theme.gray
            } else {
                theme.text_primary
            }),
        ),
    ]))
    .render(rows[0], buf);

    // Grouped fuzzy results with smooth scroll following selection
    let filtered = state.filtered();
    let max_vis = rows[1].height as usize;
    let mut all_lines: Vec<Line> = Vec::new();
    let mut selected_line_idx: usize = 0;
    let mut last_section: Option<&str> = None;

    for (vis_idx, (_, entry)) in filtered.iter().enumerate() {
        if last_section != Some(entry.section) && state.query.is_empty() {
            last_section = Some(entry.section);
            all_lines.push(Line::from(Span::styled(
                format!("  ── {} ", entry.section.to_uppercase()),
                Style::default()
                    .fg(theme.accent_quantum)
                    .add_modifier(Modifier::BOLD),
            )));
        }
        let sel = vis_idx == state.selected;
        if sel {
            selected_line_idx = all_lines.len();
        }
        let row_bg = if sel {
            theme.bg_highlight
        } else {
            theme.bg_dark
        };
        all_lines.push(Line::from(vec![
            Span::styled(
                if sel { " ▸ " } else { "   " },
                Style::default()
                    .fg(theme.accent_self)
                    .bg(row_bg)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{:<26}", entry.title),
                Style::default()
                    .fg(if sel {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    })
                    .bg(row_bg)
                    .add_modifier(if sel {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ),
            Span::styled(
                format!(" {} ", entry.detail),
                Style::default().fg(theme.gray).bg(row_bg),
            ),
            Span::styled(
                if entry.shortcut.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", entry.shortcut)
                },
                Style::default().fg(theme.accent_self).bg(row_bg),
            ),
        ]));
    }
    let lines: Vec<Line> = if all_lines.is_empty() {
        vec![Line::from(Span::styled(
            "   No matching actions.",
            Style::default().fg(theme.gray),
        ))]
    } else if all_lines.len() <= max_vis {
        all_lines
    } else {
        let scroll = selected_line_idx
            .saturating_sub(max_vis / 2)
            .min(all_lines.len().saturating_sub(max_vis));
        all_lines.into_iter().skip(scroll).take(max_vis).collect()
    };
    Paragraph::new(lines).render(rows[1], buf);

    hit
}
