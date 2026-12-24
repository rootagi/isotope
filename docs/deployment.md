# Deployment Guide

## 1. Launching a Hub Server

### Interactive TUI Setup & Operations Dashboard (Recommended)

```bash
isotope server
```

Choose exposure mode (`Tor Auto-Onion`, `Localhost Manual Tor`, or `Direct LAN`), bind address, port, default channel, and optional Hub key password.

Once running:
- Press `c` / `e` / `f` (or click rows / drag-select) to copy the `isotope://` invite URI, endpoint, or Hub fingerprint.
- Press `q` to open the centered **Invite QR** modal (`Esc` or `q` closes the modal without stopping the Hub).
- Press `Ctrl+C` twice within 2 seconds to shut down the live Hub safely.

### Headless Server (VPS / systemd / Docker)

```bash
isotope server --headless --bind 127.0.0.1 --port 7878 --auto-onion
```

For automatic `.onion` provisioning via Tor ControlPort, ensure `/etc/tor/torrc` enables:

```conf
ControlPort 9051
CookieAuthentication 1
```

## 2. Connecting Clients

```bash
isotope
```

Available session modes on first launch:
1. **Create Encrypted Identity**: Generates Ed25519 + Kyber-1024 keys, a Dual-Region `HiddenVault` (with real + optional duress passwords), and 3-of-5 GF(256) Shamir recovery shards. (Argon2id derives in the background with a live spinner.)
2. **Ephemeral Ghost Session**: Zero-disk RAM-only identity and session (no bookmarks or transcripts saved).
3. **Recover from Shamir Shards**: Reconstruct identity from any 3-of-5 checksummed shards.
4. **Explore Offline Demo**: Preview the full Fluid Workspace without Tor or a Hub.

On **Connect to ISOTOPE Hub**, paste (bracketed, `Ctrl+V`, or typed) an `isotope://<addr>:<port>?fp=<fingerprint>&ch=<channel>` invite URI and press `Enter`. All validation errors display inline.

## 3. Custom Profile Directory

Pass `--data-dir /path/to/profile` to isolate multiple identities or run parallel local test sessions:

```bash
isotope --data-dir ~/.isotope-alice
isotope --data-dir ~/.isotope-bob
```

## 4. Direct LAN vs Tor Anonymity

- Use **Tor SOCKS5** (`127.0.0.1:9050`) or **Multi-Hop Chain** for remote Hubs.
- Reserve **Direct LAN / Localhost** strictly for trusted local testing (`127.0.0.1` / loopback).
