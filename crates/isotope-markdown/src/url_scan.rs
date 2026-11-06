//! Plain-URL detection over rendered display ratatui Lines.

use std::ops::Range;

use linkify::{LinkFinder, LinkKind};
use ratatui::text::Line;

use crate::buffers::unicode_display_width;
use crate::output::HyperlinkTarget;

