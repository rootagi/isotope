# Third-Party Notices

This repository (`ISOTOPE`, licensed under the Apache License, Version 2.0) incorporates,
vendors, and adapts terminal user interface (TUI) crates and components from the following
open-source project:

---

## grok-build

- **Source Repository:** https://github.com/xai-org/grok-build
- **Copyright:** Copyright 2023-2026 SpaceXAI (xAI)
- **License:** Apache License, Version 2.0 (see `LICENSE` in the root of this repository)

### Vendored & Adapted Crates / Files (Apache-2.0 §4(b) Notice of Modifications)

1. **`crates/isotope-textarea/`** (vendored & repackaged from `xai-ratatui-textarea`; original `NOTICE` retained in `crates/isotope-textarea/NOTICE`) — Multiline terminal textarea editor, wrap cache, undo/redo, kill ring, and atomic text elements.
2. **`crates/isotope-markdown/`** (vendored & adapted from `xai-grok-markdown` + `xai-grok-markdown-core` embedded as `src/core.rs`) — Incremental O(N) streaming markdown renderer, GFM tables, Unicode LaTeX math, ASCII Mermaid diagrams, OSC 8 URL scanning, and 250+ precompiled `two-face` syntect grammars.
3. **`crates/isotope-inline/`** (vendored & repackaged from `xai-ratatui-inline`; original `NOTICE` retained in `crates/isotope-inline/NOTICE`) — Large-terminal (>65k cell) diffing, OSC 8 hyperlink flushing, and zero-write empty-diff discard.
4. **Adapted UI & Rendering Components in `crates/isotope-tui/src/ui/`**:
   - `color.rs`, `glyphs.rs`, `theme.rs`, `sync_render.rs`, `bidi.rs`, `graphics.rs`
   - `terminal/mod.rs` (OSC 11 luminance detection, system appearance, Kitty keyboard negotiation, tmux passthrough, display refresh probing)
   - `terminal/presenter.rs` (off-thread `TermWriter` & backpressure-aware `Presenter`)
   - `widgets/{composer,help_overlay,history_search,logo,modal_window,palette,scrollbar,selection_box,settings_modal,shortcuts_bar,slash_dropdown,timeline,toast}.rs`

All adapted components have been modified for ISOTOPE's zero-knowledge post-quantum messenger architecture, encrypted Vault, and Tor networking workflows.
