# summony

## Goals
- An all-in-one launcher for Linux (Wayland-first, **Hyprland first-class**; GNOME/KDE nice-to-have) with **instant visual responsiveness**.
- Client–server architecture: a persistent daemon keeps the GTK4 window warm; a hotkey-triggered lightweight client reveals it over Unix-socket IPC — zero visible startup latency.
- **Elephant** data engine: async, concurrent providers (apps, files, calculator, clipboard with history via `cliphist`, web search, command runner) with scored, incrementally delivered results.
- Rich shell UI: top bar (desktop environment, live clock, notification bell), apps list, dockable widgets (Wi-Fi, Bluetooth, media, notifications, calendar), and GTK CSS theming from `~/.config/summony/style.css`.

## Non-goals
- Not a desktop environment or window manager — overlay only.
- X11 support (Wayland-first; X11 may come later).
- External plugin API in v1 — providers are internal Rust crates.
- Cloud sync, accounts, telemetry.
- A built-in clipboard daemon — clipboard history depends on `cliphist` (graceful degradation if absent).

## Context
- Created: 2026-12-07
- Stack: Rust; GTK4 + libadwaita (gtk4-rs), gtk4-layer-shell, zbus (D-Bus), tokio, nucleo (fuzzy), serde/toml, tracing.
- Architecture reference: [Walker](https://github.com/abenz1267/walker) — same GTK4 + `--gapplication-service` warm-service pattern and Elephant provider engine. v1 differences: Elephant runs in-process in the daemon (Walker uses a separate elephant process with plugin binaries); summony adds a top bar + dockable widgets (Walker has neither); single binary.
- Key risks: global hotkeys and notification observation are compositor/DE-specific — Hyprland-first (D-Bus `BindExec`; mako/dunst D-Bus), see BACKLOG B3, D11.
- Workflow docs: see `AGENTS.md` entry point; planning in `REQUIREMENTS.md`/`BACKLOG.md`, execution in `BOARD.md`.
