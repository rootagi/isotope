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

