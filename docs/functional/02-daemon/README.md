# 02 Daemon

**Updated:** 2026-12-05

The daemon is the always-on part of Porter: it watches the registry, sees who holds which port, starts and stops services, and serves the panel in the browser. Porter v2, crate `crates/porter/`; the v0.1 Node daemon was removed in T19 and lives in git under the tag `v0.1.0-node-legacy`.

## Features

| Feature | Status | Document |
|---|---|---|
| `porter daemon run`: the daemon in the foreground | done | [daemon-run.md](daemon-run.md) |
| Registry edits from the panel | done (API; the panel's screen in T15) | [panel-edits.md](panel-edits.md) |
| `porter status`, `start`, `stop`, `logs`: the daemon from the command line | done | [live-commands.md](live-commands.md) |
| `porter ui`: open the panel | done | [ui.md](ui.md) |
| The panel | in progress (T15) | [panel.md](panel.md) |
| `porter daemon install` / `uninstall`: the daemon at login | done (Windows console: open question) | [daemon-install.md](daemon-install.md) |

## How the block relates to the others

It reads the registry of [01 Registry](../01-registry/README.md) through the same parser and rules, and writes it only through the same writer as the CLI ([writes.md](../01-registry/writes.md)). Components: `docs/architecture/c3-components.md`, sections "Daemon tick (v2)" and "HTTP API (v2)"; messages and actions: `docs/architecture/c4-code.md`.

## Rules shared by the block

- **Where it listens.** `127.0.0.1:7720`; `PORTER_PORT` moves it (1024–65535). `PORTER_HOME` and `PORTER_REGISTRY` move its folder and its registry as for the CLI (`crates/porter/src/paths.rs`).
- **Only from this machine's browser tabs of the panel itself.** Every request passes the guards listed in C3, "HTTP API (v2)": the `Host` and `Origin` must name the daemon, a POST needs `X-Porter: 1` and has no body.
- **Service folders are plain paths.** A service starts in its folder as a shell would give it: on Windows never the verbatim `\\?\C:\…` form, which npm and cmd reject, and without `.` components (`crates/porter/src/paths.rs`, `plain()`).
- **The browser never sends a command.** A service's `cmd`, `cwd` and `env` are changed in the file or through the CLI, never over HTTP (spec §7.8).
