//! Plain-URL detection over rendered display ratatui Lines.

use std::ops::Range;

use linkify::{LinkFinder, LinkKind};
use ratatui::text::Line;

use crate::buffers::unicode_display_width;
use crate::output::HyperlinkTarget;

/// Scan `lines` for plain URLs and return new `HyperlinkTarget` entries that don't overlap any existing target in `existing`.
///
/// `next_id` is the first id to assign; the returned `u32` is the post-scan counter, suitable for stuffing back into `FrozenState::next_link_id`.
pub(crate) fn detect_plain_urls(
    lines: &[Line<'_>],
    existing: &[HyperlinkTarget],
    next_id: u32,
) -> (Vec<HyperlinkTarget>, u32) {
    detect_plain_urls_with_offset(lines, 0, existing, next_id)
}

/// Like [`detect_plain_urls`] but scans `lines` whose first element represents document line `line_index_offset`.
/// Lines fully inside `0..line_index_offset` are assumed to be in `existing` already and are not re-scanned.
/// The dedup overlap check still works because emitted targets use document-absolute `line_index = line_index_offset + i`.
pub(crate) fn detect_plain_urls_with_offset(
    lines: &[Line<'_>],
    line_index_offset: usize,
    existing: &[HyperlinkTarget],
    next_id: u32,
) -> (Vec<HyperlinkTarget>, u32) {
    let mut result = Vec::new();
    let mut current_id = next_id;

    for (i, line) in lines.iter().enumerate() {
        let line_index = line_index_offset + i;
        // Scan the joined line so a URL split across style spans
        // (pretty-mode link coloring) is one target, not a truncated prefix.
        let line_text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();

        for_each_plain_link(&line_text, |range, url| {
            let col_start = unicode_display_width(line_text.get(..range.start).unwrap_or(""));
            let col_end =
                col_start + unicode_display_width(line_text.get(range.clone()).unwrap_or(""));

            // Dedup: skip if any existing or already-added target overlaps on the same line
            let overlaps = existing.iter().chain(result.iter()).any(|h| {
                h.line_index == line_index
                    && col_start < h.column_range.end
                    && h.column_range.start < col_end
            });

            if !overlaps {
                result.push(HyperlinkTarget {
                    line_index,
                    column_range: col_start..col_end,
                    url,
                    id: current_id,
                });
                current_id += 1;
            }
        });
    }

    (result, current_id)
}

