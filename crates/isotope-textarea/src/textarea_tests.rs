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

#[test]
fn restore_element_returns_id_over_existing_text() {
    let mut textarea = ta_with("see [Image #1] now");
    textarea.clear_history();

    let id = textarea
        .restore_element(4..14, ElementKind(3), None)
        .unwrap_or_else(|| panic!("expected a registered element"));

    assert_eq!(textarea.text(), "see [Image #1] now");
    let elem = textarea
        .elements()
        .first()
        .unwrap_or_else(|| panic!("expected an element"));
    assert_eq!(
        (elem.id, elem.range.clone(), elem.kind),
        (id, 4..14, ElementKind(3))
    );
    assert!(
        !textarea.can_undo(),
        "restore_element must not record an undo step"
    );
}

#[test]
fn restore_element_rejects_overlapping_range() {
    let mut textarea = ta_with("[Image #1] tail");
    textarea
        .restore_element(0..10, ElementKind(3), None)
        .unwrap_or_else(|| panic!("first registration must succeed"));

    assert_eq!(textarea.restore_element(5..12, ElementKind(3), None), None);
    assert_eq!(textarea.restore_element(0..10, ElementKind(1), None), None);
    assert_eq!(textarea.restore_element(0..100, ElementKind(3), None), None);
    assert_eq!(textarea.elements().len(), 1);
}

#[test]
fn restore_element_accepts_adjacent_range() {
    let mut textarea = ta_with("[Image #1][Image #2]");
    textarea
        .restore_element(0..10, ElementKind(3), None)
        .unwrap_or_else(|| panic!("first registration must succeed"));

    assert!(
        textarea
            .restore_element(10..20, ElementKind(3), None)
            .is_some()
    );
    let ranges: Vec<_> = textarea
        .elements()
        .iter()
        .map(|element| element.range.clone())
        .collect();
    assert_eq!(ranges, vec![0..10, 10..20]);
}

#[test]
fn set_text_restores_zero_length_element_metadata_through_history() {
    let mut textarea = TextArea::new();
    let id = textarea.insert_element("", ElementKind(7), None);
    textarea.clear_history();

    textarea.set_text("");
    assert!(textarea.elements().is_empty());
    assert!(textarea.undo());
    assert_eq!(textarea.text(), "");
    assert_eq!(textarea.elements().len(), 1);
    assert_eq!(
        textarea
            .elements()
            .first()
            .unwrap_or_else(|| panic!("expected an element"))
            .id,
        id
    );
    assert_eq!(
        textarea
            .elements()
            .first()
            .unwrap_or_else(|| panic!("expected an element"))
            .range,
        0..0
    );
    assert!(textarea.redo());
    assert!(textarea.elements().is_empty());
}

#[test]
fn rejected_adapter_plan_has_no_side_effects() {
    let mut textarea = TextArea::new();
    let id = textarea.insert_element("TOKEN", ElementKind(1), None);
    textarea.set_selection(0, 5);
    textarea.kill_buffer = "sentinel".to_owned();
    textarea.preferred_col = Some(3);
    textarea.scroll_override = Some(2);
    let _ = textarea.desired_height(20);
    textarea.clear_history();
    let plan = textarea.plan_edit_replacement(0..5, "X");
    let _ = textarea.text.set_cursor_byte(0);

    let result = textarea.try_apply_edit_plan(plan, Some(MutationKind::Replace));
    assert_eq!(result, Err(ApplyEditPlanError::StalePlan));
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
    assert_eq!(textarea.selection_range(), Some(0..5));
    assert_eq!(textarea.kill_buffer, "sentinel");
    assert_eq!(textarea.preferred_col, Some(3));
    assert_eq!(textarea.scroll_override, Some(2));
    assert!(textarea.wrap_cache.borrow().is_some());
    assert!(!textarea.can_undo());
}

#[test]
fn handled_boundary_navigation_clears_vertical_affinity() {
    let mut textarea = ta_with("ab\nwxyz");
    textarea.set_cursor(0);
    textarea.preferred_col = Some(3);
    textarea.scroll_override = Some(2);

    textarea.move_cursor_left();
    assert_eq!(textarea.cursor(), 0);
    assert_eq!(textarea.preferred_col, None);
    assert_eq!(textarea.scroll_override, None);

    textarea.move_cursor_down();
    assert_eq!(textarea.cursor(), 3);
}

#[test]
fn insert_str_at_inside_element_clamps_to_an_atomic_boundary() {
    let mut textarea = TextArea::new();
    textarea.insert_str("a");
    textarea.insert_element("TOKEN", ElementKind(1), None);
    textarea.insert_str("b");
    textarea.clear_history();

    textarea.insert_str_at(3, "X");
    assert_eq!(textarea.text(), "aXTOKENb");
    assert_eq!(textarea.cursor(), 8);
    assert_eq!(
        textarea
            .elements()
            .first()
            .unwrap_or_else(|| panic!("expected an element"))
            .range,
        2..7
    );
    assert!(textarea.undo());
    assert_eq!(textarea.text(), "aTOKENb");
    assert_eq!(
        textarea
            .elements()
            .first()
            .unwrap_or_else(|| panic!("expected an element"))
            .range,
        1..6
    );
}

#[test]
fn canonical_adapter_keeps_elements_atomic_for_motion_and_deletion() {
    let mut backward = TextArea::new();
    backward.insert_str("a");
    let id = backward.insert_element("TOKEN", ElementKind(1), None);
    backward.insert_str("b");
    let range = backward
        .elements()
        .first()
        .unwrap_or_else(|| panic!("expected an element"))
        .range
        .clone();
    backward.set_cursor(range.end);
    backward.move_cursor_left();
    assert_eq!(backward.cursor(), range.start);
    backward.move_cursor_right();
    assert_eq!(backward.cursor(), range.end);
    backward.delete_backward(1);
    assert_eq!(backward.text(), "ab");
    assert!(backward.elements().iter().all(|element| element.id != id));

    let mut forward = TextArea::new();
    forward.insert_str("a");
    forward.insert_element("TOKEN", ElementKind(1), None);
    forward.insert_str("b");
    let range = forward
        .elements()
        .first()
        .unwrap_or_else(|| panic!("expected an element"))
        .range
        .clone();
    forward.set_cursor(range.start);
    forward.delete_forward(1);
    assert_eq!(forward.text(), "ab");
    assert!(forward.elements().is_empty());
}

#[test]
fn canonical_adapter_ignores_element_newlines_and_restores_kills() {
    let mut textarea = TextArea::new();
    textarea.insert_str("a");
    textarea.insert_element("X\nY", ElementKind(1), None);
    textarea.insert_str("b\nc");
    textarea.clear_history();

    textarea.set_cursor(0);
    textarea.move_cursor_to_end_of_line(true);
    assert_eq!(textarea.cursor(), 5);
    textarea.set_cursor(0);
    textarea.kill_to_end_of_line();
    assert_eq!(textarea.text(), "\nc");
    assert_eq!(textarea.kill_buffer, "aX\nYb");

    assert!(textarea.undo());
    assert_eq!(textarea.text(), "aX\nYb\nc");
    assert_eq!(textarea.elements().len(), 1);
    assert!(textarea.redo());
    assert_eq!(textarea.text(), "\nc");
    assert!(textarea.elements().is_empty());
}

