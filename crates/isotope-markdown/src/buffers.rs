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

/// Parse-time record of a closed fenced code block.
/// Only **closed** fences are recorded; an unterminated trailing fence yields no entry.
#[derive(Debug, Clone)]
pub struct CodeBlockMeta {
    /// Fence info string (e.g. `"mermaid"`), verbatim from pulldown-cmark.
    pub info: String,
    /// De-prefixed body content (container markers stripped, CRLF normalized): pulldown's merged body text, the clean code/diagram source.
    pub body: String,
    /// Source byte range of the fence body (delimiter lines excluded).
    pub body_source_range: Range<usize>,
}

