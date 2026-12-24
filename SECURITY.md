# Security Policy

## Reporting a Vulnerability

**Please do not report security or cryptographic vulnerabilities via public GitHub issues.**

Report vulnerabilities privately through GitHub Security Advisories:
- https://github.com/rootagi/isotope/security/advisories/new

Include:
1. Affected version, commit hash, and crate(s)
2. Clear reproduction steps or proof-of-concept
3. Security/OPSEC impact (confidentiality, anonymity, memory exposure, DoS, etc.)
4. Suggested mitigation if available

We aim to acknowledge reports within 48 hours and coordinate remediation and disclosure responsibly.

## Supported Versions

| Version | Supported |
| :--- | :---: |
| `0.1.x` | Yes |
| `< 0.1` | No |

## Threat Model & Guarantees

ISOTOPE is engineered for **zero-knowledge relay routing** and **plausible-deniability local storage**:

- **Untrusted Hub**: The Hub routes Noise_XX + Kyber-1024 framed packets, opaque PQXDH + Double Ratchet DM envelopes, Sender-Key channel messages, and Ristretto255 SAG ring-signed anonymous frames.
- **Post-Quantum Defense-in-Depth**: Combines `Noise_XX_25519_ChaChaPoly_BLAKE2b` with `ML-KEM / Kyber-1024` full-duplex 3-way session rekeying.
- **Anonymous Ring Integrity**: `Ctrl+E` (`anon_mode`) and `/anon` suppress client-side `Typing` indicators and verify 1-of-N Ristretto255 SAG signatures without revealing the signer.
- **Local Plausible Deniability**: Fixed-size dual-region `HiddenVault` keeps outer (duress) and inner (real) compartments strictly constant-size with separate bookmarks and opt-in transcripts.
- **Zero-Disk Previews**: Vault Studio previews decrypt strictly in RAM and zeroize buffers on drop.

## Non-Goals / Caveats

- ISOTOPE **cannot** protect against a compromised endpoint OS, hardware keylogger, or live RAM dump while unlocked.
- Use **Tor SOCKS5** or **Multi-Hop** mode outside trusted loopback/LAN networks — Direct TCP mode bypasses Tor network anonymity.
- Cryptographic code in this repository has **not** yet undergone a formal third-party security audit; review and deploy accordingly for high-stakes threat models.
