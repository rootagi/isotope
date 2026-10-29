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

/// Core renderer: walks `cursor`, appending Unicode to `out`.
///
/// `stop_at` optionally terminates the sequence at an unbalanced `}` (used when rendering inside a group whose `{` was consumed by the caller).
pub(super) fn render_sequence(
    cursor: &mut Cursor<'_>,
    out: &mut MathBox,
    depth: usize,
    mode: Mode,
    stop_at: Option<char>,
) {
    while let Some(ch) = cursor.peek() {
        if Some(ch) == stop_at {
            cursor.bump();
            return;
        }
        match ch {
            '\\' => {
                cursor.bump();
                render_command(cursor, out, depth, mode);
            }
            '{' => {
                cursor.bump();
                if depth >= MAX_DEPTH {
                    // Too deep: render the group body flat, without recursing.
                    out.push_str(cursor.read_group_body());
                } else {
                    // Render the group body into the same box so environments inside groups keep their 2D layout
                    let body = cursor.read_group_body();
                    let mut sub = Cursor::new(body);
                    render_sequence(&mut sub, out, depth + 1, mode, None);
                }
            }
            '}' => {
                // Unbalanced closing brace: drop it.
                cursor.bump();
            }
            '^' => {
                cursor.bump();
                render_script(cursor, out, depth, mode, Script::Super);
            }
            '_' => {
                cursor.bump();
                render_script(cursor, out, depth, mode, Script::Sub);
            }
            '~' => {
                cursor.bump();
                out.push(' ');
            }
            '&' => {
                // Alignment marker outside an environment: drop.
                cursor.bump();
            }
            '$' => {
                // Stray math delimiter inside math: drop.
                cursor.bump();
            }
            '-' if mode == Mode::Math => {
                cursor.bump();
                out.push('−');
            }
            '\'' if mode == Mode::Math => {
                cursor.bump();
                out.push('′');
            }
            c if c.is_whitespace() => {
                cursor.skip_ws();
                // TeX ignores whitespace runs (including newlines); keep a single space for readability
                if !out.at_line_start() && !out.ends_with_space() {
                    out.push(' ');
                }
            }
            c => {
                cursor.bump();
                out.push(c);
            }
        }
    }
}

/// Which script position is being rendered.
#[derive(Copy, Clone, PartialEq, Eq)]
enum Script {
    Super,
    Sub,
}

/// Render `^atom` / `_atom` using Unicode script chars when every char of the rendered atom has a script form; otherwise `^x` / `^(...)` fallback.
/// Word-like atoms take the fallback even when fully mappable: labels like `p_{\text{torso}}` or `x_{max}` would become long runs like `pₜₒᵣₛₒ`.
fn render_script(
    cursor: &mut Cursor<'_>,
    out: &mut MathBox,
    depth: usize,
    mode: Mode,
    kind: Script,
) {
    let Some(atom) = cursor.read_atom() else {
        out.push(match kind {
            Script::Super => '^',
            Script::Sub => '_',
        });
        return;
    };
    let rendered = render_atom(atom, depth, mode);
    let mapped: Option<String> = if script_atom_is_wordlike(atom, &rendered) {
        None
    } else {
        rendered
            .chars()
            .map(|c| match kind {
                Script::Super => to_superscript(c),
                Script::Sub => to_subscript(c),
            })
            .collect()
    };
    match mapped {
        Some(s) if !s.is_empty() => out.push_str(&s),
        _ => {
            out.push(match kind {
                Script::Super => '^',
                Script::Sub => '_',
            });
            if rendered.chars().count() > 1 {
                let _ = write!(out, "({rendered})");
            } else {
                out.push_str(&rendered);
            }
        }
    }
}

/// `true` if a script atom is a word-like label rather than indices.
/// the source routes through a text-family command (`\text{…}`, `\mathrm{…}`, `\operatorname{…}`, …): the author marked the content as a word; the rendered form contains a run of 3+ ASCII letters: multi-letter runs read as words (`max`, `torso`). Oneor two-letter runs read as indices (`ij`, `th`) and stay compact.
fn script_atom_is_wordlike(atom: &str, rendered: &str) -> bool {
    // `\text` also catches `\textrm`/`\textbf`/`\textit`/`\textsf`/`\texttt`/`\textnormal` by prefix; `\math…` variants and box commands likewise
    const TEXT_MARKERS: [&str; 8] = [
        "\\text",
        "\\mathrm",
        "\\mathsf",
        "\\mathtt",
        "\\mathit",
        "\\operatorname",
        "\\mbox",
        "\\hbox",
    ];
    if TEXT_MARKERS.iter().any(|m| atom.contains(m)) {
        return true;
    }
    let mut run = 0usize;
    for c in rendered.chars() {
        if c.is_ascii_alphabetic() {
            run += 1;
            if run >= 3 {
                return true;
            }
        } else {
            run = 0;
        }
    }
    false
}

