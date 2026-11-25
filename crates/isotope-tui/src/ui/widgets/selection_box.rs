// Adapted from grok-build (https://github.com/xai-org/grok-build) under Apache-2.0.
// Modifications: dashed-border SelectionBox with clickable [y Copy] [r Reply] [p Pin] [o Inspect]
// action pills and full-screen message/code inspection overlay for ISOTOPE v6.1.

//! Interactive Message `SelectionBox` and Full-Screen Inspect Preview Overlay.

use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Widget, Wrap};
use unicode_width::UnicodeWidthStr;

use crate::ui::theme::Theme;
use crate::ui::widgets::modal_window::{render_modal_window, ModalHitAreas};

/// Exact screen hitboxes for the clickable inline action pills on a selected message.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SelectionPillHits {
    pub copy_pill: Option<Rect>,
    pub reply_pill: Option<Rect>,
    pub pin_pill: Option<Rect>,
    pub inspect_pill: Option<Rect>,
    pub accept_pill: Option<Rect>,
    pub edit_pill: Option<Rect>,
    pub delete_pill: Option<Rect>,
}

