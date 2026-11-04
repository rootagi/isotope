//! Streaming/incremental markdown renderer.
//!
//! Provides `StreamingMarkdownRenderer`, which renders markdown that arrives in chunks (e.g., from an LLM streaming response).
//!
//! # How It Works
//!
//! Instead of re-rendering the entire document on each chunk, it:
//! 1. Accumulates incoming chunks into an internal buffer
//! 2. Detects "checkpoints", stable block boundaries where output won't change
//! 3. Freezes rendered output up to the last checkpoint
//! 4. Only re-renders the "tail" after the checkpoint
//!
//! This reduces complexity from O(N²) to approximately O(N) for streaming.
//!
//! # Example
//!
//! ```ignore
//! let mut renderer = StreamingMarkdownRenderer::new(style, true);
//!
//! // As tokens arrive from LLM:
//! for token in stream {
//!     renderer.push_and_render(&token, Some(&syntect));
//!     let view = renderer.view();
//!     display(view.lines);
//! }
//! ```

#[cfg(test)]
use crate::HyperlinkTarget;
use crate::open_code_highlighter::OpenCodeHighlighter;
#[cfg(test)]
use crate::render_markdown_ratatui_full;
use crate::{
    LatexDelimiterNormalizer, MarkdownBuffers, MarkdownRenderOutput, MarkdownRenderView,
    MarkdownStyle, Syntect, render_markdown_ratatui_with_link_id,
};

/// Tracks the frozen state for truncation.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct FrozenState {
    /// Number of frozen lines (= number of frozen line_source_map entries).
    pub(crate) lines_len: usize,
    /// Number of frozen source bytes.
    pub(crate) source_bytes: usize,
    /// Next link ID, advanced ONLY when a checkpoint advances the frozen boundary (i.e. when frozen lines and their hyperlinks become permanent).
    /// IDs assigned to url_scan hits in the unfrozen tail are regenerated on every `rerender_tail` call.
    /// They only become stable once the line they live on becomes frozen.
    pub(crate) next_link_id: u32,
}

/// Count trailing blank lines in text.
/// A trailing blank line is a line containing only whitespace followed by end-of-text, or consecutive newlines at the end.
/// "\n\n" at the end = 1 blank line (one full blank line between blocks); "\n\n\n" at the end = 2 blank lines; "text\n" at the end = 0 (just a line ending, no blank line).
#[cfg(test)]
fn count_trailing_blank_lines(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }

    let bytes = text.as_bytes();
    let mut count = 0;
    let mut pos = bytes.len();

    // Work backwards through the text
    while pos > 0 {
        pos -= 1;

        match bytes.get(pos).copied() {
            Some(b'\n') => {
                // Found a newline: check if the line before it is blank
                // Scan backwards to find start of this line
                let line_end = pos;
                let mut line_start = pos;
                while line_start > 0 && bytes.get(line_start - 1) != Some(&b'\n') {
                    line_start -= 1;
                }

                // Check if the line is blank (only whitespace)
                let Some(line_content) = bytes.get(line_start..line_end) else {
                    break;
                };
                let is_blank = line_content.iter().all(|&b| b == b' ' || b == b'\t');

                if is_blank {
                    count += 1;
                    pos = line_start;
                } else {
                    // Found a non-blank line, stop counting
                    break;
                }
            }
            Some(b' ' | b'\t') => {
                // Trailing whitespace, continue scanning
            }
            Some(_) | None => {
                // Non-whitespace character, or past the buffer: stop
                break;
            }
        }
    }

    count
}

/// Incremental markdown renderer that efficiently handles streaming input.
///
/// Maintains frozen (stable) content and only re-renders the unfrozen tail, reducing render time for long streaming content.
pub struct StreamingMarkdownRenderer {
    /// Accumulated source text (all chunks concatenated).
    source: String,

    /// Single output buffer: frozen content at start, tail appended after.
    output: MarkdownRenderOutput,

    /// Frozen state: where to truncate before re-rendering tail.
    pub(crate) frozen: FrozenState,

    /// Reusable buffers for highlighting and rendering (avoids allocation per render).
    buffers: MarkdownBuffers,

    /// Rendering style.
    style: MarkdownStyle,

    /// Whether to use pretty mode (hide markdown syntax).
    pretty: bool,

    /// Maximum width for rendered tables (in display columns).
    max_table_width: Option<usize>,

    /// Whether CommonMark soft breaks collapse to a space (default `true`).
    /// Set `false` for source-faithful rendering (plan preview).
    collapse_soft_breaks: bool,

    /// Incremental highlighter for the trailing still-open fenced code block.
    /// Cleared (so it rebuilds) on any state reset that would change output: theme/style, pretty mode, table width, soft-break mode, or `clear()`.
    open_code: Option<OpenCodeHighlighter>,

    /// Streaming LaTeX delimiter normalizer.
    /// Rewrites `\(…\)` / `\[…\]` / `\begin{equation}` into the canonical `$` / `$$` forms before text is appended to `source`.
    /// Held-back ambiguous bytes (a partial delimiter at a chunk boundary) are flushed by `finish()`.
    normalizer: LatexDelimiterNormalizer,
}

impl std::fmt::Debug for StreamingMarkdownRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamingMarkdownRenderer")
            .field("source_len", &self.source.len())
            .field("frozen_lines", &self.frozen.lines_len)
            .field("frozen_bytes", &self.frozen.source_bytes)
            .field("output_lines", &self.output.lines.len())
            .field("pretty", &self.pretty)
            .finish()
    }
}

impl Clone for StreamingMarkdownRenderer {
    fn clone(&self) -> Self {
        // Create a fresh renderer and push all source text
        // This recreates the frozen state correctly.
        // We must propagate `max_table_width` BEFORE pushing/rendering so the clone produces identical output to the original
        let mut new = Self::new(self.style, self.pretty);
        new.set_max_table_width(self.max_table_width);
        new.set_collapse_soft_breaks(self.collapse_soft_breaks);
        // `self.source` is already normalized, so append it verbatim rather than re-running the normalizer
        // A re-run could hold back a trailing ambiguous suffix and make the clone's source diverge
        // Copy the normalizer state separately so any held-back bytes survive the clone
        new.push_normalized(&self.source);
        new.render(None);
        new.normalizer = self.normalizer.clone();
        new
    }
}

