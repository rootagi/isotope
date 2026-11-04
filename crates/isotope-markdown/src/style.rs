//! Markdown styling types.
//!
//! This module provides the `MarkdownStyle` struct which defines colors and effects for all markdown elements.

use anstyle::{Effects, Style};

use crate::colors::adapt_style;

/// Table border characters for rendering tables in pretty mode.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TableBorders {
    chars: [char; 11],
}

