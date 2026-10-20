use std::io::{self, Write as _};

use crossterm::{cursor::MoveTo, queue, style::Print};
use ratatui::layout::Rect;

use crate::{common::TerminalLike, segment::split_into_line_segments};

/// When the terminal is resized, text reflow happens automatically *before* our application receives the resize signal
/// (SIGWINCH). This creates several problems: Unpredictable reflow: Different terminals handle text reflow differently,
/// making it nearly impossible to predict exactly where content will end up after resize.
pub fn resize_purge_rerender<T: TerminalLike>(terminal: &mut T, history: &str) -> io::Result<()> {
    let viewport = terminal.viewport_area();
    let size = terminal.size()?;

    // Clear current screen, clear scrollbackhistory and move the cursor to the top left corner
    // note: we could've also used RIS (\x1bc) hard reset, but it doesn't clear scrollback in iterm/terminal.app
    terminal.writer_mut().write_all(b"\x1b[2J\x1b[3J\x1b[H")?;
    terminal.writer_mut().flush()?;

    // Count newlines in history as a quick check for whether we have enough content
    // The +1 accounts for content on the first line (before any newlines)
    let num_newlines = 1 + history
        .as_bytes()
        .iter()
        .filter(|&&c| c == b'\n')
        .take(size.height.into()) // Only count up to screen height for efficiency
        .count() as u16;

    // Re-output the entire scrollback history
    queue!(terminal.writer_mut(), Print(history))?;

    // Add blank lines to reserve space for the viewport
    for _ in 0..viewport.height {
        queue!(terminal.writer_mut(), Print("\r\n"))?;
    }

    // Calculate where to position the viewport
    let viewport_y = if num_newlines + viewport.height >= size.height {
        // We have enough content to fill the screen, viewport goes at the bottom
        size.height.saturating_sub(viewport.height)
    } else {
        // Not enough content to fill the screen, need to calculate exact position
        // Use split_into_line_segments to account for line wrapping
        let segments = split_into_line_segments(history, size.width.into());
        let num_visible_lines = segments.len().min(u16::MAX as _) as u16;

        // Position viewport right after the content, but not beyond screen bottom
        num_visible_lines.min(size.height.saturating_sub(viewport.height))
    };

    // Flush all queued commands
    terminal.writer_mut().flush()?;

    // Resize and clear the viewport
    terminal.set_viewport_area(ratatui::layout::Rect {
        x: 0,
        y: viewport_y,
        width: size.width,
        height: viewport.height,
    });
    terminal.clear()?;

    Ok(())
}

