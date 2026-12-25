// Adapted from grok-build (https://github.com/xai-org/grok-build) under Apache-2.0.
// Modifications: consolidated OSC 11 probing, system appearance, Kitty keyboard negotiation,
// tmux passthrough, and display refresh pacing for ISOTOPE v0.1.0.

//! Startup terminal capability probing, OSC 11 background luminance detection,
//! Kitty keyboard protocol negotiation, and hardware refresh-rate pacing.

pub mod presenter;

use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crossterm::event::{
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use supports_color::Stream;

/// Detected system or terminal light/dark polarity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemAppearance {
    Dark,
    Light,
}

/// Detected terminal inline graphics capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GraphicsProtocol {
    /// Kitty graphics APC protocol (`\x1b_G...`).
    Kitty,
    /// iTerm2 / WezTerm inline image OSC 1337.
    ITerm2,
    /// Truecolor 24-bit Unicode half-block (`▀`) rendered directly in Ratatui cells.
    HalfBlock,
    /// Crisp Unicode Braille art fallback for basic/non-truecolor terminals.
    Braille,
}

/// User preference for logo and in-RAM Vault image rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GraphicsMode {
    /// Automatically choose best native protocol (HalfBlock truecolor / Kitty / Braille).
    #[default]
    Auto,
    /// High-resolution TrueColor Unicode half-block pixels directly in Ratatui buffer.
    HalfBlock,
    /// Kitty graphics protocol when supported, falling back to HalfBlock.
    Kitty,
    /// Classic crisp Unicode Braille art.
    Braille,
}

impl GraphicsMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "HD Braille (Auto)",
            Self::HalfBlock => "Half-Block HD",
            Self::Kitty => "Kitty Graphics",
            Self::Braille => "HD Braille",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::HalfBlock,
            Self::HalfBlock => Self::Kitty,
            Self::Kitty => Self::Braille,
            Self::Braille => Self::Auto,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Auto => Self::Braille,
            Self::HalfBlock => Self::Auto,
            Self::Kitty => Self::HalfBlock,
            Self::Braille => Self::Kitty,
        }
    }
}

/// Color depth detected on stdout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorDepth {
    TrueColor,
    Ansi256,
    Basic16,
}

/// Full terminal capability snapshot probed once at startup before EventStream starts.
#[derive(Debug, Clone, Copy)]
pub struct TerminalCaps {
    pub appearance: SystemAppearance,
    pub color_depth: ColorDepth,
    pub graphics: GraphicsProtocol,
    pub refresh_hz: u32,
    pub in_tmux: bool,
    pub is_remote: bool,
    pub supports_osc8: bool,
    pub kitty_keyboard_flags: KeyboardEnhancementFlags,
}

impl Default for TerminalCaps {
    fn default() -> Self {
        Self {
            appearance: SystemAppearance::Dark,
            color_depth: ColorDepth::TrueColor,
            graphics: GraphicsProtocol::HalfBlock,
            refresh_hz: 60,
            in_tmux: false,
            is_remote: false,
            supports_osc8: true,
            kitty_keyboard_flags: KeyboardEnhancementFlags::empty(),
        }
    }
}

impl TerminalCaps {
    /// Target frame interval paced to detected display refresh (capped at 120Hz).
    pub fn frame_interval(&self) -> Duration {
        let hz = self.refresh_hz.clamp(30, 120) as u64;
        Duration::from_micros(1_000_000 / hz)
    }

    /// Resolve effective graphics protocol given user preference.
    pub fn resolve_graphics(&self, mode: GraphicsMode) -> GraphicsProtocol {
        match mode {
            GraphicsMode::Auto => self.graphics,
            GraphicsMode::HalfBlock => {
                if self.color_depth == ColorDepth::TrueColor {
                    GraphicsProtocol::HalfBlock
                } else {
                    GraphicsProtocol::Braille
                }
            }
            GraphicsMode::Kitty => {
                if self.graphics == GraphicsProtocol::Kitty {
                    GraphicsProtocol::Kitty
                } else if self.color_depth == ColorDepth::TrueColor {
                    GraphicsProtocol::HalfBlock
                } else {
                    GraphicsProtocol::Braille
                }
            }
            GraphicsMode::Braille => GraphicsProtocol::Braille,
        }
    }
}

