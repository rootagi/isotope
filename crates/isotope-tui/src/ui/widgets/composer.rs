//! Multiline Grok-Build-style prompt composer with rounded borders, history,
//! full cursor navigation, paste support, and bottom info/typing chrome.
//!
//! Adapted from `xai-org/grok-build` (`xai-grok-pager/src/views/prompt_widget/`,
//! Copyright 2023-2026 SpaceXAI, Apache-2.0) and modified for ISOTOPE.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use ratatui::widgets::{Block, BorderType, Borders, Widget};
use unicode_width::UnicodeWidthStr;

use crate::ui::app::ComposerChipHits;
use crate::ui::color::recede_area;
use crate::ui::glyphs;
use crate::ui::theme::Theme;

const MAX_HISTORY: usize = 200;
const MAX_VISIBLE_LINES: usize = 6;

#[derive(Debug, Clone)]
pub struct Composer {
    lines: Vec<String>,
    /// Line index (`0..lines.len()`)
    row: usize,
    /// Character (char) column index within `lines[row]`
    col: usize,
    history: Vec<String>,
    history_idx: Option<usize>,
    draft_backup: String,
    scroll_row: usize,
}

impl Default for Composer {
    fn default() -> Self {
        Self::new()
    }
}

impl Composer {
    pub fn new() -> Self {
        Self {
            lines: vec![String::new()],
            row: 0,
            col: 0,
            history: Vec::new(),
            history_idx: None,
            draft_backup: String::new(),
            scroll_row: 0,
        }
    }

    pub fn value(&self) -> String {
        self.lines.join("\n")
    }

    pub fn is_empty(&self) -> bool {
        self.lines.len() == 1 && self.lines[0].is_empty()
    }

    pub fn is_single_line(&self) -> bool {
        self.lines.len() == 1
    }

    pub fn set_text(&mut self, text: &str) {
        self.lines = if text.is_empty() {
            vec![String::new()]
        } else {
            text.split('\n').map(|s| s.to_string()).collect()
        };
        self.row = self.lines.len().saturating_sub(1);
        self.col = self.lines[self.row].chars().count();
        self.history_idx = None;
    }

    pub fn clear(&mut self) {
        self.lines = vec![String::new()];
        self.row = 0;
        self.col = 0;
        self.scroll_row = 0;
        self.history_idx = None;
    }

    pub fn push_history(&mut self, entry: String) {
        let trimmed = entry.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.history.last().map(|s| s.as_str()) != Some(trimmed) {
            self.history.push(trimmed.to_string());
            if self.history.len() > MAX_HISTORY {
                self.history.remove(0);
            }
        }
        self.history_idx = None;
    }

    pub fn insert_paste(&mut self, pasted: &str) {
        let normalized = pasted.replace("\r\n", "\n").replace('\r', "\n");
        for ch in normalized.chars() {
            if ch == '\n' {
                self.insert_newline();
            } else if !ch.is_control() || ch == '\t' {
                self.insert_char(if ch == '\t' { ' ' } else { ch });
            }
        }
    }

    fn byte_idx_at_char(line: &str, char_idx: usize) -> usize {
        line.char_indices()
            .nth(char_idx)
            .map(|(b, _)| b)
            .unwrap_or(line.len())
    }

    pub fn insert_char(&mut self, ch: char) {
        let line = &mut self.lines[self.row];
        let byte_idx = Self::byte_idx_at_char(line, self.col);
        line.insert(byte_idx, ch);
        self.col += 1;
        self.history_idx = None;
    }

    pub fn insert_newline(&mut self) {
        let line = &mut self.lines[self.row];
        let byte_idx = Self::byte_idx_at_char(line, self.col);
        let tail = line.split_off(byte_idx);
        self.row += 1;
        self.lines.insert(self.row, tail);
        self.col = 0;
        self.history_idx = None;
    }

    pub fn backspace(&mut self) {
        if self.col > 0 {
            let line = &mut self.lines[self.row];
            let end = Self::byte_idx_at_char(line, self.col);
            let start = Self::byte_idx_at_char(line, self.col - 1);
            line.replace_range(start..end, "");
            self.col -= 1;
        } else if self.row > 0 {
            let tail = self.lines.remove(self.row);
            self.row -= 1;
            self.col = self.lines[self.row].chars().count();
            self.lines[self.row].push_str(&tail);
        }
        self.history_idx = None;
    }

