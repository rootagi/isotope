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
                "iterm.app" | "wezterm" | "vscode" | "ghostty" | "alacritty" | "kitty" | "warpterminal" | "rio"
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

