// Adapted from grok-build (https://github.com/xai-org/grok-build) under Apache-2.0.
// Modifications: built dedicated off-thread TermWriter + Presenter with zero-write empty-diff
// discard and live FrameTelemetry for ISOTOPE's `/debug fps` HUD.

//! Off-thread PTY writer (`TermWriter`) and backpressure-aware `Presenter`
//! with synchronized output (`CSI ?2026 h/l`), empty-diff discard, and frame telemetry.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::sync::mpsc::{self, SyncSender, TrySendError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

const BSU: &[u8] = b"\x1b[?2026h";
const ESU: &[u8] = b"\x1b[?2026l";

/// Rolling render performance metrics displayed in the `/debug fps` HUD.
#[derive(Debug, Clone)]
pub struct FrameTelemetry {
    pub last_frame_us: u64,
    pub avg_frame_us: u64,
    pub last_pty_bytes: usize,
    pub total_frames: u64,
    pub skipped_empty_frames: u64,
    pub dropped_backpressure_frames: u64,
    pub target_hz: u32,
    samples_us: VecDeque<u64>,
    last_draw_at: Option<Instant>,
    pub effective_fps: f32,
}

impl Default for FrameTelemetry {
    fn default() -> Self {
        Self::new(60)
    }
}

