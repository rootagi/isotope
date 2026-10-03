#!/usr/bin/env bash
# ==============================================================================
#  ISOTOPE — Automated Installer & Setup Script (Linux / macOS)
#  v4.0.0 — Post-Quantum Secure Messaging over Tor
# ==============================================================================
set -euo pipefail

# ── Colors ─────────────────────────────────────────────────────────────────────
RED='\033[0;31m'
GREEN='\033[0;32m'
YELLOW='\033[1;33m'
CYAN='\033[0;36m'
BOLD='\033[1m'
DIM='\033[2m'
NC='\033[0m' # No Color

# ── Helpers ────────────────────────────────────────────────────────────────────
info()    { echo -e "${CYAN}[INFO]${NC}  $*"; }
success() { echo -e "${GREEN}[OK]${NC}    $*"; }
warn()    { echo -e "${YELLOW}[WARN]${NC}  $*"; }
error()   { echo -e "${RED}[ERROR]${NC} $*" >&2; exit 1; }
step()    { echo -e "\n${BOLD}${CYAN}══ $* ${NC}"; }
divider() { echo -e "${DIM}────────────────────────────────────────────────────${NC}"; }

banner() {
cat << 'EOF'

  ██╗███████╗ ██████╗ ████████╗ ██████╗ ██████╗ ███████╗
  ██║██╔════╝██╔═══██╗╚══██╔══╝██╔═══██╗██╔══██╗██╔════╝
  ██║███████╗██║   ██║   ██║   ██║   ██║██████╔╝█████╗
  ██║╚════██║██║   ██║   ██║   ██║   ██║██╔═══╝ ██╔══╝
  ██║███████║╚██████╔╝   ██║   ╚██████╔╝██║     ███████╗
  ╚═╝╚══════╝ ╚═════╝    ╚═╝    ╚═════╝ ╚═╝     ╚══════╝

       Post-Quantum Secure Messaging over Tor — v4.0.0
       Automated Installer for Linux / macOS
EOF
echo ""
}

# ── Detect OS ──────────────────────────────────────────────────────────────────
detect_os() {
    OS="$(uname -s)"
    ARCH="$(uname -m)"
    case "$OS" in
        Linux*)  OS_TYPE="linux" ;;
        Darwin*) OS_TYPE="macos" ;;
        *)       error "Unsupported OS: $OS. Use install.ps1 on Windows." ;;
    esac
    info "Detected: ${BOLD}${OS_TYPE}/${ARCH}${NC}"
}

# ── Check for root (warn but don't block) ──────────────────────────────────────
check_root() {
    if [[ "$EUID" -eq 0 ]]; then
        warn "Running as root. Tor and Rust install will proceed, but identity files will be owned by root."
    fi
}

# ── Install system dependencies ────────────────────────────────────────────────
install_dependencies() {
    step "Installing System Dependencies"

    if [[ "$OS_TYPE" == "linux" ]]; then
        if command -v apt-get &>/dev/null; then
            info "Detected apt (Debian/Ubuntu)"
            sudo apt-get update -qq
            sudo apt-get install -y \
                tor \
                curl \
                git \
                build-essential \
                pkg-config \
                libssl-dev \
                libasound2-dev \
                cmake \
                clang \
                llvm \
                2>/dev/null
            success "apt dependencies installed."

        elif command -v dnf &>/dev/null; then
            info "Detected dnf (Fedora/RHEL)"
            sudo dnf install -y \
                tor \
                curl \
                git \
                gcc \
                gcc-c++ \
                make \
                openssl-devel \
                alsa-lib-devel \
                cmake \
                clang \
                llvm \
                2>/dev/null
            success "dnf dependencies installed."

        elif command -v pacman &>/dev/null; then
            info "Detected pacman (Arch Linux)"
            sudo pacman -Sy --noconfirm \
                tor \
                curl \
                git \
                base-devel \
                openssl \
                alsa-lib \
                cmake \
                clang \
                llvm \
                2>/dev/null
            success "pacman dependencies installed."

        else
            warn "Unknown package manager. Please manually install: tor, curl, git, build-essential, libssl-dev, libasound2-dev, cmake, clang"
        fi

    elif [[ "$OS_TYPE" == "macos" ]]; then
        if ! command -v brew &>/dev/null; then
            info "Homebrew not found. Installing Homebrew..."
            /bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)"
        fi
        info "Installing macOS dependencies via Homebrew..."
        brew install tor curl git cmake pkg-config 2>/dev/null || true
        success "Homebrew dependencies installed."
    fi
}

# ── Install Rust ───────────────────────────────────────────────────────────────
install_rust() {
    step "Checking Rust Toolchain"
    if command -v cargo &>/dev/null; then
        RUST_VER="$(cargo --version)"
        success "Rust already installed: ${RUST_VER}"
        info "Updating Rust to latest stable..."
        rustup update stable 2>/dev/null || true
    else
        info "Rust not found. Installing via rustup..."
        curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable
        # Source the cargo env for the current session
        # shellcheck source=/dev/null
        source "$HOME/.cargo/env"
        success "Rust installed: $(cargo --version)"
    fi
}

