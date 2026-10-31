//! Streaming normalization of LaTeX math delimiters into the canonical `$...$` / `$$...$$` forms that `pulldown-cmark`'s math extension understands.
//!
//! Models overwhelmingly emit the backslash delimiter forms (`\(...\)`, `\[...\]`) and sometimes `\begin{equation}...\end{equation}`.
//! `pulldown-cmark` only recognizes the `$` forms, so historically the backslash forms were handled by bespoke post-parse source scanners.
//! Those scanners were disabled inside table cells (a bug).
//! This pass instead rewrites every delimiter form into the canonical `$`/`$$` form *before* parsing.
//! The `Event::InlineMath`/`Event::DisplayMath` handlers already convert math in both prose and table cells, so everything is handled uniformly.
//!
//! # Transform set (applied only outside code, respecting escapes)
//!
//! | Input | Output |
//! |-------|--------|
//! | `\( … \)` | `$…$` (whitespace just inside the delimiters trimmed) |
//! | `\)` (unmatched) | `$` |
//! | `\[ … \]` / `$$ … $$` / `\begin{equation} … \end{equation}` | `$$…$$`, interior newlines joined |
//! | `\[` / `\]` (unmatched) | `$$` |
//! | `\begin{equation[*]}` / `\end{equation[*]}` (unmatched) | `$$` |
//!
//! Inline `\( … \)` is converted span-at-once: the matching unescaped `\)` is located; the ASCII whitespace just inside the delimiters is trimmed.
//! The trim matters because pulldown-cmark's dollar-math flanking rule rejects `$ … $` and would leave a padded span as raw text.
//! Interior newlines join to spaces (TeX treats them as spaces) so a span wrapped across source lines cannot be re-parsed as block structure.
//!
//! # Display spans are joined onto one line
//!
//! Every display-math opener (`\[`, `\begin{equation[*]}`, or a bare `$$`) is resolved span-at-once.
//! The matching close is `\]`, `\end{equation[*]}`, or `$$`, whichever comes first.
//! The span is emitted as `$$…$$` with each interior line trimmed and joined by a single space.
//! CommonMark gives *block* constructs priority over inline math.
//! So a multi-line `$$…$$` with an interior line that looks like a block start would be split into blocks and never reach the math parser.
//! A block start is a setext underline of `=`/`-`, a `#` heading, or a `-` list item.
//! TeX treats interior newlines as spaces, so joining preserves the rendering.
//! `\\` row separators are untouched and still produce multi-line output downstream.
//!
//! The close-scan is bounded: it gives up (emitting the opener alone, exactly the old behavior) past [`MAX_MATH_SOURCE_LEN`] look-ahead.
//! It also gives up at a blank line (a paragraph break: two stray `$$` in prose must not fuse across paragraphs).
//! And it gives up at a line starting with `>`: blockquoted math carries `>` markers that must not become span content.
//! Pulldown already handles the quoted multi-line span after marker stripping.
//!
//! Bare single `$` is left untouched (so the pass is **idempotent**).
//! Escaped openers (`\\(`, `\\[`, `\$`) are left literal via backslash-pair consumption, matching the old scanner's even/odd parity rule.
//! Content inside inline code spans and fenced code blocks is left verbatim, so LaTeX-in-backticks stays raw as before.
//! Inner LaTeX environments such as `\begin{aligned}` / `\begin{pmatrix}` are *not* touched.
//! They live inside the `$$...$$` span and are rendered by the LaTeX-to-Unicode converter.
//!
//! # Streaming
//!
//! [`LatexDelimiterNormalizer`] is fed chunks in order and is **chunk-split invariant**.
//! The same total text produces the same output no matter where the chunk boundaries fall.
//! It holds back only a bounded ambiguous suffix until the next chunk, and flushes that suffix on [`finish`](LatexDelimiterNormalizer::finish).
//! The suffix is a trailing `\`/`\begin{…` partial, a backtick/tilde run whose length isn't yet known, or an inline `\(` whose `\)` has not arrived.
//! The hold-back is bounded by the math size cap, so an open that never closes cannot stall the stream.
//!
//! # Known divergences from CommonMark (bounded, documented)
//!
//! - 4-space *indented* code blocks are not treated as code, so math inside them converts. Rare in model output.
//! - Inline code spans are treated as single-line: an unterminated `` ` `` reverts to normal at the newline.
//!   This only changes behavior next to a stray, unmatched backtick.
//!
//! Streaming-vs-one-shot equivalence is pinned by an exhaustive byte-split test.

use crate::latex::MAX_MATH_SOURCE_LEN;

const ENV_BEGIN: &str = "\\begin{equation}";
const ENV_BEGIN_STARRED: &str = "\\begin{equation*}";
const ENV_END: &str = "\\end{equation}";
const ENV_END_STARRED: &str = "\\end{equation*}";

/// Longest environment token we special-case (`\begin{equation*}`, 17 bytes).
/// Bounds how many trailing bytes a `push` may hold back for a `\begin`/`\end`.
const ENV_TOKENS: [&str; 4] = [ENV_BEGIN, ENV_BEGIN_STARRED, ENV_END, ENV_END_STARRED];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Normal,
    /// Inside an inline code span opened by a run of `run` backticks.
    InlineCode {
        run: usize,
    },
    /// Inside a fenced code block opened by `len` copies of `ch` (`` ` `` or `~`).
    Fenced {
        ch: u8,
        len: usize,
    },
}

/// Streaming, code-aware, escape-aware LaTeX delimiter normalizer.
/// Feed chunks via [`push`](Self::push) and call [`finish`](Self::finish) at end of stream.
/// For a complete string in hand, use [`normalize_latex_delimiters`].
#[derive(Debug, Clone)]
pub struct LatexDelimiterNormalizer {
    state: State,
    /// True when the next byte begins a new line (start of input counts).
    at_line_start: bool,
    /// Raw bytes held back from a previous `push` because they may be the prefix of a construct that needs more input to classify.
    pending: String,
}

impl Default for LatexDelimiterNormalizer {
    fn default() -> Self {
        Self::new()
    }
}

