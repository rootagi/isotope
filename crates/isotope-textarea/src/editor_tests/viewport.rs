use rand::{Rng as _, SeedableRng as _};
use unicode_width::UnicodeWidthStr as _;

use super::super::*;
use super::is_extended_grapheme_boundary;

fn assert_viewport_invariants(
    buffer: &EditBuffer,
    viewport: &SingleLineViewport,
    display_width: usize,
) {
    let visible = buffer
        .text()
        .get(viewport.visible_byte_range.clone())
        .unwrap_or("");
    let prefix = buffer
        .text()
        .get(viewport.visible_byte_range.start..buffer.cursor_byte())
        .unwrap_or("");
    assert!(!visible.contains('\n'));
    assert!(!visible.contains('\r'));
    assert!(visible.width() <= display_width);
    assert_eq!(prefix.width(), viewport.cursor_display_column);
    if display_width == 0 {
        assert_eq!(viewport.cursor_display_column, 0);
    } else {
        assert!(viewport.cursor_display_column < display_width);
    }
}

