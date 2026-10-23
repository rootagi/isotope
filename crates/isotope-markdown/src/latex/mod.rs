//! Best-effort conversion of LaTeX math to Unicode plain text.
//!
//! Converts TeX math source (the content of `$...$`, `$$...$$`, `\(...\)`, `\[...\]`) into a readable Unicode approximation for terminal display:
//!
//! - Greek letters and symbol commands (`\alpha` → `α`, `\le` → `≤`, …)
//! - Superscripts/subscripts (`x^2` → `x²`, `a_1` → `a₁`) with `^(...)`/`_(...)` fallback when a char has no Unicode script form
//! - Fractions (`\frac{1}{2}` → `½`, `\frac{a+b}{c}` → `(a+b)/c`)
//! - Roots (`\sqrt{x}` → `√x`, `\sqrt[3]{x}` → `∛x`)
//! - Alphabets (`\mathbb{R}` → `ℝ`, `\mathcal{L}` → `ℒ`, `\mathbf{v}` → `𝐯`)
//! - Accents via combining marks (`\hat{x}` → `x̂`, `\vec{v}` → `v⃗`)
//! - Environments (`aligned`, `cases`, `pmatrix`, …) → multi-line layout
//!
//! The converter never panics and always produces *some* output (unknown commands degrade to their bare name).
//! Callers decide whether to use the conversion or fall back to raw TeX source.

mod commands;
mod cursor;
mod environments;
mod math_box;
mod symbols;

#[cfg(test)]
mod tests;

use commands::render_sequence;
use cursor::Cursor;
use math_box::MathBox;

/// Inputs larger than this are not converted (callers fall back to raw display).
/// Guards the streaming hot path: the tail is re-rendered on every chunk, so conversion cost must stay trivially small.
pub(crate) const MAX_MATH_SOURCE_LEN: usize = 4096;

/// Hard cap on group-nesting recursion.
/// Inputs deeper than this render their remaining content flatly rather than recursing further.
const MAX_DEPTH: usize = 32;

