# BACKLOG

<!-- Groomed stories with acceptance criteria. Epics: A workspace/daemon, B integration, C elephant engine, D summony UI, E infra. -->

## Epic D — UI: notification center

Extends D11 (bell + notification list, done in M3) per `REQUIREMENTS.md`
§ "Notifications view (center)". Direction agreed: a **dedicated view like
the other dock widgets** — a query prefix is only an entry point that routes
into it, never a second list implementation. Feasibility constraints from the
D11a spike apply: FDN `actions` are not in dunst/mako history APIs, and FDN
has no daemon-side action invocation — so v1 actions are limited to what
summony can do itself.

- [ ] **D13. Spike: notification center placement** — decide and log: extend
  the existing dock sidebar panel vs. a separate full overlay window. Check
  how the media main view reuses its sidebar backend (precedent: media main
  view, 2026-12-13) before choosing. *Done when: decision recorded in
  DECISIONS.md with rationale in DECISIONS_ARCHIVE.md.*
- [ ] **D14. Notification center view** — rich rows per the requirements
  sketch: app icon + app name, summary, 1–2 line body (expandable), timestamp
  (HH:MM, relative "5m ago" on hover), urgency accent, day grouping (Today /
  Yesterday / date), search/filter by text and app name, read/unread state
  tracked locally (seen-in-view vs. bell badge). Keyboard navigable
  (arrows + Enter + Escape). *Done when: view renders dunst and mako history
  with grouping/filter/keyboard nav; verified against the mock-dunst e2e
  (`just test-notifications`) plus a mako mock if feasible.*
- [ ] **D15. Daemon-side history store** — persist notifications daemon-side
  with a configurable retention cap (last N or last X days) so history
  survives daemon restarts; merge stored entries with live dunst `cmd0` /
  mako `ListHistory` data. Per-item dismiss best-effort: mako via
  `DismissNotifications(id)`; dunst has no per-entry op → local hide only
  (document the asymmetry). *Done when: history survives a daemon restart;
  cap is config-driven; per-item dismiss works on mako, hides locally on
  dunst.*
- [ ] **D16. Self-service row actions** — actions limited to what summony can
  do itself: detect URLs in summary/body → "Open link" via `xdg-open`
  (single-URL rows: whole row clickable); copy notification text; per-row
  menu (kebab/right-click) with dismiss, copy, open link, mute app. Muted
  apps never badge. *Done when: a `notify-send` with a URL in the body offers
  a working Open-link action; mute suppresses the badge; menu items work for
  both daemons.*
- [ ] **D17. Entry point: prefix/hotkey** — `/notif` (or configurable) query
  prefix via the C9 prefix map, and/or a hotkey, opens the notification view
  (optionally pre-filtered). Routing only — no separate list UI. *Done when:
  typing the prefix from the launcher opens the view.*
- [ ] **D18. Type-aware rendering** — later: media/player notifications →
  play/pause controls (reuse MPRIS media plumbing); progress/status →
  progress bar; critical urgency → emphasized styling. *Deferred until D14–D16
  land; needs a spike on what dunst/mako history actually carries (e.g.
  `desktop-entry`, hints) to classify types.*

## LATER

- [ ] **D19. Per-app action rules** — later: user config mapping "app X →
  command" (e.g. open in browser, copy link) so actions stay generic instead
  of hardcoding apps. *Deferred; config surface + rule matching designed
  separately.*

### Not doing now (feasibility)

- **Reply (inline)** — not part of FDN; requires per-app integrations
  (app-specific D-Bus/IPC handlers). v1 substitute: "open the app" via
  `gio::AppInfo` when a `desktop-entry` hint is present. Revisit only with a
  concrete app-integration design.
- **FDN default-action invocation** — activation lives in the originating
  client; neither dunst nor mako exposes a way for summony to trigger another
  app's action, and `actions`/`default_action` hints are not stored in their
  history APIs.
