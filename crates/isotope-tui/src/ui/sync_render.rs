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