static PUSHED_KITTY_FLAGS: AtomicU8 = AtomicU8::new(0);
static CACHED_CAPS: OnceLock<TerminalCaps> = OnceLock::new();

/// Probe terminal capabilities once at startup (before raw-mode `EventStream` begins).
pub fn probe_terminal_caps() -> TerminalCaps {
    *CACHED_CAPS.get_or_init(probe_terminal_caps_uncached)
}

/// Access cached capabilities without triggering I/O (safe inside renderers/tests).
pub fn cached_terminal_caps() -> TerminalCaps {
    CACHED_CAPS.get().copied().unwrap_or_default()
}

fn probe_terminal_caps_uncached() -> TerminalCaps {
    let in_tmux = std::env::var_os("TMUX").is_some();
    let is_remote = std::env::var_os("SSH_CONNECTION").is_some()
        || std::env::var_os("SSH_TTY").is_some()
        || std::env::var_os("SSH_CLIENT").is_some();

    let color_depth = detect_color_depth();
    let term_program = std::env::var("TERM_PROGRAM")
        .unwrap_or_default()
        .to_lowercase();
    let term = std::env::var("TERM").unwrap_or_default().to_lowercase();

    let graphics = if color_depth != ColorDepth::TrueColor {
        GraphicsProtocol::Braille
    } else if std::env::var_os("KITTY_WINDOW_ID").is_some()
        || term.contains("kitty")
        || term_program.contains("ghostty")
        || term_program.contains("wezterm")
    {
        // Prefer HalfBlock inside Ratatui buffer by default unless Kitty explicitly requested,
        // while still advertising Kitty capability cleanly.
        GraphicsProtocol::HalfBlock
    } else if term_program.contains("iterm") {
        GraphicsProtocol::ITerm2
    } else {
        GraphicsProtocol::HalfBlock
    };

    let appearance = detect_appearance(in_tmux);
    let refresh_hz = probe_display_refresh_hz(is_remote);
    let kitty_keyboard_flags = negotiate_kitty_flags(&term_program, &term, in_tmux);
    let supports_osc8 = !term.starts_with("linux") && term != "dumb";

    TerminalCaps {
        appearance,
        color_depth,
        graphics,
        refresh_hz,
        in_tmux,
        is_remote,
        supports_osc8,
        kitty_keyboard_flags,
    }
}

fn detect_color_depth() -> ColorDepth {
    match supports_color::on(Stream::Stdout) {
        Some(level) if level.has_16m => ColorDepth::TrueColor,
        Some(level) if level.has_256 => ColorDepth::Ansi256,
        _ => {
            let colorterm = std::env::var("COLORTERM")
                .unwrap_or_default()
                .to_lowercase();
            if colorterm.contains("truecolor") || colorterm.contains("24bit") {
                ColorDepth::TrueColor
            } else {
                ColorDepth::Basic16
            }
        }
    }
}

/// Detect dark/light polarity via desktop API (`dark-light`), `COLORFGBG`, and OSC 11 fallback.
fn detect_appearance(in_tmux: bool) -> SystemAppearance {
    // 1. Fast env override for testing or user preference.
    if let Ok(val) = std::env::var("ISOTOPE_APPEARANCE") {
        match val.to_lowercase().as_str() {
            "light" => return SystemAppearance::Light,
            "dark" => return SystemAppearance::Dark,
            _ => {}
        }
    }

    // 2. Startup-only OSC 11 terminal background probe (most accurate for actual terminal bg).
    if let Some(app) = detect_via_osc11(in_tmux) {
        return app;
    }

    // 3. COLORFGBG heuristic (rxvt/xterm/Konsole).
    if let Ok(fgbg) = std::env::var("COLORFGBG") {
        if let Some(bg_str) = fgbg.rsplit(';').next() {
            if let Ok(bg) = bg_str.trim().parse::<u8>() {
                return if bg == 7 || bg == 15 {
                    SystemAppearance::Light
                } else {
                    SystemAppearance::Dark
                };
            }
        }
    }

    // 4. OS desktop theme via `dark-light`.
    match dark_light::detect() {
        Ok(dark_light::Mode::Light) => SystemAppearance::Light,
        _ => SystemAppearance::Dark,
    }
}

