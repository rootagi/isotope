// Adapted from grok-build (https://github.com/xai-org/grok-build) under Apache-2.0.
// Modifications: Ctrl+R fuzzy search across decrypted messages, transcripts & sent commands.

//! Interactive `Ctrl+R` Fuzzy History & Message Search overlay.

use fuzzy_matcher::skim::SkimMatcherV2;
use fuzzy_matcher::FuzzyMatcher;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Widget};

use crate::ui::theme::Theme;
use crate::ui::widgets::modal_window::{render_modal_window, ModalHitAreas};

#[derive(Debug, Clone)]
pub struct HistoryItem {
    pub timestamp: String,
    pub source: String, // "@alice", "CMD", "#ops"
    pub text: String,
    pub message_index: Option<usize>,
}

#[derive(Debug, Default)]
pub struct HistorySearchState {
    pub query: String,
    pub selected: usize,
    pub items: Vec<HistoryItem>,
}

impl HistorySearchState {
    pub fn open(items: Vec<HistoryItem>) -> Self {
        Self {
            query: String::new(),
            selected: 0,
            items,
        }
    }

    pub fn matches(&self) -> Vec<&HistoryItem> {
        let q = self.query.trim();
        if q.is_empty() {
            return self.items.iter().rev().take(40).collect();
        }
        let matcher = SkimMatcherV2::default();
        let mut scored: Vec<(i64, &HistoryItem)> = self
            .items
            .iter()
            .filter_map(|it| {
                let hay = format!("{} {}", it.source, it.text);
                matcher.fuzzy_match(&hay, q).map(|s| (s, it))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0));
        scored.into_iter().take(40).map(|(_, it)| it).collect()
    }

    pub fn move_up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    pub fn move_down(&mut self) {
        let len = self.matches().len();
        if len > 0 {
            self.selected = (self.selected + 1).min(len - 1);
        }
    }

    pub fn selected_item(&self) -> Option<HistoryItem> {
        self.matches().get(self.selected).copied().cloned()
    }
}

pub fn render_history_search(
    state: &HistorySearchState,
    area: Rect,
    buf: &mut Buffer,
    theme: &Theme,
) -> ModalHitAreas {
    let Some(frame) = render_modal_window(
        buf,
        area,
        "Fuzzy History Search (Ctrl+R)",
        &[("↑↓", "select"), ("Enter", "jump/recall"), ("Esc", "close")],
        76,
        76,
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

    Paragraph::new(Line::from(vec![
        Span::styled(
            " ↺ ",
            Style::default()
                .fg(theme.accent_quantum)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            if state.query.is_empty() {
                "Fuzzy search decrypted messages, Vault transcripts, and command history…"
                    .to_string()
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

    let found = state.matches();
    let max_vis = rows[1].height as usize;
    let mut lines = Vec::new();
    for (idx, item) in found.iter().take(max_vis).enumerate() {
        let sel = idx == state.selected;
        let bg = if sel {
            theme.bg_highlight
        } else {
            theme.bg_dark
        };
        let preview: String = item.text.replace('\n', " ").chars().take(54).collect();
        lines.push(Line::from(vec![
            Span::styled(
                if sel { " ▸ " } else { "   " },
                Style::default().fg(theme.accent_self).bg(bg),
            ),
            Span::styled(
                format!("{} ", item.timestamp),
                Style::default().fg(theme.gray).bg(bg),
            ),
            Span::styled(
                format!("{:<12} ", item.source),
                Style::default().fg(theme.accent_quantum).bg(bg),
            ),
            Span::styled(
                preview,
                Style::default()
                    .fg(if sel {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    })
                    .bg(bg),
            ),
        ]));
    }
    if lines.is_empty() {
        lines.push(Line::from(Span::styled(
            "   No history entries match your query.",
            Style::default().fg(theme.gray),
        )));
    }
    Paragraph::new(lines).render(rows[1], buf);

    hit
}
