use unicode_segmentation::UnicodeSegmentation as _;

use super::super::*;
use super::{delta, is_extended_grapheme_boundary};

#[test]
fn edit_outcome_is_closed_over_cursor_and_text_changes() {
    let mut buffer = EditBuffer::new();
    assert_eq!(
        buffer.apply(EditCommand::MoveGraphemeLeft),
        EditOutcome::Unchanged
    );

    assert_eq!(
        buffer.apply(EditCommand::Insert('é')),
        EditOutcome::TextAndCursor(delta(0..0, 0.."é".len()))
    );
    assert_eq!(buffer.text(), "é");
    assert_eq!(buffer.cursor_byte(), "é".len());

    assert_eq!(
        buffer.apply(EditCommand::MoveGraphemeLeft),
        EditOutcome::CursorOnly
    );
    assert_eq!(buffer.cursor_byte(), 0);

    assert_eq!(
        buffer.apply(EditCommand::DeleteGraphemeForward),
        EditOutcome::TextOnly(delta(0.."é".len(), 0..0))
    );
    assert_eq!(buffer.text(), "");
}

#[test]
fn grapheme_motion_treats_combining_zwj_flags_and_cjk_atomically() {
    let graphemes = ["e\u{301}", "👩🏽\u{200d}💻", "🇺🇸", "界"];
    let text = graphemes.concat();
    let mut boundaries = vec![0];
    for grapheme in graphemes {
        boundaries.push(boundaries.last().copied().unwrap_or(0) + grapheme.len());
    }

    let mut buffer = EditBuffer::from_parts(text, usize::MAX);
    for expected in boundaries.iter().rev().skip(1) {
        let _ = buffer.apply(EditCommand::MoveGraphemeLeft);
        assert_eq!(buffer.cursor_byte(), *expected);
    }
    for expected in boundaries.iter().skip(1) {
        let _ = buffer.apply(EditCommand::MoveGraphemeRight);
        assert_eq!(buffer.cursor_byte(), *expected);
    }
}

