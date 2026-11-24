//! Animated Braille ISOTOPE orbital logo with diagonal sheen & Hero Welcome Card.
//!
//! Adapted from `xai-org/grok-build` (`xai-grok-pager/src/views/welcome/logo.rs` and
//! `hero_box.rs`, Copyright 2023-2026 SpaceXAI, Apache-2.0) and modified for ISOTOPE.

use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Flex, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Paragraph, Widget};
use std::sync::OnceLock;
use std::time::Instant;
use unicode_width::UnicodeWidthStr;

use crate::ui::color::blend_color;
use crate::ui::glyphs;
use crate::ui::theme::Theme;

pub const LOGO_FULL: &str = include_str!("../assets/logo_full.txt");
pub const LOGO_COMPACT: &str = include_str!("../assets/logo_compact.txt");

pub const SHIMMER_FPS: f32 = 12.0;

fn anim_phase_secs() -> f32 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f32()
}

pub fn shimmer_frame() -> u64 {
    if glyphs::is_legacy_windows_console() {
        return 0;
    }
    (anim_phase_secs() * SHIMMER_FPS) as u64
}

/// Diagonal raised-cosine sheen + gentle breathing pulse in `[0.0, 1.0]`.
pub fn shine_opacity(diag: f32, secs: f32) -> f32 {
    const BAND: f32 = 0.38;
    const CYCLE: f32 = 4.0;
    const SWEEP_FRAC: f32 = 0.34;
    const SHINE: f32 = 0.42;
    const PULSE: f32 = 0.08;
    const PULSE_SECS: f32 = 5.0;

    let p = (secs % CYCLE) / CYCLE;
    let q = (p / SWEEP_FRAC).min(1.0);
    let band_pos = -BAND + q * (1.0 + 2.0 * BAND);
    let pulse = PULSE * (0.5 - 0.5 * (std::f32::consts::TAU * secs / PULSE_SECS).cos());

    let d = (diag - band_pos).abs();
    let shine = if d < BAND {
        0.5 * (1.0 + (std::f32::consts::PI * d / BAND).cos())
    } else {
        0.0
    };
    (pulse + SHINE * shine).clamp(0.0, 1.0)
}

