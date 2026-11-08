use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::super::*;

fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, modifiers)
}

#[test]
fn ctrl_w_uses_whitespace_delimited_word_deletion() {
    let command = classify_key_event(&key(KeyCode::Char('w'), KeyModifiers::CONTROL))
        .expect("Ctrl+W must classify");
    assert_eq!(
        command,
        EditCommand::DeleteWordBackward(WordStyle::WhitespaceDelimited)
    );

    let mut buffer = EditBuffer::from_text("git commit -m hello-world");
    let _ = buffer.apply(command);
    assert_eq!(buffer.text(), "git commit -m ");

    let mut small = EditBuffer::from_text("git commit -m hello-world");
    let _ = small.apply(EditCommand::DeleteWordBackward(WordStyle::Small));
    assert_eq!(small.text(), "git commit -m hello-");
}

#[test]
fn common_editing_keys_classify_to_semantic_commands() {
    let cases = [
        (
            key(KeyCode::Char('a'), KeyModifiers::NONE),
            EditCommand::Insert('a'),
        ),
        (
            key(KeyCode::Char('a'), KeyModifiers::SHIFT),
            EditCommand::Insert('A'),
        ),
        (
            key(KeyCode::Left, KeyModifiers::NONE),
            EditCommand::MoveGraphemeLeft,
        ),
        (
            key(KeyCode::Right, KeyModifiers::NONE),
            EditCommand::MoveGraphemeRight,
        ),
        (
            key(KeyCode::Left, KeyModifiers::ALT),
            EditCommand::MoveWordLeft(WordStyle::Small),
        ),
        (
            key(KeyCode::Left, KeyModifiers::CONTROL),
            EditCommand::MoveWordLeft(WordStyle::Small),
        ),
        (
            key(KeyCode::Right, KeyModifiers::ALT),
            EditCommand::MoveWordRight(WordStyle::Small),
        ),
        (
            key(KeyCode::Right, KeyModifiers::CONTROL),
            EditCommand::MoveWordRight(WordStyle::Small),
        ),
        (
            key(KeyCode::Char('a'), KeyModifiers::CONTROL),
            EditCommand::MoveLogicalLineStart,
        ),
        (
            key(KeyCode::Char('e'), KeyModifiers::CONTROL),
            EditCommand::MoveLogicalLineEnd,
        ),
        (
            key(KeyCode::Char('u'), KeyModifiers::CONTROL),
            EditCommand::DeleteToLineStart,
        ),
        (
            key(KeyCode::Char('k'), KeyModifiers::CONTROL),
            EditCommand::DeleteToLineEnd,
        ),
        (
            key(KeyCode::Char('b'), KeyModifiers::CONTROL),
            EditCommand::MoveGraphemeLeft,
        ),
        (
            key(KeyCode::Char('f'), KeyModifiers::CONTROL),
            EditCommand::MoveGraphemeRight,
        ),
        (
            key(KeyCode::Char('d'), KeyModifiers::CONTROL),
            EditCommand::DeleteGraphemeForward,
        ),
        (
            key(KeyCode::Char('h'), KeyModifiers::CONTROL),
            EditCommand::DeleteGraphemeBackward,
        ),
        (
            key(KeyCode::Char('b'), KeyModifiers::ALT),
            EditCommand::MoveWordLeft(WordStyle::Small),
        ),
        (
            key(KeyCode::Char('f'), KeyModifiers::ALT),
            EditCommand::MoveWordRight(WordStyle::Small),
        ),
        (
            key(KeyCode::Char('d'), KeyModifiers::ALT),
            EditCommand::DeleteWordForward(WordStyle::Small),
        ),
        (
            key(KeyCode::Char('d'), KeyModifiers::SUPER),
            EditCommand::DeleteWordForward(WordStyle::Small),
        ),
        (
            key(KeyCode::Char('\u{0002}'), KeyModifiers::NONE),
            EditCommand::MoveGraphemeLeft,
        ),
        (
            key(KeyCode::Char('\u{0006}'), KeyModifiers::NONE),
            EditCommand::MoveGraphemeRight,
        ),
    ];

    for (event, expected) in cases {
        assert_eq!(classify_key_event(&event), Some(expected), "{event:?}");
    }
}

