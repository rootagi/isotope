//! Interactive Settings & Options modal adapted from `xai-org/grok-build`.
//!
//! Adapted from `xai-org/grok-build` (`xai-grok-pager/src/views/settings_modal/`,
//! Copyright 2023-2026 SpaceXAI, Apache-2.0) and modified for ISOTOPE v6.1.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use crate::ui::app::{AppState, SidebarMode};
use crate::ui::glyphs;
use crate::ui::widgets::modal_window::{render_modal_window, ModalHitAreas};
use crate::ui::widgets::scrollbar::render_scrollbar_styled;

pub const SETTINGS_COUNT: usize = 13;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingRow {
    Theme,
    TextReveal,
    Sidebar,
    CompactMode,
    Timestamps,
    LogoRendering,
    AutoCopySelect,
    TranscriptLogging,
    RenderHud,
    PanicConfirm,
    CoverTraffic,
    DeadManTimeout,
    MouseCapture,
}

impl SettingRow {
    pub const ALL: &'static [SettingRow] = &[
        Self::Theme,
        Self::TextReveal,
        Self::Sidebar,
        Self::CompactMode,
        Self::Timestamps,
        Self::LogoRendering,
        Self::AutoCopySelect,
        Self::TranscriptLogging,
        Self::RenderHud,
        Self::PanicConfirm,
        Self::CoverTraffic,
        Self::DeadManTimeout,
        Self::MouseCapture,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Theme => "Color Theme",
            Self::TextReveal => "Text Streaming Effect",
            Self::Sidebar => "Sidebar Panel (Ctrl+B)",
            Self::CompactMode => "Compact Density",
            Self::Timestamps => "Show Timestamps",
            Self::LogoRendering => "Logo Rendering",
            Self::AutoCopySelect => "Drag-Select Auto-Copy",
            Self::TranscriptLogging => "Encrypted Local Transcripts",
            Self::RenderHud => "Render Telemetry HUD",
            Self::PanicConfirm => "Panic Hotkey (Ctrl+X)",
            Self::CoverTraffic => "Cover Traffic (T1)",
            Self::DeadManTimeout => "Dead Man's Switch (A2)",
            Self::MouseCapture => "Mouse Capture",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Theme => "Live-switches palette across Auto, Obsidian Night, Oscura, Tokyo Night, Rose Pine, Daylight, or Terminal Native.",
            Self::TextReveal => "Smoothly streams incoming messages grapheme-by-grapheme (Smooth / Fast / Instant).",
            Self::Sidebar => "Auto collapses the left sidebar below 96 columns; Shown or Hidden pins it (quick toggle: Ctrl+B).",
            Self::CompactMode => "Reduces padding between messages to show more conversation lines on screen.",
            Self::Timestamps => "Display right-aligned timestamps on messages (hover expands full time + date).",
            Self::LogoRendering => "Choose between supersampled 2x4 HD Braille, TrueColor Half-Block HD, or Kitty graphics.",
            Self::AutoCopySelect => "Automatically copy highlighted text to clipboard + OSC 52 on mouse drag release.",
            Self::TranscriptLogging => "Persist encrypted chat transcripts inside the active HiddenVault volume (Off = RAM-only).",
            Self::RenderHud => "Show live floating FPS, frame latency (ms), and PTY byte telemetry overlay (/debug fps).",
            Self::PanicConfirm => "Double-Press requires pressing Ctrl+X twice within 2s; Instant shreds immediately.",
            Self::CoverTraffic => "Emit randomized dummy packets every 2-8s to resist traffic timing analysis.",
            Self::DeadManTimeout => "Auto-wipe local identity/vault and broadcast distress after inactivity.",
            Self::MouseCapture => "Enable mouse scrolling, room/pill clicks, and modal interactions (Off allows native terminal select).",
        }
    }
}

