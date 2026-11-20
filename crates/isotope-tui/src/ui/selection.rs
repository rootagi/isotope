//! Instant Drag-to-Select Copy engine for all ISOTOPE v6.0 TUI screens.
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

