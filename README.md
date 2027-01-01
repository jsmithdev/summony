# Summony 

## Launcher & system dashboard

A fast, keyboard-first launcher for everything you launch, find, and change.

<p align="center">
  <img src="summony.gif" alt="Summony launcher demo" width="720">
</p>

## Why

Summony combines task bar info, spotlight search and system needs into a single launcher. 

The launcher search fans out to apps, files, clipboard, calculator, web
search, and shell commands; the system views put Bluetooth, Wi-Fi,
notifications, media players, and audio devices one `Ctrl+→` away -- or leverage the cli to jump to a particular view or search for hotkey usage.

A Rust daemon keeps the window realized but hidden, so a warm show costs
single-digit milliseconds, no visible startup:

```
❯ summony stats
warm show: 1 ms [PASS] (budget < 50 ms)
idle RSS: 171 MB [PASS] (budget < 200 MB)
resident VRAM: 159.7 MiB (includes shared allocations)
app index: 16 ms, 112 apps [PASS] (budget < 1000 ms)
```

## What you get

- **Fuzzy search** across apps, indexed files, clipboard history, a calculator, web search, and shell commands — results stream in as each source finishes, so one slow source never blocks the rest.
- **Query prefixes** to steer a query: `=` calculator · `/` files · `:` clipboard · `!` command · `@` web search.
- **System views** with keyboard navigation: Bluetooth, Wi-Fi, notifications (bell in the top bar), MPRIS media, and an audio router (sinks + sources, set default, mute).
- **GTK4 CSS theming** from `~/.config/summony/style.css`, hot-reloaded.
- **Speed by design**: a persistent daemon with a warm, hidden window; a thin client process tells it to show. One Rust binary does both.

## Install

The mission: install Arch + Hyprland from a USB stick as usual, then
install only summony and the packages its widgets use.

On Arch Linux, install from the AUR:

```sh
paru -S summony   # or: yay -S summony
```

### Runtime dependencies

Every widget degrades gracefully to an "unavailable" panel when its
backend is missing — install what you use:

| View / feature | How summony talks to it | Packages |
| --- | --- | --- |
| Bluetooth | BlueZ over system-bus D-Bus | `bluez` |
| Wi-Fi | NetworkManager **or** iwd over D-Bus | `networkmanager` or `iwd` |
| Notifications | dunst (primary) or mako, via `org.freedesktop.Notifications` | `dunst` or `mako` |
| Media | MPRIS players over the session bus | any MPRIS player (`mpv`, `spotify`, …) |
| Audio router | `wpctl` + `pactl` CLI (PipeWire) | `pipewire` `pipewire-pulse` `wireplumber` |
| Clipboard *history* (optional) | `cliphist list` | `cliphist` |

One-liner for a full-featured setup:

```sh
sudo pacman -S --needed bluez dunst pipewire pipewire-pulse wireplumber cliphist
systemctl enable --now bluetooth.service
```

Notes:

