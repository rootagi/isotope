//! Instant Drag-to-Select Copy engine for all ISOTOPE v0.1.0 TUI screens.
//!
//! As the user drags the left mouse button across any terminal text (logs, Hub invite URI,
//! fingerprints, chat messages, code blocks), cells highlight in real time and the exact
//! selected text is **immediately copied to the clipboard on mouse release**.

use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use ratatui::buffer::Buffer;
use ratatui::style::Style;

use crate::ui::terminal::copy_to_clipboard;
use crate::ui::theme::Theme;

/// Tracks active mouse drag-selection and holds the latest rendered cell grid for extraction.
#[derive(Debug, Default, Clone)]
pub struct DragSelection {
    pub anchor: Option<(u16, u16)>,
    pub head: Option<(u16, u16)>,
    pub active: bool,
    last_snapshot: Option<Buffer>,
}

impl DragSelection {
    /// Save a snapshot of the just-rendered frame buffer (before applying highlight)
    /// so text extraction on mouse release reads exact characters.
    pub fn capture_buffer(&mut self, buf: &Buffer) {
        self.last_snapshot = Some(buf.clone());
    }

    /// Return ordered `(start, end)` selection coordinates in `(col, row)` reading order.
    pub fn ordered_range(&self) -> Option<((u16, u16), (u16, u16))> {
        let a = self.anchor?;
        let b = self.head?;
        if a == b {
            return None;
        }
        if (a.1, a.0) <= (b.1, b.0) {
            Some((a, b))
        } else {
            Some((b, a))
        }
    }

    /// Overlay visual selection highlight onto the live Ratatui `Buffer` during drag.
    pub fn render_highlight(&self, buf: &mut Buffer, theme: &Theme) {
        let Some(((sx, sy), (ex, ey))) = self.ordered_range() else {
            return;
        };
        let area = buf.area;
        for row in sy..=ey {
            if row < area.y || row >= area.bottom() {
                continue;
            }
            let x_start = if row == sy { sx } else { area.x };
            let x_end = if row == ey {
                ex.min(area.right().saturating_sub(1))
            } else {
                area.right().saturating_sub(1)
            };
            for col in x_start..=x_end {
                if col >= area.x && col < area.right() {
                    if let Some(cell) = buf.cell_mut((col, row)) {
                        cell.set_style(Style::default().bg(theme.bg_visual).fg(theme.text_primary));
                    }
                }
            }
        }
    }

    /// Extract exact text across the selected cell range from the captured buffer.
    pub fn extract_text(&self) -> Option<String> {
        let buf = self.last_snapshot.as_ref()?;
        let ((sx, sy), (ex, ey)) = self.ordered_range()?;
        let area = buf.area;
        let mut lines = Vec::new();
        for row in sy..=ey {
            if row < area.y || row >= area.bottom() {
                continue;
            }
            let x_start = if row == sy { sx } else { area.x };
            let x_end = if row == ey {
                ex.min(area.right().saturating_sub(1))
            } else {
                area.right().saturating_sub(1)
            };
            let mut line = String::new();
            for col in x_start..=x_end {
                if col >= area.x && col < area.right() {
                    if let Some(cell) = buf.cell((col, row)) {
                        line.push_str(cell.symbol());
                    }
                }
            }
            lines.push(line.trim_end().to_string());
        }
        let joined = lines.join("\n").trim().to_string();
        if joined.is_empty() {
            None
        } else {
            Some(joined)
        }
    }

    /// Feed a `MouseEvent` into the drag selector.
    /// Returns `Some(copied_text)` the instant a drag finishes and text is copied to clipboard!
    pub fn handle_mouse(&mut self, mouse: MouseEvent) -> Option<String> {
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                self.anchor = Some((mouse.column, mouse.row));
                self.head = Some((mouse.column, mouse.row));
                self.active = true;
                None
            }
            MouseEventKind::Drag(MouseButton::Left) if self.active => {
                self.head = Some((mouse.column, mouse.row));
                None
            }
            MouseEventKind::Up(MouseButton::Left) if self.active => {
                self.head = Some((mouse.column, mouse.row));
                self.active = false;
                let copied = self.extract_text().inspect(|txt| {
                    let _ = copy_to_clipboard(txt);
                });
                self.anchor = None;
                self.head = None;
                copied
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::layout::Rect;

    #[test]
    fn drag_selection_extracts_multiline_text() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 30, 3));
        buf.set_string(0, 0, "isotope://abc.onion:7878", Style::default());
        buf.set_string(0, 1, "fingerprint: DEADBEEF", Style::default());

        let mut sel = DragSelection::default();
        sel.capture_buffer(&buf);
        sel.anchor = Some((0, 0));
        sel.head = Some((23, 0));
        assert_eq!(
            sel.extract_text().as_deref(),
            Some("isotope://abc.onion:7878")
        );
    }
}
