// Adapted from grok-build (https://github.com/xai-org/grok-build) under Apache-2.0.
// Modifications: dashed-border SelectionBox with clickable [y Copy] [r Reply] [p Pin] [o Inspect]
// action pills and full-screen message/code inspection overlay for ISOTOPE v0.1.0.

//! Interactive Message `SelectionBox` and Full-Screen Inspect Preview Overlay.

use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Widget, Wrap};
use unicode_width::UnicodeWidthStr;

use crate::ui::theme::Theme;
use crate::ui::widgets::modal_window::{render_modal_window, ModalHitAreas};

/// Exact screen hitboxes for the clickable inline action pills on a selected message.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SelectionPillHits {
    pub copy_pill: Option<Rect>,
    pub reply_pill: Option<Rect>,
    pub pin_pill: Option<Rect>,
    pub inspect_pill: Option<Rect>,
    pub accept_pill: Option<Rect>,
    pub edit_pill: Option<Rect>,
    pub delete_pill: Option<Rect>,
}

/// Render Grok-Build's signature dashed-border `SelectionBox` (`┆`) around a selected message
/// with crisp, clickable inline action pills along the top-right border.
#[allow(clippy::too_many_arguments)]
pub fn render_selection_box_overlay(
    rect: Rect,
    buf: &mut Buffer,
    theme: &Theme,
    is_pinned: bool,
    is_own_msg: bool,
    has_file_offer: bool,
    mouse_pos: Option<(u16, u16)>,
) -> SelectionPillHits {
    let mut hits = SelectionPillHits::default();
    if rect.width < 12 || rect.height < 2 {
        return hits;
    }
    let border_style = Style::default().fg(theme.accent_self);

    // Side dashed borders (`┆`)
    for y in rect.y..rect.bottom() {
        if let Some(left) = buf.cell_mut((rect.x, y)) {
            left.set_char('┆').set_style(border_style);
        }
        if let Some(right) = buf.cell_mut((rect.right().saturating_sub(1), y)) {
            right.set_char('┆').set_style(border_style);
        }
    }

    // Minimal monochrome quick-action pills on the top row (each individually clickable!)
    let pin_lbl = if is_pinned { "[p Unpin]" } else { "[p Pin]" };
    let mut pill_defs: Vec<(&str, usize)> = Vec::with_capacity(6);
    if has_file_offer {
        pill_defs.push(("[a Accept]", 4));
    }
    pill_defs.push(("[y Copy]", 0));
    pill_defs.push(("[r Reply]", 1));
    if is_own_msg {
        pill_defs.push(("[e Edit]", 5));
        pill_defs.push(("[x Del]", 6));
    }
    pill_defs.push((pin_lbl, 2));
    pill_defs.push(("[o Inspect]", 3));

    // Drop optional pills gracefully if viewport is narrow so pills always fit cleanly inside `rect`
    let calc_total = |defs: &[(&str, usize)]| -> u16 {
        defs.iter().map(|(s, _)| s.width() as u16).sum::<u16>()
            + defs.len().saturating_sub(1) as u16
    };
    while pill_defs.len() > 4 && calc_total(&pill_defs) + 6 > rect.width {
        // Trim secondary pills first (Inspect -> Del -> Edit) while keeping Accept/Copy/Reply/Pin
        if let Some(pos) = pill_defs.iter().position(|(_, id)| *id == 6) {
            pill_defs.remove(pos);
        } else if let Some(pos) = pill_defs.iter().position(|(_, id)| *id == 5) {
            pill_defs.remove(pos);
        } else {
            break;
        }
    }

    let total_w = calc_total(&pill_defs);

    if rect.width > total_w + 3 {
        let right_border_x = rect.right().saturating_sub(1);
        let mut x = right_border_x.saturating_sub(total_w + 1);
        let y = rect.y;
        // Clear ALL cells from `x - 1` up to `right_border_x` so underlying timestamps NEVER bleed!
        let clear_from = x.saturating_sub(1).max(rect.x + 1);
        for cx in clear_from..right_border_x {
            if let Some(cell) = buf.cell_mut((cx, y)) {
                cell.set_char(' ')
                    .set_style(Style::default().bg(theme.bg_base));
            }
        }

        for (i, (label, idx)) in pill_defs.iter().enumerate() {
            if i > 0 {
                x += 1;
            }
            let w = label.width() as u16;
            let pill_rect = Rect {
                x,
                y,
                width: w,
                height: 1,
            };
            let hovered = mouse_pos
                .is_some_and(|(mx, my)| my == y && mx >= pill_rect.x && mx < pill_rect.right());
            let pill_bg = match idx {
                4 => theme.accent_success,
                6 => theme.accent_error,
                _ => theme.accent_self,
            };
            let pill_style = if hovered {
                Style::default()
                    .fg(theme.bg_base)
                    .bg(theme.text_primary)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
                    .fg(theme.bg_base)
                    .bg(pill_bg)
                    .add_modifier(Modifier::BOLD)
            };
            buf.set_span(x, y, &Span::styled(*label, pill_style), w);

            match idx {
                0 => hits.copy_pill = Some(pill_rect),
                1 => hits.reply_pill = Some(pill_rect),
                2 => hits.pin_pill = Some(pill_rect),
                3 => hits.inspect_pill = Some(pill_rect),
                4 => hits.accept_pill = Some(pill_rect),
                5 => hits.edit_pill = Some(pill_rect),
                6 => hits.delete_pill = Some(pill_rect),
                _ => {}
            }
            x += w;
        }
    }

    hits
}

/// Full-screen `preview_overlay` modal for inspecting long messages, syntax-highlighted code,
/// ring-signature proofs, or E2EE verification details (`[↗ Inspect]`).
pub fn render_message_inspect_modal(
    title: &str,
    sender: &str,
    meta: &str,
    body: &str,
    scroll: u16,
    area: Rect,
    buf: &mut Buffer,
    theme: &Theme,
) -> ModalHitAreas {
    let Some(frame) = render_modal_window(
        buf,
        area,
        title,
        &[
            ("↑↓/PgUp/PgDn", "scroll"),
            ("C", "copy raw"),
            ("Esc", "close"),
        ],
        84,
        82,
        theme,
    ) else {
        return ModalHitAreas::default();
    };
    let inner = frame.content;
    let hit = frame.hits;

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(2), Constraint::Min(6)])
        .split(inner);

    Paragraph::new(Line::from(vec![
        Span::styled(
            format!(" {sender} "),
            Style::default()
                .fg(theme.accent_self)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!(" ·  {meta}"), Style::default().fg(theme.gray)),
    ]))
    .render(rows[0], buf);

    // Render full Markdown / LaTeX / GFM tables / Mermaid via `isotope-markdown`!
    let syntect = isotope_markdown::Syntect::default_dark();
    let (rendered, _) = isotope_markdown::render_markdown_ratatui_full(
        body,
        theme.to_markdown_style(),
        true,
        Some(syntect),
    );
    Paragraph::new(rendered.lines)
        .scroll((scroll, 0))
        .wrap(Wrap { trim: false })
        .render(rows[1], buf);

    hit
}