- PipeWire's user services are socket-activated on Arch — no manual enabling.
- Prefer iwd (Hyprland's default)? `sudo pacman -S iwd && systemctl enable --now iwd` instead of NetworkManager.
- Notifications need exactly one daemon running: `dunst` or `mako`.
- `dbus` and `systemd` ship in Arch `base`.

### Build from source

```sh
sudo pacman -S --needed base-devel pkgconf gtk4 libadwaita gtk4-layer-shell
# plus a stable Rust toolchain: https://rustup.rs/

git clone https://github.com/jsmithdev/summony.git
cd summony
cargo build --release
install -Dm755 target/release/summony "$HOME/.local/bin/summony"
```

Make sure `~/.local/bin` is on your `PATH`. Arch users can also install
the package attached to a [GitHub release](https://github.com/jsmithdev/summony/releases):

```sh
sudo pacman -U ./summony-*.pkg.tar.zst
```

<details>
<summary>Other distributions</summary>

```sh
# Debian 13+ / Ubuntu 24.04+
sudo apt install build-essential pkg-config libgtk-4-dev libadwaita-1-dev libgtk4-layer-shell-dev
```

```sh
# Fedora
sudo dnf install gcc pkgconf-pkg-config gtk4-devel libadwaita-devel gtk4-layer-shell-devel
```

Then build as above. Summony is Hyprland-first; other compositors get
best-effort support.

</details>

## Quick start

```sh
summony --gapplication-service   # 1. start the daemon (stays resident)
summony                          # 2. show the launcher (default subcommand)
summony hotkey register          # 3. bind the configured hotkey (default Super+D)
summony install-service          # 4. autostart the daemon at login
```

`summony status` reports daemon health, version, and autostart state.

## Usage

- **Empty query** shows the app list (most-used first, then alphabetical).
- **Typing** fans the query out to every enabled provider; results appear incrementally.
- **Keyboard**: `↑`/`↓` navigate · `Enter` select · `Esc` hide ·
  `Ctrl+←`/`Ctrl+→` cycle the views (search → Bluetooth → Wi-Fi → Media → Audio → notifications, wrapping) ·
  an arrow toward the dock opens the sidebar (an arrow back closes it).
- **Notifications**: the top-bar bell or the `/notif` prefix opens the notification list and history.
- **Prefixes**: `=2+2*10` → calculator · `/report.pdf` → files ·
  `:snippet` → clipboard · `!ls -la` → run in your shell ·
  `@rust async` → web search.

## CLI

| Command | Effect |
| --- | --- |
| `summony` / `summony show` | Show the launcher (the default Apps view) |
| `summony show --apps` / `summony --apps` | Open the Apps view |
| `summony show --clipboard` / `summony --clipboard` | Open Apps with the clipboard prefix (`:`) |
| `summony show --bluetooth` / `summony --bluetooth` | Open the Bluetooth view |
| `summony show --notifications` / `summony --notifications` | Open the notifications view |
| `summony show --files` / `summony show --wifi` / `summony show --media` / `summony show --audio` | Open the matching files/Wi-Fi/Media/Audio mode |
| `summony show --calculator` / `summony show --command` / `summony show --web` | Open Apps with `=`, `!`, or `@` respectively |
| `summony ping` | Health check; prints the daemon version |
| `summony status` | Daemon health, version, autostart state |
| `summony stats` | Performance: warm show, idle RSS, resident VRAM, app index time |
| `summony install-service` | Install autostart (per DE, see above) |
| `summony hide` | Hide the window (stays warm) |
| `summony close` | Destroy the window (the daemon keeps running; next `show` rebuilds it) |
| `summony shutdown` | Stop the daemon |
| `summony config path` | Print the config file location |
| `summony hotkey register` | Register the configured hotkey with the desktop environment |
| `summony hotkey unregister` | Unregister (prints instructions where no D-Bus unbind exists) |

The client is a thin one-shot process: it connects to the daemon's Unix
socket, sends one command, and exits. A bare connection to the socket
(e.g. `nc -U $XDG_RUNTIME_DIR/summony/summony.sock`) defaults to `show`.

Resident VRAM listed in `summony stats` is the daemon's current DRM-reported usage, including shared
allocations; it does not include compositor-owned resources. It is unavailable
when the driver does not expose supported per-client accounting.

## Configuration

`summony config path` prints the location: `~/.config/summony/config.toml`.
Edits **hot-reload** — no restart needed. Any key may be omitted;
defaults fill in the rest. Unknown keys are rejected so typos surface.

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `hotkey` | string | `"Super+D"` | Global hotkey used by `summony hotkey` |
| `sidebar` | `"left"` / `"right"` / `"none"` | `"left"` | Which side the widget dock docks on |
| `enabled_providers` | list of strings | `apps`, `files`, `calculator`, `web`, `clipboard`, `command` | Provider ids to enable |
| `enabled_widgets` | list of strings | `notifications`, `media`, `wifi`, `bluetooth`, `audio` | Widget ids to enable (`demo` is an extra stub) |
| `style_path` | path | — (→ `~/.config/summony/style.css`) | Override the CSS theme file (absolute path) |
| `file_index_dirs` | list of paths | XDG user dirs: Documents, Downloads, Music, Pictures, Video | Directories the files provider walks |
| `file_index_max_depth` | int | `10` | Maximum depth of the file index |
| `file_index_ignore` | list of patterns | `.git`, `node_modules`, `target`, `__pycache__`, `.cache`, `.venv` | Patterns skipped by the file index |
| `web_search_engines` | list of strings | `["DuckDuckGo", "Google"]` | Engine names: `DuckDuckGo`, `Google`, `Wikipedia` |
| `clock_12h` | bool | `true` | 12 h (AM/PM) clock; `false` → 24 h |

Paths are used as-is (no `~` expansion) — use absolute paths.

```toml
hotkey = "Super+Space"
sidebar = "right"
enabled_widgets = ["notifications", "media", "wifi", "bluetooth", "audio"]
file_index_dirs = ["/home/me/Documents", "/home/me/Projects"]
file_index_max_depth = 6
file_index_ignore = [".git", "node_modules", "target", "__pycache__", ".cache", ".venv"]
web_search_engines = ["DuckDuckGo", "Wikipedia"]
clock_12h = false
# style_path = "/home/me/.config/summony/tokyo-night.css"
```

## Theming

Summony ships an embedded default theme (Catppuccin Mocha). Create
`~/.config/summony/style.css` (or point `style_path` at another file); it
loads at a higher CSS priority, so **any rule there wins**. Edits
hot-reload. The theme is GTK4 CSS — a practical subset: selectors,
pseudo-classes (`:hover` / `:focus` / `:selected` / `:checked`),
transitions, and custom properties.

The fastest reskin overrides the **functional variables** on
`.summony-window`:

| Variable | Used for |
| --- | --- |
| `--summony-accent` | selection, focus ring, badges, toggles |
| `--summony-radius` | corner radius of the card, entry, sheets |
| `--summony-bg` | window (card) background |
| `--summony-surface` | search entry, panels, widget lists |
| `--summony-border` | borders |
| `--summony-text` | text color |
| `--summony-scrim` | desktop-darkening scrim behind the card (on `.summony-scrim`) |

The full Catppuccin Mocha palette is available as `--summony-cp-*`
(`--summony-cp-mauve`, `--summony-cp-base`, `--summony-cp-crust`, …).
Useful classes: `.summony-window` (root), `.summony-card`, `.summony-scrim`,
`.search-entry`, `.results` (rows via `.results > row`), `.widget-panel`,
`.widget-content`, `.bell-badge`, `.desktop-circle`, `.settings-sheet`,
`.settings-gear`, `.media-main-*` (full media view), `.bluetooth-*`.

<details>
<summary>Sample <code>style.css</code> — Tokyo Night-style reskin</summary>

```css
/* ~/.config/summony/style.css */

.summony-window {
    --summony-accent: #7aa2f7;  /* blue — selection, focus, badges */
    --summony-radius: 10px;
    --summony-bg: #1a1b26;
    --summony-surface: #24283b;
    --summony-border: #3b4261;
    --summony-text: #c0caf5;
}

/* A slightly heavier desktop scrim. */
.summony-scrim {
    --summony-scrim: rgba(10, 12, 20, 0.65);
}

/* Roomier, rounder result rows. */
.summony-window .results > row {
    border-radius: 10px;
    padding: 6px 10px;
}

/* A bigger search entry. */
.summony-window .search-entry {
    min-height: 44px;
    font-size: 1.1em;
}
```

</details>

## Architecture

```mermaid
flowchart TD
    HK["Global hotkey (Super+D)"] --> CLI
    CLI["summony client<br/>show · ping · status · hide · close · shutdown"]
    CLI -- "Unix socket: $XDG_RUNTIME_DIR/summony/summony.sock<br/>4-byte LE length + JSON" --> IPC

    subgraph DAEMON ["summony daemon (--gapplication-service)"]
        IPC["IPC server<br/>(background tokio runtime)"]
        WATCH["config + style watchers<br/>(hot reload)"]
        WIN["GTK4 main loop<br/>warm layer-shell window<br/>top bar · search · results · sidebar"]
        subgraph MODRON ["Modron engine (GTK-free crate)"]
            BCAST["query broadcast<br/>concurrent, cancellable<br/>per-provider timeouts"]
            P1["apps"]
            P2["files"]
            P3["calculator"]
            P4["web"]
            P5["clipboard"]
            P6["command"]
            RANK["nucleo fuzzy score<br/>+ usage boost"]
        end
    end

    IPC --> WIN
    WATCH --> WIN
    WIN -- "keystroke (debounced)" --> BCAST
    BCAST --> P1
    BCAST --> P2
    BCAST --> P3
    BCAST --> P4
    BCAST --> P5
    BCAST --> P6
    P1 --> RANK
    P2 --> RANK
    P3 --> RANK
    P4 --> RANK
    P5 --> RANK
    P6 --> RANK
    RANK -- "results stream in as providers finish" --> WIN
```

- **Single binary, two modes.** `summony --gapplication-service` runs the
  daemon (GLib enforces single-instance via D-Bus name ownership); any
  other invocation is the lightweight client.
- **Daemon.** The GTK main loop runs on the main thread with the warm
  layer-shell window; IPC, config/style watching, and the engine run on a
  background tokio runtime.
- **Modron** is a separate, GTK-free crate so the engine stays testable
  headless. Each query is broadcast to all enabled providers concurrently;
  a new keystroke cancels in-flight queries; results are scored (nucleo
  fuzzy + usage frequency/recency), deduplicated, and streamed incrementally.
- **Widgets** talk over D-Bus — BlueZ and NetworkManager/iwd on the system
  bus, MPRIS and dunst/mako on the session bus — plus `wpctl`/`pactl` for
  audio, and post updates into the UI.

## Files

| Path | What |
| --- | --- |
| `~/.config/summony/config.toml` | Configuration (hot-reloaded) |
| `~/.config/summony/style.css` | User CSS theme (hot-reloaded) |
| `~/.local/state/summony/usage.json` | Usage stats that boost ranking |
| `$XDG_RUNTIME_DIR/summony/summony.sock` | IPC socket (dir `0700`, socket `0600`) |
| `~/.config/systemd/user/summony.service` | Autostart unit (written by `install-service`) |