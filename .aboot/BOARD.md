# BOARD

## NOW

### M4 — Ship it

- [x] E1. Autostart & service management — `summony install-service` (systemd user unit + Hyprland `exec-once` line); `summony status` reports daemon health + version
- [ ] E2. Performance budget — warm show < 50 ms; idle RSS < 100 MB; app index build < 1 s; `summony stats` reports them
- [ ] E3. Docs — README: what/why, per-DE setup (hotkey, autostart), config reference, CSS guide with sample `style.css`, architecture diagram
- [ ] D13. Media main view — reuse the MPRIS widget backend in a full launcher view with artwork, source/player, track details, and transport controls; Ctrl+arrow navigation includes it

## NEXT

- (nothing)

## LATER

- (nothing yet)

## NOT DOING NOW

- [ ] D12. Calendar widget — month grid; events from `.ics` in XDG calendar dirs; today highlighted; click a day → event list
- [ ] E4. CI — GitHub Actions: build, test, clippy, fmt on ubuntu-latest; GUI smoke test deferred (headless GTK4 is flaky)
