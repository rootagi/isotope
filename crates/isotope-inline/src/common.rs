use std::io::{self, Write};

use crossterm::{
    QueueableCommand as _,
    terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate},
};
use ratatui::{
    layout::{Rect, Size},
    prelude::Backend,
};

use crate::Terminal;

/// Trait for terminal operations needed by emit_to_scrollback and other functions.
pub trait TerminalLike {
    /// The writer type that will be used for output
    type Writer: Write;

    /// Get the terminal size
    fn size(&self) -> io::Result<Size>;

    /// Get the current viewport area
    fn viewport_area(&self) -> Rect;

    /// Clear the terminal
    fn clear(&mut self) -> io::Result<()>;

    /// Reset the back buffer without clearing the screen
    fn reset_back_buffer(&mut self);

    /// Set the viewport area
    fn set_viewport_area(&mut self, area: Rect);

    /// Get a mutable reference to the writer
    fn writer_mut(&mut self) -> &mut Self::Writer;
}

// Implementation for our Terminal with any Backend that implements Write
impl<B: Backend + Write> TerminalLike for Terminal<B> {
    type Writer = B;

    fn size(&self) -> io::Result<Size> {
        self.backend().size()
    }

    fn viewport_area(&self) -> Rect {
        self.viewport_area()
    }

    fn clear(&mut self) -> io::Result<()> {
        self.clear()
    }

    fn reset_back_buffer(&mut self) {
        self.reset_back_buffer()
    }

    fn set_viewport_area(&mut self, area: Rect) {
        self.set_viewport_area(area)
    }

    fn writer_mut(&mut self) -> &mut Self::Writer {
        self.backend_mut()
    }
}

