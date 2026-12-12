# REQUIREMENTS

<!-- Raw ideas, needs, and notes — not filtered. Groom the promising ones into BACKLOG.md. -->

## Product vision (2026-12-07, from user)

summony is an all-in-one launcher for Linux, structured like [Walker](https://github.com/abenz1267/walker) (a GTK4 + Rust launcher for Linux/Arch/Hyprland): a **client–server split** that bypasses UI startup latency. GTK4 is feature-rich but visually demanding — spawning a fresh process on every hotkey press would cause a noticeable delay. Instead:

```
[ Hotkey ] → [ summony client ] (lightweight trigger)
                 │  IPC — Unix domain socket
                 ▼
          [ summony service ] ──► processes Providers (Elephant)
                 │
                 ▼
          [ GTK4 window ] ──► instantly slides onto the active Wayland workspace
```

- **Background daemon** (`summony --gapplication-service`): persistent GLib `GApplication` service started at boot. Keeps the GTK4 window fully initialized but invisible, and constantly pre-indexes applications and files.
- **Lightweight client**: triggered by a global hotkey (e.g. Super+D). An ultra-light process that sends a signal over a local Unix domain socket; the already-initialized window reveals itself instantly.

**Target desktops:** Hyprland first-class; GNOME/KDE nice-to-have if easy (hotkey registration and notifications degrade gracefully there).

## Reference: Walker (https://github.com/abenz1267/walker)

Confirmed by user as the model. Key facts:

- Same warm-service pattern: `walker --gapplication-service` keeps the GTK4 window warm; the trigger is the `walker` binary or a raw socket call (`nc -U /run/user/1000/walker/walker.sock`).
- **Elephant** = the provider engine; in Walker it is a *separate process* with providers as plugin binaries (`elephant-desktopapplications`, …) speaking Protocol Buffers.
- Provider prefixes steer queries: `=` calc, `/` files, `:` clipboard, `.` symbols, `;` provider list, `+` web search.
- CSS themes + per-provider XML item layouts; config in `~/.config/walker`.

**summony v1 differences (deliberate):** Elephant runs *in-process* in the daemon (no separate elephant process, no plugin binaries, no protobuf — deferred); summony adds a top bar (DE · clock · bell) and dockable widgets (Walker has neither); single binary.

## Software stack (fixed by user)

- **Language:** Rust — deterministic performance, thread safety for concurrent data parsing, minimal memory footprint.
- **UI toolkit:** GTK4 + libadwaita via gtk4-rs — hardware-accelerated rendering, rich layout animations, strict Wayland layer-shell compliance (window can sit above fullscreen apps / act as overlay).
- **Styling:** GTK CSS from `~/.config/summony/style.css` — borders, padding, linear-gradients, transitions translated to hardware-accelerated GTK render nodes.

## Data engine: "Elephant"

The intelligence is separated from UI code into a dedicated backend framework, **Elephant**: an asynchronous engine managing data sources called **Providers**.

- **Concurrent processing:** a typed query is broadcast to every active provider (Applications, Calculator, Clipboard, Web Search, …) simultaneously across separate CPU threads.
- **Result aggregation:** Elephant dynamically scores, ranks, and flattens results into a unified list.
- **Dynamic UI invalidation:** processed results go straight to the GTK list view; the UI updates incrementally so the launcher never freezes while a slow provider (file search, clipboard) is still working.

Terminology mapping: the "plugins & providers" in the architecture diagram = **providers** (Elephant data sources) + **widgets** (UI panels).

## Layout

- Top bar: **desktop environment name** top-left · **date and time** top-center · **notification bell** top-right.
- Main window initially shows the **apps list**.
- **Widgets** dock to the left or right (configurable).
- Widget coverage: bluetooth devices, wifi, media, notifications, calendar, etc.

## Resolved (2026-12-07, round 2)

- Reference = **Walker** (github.com/abenz1267/walker), confirmed by user.
- **Hyprland first**; GNOME/KDE only if easy.
- **Single binary** confirmed (client + daemon in one).
- **File index depth:** user-editable setting, default **10**.

## Resolved (2026-12-07, round 3)

- **Notifications:** primary target is **dunst** (user's daemon); mako as fallback. Both via session-bus D-Bus (spike D11a confirms interfaces).
- **Clipboard history:** yes — via **`cliphist`** (`cliphist list`); summony is a consumer, not a clipboard daemon.
- **Calendar:** start with a standalone calendar widget (`.ics` files); deeper integrations (EDS, etc.) come later.

## Open questions (raw)

- (none at this time)
