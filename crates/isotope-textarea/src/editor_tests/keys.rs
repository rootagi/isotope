use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::super::*;

fn key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, modifiers)
}

