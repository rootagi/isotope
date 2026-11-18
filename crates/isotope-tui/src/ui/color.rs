//! RGB & 256-color blending, fading, receding, and modal backdrop dimming helpers.
//!
//! Adapted from `xai-org/grok-build` (`xai-grok-pager-render/src/render/color.rs`,
//! Copyright 2023-2026 SpaceXAI, Apache-2.0) and modified for ISOTOPE.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};
use ratatui::text::{Line, Span};

const CUBE_VALUES: [u8; 6] = [0, 95, 135, 175, 215, 255];

