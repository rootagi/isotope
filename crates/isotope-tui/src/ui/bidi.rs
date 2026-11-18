// Adapted from grok-build (https://github.com/xai-org/grok-build) under Apache-2.0.
// Modifications: lightweight Unicode BiDi visual-order formatter for ISOTOPE chat messages.

//! Unicode Bidirectional (BiDi) visual reordering helper for mixed LTR/RTL chat text.

use unicode_bidi::BidiInfo;
use unicode_bidi_mirroring::get_mirrored;

/// Reorder a single logical line into visual display order if it contains RTL characters.
/// Fast-paths pure-ASCII / LTR text with zero extra allocations.
pub fn reorder_visual_line(line: &str) -> String {
    if line.is_ascii() {
        return line.to_string();
    }
    let bidi = BidiInfo::new(line, None);
    if !bidi.has_rtl() {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len());
    for para in &bidi.paragraphs {
        let range = para.range.clone();
        let (levels, runs) = bidi.visual_runs(para, range);
        for run in runs {
            let level = levels[run.start];
            let slice = &line[run];
            if level.is_rtl() {
                for ch in slice.chars().rev() {
                    out.push(get_mirrored(ch).unwrap_or(ch));
                }
            } else {
                out.push_str(slice);
            }
        }
    }
    out
}

