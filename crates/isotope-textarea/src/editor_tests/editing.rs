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

#[test]
fn grapheme_deletion_and_replacement_never_split_clusters() {
    let combining = "e\u{301}";
    let zwj = "👩🏽\u{200d}💻";
    let flag = "🇺🇸";
    let text = format!("{combining}{zwj}{flag}");
    let mut buffer = EditBuffer::from_parts(text.as_str(), combining.len() + zwj.len());

    let _ = buffer.apply(EditCommand::DeleteGraphemeBackward);
    let expected = format!("{combining}{flag}");
    assert_eq!(buffer.text(), expected.as_str());
    assert_eq!(buffer.cursor_byte(), combining.len());

    let _ = buffer.apply(EditCommand::DeleteGraphemeForward);
    assert_eq!(buffer.text(), combining);
    assert_eq!(buffer.cursor_byte(), combining.len());

    let text = format!("a{zwj}b");
    let mut buffer = EditBuffer::from_parts(text.as_str(), text.len());
    let outcome = buffer.replace_byte_range(2..(1 + zwj.len() - 1), "X");
    assert_eq!(buffer.text(), "aXb");
    assert_eq!(buffer.cursor_byte(), 3);
    assert_eq!(
        outcome,
        EditOutcome::TextAndCursor(delta(1..(1 + zwj.len()), 1..2))
    );

    let mut combining_insert = EditBuffer::from_text("e");
    let _ = combining_insert.insert_str("\u{301}");
    assert_eq!(combining_insert.text(), combining);
    let _ = combining_insert.apply(EditCommand::DeleteGraphemeBackward);
    assert_eq!(combining_insert.text(), "");

    let base = "👩🏽";
    let laptop = "💻";
    let text = format!("{base}{laptop}");
    let mut zwj_insert = EditBuffer::from_parts(text, base.len());
    let _ = zwj_insert.insert_str("\u{200d}");
    assert_eq!(zwj_insert.text(), zwj);
    assert_eq!(zwj_insert.cursor_byte(), zwj.len());
}

