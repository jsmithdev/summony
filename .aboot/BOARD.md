# BOARD

## NOW

- [x] D13. Spike: notification center placement — extend dock panel vs. full overlay window; record decision
- [x] D14. Notification center view — rich rows, day grouping, expandable body, timestamps, urgency accent, search/filter, read/unread, keyboard nav
- [x] D15. Daemon-side history store — retention cap (config), survives restarts, per-item dismiss best-effort (mako id / dunst local hide)
- [x] D16. Self-service row actions — URL detect → open link, copy text, row menu (dismiss/copy/open link/mute app), muted apps don't badge
- [x] D17. Entry point — `/notif` prefix (C9) and/or hotkey opens the notification view; routing only

## LATER

- [ ] D18. Type-aware rendering — media controls (MPRIS reuse), progress bars, critical emphasis (needs type-classification spike)
- [ ] D19. Per-app action rules — config mapping app → command

## NOT DOING NOW

- [ ] D12. Calendar widget — month grid; events from `.ics` in XDG calendar dirs; today highlighted; click a day → event list
- [ ] E4. CI — GitHub Actions: build, test, clippy, fmt on ubuntu-latest; GUI smoke test deferred (headless GTK4 is flaky)
- [ ] Reply (inline) — not in FDN; needs per-app integrations; v1 substitute is "open the app" via `desktop-entry`
- [ ] FDN default-action invocation — no daemon-side invoke in dunst/mako; `actions` hints not in their history APIs
