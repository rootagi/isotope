//! Floating Sticky Channel Header with fade + Toggleable `/debug fps` Render Telemetry HUD.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Widget};

use crate::ui::color::blend_color;
use crate::ui::terminal::presenter::FrameTelemetry;
use crate::ui::theme::Theme;

