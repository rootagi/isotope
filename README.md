<p align="center">
  <img src="logo.png" width="220" alt="ISOTOPE Orbital Logo" />
</p>

<h1 align="center">ISOTOPE v0.1.0</h1>

<p align="center">
  <strong>Zero-Knowledge Post-Quantum Secure Messenger &amp; Plausible-Deniability Vault over Tor</strong><br/>
  10-Crate Rust Workspace · Noise_XX + Kyber-1024 · PQXDH Double Ratchet · Sender Keys · Ristretto255 SAG Ring Signatures · Dual-Region HiddenVault
</p>

<p align="center">
  <a href="https://github.com/rootagi/isotope/actions/workflows/ci.yml"><img src="https://github.com/rootagi/isotope/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="https://github.com/rootagi/isotope/actions/workflows/security.yml"><img src="https://github.com/rootagi/isotope/actions/workflows/security.yml/badge.svg" alt="Security" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue.svg" alt="Apache-2.0 License" /></a>
  <img src="https://img.shields.io/badge/rust-stable%20(2021%2F2024)-orange.svg" alt="Rust Stable" />
  <img src="https://img.shields.io/badge/version-0.1.0-brightgreen.svg" alt="Version 0.1.0" />
</p>

<p align="center">
  <a href="docs/architecture.md">Architecture</a> ·
  <a href="docs/deployment.md">Deployment</a> ·
  <a href="docs/shortcuts.md">Shortcuts &amp; Commands</a> ·
  <a href="SECURITY.md">Security</a> ·
  <a href="CONTRIBUTING.md">Contributing</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

<p align="center">
  <img src="assets/demo.gif" width="840" alt="ISOTOPE v0.1.0 Fluid Workspace Demo" />
</p>

---

## Quick Start

Passwords, `.onion` addresses, and Hub fingerprints never need to appear on the command line or leak into shell history (`/proc/<pid>/cmdline`):

```bash
# Build from source
cargo build --release --workspace

# 1. Start the Big-Logo Hub Server Setup Wizard & Live Operations Dashboard
./target/release/isotope server

# 2. Launch the Big-Logo Client TUI (Vault / Ghost / Shamir Recovery / Hub Bookmarks)
./target/release/isotope

# Unattended headless Hub (VPS / systemd)
./target/release/isotope server --headless --bind 127.0.0.1 --port 7878 --auto-onion

# Instant offline Fluid Workspace showcase (no Tor or Hub required)
./target/release/isotope demo
```

See [docs/deployment.md](docs/deployment.md) for Tor ControlPort `ADD_ONION`, `isotope://` invite URIs, systemd units, and cross-platform setup.

---

## Highlights (v0.1.0)

### Fluid Workspace TUI Engine
- **Adaptive HD Orbital Logo**: Supersampled `2×4` HD Braille and TrueColor Half-Block rendering (from `logo.png`) with metallic diagonal shimmer.
- **Zero-Secret Interactive Wizards**:
  - **Client Auth Wizard**: First-time setup, Dual-Region `HiddenVault` unlock (with non-blocking Argon2id spinner), Ghost RAM-only session, Shamir 3-of-5 recovery, encrypted Hub bookmarks, and inline `isotope://` URI parsing.
  - **Server Operations Dashboard**: Live peer list, smooth-revealing Markdown event stream, one-click/drag-to-copy Invite URI, centered dynamically sized Unicode QR modal (`q`), `Esc`-safe dismissal, and double-press `Ctrl+C` shutdown protection.
