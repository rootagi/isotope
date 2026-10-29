//! Core renderer: sequences, commands, scripts, fractions, accents.

use std::fmt::Write as _;

use super::cursor::Cursor;
use super::environments::render_environment;
use super::math_box::MathBox;
use super::symbols::{
    map_mathbb, map_mathbf, map_mathcal, map_mathfrak, symbol, to_subscript, to_superscript,
};
use super::{MAX_DEPTH, Mode};

/// Render an atom's source to a flat (single-line) Unicode string.
/// Atoms are arguments to commands (fraction sides, script bodies, accent targets).
/// They always render flat; multi-row content inside them joins with `; `.
pub(super) fn render_atom(atom: &str, depth: usize, mode: Mode) -> String {
    let mut cursor = Cursor::new(atom);
    let mut out = MathBox::new(true);
    render_sequence(&mut cursor, &mut out, depth + 1, mode, None);
    out.into_lines().concat()
}

