# BACKLOG

<!-- Groomed epics, stories, and items from REQUIREMENTS.md — sized, with dependencies and acceptance criteria. Promote what should actually be done into `.aboot/BOARD.md`. -->

Sizes: **S** ≈ one work session · **M** ≈ 2–4 sessions · **L** ≈ 5+ sessions.
IDs are stable; promote individual stories (not epics) to `.aboot/BOARD.md`.

## Epic: Direct launcher entry modes

Users need to open the warm launcher in a specific mode instead of first showing it and navigating or typing manually. `summony show` remains the default and all-new flags must be transportable from the lightweight CLI through IPC to the daemon-owned GTK UI.

### S-1: Parse show flags and preserve existing default behavior

**Size:** S

**Dependencies:** None.

**Scope:**
- Add show-subcommand options that also work when no subcommand is given, so `summony show --clipboard`, `summony show --bluetooth`, and `summony --clipboard` (where ergonomic) reach the same implementation.
- Introduce a single show-target model that can represent either a query prefix or a named UI view.
- Reject multiple mode flags as mutually exclusive, with clap-generated help and an actionable error.
- Keep bare `summony`, `summony show`, and bare IPC socket connections equivalent to the current unfiltered Apps view.

**Acceptance criteria:**
- `--help` documents the show flags and the default behavior.
- The initial flag set covers the existing query prefixes and main views: `--clipboard` (`:`), `--files` (`/`), `--calculator` (`=`), `--command` (`!`), `--web` (`@`), and `--bluetooth`, `--wifi`, `--media`, `--audio`.
- Combining two mode flags fails before IPC is contacted.
- Existing non-show CLI commands and `Command::Show` IPC compatibility remain unchanged.

### M-1: Carry show targets through IPC and open the selected mode

**Size:** M

**Dependencies:** S-1.

**Scope:**
- Extend the Show IPC command payload or protocol with an optional show target while retaining backward-compatible deserialization of an empty show payload/old `{"cmd":"show"}` command.
- Dispatch show targets on the GTK main thread and route them to the UI controller.
- For prefix targets, show the Apps view, set the search entry to the target prefix (for example `:`), run the existing provider query pipeline, and focus the entry.
- For view targets, show the named main view and apply the existing view focus behavior.
- Re-opening an already visible launcher resets stale close/search state and opens the requested target reliably.

**Acceptance criteria:**
- A prefix target produces the same search results as typing the corresponding prefix once.
- `--clipboard` opens the Apps view with `:` in the search entry and clipboard items are routed by the existing `clipboard` provider.
- `--bluetooth` opens the Bluetooth view even if another view was last visible.
- `--wifi`, `--media`, and `--audio` open their corresponding views.
- Invalid or unknown targets are rejected by IPC rather than silently opening the default view.
- Protocol unit tests cover old Show compatibility, target serialization, and invalid target handling.

### S-2: Add focused CLI and UI regression coverage for show targets

**Size:** S

**Dependencies:** S-1, M-1.

**Scope:**
- Add CLI parsing tests for default show, explicit show, individual prefix/view flags, and conflicting flags.
- Add IPC dispatch tests for show-with-target and fallback Show behavior.
- Add UI/controller tests for prefix entry initialization and direct view selection.
- Update CLI/user documentation with examples and note that flags correspond to existing prefix and view names.

**Acceptance criteria:**
- `just test` passes with tests for every shipped show flag.
- A README or CLI help example demonstrates `summony show --clipboard` and `summony show --bluetooth`.
- A direct mode invocation leaves no stale query or previous-view state that changes the requested result.
