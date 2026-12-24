# Keyboard Shortcuts & Slash Commands

## Global & Workspace Navigation

| Key | Action |
| :--- | :--- |
| `Ctrl+K` / `Ctrl+P` | Open unified Quick Switcher & Command Palette |
| `Ctrl+F` | Toggle inline Search Bar (`Tab` cycles Room / All / Vault) |
| `Ctrl+R` | Open Fuzzy Message & Command History Search |
| `Alt+1/2/3` or `Ctrl+1/2/3` | Switch workspace: `1 COMMS` · `2 VAULT` · `3 INTEL` |
| `Alt+↑/↓` or `Ctrl+[/]` | Previous / next `#channel` or `@DM` |
| `Ctrl+B` | Toggle left sidebar (Zen Mode) |
| `Ctrl+N` | Prompt to join a new `#channel` |
| `Ctrl+,` | Open Settings modal |
| `Ctrl+/` or `F1` | Open searchable Shortcuts overlay |
| `Ctrl+L` | Lock Vault, zeroize RAM keys & return to Auth / Hub Switcher |
| `Ctrl+X` | Panic protocol (shred local data & broadcast duress; double-press) |
| `Ctrl+C` | Safely quit (double-press) |

## Composer & Sending

| Key | Action |
| :--- | :--- |
| `Enter` | Send message or run slash command |
| `Shift+Enter` / `Alt+Enter` | Insert newline (multiline composer) |
| `Ctrl+E` | Toggle Anonymous Ring Mode (`ANON` · Ristretto255 SAG · typing suppressed) |
| `Ctrl+T` | Cycle Self-Destruct TTL (`OFF` → `30s` → `5m` → `1h`) for channels & DMs |
| `Ctrl+U` | Open File Picker to send/attach an encrypted file |
| `Ctrl+V` | Paste from OS clipboard |
| `↑` (empty composer) | Enter Message Action Mode on the newest message |
| `/` | Slash command autocomplete + scrollable room-user picker |
| `@` | Inline `@mention` peer autocomplete |

## Message Action Mode (`↑` or click a message)

| Key / Pill | Action |
| :--- | :--- |
| `↑/↓` or `j/k` | Move dashed `SelectionBox` between messages |
| `a` / `[a Accept]` | Accept & BLAKE3-verify a selected file offer |
| `y` / `[y Copy]` | Copy message text to clipboard + OSC 52 |
| `r` / `[r Reply]` | Attach quoted Reply Banner above composer |
| `g` / click quote | Jump to & highlight the original parent message |
| `e` / `[e Edit]` | Edit your own selected message |
| `x` / `[x Del]` | Retract / delete your own selected message |
| `p` / `[p Pin]` | Pin / unpin message in the current room |
| `o` / `Enter` / `[o Inspect]` | Open full-screen Markdown / LaTeX / Code Inspector |
| `v` | Open 60-Digit Safety Number + QR verification modal |
| `Esc` / `i` | Exit selection and return to composer |

## Split-Pane Vault Studio (`2 VAULT`)

| Key | Action |
| :--- | :--- |
| `↑/↓` or `j/k` | Navigate files (live right-pane zero-disk RAM preview) |
| `m` | Cycle preview mode (`Text/Code` → `Hex Dump` → `Image`) |
| `a` | Encrypt & add a local file into the Vault |
| `Enter` / `e` | Extract selected file to `downloads/` |
| `d` | Cryptographically shred selected user file (double-press; system files protected) |
| `/` | Filter Vault files inline |
| `.` | Toggle visibility of protected `.isotope_*.json` system dotfiles |

## Slash Commands

| Command | Description |
| :--- | :--- |
| `/join <channel>` | Subscribe & switch to a `#channel` |
| `/leave [channel]` | Leave a secondary `#channel` |
| `/msg <user> <text>` | Send an encrypted Direct Message |
| `/ttl <user> <sec> <text>` | Send a self-destructing Direct Message |
| `/anon <text>` | Send a Ristretto255 SAG ring-signed anonymous message |
| `/verify <user>` | Inspect 60-digit Safety Number & QR code |
| `/pin <id>` | Pin or unpin a message |
| `/pins` | Open the Pinned Messages Drawer for the active room |
| `/rekey` | Force immediate Kyber-1024 post-quantum key rotation |
| `/backup-shards` | Generate 3-of-5 GF(256) Shamir recovery shards |
| `/send <path>` / `/get <id>` | Offer or accept a BLAKE3-verified encrypted file transfer |
| `/vault_put` / `/vault_get` / `/vault_del` / `/vault_list` | Manage encrypted Vault files |
| `/preview <file>` | Open full-screen in-RAM Vault previewer |
| `/theme <name>` | Switch theme (`night`, `oscura`, `tokyonight`, `rosepine`, `day`, `terminal`) |
| `/debug fps` | Toggle Render Telemetry HUD |
| `/settings` / `/help` / `/clear` / `/quit` / `/nuke` | System controls |
