//! Smooth text reveal engine + cached Markdown & syntect highlighting.
//!
//! Incoming messages reveal smoothly via frame-paced grapheme advancement with a
//! soft blended leading edge (using `color::blend_color`), while caching parsed
//! Markdown and syntax-highlighted code blocks so 60 FPS frames never re-run `syntect`.

use pulldown_cmark::{CodeBlockKind, Event as MdEvent, Options, Parser, Tag, TagEnd};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use std::time::Instant;
use syntect::easy::HighlightLines;
use syntect::highlighting::{Style as SynStyle, ThemeSet};
use syntect::parsing::SyntaxSet;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use crate::ui::color::blend_color;
use crate::ui::theme::{Theme, ThemeKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevealMode {
    Smooth,
    Fast,
    Instant,
}

impl RevealMode {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Smooth => "Smooth",
            Self::Fast => "Fast",
            Self::Instant => "Instant",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Smooth => Self::Fast,
            Self::Fast => Self::Instant,
            Self::Instant => Self::Smooth,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Smooth => Self::Instant,
            Self::Fast => Self::Smooth,
            Self::Instant => Self::Fast,
        }
    }
}

/// Per-message smooth reveal & layout cache state.
pub struct MessageReveal {
    pub total_graphemes: usize,
    pub revealed_graphemes: usize,
    pub arrived_at: Instant,
    cached_width: u16,
    cached_theme: Option<ThemeKind>,
    cached_revealed: usize,
    pub cached_lines: Vec<Line<'static>>,
}

impl MessageReveal {
    pub fn new(content: &str, mode: RevealMode, is_local_echo: bool) -> Self {
        let total = content.graphemes(true).count();
        let initial = if is_local_echo || mode == RevealMode::Instant || total == 0 {
            total
        } else {
            // Start with first few graphemes visible immediately so arrival feels instant yet smooth
            total.min(3)
        };
        Self {
            total_graphemes: total,
            revealed_graphemes: initial,
            arrived_at: Instant::now(),
            cached_width: 0,
            cached_theme: None,
            cached_revealed: usize::MAX,
            cached_lines: Vec::new(),
        }
    }

    pub fn is_animating(&self) -> bool {
        self.revealed_graphemes < self.total_graphemes
    }

    /// Advance smooth reveal based on elapsed wall-clock time since message arrival.
    /// Adaptive velocity ensures short messages glide in (~140ms) while long code blocks
    /// stream fluidly without dragging behind.
    pub fn tick(&mut self, mode: RevealMode, now: Instant) -> bool {
        if self.revealed_graphemes >= self.total_graphemes {
            return false;
        }
        if mode == RevealMode::Instant {
            self.revealed_graphemes = self.total_graphemes;
            return true;
        }

        let elapsed = now.duration_since(self.arrived_at).as_secs_f32();
        let base_cps: f32 = match mode {
            RevealMode::Smooth => 140.0,
            RevealMode::Fast => 340.0,
            RevealMode::Instant => return false,
        };

        // Adaptive boost for longer messages so a 1000-char code block still finishes in ~1.2s
        let adaptive_cps = base_cps + (self.total_graphemes as f32 * 0.75);
        let target = ((elapsed * adaptive_cps).ceil() as usize + 3).min(self.total_graphemes);

        if target > self.revealed_graphemes {
            self.revealed_graphemes = target;
            true
        } else {
            false
        }
    }

    pub fn finish_immediately(&mut self) {
        self.revealed_graphemes = self.total_graphemes;
    }

    pub fn ensure_rendered(
        &mut self,
        content: &str,
        width: u16,
        theme_kind: ThemeKind,
        theme: &Theme,
        syntax_set: &SyntaxSet,
        theme_set: &ThemeSet,
    ) -> &[Line<'static>] {
        let width = width.max(8);
        if self.cached_width == width
            && self.cached_theme == Some(theme_kind)
            && self.cached_revealed == self.revealed_graphemes
        {
            return &self.cached_lines;
        }

        let visible_text = if self.revealed_graphemes >= self.total_graphemes {
            content.to_string()
        } else {
            content
                .graphemes(true)
                .take(self.revealed_graphemes)
                .collect::<String>()
        };

        let mut lines = render_markdown_message(
            &visible_text,
            width as usize,
            theme,
            syntax_set,
            theme_set,
        );

        // Soft fade-in sheen on the leading edge while actively revealing
        if self.revealed_graphemes < self.total_graphemes {
            if let Some(last_line) = lines.last_mut() {
                apply_leading_edge_fade(last_line, theme);
            }
        }

        self.cached_lines = lines;
        self.cached_width = width;
        self.cached_theme = Some(theme_kind);
        self.cached_revealed = self.revealed_graphemes;
        &self.cached_lines
    }
}

