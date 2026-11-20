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

