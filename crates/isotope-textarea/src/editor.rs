use std::ops::{Deref, Range};
use std::sync::Arc;

use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation as _};
use unicode_width::UnicodeWidthStr as _;

#[path = "editor_keys.rs"]
mod keys;

pub use keys::classify_key_event;
pub(crate) use keys::resolve_movement;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordStyle {
    Small,
    WhitespaceDelimited,
}

