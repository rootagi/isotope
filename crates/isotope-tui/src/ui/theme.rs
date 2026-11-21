//! Multi-theme truecolor & 256-color palette system with smooth wave/pulse helpers.
//!
//! Adapted from `xai-org/grok-build` (`xai-grok-pager-render/src/theme/`,
//! Copyright 2023-2026 SpaceXAI, Apache-2.0) and modified for ISOTOPE.

use ratatui::style::{Color, Modifier, Style};
use std::f32::consts::PI;
use std::sync::OnceLock;

use crate::ui::color::nearest_indexed;

