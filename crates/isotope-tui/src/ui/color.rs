//! RGB & 256-color blending, fading, receding, and modal backdrop dimming helpers.
//!
//! Adapted from `xai-org/grok-build` (`xai-grok-pager-render/src/render/color.rs`,
//! Copyright 2023-2026 SpaceXAI, Apache-2.0) and modified for ISOTOPE.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};
use ratatui::text::{Line, Span};

const CUBE_VALUES: [u8; 6] = [0, 95, 135, 175, 215, 255];

pub fn indexed_to_rgb(index: u8) -> (u8, u8, u8) {
    match index {
        0 => (0, 0, 0),
        1 => (128, 0, 0),
        2 => (0, 128, 0),
        3 => (128, 128, 0),
        4 => (0, 0, 128),
        5 => (128, 0, 128),
        6 => (0, 128, 128),
        7 => (192, 192, 192),
        8 => (128, 128, 128),
        9 => (255, 0, 0),
        10 => (0, 255, 0),
        11 => (255, 255, 0),
        12 => (0, 0, 255),
        13 => (255, 0, 255),
        14 => (0, 255, 255),
        15 => (255, 255, 255),
        16..=231 => {
            let n = index - 16;
            let r = CUBE_VALUES[(n / 36) as usize];
            let g = CUBE_VALUES[((n % 36) / 6) as usize];
            let b = CUBE_VALUES[(n % 6) as usize];
            (r, g, b)
        }
        232..=255 => {
            let v = 8 + (index - 232) * 10;
            (v, v, v)
        }
    }
}

pub fn nearest_indexed(r: u8, g: u8, b: u8) -> u8 {
    let ri = nearest_cube_channel(r);
    let gi = nearest_cube_channel(g);
    let bi = nearest_cube_channel(b);
    let cube_idx = 16 + 36 * ri as u16 + 6 * gi as u16 + bi as u16;
    let cube_dist = sq_dist(
        r,
        g,
        b,
        CUBE_VALUES[ri as usize],
        CUBE_VALUES[gi as usize],
        CUBE_VALUES[bi as usize],
    );

    let lum = (r as u16 + g as u16 + b as u16) / 3;
    let gray_step = if lum <= 3 {
        0u8
    } else if lum >= 243 {
        23
    } else {
        ((lum as i16 - 8 + 5) / 10).clamp(0, 23) as u8
    };
    let gv = (8 + gray_step as u16 * 10) as u8;
    let gray_dist = sq_dist(r, g, b, gv, gv, gv);

    if gray_dist < cube_dist {
        232 + gray_step
    } else {
        cube_idx as u8
    }
}

fn nearest_cube_channel(v: u8) -> u8 {
    let mut best = 0u8;
    let mut best_d = v.abs_diff(CUBE_VALUES[0]) as u16;
    for (i, &cube) in CUBE_VALUES.iter().enumerate().skip(1) {
        let d = v.abs_diff(cube) as u16;
        if d < best_d {
            best = i as u8;
            best_d = d;
        }
    }
    best
}

fn sq_dist(r1: u8, g1: u8, b1: u8, r2: u8, g2: u8, b2: u8) -> u32 {
    let dr = r1 as i32 - r2 as i32;
    let dg = g1 as i32 - g2 as i32;
    let db = b1 as i32 - b2 as i32;
    (dr * dr + dg * dg + db * db) as u32
}

pub fn color_to_rgb(color: Color) -> Option<(u8, u8, u8)> {
    match color {
        Color::Rgb(r, g, b) => Some((r, g, b)),
        Color::Indexed(n) => Some(indexed_to_rgb(n)),
        _ => None,
    }
}

#[inline]
pub fn blend_channel(base: u8, original: u8, opacity: f32) -> u8 {
    let clamped = opacity.clamp(0.0, 1.0);
    let result = base as f32 * (1.0 - clamped) + original as f32 * clamped;
    result.round() as u8
}

/// Lerp from `base` (opacity 0.0) toward `original` (opacity 1.0).
pub fn blend_color(base: Color, original: Color, opacity: f32) -> Option<Color> {
    let (base_r, base_g, base_b) = color_to_rgb(base)?;
    let (orig_r, orig_g, orig_b) = color_to_rgb(original)?;

    let r = blend_channel(base_r, orig_r, opacity);
    let g = blend_channel(base_g, orig_g, opacity);
    let b = blend_channel(base_b, orig_b, opacity);

    Some(match (base, original) {
        (Color::Indexed(_), _) | (_, Color::Indexed(_)) => Color::Indexed(nearest_indexed(r, g, b)),
        _ => Color::Rgb(r, g, b),
    })
}

pub fn blend_line_with_default(
    line: Line<'static>,
    base: Color,
    default_fg: Color,
    opacity: f32,
) -> Line<'static> {
    let blended_spans: Vec<Span<'static>> = line
        .spans
        .into_iter()
        .map(|span| {
            let mut style = span.style;
            let fg = style.fg.unwrap_or(default_fg);
            if let Some(blended) = blend_color(base, fg, opacity) {
                style.fg = Some(blended);
            }
            Span::styled(span.content, style)
        })
        .collect();
    Line::from(blended_spans).style(line.style)
}

pub fn blend_area(
    buf: &mut Buffer,
    area: Rect,
    fg: Option<(Color, f32)>,
    bg: Option<(Color, f32)>,
) {
    let clamped = area.intersection(buf.area);
    for y in clamped.y..clamped.y + clamped.height {
        for x in clamped.x..clamped.x + clamped.width {
            if let Some(cell) = buf.cell_mut((x, y)) {
                if let Some((target, opacity)) = fg {
                    if let Some(blended) = blend_color(target, cell.fg, opacity) {
                        cell.set_fg(blended);
                    }
                }
                if let Some((target, opacity)) = bg {
                    if let Some(blended) = blend_color(target, cell.bg, opacity) {
                        cell.set_bg(blended);
                    }
                }
            }
        }
    }
}

pub fn fade_region(buf: &mut Buffer, area: Rect, base_color: Color, opacity: f32) {
    blend_area(
        buf,
        area,
        Some((base_color, opacity)),
        Some((base_color, opacity)),
    );
}

/// Gently recede an unfocused pane toward `bg` (falling back to DIM on bandless/ANSI themes).
pub fn recede_area(buf: &mut Buffer, area: Rect, bg: Color, opacity: f32) {
    if color_to_rgb(bg).is_some() {
        blend_area(buf, area, Some((bg, opacity)), None);
        return;
    }
    let clamped = area.intersection(buf.area);
    for y in clamped.y..clamped.y + clamped.height {
        for x in clamped.x..clamped.x + clamped.width {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.modifier.insert(Modifier::DIM);
                cell.modifier.remove(Modifier::BOLD);
            }
        }
    }
}

/// Dim a backdrop area behind a floating modal window.
pub fn dim_area(buf: &mut Buffer, area: Rect, blend_bg: Color, blend_factor: f32) {
    let clamped = area.intersection(buf.area);
    let blendable = color_to_rgb(blend_bg).is_some();
    let replacement = if blendable {
        Modifier::empty()
    } else {
        Modifier::DIM
    };
    for y in clamped.y..clamped.y + clamped.height {
        for x in clamped.x..clamped.x + clamped.width {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.modifier = replacement;
            }
        }
    }
    if blendable {
        blend_area(buf, clamped, Some((blend_bg, blend_factor)), None);
    }
}
