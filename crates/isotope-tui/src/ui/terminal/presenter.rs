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

