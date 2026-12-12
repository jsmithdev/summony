# BOARD

## NOW



### M3 — Widgets

- [x] D7. Sidebar widget framework — configurable dock (left/right/none); widget registry (id → factory); each widget = titled collapsible panel; widgets may run async tasks and push updates into the UI
- [x] D8. Wi-Fi widget — NetworkManager over D-Bus: radio on/off, SSID list (signal strength, locked), connect with inline password prompt, current connection state; degrades to "unavailable" panel without NM; mock-NM end-to-end test via `just test-wifi`
- [x] D9. Bluetooth widget — BlueZ over D-Bus: adapter power, paired devices, scan, connect/disconnect
- [x] D10. Media widget — MPRIS over D-Bus: player list (click to select), current track + artist + art, play/pause/next/prev; unresponsive players skipped; mock-MPRIS end-to-end test via `just test-media`
- [x] D11a. Notifications spike (S) — confirmed real interfaces: dunst = `org.freedesktop.Notifications` + private `org.dunstproject.cmd0` (history-only list, `displayedLength`, `Ping` probe); mako = `fr.emersion.Mako` (`ListNotifications`/`ListHistory`/`DismissNotifications`); no daemon → hide bell + unavailable panel; findings → DECISIONS.md
- [x] D11b. Bell + notification list (M) — unread badge on top-bar bell; panel (list, dismiss, clear all); source per D11a — mock-dunst e2e green (67 tests, clippy/fmt); live smoke env left running for the human check below
- [x] D6. CSS theming — `~/.config/summony/style.css` (overridable via `style_path`); embedded default stylesheet fallback; CSS variables for accent/radius; transitions on show/hide; hot-reload

### M4 — Ship it

- [x] E1. Autostart & service management — `summony install-service` (systemd user unit + Hyprland `exec-once` line); `summony status` reports daemon health + version
- [ ] E2. Performance budget — warm show < 50 ms; idle RSS < 100 MB; app index build < 1 s; `summony stats` reports them
- [ ] E3. Docs — README: what/why, per-DE setup (hotkey, autostart), config reference, CSS guide with sample `style.css`, architecture diagram

## NEXT

- (nothing)

## NOT DOING NOW

- [ ] D12. Calendar widget — month grid; events from `.ics` in XDG calendar dirs; today highlighted; click a day → event list
- [ ] E4. CI — GitHub Actions: build, test, clippy, fmt on ubuntu-latest; GUI smoke test deferred (headless GTK4 is flaky)

## DONE

### M2 — Search that works (2026-12-08/09, unit-tested headless, UI smoke-tested on Hyprland)

- [x] C1. Engine core & provider trait — `Provider` trait + `Item`/actions; concurrent fan-out (tokio); per-provider timeouts (fast 250 ms / slow 1 s); incremental results on a channel; new keystroke cancels in-flight
- [x] C2. Scoring & ranking — nucleo fuzzy + usage boost (C8); dedupe by id; stable order; per-provider cap 10
- [x] C3. Applications provider — index `.desktop` files from XDG app dirs; name/keywords/categories/icon/exec; pre-index at daemon start; refresh on change
- [x] C4. Files provider — walk `file_index_dirs` (depth/ignore rules); incremental via `notify`; nucleo search
- [x] C4 follow-up. Default file-index roots are standard XDG user folders, not the entire home directory, avoiding an unexpectedly broad startup scan
- [x] C4 follow-up. Prefer installed file-search CLIs in order (plocate, fsearch-cli, mlocate, locate, baloosearch, tracker3, recollq); use the in-process index only when none are available
- [x] C4 follow-up. Bare `/` lists configured-root files; empty external-index results lazily initialize and use the local fallback
- [x] C5. Calculator provider — math detection (`meval`); result copies on Enter; garbage never panics
- [x] C6. Web search provider — "Search {engine} for {query}" items; opens via `webbrowser`
- [x] C7. Clipboard provider — `cliphist list --json` history; "Copy {snippet}" items; `:` prefix routes here; degrades to current clipboard without cliphist
- [x] C8. Usage stats — record activations (atomic JSON in `~/.local/state/summony/`); feeds C2 boosts
- [x] C9. Query prefixes — `=` calc, `/` files, `:` clipboard, `!` command, `@` web; prefix → single provider
- [x] C10. Command runner — `$SHELL -c` detached; "Run {cmd}" item via `!` prefix; failures logged
- [x] D1. Main window layout — top bar (DE name · clock · bell), search entry, results ListView, empty state, key-hint footer
- [x] D2. Live clock — 1 s tick, locale-aware; no leaks across show/hide
- [x] D3. Desktop detection — `XDG_CURRENT_DESKTOP` + `XDG_SESSION_TYPE` → friendly name
- [x] D4. App list default view & keyboard — empty query → apps by usage then alpha; ↑/↓/Enter/Esc; launch via `gio::AppInfo`
- [x] D5. Query flow — ~75 ms debounce → engine → incremental updates without blocking; selection preserved

### M1 — Hello, daemon (2026-12-08, smoke-tested on Hyprland)

- [x] A1. Cargo workspace scaffold — `elephant` (lib, no GTK) + `summony` (bin); deps; `just` recipes; rustfmt + clippy clean
- [x] A2. Configuration — TOML at `~/.config/summony/config.toml`; defaults; `summony config path`; hot-reload on change
- [x] A3. Logging & error conventions — `tracing` + `AppError`; no `unwrap` outside tests
- [x] B1. Daemon skeleton — `summony --gapplication-service`; single instance; clean shutdown (IPC + SIGTERM)
- [x] B2. IPC over Unix socket — `$XDG_RUNTIME_DIR/summony/summony.sock`; length-prefixed JSON; `show`/`ping`/`hide`/`close`/`shutdown`; bare connection = show; stale socket cleanup; client CLI contract
- [x] B3. Hotkey helper — `summony hotkey register|unregister`; Hyprland D-Bus `BindExec`; KDE best-effort; GNOME instructions
- [x] B4. Warm layer-shell window — created hidden at daemon start; show/hide with animation; Esc hides; overlay layer; warm show < 50 ms

## LATER

- (nothing yet)
