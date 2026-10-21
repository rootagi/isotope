// Derived from ratatui's Terminal implementation (MIT / Apache-2.0 dual license).
// Upstream: https://github.com/ratatui/ratatui — Copyright (c) The Ratatui Developers.
// Modified for inline viewport support. See ../NOTICE and repository THIRD-PARTY-NOTICES.
//
#![allow(clippy::collapsible_if)]

use std::io::{self, Write};
use std::sync::Arc;

use ratatui::{
    CompletedFrame, Frame, TerminalOptions, Viewport,
    backend::{Backend, ClearType},
    buffer::{Buffer, Cell},
    layout::{Position, Rect, Size},
    style::{Color, Modifier},
};
use unicode_width::UnicodeWidthStr as _;

/// A hyperlink region on a single screen row, in absolute viewport coordinates. Handed to [`Terminal::set_frame_links`]
/// each frame. The terminal folds these into a per-cell link layer that participates in the frame diff, so OSC 8
/// sequences are emitted (and cleared) by the same machinery that draws cells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkSpan {
    pub row: u16,
    pub col_start: u16,
    pub col_end: u16,
    pub url: Arc<str>,
    /// Source grouping key (markdown / overlay id), not the emitted OSC 8 `id=`.
    pub id: Option<u32>,
}

/// How the host terminal treats rows already on screen when its width shrinks.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum WidthShrink {
    /// Rows are cut at the new width and the cursor keeps its row.
    #[default]
    Truncates,
    /// Rows wider than the new width re-wrap onto extra rows. The cursor moves down with its cell.
    Rewraps,
}

/// Resolved hyperlink target stored in a frame's link table; `link_ids` entries
/// are 1-based indices into the matching `link_tables` vector.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct LinkRef {
    url: Arc<str>,
    /// Reminted OSC 8 `id=`, not [`LinkSpan::id`].
    id: Option<u32>,
}

struct LastNamedOsc8 {
    /// `None` groups consecutive unnamed same-URL wrap fragments.
    source_id: Option<u32>,
    url: Arc<str>,
    osc8_id: u32,
}

/// Resolve a per-cell link id (`0` = none) to its [`LinkRef`].
fn resolve_link<'a>(ids: &[u32], table: &'a [LinkRef], i: usize) -> Option<&'a LinkRef> {
    match ids.get(i).copied().unwrap_or(0) {
        0 => None,
        id => table.get((id - 1) as usize),
    }
}

/// Emit an OSC 8 hyperlink open sequence. Control characters are stripped from `url` to prevent premature sequence
/// termination or escape injection. ST would also be valid but is less widely supported.
fn write_osc8_open<W: Write>(w: &mut W, url: &str, id: Option<u32>) -> io::Result<()> {
    let sanitized: std::borrow::Cow<str> = if url.chars().any(|c| c.is_control()) {
        std::borrow::Cow::Owned(url.chars().filter(|c| !c.is_control()).collect())
    } else {
        std::borrow::Cow::Borrowed(url)
    };
    match id {
        Some(id) => write!(w, "\x1b]8;id={id};{sanitized}\x07"),
        None => write!(w, "\x1b]8;;{sanitized}\x07"),
    }
}

/// Emit an OSC 8 hyperlink close sequence.
fn write_osc8_close<W: Write>(w: &mut W) -> io::Result<()> {
    w.write_all(b"\x1b]8;;\x07")
}

/// Markdown ids restart per document; OSC 8 `id=` is terminal-global. Full-screen apps must set `id=` so wrap fragments
/// group as one hyperlink (Windows Terminal hover / Ctrl+click). Consecutive spans that share a source id and URL reuse
/// the reminted id; unnamed consecutive same-URL spans (soft-wrap of a scanned URL) do too.
fn next_osc8_id(
    span: &LinkSpan,
    last_named: &mut Option<LastNamedOsc8>,
    next: &mut u32,
) -> Option<u32> {
    if let Some(last) = last_named.as_ref()
        && last.source_id == span.id
        && last.url.as_ref() == span.url.as_ref()
    {
        return Some(last.osc8_id);
    }
    *next = next.saturating_add(1);
    *last_named = Some(LastNamedOsc8 {
        source_id: span.id,
        url: Arc::clone(&span.url),
        osc8_id: *next,
    });
    Some(*next)
}

#[derive(Debug, Hash)]
pub struct OurFrame<'a> {
    /// Where should the cursor be after drawing this frame? If `None`, the cursor is hidden and its position is controlled by
    /// the backend. If `Some((x, y))`, the cursor is shown and placed at `(x, y)` after the call to `Terminal::draw()`.
    pub(crate) cursor_position: Option<Position>,

    /// The area of the viewport
    pub(crate) viewport_area: Rect,

    /// The buffer that is used to draw the current frame
    pub(crate) buffer: &'a mut Buffer,

    /// The frame count indicating the sequence number of this frame.
    pub(crate) count: usize,
}

impl<'a> From<OurFrame<'a>> for Frame<'a> {
    fn from(value: OurFrame<'a>) -> Self {
        assert_eq!(
            std::mem::size_of::<Frame>(),
            std::mem::size_of::<OurFrame>()
        );
        unsafe { std::mem::transmute(value) }
    }
}

