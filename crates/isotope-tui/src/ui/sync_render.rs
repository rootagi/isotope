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

