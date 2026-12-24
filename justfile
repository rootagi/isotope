# ISOTOPE developer task runner (https://github.com/casey/just)

default:
    @just --list

# Launch the interactive Client TUI
run:
    cargo run --bin isotope

# Launch the Hub Server TUI & Operations Dashboard
server:
    cargo run --bin isotope -- server

# Launch offline Demo mode (no Tor or Hub required)
demo:
    cargo run --bin isotope -- demo

# Build release binary for the workspace
build:
    cargo build --release --workspace

# Fast compile check across all crates and targets
check:
    cargo check --workspace --all-targets

# Run full workspace test suite
test:
    cargo test --workspace --all-targets

# Run Rust integration tests in isotope-cli
test-e2e:
    cargo test -p isotope-cli --tests

# Check formatting without modifying files
fmt-check:
    cargo fmt --all -- --check

# Format all crates in the workspace
fmt:
    cargo fmt --all

# Run clippy lints across workspace
lint:
    cargo clippy --workspace --all-targets

# Build workspace API documentation
doc:
    cargo doc --workspace --no-deps

# Run security audit (requires cargo-audit)
audit:
    cargo audit

# Run license & supply-chain checks (requires cargo-deny)
deny:
    cargo deny check

# Run local CI verification subset
ci: check test doc
