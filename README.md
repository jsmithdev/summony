# summony

An all-in-one launcher for Linux — Wayland-first, Hyprland first-class.

<p align="center">
  <img src="summony.gif" alt="Summony launcher demo" width="720">
</p>

## Why

This aims to combine the best from desktop bars, launchers, settings - everything you need for a graphical desktop OS.

Targets under 50 ms to show everything you need all inside 200 MB idle RAM;

check with `summony stats`.

```
❯ summony stats
warm show: 1 ms [PASS] (budget < 50 ms)
idle RSS: 171 MB [PASS] (budget < 200 MB)
app index: 16 ms, 112 apps [PASS] (budget < 1000 ms)
```

## What you get

- **Fuzzy search** across installed apps, indexed files, a calculator, your clipboard, web search, and shell commands — results stream in as each source finishes, so one slow source never blocks the rest.
- **Query prefixes** (Walker-style) to steer a query to one source:
  `=` calculator · `/` files · `:` clipboard · `!` command · `@` web search.
- **Widgets/Views**: Bluetooth, media (MPRIS), notifications, and more to come (Wi-Fi, etc) with easy keyboard navigation.
- **GTK CSS theming** from `~/.config/summony/style.css`, hot-reloaded.
- **Speed**: a Rust-backed GTK4 window realized but hidden in a persistent **daemon**; a lightweight **client** tells it to show. The warm window appears in milliseconds, with no
visible startup cost. 
- A single Rust binary: daemon and client in one.

## Install

> The mission of the project is to be able to install Arch+Hyprland via a usb drive per usual -- then only need to install summony. Once that's ready it will be on the AUR

Install the native build dependencies for your distribution:

```sh
# Debian 13+ / Ubuntu 24.04+
sudo apt install build-essential pkg-config libgtk-4-dev libadwaita-1-dev libgtk4-layer-shell-dev
```

```sh
# Fedora
sudo dnf install gcc pkgconf-pkg-config gtk4-devel libadwaita-devel gtk4-layer-shell-devel
```

```sh
# Arch Linux
sudo pacman -S --needed base-devel pkgconf gtk4 libadwaita gtk4-layer-shell
```

