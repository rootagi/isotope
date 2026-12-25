//! Multi-theme truecolor & 256-color palette system with smooth wave/pulse helpers.
//!
//! Adapted from `xai-org/grok-build` (`xai-grok-pager-render/src/theme/`,
//! Copyright 2023-2026 SpaceXAI, Apache-2.0) and modified for ISOTOPE.

use ratatui::style::{Color, Modifier, Style};
use std::f32::consts::PI;
use std::sync::OnceLock;

use crate::ui::color::nearest_indexed;

const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::Rgb(r, g, b)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ThemeKind {
    Auto,
    GrokNight,
    OscuraMidnight,
    TokyoNight,
    RosePineMoon,
    GrokDay,
    Terminal,
}

impl ThemeKind {
    pub const ALL: &'static [ThemeKind] = &[
        ThemeKind::Auto,
        ThemeKind::GrokNight,
        ThemeKind::OscuraMidnight,
        ThemeKind::TokyoNight,
        ThemeKind::RosePineMoon,
        ThemeKind::GrokDay,
        ThemeKind::Terminal,
    ];

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Auto => "Auto (System/OSC11)",
            Self::GrokNight => "Obsidian Night",
            Self::OscuraMidnight => "Oscura Midnight",
            Self::TokyoNight => "Tokyo Night",
            Self::RosePineMoon => "Rose Pine Moon",
            Self::GrokDay => "Daylight",
            Self::Terminal => "Terminal Native",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::GrokNight => "night",
            Self::OscuraMidnight => "oscura",
            Self::TokyoNight => "tokyonight",
            Self::RosePineMoon => "rosepine",
            Self::GrokDay => "day",
            Self::Terminal => "terminal",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "auto" | "system" => Some(Self::Auto),
            "night" | "obsidian" | "groknight" | "grok-night" | "dark" => Some(Self::GrokNight),
            "oscura" | "oscura-midnight" => Some(Self::OscuraMidnight),
            "tokyonight" | "tokyo" | "tokyo-night" => Some(Self::TokyoNight),
            "rosepine" | "rose-pine" | "rosepine-moon" => Some(Self::RosePineMoon),
            "day" | "daylight" | "grokday" | "grok-day" | "light" => Some(Self::GrokDay),
            "terminal" | "native" | "transparent" => Some(Self::Terminal),
            _ => None,
        }
    }

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|&k| k == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    pub fn prev(self) -> Self {
        let idx = Self::ALL.iter().position(|&k| k == self).unwrap_or(0);
        Self::ALL[(idx + Self::ALL.len() - 1) % Self::ALL.len()]
    }

    pub fn resolve(self) -> Theme {
        let raw = match self {
            Self::Auto => match crate::ui::terminal::cached_terminal_caps().appearance {
                crate::ui::terminal::SystemAppearance::Light => Theme::grokday(),
                crate::ui::terminal::SystemAppearance::Dark => Theme::groknight(),
            },
            Self::GrokNight => Theme::groknight(),
            Self::OscuraMidnight => Theme::oscura_midnight(),
            Self::TokyoNight => Theme::tokyonight(),
            Self::RosePineMoon => Theme::rosepine_moon(),
            Self::GrokDay => Theme::grokday(),
            Self::Terminal => Theme::terminal_default(),
        };
        if has_truecolor() {
            raw
        } else {
            raw.quantized_256()
        }
    }
}

pub fn has_truecolor() -> bool {
    static CACHE: OnceLock<bool> = OnceLock::new();
    *CACHE.get_or_init(|| {
        if std::env::var_os("NO_COLOR").is_some() {
            return false;
        }
        if let Ok(ct) = std::env::var("COLORTERM") {
            let ct = ct.to_ascii_lowercase();
            if ct.contains("truecolor") || ct.contains("24bit") {
                return true;
            }
        }
        if let Ok(tp) = std::env::var("TERM_PROGRAM") {
            let tp = tp.to_ascii_lowercase();
            if matches!(
                tp.as_str(),
                "iterm.app"
                    | "wezterm"
                    | "vscode"
                    | "ghostty"
                    | "alacritty"
                    | "kitty"
                    | "warpterminal"
                    | "rio"
            ) {
                return true;
            }
        }
        std::env::var_os("WT_SESSION").is_some() || std::env::var_os("KITTY_WINDOW_ID").is_some()
    })
}