fn apply_leading_edge_fade(line: &mut Line<'static>, theme: &Theme) {
    if let Some(last_span) = line.spans.last_mut() {
        let text = last_span.content.as_ref();
        let graphemes: Vec<&str> = text.graphemes(true).collect();
        if graphemes.len() >= 2 {
            let split_at = graphemes.len().saturating_sub(3);
            let head: String = graphemes[..split_at].concat();
            let tail: String = graphemes[split_at..].concat();
            let base_style = last_span.style;
            let orig_fg = base_style.fg.unwrap_or(theme.text_primary);
            let faded_fg = blend_color(theme.bg_base, orig_fg, 0.55).unwrap_or(theme.gray);
            last_span.content = head.into();
            line.spans.push(Span::styled(tail, base_style.fg(faded_fg)));
        }
    }
}

/// Renders a Markdown chat message using ISOTOPE's vendored Grok-Build streaming markdown engine
/// (`isotope-markdown` — 250+ precompiled `two-face` grammars, GFM tables, Unicode LaTeX math,
/// ASCII Mermaid diagrams, OSC 8 URL scanning) + Unicode BiDi reordering, wrapped cleanly to `max_width`.
pub fn render_markdown_message(
    text: &str,
    max_width: usize,
    theme: &Theme,
    _syntax_set: &SyntaxSet,
    _theme_set: &ThemeSet,
) -> Vec<Line<'static>> {
    let max_width = max_width.max(8);
    if text.is_empty() {
        return vec![Line::from("")];
    }

    // Apply Unicode BiDi reordering per line if RTL text is present (zero-cost fast path for ASCII).
    let bidi_text = if text.is_ascii() {
        std::borrow::Cow::Borrowed(text)
    } else {
        std::borrow::Cow::Owned(
            text.lines()
                .map(crate::ui::bidi::reorder_visual_line)
                .collect::<Vec<_>>()
                .join("\n"),
        )
    };

    let syntect = isotope_markdown::Syntect::default_dark();
    let (rendered, _) = isotope_markdown::render_markdown_ratatui_full(
        &bidi_text,
        theme.to_markdown_style(),
        true,
        Some(syntect),
    );

    let mut wrapped_lines: Vec<Line<'static>> = Vec::with_capacity(rendered.lines.len());
    for line in rendered.lines {
        if line.width() <= max_width {
            wrapped_lines.push(line);
        } else {
            // Word-boundary wrapping while preserving span styles; only hard-break a single
            // unbreakable token (e.g. long .onion URI or fingerprint) when it exceeds `max_width`.
            let mut cur_spans: Vec<Span<'static>> = Vec::new();
            let mut cur_w: usize = 0;

            for span in line.spans {
                let style = span.style;
                let text = span.content.as_ref();
                let mut idx = 0usize;
                while idx < text.len() {
                    let is_ws = text[idx..].starts_with(char::is_whitespace);
                    let mut end = idx;
                    for (rel, ch) in text[idx..].char_indices() {
                        if ch.is_whitespace() != is_ws {
                            break;
                        }
                        end = idx + rel + ch.len_utf8();
                    }
                    if end == idx {
                        end = text.len();
                    }
                    let tok = &text[idx..end];
                    let tok_w = tok.width();

                    if is_ws {
                        if cur_w == 0 {
                            // Drop leading spaces on wrapped continuation lines
                            idx = end;
                            continue;
                        }
                        if cur_w + tok_w <= max_width {
                            cur_spans.push(Span::styled(tok.to_string(), style));
                            cur_w += tok_w;
                        } else {
                            wrapped_lines.push(Line::from(std::mem::take(&mut cur_spans)));
                            cur_w = 0;
                        }
                    } else if cur_w + tok_w <= max_width {
                        cur_spans.push(Span::styled(tok.to_string(), style));
                        cur_w += tok_w;
                    } else if tok_w <= max_width {
                        if !cur_spans.is_empty() {
                            wrapped_lines.push(Line::from(std::mem::take(&mut cur_spans)));
                        }
                        cur_spans.push(Span::styled(tok.to_string(), style));
                        cur_w = tok_w;
                    } else {
                        // Single token wider than `max_width`: wrap at grapheme boundaries
                        let mut chunk = String::new();
                        for g in tok.graphemes(true) {
                            let gw = g.width();
                            if cur_w + gw > max_width && (cur_w > 0 || !chunk.is_empty()) {
                                if !chunk.is_empty() {
                                    cur_spans.push(Span::styled(std::mem::take(&mut chunk), style));
                                }
                                wrapped_lines.push(Line::from(std::mem::take(&mut cur_spans)));
                                cur_w = 0;
                            }
                            chunk.push_str(g);
                            cur_w += gw;
                        }
                        if !chunk.is_empty() {
                            cur_spans.push(Span::styled(chunk, style));
                        }
                    }

                    idx = end;
                }
            }
            if !cur_spans.is_empty() {
                wrapped_lines.push(Line::from(cur_spans));
            }
        }
    }

    if wrapped_lines.is_empty() {
        vec![Line::from("")]
    } else {
        wrapped_lines
    }
}