You also need the stable Rust toolchain ([rustup.rs](https://rustup.rs/)).

Build and install:

```sh
git clone https://github.com/jsmithdev/summony.git
cd summony
cargo build --release
install -Dm755 target/release/summony "$HOME/.local/bin/summony"
```

Make sure `~/.local/bin` is on your `PATH` before running `summony`. Arch
users can also install the package attached to a [GitHub release](https://github.com/jsmithdev/summony/releases):

```sh
sudo pacman -U ./summony-*.pkg.tar.zst
```

Optional: install [`cliphist`](https://github.com/clipman/cliphist) for
clipboard *history*. Without it the clipboard provider degrades to the
current clip only.

## Quick start

```sh
summony --gapplication-service   # 1. start the daemon (stays resident)
summony                          # 2. show the launcher (default subcommand)
summony hotkey register          # 3. bind the configured hotkey (default Super+D)
summony install-service          # 4. autostart the daemon at login
```

`summony status` reports daemon health, version, and autostart state.

## Per-DE setup

### Hyprland

**Hotkey.** `summony hotkey register` binds the configured `hotkey`
(default `Super+D`) to the `summony` binary *live* via Hyprland's D-Bus
API (`bindexec`) and prints the bind id. To make it persistent, add this to
`~/.config/hypr/hyprland.lua` (the default Hyprland Lua config):

```lua
hl.bind("SUPER + D", hl.dsp.exec_cmd("/path/to/summony"))
```

Replace `/path/to/summony` with the installed binary path. If your Hyprland
build lacks D-Bus support, `summony hotkey register` prints the equivalent
Lua binding for you.

**Autostart.** `summony install-service` adds an idempotent start hook to
`~/.config/hypr/hyprland.lua`:

```lua
hl.on("hyprland.start", function()
  hl.exec_cmd("/path/to/summony --gapplication-service")
end)
```

Hyprland watches the config for changes; to apply it immediately, run
`hyprctl reload`.

**Unregister.** `summony hotkey unregister` prints the Lua binding to remove
from `~/.config/hypr/hyprland.lua`; then reload with `hyprctl reload`.

### KDE Plasma

**Hotkey.** `summony hotkey register` registers via the KGlobalAccel D-Bus
API. If KDE rejects it (e.g. the shortcut is taken), it prints the manual
steps: System Settings → Keyboard → Custom Shortcuts → New →
*Global Shortcut → Command/URL*, with the command set to the `summony`
binary and the shortcut to your `hotkey`.

**Autostart.** `summony install-service` writes a systemd **user** unit to
`~/.config/systemd/user/summony.service`, enables it, and starts the daemon
if it isn't already running.

### GNOME

**Hotkey.** GNOME has no D-Bus API for custom keybindings.
`summony hotkey register` prints the exact `gsettings` commands that create
a "summony" custom keybinding (or do it by hand in Settings → Keyboard →
Custom Shortcuts).

**Autostart.** `summony install-service` (systemd user unit, as above).

### Other compositors (Sway, etc.)

**Hotkey.** `summony hotkey register` prints the binding to add to your
compositor config — bind the `hotkey` to the `summony` binary.

**Autostart.** `summony install-service` (systemd user unit).

## CLI

| Command | Effect |
| --- | --- |
| `summony` / `summony show` | Show the launcher (the default) |
| `summony ping` | Health check; prints the daemon version |
| `summony status` | Daemon health, version, autostart state |
| `summony stats` | Performance budget: warm show, idle RSS, app index time |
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

## Usage

- **Empty query** shows the app list (most-used first, then alphabetical).
- **Typing** fans the query out to every enabled provider; results appear
  incrementally as providers finish.
- **Keyboard**: `↑`/`↓` navigate · `Enter` select · `Esc` hide ·
  `Ctrl+←`/`Ctrl+→` switch between the search, Bluetooth, and media views ·
  an arrow toward the dock opens the sidebar (an arrow back closes it).
- **Prefixes**: `=2+2*10` → calculator · `/report.pdf` → files ·
  `:snippet` → clipboard · `!ls -la` → run in your shell ·
  `@rust async` → web search.

## Configuration

`summony config path` prints the location:
`~/.config/summony/config.toml`. Edits **hot-reload** — no restart needed
(the daemon rebuilds the engine and re-themes the UI). Any key may be
omitted; defaults fill in the rest. Unknown keys are rejected so typos
surface.

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `hotkey` | string | `"Super+D"` | Global hotkey used by `summony hotkey` |
| `sidebar` | `"left"` / `"right"` / `"none"` | `"left"` | Which side the widget dock docks on |
| `enabled_providers` | list of strings | `apps`, `files`, `calculator`, `web`, `clipboard`, `command` | Provider ids to enable |
| `enabled_widgets` | list of strings | `notifications`, `media`, `wifi`, `bluetooth` | Widget ids to enable (`demo` is an extra stub) |
| `style_path` | path | — (→ `~/.config/summony/style.css`) | Override the CSS theme file (absolute path) |
| `file_index_dirs` | list of paths | XDG user dirs: Documents, Downloads, Music, Pictures, Video | Directories the files provider walks |
| `file_index_max_depth` | int | `10` | Maximum depth of the file index |
| `file_index_ignore` | list of patterns | `.git`, `node_modules`, `target`, `__pycache__`, `.cache`, `.venv` | Patterns skipped by the file index |
| `web_search_engines` | list of strings | `["DuckDuckGo", "Google"]` | Engine names: `DuckDuckGo`, `Google`, `Wikipedia` |
| `clock_12h` | bool | `true` | 12 h (AM/PM) clock; `false` → 24 h |

Example:

Paths are used as-is (no `~` expansion) — use absolute paths.

```toml
hotkey = "Super+Space"
sidebar = "right"
enabled_widgets = ["notifications", "media", "wifi", "bluetooth", "demo"]
file_index_dirs = ["/home/me/Documents", "/home/me/Projects"]
file_index_max_depth = 6
file_index_ignore = [".git", "node_modules", "target", "__pycache__", ".cache", ".venv"]
web_search_engines = ["DuckDuckGo", "Wikipedia"]
clock_12h = false
# style_path = "/home/me/.config/summony/tokyo-night.css"
```

## Theming

summony ships an embedded default theme (Catppuccin Mocha). To customize,
create `~/.config/summony/style.css` (or point `style_path` at another
file). The user file loads at a higher CSS priority, so **any rule there
wins** over the embedded default; edits hot-reload without a restart. If the
file is missing, the embedded theme shows through.

The theme is written in GTK4 CSS (a practical subset of CSS: selectors,
pseudo-classes like `:hover` / `:focus` / `:selected` / `:checked`,
transitions, and custom properties). The fastest reskin is to override the
**functional variables** declared on `.summony-window`:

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
(`--summony-cp-mauve`, `--summony-cp-base`, `--summony-cp-crust`, …) for
when you want exact palette colors.

Useful classes: `.summony-window` (root), `.summony-card`, `.summony-scrim`,
`.search-entry`, `.results` (rows via `.results > row`), `.widget-panel`,
`.widget-content`, `.bell-badge`, `.desktop-circle`, `.settings-sheet`,
`.settings-gear`, `.media-main-*` (full media view), `.bluetooth-*`.

Sample `style.css` — a Tokyo Night-style reskin that only overrides the
functional variables plus a few component tweaks:

```css
/* ~/.config/summony/style.css
 *
 * Tokyo Night-style reskin. Only the functional variables are overridden;
 * everything else (layout, rows, widgets) inherits from the embedded
 * theme. Edits hot-reload — no restart needed.
 */

.summony-window {
    --summony-accent: #7aa2f7;  /* blue — selection, focus, badges */
    --summony-radius: 10px;
    --summony-bg: #1a1b26;      /* background */
    --summony-surface: #24283b; /* entry + panels */
    --summony-border: #3b4261;  /* borders */
    --summony-text: #c0caf5;    /* text */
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
  daemon (a unique GApplication service — GLib enforces single-instance via
  D-Bus name ownership); any other invocation is the lightweight client.
- **Daemon.** The GTK main loop runs on the main thread with the warm
  layer-shell window; IPC, config/style watching, clipboard mirroring, and
  the engine run on a background tokio runtime. Window commands are
  dispatched to the main loop (GTK objects are not `Send`).
- **Modron** is a separate, GTK-free crate so the engine stays testable
  headless. Each query is broadcast to all enabled providers concurrently;
  a new keystroke cancels in-flight queries; results are scored (nucleo
  fuzzy + usage frequency/recency), deduplicated, and streamed to the UI
  incrementally.
- **Widgets** talk to the session bus (NetworkManager, BlueZ, MPRIS,
  dunst/mako) on the background runtime and post updates into the UI.

## Files

| Path | What |
| --- | --- |
| `~/.config/summony/config.toml` | Configuration (hot-reloaded) |
| `~/.config/summony/style.css` | User CSS theme (hot-reloaded) |
| `~/.local/state/summony/usage.json` | Usage stats that boost ranking |
| `$XDG_RUNTIME_DIR/summony/summony.sock` | IPC socket (dir `0700`, socket `0600`) |
| `~/.config/systemd/user/summony.service` | Autostart unit (written by `install-service`) |