/// Query terminal background RGB via OSC 11 (`\x1b]11;?\x07`) with bounded timeout.
pub fn detect_via_osc11(in_tmux: bool) -> Option<SystemAppearance> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return None;
    }
    let query = b"\x1b]11;?\x07";
    if let Some(app) = query_osc11(query, Duration::from_millis(120)) {
        return Some(app);
    }
    if in_tmux {
        let wrapped = tmux_passthrough(query);
        return query_osc11(&wrapped, Duration::from_millis(60));
    }
    None
}

/// Wrap an escape sequence in tmux DCS passthrough (`\x1bPtmux;...\x1b\\`).
pub fn tmux_passthrough(seq: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(seq.len() * 2 + 12);
    out.extend_from_slice(b"\x1bPtmux;");
    for &b in seq {
        if b == 0x1b {
            out.push(0x1b);
        }
        out.push(b);
    }
    out.extend_from_slice(b"\x1b\\");
    out
}

#[cfg(unix)]
fn query_osc11(query: &[u8], timeout: Duration) -> Option<SystemAppearance> {
    use std::os::unix::io::AsRawFd;

    let fd = std::io::stdin().as_raw_fd();
    let mut original: libc::termios = unsafe { std::mem::zeroed() };
    if unsafe { libc::tcgetattr(fd, &mut original) } != 0 {
        return None;
    }

    struct TermiosRestore {
        fd: libc::c_int,
        orig: libc::termios,
    }
    impl Drop for TermiosRestore {
        fn drop(&mut self) {
            unsafe {
                libc::tcsetattr(self.fd, libc::TCSANOW, &self.orig);
            }
        }
    }

    let _guard = TermiosRestore { fd, orig: original };
    let mut raw = original;
    raw.c_lflag &= !(libc::ICANON | libc::ECHO | libc::ISIG | libc::IEXTEN);
    if unsafe { libc::tcsetattr(fd, libc::TCSANOW, &raw) } != 0 {
        return None;
    }

    {
        let mut out = std::io::stdout().lock();
        if out.write_all(query).is_err() || out.flush().is_err() {
            return None;
        }
    }

    let deadline = Instant::now() + timeout;
    let mut buf = Vec::with_capacity(64);
    let mut byte = [0u8; 1];

    while Instant::now() < deadline && buf.len() < 128 {
        let remaining_ms = deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            .min(i32::MAX as u128) as libc::c_int;
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let rc = unsafe { libc::poll(&mut pfd, 1, remaining_ms) };
        if rc <= 0 {
            break;
        }
        let n = unsafe { libc::read(fd, byte.as_mut_ptr() as *mut libc::c_void, 1) };
        if n <= 0 {
            break;
        }
        buf.push(byte[0]);
        if byte[0] == 0x07 || buf.ends_with(b"\x1b\\") {
            break;
        }
    }

    let text = String::from_utf8_lossy(&buf);
    let (r, g, b) = parse_osc11_rgb(&text)?;
    Some(classify_luminance(r, g, b))
}

#[cfg(not(unix))]
fn query_osc11(_query: &[u8], _timeout: Duration) -> Option<SystemAppearance> {
    None
}

/// Parse `rgb:RRRR/GGGG/BBBB` or `rgb:RR/GG/BB` from an OSC 11 reply.
pub fn parse_osc11_rgb(response: &str) -> Option<(u8, u8, u8)> {
    let idx = response.find("rgb:")? + 4;
    let rest = response.get(idx..)?;
    let parts: Vec<&str> = rest.split(['/', '\x07', '\x1b']).take(3).collect();
    if parts.len() < 3 {
        return None;
    }
    Some((
        parse_hex_channel(parts[0])?,
        parse_hex_channel(parts[1])?,
        parse_hex_channel(parts[2])?,
    ))
}

