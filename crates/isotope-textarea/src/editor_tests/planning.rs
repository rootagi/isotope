use std::sync::Arc;

use super::super::*;
use super::delta;

#[test]
fn edit_plan_exposes_removed_text_before_apply_and_delta_matches() {
    let mut buffer = EditBuffer::from_text("say hello-world");
    let plan = buffer.plan_command(
        EditCommand::DeleteWordBackward(WordStyle::WhitespaceDelimited),
        &[],
    );
    let replaced = "say ".len()..buffer.text().len();
    assert_eq!(plan.replaced_byte_range(), replaced);
    assert_eq!(plan.replacement(), "");
    assert_eq!(plan.removed_text(), "hello-world");
    assert_eq!(plan.cursor_byte(), replaced.start);
    assert_eq!(plan.cursor_affinity(), PostEditCursorAffinity::Right);
    assert_eq!(buffer.text(), "say hello-world");

    let expected_delta = delta(replaced.clone(), replaced.start..replaced.start);
    let outcome = buffer.apply_plan(&plan);
    assert_eq!(outcome, Ok(EditOutcome::TextAndCursor(expected_delta)));
    assert_eq!(buffer.text(), "say ");
    assert_eq!(buffer.cursor_byte(), replaced.start);
    assert_eq!(buffer.apply_plan(&plan), Err(ApplyEditPlanError::StalePlan));
    assert_eq!(plan.into_removed_text(), "hello-world");
}

#[test]
fn stale_edit_plan_is_rejected_without_mutation() {
    let mut buffer = EditBuffer::from_text("abc");
    let plan = buffer.plan_command(EditCommand::DeleteGraphemeBackward, &[]);
    let _ = buffer.set_cursor_byte(0);
    assert_eq!(buffer.apply_plan(&plan), Err(ApplyEditPlanError::StalePlan));
    assert_eq!(buffer.text(), "abc");
    assert_eq!(buffer.cursor_byte(), 0);
}

