//! Terminal color support detection and color conversion utilities.
//!
//! Detects the terminal's color capabilities and downgrades RGB colors to the appropriate level when needed.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

use anstyle::{Ansi256Color, AnsiColor, Color, RgbColor};

