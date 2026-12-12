# BACKLOG

<!-- Groomed epics, stories, and items from REQUIREMENTS.md — sized, with dependencies and acceptance criteria. Promote what should actually be done into `.aboot/BOARD.md`. -->

Sizes: **S** ≈ one work session · **M** ≈ 2–4 sessions · **L** ≈ 5+ sessions.
IDs are stable; promote individual stories (not epics) to `.aboot/BOARD.md`.

## Milestones

| Milestone | Contents | Goal |
| --- | --- | --- |
| **M1 — Hello, daemon** | Epics A, B | Daemon + IPC + warm hidden window + hotkey helper |
| **M2 — Search that works** | Epic C, D1–D5 | Elephant + core providers + query flow + main UI |
| **M3 — Widgets** | D7–D12, D6 | Sidebar framework + system widgets + theming (last) |
| **M4 — Ship it** | Epic E | Autostart, perf budget, docs, CI |

---

## Epic A — Foundation

### A1. Cargo workspace scaffold — S
- Crates: `elephant` (lib, **no GTK deps**) + `summony` (bin: daemon + client subcommands).
- Proposed deps: `gtk4`, `libadwaita`, `gtk4-layer-shell`, `zbus`, `tokio`, `nucleo`, `serde`/`toml`, `tracing`/`tracing-subscriber`, `dirs`, `notify`, `webbrowser`, `meval`, `ical`.
- Optional external binaries (detected at runtime, graceful degradation): `cliphist` (clipboard history); `dunst`/`mako` present as D-Bus services (notifications).
- `just` recipes: `build`, `test`, `lint`, `daemon`, `client`; rustfmt + clippy with `-D warnings`.
- **Done when:** `just build && just test && just lint` pass on a clean checkout.

### A2. Configuration — S
- TOML at `~/.config/summony/config.toml`; XDG paths; sane defaults; `summony config path` prints location.
- v1 keys: `hotkey`, `sidebar: left|right|none`, `enabled_providers`, `enabled_widgets`, `style_path`, `file_index_dirs`, `file_index_max_depth` (default **10**), `file_index_ignore`.
- **Done when:** unit tests cover defaults / missing file / malformed file (error surfaced, defaults used); config hot-reloads on file change.

### A3. Logging & error conventions — S
- `tracing` subscriber with env filter; one `AppError` type; no `unwrap` outside tests.
- **Done when:** clippy clean; daemon logs startup/shutdown at sensible levels.

## Epic B — Client–server core

### B1. Daemon skeleton — M (deps: A1)
- `summony --gapplication-service`: unique `gtk4::Application` (GLib handles the `--gapplication-service` flag natively); stays resident; single instance; clean shutdown on IPC `shutdown` and SIGTERM.
- **Done when:** starting a second instance activates the first and exits; SIGTERM exits cleanly; idle RSS is logged.

### B2. IPC over Unix socket — M (deps: B1)
- Socket at `$XDG_RUNTIME_DIR/summony/summony.sock` (dir 0700, socket 0600); framing: 4-byte LE length + JSON (serde).
- Commands: `ping`, `show`, `hide`, `close`, `shutdown`. Stale socket cleaned on startup.
- Client: `summony` (default subcommand) connects, sends `show`, exits — target < 5 ms connect+send. `summony ping` for health checks.
- A bare connection with no payload (e.g. `nc -U $XDG_RUNTIME_DIR/summony/summony.sock`) defaults to `show` — Walker-compatible socket semantics.
- **CLI contract (user-confirmed):** `summony` or `summony show` opens the launcher; later `summony show --clipboard` etc. map to prefixed queries (C9). v1 ships `show` (default), `ping`, `hide`, `shutdown`.
- **Done when:** protocol unit tests (framing, unknown command, malformed payload, bare-connection default); client round-trip test against a test socket; no daemon → friendly message + hint.

### B3. Hotkey helper (Hyprland-first) — S (deps: B2)
- `summony hotkey register|unregister`: **Hyprland** via session-bus D-Bus (`org.hyprland.Hyprland` → `BindExec`); KDE best-effort via KGlobalAccel D-Bus; GNOME → print the exact config/extension instructions. `unregister` prints config instructions where no D-Bus unbind exists.
- **Done when:** register works on Hyprland (KDE if easy); README has per-DE setup instructions.

