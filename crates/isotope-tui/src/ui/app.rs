use chrono::{DateTime, Duration, Utc};
use ratatui::layout::Rect;
use ratatui::widgets::ListState;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Instant;
use syntect::highlighting::ThemeSet;
use syntect::parsing::SyntaxSet;

use crate::ui::smooth_text::{MessageReveal, RevealMode};
use crate::ui::terminal::presenter::FrameTelemetry;
use crate::ui::terminal::GraphicsMode;
use crate::ui::theme::{Theme, ThemeKind};
use crate::ui::widgets::composer::Composer;
use crate::ui::widgets::history_search::{HistoryItem, HistorySearchState};
use crate::ui::widgets::modal_window::ModalHitAreas;
use crate::ui::widgets::palette::{CommandPaletteState, PaletteAction, PaletteEntry};
use crate::ui::widgets::selection_box::SelectionPillHits;
use crate::ui::widgets::shortcuts_bar::PendingConfirmKind;
use crate::ui::widgets::slash_dropdown::SlashDropdownState;
use crate::ui::widgets::toast::{Toast, ToastLevel};
use crate::ui::widgets::vault_preview::{SafetyVerifyModalState, VaultPreviewState};

const MAX_MESSAGES: usize = 10_000;
const MAX_SYSTEM_LOGS: usize = 1_000;
const REPLY_WIRE_PREFIX: &str = "\x1eREPLY|";

