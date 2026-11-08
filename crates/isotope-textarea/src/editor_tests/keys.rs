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