### B4. Warm layer-shell window — M (deps: B2)
- gtk4-layer-shell window created at daemon start (layer: overlay, centered, no anchors), kept realized but hidden; `show`/`hide` IPC toggles visibility with a slide/fade animation; Esc hides; focus handled per Wayland expectations.
- **Done when:** warm `show` → visible in < 50 ms (measured and logged); window overlays a fullscreen app.

## Epic C — Elephant engine

### C1. Engine core & provider trait — M (deps: A1)
- `trait Provider { id(); async fn search(&self, q: &Query, cancel: CancellationToken) -> Vec<Item>; }`
- `Item { id, title, subtitle, icon, action, score }`; actions: `LaunchApp`, `OpenFile`, `CopyText`, `OpenUrl`, `Custom`.
- Engine broadcasts each query to all enabled providers concurrently (tokio); per-provider timeouts (fast 250 ms / slow 1 s); **incremental** results emitted on a channel as each provider finishes; new keystroke cancels in-flight queries.
- **Done when:** unit tests with mock providers prove concurrency, incremental emission, cancellation, and timeout isolation (one slow provider never blocks others).

### C2. Scoring & ranking — M (deps: C1)
- nucleo fuzzy score + usage boost (frequency/recency from C8); dedupe by item id; stable ordering; per-provider result cap (e.g. 10).
- **Done when:** ranking unit tests (exact beats fuzzy, recency breaks ties, dedupe works).

### C3. Applications provider — M (deps: C1)
- Index `.desktop` files from all XDG application dirs; parse name, generic name, keywords, categories, icon, exec; pre-index at daemon start; refresh on file change (`notify`).
- **Done when:** finds installed apps by name/keyword/category; icons resolve; launch works; full index build < 1 s on a typical system.

### C4. Files provider — M (deps: C1)
- Walk `file_index_dirs` (default: XDG user dirs minus caches), respect `max_depth`, skip hidden + `file_index_ignore` patterns; incremental indexing via `notify`; nucleo search.
- **Done when:** finds files by name; touching a file surfaces it without a full re-walk; ignore patterns respected.

### C5. Calculator provider — S (deps: C1)
- Detect math expressions (`meval`/`num-expr`); result item copies on Enter.
- **Done when:** `2+2*10` → 20; non-expressions return nothing; garbage input never panics.

### C6. Web search provider — S (deps: C1)
- "Search {engine} for {query}" items (engines from config); opens via `webbrowser`.
- **Done when:** Enter opens the default browser with the query.

### C7. Clipboard provider (cliphist) — S (deps: C1)
- History via `cliphist list --json` (external binary, clipman project); items: "Copy {snippet}" → `cliphist copy <id>`; current clipboard always listed first. `:` prefix routes here (C9).
- If `cliphist` is missing: degrade to current-clipboard-only (read daemon-side via GTK clipboard) and log a hint.
- **Done when:** recent clips appear as results; Enter copies the item to the clipboard; degraded mode works without cliphist.

### C8. Usage stats — S (deps: C2)
- Record item activations (SQLite or atomic JSON in `~/.local/state/summony/`); feeds C2 boosts.
- **Done when:** repeated launches rank higher; stats written atomically (no corruption on crash).

### C9. Query prefixes (Walker-style) — S (deps: C1)
- A prefix steers the query to one provider: `=` calc, `/` files, `:` clipboard, `!` command, `@` web search (configurable in `config.toml`).
- **Done when:** prefixed queries route to that provider only; unprefixed queries fan out to all enabled providers.

### C10. Command runner — S (deps: C1)
- Run shell commands via `$SHELL -c`, detached (no TTY, no output capture in v1); surfaced as a "Run {cmd}" item, triggered by `!` prefix or bare input that matches nothing else.
- **Done when:** `!ls` executes in the user's shell; no panic on failure; failures logged.

## Epic D — UI

### D1. Main window layout — M (deps: B4)
- Top bar: DE name (left) · live clock (center) · notification bell with unread badge (right); search entry; results list (gtk4 ListView); empty state; footer with key hints.
- **Done when:** layout matches the REQUIREMENTS sketch; adapts to window width; accessibility labels present.

### D2. Live clock — S (deps: D1)
- glib timeout, 1 s tick; date + time; locale-aware format.
- **Done when:** ticks without drift; no leaks across show/hide cycles.

### D3. Desktop detection — S (deps: D1)
- `XDG_CURRENT_DESKTOP` + `XDG_SESSION_TYPE` → friendly name ("GNOME on Wayland", "KDE Plasma", "Sway", …).
- **Done when:** correct on GNOME, KDE, sway, Hyprland; falls back to "Unknown" gracefully.

