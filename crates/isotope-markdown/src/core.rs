//! Headless markdown analysis sharing Grok Build's exact `pulldown-cmark` config.
//!
//! This crate depends only on `pulldown-cmark`, so it can be used without pulling in the terminal-rendering stack (syntect, ratatui, two-face).
//! [`parser_options`] is the single source of truth for the parser feature set.
//! `xai-grok-markdown` uses the same options, so analysis matches what Grok Build renders.
//!
//! After parsing, Grok applies [`offset_events`]: only `~~…~~` counts as strikethrough.
//! Single-tilde pairs (`~text~`), which pulldown treats as strike, are demoted to literal `~` text so LLM output like `~**10%**` is not struck.

#![deny(clippy::indexing_slicing)]

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::ops::Range;

