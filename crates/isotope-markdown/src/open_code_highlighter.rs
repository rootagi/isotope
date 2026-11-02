//! Streaming-render syntect caches for fenced code blocks in the unfrozen tail.
//! Two complementary strategies sit behind one entry point ([`OpenCodeHighlighter::highlight_block`]):
//!
//! - **Still-open trailing block** (closing ``` not arrived): persists syntect's *resumable* per-line state across `rerender_tail` calls.
//!   [`ParseState`] and [`HighlightState`] carry over, so each committed line is highlighted exactly once.
//!   Without it, every push re-ran syntect over the whole growing block: O(N²) over the stream (~35 ms/push near the end of a ~1000-line block).
//! - **Closed blocks trapped in the tail** (e.g. inside an open list, which can never checkpoint): memoizes the batch highlight.
//!   The memo is keyed on `(fence_info, body)`, so syntect runs once per distinct fence body instead of once per streamed chunk.
//!   A re-run cost ~50 to 100 ms; one recorded UI freeze hit 4.5 s.
//!
//! Both paths are byte-identical to a one-shot batch render.
//! Invalidation is wholesale: the streaming renderer drops this struct on any theme/style/width reset.
//!
//! # Invariants relied upon (open-block path)
//!
//! - **Append-only:** while a block is open the source only grows by appending.
//!   Because nothing freezes, the block's start offset within the tail is stable.
//!   Both are guarded defensively here; on any mismatch the persisted state is discarded and rebuilt from scratch.
//! - **One `Event::Text` per pass:** `TextMergeWithOffset` coalesces the block body into a single `Event::Text`.
//!   So this is invoked once per block per render pass and only needs to persist *across* passes.

use std::collections::HashMap;

use syntect::highlighting::{
    HighlightIterator, HighlightState, Highlighter, Style as SyntectStyle,
};
use syntect::parsing::{ParseState, ScopeStack};
use syntect::util::LinesWithEndings;

use crate::syntax::{Syntect, syntax_highlight_raw};

/// Per-line highlight output: styled `(style, text)` segments for one line.
type HlLine = Vec<(SyntectStyle, String)>;

/// Byte budget for memoized closed-fence bodies; cleared wholesale on overflow.
/// Sized in body bytes (not entries) because pulldown can split a list-indented fence into per-line `Event::Text` fragments.
/// If live bodies ever exceed the budget the memo degrades to recomputing each pass, never to unbounded memory or wrong output.
const CLOSED_MEMO_CAP_BYTES: usize = 256 * 1024;

/// Streaming syntect caches for fenced code blocks in the unfrozen tail (see module docs).
/// Holds incremental state for the single still-open trailing block, plus a memo for closed blocks the tail re-parses every pass.
/// Owns all the low-level syntect state so the parser/renderer don't have to.
pub(crate) struct OpenCodeHighlighter {
    /// Language/info token of the block currently cached.
    /// A change means a different syntax (and colors), so the cache must be rebuilt.
    fence_info: String,
    /// Block start offset within the tail.
    /// A change means we are looking at a different block, so the cache must be rebuilt.
    start_in_tail: usize,
    /// Bytes highlighted up to and including the last committed `\n`.
    committed_len: usize,
    /// Highlighted, newline-terminated lines (one entry per committed line).
    committed_lines: Vec<HlLine>,
    /// syntect parse state AFTER the last committed (newline-terminated) line.
    parse_state: ParseState,
    /// syntect highlight state AFTER the last committed line.
    highlight_state: HighlightState,
    /// Memo for **closed** fences still in the unfrozen tail (`fence_info -> body -> highlighted lines`).
    /// Nested maps keep the hot lookup allocation-free.
    /// Invalidation is inherited from `self` (the streaming renderer drops this struct on any theme/style/width reset).
    closed_memo: HashMap<String, HashMap<String, Vec<HlLine>>>,
    /// Total body bytes currently memoized, for the `CLOSED_MEMO_CAP_BYTES` budget check.
    closed_memo_bytes: usize,
}

