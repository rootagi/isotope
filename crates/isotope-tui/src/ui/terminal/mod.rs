// Adapted from grok-build (https://github.com/xai-org/grok-build) under Apache-2.0.
// Modifications: consolidated OSC 11 probing, system appearance, Kitty keyboard negotiation,
// tmux passthrough, and display refresh pacing for ISOTOPE v6.0.

//! Startup terminal capability probing, OSC 11 background luminance detection,
//! Kitty keyboard protocol negotiation, and hardware refresh-rate pacing.

pub mod presenter;

use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crossterm::event::{
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use supports_color::Stream;

/// Detected system or terminal light/dark polarity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemAppearance {
    Dark,
    Light,
}

/// Detected terminal inline graphics capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphicsProtocol {
    /// Kitty graphics APC protocol (`\x1b_G...`).
    Kitty,
    /// iTerm2 / WezTerm inline image OSC 1337.
    ITerm2,
    /// Truecolor 24-bit Unicode half-block (`▀`) rendered directly in Ratatui cells.
    HalfBlock,
    /// Crisp Unicode Braille art fallback for basic/non-truecolor terminals.
    Braille,
}

/// User preference for logo and in-RAM Vault image rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GraphicsMode {
    /// Automatically choose best native protocol (HalfBlock truecolor / Kitty / Braille).
    #[default]
    Auto,
    /// High-resolution TrueColor Unicode half-block pixels directly in Ratatui buffer.
    HalfBlock,
    /// Kitty graphics protocol when supported, falling back to HalfBlock.
    Kitty,
    /// Classic crisp Unicode Braille art.
    Braille,
}

impl GraphicsMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "HD Braille (Auto)",
            Self::HalfBlock => "Half-Block HD",
            Self::Kitty => "Kitty Graphics",
            Self::Braille => "HD Braille",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::HalfBlock,
            Self::HalfBlock => Self::Kitty,
            Self::Kitty => Self::Braille,
            Self::Braille => Self::Auto,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Auto => Self::Braille,
            Self::HalfBlock => Self::Auto,
            Self::Kitty => Self::HalfBlock,
            Self::Braille => Self::Kitty,
        }
    }
}

/// Color depth detected on stdout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorDepth {
    TrueColor,
    Ansi256,
    Basic16,
}

/// Full terminal capability snapshot probed once at startup before EventStream starts.
#[derive(Debug, Clone, Copy)]
pub struct TerminalCaps {
    pub appearance: SystemAppearance,
    pub color_depth: ColorDepth,
    pub graphics: GraphicsProtocol,
    pub refresh_hz: u32,
    pub in_tmux: bool,
    pub is_remote: bool,
    pub supports_osc8: bool,
    pub kitty_keyboard_flags: KeyboardEnhancementFlags,
}

impl Default for TerminalCaps {
    fn default() -> Self {
        Self {
            appearance: SystemAppearance::Dark,
            color_depth: ColorDepth::TrueColor,
            graphics: GraphicsProtocol::HalfBlock,
            refresh_hz: 60,
            in_tmux: false,
            is_remote: false,
            supports_osc8: true,
            kitty_keyboard_flags: KeyboardEnhancementFlags::empty(),
        }
    }
}

impl TerminalCaps {
    /// Target frame interval paced to detected display refresh (capped at 120Hz).
    pub fn frame_interval(&self) -> Duration {
        let hz = self.refresh_hz.clamp(30, 120) as u64;
        Duration::from_micros(1_000_000 / hz)
    }

    /// Resolve effective graphics protocol given user preference.
    pub fn resolve_graphics(&self, mode: GraphicsMode) -> GraphicsProtocol {
        match mode {
            GraphicsMode::Auto => self.graphics,
            GraphicsMode::HalfBlock => {
                if self.color_depth == ColorDepth::TrueColor {
                    GraphicsProtocol::HalfBlock
                } else {
                    GraphicsProtocol::Braille
                }
            }
            GraphicsMode::Kitty => {
                if self.graphics == GraphicsProtocol::Kitty {
                    GraphicsProtocol::Kitty
                } else if self.color_depth == ColorDepth::TrueColor {
                    GraphicsProtocol::HalfBlock
                } else {
                    GraphicsProtocol::Braille
                }
            }
            GraphicsMode::Braille => GraphicsProtocol::Braille,
        }
    }
}

static PUSHED_KITTY_FLAGS: AtomicU8 = AtomicU8::new(0);
static CACHED_CAPS: OnceLock<TerminalCaps> = OnceLock::new();

/// Probe terminal capabilities once at startup (before raw-mode `EventStream` begins).
pub fn probe_terminal_caps() -> TerminalCaps {
    *CACHED_CAPS.get_or_init(probe_terminal_caps_uncached)
}

/// Access cached capabilities without triggering I/O (safe inside renderers/tests).
pub fn cached_terminal_caps() -> TerminalCaps {
    CACHED_CAPS.get().copied().unwrap_or_default()
}

