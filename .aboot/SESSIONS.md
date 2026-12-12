# Sessions

<!-- Handoff log, newest first. Each entry: what was done, what's next, open questions. -->

## 2026-12-09 (execution, M3)
- Done: D11b (bell + notification list) per D11a: widget polls every 2 s (dunst `cmd0` history + `displayedLength`; mako `ListNotifications`/`ListHistory`), top-bar bell + unread badge (displayed count), panel with history rows (summary/app/HH:MM), "Dismiss all" (any supported daemon) + "Clear history" (dunst only), unsupported/no-daemon states. Mock-dunst e2e fixed and green: private-bus session config auto-launches the real dunst on first FDN call (mock lost the name race → readiness is now a marker file the mock touches once it owns the name; `just test-notifications`), a typo in the mock's `Notify` signature, and a dbus-python quirk (Int64 arrives as plain `int`, which overflows on `sv` serialization). All green: build, 67 tests, clippy/fmt.
- Live smoke (D11b) — env left running for the human check (TODO on BOARD): the real bus's FDN owner is **quickshell** (`qs`, unsupported in v1), so the smoke daemon runs on a **private dbus session** with a **real dunst** (also required: GLib's single-instance name `io.github.summony` forbids two daemons on one session bus — a second exits with "Failed to register"). Setup in `/run/user/1000/summony-smoke/`: private `dbus-daemon` (addr in `bus.addr`), real dunst, smoke daemon (sandbox `XDG_RUNTIME_DIR` with symlink to the real `wayland-1` — the user's one-line fix — + sandbox `XDG_CONFIG_HOME` with `sidebar="left"`, `enabled_widgets=["notifications"]`), window shown, seed notification already in dunst history. Helper: `smoke.sh` (show/hide/notify/cleanup). Verified so far: daemon detects dunst, notification lands in dunst history, window shown; panel/badge rendering + the "Dismiss all" click are the human's part (no vision/OCR or input-injection tooling on this box).
- Next: human runs the D11b live check (3 steps, ~1 min), then D12 (calendar widget).
- Gotchas: (1) `notify-send -h` needs full `TYPE:NAME:VALUE` syntax (`-h int:timeout:60`), not `timeout:60`. (2) Plain `notify-send` on this box goes to quickshell's notification center, not dunst — the widget reports that daemon unsupported. (3) Two summony daemons cannot share one session bus (GLib name collision) — use a private bus or stop the first. (4) `hyprctl windows` does not list layer-shell surfaces. (5) The `dbus-daemon --print-address` redirect picked up stray pty output (Hyprland `[LOG]` lines) after the address — `smoke.sh` reads only line 1. (6) The smoke daemon's log periodically shows `Gtk-CRITICAL: Unable to register the application ... org.a11y.atspi.Registry` — the private bus has no accessibility registry; harmless, ignore.
- Open questions: (none)

## 2026-12-09 (execution, M2)
- Done: M2 complete (C1–C10 in `elephant`, D1–D5 in `summony`). Engine: provider trait + concurrent tokio fan-out with per-provider timeouts and incremental results (C1), nucleo scoring + usage boost + dedupe/cap (C2), apps/files/calculator/web/clipboard providers (C3–C7), usage stats (C8), query prefixes (C9), command runner (C10). UI: window layout (D1), live clock (D2), desktop detection (D3), app-list default view + keyboard nav + `gio::AppInfo` launch (D4), ~75 ms debounced query flow with incremental updates and preserved selection (D5). 98 tests (57 elephant + 41 summony), clippy/fmt clean. Live smoke on Hyprland: warm show ~2 ms, hide/close/recreate clean, idle RSS ~48 MB.
- Shutdown fix: `summony shutdown`/SIGTERM hung forever in tokio `Runtime::drop` — main thread blocked in the blocking pool's `shutdown_rx.wait(None)` on worker threads that never exited after close+notify (tokio 1.54.1). Root cause unpinned: a minimal repro without the daemon's tasks exits cleanly, and ptrace is blocked on this box (no debugger; `/proc` only). Fixed with `runtime.shutdown_background()` (no join; process exits right after). Verified: SIGTERM exit ~22 ms, IPC shutdown ~41 ms, `summony daemon stopped` logged both paths. Debug instrumentation removed; `parallelism` field added to the `daemon ready` log (32 CPUs → 32 `summony-worker` threads is normal).
- Next: user testing of M2, then promote M3 (D7–D12 widgets) to NOW.
- Gotchas: (1) harmless `Gdk-CRITICAL` frame-clock warnings at window realize. (2) `clipboard read failed: Cannot read from empty clipboard` at startup is expected. (3) Don't "fix" `ui::quit` or the IPC invoke — both verified correct against GLib 2.90; the hang was solely in tokio teardown. (4) A stale/hung daemon makes any new daemon exit immediately (single instance) — kill it first.
- Open questions: why daemon-specific tokio worker threads don't exit on shutdown (see DECISIONS.md) — revisit if a graceful/clean worker exit ever matters (e.g. if shutdown must flush work).

## 2026-12-08 (execution, M1)
- Done: M1 complete (A1–A3, B1–B4) — workspace (`elephant` lib no-GTK + `summony` bin), TOML config + hot-reload, tracing/AppError, daemon (single-instance, IPC + SIGTERM shutdown), Unix-socket IPC (LE-length JSON, bare-connection = show, stale cleanup), hotkey helper, warm layer-shell window. Live smoke test on Hyprland: warm show 27 ms (< 50 ms budget), cold recreate 1.4 ms, idle RSS ~51 MB (< 100 MB), single instance, clean shutdowns, daemon-down hint all verified. Fixed RSS parse bug (`sys.rs` — extracted `parse_vm_rss` + tests) and made `hotkey register` degrade to config-line instructions when Hyprland lacks D-Bus (this box's 0.57.2 build has none). README gained per-DE setup section (B3 Done-when). 18 tests, clippy/fmt clean.
- Next: M2 is on the board (C1–C10 in `elephant`, then D1–D6 in `summony` UI). Start with C1 (engine core + provider trait) — `elephant` currently has only a stub `lib.rs`; deps (nucleo, tokio, serde, thiserror, tracing) are already in its Cargo.toml. D5 needs the engine event channel consumed from the GTK main thread (see `summony/src/ui.rs` `GTK_STATE` pattern — GTK objects are !Send).
- Gotchas: (1) `NativeExt::realize()` at startup logs two harmless `Gdk-CRITICAL` frame-clock warnings on this system — window is warm regardless; don't chase it. (2) Hyprland here has no D-Bus, so hotkey register always takes the fallback path in this session. (3) Smoke-test recipe: `just daemon` in one terminal, then `./target/debug/summony [show|ping|hide|close|shutdown]`; a bare socket connect (e.g. python `socket(AF_UNIX)` connect+close) must show the window.
- Open questions: (none)

## 2026-12-07 (planning, round 3)
- Done: resolved all open questions — dunst is the primary notification target (D11, mako fallback); clipboard history via `cliphist` (C7 rewritten: `cliphist list --json`, graceful degradation, non-goal updated in PROJECT.md); calendar v1 = standalone `.ics` widget with integrations later (D12). Decisions logged.
- Next: user sign-off, then promote M1 (A1–A3, B1–B4) into BOARD.md in an execution session.
- Open questions: (none)

## 2026-12-07 (planning, round 2)
- Done: confirmed reference = Walker (github.com/abenz1267/walker) — REQUIREMENTS/PROJECT now carry Walker facts + deliberate v1 differences (Elephant in-process, top bar + widgets, single binary). Hyprland-first: B3 hotkeys via Hyprland D-Bus `BindExec`, D11 notifications via mako/dunst D-Bus, E1 `exec-once` autostart. File index depth default 10 (A2). Added Walker-style query prefixes (C9) + command runner (C10) to BACKLOG. Decisions logged.
- Next: user sign-off on backlog, then promote M1 (A1–A3, B1–B4) into BOARD.md in an execution session.
- Open questions: clipboard current-only for v1 OK (Walker has history)? Calendar source (.ics vs EDS)? mako or dunst as primary notification target?

## 2026-12-07 (planning)
- Done: captured product vision + stack into REQUIREMENTS.md; groomed BACKLOG.md (epics A–E, milestones M1–M4, ~25 sized stories with acceptance criteria); filled PROJECT.md goals/non-goals; recorded 5 architecture decisions in DECISIONS.md; filled justfile + AGENTS.md Commands with the Rust stack. BOARD.md intentionally untouched (planning mode).
- Next: review backlog with the user (esp. open questions below), then promote M1 (A1–A3, B1–B4) into BOARD.md in an execution session.
- Open questions: (1) "Walker" = Wox? (2) target DE(s) — GNOME/KDE/sway/Hyprland? (3) single binary with subcommands OK? (4) file-index scope defaults? (5) notifications strategy — needs D11a spike.

## 2026-12-07
- Done: scaffolded project with aboot
- Next: (fill in)
- Open questions: (none)
