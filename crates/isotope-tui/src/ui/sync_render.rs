//! Synchronized atomic frame rendering (DEC 2026), cursor blink preservation,
//! and smooth trackpad/mouse-wheel scroll normalization.
//!
//! Adapted from `xai-org/grok-build` (`xai-grok-pager-render/src/render/draw.rs` and
//! `xai-grok-pager-render/src/input/mouse.rs`, Copyright 2023-2026 SpaceXAI, Apache-2.0)
//! and modified for ISOTOPE.

use crossterm::{
    cursor,
    terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate},
    QueueableCommand,
};
use ratatui::{backend::CrosstermBackend, Frame, Terminal};
use std::io::Write;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// DEC 2026 synchronized output wraps every frame so cell diffs and cursor moves
/// present atomically with zero flicker. Disabled inside tmux because tmux repaints
/// the entire pane when an ESU block closes and already synchronizes its own output.
pub fn should_emit_synchronized_output() -> bool {
    static CACHE: OnceLock<bool> = OnceLock::new();
    *CACHE.get_or_init(|| std::env::var_os("TMUX").is_none())
}

#[derive(Default)]
pub struct CursorTracker {
    visible: bool,
    pos: Option<(u16, u16)>,
}

/// Draw one frame inside a synchronized update block (DEC 2026) with clean cursor tracking.
pub fn draw_synced<W, F>(
    terminal: &mut Terminal<CrosstermBackend<W>>,
    cursor_tracker: &mut CursorTracker,
    cursor_pos: Option<(u16, u16)>,
    render_fn: F,
) -> std::io::Result<()>
where
    W: Write,
    F: FnOnce(&mut Frame),
{
    let sync = should_emit_synchronized_output();
    if sync {
        let _ = terminal.backend_mut().queue(BeginSynchronizedUpdate);
    }

    terminal.draw(|f| {
        render_fn(f);
        if let Some((cx, cy)) = cursor_pos {
            f.set_cursor_position((cx, cy));
        }
    })?;

    // Track logical cursor state
    match cursor_pos {
        Some(pos) => {
            if !cursor_tracker.visible {
                let _ = terminal.backend_mut().queue(cursor::Show);
                cursor_tracker.visible = true;
            }
            cursor_tracker.pos = Some(pos);
        }
        None => {
            if cursor_tracker.visible {
                let _ = terminal.backend_mut().queue(cursor::Hide);
                cursor_tracker.visible = false;
            }
            cursor_tracker.pos = None;
        }
    }

    if sync {
        let _ = terminal.backend_mut().queue(EndSynchronizedUpdate);
    }
    terminal.backend_mut().flush()?;
    Ok(())
}

/// Smooth mouse-wheel / trackpad scroll normalizer.
///
/// Groups bursts of wheel events (within 80ms), filters <6ms duplicate terminal batches,
/// and applies gentle rolling velocity acceleration (`1.0x -> 1.6x -> 2.5x`) so both
/// discrete mouse wheels and high-frequency macOS/Linux trackpads feel buttery smooth.
#[derive(Debug, Clone)]
pub struct ScrollNormalizer {
    last_event: Option<Instant>,
    last_dir: i8,
    burst_count: u32,
    fractional: f32,
}

impl Default for ScrollNormalizer {
    fn default() -> Self {
        Self::new()
    }
}

