<p align="center">
  <img src="logo.png" width="220" alt="ISOTOPE Orbital Logo" />
</p>

<h1 align="center">ISOTOPE v6.0.0</h1>

<p align="center">
  <strong>Zero-Knowledge Post-Quantum Secure Messenger &amp; Plausible-Deniability Vault over Tor</strong><br/>
  10-Crate Rust Workspace · Noise_XX + Kyber-1024 · PQXDH Double Ratchet · Sender Keys · Ristretto255 SAG Ring Signatures · Dual-Region HiddenVault
</p>

---

## Highlights (v6.0.0)

### Minimal Zero-Secret CLI & Big-Logo Interactive TUI Flows
Passwords, `.onion` addresses, and Hub fingerprints never need to appear on the command line or leak into shell history (`/proc/<pid>/cmdline`):

```bash
# Launch the Big-Logo Client TUI (Welcome / Sign-In / Create Identity / Ghost / Shamir Recovery / Hub Bookmarks)
isotope
isotope client

# Launch the Big-Logo Hub Server Setup Wizard & Live Operations Dashboard (with Tor v3 Auto-Onion & Invite QR)
isotope server

# Unattended headless Hub deployment (VPS / systemd)
isotope server --headless --bind 127.0.0.1 --port 7878 --auto-onion

# Instant offline showcase (no Tor or server required)
isotope demo
```

### Grok-Build-Powered Terminal UI Engine
- **Big HD Orbital Logo**: Native TrueColor Half-Block pixel rendering (from `logo.png`) with metallic diagonal shimmer and automatic Unicode Braille fallback.
- **Full Streaming Markdown Engine (`isotope-markdown`)**: 250+ precompiled `two-face` syntax grammars, GFM tables, Unicode LaTeX math, ASCII Mermaid diagrams, OSC 8 clickable links, and Unicode BiDi RTL support.
- **Flagship Interactive Controls**:
  - `Ctrl+P` — Unified fuzzy **Command Palette** (channels, commands, peers, Vault files, themes, diagnostics)
  - `Ctrl+R` — **Fuzzy Message & Command History Search**
  - `Ctrl+O` — Full-screen **Message Inspector** + dashed-border `SelectionBox` (`┆`) & **Vertical Timeline Tick Rail**
  - `Ctrl+,` / `Ctrl+/` — Live Settings (7 themes including **OSC 11 Auto Dark/Light**) & searchable Shortcuts overlay
  - `/preview <file>` (or `p` in Vault tab) — **Zero-Disk In-RAM Vault Previewer** (Syntax-highlighted Code/Markdown, Hex Dump, Unified Diff, and Native Half-Block Image viewer, zeroized on close)
  - `/verify <peer>` — **60-Digit Safety Number + 6 Visual Glyphs + Terminal QR Code** with TOFU / MITM key-change alerts
  - `/debug fps` — Live Render Telemetry HUD (FPS, frame time ms, PTY bytes/frame, empty-diff skips)
- **Off-Thread `TermWriter` + `Presenter`**: Synchronized output (`CSI ?2026 h/l`), zero-write empty-diff discard, Kitty keyboard negotiation, and hardware refresh pacing (up to 120Hz).

### Zero-Knowledge Cryptographic Architecture
| Layer | Primitive | Guarantee |
| :--- | :--- | :--- |
| **Transport Layer 1** | `Noise_XX_25519_ChaChaPoly_BLAKE2b` | Mutual authentication & forward secrecy over Tor SOCKS5 / Multi-Hop chains |
| **Transport Layer 2** | `ML-KEM / Kyber-1024` Full-Duplex Ratchet | Post-quantum transport upgrade + automatic 3-way rekeying |
| **DM E2EE** | `PQXDH + Double Ratchet` (`isotope-crypto`) | Out-of-order forward secrecy & post-compromise security; **Hub sees 0 plaintext bytes** |
| **Channel E2EE** | `Sender Keys + Ed25519 + Epoch Rotation` | Multi-user `#channel` zero-knowledge encryption with revocation on kick/leave |
| **Anonymous Comms** | `Ristretto255 SAG Ring Signatures` (`/anon`) | Unforgeable, cryptographically verified 1-of-N group anonymity |
| **Local Storage** | Fixed-Size Dual-Region `HiddenVault` | Constant-size outer (Duress) + inner (Real) encrypted compartments, isolated bookmarks & opt-in transcripts |
| **Identity Recovery** | Constant-Time `GF(256)` Shamir SSS (`/backup-shards`) | M-of-N BLAKE3-checksummed recovery shards |
| **Tor Provisioning** | Async Tor ControlPort (`ADD_ONION NEW:ED25519-V3`) | Automatic `.onion:port` + `isotope://` invite URI + QR code inside Server Dashboard |

---

## Workspace Structure (10 Crates)

- `crates/isotope-crypto` — Noise_XX, Kyber-1024, PQXDH + Double Ratchet, Sender Keys, Ristretto255 SAG Ring Signatures, Shamir GF(256), Safety Numbers/TOFU, Anomaly detection
- `crates/isotope-protocol` — Wire Protocol v6, E2EE envelopes, multi-channel/pin/edit/retract frames, HTTP mimicry
- `crates/isotope-vault` — Encrypted block filesystem, fixed-size Dual-Region `HiddenVault`, encrypted Hub bookmarks, opt-in FTS transcript store
- `crates/isotope-net` — Hardened SOCKS5 & multi-hop proxy chains, Tor ControlPort `ADD_ONION`, 3-hop onion packet build/peel, fixed-bucket padding & Poisson cover traffic
- `crates/isotope-server` — Zero-Knowledge Hub router, PreKey directory, multi-channel subscriptions, offline E2EE mailbox, live telemetry handle
- `crates/isotope-textarea` — Multiline terminal editor with wrap cache, undo/redo, kill ring, and atomic chips
- `crates/isotope-markdown` — Incremental streaming markdown, GFM tables, LaTeX math, ASCII Mermaid, and 250+ syntax grammars
- `crates/isotope-inline` — Large-terminal (>65k cell) diffing and OSC 8 hyperlink flushing
- `crates/isotope-tui` — Off-thread renderer, OSC 11/Kitty/refresh prober, Big-Logo Auth & Server Wizards, Command Palette, History Search, Timeline Rail, SelectionBox, In-RAM Vault Previewer, Client runtime
- `crates/isotope-cli` — Minimal `isotope` binary entrypoint & full-stack integration test suite

---

## Building & Testing

```bash
# Build release binary
cargo build --release --workspace

# Run the entire 10-crate test suite
cargo test --workspace --all-targets

# Optional: enable native Opus voice codec (requires libopus-dev + autotools)
cargo build --release --features voice-opus
```

---

## License & Attribution

ISOTOPE is licensed under the **Apache License, Version 2.0** (see [LICENSE](LICENSE)).

Selected TUI crates (`isotope-textarea`, `isotope-markdown`, `isotope-inline`) and terminal UI components in `isotope-tui` were adapted from [grok-build](https://github.com/xai-org/grok-build) (Copyright 2023-2026 SpaceXAI, Apache-2.0). Full attribution and modification notices are documented in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