# ── Build ISOTOPE ──────────────────────────────────────────────────────────────
build_isotope() {
    step "Building ISOTOPE (Release Mode)"
    info "This may take a few minutes on first build (compiling cryptographic dependencies)..."

    SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

    if [[ ! -f "$SCRIPT_DIR/Cargo.toml" ]]; then
        error "Cargo.toml not found. Run this script from the isotope project root directory."
    fi

    cargo build --release --manifest-path "$SCRIPT_DIR/Cargo.toml"

    BINARY="$SCRIPT_DIR/target/release/isotope"
    if [[ ! -f "$BINARY" ]]; then
        error "Build succeeded but binary not found at: $BINARY"
    fi
    success "Build complete: ${BOLD}$BINARY${NC}"
}

# ── Install binary to PATH ─────────────────────────────────────────────────────
install_binary() {
    step "Installing Binary to PATH"
    BINARY="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/target/release/isotope"

    INSTALL_DIR="/usr/local/bin"
    if [[ ! -w "$INSTALL_DIR" ]]; then
        INSTALL_DIR="$HOME/.local/bin"
        mkdir -p "$INSTALL_DIR"
        # Ensure ~/.local/bin is on PATH in profile
        PROFILE_FILE="$HOME/.bashrc"
        [[ -f "$HOME/.zshrc" ]] && PROFILE_FILE="$HOME/.zshrc"
        if ! grep -q "$HOME/.local/bin" "$PROFILE_FILE" 2>/dev/null; then
            echo 'export PATH="$HOME/.local/bin:$PATH"' >> "$PROFILE_FILE"
            info "Added ~/.local/bin to PATH in $PROFILE_FILE"
            warn "Run: source $PROFILE_FILE  (or open a new terminal) to use 'isotope' globally."
        fi
    fi

    cp "$BINARY" "$INSTALL_DIR/isotope"
    chmod +x "$INSTALL_DIR/isotope"
    success "Installed to: ${BOLD}$INSTALL_DIR/isotope${NC}"
}

# ── Configure Tor ──────────────────────────────────────────────────────────────
configure_tor() {
    step "Configuring Tor Service"

    if [[ "$OS_TYPE" == "linux" ]]; then

        # ── Strategy 1: systemctl with a proper tor unit file ──────────────────
        # Check the unit FILE (not just running units) so freshly installed packages work.
        if command -v systemctl &>/dev/null && systemctl list-unit-files tor.service &>/dev/null 2>&1; then
            info "Found tor.service unit. Enabling and starting via systemctl..."
            sudo systemctl enable tor --now
            sleep 2
            if systemctl is-active --quiet tor; then
                success "Tor system service is active on port 9050."
                _verify_tor_port
                return
            else
                warn "systemctl start tor failed. Falling back to user-space Tor."
            fi
        fi

        # ── Strategy 2: write a clean user-space torrc and run with -f ─────────
        # We CANNOT rely on CLI flags alone because tor always loads /etc/tor/torrc
        # first and that may have a DataDirectory pointing to a root-owned path.
        # Using  tor -f <our_file>  completely replaces the config and avoids the
        # permission error: "Directory /var/lib/tor/... cannot be read"
        if command -v tor &>/dev/null; then
            TOR_CONF_DIR="$HOME/.config/isotope"
            TOR_DATA_DIR="$TOR_CONF_DIR/tor_data"
            TOR_PID_FILE="$TOR_CONF_DIR/tor.pid"
            TOR_LOG_FILE="$TOR_CONF_DIR/tor.log"
            TOR_RC_FILE="$TOR_CONF_DIR/torrc"

            mkdir -p "$TOR_DATA_DIR"

            # Write a fully self-contained torrc (no system torrc is read)
            cat > "$TOR_RC_FILE" << TORRC_EOF
SocksPort 9050
RunAsDaemon 1
DataDirectory ${TOR_DATA_DIR}
PidFile ${TOR_PID_FILE}
Log notice file ${TOR_LOG_FILE}
TORRC_EOF

            # Kill any stale user-level tor daemon from a prior run
            if [[ -f "$TOR_PID_FILE" ]]; then
                OLD_PID="$(cat "$TOR_PID_FILE" 2>/dev/null || true)"
                if [[ -n "$OLD_PID" ]] && kill -0 "$OLD_PID" 2>/dev/null; then
                    info "Stopping previous Tor instance (PID $OLD_PID)..."
                    kill "$OLD_PID" 2>/dev/null || true
                    sleep 1
                fi
            fi

            info "Starting Tor with user-space config: $TOR_RC_FILE"
            tor -f "$TOR_RC_FILE"
            sleep 4  # give Tor time to bind the SOCKS port

            NEW_PID="$(cat "$TOR_PID_FILE" 2>/dev/null || echo 'unknown')"
            success "Tor started (PID: $NEW_PID)"
            info  "  Config : $TOR_RC_FILE"
            info  "  Data   : $TOR_DATA_DIR"
            info  "  Log    : $TOR_LOG_FILE"
        else
            warn "Tor binary not found. Install tor first, then re-run this script."
        fi