    pub fn delete(&mut self) {
        let char_len = self.lines[self.row].chars().count();
        if self.col < char_len {
            let line = &mut self.lines[self.row];
            let start = Self::byte_idx_at_char(line, self.col);
            let end = Self::byte_idx_at_char(line, self.col + 1);
            line.replace_range(start..end, "");
        } else if self.row + 1 < self.lines.len() {
            let next = self.lines.remove(self.row + 1);
            self.lines[self.row].push_str(&next);
        }
        self.history_idx = None;
    }

    pub fn delete_word_back(&mut self) {
        if self.col == 0 {
            self.backspace();
            return;
        }
        let line = &self.lines[self.row];
        let chars: Vec<char> = line.chars().collect();
        let mut new_col = self.col;
        while new_col > 0 && chars[new_col - 1].is_whitespace() {
            new_col -= 1;
        }
        while new_col > 0 && !chars[new_col - 1].is_whitespace() {
            new_col -= 1;
        }
        let start = Self::byte_idx_at_char(line, new_col);
        let end = Self::byte_idx_at_char(line, self.col);
        self.lines[self.row].replace_range(start..end, "");
        self.col = new_col;
        self.history_idx = None;
    }

    pub fn kill_to_line_start(&mut self) {
        let byte_idx = Self::byte_idx_at_char(&self.lines[self.row], self.col);
        self.lines[self.row].replace_range(..byte_idx, "");
        self.col = 0;
    }

    pub fn move_left(&mut self) {
        if self.col > 0 {
            self.col -= 1;
        } else if self.row > 0 {
            self.row -= 1;
            self.col = self.lines[self.row].chars().count();
        }
    }

    pub fn move_right(&mut self) {
        let len = self.lines[self.row].chars().count();
        if self.col < len {
            self.col += 1;
        } else if self.row + 1 < self.lines.len() {
            self.row += 1;
            self.col = 0;
        }
    }

    pub fn move_up_or_history(&mut self) -> bool {
        if self.row > 0 {
            self.row -= 1;
            let len = self.lines[self.row].chars().count();
            self.col = self.col.min(len);
            return true;
        }
        // On top line, navigate sent history
        if self.history.is_empty() {
            return false;
        }
        let next_idx = match self.history_idx {
            None => {
                self.draft_backup = self.value();
                self.history.len() - 1
            }
            Some(0) => 0,
            Some(i) => i - 1,
        };
        let entry = self.history[next_idx].clone();
        self.set_text(&entry);
        self.history_idx = Some(next_idx);
        true
    }

    pub fn move_down_or_history(&mut self) -> bool {
        if self.row + 1 < self.lines.len() {
            self.row += 1;
            let len = self.lines[self.row].chars().count();
            self.col = self.col.min(len);
            return true;
        }
        if let Some(idx) = self.history_idx {
            if idx + 1 < self.history.len() {
                let next_idx = idx + 1;
                let entry = self.history[next_idx].clone();
                self.set_text(&entry);
                self.history_idx = Some(next_idx);
            } else {
                let backup = self.draft_backup.clone();
                self.set_text(&backup);
                self.history_idx = None;
            }
            return true;
        }
        false
    }

