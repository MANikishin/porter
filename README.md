# Porter

https://github.com/user-attachments/assets/148f61b1-6cb0-47f6-bc60-c06a1baebcb9

[![Checks](https://github.com/MANikishin/porter/actions/workflows/checks.yml/badge.svg)](https://github.com/MANikishin/porter/actions/workflows/checks.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Porter keeps track of the ports and dev servers on your computer. You write down which project uses which ports in one registry file. Porter checks that file for conflicts, shows what is actually running right now, and starts, stops and shows the logs of your dev servers from a small web panel.

It is made for people who run many projects side by side, often built with AI coding agents, and keep hitting "port 3000 is already in use".

> **Version 2.0.0** for macOS, Linux and Windows. The builds are not signed yet, so install them with the commands below rather than with a browser download.

## What Porter does

- **Port registry.** One file, `~/.porter/registry.yaml`, lists your projects, the ports each one owns, and the services that run on them: dev servers, Docker containers, ports kept free for later. Temporary work gets an *activity*: a few ports booked for a task and given back when it is over.
- **Commands that work without anything running.** `porter check` finds conflicts in the file. `porter adopt`, `book`, `add` and `release` change it for you and keep your comments and formatting.
- **A web panel** at `http://127.0.0.1:7720`. It shows what is listening every 2 seconds, matches it against the registry, and lets you start and stop services, see their CPU and memory, and read their logs.
- **Start at login.** Porter runs in the background through your system's own service manager.
- **An agent skill** ([skills/porter/SKILL.md](skills/porter/SKILL.md)) that tells AI coding agents to take ports from Porter instead of picking their own.

## A few words first

- **Port.** Every program that serves something on your computer (a website you are building, a database, a preview) listens on a numbered "door" called a port. `localhost:3000` means port 3000. Two programs cannot use the same port at once, and that is where "port already in use" comes from.
- **Terminal.** The app where you type commands. Each step below says how to open it. Type or paste one command at a time and press Enter after each.
- **PATH.** The list of folders your terminal looks in when you type a command name. Porter installs into a folder that may not be on that list yet, so one step adds it.
- **Daemon.** A program that runs in the background without a window. Porter's daemon watches your ports and serves the panel.
- **Registry.** Porter's file with your projects and their ports. You do not have to write it yourself: `porter adopt` creates it.

## Install

Pick your system and follow its steps from top to bottom. You do not need administrator rights.

- [macOS](#macos)
- [Windows](#windows)
- [Linux](#linux)

### macOS

**1. Open Terminal.** Press `⌘ Space`, type `Terminal`, press Enter.

**2. Download and install Porter.**

```bash
curl -fsSL https://raw.githubusercontent.com/MANikishin/porter/main/packaging/install.sh | sh
```

It ends with `installed …/.local/bin/porter (2.0.0)`. It also says "next: run `porter daemon install`" and that the folder "is not on your PATH". Skip those for now: step 3 handles the PATH, and step 5 is `porter daemon install`.

**3. Make the `porter` command available.**

```bash
echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.zshrc
```

This adds Porter's folder to your PATH in the settings file of the Mac's terminal. It prints nothing.

**4. Close Terminal and open it again** (`⌘ Q`, then step 1). Then check:

```bash
porter --version
```

It prints `porter 2.0.0`. If it says `command not found: porter`, repeat step 3 and reopen Terminal.

**5. Start Porter in the background, now and at every login.**

```bash
porter daemon install
```

It prints `installed io.github.manikishin.porter as a launchd agent (…); it starts at login and now`.

**6. Open the panel:** go to http://127.0.0.1:7720 in your browser, or type `porter ui`. You will see:

- a red dot in the header: you have no registry yet. Hover over it and it says "no registry — run `porter adopt <path>`";
- `0/0`, meaning no registered services yet;
- a list called **OUTSIDE THE REGISTRY**: the programs already listening on ports on your computer.

That is expected. Next: [Add your projects](#add-your-projects).

**Update later:** run the command from step 2 again. If Porter runs in the background, the script restarts it on the new version.

**Uninstall:**

```bash
porter daemon uninstall
rm ~/.local/bin/porter
```

Your registry stays in `~/.porter`. To delete it too: `rm -r ~/.porter`.

> **Already use Homebrew?** You can install with it instead of steps 2–4; Homebrew puts `porter` on your PATH by itself:
>
> ```bash
> brew install manikishin/porter/porter
> porter daemon install
> ```
>
> Then go on with step 6. Update: `brew upgrade porter`, then `porter daemon install --keep-env`. Uninstall: `porter daemon uninstall`, then `brew uninstall porter`.

### Windows

**1. Open PowerShell.** Click Start, type `PowerShell`, and open it. Windows PowerShell (blue icon) or PowerShell 7: both work. You do not need "Run as administrator".

**2. Download and install Porter.**

```powershell
irm https://raw.githubusercontent.com/MANikishin/porter/main/packaging/install.ps1 | iex
```

It ends with `installed …\Programs\porter\porter.exe (2.0.0)`. It also says "next: run `porter daemon install`" and that the folder "is not on your PATH". Skip those for now: step 3 handles the PATH, and step 5 is `porter daemon install`.

**3. Make the `porter` command available.**

```powershell
[Environment]::SetEnvironmentVariable('Path', "$env:LOCALAPPDATA\Programs\porter;" + [Environment]::GetEnvironmentVariable('Path', 'User'), 'User')
```

This adds Porter's folder to your user's PATH. It prints nothing.

**4. Close PowerShell and open it again** (step 1). Then check:

```powershell
porter --version
```

It prints `porter 2.0.0`. If PowerShell says the term `porter` is not recognized, repeat step 3 and reopen PowerShell.

**5. Start Porter in the background, now and at every logon.**

```powershell
porter daemon install
```

It prints `installed io.github.manikishin.porter as a Task Scheduler task (…); it starts at login and now`.

**6. Open the panel:** go to http://127.0.0.1:7720 in your browser, or type `porter ui`. You will see:

- a red dot in the header: you have no registry yet. Hover over it and it says "no registry — run `porter adopt <path>`";
- `0/0`, meaning no registered services yet;
- a list called **OUTSIDE THE REGISTRY**: the programs already listening on ports on your computer.

That is expected. Next: [Add your projects](#add-your-projects).

**Update later:** run the command from step 2 again. If Porter runs in the background, the script stops it, replaces the program and starts it again.

**Uninstall:**

```powershell
porter daemon uninstall
Remove-Item -Recurse "$env:LOCALAPPDATA\Programs\porter"
```

Your registry stays in the `.porter` folder of your user folder. Porter's folder also stays in your PATH; that does no harm.

Windows has one limit: if the background daemon crashes, it starts again only at your next logon.

### Linux

**1. Open a terminal.** On Ubuntu: press `Ctrl Alt T`.

**2. Install curl** (Ubuntu and Debian come without it; this is the only step that asks for your password):

```bash
sudo apt install -y curl
```

**3. Download and install Porter.**

```bash
curl -fsSL https://raw.githubusercontent.com/MANikishin/porter/main/packaging/install.sh | sh
```

It ends with `installed …/.local/bin/porter (2.0.0)`. It may also say "next: run `porter daemon install`" and that the folder "is not on your PATH". Skip those for now: step 4 handles the PATH, and step 6 is `porter daemon install`.

**4. Make the `porter` command available.**

```bash
echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.bashrc
```

This adds Porter's folder to your PATH in the terminal's settings file. It prints nothing.

**5. Close the terminal and open it again.** Then check:

```bash
porter --version
```

It prints `porter 2.0.0`.

**6. Start Porter in the background, now and at every login.**

```bash
porter daemon install
```

It prints `installed io.github.manikishin.porter as a systemd user unit (…); it starts at login and now`.

**7. Open the panel:** go to http://127.0.0.1:7720 in your browser, or type `porter ui`. You will see:

- a red dot in the header: you have no registry yet. Hover over it and it says "no registry — run `porter adopt <path>`";
- `0/0`, meaning no registered services yet;
- a list called **OUTSIDE THE REGISTRY**: the programs already listening on ports on your computer.

That is expected. Next: [Add your projects](#add-your-projects).

**Update later:** run the command from step 3 again. If Porter runs in the background, the script restarts it on the new version.

**Uninstall:**

```bash
porter daemon uninstall
rm ~/.local/bin/porter
```

Your registry stays in `~/.porter`. To delete it too: `rm -r ~/.porter`.

Homebrew on Linux works too, as in the macOS box above.

## Add your projects

Porter knows nothing about your projects until you register them. There are two ways. Pick one per project.

### Ask your AI agent

If you build with an AI coding agent (Claude Code, Cursor, Codex and others), open the agent inside the project and paste this:

```text
Register this project in Porter, the port manager on my computer.

1. If you do not have the Porter skill yet, install it for yourself: download
   https://raw.githubusercontent.com/MANikishin/porter/main/skills/porter/SKILL.md
   and follow its "Install" section for the agent you are.
2. Start this project's dev servers the way it usually runs, then run
   `porter adopt .` in the project folder. Skip this if `porter list` already
   shows the project.
3. `adopt` only reserves the ports. For each server, run `porter service`
   (`porter service --help` explains it) with the command this project is
   started with, so I can start and stop it from the Porter panel. Give each
   server a clear name with `--id` (web, api, db). Never edit the registry
   file by hand, and never touch ports the registry shows for other projects.
4. From now on, follow the Porter skill: every port comes from Porter. Never
   pick a port yourself and never use a tool's default port (3000, 5173, 8000…).

When you are done, tell me in plain words what you registered and on which ports.
```

Do the same in each project. The skill is installed once per agent; after that, the agent uses Porter whenever it starts a server.

### By hand

**1. Start the project** the way you usually do, so its servers are running.

**2. Open a terminal in the project's folder** and register it. Replace `~/code/my-app` with your project's folder (on Windows, something like `C:\Users\you\code\my-app`):

```bash
cd ~/code/my-app
porter adopt .
```

The first time, it creates the registry. It prints the ports it found, for example:

```
adopted my-app: block(s) 7600; ports 7601 node
next, say how each one starts, with the command you use to start it (Porter sees only the process on the port):
  porter service my-app/node -- <command>    (listening now: node node_modules/.bin/vite)
```

A *block* is the range of 10 ports the project now owns, here 7600–7609. If nothing was running, it prints `nothing listens in the folder right now` and still gives the project a block for later.

**3. Say how each server starts.** Porter wrote down the ports, not how to start the servers. For each line it suggested, run it with the command you type to start that server, for example:

```bash
porter service my-app/node --id web -- npm run dev
```

Replace `npm run dev` with your own command. The server itself must listen on that port: if it does not take the port from its own settings, pass it, for example `-- npm run dev -- --port 7601`. `--id web` renames `node` (the name of the process Porter saw) to a name you will recognise. Porter answers `my-app/web on port 7601 now starts with npm run dev`. A server that was not running: add it with a free port of your block, `porter service my-app/api --port 7602 -- npm run api`. To change a command later, add `--replace`.

**4. Check the registry:**

```bash
porter check
```

It prints `OK: 1 project, 1 service`. A `warning` line is information only. An `error` line names the line of the file to fix.

**5. Look at the panel** (http://127.0.0.1:7720): the project now has its own group, and each server you described has a start and a stop button. `porter start my-app/web` does the same in the terminal.

**Install the agent skill by hand** (optional). For Claude Code, on macOS or Linux:

```bash
mkdir -p ~/.claude/skills/porter
curl -fsSL https://raw.githubusercontent.com/MANikishin/porter/main/skills/porter/SKILL.md -o ~/.claude/skills/porter/SKILL.md
```

On Windows, in PowerShell:

```powershell
New-Item -ItemType Directory -Force "$HOME\.claude\skills\porter" | Out-Null
irm https://raw.githubusercontent.com/MANikishin/porter/main/skills/porter/SKILL.md -OutFile "$HOME\.claude\skills\porter\SKILL.md"
```

For other agents, the end of [SKILL.md](skills/porter/SKILL.md) says where the file goes.

## Everyday commands

| Command | What it does |
|---|---|
| `porter ui` | Opens the panel |
| `porter status` | Lists the services and whether they run |
| `porter start my-app/web` | Starts a service (`project/service`) |
| `porter stop my-app/web` | Stops it |
| `porter logs my-app/web -n 50` | The last 50 lines of its log; `-f` keeps following |
| `porter list` | Projects and their ports |
| `porter check` | Checks the registry for mistakes |
| `porter --help` | All commands; `porter <command> --help` explains one, with examples |

Every command takes `--json` for scripts and agents.

---

## Reference

### Write the registry by hand

The registry is `~/.porter/registry.yaml` (on Windows, `.porter\registry.yaml` in your user folder). `porter adopt` creates it; you can also write it yourself. If you used Porter v0.1, `porter migrate path/to/old-registry.yaml` converts your old file. An example:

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

A service of `kind: process` has a `cmd` that Porter runs to start it; `kind: docker` is a container; `kind: reserved` only keeps the port taken. A JSON Schema ([schema/porter-registry.v2.json](schema/porter-registry.v2.json)) describes every field.

Write dates in quotes (`opened: "2026-01-15"`): unquoted YAML dates are read as dates, not strings, and fail validation. Keep secrets out of the registry: every tool and agent on your machine may read it. Put secrets in the project's own `.env`.

After a hand edit, run `porter check`. Exit code 0 means valid, 1 means errors, 2 means there is no registry.

### Settings

Environment variables, read by every command and stored into the autostart entry by `porter daemon install`:

| Variable | Default | Meaning |
|---|---|---|
| `PORTER_HOME` | `~/.porter` | Porter's folder: the registry, its lock, the state of started services, the logs |
| `PORTER_REGISTRY` | `<PORTER_HOME>/registry.yaml` | Registry file |
| `PORTER_PORT` | `7720` | Port of the web panel and API |

To try the daemon without installing it, run `porter daemon run` and open `http://127.0.0.1:7720`; it stops when you close the terminal. `porter daemon uninstall` stops starting it at login (services it started keep running). After `brew upgrade porter`, `porter daemon install --keep-env` restarts the daemon on the new version with the same `PORTER_*` values.

### The web panel

The panel is designed as a narrow column next to your editor. In Chrome you can install it as an app from the address bar or the browser menu, and the number of crashed services then appears on its Dock icon.

Keys: `↑` `↓` select a service, `Enter` opens its log, `S` starts or stops, `/` filters the log, `A` shows only active services, `E` edits the registry, `⌘K` (Ctrl K outside macOS) searches; ⌘-click (Ctrl-click) a row to open the service in the browser. The `?` in the header explains every mark.

Services that Porter did not start (other processes listening on registry ports or outside the registry) are shown too, and can be stopped after a confirmation; system processes never get a stop button.

### Other ways to install

**Install script options.** `install.sh` takes options after `sh -s --`: `--version 2.0.0` for a given release (the latest by default), `--dir ~/bin` for another folder. `install.ps1` takes `-Version` and `-InstallDir`. Each checks the download's SHA-256 against the release's `SHA256SUMS`.

**Downloaded with a browser.** The archives are also on the [releases page](https://github.com/MANikishin/porter/releases). macOS quarantines a file a browser downloads and refuses to run an unsigned program; after unpacking it into `~/.local/bin`, clear the mark once:

```bash
xattr -d com.apple.quarantine ~/.local/bin/porter
```

**With Cargo** (Rust needed): `cargo install --git https://github.com/MANikishin/porter --locked porter`. This builds the commands and the daemon **without the web panel**, which is built with Node.js from a clone: see below.

### Install from source

You need:

1. **git**: type `git --version`; on a Mac, if it offers to install the developer tools, accept.
2. **Rust**: install it from [rustup.rs](https://rustup.rs); then `cargo --version` should print a version.
3. **Node.js 22.18 or newer**, only to build the web panel once; Porter itself does not need it. Download the LTS installer from [nodejs.org](https://nodejs.org); npm comes with it.
4. **Docker**, optional, only if your projects run databases or other services in Docker.

```bash
git clone https://github.com/MANikishin/porter.git
cd porter
npm --prefix web ci
npm --prefix web run build                                    # builds the web panel
PORTER_REQUIRE_UI=1 cargo install --path crates/porter --locked   # builds porter with the panel inside
```

`cargo install` puts `porter` into `~/.cargo/bin`, which rustup adds to your PATH. `PORTER_REQUIRE_UI=1` makes the build fail if the panel was not built first, instead of producing a binary without it. (On Windows PowerShell, run `$env:PORTER_REQUIRE_UI=1` on its own line first.) Then continue from `porter daemon install` in your system's steps above.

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
