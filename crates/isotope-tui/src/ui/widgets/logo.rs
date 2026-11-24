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

