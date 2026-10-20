// Derived from ratatui's Terminal implementation (MIT / Apache-2.0 dual license).
// Upstream: https://github.com/ratatui/ratatui — Copyright (c) The Ratatui Developers.
// Modified for inline viewport support. See ../NOTICE and repository THIRD-PARTY-NOTICES.
//
#![allow(clippy::collapsible_if)]

use std::io::{self, Write};
use std::sync::Arc;

use ratatui::{
    CompletedFrame, Frame, TerminalOptions, Viewport,
    backend::{Backend, ClearType},
    buffer::{Buffer, Cell},
    layout::{Position, Rect, Size},
    style::{Color, Modifier},
};
use unicode_width::UnicodeWidthStr as _;

