//! Markdown styling types.
//!
//! This module provides the `MarkdownStyle` struct which defines colors and effects for all markdown elements.

use anstyle::{Effects, Style};

use crate::colors::adapt_style;

/// Table border characters for rendering tables in pretty mode.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TableBorders {
    chars: [char; 11],
}

impl TableBorders {
    const H: usize = 0;
    const V: usize = 1;
    const TL: usize = 2;
    const TR: usize = 3;
    const BL: usize = 4;
    const BR: usize = 5;
    const T_T: usize = 6;
    const T_B: usize = 7;
    const T_L: usize = 8;
    const T_R: usize = 9;
    const X: usize = 10;

    pub const BOX: Self = Self {
        chars: ['─', '│', '┌', '┐', '└', '┘', '┬', '┴', '├', '┤', '┼'],
    };

    pub const ASCII: Self = Self {
        chars: ['-', '|', '+', '+', '+', '+', '+', '+', '+', '+', '+'],
    };

    pub const DOUBLE: Self = Self {
        chars: ['═', '║', '╔', '╗', '╚', '╝', '╦', '╩', '╠', '╣', '╬'],
    };

    pub const fn new(chars: [char; 11]) -> Self {
        Self { chars }
    }

    // Short names (used in table formatting)
    pub const fn h(&self) -> char {
        self.chars[Self::H]
    }
    pub const fn v(&self) -> char {
        self.chars[Self::V]
    }
    pub const fn c_tl(&self) -> char {
        self.chars[Self::TL]
    }
    pub const fn c_tr(&self) -> char {
        self.chars[Self::TR]
    }
    pub const fn c_bl(&self) -> char {
        self.chars[Self::BL]
    }
    pub const fn c_br(&self) -> char {
        self.chars[Self::BR]
    }
    pub const fn t_t(&self) -> char {
        self.chars[Self::T_T]
    }
    pub const fn t_b(&self) -> char {
        self.chars[Self::T_B]
    }
    pub const fn t_l(&self) -> char {
        self.chars[Self::T_L]
    }
    pub const fn t_r(&self) -> char {
        self.chars[Self::T_R]
    }
    pub const fn x(&self) -> char {
        self.chars[Self::X]
    }

    // Long names (for readability)
    pub const fn horizontal(&self) -> char {
        self.chars[Self::H]
    }
    pub const fn vertical(&self) -> char {
        self.chars[Self::V]
    }
    pub const fn top_left(&self) -> char {
        self.chars[Self::TL]
    }
    pub const fn top_right(&self) -> char {
        self.chars[Self::TR]
    }
    pub const fn bottom_left(&self) -> char {
        self.chars[Self::BL]
    }
    pub const fn bottom_right(&self) -> char {
        self.chars[Self::BR]
    }
    pub const fn t_top(&self) -> char {
        self.chars[Self::T_T]
    }
    pub const fn t_bottom(&self) -> char {
        self.chars[Self::T_B]
    }
    pub const fn t_left(&self) -> char {
        self.chars[Self::T_L]
    }
    pub const fn t_right(&self) -> char {
        self.chars[Self::T_R]
    }
    pub const fn cross(&self) -> char {
        self.chars[Self::X]
    }
}

impl Default for TableBorders {
    fn default() -> Self {
        Self::BOX
    }
}

/// Style configuration for markdown rendering.
///
/// The `_inner` variants are applied to the content, while `_outer` variants are applied to the syntax markers (which are hidden in pretty mode).
#[derive(Copy, Clone, Default, Debug, PartialEq, Eq, Hash)]
pub struct MarkdownStyle {
    pub heading_inner: [Style; 6],
    pub heading_outer: [Style; 6],
    pub strong_inner: Style,
    pub strong_outer: Style,
    pub emphasis_inner: Style,
    pub emphasis_outer: Style,
    pub strikethrough_inner: Style,
    pub strikethrough_outer: Style,
    pub inline_code_inner: Style,
    pub inline_code_outer: Style,
    pub blockquote_outer: Style,
    pub task_checked: Style,
    pub task_unchecked: Style,
    pub list_item: Style,
    pub rule: Style,
    pub link_outer: Style,
    pub link_text: Style,
    pub link_url: Style,
    pub link_title: Style,
    pub code_outer: Style,
    pub code_language: Style,
    pub code_untagged: Style,
    pub code_background: Style,
    pub table_outer: Style,
    /// Default foreground for plain body text (paragraphs with no formatting).
    /// When set, the renderer applies this to text spans that would otherwise inherit the terminal's default foreground.
    pub text: Style,
    /// Style for rendered LaTeX math (inline `$...$`/`\(...\)` content after Unicode conversion, and display math block lines).
    /// In raw mode the style applies to the unconverted TeX source.
    pub math: Style,
}

