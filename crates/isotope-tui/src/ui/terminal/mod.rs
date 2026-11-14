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

