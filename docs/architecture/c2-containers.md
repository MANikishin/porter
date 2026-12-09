# C2 · Containers

**Updated:** 2026-12-05 · v2

The runnable parts of Porter and the files it keeps. "Container" is meant in the C4 sense — a process or a store — not a Docker container. The CLI and the daemon are the same binary, `porter`, built from `crates/porter/`; Node.js is needed only to build the panel and to run the repository's own checks, never at runtime.

```mermaid
flowchart LR
  user["<b>Developer or agent</b><br/>[Person]"]

  subgraph pc["Developer's computer · macOS, Linux or Windows"]
    cli["<b>CLI</b><br/>[Container: porter binary, Rust]<br/>registry commands in-process,<br/>live commands over HTTP"]
    daemon["<b>Daemon</b><br/>[Container: porter daemon run, Rust, tokio + hyper]<br/>2 s tick, supervises services,<br/>HTTP API + SSE on 127.0.0.1:7720"]
    panel["<b>Panel</b><br/>[Container: React 19, Vite, shadcn/ui]<br/>web/dist embedded in the binary,<br/>runs in the browser"]
    registry[("<b>Registry</b><br/>[File: YAML]<br/>+ registry.lock")]
    state[("<b>State</b><br/>[File: JSON]<br/>Services started by Porter")]
    logs[("<b>Logs</b><br/>[Files]<br/>One per service, rotated;<br/>daemon.log")]
    autostart["<b>Service manager entry</b><br/>[launchd agent · systemd --user unit · logon task]<br/>Starts the daemon at login"]
  end

  engine["<b>Docker Engine</b><br/>[External system]"]
  svc["<b>Dev services</b><br/>[External processes]"]

  user -- "terminal" --> cli
  user -- "browser" --> panel
  panel -- "JSON + SSE /api/*" --> daemon
  daemon -- "serves embedded files" --> panel
  cli -- "book, add, release, adopt, migrate: locked writer" --> registry
  cli -- "status, start, stop, logs, ui" --> daemon
  cli -- "daemon install / uninstall" --> autostart
  autostart -. "runs porter daemon run" .-> daemon
  daemon -- "reads on change; panel edits through the same writer" --> registry
  daemon -- "reads at start, writes on change" --> state
  daemon -- "creates, rotates, tails" --> logs
  daemon -- "Engine API" --> engine
  daemon -- "spawns in its own group or Job Object" --> svc
  svc -- "stdout + stderr" --> logs

  classDef ext fill:#eee,stroke:#888,color:#333
  class user,engine,svc ext
```

| Container | Technology | What it does | Where |
|---|---|---|---|
| CLI | Rust, one binary `porter` (`lexopt` for arguments) | Registry commands (`check`, `list`, `book`, `add`, `service`, `release`, `history`, `adopt`, `migrate`) run in-process and never need the daemon; live commands (`status`, `start`, `stop`, `logs`, `ui`) go to the daemon over HTTP and exit 3 without it; `daemon install` / `uninstall` register the daemon with the OS service manager. Every command explains itself with `porter <command> --help` (`docs/functional/03-agent/command-help.md`); tests hold the help's examples and option rows to what the parser accepts. The CLI reads other processes' command lines only for `porter adopt`'s hint, once, with what may be a secret masked; the daemon never reads them. Exit codes: [c4-code.md](c4-code.md), "Exit codes" | `crates/porter/src/cli/mod.rs` |
| Daemon | Rust, `porter daemon run`: a tokio runtime with hyper 1 bound to `127.0.0.1` only | Every 2 s reads the socket table, own services and the registry if it changed; Docker comes through Engine API events; `reconcile()` merges them into a snapshot, pushed to open panels over SSE only when it changed; starts and stops services; follows log files; applies the panel's registry edits through the CLI's writer. See [c3-components.md](c3-components.md) | `crates/porter/src/daemon/run.rs` |
| Panel | React 19, TypeScript, Vite, Tailwind v4, shadcn/ui on Radix, `@tanstack/react-virtual` for the log | A narrow column UI styled after the wordmark (one 2 px radius, mono caps headings, a ":" between port and service): the port strip of the user's blocks, services grouped by project with open activities as sub-groups, CPU and RAM, processes outside the registry, system processes, the log of the selected service, registry edits (the irreversible ones confirmed first); texts in English from one module (`web/src/lib/strings.ts`). Built by `npm --prefix web run build` into `web/dist`, which `crates/porter/build.rs` embeds into the binary. Can be installed as a standalone app (web manifest `web/public/manifest.webmanifest`; its icon and the favicon are `assets/brand/porter-favicon.svg`, put into the build by `web/vite.config.ts`) | `web/src/App.tsx` |
| Registry | YAML, JSON Schema draft-07 (`schema/porter-registry.v2.json`) | Projects, port blocks, activities, archive, notes, services and start commands. Edited by people and agents, and written by Porter only through one writer: lock, read, change, validate, temp file, rename, keeping comments and formatting outside the touched node. An invalid hand edit does not clear the panel: the daemon keeps working from the last valid version and shows the error | `~/.porter/registry.yaml`, or `PORTER_REGISTRY`; the lock `~/.porter/registry.lock` |
| State | JSON, written atomically (temp file + rename) | Services started by Porter: PID, start mark, log file, and on Windows the Job Object's name. Lets a restarted daemon re-adopt services that kept running | `~/.porter/state.json` |
| Logs | Plain text, append-only | Output of each service Porter started, rotated by copy-and-truncate at 5 MB, 3 files kept; the daemon's own messages in `daemon.log`, rotated the same way | `~/.porter/logs/<project>/<service>.log`, `~/.porter/daemon.log` |
| Service manager entry | launchd agent (macOS), `systemd --user` unit (Linux), Task Scheduler logon task (Windows) | Runs `porter daemon run` at login with the overrides set at install time (or, with `porter daemon install --keep-env`, the ones the first Porter entry found already had, which the install scripts use after an upgrade; a kept port that is not a port stops install); a crash restarts it on macOS and Linux. Label stem from `crates/porter/src/identity.rs` (`io.github.manikishin.porter`); a service under an older stem is removed by install and uninstall, the old job confirmed gone and the daemon's port released (each within 10 s) before the new one starts. Details: `docs/functional/02-daemon/daemon-install.md` | `crates/porter/src/service_manager/mod.rs` |

`~/.porter` is the default home; `PORTER_HOME` replaces it as a whole (C4, "Home folder").

## Ports

| Port | Use |
|---|---|
| 7720 | Daemon and panel (`PORTER_PORT`) |
| 7721 | Panel dev server with hot reload (`npm --prefix web run dev`), proxies `/api` to 7720, reads the header wordmark from `assets/brand/` and answers `/icon.svg` with the P[:] favicon there — development only (`web/vite.config.ts`) |
| 7722–7725 | Test fixtures; 7725 is a daemon under Playwright tests (`playwright.config.ts`) |

## Why services survive a daemon restart

Services are spawned in their own process group (a Job Object on Windows), with stdout and stderr going straight into the log file rather than through a pipe. When the daemon dies or restarts, nothing breaks for the service: no broken pipe, no orphaned reader. The new daemon reads the state file and re-adopts each service whose PID **and** start mark still match — every OS reuses PIDs, so a PID alone proves nothing.