    /// Process a key event. Returns `true` if the composer consumed the key.
    pub fn handle_key(&mut self, key: KeyEvent) -> bool {
        match key.code {
            KeyCode::Enter
                if key.modifiers.contains(KeyModifiers::SHIFT)
                    || key.modifiers.contains(KeyModifiers::ALT) =>
            {
                self.insert_newline();
                true
            }
            KeyCode::Char('j') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.insert_newline();
                true
            }
            KeyCode::Char('a') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.col = 0;
                true
            }
            KeyCode::Char('e') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.col = self.lines[self.row].chars().count();
                true
            }
            KeyCode::Char('w') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.delete_word_back();
                true
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.kill_to_line_start();
                true
            }
            KeyCode::Home => {
                self.col = 0;
                true
            }
            KeyCode::End => {
                self.col = self.lines[self.row].chars().count();
                true
            }
            KeyCode::Left => {
                self.move_left();
                true
            }
            KeyCode::Right => {
                self.move_right();
                true
            }
            KeyCode::Up => self.move_up_or_history(),
            KeyCode::Down => self.move_down_or_history(),
            KeyCode::Backspace => {
                self.backspace();
                true
            }
            KeyCode::Delete => {
                self.delete();
                true
            }
            KeyCode::Char(c)
                if !key.modifiers.contains(KeyModifiers::CONTROL)
                    && !key.modifiers.contains(KeyModifiers::ALT) =>
            {
                self.insert_char(c);
                true
            }
            _ => false,
        }
    }

    /// Desired outer height of the rounded composer box (`top border + text rows + mode-chip row + bottom border`).
    pub fn desired_height(&self) -> u16 {
        let visible_lines = self.lines.len().clamp(1, MAX_VISIBLE_LINES) as u16;
        visible_lines + 3
    }

    /// Render the Grok-Build-styled rounded composer box with an interactive mode-chip strip
    /// along its bottom interior row (`[◈ ANON] [◷ TTL] [+ File] [/ Cmds]`).
    /// Returns `(cursor_pos, chip_hits)`.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        area: Rect,
        buf: &mut Buffer,
        theme: &Theme,
        focused: bool,
        placeholder: &str,
        bottom_left: &str,
        bottom_right: &str,
        anon_mode: bool,
        ttl_label: &str,
        mouse_pos: Option<(u16, u16)>,
    ) -> (Option<(u16, u16)>, ComposerChipHits) {
        let mut chip_hits = ComposerChipHits::default();
        if area.width < 6 || area.height < 3 {
            return (None, chip_hits);
        }

        let border_color = if anon_mode && focused {
            theme.accent_quantum
        } else if focused {
            theme.prompt_border_active
        } else {
            theme.prompt_border
        };

        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(border_color))
            .style(Style::default().bg(theme.bg_base));
        let inner = block.inner(area);
        block.render(area, buf);

        // Paint subtle bottom border info labels
        let bottom_y = area.y + area.height.saturating_sub(1);
        if !bottom_left.is_empty() && area.width > 8 {
            let label = format!(" {} ", bottom_left);
            let max_w = area.width.saturating_sub(6);
            buf.set_span(
                area.x + 2,
                bottom_y,
                &Span::styled(label, Style::default().fg(theme.gray).bg(theme.bg_base)),
                max_w,
            );
        }
        if !bottom_right.is_empty() && area.width > 12 {
            let label = format!(" {} ", bottom_right);
            let lw = label.width() as u16;
            if lw + 4 < area.width {
                let rx = area.right().saturating_sub(lw + 2);
                buf.set_span(
                    rx,
                    bottom_y,
                    &Span::styled(
                        label,
                        Style::default().fg(theme.accent_quantum).bg(theme.bg_base),
                    ),
                    lw,
                );
            }
        }

        if inner.height == 0 || inner.width < 4 {
            return (None, chip_hits);
        }

        // Reserve the bottom inner row for the Interactive Mode-Chip Strip when height >= 2
        let has_chip_row = inner.height >= 2 && inner.width >= 20;
        let text_area = if has_chip_row {
            Rect {
                height: inner.height - 1,
                ..inner
            }
        } else {
            inner
        };

        if has_chip_row {
            let chip_y = inner.bottom().saturating_sub(1);
            let mut cx = inner.x + 1;
            let limit_x = inner.right().saturating_sub(1);

            let compact_chips = inner.width < 66;
            let anon_txt = if anon_mode {
                if compact_chips {
                    "[◈ ANON: ON]"
                } else {
                    "[◈ ANON: ON (Ctrl+E)]"
                }
            } else if compact_chips {
                "[◈ ANON: OFF]"
            } else {
                "[◈ ANON: OFF (Ctrl+E)]"
            };
            let ttl_txt = format!("[◷ TTL: {}]", ttl_label);
            let attach_txt = if compact_chips {
                "[+ File]"
            } else {
                "[+ File (Ctrl+U)]"
            };
            let cmds_txt = "[/ Cmds]";

            let chips: [(&str, bool, ratatui::style::Color, usize); 4] = [
                (anon_txt, anon_mode, theme.accent_quantum, 0),
                (
                    ttl_txt.as_str(),
                    ttl_label != "OFF",
                    theme.accent_warning,
                    1,
                ),
                (attach_txt, false, theme.accent_self, 2),
                (cmds_txt, false, theme.text_secondary, 3),
            ];

            for (label, active, active_color, idx) in chips {
                let w = label.width() as u16;
                if cx + w > limit_x {
                    break;
                }
                let rect = Rect {
                    x: cx,
                    y: chip_y,
                    width: w,
                    height: 1,
                };
                let hovered = mouse_pos
                    .is_some_and(|(mx, my)| my == chip_y && mx >= rect.x && mx < rect.right());
                let style = if active {
                    Style::default()
                        .fg(theme.bg_base)
                        .bg(active_color)
                        .add_modifier(Modifier::BOLD)
                } else if hovered {
                    Style::default()
                        .fg(theme.text_primary)
                        .bg(theme.bg_hover)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.gray_bright).bg(theme.bg_dark)
                };
                buf.set_span(cx, chip_y, &Span::styled(label, style), w);
                match idx {
                    0 => chip_hits.anon_chip = Some(rect),
                    1 => chip_hits.ttl_chip = Some(rect),
                    2 => chip_hits.attach_chip = Some(rect),
                    3 => chip_hits.cmds_chip = Some(rect),
                    _ => {}
                }
                cx += w + 2;
            }
        }

        let vis_rows = text_area.height as usize;
        if vis_rows == 0 || text_area.width < 4 {
            return (None, chip_hits);
        }

        // Keep cursor row inside visible scroll window
        if self.row < self.scroll_row {
            self.scroll_row = self.row;
        } else if self.row >= self.scroll_row + vis_rows {
            self.scroll_row = self.row + 1 - vis_rows;
        }

        let arrow = glyphs::prompt_arrow();
        let prefix_w = glyphs::PROMPT_ARROW_WIDTH;
        let text_x = text_area.x + 1 + prefix_w;
        let text_w = text_area.width.saturating_sub(2 + prefix_w) as usize;
        if text_w == 0 {
            return (None, chip_hits);
        }

        let arrow_style = if anon_mode && focused {
            Style::default()
                .fg(theme.accent_quantum)
                .bg(theme.bg_base)
                .add_modifier(Modifier::BOLD)
        } else if focused {
            Style::default()
                .fg(theme.accent_self)
                .bg(theme.bg_base)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme.gray_dim).bg(theme.bg_base)
        };
        let text_style = Style::default().fg(theme.text_primary).bg(theme.bg_base);

        // Draw prompt arrow on first logical row if visible
        if self.scroll_row == 0 {
            buf.set_span(
                text_area.x + 1,
                text_area.y,
                &Span::styled(arrow, arrow_style),
                prefix_w,
            );
        }

        if self.is_empty() {
            let ph_style = Style::default()
                .fg(theme.gray)
                .bg(theme.bg_base)
                .add_modifier(Modifier::DIM);
            buf.set_span(
                text_x,
                text_area.y,
                &Span::styled(placeholder, ph_style),
                text_w as u16,
            );
        } else {
            for vis in 0..vis_rows {
                let line_idx = self.scroll_row + vis;
                let Some(line) = self.lines.get(line_idx) else {
                    break;
                };
                let y = text_area.y + vis as u16;
                let h_scroll = if line_idx == self.row {
                    let prefix_str: String = line.chars().take(self.col).collect();
                    let cur_vis = prefix_str.width();
                    cur_vis.saturating_sub(text_w.saturating_sub(1))
                } else {
                    0
                };

                // Slice by visual width offset
                let mut acc_w = 0usize;
                let mut shown = String::new();
                for ch in line.chars() {
                    let cw = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
                    if acc_w + cw <= h_scroll {
                        acc_w += cw;
                        continue;
                    }
                    if shown.width() + cw > text_w {
                        break;
                    }
                    shown.push(ch);
                    acc_w += cw;
                }
                buf.set_span(text_x, y, &Span::styled(shown, text_style), text_w as u16);
            }
        }

        if !focused {
            recede_area(buf, text_area, theme.bg_base, 0.68);
            return (None, chip_hits);
        }

        let cur_y = text_area.y + (self.row.saturating_sub(self.scroll_row)) as u16;
        let prefix_str: String = self.lines[self.row].chars().take(self.col).collect();
        let cur_vis = prefix_str.width();
        let h_scroll = cur_vis.saturating_sub(text_w.saturating_sub(1));
        let cur_x = text_x + (cur_vis.saturating_sub(h_scroll) as u16).min(text_w as u16);
        (Some((cur_x, cur_y)), chip_hits)
    }
}
