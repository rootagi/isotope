//! `\\begin{env}...\\end{env}` environments: matrices, cases, alignments.

use crate::buffers::unicode_display_width;

use super::Mode;
use super::commands::{render_atom, take_brace_arg};
use super::cursor::Cursor;
use super::math_box::MathBox;

/// Render `\begin{env}...\end{env}`. The `\begin` name was already consumed.
pub(super) fn render_environment(
    cursor: &mut Cursor<'_>,
    out: &mut MathBox,
    depth: usize,
    mode: Mode,
) {
    let Some(env_name) = take_brace_arg(cursor) else {
        return;
    };
    let env_name = env_name.trim().trim_end_matches('*');

    // Capture body source until the matching `\end{name}`, tracking nesting of same-named environments
    // The scan reads raw source from the cursor
    let body_start = cursor.pos;
    let mut body_end = cursor.src.len();
    let mut resume = cursor.src.len();
    let mut nest = 0usize;
    let mut search = cursor.pos;
    while search < cursor.src.len() {
        let Some(rest) = cursor.src.get(search..) else {
            break;
        };
        let Some(rel) = rest.find('\\') else {
            break;
        };
        let bs_pos = search + rel;
        let Some(after_bs) = cursor.src.get(bs_pos + 1..) else {
            break;
        };
        let kw_len = if command_at(after_bs, "begin") {
            "begin".len()
        } else if command_at(after_bs, "end") {
            "end".len()
        } else {
            // Not begin/end: skip the backslash and the char after it (so `\\` and `\{` never confuse the scan)
            let skip = after_bs.chars().next().map_or(0, char::len_utf8);
            search = bs_pos + 1 + skip.max(1);
            continue;
        };
        let is_begin = kw_len == "begin".len();
        let mut probe = Cursor {
            src: cursor.src,
            pos: bs_pos + 1 + kw_len,
        };
        let arg = take_brace_arg(&mut probe).map(|a| a.trim().trim_end_matches('*'));
        if arg == Some(env_name) {
            if is_begin {
                nest += 1;
            } else if nest == 0 {
                body_end = bs_pos;
                resume = probe.pos;
                break;
            } else {
                nest -= 1;
            }
        }
        search = probe.pos.max(bs_pos + 1 + kw_len);
    }
    cursor.pos = resume;
    let Some(mut body) = cursor.src.get(body_start..body_end.min(cursor.src.len())) else {
        return;
    };

    // Optional column spec for array environments: `\begin{array}{ll}`.
    if env_name == "array" || env_name == "alignat" {
        let mut probe = Cursor::new(body);
        probe.skip_ws();
        if probe.peek() == Some('{') {
            probe.bump();
            let _ = probe.read_group_body();
            let Some(rest) = body.get(probe.pos..) else {
                return;
            };
            body = rest;
        }
    }
    let rows = env_rows_to_strings(body, env_name, out.flat, depth, mode);
    out.hcat_rows(rows);
}

/// `true` if `rest` starts with command word `word` NOT followed by another ASCII letter (so `\endx` is not mistaken for `\end`).
fn command_at(rest: &str, word: &str) -> bool {
    rest.starts_with(word)
        && !rest
            .get(word.len()..)
            .and_then(|s| s.chars().next())
            .is_some_and(|c| c.is_ascii_alphabetic())
}