fn q(c: Color) -> Color {
    match c {
        Color::Rgb(r, g, b) => Color::Indexed(nearest_indexed(r, g, b)),
        other => other,
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub bg_base: Color,
    pub bg_light: Color,
    pub bg_dark: Color,
    pub bg_highlight: Color,
    pub bg_hover: Color,
    pub bg_visual: Color,

    pub accent_self: Color,
    pub accent_peer: Color,
    pub accent_dm: Color,
    pub accent_quantum: Color,
    pub accent_system: Color,
    pub accent_error: Color,
    pub accent_success: Color,
    pub accent_warning: Color,

    pub text_primary: Color,
    pub text_secondary: Color,
    pub gray_dim: Color,
    pub gray: Color,
    pub gray_bright: Color,

    pub fuzzy_accent: Color,
    pub prompt_border: Color,
    pub prompt_border_active: Color,
    pub selection_border: Color,

    pub scrollbar_bg: Color,
    pub scrollbar_fg: Color,

    pub md_heading: Color,
    pub md_code: Color,
    pub md_code_bg: Color,
    pub md_quote: Color,
    pub link_fg: Color,
}

impl Theme {
    /// Build a Grok-Build-styled `isotope_markdown::MarkdownStyle` from this Theme's palette.
    /// Applies `.hidden()` on all `*_outer` markers so `pretty = true` hides `**`, `` ` ``,
    /// `#`, and fence markers cleanly while coloring headings, inline code, links, and math.
    pub fn to_markdown_style(&self) -> isotope_markdown::MarkdownStyle {
        use anstyle::{Ansi256Color, AnsiColor, Color as AColor, Style as AStyle};

        fn to_an(c: Color) -> Option<AColor> {
            Some(match c {
                Color::Reset => return None,
                Color::Rgb(r, g, b) => AColor::Rgb(anstyle::RgbColor(r, g, b)),
                Color::Indexed(n) => AColor::Ansi256(Ansi256Color(n)),
                Color::Black => AColor::Ansi(AnsiColor::Black),
                Color::Red => AColor::Ansi(AnsiColor::Red),
                Color::Green => AColor::Ansi(AnsiColor::Green),
                Color::Yellow => AColor::Ansi(AnsiColor::Yellow),
                Color::Blue => AColor::Ansi(AnsiColor::Blue),
                Color::Magenta => AColor::Ansi(AnsiColor::Magenta),
                Color::Cyan => AColor::Ansi(AnsiColor::Cyan),
                Color::Gray => AColor::Ansi(AnsiColor::White),
                Color::DarkGray => AColor::Ansi(AnsiColor::BrightBlack),
                Color::LightRed => AColor::Ansi(AnsiColor::BrightRed),
                Color::LightGreen => AColor::Ansi(AnsiColor::BrightGreen),
                Color::LightYellow => AColor::Ansi(AnsiColor::BrightYellow),
                Color::LightBlue => AColor::Ansi(AnsiColor::BrightBlue),
                Color::LightMagenta => AColor::Ansi(AnsiColor::BrightMagenta),
                Color::LightCyan => AColor::Ansi(AnsiColor::BrightCyan),
                Color::White => AColor::Ansi(AnsiColor::BrightWhite),
            })
        }

        let fg = |c: Color| AStyle::new().fg_color(to_an(c));
        let bg = |c: Color| AStyle::new().bg_color(to_an(c));
        let hidden = AStyle::new().dimmed().hidden();

        let h_cols = [
            self.accent_self,
            self.accent_quantum,
            self.accent_peer,
            self.text_primary,
            self.text_secondary,
            self.gray,
        ];

        isotope_markdown::MarkdownStyle {
            heading_inner: h_cols.map(|c| fg(c).bold()),
            heading_outer: h_cols.map(|c| fg(c).dimmed().hidden()),
            strong_inner: fg(self.text_primary).bold(),
            strong_outer: hidden,
            emphasis_inner: fg(self.text_secondary).italic(),
            emphasis_outer: hidden,
            strikethrough_inner: fg(self.gray).strikethrough(),
            strikethrough_outer: hidden,
            inline_code_inner: fg(self.accent_self).bg_color(to_an(self.bg_dark)).bold(),
            inline_code_outer: fg(self.accent_self).dimmed().hidden(),
            blockquote_outer: fg(self.gray).dimmed(),
            task_checked: fg(self.accent_success),
            task_unchecked: fg(self.gray).dimmed(),
            list_item: fg(self.accent_self),
            rule: fg(self.gray_dim),
            link_outer: fg(self.gray).dimmed().hidden(),
            link_text: fg(self.link_fg).underline(),
            link_url: fg(self.gray),
            link_title: fg(self.accent_quantum),
            code_outer: fg(self.gray_dim).dimmed().hidden(),
            code_language: fg(self.accent_quantum).hidden(),
            code_untagged: fg(self.text_primary),
            code_background: bg(self.bg_dark),
            table_outer: fg(self.gray_dim).hidden(),
            text: fg(self.text_secondary),
            math: fg(self.accent_quantum).italic(),
        }
    }

    pub const fn is_bandless(&self) -> bool {
        matches!(self.bg_base, Color::Reset)
    }

    pub const fn muted(&self) -> Style {
        if self.is_bandless() {
            Style::new().add_modifier(Modifier::DIM)
        } else {
            Style::new().fg(self.gray)
        }
    }

    pub const fn selection_overlay(&self) -> Style {
        if self.is_bandless() {
            Style::new().add_modifier(Modifier::REVERSED)
        } else {
            Style::new().bg(self.bg_visual)
        }
    }

    pub const fn hover_overlay(&self) -> Style {
        if self.is_bandless() {
            Style::new().add_modifier(Modifier::REVERSED)
        } else {
            Style::new().bg(self.bg_hover)
        }
    }

    pub fn quantized_256(self) -> Self {
        Self {
            bg_base: q(self.bg_base),
            bg_light: q(self.bg_light),
            bg_dark: q(self.bg_dark),
            bg_highlight: q(self.bg_highlight),
            bg_hover: q(self.bg_hover),
            bg_visual: q(self.bg_visual),
            accent_self: q(self.accent_self),
            accent_peer: q(self.accent_peer),
            accent_dm: q(self.accent_dm),
            accent_quantum: q(self.accent_quantum),
            accent_system: q(self.accent_system),
            accent_error: q(self.accent_error),
            accent_success: q(self.accent_success),
            accent_warning: q(self.accent_warning),
            text_primary: q(self.text_primary),
            text_secondary: q(self.text_secondary),
            gray_dim: q(self.gray_dim),
            gray: q(self.gray),
            gray_bright: q(self.gray_bright),
            fuzzy_accent: q(self.fuzzy_accent),
            prompt_border: q(self.prompt_border),
            prompt_border_active: q(self.prompt_border_active),
            selection_border: q(self.selection_border),
            scrollbar_bg: q(self.scrollbar_bg),
            scrollbar_fg: q(self.scrollbar_fg),
            md_heading: q(self.md_heading),
            md_code: q(self.md_code),
            md_code_bg: q(self.md_code_bg),
            md_quote: q(self.md_quote),
            link_fg: q(self.link_fg),
        }
    }

    /// Signature GrokNight palette: obsidian neutral grays + crisp TokyoNight accents.
    pub const fn groknight() -> Self {
        Self {
            bg_base: rgb(20, 20, 20),      // #141414
            bg_light: rgb(36, 36, 36),     // #242424
            bg_dark: rgb(28, 28, 28),      // #1c1c1c
            bg_highlight: rgb(36, 36, 36), // #242424
            bg_hover: rgb(44, 44, 44),     // #2c2c2c
            bg_visual: rgb(54, 54, 54),    // #363636

            accent_self: rgb(125, 207, 255),    // #7dcfff cyan
            accent_peer: rgb(158, 206, 106),    // #9ece6a green
            accent_dm: rgb(255, 158, 100),      // #ff9e64 orange
            accent_quantum: rgb(187, 154, 247), // #bb9af7 violet
            accent_system: rgb(122, 162, 247),  // #7aa2f7 blue
            accent_error: rgb(247, 118, 142),   // #f7768e rose-red
            accent_success: rgb(115, 218, 202), // #73daca mint
            accent_warning: rgb(224, 175, 104), // #e0af68 amber

            text_primary: rgb(225, 225, 225),   // #e1e1e1
            text_secondary: rgb(200, 200, 200), // #c8c8c8
            gray_dim: rgb(88, 88, 88),          // #585858
            gray: rgb(108, 108, 108),           // #6c6c6c
            gray_bright: rgb(136, 136, 136),    // #888888

            fuzzy_accent: rgb(122, 162, 247),
            prompt_border: rgb(50, 50, 55),
            prompt_border_active: rgb(95, 95, 110),
            selection_border: rgb(60, 60, 65),

            scrollbar_bg: rgb(17, 17, 17),
            scrollbar_fg: rgb(48, 48, 52),

            md_heading: rgb(26, 188, 156),
            md_code: rgb(125, 207, 255),
            md_code_bg: rgb(28, 28, 28),
            md_quote: rgb(108, 108, 108),
            link_fg: rgb(122, 166, 218),
        }
    }

    /// Deep midnight-black palette with subtle lavender/teal accents.
    pub const fn oscura_midnight() -> Self {
        Self {
            bg_base: rgb(5, 6, 9),
            bg_light: rgb(15, 18, 22),
            bg_dark: rgb(10, 12, 16),
            bg_highlight: rgb(20, 22, 32),
            bg_hover: rgb(36, 32, 52),
            bg_visual: rgb(52, 48, 72),

            accent_self: rgb(196, 167, 231),
            accent_peer: rgb(80, 180, 140),
            accent_dm: rgb(235, 217, 110),
            accent_quantum: rgb(155, 126, 206),
            accent_system: rgb(125, 207, 223),
            accent_error: rgb(220, 90, 100),
            accent_success: rgb(80, 180, 140),
            accent_warning: rgb(241, 189, 0),

            text_primary: rgb(228, 228, 228),
            text_secondary: rgb(190, 190, 190),
            gray_dim: rgb(94, 100, 108),
            gray: rgb(129, 134, 143),
            gray_bright: rgb(165, 170, 180),

            fuzzy_accent: rgb(196, 167, 231),
            prompt_border: rgb(36, 32, 52),
            prompt_border_active: rgb(110, 90, 154),
            selection_border: rgb(52, 48, 72),

            scrollbar_bg: rgb(18, 16, 28),
            scrollbar_fg: rgb(52, 48, 72),

            md_heading: rgb(196, 167, 231),
            md_code: rgb(125, 207, 223),
            md_code_bg: rgb(22, 24, 32),
            md_quote: rgb(129, 134, 143),
            link_fg: rgb(125, 207, 223),
        }
    }

    pub const fn tokyonight() -> Self {
        Self {
            bg_base: rgb(26, 27, 38),
            bg_light: rgb(41, 46, 66),
            bg_dark: rgb(22, 22, 30),
            bg_highlight: rgb(41, 46, 66),
            bg_hover: rgb(48, 56, 84),
            bg_visual: rgb(59, 66, 97),

            accent_self: rgb(122, 162, 247),
            accent_peer: rgb(158, 206, 106),
            accent_dm: rgb(255, 158, 100),
            accent_quantum: rgb(187, 154, 247),
            accent_system: rgb(125, 207, 255),
            accent_error: rgb(247, 118, 142),
            accent_success: rgb(115, 218, 202),
            accent_warning: rgb(224, 175, 104),

            text_primary: rgb(192, 202, 245),
            text_secondary: rgb(169, 177, 214),
            gray_dim: rgb(65, 72, 104),
            gray: rgb(86, 95, 137),
            gray_bright: rgb(115, 122, 162),

            fuzzy_accent: rgb(125, 207, 255),
            prompt_border: rgb(59, 66, 97),
            prompt_border_active: rgb(122, 162, 247),
            selection_border: rgb(65, 72, 104),

            scrollbar_bg: rgb(22, 22, 30),
            scrollbar_fg: rgb(59, 66, 97),

            md_heading: rgb(122, 162, 247),
            md_code: rgb(42, 195, 222),
            md_code_bg: rgb(31, 35, 53),
            md_quote: rgb(86, 95, 137),
            link_fg: rgb(125, 207, 255),
        }
    }

    pub const fn rosepine_moon() -> Self {
        Self {
            bg_base: rgb(35, 33, 54),
            bg_light: rgb(42, 39, 63),
            bg_dark: rgb(29, 27, 46),
            bg_highlight: rgb(57, 53, 82),
            bg_hover: rgb(68, 65, 90),
            bg_visual: rgb(86, 82, 110),

            accent_self: rgb(156, 207, 216),
            accent_peer: rgb(62, 143, 176),
            accent_dm: rgb(234, 154, 151),
            accent_quantum: rgb(196, 167, 231),
            accent_system: rgb(156, 207, 216),
            accent_error: rgb(235, 111, 146),
            accent_success: rgb(156, 207, 216),
            accent_warning: rgb(246, 193, 119),

            text_primary: rgb(224, 222, 244),
            text_secondary: rgb(180, 177, 204),
            gray_dim: rgb(110, 106, 134),
            gray: rgb(144, 140, 170),
            gray_bright: rgb(180, 177, 204),

            fuzzy_accent: rgb(234, 154, 151),
            prompt_border: rgb(68, 65, 90),
            prompt_border_active: rgb(196, 167, 231),
            selection_border: rgb(86, 82, 110),

            scrollbar_bg: rgb(29, 27, 46),
            scrollbar_fg: rgb(86, 82, 110),

            md_heading: rgb(196, 167, 231),
            md_code: rgb(156, 207, 216),
            md_code_bg: rgb(42, 39, 63),
            md_quote: rgb(144, 140, 170),
            link_fg: rgb(156, 207, 216),
        }
    }

    pub const fn grokday() -> Self {
        Self {
            bg_base: rgb(238, 238, 238),
            bg_light: rgb(222, 222, 222),
            bg_dark: rgb(228, 228, 228),
            bg_highlight: rgb(216, 216, 216),
            bg_hover: rgb(208, 208, 208),
            bg_visual: rgb(198, 198, 198),

            accent_self: rgb(47, 100, 210),
            accent_peer: rgb(55, 142, 35),
            accent_dm: rgb(190, 95, 25),
            accent_quantum: rgb(125, 75, 198),
            accent_system: rgb(10, 142, 112),
            accent_error: rgb(205, 48, 72),
            accent_success: rgb(55, 142, 35),
            accent_warning: rgb(168, 110, 12),

            text_primary: rgb(38, 38, 38),
            text_secondary: rgb(68, 68, 68),
            gray_dim: rgb(160, 160, 165),
            gray: rgb(115, 115, 120),
            gray_bright: rgb(90, 90, 95),

            fuzzy_accent: rgb(47, 100, 210),
            prompt_border: rgb(196, 196, 202),
            prompt_border_active: rgb(130, 130, 142),
            selection_border: rgb(175, 175, 182),

            scrollbar_bg: rgb(228, 228, 228),
            scrollbar_fg: rgb(180, 180, 186),

            md_heading: rgb(10, 142, 112),
            md_code: rgb(47, 100, 210),
            md_code_bg: rgb(224, 224, 224),
            md_quote: rgb(115, 115, 120),
            link_fg: rgb(47, 100, 210),
        }
    }

    pub const fn terminal_default() -> Self {
        Self {
            bg_base: Color::Reset,
            bg_light: Color::Reset,
            bg_dark: Color::Reset,
            bg_highlight: Color::Reset,
            bg_hover: Color::Reset,
            bg_visual: Color::Reset,

            accent_self: Color::Cyan,
            accent_peer: Color::Green,
            accent_dm: Color::Yellow,
            accent_quantum: Color::Magenta,
            accent_system: Color::Blue,
            accent_error: Color::Red,
            accent_success: Color::Green,
            accent_warning: Color::Yellow,

            text_primary: Color::Reset,
            text_secondary: Color::Reset,
            gray_dim: Color::DarkGray,
            gray: Color::DarkGray,
            gray_bright: Color::Gray,

            fuzzy_accent: Color::Cyan,
            prompt_border: Color::DarkGray,
            prompt_border_active: Color::Cyan,
            selection_border: Color::DarkGray,

            scrollbar_bg: Color::Reset,
            scrollbar_fg: Color::DarkGray,

            md_heading: Color::Cyan,
            md_code: Color::Yellow,
            md_code_bg: Color::Reset,
            md_quote: Color::DarkGray,
            link_fg: Color::Blue,
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::groknight()
    }
}

/// Traveling smooth `sin²` wave brightness in `[0.0, 1.0]` for animated accent rails.
pub fn wave_brightness(tick: u64, row: u16, wave_rows: u16, speed: f32) -> f32 {
    let rows_per_wave = wave_rows.max(1) as f32;
    let phase = (row as f32 / rows_per_wave) * 2.0 * PI;
    let t = tick as f32 * speed;
    let sin_val = (t + phase).sin();
    sin_val * sin_val
}

/// Breathing `sin²` pulse brightness in `[0.0, 1.0]`.
pub fn pulse_brightness(tick: u64, speed: f32) -> f32 {
    let t = tick as f32 * speed;
    let sin_val = t.sin();
    sin_val * sin_val
}
