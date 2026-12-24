# summony — Agent Instructions

<!-- aboot:begin file="AGENTS.md" version="3" -->
## Workflow
- Session mode follows the workflow files provided as context (an explicit user instruction always overrides):
  - if `.aboot/REQUIREMENTS.md` and/or `.aboot/BACKLOG.md` is mentioned in the request and not `.aboot/BOARD.md` → planning: refine the planning docs; do not modify `.aboot/BOARD.md` 
  - if only `.aboot/BOARD.md` is mentioned in the request: work the board per the rules below.
  - Both kinds → ask which mode the session is in before touching `.aboot/BOARD.md`.
- Maintain `.aboot/BOARD.md` as a checkbox list of remaining tasks.
- one agent, not including sub agents, should work on one item at a time, in order, and check it off in `.aboot/BOARD.md` prior to working another item.
- Any non-obvious decisions should be recorded in `.aboot/DECISIONS.md` as a one-line note; the full rationale is archived in `.aboot/DECISIONS_ARCHIVE.md`.
- `.aboot/DECISIONS.md` and `.aboot/SESSIONS.md` can grow large — grep them for the area you need instead of reading a file whole.

## Project Facts
- Name: summony
- Description: Linux launcher
- Stack: rust, gtk4

## Commands
- Build: `just build`
- Test: `just test`
- Lint: `just lint`
- Daemon: `just daemon`
- Client: `just client`

## Definition of Done
A task is done when all of the following hold:
- The change builds and all tests pass.
- Lint is clean.

## Rules
- Keep changes minimal and consistent with the existing codebase.
- Verify after every change: run the build/test commands above before starting the next task.
- if no tests need ran and build passes, commit all changes
<!-- aboot:end -->
