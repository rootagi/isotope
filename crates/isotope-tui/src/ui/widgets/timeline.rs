// Adapted from grok-build (https://github.com/xai-org/grok-build) under Apache-2.0.
// Modifications: vertical message timeline tick rail marking pinned, /anon, and file events.

//! Vertical right-edge Timeline Navigation Rail (`━━` active, `──` inactive, `▴`/`▾` chevrons).

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};

use crate::ui::theme::Theme;

