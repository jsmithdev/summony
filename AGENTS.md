# summony — Agent Instructions

<!-- aboot:begin file="AGENTS.md" version="3" -->
## Workflow
- Session mode follows the workflow files provided as context (an explicit user instruction always overrides):
  - if `.aboot/REQUIREMENTS.md` and/or `.aboot/BACKLOG.md` is mentioned in the request and not `.aboot/BOARD.md` → planning: refine the planning docs; do not modify `.aboot/BOARD.md` 
  - if only `.aboot/BOARD.md` is mentioned in the request: work the board per the rules below.
  - Both kinds → ask which mode the session is in before touching `.aboot/BOARD.md`.
- Workflow docs live in `.aboot/` (`REQUIREMENTS.md`, `BACKLOG.md`, `BOARD.md`, `DECISIONS.md`, `PROJECT.md`, `SESSIONS.md`); this file is the entry point.
- Maintain `.aboot/BOARD.md` as a checkbox list of remaining tasks.
- After completing each item, check it off in `.aboot/BOARD.md`.
- Any non-obvious decision is recorded in `.aboot/DECISIONS.md`.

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
