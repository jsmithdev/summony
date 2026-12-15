# BOARD

## NOW

- [x] apps don't open, 2026-12-15T21:13:57.819788Z  WARN summony::actions: unknown app app=chromium
- [x] need a way to show actions available for apps, for example right clicking on Chromium or Brave would show `New Window` and `New Incognito Window`, it should be derived from the app and not hardcoded
- [x] top bar - left, we should remove the name of the system, Hyprland for example but think it's dynamic, and the menu icon.
- [x] top bar - left, we have a circle for active desktop but we should have non colored numbers for each window in use plus 1 (empty) at the end, it may need to horizon scroll and clicking should go to that window; this would allow user to click to 2 then open an app there
- [x] app search shouldn't include files, file search works by doing a / first already so keeping separate will be clearer 

## NEXT

- [ ] live GUI check (needs a desktop session): launching an app from search (e.g. `chromium`) actually opens it
- [ ] live GUI check (needs a desktop session): right-click an app row (e.g. Chromium) → action popover with `New Window` / `New Incognito Window`; confirm the popover anchors correctly on the layer-shell window
- [ ] live GUI check (needs a desktop session): top bar workspace row — non-colored numbers per in-use workspace plus one empty slot, click switches to that workspace, horizontal scroll when crowded; sidebar arrow-key nav from the search entry (cursor at dock-side edge)

## LATER

- (nothing yet)

## NOT DOING NOW

- [ ] D12. Calendar widget — month grid; events from `.ics` in XDG calendar dirs; today highlighted; click a day → event list
- [ ] E4. CI — GitHub Actions: build, test, clippy, fmt on ubuntu-latest; GUI smoke test deferred (headless GTK4 is flaky)
