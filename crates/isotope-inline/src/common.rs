use std::io::{self, Write};

use crossterm::{
    QueueableCommand as _,
    terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate},
};
use ratatui::{
    layout::{Rect, Size},
    prelude::Backend,
};

use crate::Terminal;