fn parse_hex_channel(s: &str) -> Option<u8> {
    let t = s.trim();
    let v = u16::from_str_radix(t, 16).ok()?;
    Some(if t.len() > 2 { (v >> 8) as u8 } else { v as u8 })
}

/// Classify RGB background using ITU-R BT.709 linearized luminance.
pub fn classify_luminance(r: u8, g: u8, b: u8) -> SystemAppearance {
    fn to_lin(c: u8) -> f64 {
        let s = c as f64 / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    let y = 0.2126 * to_lin(r) + 0.7152 * to_lin(g) + 0.0722 * to_lin(b);
    if y < 0.5 {
        SystemAppearance::Dark
    } else {
        SystemAppearance::Light
    }
}

/// Probe primary display refresh rate (60Hz default; up to 120Hz when available locally).
pub fn probe_display_refresh_hz(is_remote: bool) -> u32 {
    if is_remote {
        return 60;
    }
    if let Ok(hz) = std::env::var("ISOTOPE_FPS") {
        if let Ok(v) = hz.trim().parse::<u32>() {
            return v.clamp(30, 120);
        }
    }
    // Check Linux DRM sysfs modes when available without spawning subprocesses.
    #[cfg(target_os = "linux")]
    if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
        let mut best: u32 = 0;
        for entry in entries.flatten() {
            let status_path = entry.path().join("status");
            let Ok(status) = std::fs::read_to_string(&status_path) else {
                continue;
            };
            if status.trim() != "connected" {
                continue;
            }
            let modes_path = entry.path().join("modes");
            if let Ok(modes) = std::fs::read_to_string(&modes_path) {
                if let Some(first) = modes.lines().next() {
                    if let Some((_, hz_str)) = first.split_once('@') {
                        if let Ok(hz) = hz_str.trim().parse::<u32>() {
                            best = best.max(hz);
                        }
                    }
                }
            }
        }
        if (30..=240).contains(&best) {
            return best.clamp(30, 120);
        }
    }
    60
}

/// Negotiate Kitty keyboard enhancement flags safely (enables `Shift+Enter`, disambiguated Ctrl).
pub fn negotiate_kitty_flags(
    term_program: &str,
    term: &str,
    in_tmux: bool,
) -> KeyboardEnhancementFlags {
    if in_tmux || term_program.contains("vscode") || term_program.contains("apple_terminal") {
        return KeyboardEnhancementFlags::empty();
    }
    if term.contains("kitty")
        || term_program.contains("ghostty")
        || term_program.contains("wezterm")
        || term_program.contains("foot")
        || term_program.contains("alacritty")
    {
        KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
    } else {
        KeyboardEnhancementFlags::empty()
    }
}

/// Push negotiated Kitty keyboard enhancement flags onto stdout if supported.
pub fn push_kitty_keyboard(caps: &TerminalCaps) {
    if caps.kitty_keyboard_flags.is_empty() {
        return;
    }
    let mut out = std::io::stdout();
    if execute!(out, PushKeyboardEnhancementFlags(caps.kitty_keyboard_flags)).is_ok() {
        PUSHED_KITTY_FLAGS.store(caps.kitty_keyboard_flags.bits(), Ordering::Relaxed);
    }
}

/// Pop Kitty keyboard enhancement flags on shutdown (idempotent).
pub fn pop_kitty_keyboard() {
    if PUSHED_KITTY_FLAGS.swap(0, Ordering::Relaxed) != 0 {
        let mut out = std::io::stdout();
        let _ = execute!(out, PopKeyboardEnhancementFlags);
    }
}

/// Copy text to the user's clipboard via OSC 52 (works seamlessly across local, tmux, and SSH).
pub fn copy_osc52(text: &str) -> std::io::Result<()> {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD.encode(text.as_bytes());
    let seq = format!("\x1b]52;c;{b64}\x07");
    let bytes = if cached_terminal_caps().in_tmux {
        tmux_passthrough(seq.as_bytes())
    } else {
        seq.into_bytes()
    };
    let mut out = std::io::stdout().lock();
    out.write_all(&bytes)?;
    out.flush()
}

