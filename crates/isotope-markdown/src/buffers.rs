//! Reusable buffers and internal data types used by `MarkdownHighlighter` during markdown parsing and rendering.

use std::ops::Range;

use anstyle::Style as AnsiStyle;
use ratatui::text::{Line, Span};
use syntect::highlighting::Style as SyntectStyle;

/// A range of text with optional styling.
#[derive(Debug, Clone)]
pub struct Highlight {
    pub style: Option<AnsiStyle>,
    pub range: Range<usize>,
}

