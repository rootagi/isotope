use super::*;
// crossterm types are intentionally not imported here to avoid unused warnings

fn ta_with(text: &str) -> TextArea {
    let mut t = TextArea::new();
    t.insert_str(text);
    t
}

#[test]
fn canonical_adapter_matches_standalone_edit_buffer() {
    let cases = [
        (
            "hello-world",
            "hello-world".len(),
            EditCommand::MoveWordLeft(WordStyle::Small),
        ),
        (
            "hello-world",
            0,
            EditCommand::MoveWordRight(WordStyle::Small),
        ),
        (
            "foo bar",
            "foo bar".len(),
            EditCommand::DeleteWordBackward(WordStyle::Small),
        ),
        (
            "foo bar",
            0,
            EditCommand::DeleteWordForward(WordStyle::Small),
        ),
        ("one\ntwo", 4, EditCommand::MoveLogicalLineStart),
        ("one\ntwo", 3, EditCommand::MoveLogicalLineEnd),
        ("abc", 2, EditCommand::DeleteGraphemeBackward),
        ("abc", 1, EditCommand::DeleteGraphemeForward),
    ];

    for (text, cursor, command) in cases {
        let mut textarea = TextArea::new();
        textarea.set_text(text);
        textarea.clear_history();
        textarea.set_cursor(cursor);
        let mut buffer = EditBuffer::from_parts(text, cursor);

        textarea.apply_classified_command(command);
        let _ = buffer.apply(command);

        assert_eq!(textarea.text(), buffer.text());
        assert_eq!(textarea.cursor(), buffer.cursor_byte());
    }
}

#[test]
fn canonical_adapter_updates_selection_from_applied_delta() {
    let mut textarea = ta_with("abcdef");
    textarea.set_selection(4, 6);
    textarea.replace_range(0..2, "X");
    assert_eq!(textarea.text(), "Xcdef");
    assert_eq!(textarea.selection_range(), Some(3..5));
}

#[test]
fn canonical_adapter_applies_same_byte_metadata_edits_with_history() {
    let mut textarea = TextArea::new();
    let id = textarea.insert_element("TOKEN", ElementKind(1), None);
    textarea.set_selection(0, 5);
    textarea.clear_history();

    textarea.replace_range(0..5, "TOKEN");
    assert_eq!(textarea.text(), "TOKEN");
    assert!(textarea.elements().is_empty());
    assert!(textarea.selection.is_none());
    assert!(textarea.can_undo());

    assert!(textarea.undo());
    assert_eq!(textarea.text(), "TOKEN");
    assert_eq!(textarea.elements().len(), 1);
    assert_eq!(
        textarea
            .elements()
            .first()
            .unwrap_or_else(|| panic!("expected an element"))
            .id,
        id
    );
    assert!(textarea.redo());
    assert_eq!(textarea.text(), "TOKEN");
    assert!(textarea.elements().is_empty());
}

#[test]
fn replace_element_forces_cursor_end_and_restores_metadata() {
    let mut before = ta_with("left TOKEN right");
    before.clear_history();
    before.set_cursor(0);
    let id = before.replace_range_with_element(5..10, "NODE", ElementKind(1), None);
    let end = 5 + "NODE".len();
    assert_eq!(before.cursor(), end);
    assert_eq!(
        before
            .elements()
            .first()
            .unwrap_or_else(|| panic!("expected an element"))
            .id,
        id
    );

    assert!(before.undo());
    assert_eq!(before.text(), "left TOKEN right");
    assert!(before.elements().is_empty());
    assert_eq!(before.cursor(), 0);
    assert!(before.redo());
    assert_eq!(before.text(), "left NODE right");
    assert_eq!(
        before
            .elements()
            .first()
            .unwrap_or_else(|| panic!("expected an element"))
            .id,
        id
    );
    assert_eq!(before.cursor(), end);

    let mut after = ta_with("left TOKEN right");
    after.clear_history();
    after.set_cursor(after.text().len());
    after.replace_range_with_element(5..10, "NODE", ElementKind(1), None);
    assert_eq!(after.cursor(), end);
}

#[test]
fn empty_set_text_invalidates_redo_and_is_undoable() {
    let mut textarea = TextArea::new();
    textarea.insert_str("x");
    assert!(textarea.undo());
    assert!(textarea.can_redo());

    textarea.set_text("");
    assert!(!textarea.can_redo());
    assert!(textarea.can_undo());
    assert_eq!(textarea.cursor(), 0);
}

#[test]
fn set_text_preserves_cursor_clamped_across_grow_and_shrink() {
    let mut grow = ta_with("abcd");
    grow.set_cursor(2);
    grow.set_text("abcdefgh");
    assert_eq!(grow.cursor(), 2);

    let mut shrink = ta_with("abcdefgh");
    shrink.set_cursor(6);
    shrink.set_text("abc");
    assert_eq!(shrink.cursor(), 3);
}

#[test]
fn restore_elements_skips_out_of_bounds_ranges() {
    let mut textarea = ta_with("short");
    textarea.restore_elements([(0..5, ElementKind(1), None), (0..6, ElementKind(1), None)]);

    let ranges: Vec<_> = textarea
        .elements()
        .iter()
        .map(|element| element.range.clone())
        .collect();
    assert_eq!(ranges, vec![0..5]);
}

