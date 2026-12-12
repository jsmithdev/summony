# summony

An all-in-one launcher for linux

## Setup

### Start the daemon

```sh
summony --gapplication-service
```

The daemon keeps the launcher window warm and listens on
`$XDG_RUNTIME_DIR/summony/summony.sock`.

### Use the launcher

```sh
summony          # show the launcher (default)
summony ping     # health check
summony hide     # hide the window (stays warm)
summony close    # destroy the window (daemon keeps running)
summony shutdown # stop the daemon
```

### Hotkey (per desktop environment)

`summony hotkey register` detects your desktop and registers the
configured `hotkey` (default `Super+D`); `summony hotkey unregister`
reverses what it can.

- **Hyprland** — registered live via D-Bus (`bindexec`); to make it
  persistent, add to `~/.config/hypr/hyprland.conf`:
  `bind = Super+D, /path/to/summony`
- **KDE Plasma** — registered via KGlobalAccel D-Bus; if that fails,
  create System Settings → Keyboard → Custom Shortcuts → Command/URL
  pointing at the `summony` binary.
- **GNOME** — no D-Bus API; the command prints the exact `gsettings`
  lines to create the custom keybinding.
- **Other** (sway, etc.) — bind the hotkey to the `summony` binary in
  your compositor config.

### Configuration

`summony config path` prints the config file location
(`~/.config/summony/config.toml`). Edits hot-reload. Keys: `hotkey`,
`sidebar`, `enabled_providers`, `enabled_widgets`, `style_path`,
`file_index_dirs`, `file_index_max_depth`, `file_index_ignore`.

## LLM Workflow

This project is set up so an LLM coding agent (or a human) can work on it with minimal setup.

| File | Purpose |
| --- | --- |
| `AGENTS.md` | The agent's per-loop rules — entry point to the workflow | (Worker instructions) |
| `.aboot/BOARD.md` | The active dev board — what is in progress, next, and later | (DEV) |
| `.aboot/REQUIREMENTS.md` | Business needs gathered with the client — capabilities, personas, acceptance criteria | (client <--> BA) |
| `.aboot/BACKLOG.md` | Groomed, workable stories — sized, dependencies mapped, definition of done | (BA <--> Architect) |
| `.aboot/DECISIONS.md` | Log of non-obvious design decisions, one line each (what and why) | (Documentation) |
| `.aboot/PROJECT.md` | Goals, non-goals, and context for the agent | (Context) |
| `.aboot/SESSIONS.md` | Per-session handoff log — what was done, what's next | (Continuity) |

### Process

1. **Gather** — capture raw needs and ideas with the client in `.aboot/REQUIREMENTS.md`.
2. **Groom** — refine promising requirements into workable, sized stories in `.aboot/BACKLOG.md`.
3. **Plan** — pull the stories to work on into `.aboot/BOARD.md` as a checkbox list.
4. **Do** — the agent works through `.aboot/BOARD.md` in order, checking items off, and does not stop until every item is `[x]`.
5. **Record** — non-obvious design decisions get appended to `.aboot/DECISIONS.md`.

The planning docs in `.aboot/` are for planning, not per-loop agent work — during a work session the agent only manages `.aboot/BOARD.md` and `.aboot/DECISIONS.md`.