### D4. App list default view & keyboard — M (deps: D1, C3)
- Empty query → apps list (top-N by usage, then alphabetical); ↑/↓ navigate, Enter launches, Esc hides.
- **Done when:** fully keyboard-operable; launch via `gio::AppInfo`; selection survives incremental updates.

### D5. Query flow — M (deps: D1, C1, C2)
- Keystroke → ~75 ms debounce → engine query → incremental list updates without blocking or flicker; selection preserved where possible.
- **Done when:** typing never blocks the main thread (verified with a deliberately slow mock provider); list fills in as providers stream results.

### D7. Sidebar widget framework — M (deps: D1)
- Configurable dock (left/right/none); widget registry (id → factory); each widget = titled collapsible panel; widgets may run async tasks and push updates into the UI.
- **Done when:** a stub widget renders on both sides; enable/disable via config works; a slow widget never blocks the main thread.

### D8. Wi-Fi widget — M (deps: D7)
- NetworkManager over D-Bus (zbus): radio on/off, SSID list (signal strength, locked), connect with inline password prompt, current connection state.
- **Done when:** toggles radio; lists networks; connects to an open network; degrades gracefully when NetworkManager is absent.

### D9. Bluetooth widget — M (deps: D7)
- BlueZ over D-Bus (zbus): adapter power, paired devices, scan, connect/disconnect.
- **Done when:** lists paired devices; connects to one; degrades gracefully with no adapter.

### D10. Media widget — M (deps: D7)
- MPRIS over D-Bus: player list, current track + artist + art, play/pause/next/prev.
- **Done when:** reflects a running player (test with mpv/VLC); controls work; no players → empty state.

### D11. Notifications — L (deps: D7) ⚠ highest risk
- **D11a. Spike (S):** Hyprland-first, primary target **dunst** (session-bus D-Bus `org.dunst.project.Dunst` — `Notification`/`NotificationRemoved` signals), **mako** (`org.mako`: `GetNotifications`/`Dismiss`) as fallback. Confirm the exact interfaces, and define behavior when no notification daemon is running (hide the bell vs. hint). GNOME/KDE: no clean public API — bell degrades to hidden; revisit later. Write findings to `DECISIONS.md`.
- **D11b. Bell + list (M):** unread badge on the top-bar bell; notifications panel (list, dismiss, clear all); source per D11a outcome.
- **Done when:** on Hyprland + mako (or dunst), a real notification appears in the panel and increments the badge; dismiss works.

### D12. Calendar widget — M (deps: D7)
- Month grid; events from `.ics` files in XDG calendar dirs (`ical`/`calendarrs`); today highlighted; click a day → event list.
- v1 is a standalone widget; deeper integrations (EDS, CalDAV) are a later epic.
- **Done when:** shows events from a sample `.ics`; month navigation works.

### D6. CSS theming — M (deps: D1, D7–D12)
- Load `~/.config/summony/style.css` (overridable via `style_path`); embedded default stylesheet as fallback; CSS variables for accent/radius; transitions on show/hide.
- **Moved to the end of M3 (2026-12-08, user-directed):** theming lands after the widgets exist, so CSS variables/classes are finalized against the full UI instead of being retrofitted.
- **Done when:** user CSS overrides defaults; missing file → embedded theme, no crash; edits hot-reload.

## Epic E — Ship it

### E1. Autostart & service management — S (deps: B1, B2)
- `summony install-service`: installs a systemd user unit (`summony.service`, `WantedBy=graphical-session.target`); for Hyprland also prints the `exec-once = summony --gapplication-service` line for `hyprland.conf`; `summony status` reports daemon health + version.
- **Done when:** after `systemctl --user enable --now summony` (or the Hyprland `exec-once` line), the launcher works on login; `status` reports correctly.

### E2. Performance budget — S (deps: B4)
- Targets: warm show < 50 ms; daemon idle RSS < 100 MB; app index build < 1 s. `summony stats` reports them.
- **Done when:** numbers measured and reported; regressions are visible.

### E3. Docs — S (deps: M1–M3)
- README: what/why, per-DE setup (hotkey, autostart), config reference, CSS guide with a sample `style.css`, architecture diagram (client / daemon / Elephant).
- **Done when:** a fresh user can go from install to working launcher on the target DE following only the README.

### E4. CI — S (deps: A1)
- GitHub Actions (or `just ci`): build, test, clippy, fmt on ubuntu-latest. GUI smoke test deferred (headless GTK4 is flaky — note it).
- **Done when:** pipeline green on a clean checkout.