impl<'a> From<Frame<'a>> for OurFrame<'a> {
    fn from(value: Frame<'a>) -> Self {
        assert_eq!(
            std::mem::size_of::<Frame>(),
            std::mem::size_of::<OurFrame>()
        );
        unsafe { std::mem::transmute(value) }
    }
}

/// See the [`backend`] module for more information. At the end of each draw pass, the two buffers are compared, and only
/// the changes between these buffers are written to the terminal, avoiding any redundant operations. After flushing these
/// changes, the buffers are swapped to prepare for the next draw cycle. Fixed viewports are not resized automatically.
#[derive(Debug, Default, Clone, Eq, PartialEq, Hash)]
pub struct Terminal<B>
where
    B: Backend,
{
    /// The backend used to interface with the terminal
    backend: B,
    /// Holds the results of the current and previous draw calls. The two are compared at the end
    /// of each draw pass to output the necessary updates to the terminal
    buffers: [Buffer; 2],
    /// Index of the current buffer in the previous array
    current: usize,
    /// Whether the cursor is currently hidden
    hidden_cursor: bool,
    /// Viewport
    viewport: Viewport,
    /// Area of the viewport
    viewport_area: Rect,
    /// Last known area of the terminal. Used to detect if the internal buffers have to be resized.
    last_known_area: Rect,
    /// Last known position of the cursor. Used to find the new area when the viewport is inlined
    /// and the terminal resized.
    last_known_cursor_pos: Position,
    /// Decides where an inline resize finds the previous viewport top relative to the cursor.
    width_shrink: WidthShrink,
    /// Number of frames rendered up until current time.
    frame_count: usize,
    /// Per-cell hyperlink id layer (`0` = no link), one per entry in `buffers`
    /// and indexed identically (row-major over `viewport_area`). Populated by
    /// [`Terminal::set_frame_links`] and diffed in [`Terminal::flush_with_links`].
    link_ids: [Vec<u32>; 2],
    /// Per-frame hyperlink table; a `link_ids` value of `n` refers to entry
    /// `n - 1` of the matching table.
    link_tables: [Vec<LinkRef>; 2],
}

impl<B> Drop for Terminal<B>
where
    B: Backend,
{
    fn drop(&mut self) {
        // Attempt to restore the cursor state
        if self.hidden_cursor {
            let _ = self.show_cursor();
        }
    }
}

fn front_back<T>(pair: &[T; 2], current: usize) -> (&T, &T) {
    let [a, b] = pair;
    if current == 0 { (a, b) } else { (b, a) }
}

fn front_back_mut<T>(pair: &mut [T; 2], current: usize) -> (&mut T, &mut T) {
    let [a, b] = pair;
    if current == 0 { (a, b) } else { (b, a) }
}

#[cfg(not(feature = "scrolling-regions"))]
fn next_row_has_glyphs(rows: &[(String, bool, bool)], i: usize) -> bool {
    rows.get(i + 1).is_some_and(|(ansi, _, _)| !ansi.is_empty())
}

/// Xenl is pending only after a full-width wrap; a short joiner is a hard `\r\n`.
#[cfg(not(feature = "scrolling-regions"))]
fn xenl_pending(rows: &[(String, bool, bool)], i: usize) -> bool {
    rows.get(i)
        .is_some_and(|(_, fills_width, wraps)| *wraps && *fills_width)
        && next_row_has_glyphs(rows, i)
}

/// The chunk's last row wraps onto `next` in the full list (chunk-local xenl cannot see it).
#[cfg(not(feature = "scrolling-regions"))]
fn chunk_continues_xenl(
    chunk: &[(String, bool, bool)],
    next: Option<&(String, bool, bool)>,
) -> bool {
    chunk
        .last()
        .is_some_and(|(_, fills_width, wraps)| *wraps && *fills_width)
        && next.is_some_and(|(ansi, _, _)| !ansi.is_empty())
}

/// Do not end a mid-chunk on a xenl-pending wrap when `max_n` can absorb the
/// continuation. A wrap chain ≥ `max_n` still ends pending; [`write_semantic_rows`]
/// consumes xenl at the chunk end so the next CUP cannot insert a hard break.
/// Scroll-to-fill in [`Terminal::insert_before_rows_no_scrolling_regions`] must
/// still keep that consume off the last screen line.
#[cfg(not(feature = "scrolling-regions"))]
fn mid_chunk_end(row_idx: usize, rows: &[(String, bool, bool)], max_n: usize) -> usize {
    if max_n == 0 || row_idx >= rows.len() {
        return row_idx;
    }
    let pending = |end: usize| end.checked_sub(1).is_some_and(|i| xenl_pending(rows, i));
    let mut end = row_idx.saturating_add(max_n).min(rows.len());
    while end > row_idx + 1 && end < rows.len() && pending(end) {
        end -= 1;
    }
    if end < rows.len() && pending(end) && end - row_idx < max_n {
        end += 1;
        while end < rows.len() && end - row_idx < max_n && pending(end) {
            end += 1;
        }
    }
    // max_n cannot absorb the continuation. One fewer painted row; scroll math
    // still has to reserve the consume line or fill pins it on last_screen.
    if end < rows.len() && pending(end) && end > row_idx + 1 && end - row_idx >= max_n {
        end -= 1;
    }
    end
}

