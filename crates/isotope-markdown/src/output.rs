//! Render output types for markdown.

use std::ops::Range;

use ratatui::text::Line;

use crate::buffers::{CodeBlockMeta, TableCopyMeta};

/// A hyperlink target extracted from rendered markdown.
/// The shared `id` enables OSC 8 hover-grouping across wrapped lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HyperlinkTarget {
    /// Index of the rendered line this target appears on.
    pub line_index: usize,
    /// Column range (in display cells) of the link text on that line.
    pub column_range: Range<usize>,
    /// The destination URL.
    pub url: String,
    /// Stable identifier for grouping link fragments that belong to the same logical link (e.g., a link whose text wraps across lines).
    pub id: u32,
}

/// A fenced code block discovered while rendering markdown.
/// `pulldown-cmark` synthesizes a block end at end-of-input, so closure requires a closing fence after the body rather than the end event alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeBlockSpan {
    /// The fence info string, e.g. `"mermaid"` or `"rust"`.
    /// Empty for a fence opened with no info (just ` ``` `).
    /// Reported verbatim as `pulldown-cmark` yields it (the full info string, not just the first word).
    pub info: String,

    /// The fence body content: the clean, container-stripped code/diagram source.
    /// Prefer this over slicing [`source_byte_range`](Self::source_byte_range) for the logical body.
    pub body: String,

    /// Range of **pre-wrap** rendered body lines for this block, as indices into [`MarkdownRenderOutput::lines`] / [`MarkdownRenderView::lines`].
    /// Covers only the body, with the delimiter ` ``` ` lines excluded, so hiding those delimiters in pretty mode does not affect it.
    /// Empty (`start == end`) for a fence with an empty body.
    pub output_line_range: Range<usize>,

    /// Byte range of the fence body in the **raw** source text.
    /// For a fence nested in a blockquote or list, continuation lines may keep container markers/indentation (and `\r` for CRLF).
    /// Use [`body`](Self::body) for the clean content.
    pub source_byte_range: Range<usize>,
}

/// Output from rendering markdown to ratatui Lines.
///
/// Contains all the information needed to display rendered markdown and support copy operations back to source text.
#[derive(Debug, Clone, Default)]
pub struct MarkdownRenderOutput {
    /// Rendered lines ready for display.
    pub lines: Vec<Line<'static>>,

    /// Maps each rendered line index to its source line number.
    /// `line_source_map[rendered_line_idx]` is the source line number (0-indexed).
    pub line_source_map: Vec<usize>,

    /// Maps a cell range on a rendered line to a URL.
    /// Links that wrap across lines produce multiple entries with the same `id` and `url`.
    pub hyperlinks: Vec<HyperlinkTarget>,

    /// Fenced code blocks discovered during rendering, in document order.
    /// One entry per closed fenced block; see [`CodeBlockSpan`].
    pub code_blocks: Vec<CodeBlockSpan>,
    pub tables: Vec<TableCopyMeta>,
}

impl MarkdownRenderOutput {
    /// Create a new empty output.
    pub fn new() -> Self {
        Self::default()
    }

    /// Clear all content, keeping allocated capacity.
    pub fn clear(&mut self) {
        self.lines.clear();
        self.line_source_map.clear();
        self.hyperlinks.clear();
        self.code_blocks.clear();
        self.tables.clear();
    }

    /// Get a borrowed view of this output.
    pub fn as_view(&self) -> MarkdownRenderView<'_> {
        MarkdownRenderView {
            lines: &self.lines,
            line_source_map: &self.line_source_map,
            hyperlinks: &self.hyperlinks,
            code_blocks: &self.code_blocks,
            tables: &self.tables,
        }
    }
}

/// Borrowed view of rendered markdown output.
///
/// This is a zero-copy reference to rendered content, used by the streaming renderer to avoid cloning frozen content on every render.
#[derive(Debug, Clone, Copy)]
pub struct MarkdownRenderView<'a> {
    /// Rendered lines ready for display.
    pub lines: &'a [Line<'static>],

    /// Maps each rendered line index to its source line number.
    pub line_source_map: &'a [usize],

    /// Hyperlink targets extracted from the rendered markdown.
    pub hyperlinks: &'a [HyperlinkTarget],

    /// Fenced code blocks discovered during rendering, in document order.
    /// One entry per closed fenced block; see [`CodeBlockSpan`].
    pub code_blocks: &'a [CodeBlockSpan],
    pub tables: &'a [TableCopyMeta],
}

impl<'a> MarkdownRenderView<'a> {
    /// Get the number of lines.
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }
}

