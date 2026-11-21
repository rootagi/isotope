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

impl FrameTelemetry {
    pub fn new(target_hz: u32) -> Self {
        Self {
            last_frame_us: 0,
            avg_frame_us: 0,
            last_pty_bytes: 0,
            total_frames: 0,
            skipped_empty_frames: 0,
            dropped_backpressure_frames: 0,
            target_hz: target_hz.clamp(30, 120),
            samples_us: VecDeque::with_capacity(60),
            last_draw_at: None,
            effective_fps: 0.0,
        }
    }

    pub fn record_frame(&mut self, duration: Duration, pty_bytes: usize, dropped: bool) {
        let us = duration.as_micros() as u64;
        self.last_frame_us = us;
        self.last_pty_bytes = pty_bytes;
        self.total_frames = self.total_frames.saturating_add(1);
        if pty_bytes == 0 {
            self.skipped_empty_frames = self.skipped_empty_frames.saturating_add(1);
        }
        if dropped {
            self.dropped_backpressure_frames = self.dropped_backpressure_frames.saturating_add(1);
        }

        if self.samples_us.len() >= 60 {
            self.samples_us.pop_front();
        }
        self.samples_us.push_back(us);
        let sum: u64 = self.samples_us.iter().sum();
        self.avg_frame_us = sum / self.samples_us.len().max(1) as u64;

        let now = Instant::now();
        if let Some(prev) = self.last_draw_at {
            let dt = now.saturating_duration_since(prev).as_secs_f32();
            if dt > 0.0005 {
                let inst_fps = (1.0 / dt).min(240.0);
                self.effective_fps = if self.effective_fps <= 0.1 {
                    inst_fps
                } else {
                    self.effective_fps * 0.85 + inst_fps * 0.15
                };
            }
        }
        self.last_draw_at = Some(now);
    }

    pub fn recent_ms_sparkline(&self) -> Vec<u64> {
        self.samples_us
            .iter()
            .map(|&us| (us / 100).max(1))
            .collect()
    }
}

/// Dedicated off-thread PTY writer so slow SSH/tmux pipes never stall the async runtime.
pub struct TermWriter {
    tx: Option<SyncSender<Vec<u8>>>,
    handle: Option<JoinHandle<()>>,
}

impl TermWriter {
    /// Spawn a background writer thread draining encoded ANSI frames onto stdout.
    pub fn spawn_stdout() -> Self {
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(3);
        let handle = thread::Builder::new()
            .name("isotope-pty-writer".into())
            .spawn(move || {
                let mut stdout = io::stdout();
                while let Ok(frame) = rx.recv() {
                    // Coalesce queued frames if writer fell behind to eliminate latency buildup.
                    let mut latest = frame;
                    while let Ok(newer) = rx.try_recv() {
                        latest = newer;
                    }
                    let _ = stdout.write_all(&latest);
                    let _ = stdout.flush();
                }
            })
            .ok();
        Self {
            tx: Some(tx),
            handle,
        }
    }

    /// Submit a complete synchronized frame buffer; returns `true` if dropped under backpressure.
    pub fn submit(&self, bytes: Vec<u8>) -> bool {
        if bytes.is_empty() {
            return false;
        }
        if let Some(tx) = &self.tx {
            match tx.try_send(bytes) {
                Ok(()) => false,
                Err(TrySendError::Full(_)) => true,
                Err(TrySendError::Disconnected(_)) => false,
            }
        } else {
            false
        }
    }

    /// Drain and shut down the writer thread cleanly before leaving alternate screen.
    pub fn shutdown(&mut self) {
        self.tx.take();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for TermWriter {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Buffered sink for `CrosstermBackend<FrameCapture>` that captures each frame's exact ANSI diff.
#[derive(Default)]
pub struct FrameCapture {
    pub buf: Vec<u8>,
}

impl Write for FrameCapture {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// High-frequency TUI presenter with zero-write empty-diff discard and synchronized updates.
pub struct Presenter {
    terminal: Terminal<CrosstermBackend<FrameCapture>>,
    writer: TermWriter,
    pub telemetry: FrameTelemetry,
}

impl Presenter {
    pub fn new(target_hz: u32) -> io::Result<Self> {
        let backend = CrosstermBackend::new(FrameCapture::default());
        let mut terminal = Terminal::new(backend)?;
        terminal.clear()?;
        // Discard clear capture into immediate write so screen starts crisp.
        let init_bytes = std::mem::take(&mut terminal.backend_mut().writer_mut().buf);
        let writer = TermWriter::spawn_stdout();
        let _ = writer.submit(init_bytes);
        Ok(Self {
            terminal,
            writer,
            telemetry: FrameTelemetry::new(target_hz),
        })
    }

    /// Force full repaint on next frame (e.g. after terminal resize or theme switch).
    pub fn invalidate(&mut self) -> io::Result<()> {
        self.terminal.clear()
    }

    /// Render a frame, discarding completely empty diffs (0 PTY bytes written when idle),
    /// otherwise wrapping the diff in `BSU`/`ESU` synchronized output and handing off to `TermWriter`.
    pub fn draw<F>(&mut self, render_fn: F) -> io::Result<()>
    where
        F: FnOnce(&mut ratatui::Frame<'_>),
    {
        let start = Instant::now();
        self.terminal.backend_mut().writer_mut().buf.clear();
        self.terminal.draw(render_fn)?;

        let diff_bytes = std::mem::take(&mut self.terminal.backend_mut().writer_mut().buf);
        if diff_bytes.is_empty() {
            // Zero-write empty-diff discard: preserves native terminal cursor blink!
            self.telemetry.record_frame(start.elapsed(), 0, false);
            return Ok(());
        }

        let mut packet = Vec::with_capacity(BSU.len() + diff_bytes.len() + ESU.len());
        packet.extend_from_slice(BSU);
        packet.extend_from_slice(&diff_bytes);
        packet.extend_from_slice(ESU);

        let len = packet.len();
        let dropped = self.writer.submit(packet);
        self.telemetry.record_frame(start.elapsed(), len, dropped);
        Ok(())
    }

    /// Cleanly flush and join the background writer thread.
    pub fn shutdown(&mut self) {
        self.writer.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn telemetry_tracks_empty_and_active_frames() {
        let mut t = FrameTelemetry::new(120);
        t.record_frame(Duration::from_micros(800), 0, false);
        t.record_frame(Duration::from_micros(1200), 512, false);
        assert_eq!(t.total_frames, 2);
        assert_eq!(t.skipped_empty_frames, 1);
        assert_eq!(t.last_pty_bytes, 512);
        assert_eq!(t.avg_frame_us, 1000);
        assert_eq!(t.target_hz, 120);
    }
}
