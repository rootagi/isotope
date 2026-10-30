//! `\\begin{env}...\\end{env}` environments: matrices, cases, alignments.

use crate::buffers::unicode_display_width;

use super::Mode;
use super::commands::{render_atom, take_brace_arg};
use super::cursor::Cursor;
use super::math_box::MathBox;

