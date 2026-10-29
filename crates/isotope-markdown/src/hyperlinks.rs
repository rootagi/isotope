//! Project parser-emitted `LinkTarget`s onto rendered display cells.
//!
//! Three coordinate systems are in play:
//!
//! 1. **Source bytes**: offsets into the raw markdown the parser saw. `LinkTarget::source_range` lives here.
//! 2. **Transformed bytes**: what `apply_transforms` produces for a *chunk* of source bytes between two render events.
//!    In pretty mode the transforms strip `[` and rewrite `](` as ` (`, so transformed bytes do not line up with source bytes.
//! 3. **Display cells**: `(line_index, display_column)`, what `HyperlinkTarget` exposes for the OSC 8 layer to consume.
//!
//! A chunk's transformed string is split on `\n` into *segments*; one segment becomes one rendered line.
//! A link spanning multiple segments (a wrapped or autolink-bracketed link) produces one `HyperlinkTarget` per segment, all sharing the same `id`.

use crate::buffers::{
    LinkTarget, Transform, ceil_char_boundary, floor_char_boundary, unicode_display_width,
};
use crate::output::HyperlinkTarget;

/// One link's projection onto the current chunk's transformed string.
/// Returned by `chunk_link_offsets`; bounds are in coordinate system #2 (transformed bytes within the chunk).
/// `emit_segment_hyperlinks` later maps them onto display cells.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ChunkLinkRange {
    /// Start byte (inclusive) within the chunk's transformed string.
    pub(crate) xform_start: usize,
    /// End byte (exclusive) within the chunk's transformed string.
    pub(crate) xform_end: usize,
    /// Index into the `link_targets` slice the caller passed in.
    pub(crate) link_idx: usize,
}

