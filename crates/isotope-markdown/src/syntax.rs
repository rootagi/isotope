//! Syntax highlighting support using syntect.

use std::io::Cursor;
use std::path::Path;
use std::sync::OnceLock;

use syntect::{
    dumps::from_uncompressed_data,
    easy::HighlightLines,
    highlighting::{Theme as SyntectTheme, ThemeSet},
    parsing::{SyntaxReference, SyntaxSet},
};