- **Streaming Markdown & Rich Rendering (`isotope-markdown`)**: 250+ precompiled `two-face` syntax grammars, GFM tables, Unicode LaTeX math, ASCII Mermaid diagrams, word-boundary wrapping, OSC 8 clickable links, and Unicode BiDi RTL support.
- **Flagship Comms & Vault Workflows**:
  - **Multi-Channel & E2EE DM Sidebar**: True channel-isolated routing, per-channel peer counts, unread badges, `/join`, `/leave` (or `[x]`), and clickable `◆ N pinned` drawer (`/pins`).
  - **Message Action Mode (`↑` on empty composer or click)**: Dashed `SelectionBox` with clickable `[a Accept]` (one-tap BLAKE3 file transfer), `[y Copy]`, `[r Reply]`, `[e Edit]`, `[x Del]`, `[p Pin]`, `[o Inspect]`, and `v` Verify.
  - **Quoted Reply Cards & Thread Tracing**: 2-row tinted quote cards, `↩ REPLY` / `◄ REPLIED TO` badges, and click/`g` jump-to-parent.
  - **Unified Fuzzy Controls**: `Ctrl+K` / `Ctrl+P` Quick Switcher, `Ctrl+F` inline scoped search, `Ctrl+R` fuzzy history search, `/` slash + room-user picker, and `@mention` tagging with `@ YOU` badges.
  - **Split-Pane Vault Studio (`2 VAULT`)**: Zero-disk in-RAM previewer (Markdown/Code, responsive 8/16-byte Hex Dump, Native Half-Block Image, Unified Diff), inline `/` filter, and hidden/protected `.isotope_*.json` system dotfiles (`.` to toggle).
  - **Off-Thread `TermWriter` + `Presenter`**: Synchronized output (`CSI ?2026 h/l`), zero-write empty-diff discard, Kitty keyboard negotiation, 7 themes (including OSC 11 Auto Dark/Light), local timezone display, and `/debug fps` telemetry HUD.

See [docs/shortcuts.md](docs/shortcuts.md) for the complete keybinding and slash command reference.

---

## Cryptographic Architecture

| Layer | Primitive | Guarantee |
| :--- | :--- | :--- |
| **Transport Layer 1** | `Noise_XX_25519_ChaChaPoly_BLAKE2b` | Mutual authentication & forward secrecy over Tor SOCKS5 / Multi-Hop chains |
| **Transport Layer 2** | `ML-KEM / Kyber-1024` Full-Duplex Ratchet | Post-quantum transport upgrade + automatic 3-way rekeying |
| **DM E2EE** | `PQXDH + Double Ratchet` (`isotope-crypto`) | Out-of-order forward secrecy & post-compromise security; **Hub sees 0 plaintext bytes** |
| **Channel E2EE** | `Sender Keys + Ed25519 + Epoch Rotation` | Multi-user `#channel` zero-knowledge encryption with revocation on kick/leave |
| **Anonymous Comms** | `Ristretto255 SAG Ring Signatures` (`/anon`, `Ctrl+E`) | Unforgeable 1-of-N group anonymity with **suppressed typing indicators** |
| **Local Storage** | Fixed-Size Dual-Region `HiddenVault` | Constant-size outer (Duress) + inner (Real) encrypted compartments, isolated bookmarks & opt-in transcripts |
| **Identity Recovery** | Constant-Time `GF(256)` Shamir SSS (`/backup-shards`) | M-of-N BLAKE3-checksummed recovery shards |
| **Tor Provisioning** | Async Tor ControlPort (`ADD_ONION NEW:ED25519-V3`) | Automatic `.onion:port` + `isotope://` invite URI + QR modal |

```mermaid
flowchart LR
    ClientA["Client A (TUI)"] -->|"Noise_XX + Kyber-1024 / Tor SOCKS5"| Hub["Zero-Knowledge Hub"]
    ClientB["Client B (TUI)"] -->|"Noise_XX + Kyber-1024 / Tor SOCKS5"| Hub
    Hub -->|"Blind Channel / DM / SAG Ring Routing"| ClientA
    Hub -->|"Blind Channel / DM / SAG Ring Routing"| ClientB
    ClientA --- VaultA["Dual-Region HiddenVault"]
```

Read the full deep dive in [docs/architecture.md](docs/architecture.md).

