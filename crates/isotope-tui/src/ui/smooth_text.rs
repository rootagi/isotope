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

