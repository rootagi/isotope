//! Source mapping for rendered markdown back to original source.
//!
//! Used for copy-paste operations: when the user selects rendered text, we can look up the corresponding original markdown source.

use std::ops::Range;

/// Maps rendered byte positions back to source byte positions.
///
/// The direction is from rendered (new) positions to source (old) positions.
#[derive(Debug, Clone, Default)]
pub struct SourceMap {
    /// Each segment is a (rendered_range, source_range) pair.
    segments: Vec<(Range<usize>, Range<usize>)>,
}