---

## Workspace Structure (10 Crates)

| Crate | Purpose |
| :--- | :--- |
| [`crates/isotope-crypto`](crates/isotope-crypto) | Noise_XX, Kyber-1024, PQXDH + Double Ratchet, Sender Keys, Ristretto255 SAG Ring Signatures, Shamir GF(256), Safety Numbers/TOFU, anomaly detection |
| [`crates/isotope-protocol`](crates/isotope-protocol) | Wire Protocol v0.1, channel-scoped `Chat` (with TTL), `DirectMessageAck`, `ChannelMembers`, E2EE envelopes, edit/retract/pin frames, HTTP mimicry |
| [`crates/isotope-vault`](crates/isotope-vault) | Encrypted block filesystem, fixed-size Dual-Region `HiddenVault`, protected system dotfiles, Hub bookmarks, opt-in FTS transcript store |
| [`crates/isotope-net`](crates/isotope-net) | Hardened SOCKS5 & multi-hop proxy chains, Tor ControlPort `ADD_ONION`, 3-hop onion packet build/peel, fixed-bucket padding & Poisson cover traffic |
| [`crates/isotope-server`](crates/isotope-server) | Zero-Knowledge Hub router, PreKey directory, strict per-channel membership & routing, DM receipt tracking, offline E2EE mailbox |
| [`crates/isotope-textarea`](crates/isotope-textarea) | Multiline terminal editor with wrap cache, undo/redo, kill ring, and atomic chips |
| [`crates/isotope-markdown`](crates/isotope-markdown) | Incremental streaming markdown, GFM tables, LaTeX math, ASCII Mermaid, and 250+ syntax grammars |
| [`crates/isotope-inline`](crates/isotope-inline) | Large-terminal (>65k cell) diffing and OSC 8 hyperlink flushing |
| [`crates/isotope-tui`](crates/isotope-tui) | Off-thread renderer, OSC 11/Kitty/refresh prober, Big-Logo Auth & Server Wizards, Fluid Workspace widgets, Client runtime |
| [`crates/isotope-cli`](crates/isotope-cli) | Minimal `isotope` binary entrypoint & full-stack E2EE integration test suite |

---

## Building, Testing & Development

Install task runner shortcuts via [`justfile`](justfile) or run Cargo directly:

```bash
# Fast workspace check
cargo check --workspace --all-targets

# Run the entire 10-crate test suite
cargo test --workspace --all-targets

# Build release binary
cargo build --release --workspace

# Optional: enable native Opus voice codec (requires libopus-dev + autotools)
cargo build --release --features voice-opus

# Or with `just`:
just ci
```

---

## Documentation

- [docs/architecture.md](docs/architecture.md) — Workspace graph, Wire Protocol v0.1, crypto handshake, Vault layout, and rendering pipeline
- [docs/deployment.md](docs/deployment.md) — Running Hubs (TUI & headless), Tor auto-onion, invite URIs, and client auth modes
- [docs/shortcuts.md](docs/shortcuts.md) — Keyboard shortcuts, slash commands, Message Action Mode, and Vault Studio keys
- [SECURITY.md](SECURITY.md) — Vulnerability disclosure, supported versions, threat model, and guarantees
- [CONTRIBUTING.md](CONTRIBUTING.md) — Developer workflow, CI checks, testing, and OPSEC review guidelines
- [CHANGELOG.md](CHANGELOG.md) — Release history and notable changes
- [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) — Community standards

---

## License & Attribution

ISOTOPE is licensed under the **Apache License, Version 2.0** (see [LICENSE](LICENSE)).

Selected TUI crates (`isotope-textarea`, `isotope-markdown`, `isotope-inline`) and terminal UI components in `isotope-tui` were adapted from [grok-build](https://github.com/xai-org/grok-build) (Copyright 2023–2026 SpaceXAI, Apache-2.0). Full attribution and modification notices are documented in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
