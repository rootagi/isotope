# Changelog

All notable changes to ISOTOPE are documented in this file.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [6.1.0] - 2026-12-24

### Added
- **True Multi-Channel Routing & Membership**: Added `channel` and optional `ttl` fields to `WireMessage::Chat`, `WireMessage::ChannelMembers` broadcasts, per-channel peer counts, `/leave [channel]`, and clickable `[x]` close buttons on secondary channels in the sidebar.
- **Channel Self-Destruct TTL**: `Ctrl+T` TTL now works on channel messages as well as direct messages.
- **DM Read-Receipt Reconciliation**: Added `WireMessage::DirectMessageAck` so outbound DMs reconcile to canonical server-assigned IDs and show `✓✓` read receipts accurately.
- **Pinned Messages Drawer**: Clicking `◆ N pinned` in the Room Header (or running `/pins`) opens a compact modal listing all pinned messages in the active room with Enter/click-to-jump and `u` to unpin.
- **Interactive File Offer Action**: File offer messages now expose one-tap `a` / `[a Accept]` in Message Action Mode to accept and BLAKE3-verify transfers without manually typing `/get <id>`.
- **Message Edit & Retract**: Exposed `WireMessage::MessageEdit` (`e` / `[e Edit]`) and `WireMessage::MessageRetract` (`x` / `[x Del]`) on your own messages across channels and DMs, with an inline editing banner.
- **Protected Vault System Dotfiles**: Added `is_protected_vault_entry()` in `isotope-vault`; internal `.isotope_*.json` metadata files are hidden by default (toggleable with `.` or `[. Sys]`) and blocked from shredding.
- **Non-Blocking Argon2id Unlock & Creation**: Offloaded Argon2id KDF and `HiddenVault` initialization/unlock to background threads with a live animated Braille spinner.
- **Repository & CI Modernization**: Added cross-platform GitHub Actions CI (`ci.yml`), weekly security auditing (`security.yml`), upgraded multi-platform release pipeline (`release.yml`), `dependabot.yml`, `CODEOWNERS`, issue/PR templates, `deny.toml`, `rustfmt.toml`, `.editorconfig`, `justfile`, and full `docs/` suite.

### Fixed
- **P0 Cross-Channel Leakage**: Fixed `#ops` messages leaking into `#general`; Hub now enforces channel membership via `is_in_channel` and routes via `send_to_channel`.
- **P0 ANON Typing Indicator Leak**: Suppressed `WireMessage::Typing` whenever `anon_mode` is enabled or input starts with `/`.
- **P0 Server Dashboard `Esc` Safety**: `Esc` now closes the Invite QR modal first and never kills the live Hub; shutting down requires double-pressing `Ctrl+C`.
- **P0 Typed `isotope://` URI Crash**: Parsed typed (non-bracketed) `isotope://` URIs cleanly on submit/navigation with inline validation instead of crashing on invalid ports.
- **P1 Modal Sizing & Duplicate Footers**: Fixed percentage vs row-count mismatches in `palette`, `history_search`, `selection_box`, and `vault_preview` (all 60 Safety Number digits & QR now display completely) and removed redundant inner footers.
- **P1 Server Invite QR Clipping**: Converted Invite QR from a narrow 34-col side panel to a dynamically sized centered modal overlay.
- **P1 SelectionBox Timestamp Bleed**: Aligned `SelectionBox` right border and cleared the pill row cleanly so timestamps never bleed across `┆`.
- **P1 Toast & Reply Banner Overlap**: Anchored floating toasts above the reply/edit banner when active.
- **P1 Hub Connect `↑`/`↓` Navigation**: Enabled `Up`/`Down`/`Tab`/`BackTab` navigation across all visible Hub Connect form fields.
- **P1 Shamir 3-of-5 Card Layout**: Widened card with single-line shard rows and a pinned bottom action bar.
- **P2 Polish**: Local timezone timestamps everywhere, fixed spurious `⇣ Scrolled up` banner, removed dangling `│` in `ShortcutsBar`, single-Enter exact `/verify <peer>` match, responsive 8/16-byte Hex Dump, uniform 3-row Intel HUD cards, widened Help overlay, word-boundary wrapping in `smooth_text`, sorted `PeerList`, `You DM` sender label, hidden `Save Bookmark` in Ghost mode, `1 peer` grammar, and unified `v6.1.0` version strings.

### Removed
- Removed legacy `v1.0.0` release/tag and old `.github/workflows/rust.yml` (superseded by `.github/workflows/ci.yml`).
