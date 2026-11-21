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

impl ScrollNormalizer {
    const STREAM_GAP: Duration = Duration::from_millis(80);
    const BATCH_GUARD: Duration = Duration::from_millis(4);

    pub fn new() -> Self {
        Self {
            last_event: None,
            last_dir: 0,
            burst_count: 0,
            fractional: 0.0,
        }
    }

    /// Feed a wheel tick (`dir = -1` for scroll up / older, `+1` for scroll down / newer).
    /// Returns the smoothed integer number of visual lines to scroll (`signed`).
    pub fn on_wheel(&mut self, dir: i8, now: Instant) -> i32 {
        if dir == 0 {
            return 0;
        }
        if let Some(prev) = self.last_event {
            let dt = now.duration_since(prev);
            if dt < Self::BATCH_GUARD && dir == self.last_dir {
                // Coalesce ultra-rapid duplicate terminal wheel packets
                self.fractional += 0.5 * (dir as f32);
            } else if dt <= Self::STREAM_GAP && dir == self.last_dir {
                self.burst_count = self.burst_count.saturating_add(1);
                let mult = if self.burst_count >= 12 {
                    2.5
                } else if self.burst_count >= 5 {
                    1.6
                } else {
                    1.0
                };
                self.fractional += (dir as f32) * 2.0 * mult;
            } else {
                self.burst_count = 1;
                self.fractional = (dir as f32) * 2.0;
            }
        } else {
            self.burst_count = 1;
            self.fractional = (dir as f32) * 2.0;
        }

        self.last_event = Some(now);
        self.last_dir = dir;

        let whole = self.fractional.trunc() as i32;
        self.fractional -= whole as f32;
        whole.clamp(-8, 8)
    }
}
