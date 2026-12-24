# Contributing to ISOTOPE

Thank you for contributing to ISOTOPE!

## Prerequisites

- **Rust toolchain** (`stable` — workspace uses editions `2021` and `2024`)
- **System libraries (Linux)**:
  ```bash
  sudo apt-get install -y libssl-dev pkg-config build-essential libasound2-dev cmake clang llvm
  ```
- **System libraries (macOS)**:
  ```bash
  brew install pkg-config cmake
  ```
- **Optional**: [`just`](https://github.com/casey/just) for running workspace tasks, `cargo-audit`, `cargo-deny`, and `tor` for live onion tests.

## Quick Commands

```bash
just check      # cargo check --workspace --all-targets
just test       # cargo test --workspace --all-targets
just test-e2e   # cargo test -p isotope-cli --tests
just build      # cargo build --release --workspace
just lint       # cargo clippy --workspace --all-targets
just fmt-check  # cargo fmt --all -- --check
just doc        # cargo doc --workspace --no-deps
just ci         # check + test + doc
```

## Repository Conventions

- **Workspace versions**: All crates inherit `version`, `license`, `authors`, and `repository` from the root `Cargo.toml`. Keep `crates/isotope-cli/src/main.rs`, `auth.rs`, `server_tui.rs`, and `logo.rs` version strings in sync (enforced by CI).
- **Commit style**: Use concise scoped prefixes such as `isotope-crypto:`, `isotope-server:`, `isotope-tui:`, `docs:`, `ci:`, or `chore:`.
- **No secrets or runtime state**: Never commit `.vault`, `.id`, `server_state.json`, `downloads/`, or `/target/`.
- **OPSEC & zeroization checklist**:
  - Do not leak plaintext, typing indicators, or identity metadata in anonymous (`anon_mode` / `/anon`) flows.
  - Zeroize decrypted in-memory buffers (`zeroize`) on drop.
  - Never write decrypted Vault contents to disk for previewing.
- **CI checks**:
  - Required on PRs: `hygiene`, `test` (Linux, macOS, Windows), `build-release`, and `secret-scan`.
  - Advisory (surfaced without blocking unrelated PRs while vendored crates are modernized): `fmt`, `clippy`, `docs`, `cargo-audit`, `cargo-deny`, and `shellcheck`.

## Third-Party Attribution

Components in `isotope-textarea`, `isotope-markdown`, `isotope-inline`, and selected UI modules in `isotope-tui` are adapted from `grok-build` (Apache-2.0). Preserve existing `NOTICE` files and update `THIRD_PARTY_NOTICES.md` if you vendor or adapt additional Apache-2.0 code.
