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

