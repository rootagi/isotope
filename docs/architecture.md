# ISOTOPE Architecture

This document summarizes the 10-crate workspace, wire protocol, cryptographic handshake, local `HiddenVault` design, and terminal rendering engine.

## Workspace Dependency Graph

```mermaid
flowchart TD
    CLI["isotope-cli"] --> TUI["isotope-tui"]
    CLI --> SERVER["isotope-server"]
    CLI --> CRYPTO["isotope-crypto"]
    CLI --> NET["isotope-net"]
    CLI --> PROTO["isotope-protocol"]
    CLI --> VAULT["isotope-vault"]

    TUI --> SERVER
    TUI --> VAULT
    TUI --> NET
    TUI --> PROTO
    TUI --> CRYPTO
    TUI --> MD["isotope-markdown"]
    TUI --> TA["isotope-textarea"]
    TUI --> INLINE["isotope-inline"]

    SERVER --> NET
    SERVER --> PROTO
    SERVER --> CRYPTO

    VAULT --> CRYPTO
    PROTO --> CRYPTO
    NET --> CRYPTO
```

## Handshake & Full-Duplex Post-Quantum Ratchet

```mermaid
sequenceDiagram
    participant C as Client (Initiator)
    participant H as Hub (Responder)

    C->>H: Noise_XX msg 1 (e)
    H->>C: Noise_XX msg 2 (e, ee, s, es)
    C->>H: Noise_XX msg 3 (s, se)
    Note over C,H: Mutual auth complete · Client pins Hub static key (TOFU)

    H->>C: PQInit (Kyber-1024 public key)
    C->>H: PQFinish (Kyber-1024 ciphertext)
    Note over C,H: Both upgrade TX/RX to Noise + Kyber-1024

    C->>H: Join (username, did, group)
    H-->>C: PeerList + ChannelMembers

    Note over C,H: Periodic 3-way rekey (every 100 msgs or 5 min)
    C->>H: PQRekey (fresh Kyber PK)
    H->>C: PQRekeyFinish (CT) · upgrades Hub TX
    C->>H: PQRekeyAck · upgrades Client TX & Hub RX
```

## Wire Protocol v0.1 (`isotope-protocol`)

All payloads are serialized with `bincode` inside fixed-size `IsotopePacket` frames padded to `PLAINTEXT_SIZE` (and optionally wrapped with HTTP mimicry):

- **Session & Control**: `Version`, `Heartbeat`, `Dummy`, `Signal(Duress)`, `DuressAlert`, `System`, `AdminCommand`
- **Channel & Membership**: `Join`, `PeerList`, `ChannelSubscribe`, `ChannelUnsubscribe`, `ChannelMembers`
- **Messaging**:
  - `Chat { id, channel, sender, content, timestamp, ttl }` — strictly routed to `channel` members only
  - `DirectMessage` + `DirectMessageAck` — reconciles sender local ID to canonical server ID for `✓✓` read receipts
  - `MessageEdit`, `MessageRetract`, `MessagePin`, `Reaction`, `ReadReceipt`, `Typing`
- **Zero-Knowledge E2EE & Anonymity**:
  - `PreKeyBundlePublish`, `PreKeyBundleRequest`, `PreKeyBundleResponse`, `E2eeDirectMessage`
  - `SenderKeyDistribute`, `E2eeChannelMessage`
  - `RingKeyPublish`, `RingRoster`, `AnonRingMessage` (Ristretto255 SAG verified without learning the signer)
- **File Transfer**: `FileOffer` (includes BLAKE3 hash), `FileRequest`, `FileChunk` (unicast only to authorized requesters)

## Dual-Region `HiddenVault` (`isotope-vault`)

- Fixed-size block container encrypted with XChaCha20-Poly1305 and Argon2id key derivation.
- Outer (duress) and inner (real) compartments share a constant container file size; writes to either never grow the container.
- Internal metadata files (`.isotope_bookmarks.json`, `.isotope_profile.json`, `.isotope_trust.json`, `.isotope_transcripts.json`) are protected from accidental shredding (`is_protected_vault_entry`) and hidden in `2 VAULT` by default.

## Rendering Engine (`isotope-tui` + `isotope-markdown` + `isotope-textarea` + `isotope-inline`)

- **Off-thread `TermWriter` & `Presenter`**: Synchronized output (`CSI ?2026 h/l`), empty-diff discard, Kitty keyboard negotiation, OSC 11 dark/light detection, and hardware refresh pacing.
- **Word-boundary Markdown**: `isotope-markdown` renders GFM tables, Unicode LaTeX math, ASCII Mermaid diagrams, and 250+ `two-face` syntax grammars; `smooth_text.rs` caches rendered output per width/theme and wraps cleanly at word boundaries.
- **Zero-Disk Previews**: Vault Studio (`2 VAULT`) decodes files strictly in RAM and zeroizes buffers on drop (`Zeroize`).
