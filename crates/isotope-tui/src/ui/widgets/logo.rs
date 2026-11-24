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

pub fn render_shimmer_art(area: Rect, buf: &mut Buffer, _theme: &Theme, art: &str, base: Color, hilite: Color) {
    if area.width == 0 || area.height == 0 || glyphs::is_legacy_windows_console() {
        return;
    }
    let lines: Vec<&str> = art.lines().filter(|l| !l.is_empty()).collect();
    let rows = lines.len().max(1) as f32;
    let cols = lines
        .iter()
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(1)
        .max(1) as f32;
    let secs = anim_phase_secs();

    let logo_lines: Vec<Line> = lines
        .iter()
        .enumerate()
        .map(|(row, line)| {
            let mut spans: Vec<Span> = Vec::new();
            let mut run = String::new();
            let mut run_color: Option<Color> = None;
            for (col, ch) in line.chars().enumerate() {
                let diag = (col as f32 + (rows - 1.0 - row as f32)) / (cols + rows);
                let color = blend_color(base, hilite, shine_opacity(diag, secs)).unwrap_or(hilite);
                if run_color != Some(color) {
                    if let Some(prev) = run_color {
                        spans.push(Span::styled(
                            std::mem::take(&mut run),
                            Style::default().fg(prev),
                        ));
                    }
                    run_color = Some(color);
                }
                run.push(ch);
            }
            if let Some(prev) = run_color {
                spans.push(Span::styled(run, Style::default().fg(prev)));
            }
            Line::from(spans).alignment(Alignment::Center)
        })
        .collect();

    Paragraph::new(logo_lines).render(area, buf);
}

pub fn render_compact_logo(area: Rect, buf: &mut Buffer, theme: &Theme) {
    render_shimmer_art(area, buf, theme, LOGO_COMPACT, theme.gray, theme.accent_self);
}

pub fn render_full_logo(area: Rect, buf: &mut Buffer, theme: &Theme) {
    render_logo_adaptive(area, buf, theme, theme.bg_base, crate::ui::terminal::GraphicsMode::Auto);
}

/// Render the Big ISOTOPE Logo using razor-sharp supersampled `2×4` HD Braille
/// rasterized directly from `logo.png` (4× the resolution of half-blocks) with smooth
/// diagonal metallic sheen, or half-block mode when explicitly selected.
pub fn render_logo_adaptive(
    area: Rect,
    buf: &mut Buffer,
    theme: &Theme,
    surface_bg: Color,
    mode: crate::ui::terminal::GraphicsMode,
) {
    if area.width < 4 || area.height < 2 {
        return;
    }
    if mode == crate::ui::terminal::GraphicsMode::HalfBlock {
        if let Some(img) = crate::ui::graphics::logo_image() {
            if let Some(hb) =
                crate::ui::graphics::HalfBlockImage::from_dynamic_image(img, area.width, area.height)
            {
                let phase = (anim_phase_secs() % 4.0) / 4.0;
                hb.render_tinted_logo(area, buf, theme, surface_bg, phase);
                return;
            }
        }
    }
    // Default (Auto / Braille / Kitty): razor-sharp 2×4 HD Braille from `logo.png`!
    if let Some(br) = crate::ui::graphics::cached_hd_braille_logo(area.width, area.height) {
        br.render_shimmer(area, buf, theme, anim_phase_secs());
        return;
    }
    render_shimmer_art(area, buf, theme, LOGO_FULL, theme.gray, theme.text_primary);
}

pub fn art_dimensions(art: &str) -> (u16, u16) {
    let lines: Vec<&str> = art.lines().filter(|l| !l.is_empty()).collect();
    let h = lines.len() as u16;
    let w = lines.iter().map(|l| l.width()).max().unwrap_or(0) as u16;
    (w, h)
}

