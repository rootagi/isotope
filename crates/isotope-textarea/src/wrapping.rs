use ratatui::text::Line;
use ratatui::text::Span;
use std::ops::Range;
use textwrap::Options;
use textwrap::wrap_algorithms::Penalties;

use crate::render::line_utils::push_owned_lines;

pub(crate) fn wrap_ranges<'a, O>(text: &str, width_or_options: O) -> Vec<Range<usize>>
where
    O: Into<Options<'a>>,
{
    let opts = width_or_options.into();
    let mut lines: Vec<Range<usize>> = Vec::new();
    let text_start = text.as_ptr() as usize;
    let text_end = text_start + text.len();
    for line in textwrap::wrap(text, opts).iter() {
        match line {
            std::borrow::Cow::Borrowed(slice) => {
                let slice_addr = slice.as_ptr() as usize;
                // Skip slices whose pointers don't lie within `text`. This guards against empty Cow::Borrowed("") slices from textwrap
                // that reference static memory instead of the input buffer (e.g. at zero or degenerate widths).
                if slice_addr < text_start || slice_addr > text_end {
                    continue;
                }
                let start = slice_addr - text_start;
                let end = start + slice.len();
                let trailing_spaces = text
                    .get(end..)
                    .unwrap_or("")
                    .chars()
                    .take_while(|c| *c == ' ')
                    .count();
                lines.push(start..end + trailing_spaces);
            }
            std::borrow::Cow::Owned(_) => panic!("wrap_ranges: unexpected owned string"),
        }
    }
    lines
}

/// Like `wrap_ranges` but returns ranges without trailing whitespace and
/// without the sentinel extra byte. Suitable for general wrapping where
/// trailing spaces should not be preserved.
pub(crate) fn wrap_ranges_trim<'a, O>(text: &str, width_or_options: O) -> Vec<Range<usize>>
where
    O: Into<Options<'a>>,
{
    let opts = width_or_options.into();
    let mut lines: Vec<Range<usize>> = Vec::new();
    let text_start = text.as_ptr() as usize;
    let text_end = text_start + text.len();
    for line in textwrap::wrap(text, opts).iter() {
        match line {
            std::borrow::Cow::Borrowed(slice) => {
                let slice_addr = slice.as_ptr() as usize;
                if slice_addr < text_start || slice_addr > text_end {
                    continue;
                }
                let start = slice_addr - text_start;
                let end = start + slice.len();
                lines.push(start..end);
            }
            std::borrow::Cow::Owned(_) => panic!("wrap_ranges_trim: unexpected owned string"),
        }
    }
    lines
}

