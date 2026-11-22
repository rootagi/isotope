//! Fluid Workspace Comms chat viewport with 1-row Room Header, floating inline `Ctrl+F`
//! Search Bar, left accent rails (`┃`), quoted reply context, clickable messages &
//! `SelectionBox` pills, smooth text reveal, Hero Welcome Card, Reply Banner, and
//! Mode-Chip Composer.

use chrono::{Local, Utc};
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, List, ListItem, Paragraph, Widget};
use ratatui::Frame;
use std::path::Path;
use unicode_width::UnicodeWidthStr;

use crate::ui::app::{ActiveModal, AppState, Focus, MessageKind};
use crate::ui::color::blend_color;
use crate::ui::glyphs;
use crate::ui::theme::{wave_brightness, Theme};
use crate::ui::widgets::logo::render_hero_card;
use crate::ui::widgets::modal_window::{render_modal_window, ModalHitAreas};
use crate::ui::widgets::scrollbar::{render_scrollbar, split_area_for_scrollbar};
use crate::ui::widgets::selection_box::{render_selection_box_overlay, SelectionPillHits};
use crate::ui::widgets::slash_dropdown::truncate_width;
use crate::ui::widgets::toast::render_toast;

