//! Real-telemetry Intel HUD showing actual uptime, OS RSS memory, measured TX/RX throughput,
//! Kyber-1024 rekey epoch, proxy hop chain, behavioral anomaly status, and live event logs.

use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Gauge, Paragraph, Wrap};
use ratatui::Frame;

use isotope_crypto::noise::REKEY_MESSAGE_THRESHOLD;
use crate::ui::app::AppState;
use crate::ui::glyphs;

