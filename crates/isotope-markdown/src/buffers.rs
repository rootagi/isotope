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

/// Syntax-highlighted code block replacement.
///
/// The raw spans render to either ANSI strings or ratatui Lines on demand.
#[derive(Debug, Clone)]
pub struct Replace {
    /// Raw highlighted spans; each inner Vec is one line of the code block.
    pub highlighted: Vec<Vec<(SyntectStyle, String)>>,
    /// Source byte range this replaces.
    pub range: Range<usize>,
}

/// Internal representation of a hyperlink target discovered during parsing.
/// Populated in the `Tag::Link` / `Tag::Image` arm of `MarkdownParser::on_start`.
/// Consumed during rendering to produce public `HyperlinkTarget`s in the output.
#[derive(Debug, Clone)]
pub struct LinkTarget {
    /// Source byte range of the *link text* (not the full `[text](url)` span).
    pub source_range: Range<usize>,
    /// Destination URL.
    pub url: String,
    /// Monotonically increasing identifier assigned during parsing.
    pub id: u32,
}

