# Porter

https://github.com/user-attachments/assets/148f61b1-6cb0-47f6-bc60-c06a1baebcb9

[![Checks](https://github.com/MANikishin/porter/actions/workflows/checks.yml/badge.svg)](https://github.com/MANikishin/porter/actions/workflows/checks.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Porter is a local manager for the ports and dev services on your computer. You write down which project uses which ports in one registry file; Porter checks that file for conflicts, shows what is actually listening right now, and starts, stops and tails the logs of your dev servers from a small web panel.

It is meant for people who run many projects side by side — often built with AI coding agents — and keep hitting "port 3000 is already in use".

> **Status: v2 in development — one native binary for macOS, Linux and Windows, built from source.**
> There are no release binaries yet: the public name, the service label and the schema address are decided at publication ([docs/PASSPORT.md](docs/PASSPORT.md)). Expect breaking changes until then.

## What Porter does

- **Port registry.** A YAML file (`~/.porter/registry.yaml`) lists your projects, the port blocks reserved for each, the services inside those blocks (dev servers, Docker containers, reserved ports) and *activities* — a few ports booked for a temporary task, released into an archive when it is over. A JSON Schema ([schema/porter-registry.v2.json](schema/porter-registry.v2.json)) describes the format.
- **Registry commands** that work without anything running: `porter check` validates the file (blocks do not overlap, every port is booked once, ports stay inside their project's blocks, ports from the "avoid" list are not booked, ids are unique); `porter book`, `add` and `release` book ports for an activity, describe how a service starts and give the ports back; `list`, `history`, `adopt` and `migrate` round it off. Every write keeps your comments and formatting.
- **A daemon with a web panel** on `http://127.0.0.1:7720`. It sees what is listening every 2 seconds, follows Docker through its events, matches both against the registry, and lets you start and stop services, see their status, CPU and memory, and stream their logs — from the panel or with `porter status`, `start`, `stop` and `logs`.
- **Start at login** with the operating system's own service manager (`porter daemon install`): a launchd agent on macOS, a `systemd --user` unit on Linux, a logon task on Windows.
- **An agent skill** ([skills/porter/SKILL.md](skills/porter/SKILL.md)) that tells AI coding agents to book ports through Porter instead of picking their own.

## Install

Release builds are unsigned, so they are shipped only through channels that leave no quarantine mark on the file. None of them needs sudo or administrator rights.

**macOS and Linux, install script.** It picks the build for your system, checks its SHA-256 against the release's `SHA256SUMS`, and puts `porter` into `~/.local/bin`:

```bash
curl -fsSL https://raw.githubusercontent.com/MANikishin/porter/main/packaging/install.sh | sh
```

Options go after `sh -s --`: `--version 2.0.0` for a given release (the latest by default), `--dir ~/bin` for another folder. The script never edits your shell's profile: if the folder is not on your PATH, it prints the line to add. Run the same command to upgrade: if `porter daemon install` was set up for that binary, the script runs it again with `--keep-env`, so the daemon restarts on the new version with the same overrides.

**macOS and Linux, Homebrew:**

```bash
brew install manikishin/porter/porter
porter daemon install        # once: start the daemon at login
```

After `brew upgrade porter`, run `porter daemon install --keep-env` to restart the daemon on the new version; `--keep-env` keeps the `PORTER_HOME`, `PORTER_REGISTRY` and `PORTER_PORT` it was installed with.

**Windows, PowerShell.** The same as the script above, into `%LOCALAPPDATA%\Programs\porter`:

```powershell
irm https://raw.githubusercontent.com/MANikishin/porter/main/packaging/install.ps1 | iex
```

**With Cargo** (Rust needed): `cargo install --git https://github.com/MANikishin/porter --locked porter`. This builds the CLI and the daemon **without the web panel**, which is built with Node.js from a clone: see "Install from source" below.

**Downloaded with a browser?** The archives are also on the [releases page](https://github.com/MANikishin/porter/releases). macOS quarantines a file a browser downloads and refuses to run an unsigned binary; after unpacking, clear the mark once:

```bash
xattr -d com.apple.quarantine ~/.local/bin/porter
```

Then go on with [1. Make a registry](#1-make-a-registry).

## Before you start

**What is a port?** Every program that serves something on your computer — a website you are building, a database, a preview — listens on a numbered "door" called a port (`localhost:3000` means port 3000). Two programs cannot use the same port at once; that is where "port already in use" comes from.

**What Porter does about it.** You give each project its own range of ports in one file, and Porter keeps them from colliding, shows what is running right now, and starts or stops your projects' servers with one click.

**What you need to build from source** (not needed with the install script or Homebrew above):

1. **A terminal.** On a Mac: press `⌘ Space`, type "Terminal", press Enter. On Windows: PowerShell. On Linux: your terminal app. All commands below are typed there, one line at a time, each followed by Enter.
2. **git** — to download Porter. Type `git --version`; on a Mac, if it offers to install the developer tools, accept.
3. **Rust** — Porter is written in it. Install it from [rustup.rs](https://rustup.rs); then `cargo --version` should print a version.
4. **Node.js 22.18 or newer** — only to build the web panel once; Porter itself does not need it. Download the LTS installer from [nodejs.org](https://nodejs.org); npm comes with it.
5. **Docker** — optional, only if your projects run databases or other services in Docker.

## Install from source

```bash
git clone https://github.com/MANikishin/porter.git
cd porter
npm --prefix web ci
npm --prefix web run build                                    # builds the web panel
PORTER_REQUIRE_UI=1 cargo install --path crates/porter --locked   # builds porter with the panel inside
```

`cargo install` puts `porter` into `~/.cargo/bin`, which rustup adds to your PATH. `PORTER_REQUIRE_UI=1` makes the build fail if the panel was not built first, instead of producing a binary without it. (On Windows PowerShell, run `$env:PORTER_REQUIRE_UI=1` on its own line first.)

### 1. Make a registry

The easiest start is a project you already have running: `porter adopt ~/code/my-app` registers it with the ports it listens on now and creates the registry if there is none. If you used Porter v0.1, `porter migrate path/to/old-registry.yaml` converts your old file. Or write `~/.porter/registry.yaml` by hand:

```yaml
version: 2
allocation:
  block_size: 10
  first_block: 7600
avoid:
  - ports: [3000, 5173, 8000]
    reason: default ports of common dev tools
projects:
  - id: my-app
    title: My app
    path: ~/code/my-app
    blocks: [7600]
    services:
      - port: 7600
        id: web
        title: Dev server
        kind: process
        cmd: [npm, run, dev, --, --port, 7600]
        cwd: .
        health: { http: / }
      - port: 7601
        id: db
        title: Database
        kind: docker
        compose: { file: compose.yaml, service: db }
      - port: 7602
        id: tunnel
        title: Reserved for a tunnel
        kind: reserved
```

Write dates in quotes (`opened: "2026-01-15"`): unquoted YAML dates are read as dates, not strings, and fail validation. Keep secrets out of the registry — it is meant to be readable by every tool and agent on your machine; put secrets in the project's own `.env`.

### 2. Check it

```bash
porter check
```

Exit code 0 — valid, 1 — errors, 2 — no registry. Every command takes `--json` for scripts and agents; `porter --help` lists them all.

### 3. Run the daemon

```bash
porter daemon install    # starts it now and at every login
porter ui                # opens the panel
```

Or run it in the foreground for a try: `porter daemon run`, then open `http://127.0.0.1:7720`. To stop starting it at login: `porter daemon uninstall` (services it started keep running). Environment variables, read by every command and stored into the autostart entry by `daemon install`:

| Variable | Default | Meaning |
|---|---|---|
| `PORTER_HOME` | `~/.porter` | Porter's folder: the registry, its lock, the state of started services, the logs |
| `PORTER_REGISTRY` | `<PORTER_HOME>/registry.yaml` | Registry file |
| `PORTER_PORT` | `7720` | Port of the web panel and API |

### The web panel

The panel is designed as a narrow column next to your editor; in Chrome you can install it as an app from the address bar or the browser menu, and the number of crashed services then appears on its Dock icon.

Keys: `↑` `↓` select a service, `Enter` opens its log, `S` starts or stops, `/` filters the log, `A` shows only active services, `E` edits the registry, `⌘K` (Ctrl K outside macOS) searches; ⌘-click (Ctrl-click) a row to open the service in the browser. The `?` in the header explains every mark.

Services that Porter did not start (other processes listening on registry ports or outside the registry) are shown too, and can be stopped after a confirmation; system processes never get a stop button.

## Security in short

The daemon listens on loopback only and rejects requests from other websites. Details and how to report a vulnerability: [SECURITY.md](SECURITY.md).

## Development

```bash
cargo test                       # the Rust crate: unit and integration tests
npx vitest run                   # panel logic, schema checks, the docs audit's own tests
npm run e2e                      # Playwright tests of the web panel against the daemon
npm run docs:audit               # documentation-vs-code audit
```

Start with [CONTRIBUTING.md](CONTRIBUTING.md). How the code is organised: [docs/architecture/](docs/architecture/README.md). Where documentation goes: [docs/DOCUMENTING.md](docs/DOCUMENTING.md).

## License

[MIT](LICENSE).