/// Copy `text` to BOTH the native OS clipboard (`wl-copy` / `xclip` / `xsel` / `pbcopy`)
/// AND emit OSC 52 so copying works reliably on Wayland, X11, GNOME Terminal/Ptyxis, tmux, and SSH.
pub fn copy_to_clipboard(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    let mut native_ok = false;

    #[cfg(target_os = "linux")]
    {
        let candidates: &[(&str, &[&str])] = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            &[
                ("wl-copy", &[]),
                ("xclip", &["-selection", "clipboard"]),
                ("xsel", &["--clipboard", "--input"]),
            ]
        } else {
            &[
                ("xclip", &["-selection", "clipboard"]),
                ("xsel", &["--clipboard", "--input"]),
                ("wl-copy", &[]),
            ]
        };
        for (bin, args) in candidates {
            if let Ok(mut child) = std::process::Command::new(bin)
                .args(*args)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    if stdin.write_all(text.as_bytes()).is_ok() {
                        drop(stdin);
                        // Don't block waiting if wl-copy forks a background clipboard daemon
                        native_ok = true;
                        break;
                    }
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(mut child) = std::process::Command::new("pbcopy")
            .stdin(std::process::Stdio::piped())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                if stdin.write_all(text.as_bytes()).is_ok() {
                    let _ = child.wait();
                    native_ok = true;
                }
            }
        }
    }

    let osc_ok = copy_osc52(text).is_ok();
    native_ok || osc_ok
}

/// Read UTF-8 text from the native OS clipboard (`wl-paste` / `xclip` / `xsel` / `pbpaste`)
/// to power `Ctrl+V` pasting inside TUI inputs even when bracketed paste isn't triggered.
pub fn read_from_clipboard() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let candidates: &[(&str, &[&str])] = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
            &[
                ("wl-paste", &["--no-newline"]),
                ("xclip", &["-o", "-selection", "clipboard"]),
                ("xsel", &["-o", "--clipboard"]),
            ]
        } else {
            &[
                ("xclip", &["-o", "-selection", "clipboard"]),
                ("xsel", &["-o", "--clipboard"]),
                ("wl-paste", &["--no-newline"]),
            ]
        };
        for (bin, args) in candidates {
            if let Ok(out) = std::process::Command::new(bin)
                .args(*args)
                .stderr(std::process::Stdio::null())
                .output()
            {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout).to_string();
                    if !s.is_empty() {
                        return Some(s);
                    }
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("pbpaste").output() {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn osc11_rgb_parses_4digit_and_2digit() {
        assert_eq!(
            parse_osc11_rgb("\x1b]11;rgb:0d0d/1111/1717\x07"),
            Some((0x0d, 0x11, 0x17))
        );
        assert_eq!(
            parse_osc11_rgb("\x1b]11;rgb:ff/ff/ff\x1b\\"),
            Some((0xff, 0xff, 0xff))
        );
        assert_eq!(parse_osc11_rgb("garbage"), None);
    }

    #[test]
    fn luminance_classification() {
        assert_eq!(classify_luminance(13, 17, 23), SystemAppearance::Dark);
        assert_eq!(classify_luminance(246, 248, 250), SystemAppearance::Light);
    }

    #[test]
    fn tmux_passthrough_doubles_esc() {
        let wrapped = tmux_passthrough(b"\x1b]11;?\x07");
        assert!(wrapped.starts_with(b"\x1bPtmux;\x1b\x1b]11;?\x07"));
        assert!(wrapped.ends_with(b"\x1b\\"));
    }

    #[test]
    fn kitty_negotiation_respects_skips() {
        assert!(negotiate_kitty_flags("vscode", "xterm-256color", false).is_empty());
        assert!(negotiate_kitty_flags("ghostty", "xterm-ghostty", true).is_empty());
        assert!(!negotiate_kitty_flags("ghostty", "xterm-ghostty", false).is_empty());
    }
}
