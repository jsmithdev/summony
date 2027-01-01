# REQUIREMENTS

<!-- Raw ideas, needs, and notes — not filtered. Groom the promising ones into BACKLOG.md. -->

## Notifications view (center)

A dedicated notifications view that goes beyond the current D11b dock panel
(read-only history rows, bell + unread badge, "Dismiss all" / "Clear history").
Goal: a usable notification center with history and *actionable* notifications
that adapt to the notification type.

### History

- Full notification history view: every notification that arrived, newest
  first, grouped by day (Today / Yesterday / date) or by app — decide when
  grooming.
- Survives the notification being dismissed/expired in the daemon's display
  (dunst `cmd0` history + mako `ListHistory` already provide this; dunst
  history can be cleared, mako history cannot be cleared — note the asymmetry).
- Per-item: dismiss a single entry (mako: `DismissNotifications` by id;
  dunst: not per-entry — only "clear all"), mark read/unread (local state).
- Retention: cap on stored entries (e.g. last N or last X days) stored
  daemon-side so history survives restarts; config option for the cap.
- Search/filter by text, app name; optionally "muted apps" that never badge.
- Unread tracking: which entries have been seen in the view vs. only counted
  in the bell badge.
- Optional: notifications still pinned/persistent in the daemon stay visible
  at the top ("active" section), history below.

### Usable (actionable) notifications

Actions depend on what the notification carries — show only what the entry
actually supports:

- **Follow link**: detect URLs in summary/body (or from hints) and offer
  "Open link" — open via `xdg-open`/default handler. Could auto-detect a
  single URL and make the whole row clickable.
- **Default action**: if the notifying app passed an FDN action or URI hint,
  activate it (see feasibility notes — this is the hard part).
- **Reply**: for apps that support it (chat/messaging), an inline reply box
  on the notification; sending the reply goes back to the source app.
- **Type-aware rendering**: e.g. media/player notifications → play/pause
  controls (could reuse the MPRIS media widget plumbing); progress/status
  notifications → progress bar; critical/urgency notifications → emphasized
  styling.
- Per-app action rules: allow users to map "app X with action Y" to a
  command (e.g. copy link, open in browser) — keeps it generic instead of
  hardcoding apps.

### UI sketch (raw)

- **Direction (agreed): a dedicated view, like the Wi-Fi/Bluetooth/media dock
  widgets** — not a prefix-driven query list. Rationale: actions are
  type-dependent (link rows, reply boxes, media controls) and don't fit a
  linear scored list; history browsing is visual (grouping, icons, urgency,
  read state); prefix keys are scarce (`/`, `*` already taken by C9).
- A query prefix (e.g. `/notif`) or hotkey is allowed **only as an entry
  point that opens the notifications view** (optionally pre-filtered) —
  routing into the same UI, never a second parallel list implementation.
- Entry points: click the bell; prefix/hotkey → open the view.
- Rows: app icon + app name, summary, body (1–2 lines, expandable),
  timestamp (HH:MM, relative "5m ago" on hover), urgency accent.
- Row interactions: click → primary action; secondary buttons revealed on
  hover/keyboard; right-click or kebab menu → dismiss, copy text, open link,
  mute app.
- Keyboard navigable (launcher-style: arrows + Enter + Escape).
- Open question: extend the existing dock panel vs. a separate full overlay
  window.

### Feasibility notes / open questions

- **Actions are not in the history APIs.** dunst `cmd0.NotificationListHistory`
  and mako `ListHistory` return id/timestamp/app/summary/body(/urgency) —
  FDN `actions` and `default_action` hints are *not* stored in either
  daemon's history (verify during grooming). Implication: action buttons can
  only be offered for notifications that are still *displayed* (dunst doesn't
  even enumerate displayed ones — only `displayedLength`), or we'd have to
  shadow-capture actions ourselves, which we can't since the daemon owns FDN.
- **Activation lives in the originating client.** FDN has no daemon-side
  "invoke action" — when a user clicks a notification, the *daemon* asks the
  client that sent it. summony can't make dunst/mako trigger another app's
  action. Workarounds: (a) do things summony can do itself (open URLs from
  body, copy text), (b) per-app command mappings, (c) if an app exposes its
  own D-Bus/IPC (e.g. a chat client), integrate directly — that's also the
  only realistic path to "reply".
- **Reply** is not part of FDN at all; it would need app-specific integrations
  (per-app plugins/handlers) — probably a later milestone, v1 could be
  "open the app" instead.
- dunst per-entry dismiss and history clearing: only global operations
  available (`NotificationClosed` is emitted to the originating client only) —
  per-item dismiss may be best-effort / daemon-dependent.
