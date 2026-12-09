# Porter v2 — native CLI + daemon, three platforms

**Date:** 2026-11-26
**Status:** approved by the author, 2026-11-26
**Author of decisions:** Mikhail Nikishin
**Inputs:** [usage scenarios](2026-11-26-porter-usage-scenarios.md) (the author's words); the v0.1 design, `docs/superpowers/specs/2026-10-05-porter-design.md` at tag `v0.1.0-node-legacy` (behaviour and its key decisions log, in Russian); [C4 of v0.1](../../architecture/README.md) (the code as it is); [passport](../../PASSPORT.md) (known limitations)
**Base code:** v0.1, tag `v0.1.0-node-legacy` (6bd8acf)

Statements marked **(author)** are the author's decisions. Statements marked **(call)** are the spec writer's calls; the author can overturn them.

---

## 1. Intent

Developers, and in particular vibecoders (non-technical people building with AI agents), keep many local projects on one machine. Each project has dev servers, databases in Docker, preview servers, test stands, and presentations and mockups shown to clients. Ports collide between projects, temporary stands are forgotten, and nobody remembers what ran on a port last month.

Porter v0.1 solved this for one person on macOS: a YAML registry of ports, plus a Node daemon with a narrow UI column. v2 turns it into an open-source tool for everyone:

- a **lightweight CLI** that agents and people use to book, release and look up ports;
- an **always-on daemon with a UI** that shows everything that runs and holds the services it started;
- **one native binary**, no Node;
- **macOS, Windows and Linux** from the first version.

## 2. Goals, non-goals, anti-goals

**Goals**

1. An agent books ports for a temporary activity (a stand, a presentation, a mockup), uses them, and releases them. The registry does not fill up with leftovers.
2. An agent finds what ran on a reused port and when, and can bring it back.
3. The author sees all projects, services, state, CPU/RAM per service and per project, and logs. They start and stop anything, including processes Porter did not start.
4. The daemon does not load the system (budget in 7.9).
5. The same behaviour on macOS, Windows and Linux, shown by CI on all three.

**Non-goals**

- Remote machines, teams, a shared registry.
- A reverse proxy with `*.localhost` names (possible later; not in v2).
- Managing processes that are not tied to a port.
- Logs of processes Porter did not start: a running process's stdout cannot be attached afterwards.

**Anti-goals** (it fails even if it "works")

- The daemon is noticeable in Activity Monitor or Task Manager while idle.
- An action has two ways to happen ("if the daemon is down, the CLI does it itself"). **(author)**
- The port is declared "done" without the v0.1 behaviour being proven by tests. This is how the previous Tauri port failed. **(author)**
- `stop` reports success while a grandchild process still holds the port (the Windows trap, 7.4).
- A CLI write silently loses comments or formatting in the author's hand-edited registry.

## 3. Scenarios

The full text is in [the scenarios doc](2026-11-26-porter-usage-scenarios.md). In short:

| # | Who | What |
|---|---|---|
| 1 | agent | books free ports near the project's ports for a named activity, uses them, releases them |
| 2 | author | opens the UI: projects, services, state, who started each service, CPU/RAM, logs, start/stop, edit the registry |
| 3 | agent | finds what ran on a port and when, to resolve a mix-up or to bring it back |

The example setup in the scenarios (Project 1 on 3000–3017) is a requirement, not an illustration. Porter must accept projects that already sit on tool default ports (5.5).

## 4. Architecture

```mermaid
flowchart LR
  R[~/.porter/registry.yaml] -->|read + locked write| C[porter CLI]
  R -->|watch| D[porter daemon]
  K[OS sockets table] --> D
  E[Docker Engine API + events] --> D
  D -->|spawn, output to file| S[Services]
  S --> F[~/.porter/logs]
  F -->|tail| D
  D -->|HTTP + SSE, 127.0.0.1:7720| U[UI: React + shadcn, embedded]
  C -->|start / stop| D
  M[launchd / systemd --user / Task Scheduler] --> D
```

One binary `porter`, written in Rust **(call)**: smallest idle memory, mature crates for sockets, processes and the Docker API, and a later Tauri shell can reuse the code.

**Two roles, one path per action (author):**

| Action | Who does it | When the daemon is not running |
|---|---|---|
| `book`, `release`, `history`, `check`, `list` | the CLI itself: reads and writes the registry, then exits | works |
| `start`, `stop`, `status`, `logs` | the CLI asks the daemon over HTTP | clear error "daemon is not running — `porter daemon install`"; nothing is done another way |
| watching, crash detection, holding services, UI | the daemon | — |

The daemon is **always on**, including when the UI is closed **(author)**. It is started at login by the OS service manager and restarted if it crashes.

## 5. Registry v2

### 5.1. Location

Everything Porter keeps lives in one folder in the user's home, the same on all platforms **(call)**:

```
~/.porter/
  registry.yaml        the registry (author: in Porter's folder in the user's home)
  registry.lock        write lock
  state.json           services the daemon holds: PID + start time + log
  logs/<project>/<service>.log   5 MB × 3
  daemon.log
```

`~` is `/Users/<name>` on macOS, `/home/<name>` on Linux and `C:\Users\<name>` on Windows. v0.1 paths (`~/.claude/…`, `~/Library/…`) are not used in v2.

### 5.2. Structure

```yaml
# yaml-language-server: $schema=https://<public-host>/schemas/porter-registry.v2.json
version: 2

settings:
  release: next-task          # manual | end-of-task | next-task  (author: per-user setting)

allocation:
  block_size: 10
  first_block: 7600

avoid:
  - ports: [5000, 7000]
    reason: macOS ControlCenter (AirPlay)

projects:
  - id: project-1
    title: Project 1
    path: ~/Dev/project-1
    blocks: [7740, 7750]
    services:                           # permanent
      - { port: 7740, id: web, kind: process, cmd: [npm, run, dev] }
      - { port: 7741, id: api, kind: process, cmd: [npm, run, api] }
    activities:                         # temporary, named groups
      - id: client-data-stand
        title: stand on the client's data, clean database
        opened: "2026-11-26"
        services:
          - { port: 7744, id: stand-web, kind: process, cmd: [npm, run, dev], cwd: . }
          - { port: 7745, id: stand-db, kind: docker, container: p1-client-db }
    archive:                            # released activities, structured
      - id: demo-v2
        title: presentation of mockup v2
        opened: "2026-11-02"
        released: "2026-11-05"
        services:
          - { port: 7755, id: deck, kind: process, cmd: [npx, serve, presentations/v2], cwd: . }
    notes:                              # v1 `history` prose, kept read-only after migration
      - { date: "2026-09-24", note: "7742–7743 demo stands, released" }
```

- A **service** is unchanged from v1: `kind: process | docker | reserved`, `cmd` as an array, dates as quoted `YYYY-MM-DD` strings.
- An **activity** is a named group of services inside a project, with `id`, `title`, `opened` and `services`. Its ports count as booked.
- **A service is addressed as `<project>/<service>` wherever it lives**, in the project's services or in an open activity. This is the same key as in v0.1 (API `key`, `state.json`, log path, UI `data-key`), so the API stays unchanged (call).
- **`release` moves the whole activity into `archive`** with `released` set. The services are copied as they were, so `cmd` and `cwd` are kept, and that is enough to bring the activity back (goal 2).
- **Bringing an activity back** has no command of its own: the agent reads `porter history`, then runs `book` and `add` with the archived `cmd` and `cwd` under a new activity id. The skill teaches this (call: keeps the CLI small; a `restore` command can come later if agents struggle).
- `archive` ports do **not** count as booked.
- `settings.release` is read by the agent skill (section 9). Porter itself never releases anything **(author)**.

### 5.3. Rules (`porter check`)

The schema handles structure, as in v1. The meaning rules extend v1's six:

1. Project blocks do not overlap.
2. A port is booked once across all `services` and open `activities`.
3. A port outside the project's blocks needs `outside_block` with a reason.
4. `avoid` ports are never picked by `porter book`. If a port from `avoid` is already in the registry, that is a **warning**, not an error (5.5).
5. Project `id` is unique; a service `id` is unique within the project, across its services and all open activities (archived services are not addressable and may repeat ids); an activity `id` is unique within the project, including the archive.
6. A port inside another project's block is an error.
7. `archive` and `notes` entries are immutable once written; `porter check` does not validate their ports against current bookings.

### 5.4. Booking algorithm (`porter book`)

`porter book <project> <activity-id> --ports N [--title …]`

1. Take the write lock (5.6).
2. Candidate ports: the project's blocks in ascending order.
3. Skip ports that are booked in the registry, ports in `avoid`, and ports **listening right now** (checked on both 127.0.0.1 and ::1, as in v0.1).
4. If fewer than N are free, add the next free block to the project's `blocks` by `allocation`, using the same checks, then continue.
5. Write the activity with `opened` = today, and print the ports (`--json` for agents).

There is one algorithm, with no options for where the ports come from. The author's "free ports near the project's ports" means the project's own blocks first.

### 5.5. Projects on default ports

The open-source audience starts on 3000, 5173 and 8000. In v2, `porter adopt <path>` (and the agent skill) registers an existing project with the ports it already uses. Its block is computed from those ports (for example 3000 → block `3000`), and rule 4 only warns. v1's hard rule "never use tool defaults" stays as advice in the skill for **new** projects, not as a registry error **(call)**.

### 5.6. Writes

- Every write, from the CLI or from the UI through the daemon, goes through **one writer**: take an exclusive lock on `registry.lock` (flock / `LockFileEx`), read, change, validate (schema + rules), write a temp file, rename it over the original. If validation fails, nothing is written and the error is printed.
- **Comments and formatting are preserved.** The registry is edited by hand and holds comments. Every write, from any command or the UI, changes only the nodes it touches; a node that is added or replaced whole (a new activity, an edited service) may be written in canonical form, but nothing outside it moves. `migrate` is the one exception: it writes a new file (call). Acceptance: a made-up fixture registry full of comments, blank lines and flow-style entries differs, after `book` then `release`, from the original only in the intended lines. Before rollout, the same is checked by hand on the author's real registry, outside the repository.
- Hand edits stay allowed. They are not covered by the lock, which is why the skill sends agents through the CLI.
- The daemon watches the file and reloads it after any change. If the YAML is invalid, it keeps working with the last valid version and shows the error with its line number (as in v0.1).

### 5.7. Migration from v1

`porter migrate <v1-file>`, run once:

- copies the v1 registry into `~/.porter/registry.yaml` as `version: 2`;
- keeps every project and service as they are; `history` becomes `notes`;
- does **not** guess which services are temporary. Moving them into `activities` is done afterwards by the author or an agent;
- leaves the v1 file in place. Rewriting the `CLAUDE.md` / `AGENTS.md` rule to point to the new path is a separate step in the rollout (12).

The v1 schema stays immutable; v2 is a new file `porter-registry.v2.json`.

## 6. CLI

Human-readable output by default; `--json` for agents on every command that prints data. `porter --help` lists the commands, one line each; `porter <command> --help` (also `-h`, `porter help <command>`) explains one: purpose, usage, arguments and options, examples, exit codes (log row "Per-command help"). Exit codes: 0 OK, 1 validation or user error, 2 registry not found, 3 daemon not running, 4 `porter daemon run` only: its port is held by another process (log row "Exit code 4").

| Command | Does |
|---|---|
| `porter check [file]` | schema + rules; warnings are printed but exit 0 |
| `porter list [project]` | projects, services, activities with their ports (from the registry only) |
| `porter book <project> <activity> --ports N [--title]` | books ports (5.4) |
| `porter add <project> <activity> <service-spec>` | adds a service with a command to an open activity on one of its ports |
| `porter service <project>/<service> <service-spec> [--port N] [--id NEW] [--replace]` | says how one of a project's own services starts: fills a `reserved` service in place (what `adopt` records), or adds a new one on a port of the project's blocks; `--replace` writes over a described one; `--id` renames a reserved service Porter never started (log row "Project services from the CLI") |
| `porter release <project> <activity>` | moves the activity into `archive`; refuses if any of its ports is listening right now, whoever holds it (the same check as `book`; stop it first). This works without the daemon and covers Docker and foreign processes alike (call) |
| `porter history <port> \| --project P \| --since DATE` | searches `archive` and `notes` of all projects |
| `porter adopt <path>` | registers an existing project with the ports it listens on now |
| `porter migrate <v1-file>` | 5.7; the file is required (log row "migrate argument") |
| `porter status` | live state from the daemon |
| `porter start / stop <project>/<service>` | through the daemon |
| `porter logs <project>/<service> [-n N] [-f]` | through the daemon |
| `porter daemon run` | runs the daemon in the foreground (what the service manager calls) |
| `porter daemon install / uninstall` | registers or removes the daemon with the OS service manager |
| `porter daemon install --keep-env` | as `install`, but `PORTER_HOME` / `PORTER_REGISTRY` / `PORTER_PORT` this shell leaves unset are taken from the entry already installed (what the install scripts run after an upgrade; a Windows task carries none) |
| `porter ui` | opens `http://127.0.0.1:7720` in the browser |

`porter add` (an activity's ports) and `porter service` (a project's own services) exist so an agent never needs to hand-edit YAML to describe how a service is started. With `book` → `add` → `start` → `release`, an agent's whole cycle goes through the CLI.

## 7. Daemon

### 7.1. Loop

One steady tick every 2 seconds **(call)**, with no modes. Each tick:

- reads the OS sockets table **in-process** (no `lsof`, `netstat` or `ss` child processes);
- refreshes processes (PID, parent, start time, cwd, CPU, RAM) in-process;
- runs `reconcile`, a pure function: registry + listeners + containers + own processes → status per service. It is ported from v0.1 with its table tests;
- sends a snapshot over SSE **only if it changed** (as in v0.1).

Docker is not polled. The daemon subscribes to the Engine API event stream (start, die, stop) over the Docker socket (unix socket, or a named pipe on Windows), and lists containers once at start and after each event. If Docker is unavailable, docker services show "docker unavailable" and the daemon carries on.

Crashes of its own services are seen at once, when the child exits, without waiting for a tick.

### 7.2. Statuses

The same seven as in v0.1 ([C4 · Code, Service status](../../architecture/c4-code.md)): `stopped`, `starting`, `running`, `running-foreign`, `unhealthy`, `crashed`, `conflict`. They come with the same "outside the registry" and "system" groups and the same "looks like project X" guess by cwd prefix. Activities add no new statuses; their services are services.

"System" folders: the built-in list holds only OS locations (`/`, `~/Library` on macOS, `/usr` and `/opt` on Linux, `C:\Windows` and `Program Files` on Windows). Anything else, such as an agent tool's home folder, is added by the user in `settings.system_paths` (POR-8; v0.1 hardcoded one personal folder).

### 7.3. Start

- The port must be free (127.0.0.1 and ::1), otherwise refuse and name who holds it.
- Output goes to the log file opened in append mode, and the file descriptor is handed to the child. There is no pipe: a pipe breaks when the daemon restarts, and v0.1 saw `EPIPE` crashes from it.
- Environment: on macOS and Linux, the daemon takes the login-shell environment once at start (`$SHELL -lic env`), because launchd and systemd give an empty PATH. On Windows, the logon task inherits the user's environment.
- `starting` → `running` when the port listens; the wait is up to 60 s.

### 7.4. Stop and holding a process tree

| Platform | Own service | Foreign process |
|---|---|---|
| macOS, Linux | the child gets its own process group; `SIGTERM` to the group, up to 5 s, then `SIGKILL` | after confirmation; the signal goes to the group only if `pgid == pid`, otherwise to the one process (v0.1 rule: never kill the agent's group) |
| Windows | the child is placed in a **Job Object**, with a console of its own and no window (a leader that has exited leaves no console to send into: then the job is terminated after the grace); stop = try a graceful stop (`CTRL_BREAK` to its group, sent from inside its console: log row "Windows graceful stop"), up to 5 s, then terminate the whole job | after confirmation; terminate that one process |

Success means **the port is free**, not that a signal was sent (v0.1).

### 7.5. Holding services across daemon restarts

`state.json` stores PID + process start time per own service, and the port it was started on (POR-36). After a restart the daemon re-adopts a service only when both match: PIDs get reused, and without the time check `stop` could kill a stranger (v0.1). On Windows, a re-adopted process is put back into a Job Object if it is not in one already.

### 7.6. Logs

Path: `~/.porter/logs/<project>/<service>.log`. Rotation is copytruncate at 5 MB × 3. Append mode is mandatory, so there are no NUL holes after truncation. The rotated file is recognised by the change of `.log.1`, as in v0.1. On Windows, the file is opened with share flags that allow truncation while the child keeps writing; this must be proven by a test.

Docker services get logs too, from the Engine API log stream, and only while the UI shows that service's log. v0.1 deferred this; the Engine API makes it cheap (call).

### 7.7. Metrics

CPU % and RAM for each running service, summed over its **process tree** (the wrapper plus its children: `npm` → `node`), and per project as the sum of its services. Foreign processes get the same per-tree numbers. Docker services take their numbers from the container stats in the Engine API, but only while the UI is connected: stats are a stream, and the daemon does not hold it while nobody is looking.

### 7.8. API

The v0.1 endpoints, as described in [C3 · Components, HTTP API](../../architecture/c3-components.md) and [C4 · Code, Snapshot](../../architecture/c4-code.md), stay with the same paths, methods, request shapes and response fields: `/api/snapshot`, `/api/events` (SSE), `/api/logs`, `/api/start`, `/api/stop`, `/api/stop-foreign`. New fields are only added (metrics, activities), never renamed or removed. This lets the v0.1 UI and its Playwright tests run against the new daemon unchanged (section 11).

New endpoints for registry editing from the UI go through the same writer as the CLI (5.6).

The protection from v0.1 is kept in full: only `127.0.0.1`, a `Host` and `Origin` allowlist, `X-Porter: 1` on changing requests, `Sec-Fetch-Site` cross-site → 403, frame denial, a POST body only where the endpoint expects one.

**Commands are never accepted from the browser (author).** v0.1's rule was "the API never takes command text". Registry editing in the UI covers titles, ports, activities, releasing and deleting. The `cmd`, `cwd` and `env` of a service are edited in the file or by an agent through the CLI, not through HTTP: the registry is managed mostly by agents anyway.

### 7.9. Budget

Idle, with the UI closed, 30 registered services, Docker running **(call)**:

- CPU: ≤ 0.5 % of one core on average over 5 minutes;
- RAM: ≤ 30 MB resident.

It is measured on macOS and Linux at least, and reported in the release notes. A budget overrun is a bug.

**Process metrics are decided by measurement (author).** The first step of the plan is a spike: the daemon refreshes CPU and RAM for every process tree on every tick, on a machine with several hundred processes, idle, for 5 minutes. If that fits the budget, metrics are always on and there is no mode. If it does not, process metrics are collected only while the UI is connected, the same way as Docker stats (7.7). The result and the measured numbers go into this log.

## 8. UI

The v0.1 UI is reused: React + shadcn, the 320 px column (direction F), the keyboard, and the alignment of indicators. It is built to static files and **embedded in the binary**, then served on 127.0.0.1:7720. It can be installed as a PWA on all three platforms (Chrome or Edge), and the crash count shows on the app icon through the Badging API where the OS supports it.

Additions and changes:

- All UI and CLI text in English (call; v0.1 is Russian, POR-8). The strings are kept in one module per side, so a translation can be added later without touching components.
- The port strip shows the range of the user's own blocks, computed from the registry, instead of v0.1's hardcoded 7600–7729 (POR-8).
- CPU and RAM columns per service and per project. Cells have a fixed width, by the rule for repeating indicators.
- Activities shown as a sub-group inside their project, with their title and `opened` date.
- A "started by Porter / from outside" mark per service (this already exists as `running` vs `running-foreign`; it gets a clearer label).
- Registry editing: add, edit and delete projects, services and activities, and release an activity. It is built from shadcn `Sheet` + `Form`. Fields: 7.8.

## 9. Agent skill

Porter ships a skill for agents (`skills/porter/SKILL.md` in the repo, plus install notes for Claude Code and other agents). It replaces the current "ports only from the registry" rule in the author's `CLAUDE.md`. It teaches:

- before starting any server, `porter book` for temporary work, or use the project's existing services;
- describe how to start a stand with `porter add`; start and stop with `porter start / stop`;
- release according to `settings.release`: at the end of the task, at the start of the next one (`porter list --json` → open activities of this project → release the leftovers), or leave it to the user;
- when a port is mixed up, run `porter history <port>`;
- never hand-edit the registry when the CLI can do it; never put secrets in `env`.

## 10. Platforms

| | macOS | Linux | Windows |
|---|---|---|---|
| Daemon at login | launchd agent (`~/Library/LaunchAgents`) | `systemd --user` unit | Task Scheduler task "at logon", restart on failure |
| Process tree | process group | process group | Job Object |
| Login environment | `$SHELL -lic env` | `$SHELL -lic env` | inherited |
| Docker | `/var/run/docker.sock` (or the Docker Desktop / OrbStack socket from `DOCKER_HOST` / docker context) | same | named pipe `//./pipe/docker_engine` |
| Foreign process cwd ("looks like project X") | yes | yes | to be proven in the first spike (open question 2) |

**CI is the proof for all three (call).** The author has no Windows or Linux machine. A GitHub Actions matrix (`macos-latest`, `ubuntu-latest`, `windows-latest`) runs the unit and integration tests on every push. A behaviour counts as working on a platform only when its test is green there. A test that is skipped on a platform must say why; a silent green is not accepted.

## 11. Porting from v0.1 and acceptance

The previous port failed because it was not carried over, not checked and not tested **(author)**. v2 is accepted on **evidence carried over from v0.1**, not on the implementer's word:

1. **The v0.1 decision log is a checklist.** Every row that describes behaviour (PID + start time, `::1` for Vite, copytruncate + `.log.1`, signal to the group only if `pgid == pid`, the login-shell environment, a broken `state.json` moved aside, a handler exception → 500, the API protection rows, and so on) maps to a named Rust test. The mapping table lives in the plan, and a row with no test blocks acceptance.
2. **The integration scenarios of v0.1 §6.2** (a grandchild after stop, a daemon restart with a running service, a foreign start time not adopted, a foreign process in the parent's group, rotation without NUL, a launchd-like environment) are rewritten as Rust integration tests on live processes, without mocks, on all three platforms where they apply.
3. **The UI and the Playwright e2e tests of v0.1** run against the Rust daemon and must pass **unchanged**, in this order (call):
   - **gate first:** the v0.1 UI as it is (Russian strings), the v0.1 fixture `tests/fixtures/e2e-registry.yaml` converted to v2 by `porter migrate` (the conversion is the only allowed change), the Rust daemon started through the same `PORTER_PORT`, `PORTER_REGISTRY` and `PORTER_HOME` overrides (the Rust daemon keeps them; `PORTER_HOME` replaces `~/.porter`). Only the launch command in `playwright.config.ts` changes.
   - **then** the switch to English and the new UI features, each as its own step that updates the affected assertions and says why.
4. **Rollback check:** each key protection is verified by reverting its fix; the test must go red. A green test that stays green on revert does not count (v0.1 rule).
5. The Node daemon is deleted only after 1–4 pass. The `v0.1.0-node-legacy` tag stays.

### 11.1. Fate of the v0.1 key decisions

Each v0.1 decision is kept or replaced on purpose. This table is the starting point of the mapping in item 1.

| v0.1 decision | In v2 |
|---|---|
| The YAML registry is the one source of bookings and commands | kept |
| Agents hand-edit the YAML, `porter check` validates; CLI-only writing rejected because two copies diverge | **replaced:** the CLI writes the same file through one locked writer, so there is no second copy; hand edits stay allowed (5.6) |
| Old file left as a pointer instead of being deleted | kept for the v1 YAML after `migrate` |
| Format for students, Porter itself personal and macOS-only | **replaced:** open source, three platforms |
| Foreign processes shown, stopped only after confirmation; system folders without buttons | kept; the system folder list becomes generic (7.2) |
| One Node daemon + Vite/React/shadcn static + SSE + launchd | **replaced:** Rust binary; UI, SSE and the 7720 port kept; a service manager per OS |
| Service output to a file in append mode, not a pipe | kept |
| Re-adoption by PID + start time | kept, on all platforms |
| Signal the group only when `pgid == pid` | kept on macOS and Linux; Windows stops one foreign process |
| copytruncate 5 MB × 3, rotation seen by the change of `.log.1` | kept |
| API guards: id only, Host/Origin, `X-Porter`, frame denial, `Sec-Fetch-Site`, one stop-foreign target, body → 400, logs only for registry keys | kept, all of them |
| Handler exception → 500, bad URL → 400 | kept |
| Daemon works from the last valid registry and shows the error | kept |
| Broken `state.json` set aside as `.bad`, atomic writes | kept |
| Port busy = connect on 127.0.0.1 **and** ::1 | kept, also in `porter book` |
| Port held by a container → `conflict` | kept |
| `reserved` has no start or stop | kept |
| Docker commands run with the login-shell environment | **replaced:** the daemon talks to the Docker Engine API directly; the login environment is still used for `docker compose up` |
| Docker logs deferred | **replaced:** included while the UI looks (7.6) |
| Schema `v1` immutable, change = new file | kept: `v2` is a new file |
| Dates as quoted strings, `pattern` instead of `format: date` | kept |
| Layout F (320 px column), problem row only for failures, CSS-grid rows, own scroll element for logs, full snapshot over SSE | kept (UI is reused) |
| Students' canon (prompt on the course site, production DB edit) | **dropped** from this repository: personal; the agent skill (9) replaces the rule |
| Ports 7720–7729 for Porter | kept |

## 12. Distribution and rollout

- Release binaries on GitHub Releases for macOS (arm64, x64), Linux (x64, arm64) and Windows (x64); `cargo install porter`; a Homebrew tap; a winget manifest. For release 1: install scripts, the tap `MANikishin/homebrew-porter` and `cargo install --git`; winget postponed (log row "Install channels").
- `porter daemon install` is the only setup step after installing the binary.
- The author's rollout: install v2 → `porter migrate` → `porter check` 0 errors → `porter daemon install` → stop the v0.1 launchd agent → rewrite the registry rule in the author's agent instructions to the skill and the new path. The v1 file stays in place as a pointer, as v0.1 did with the old md.
- Porter's own ports: 7720 for the daemon. 7721–7725 are for development and tests, as in v0.1.

### 12.1. Releases

The work is sliced into releases (author, 2026-12-07). This spec and its plan are release 1.

| Release | Scope | Signing |
|---|---|---|
| 1 (this plan) | The CLI and daemon binary with the web panel embedded (section 8). Distributed through channels that set no quarantine mark: an install script fetched with `curl`, a Homebrew formula, `cargo install`. GitHub Releases holds the archives the script and the formula download | none: no Apple Developer ID, no Windows certificate. A binary downloaded with a browser is quarantined; the README gives the `xattr -d com.apple.quarantine` line |
| 2 | A tray / menu-bar icon written in Rust (`tray-icon` + `muda`): service statuses and a menu to start and stop them. A client of the daemon's API, like the CLI; the full panel still opens in the browser | none, same channels as release 1 |
| 3 | A standalone app for the panel (Tauri shell or native Rust GUI, chosen then), downloaded as `.app` / `.dmg` and an installer | Apple Developer ID with notarization and a Windows code-signing certificate, for the app and the binary together |

In every release the daemon stays a process of its own; the app and the tray icon are its clients (option C of section 13 stays rejected).

## 12a. Personal values and publication

v0.1 grew from one person's machine. What happens to each known leftover (passport, "Known limitations"; Paperclip POR-6, POR-7, POR-8):

| Leftover | In v2 |
|---|---|
| Registry path `~/.claude/port-registry.yaml` | `~/.porter/registry.yaml` (5.1); the old path is read only by `porter migrate` when given explicitly |
| The v0.1 launchd label (personal reverse-DNS) | decided 2026-12-07: `io.github.manikishin.porter`, the same stem for the systemd unit and the Windows task (`crates/porter/src/identity.rs`). The placeholder `org.example.porter` a daemon may still be installed under is removed by `porter daemon install` and `uninstall` (the old job confirmed gone and the daemon's port released before the new one starts), and `porter status` notes it (log rows "Public identity", "Label change") |
| Schema `$id` on the course site | decided 2026-12-07: the v2 schema's `$id` is the raw URL `https://raw.githubusercontent.com/MANikishin/porter/main/schema/porter-registry.v2.json`, which resolves only once the repository is public; the v1 schema stays where it is, immutable |
| One personal folder treated as "system" | generic list plus `settings.system_paths` (7.2) |
| Port strip range 7600–7729 | computed from the registry (8) |
| Russian UI and CLI text | English (8) |
| POR-7: a poller test needs a live service on port 7600 | gone with the TS daemon. Rule for v2: no test depends on a port outside 7722–7725; the health check is injected |
| POR-6: v0.1 fixtures hold captured personal `lsof` / `docker ps` output and registry examples | not ported. Rust tests use made-up fixtures only; real-machine captures are never committed |
| The current owner's GitHub URLs (the `README.md` badge and clone command, the advisory link of `.github/ISSUE_TEMPLATE/config.yml`) | kept: the name `MANikishin/porter` is kept; the repository behind it is new, and the current one is renamed `porter-private` and stays private (decided 2026-12-07, log rows "Public identity" and "Publication — where and how"; row "Where the new history lives") |
| v0.1 git history holds personal data | publication happens from a new history (one initial commit, or `git filter-repo`), after the Node daemon is removed; `trailerSince` of the docs audit moves to the first commit of the new history (passport) |
| Where the new history lives (author, 2026-12-07: published, owner `MANikishin`, the current repository's name) | a new GitHub repository `MANikishin/porter`; the existing one is renamed `porter-private` and stays private with its tags and Actions record. `scripts/publish/new-history.ts` builds two commits from a `main` commit: the tree byte for byte, then `trailerSince` set to the first. Steps of the day: runbook `docs/superpowers/plans/2026-12-07-publication.md` (T17d) |

## 13. Approaches considered

| Option | What | Trade-off | Outcome |
|---|---|---|---|
| A | keep the Node daemon of v0.1 and make it thrifty (polling rate depends on whether the UI is open); add CLI commands in TypeScript | least work, keeps all tests as they are; needs Node installed, about 40–60 MB idle, adds modes and conditions | rejected by the author: dependency on Node, conditional architecture |
| B | one native binary for the CLI and the daemon, the UI embedded | about 5–30 MB idle, no runtime to install, one path per action; all of v0.1's behaviour must be ported and proven again | **chosen (author)** |
| C | a Tauri app in the tray as the daemon | ties supervision to a webview process, heavier than B; the CLI has to reach a GUI process | rejected |

Within B, Go was considered against Rust. Both give one binary. Rust was chosen for lower idle memory and for the `sysinfo` / `netstat2` / Docker API crates **(call)**.

## 14. Key decisions log

| Decision | Choice |
|---|---|
| Product shape | CLI for commands + always-on daemon with UI; must not load the system (author, 2026-11-26) |
| Runtime | One native binary, Rust; Node daemon (A) and Tauri daemon (C) rejected; Rust over Go for idle memory and crates (author: native; writer's call: Rust; 2026-11-26) |
| Architecture style | One path per action; the CLI never takes over the daemon's work; no polling modes (author, 2026-11-26) |
| Daemon lifetime | Always on with the UI closed: instant crash signal, holds its services across restarts (author, 2026-11-26) |
| Platforms | macOS, Windows, Linux in v1, proven by a CI matrix (author: platforms; writer's call: CI as proof; 2026-11-26) |
| Registry location | `~/.porter/registry.yaml` with state and logs next to it, the same on every OS; replaces `~/.claude/port-registry.yaml` and `~/Library/…` (2026-11-26) |
| Activities | A named group of services inside a project; release moves it whole into a structured `archive`; replaces "temporary service + prose `history` line" of v1 (2026-11-26) |
| Who releases | The per-user setting `settings.release`, read by the agent skill; Porter never releases by itself (author, 2026-11-26) |
| Archive reader | The agent; searchable by port with `porter history`; keeps `cmd`/`cwd` so the activity can be brought back (author, 2026-11-26) |
| Registry writes | One locked writer for the CLI and the UI, preserving comments; hand edits still allowed (2026-11-26) |
| Default ports | Projects on 3000/5173/8000 are adopted; `avoid` is a warning for existing entries and a hard stop only for `book`; replaces v1's hard rule for the open-source audience (2026-11-26) |
| Discovery | In-process sockets table and Docker events instead of spawning `lsof` / `docker ps` each tick; replaces v0.1 §3.2 (2026-11-26) |
| Tick | Steady 2 s; v0.1 had 3 s with `lsof` (2026-11-26) |
| Windows process tree | Job Object, so `stop` frees the port of a grandchild (2026-11-26) |
| Acceptance | v0.1 decision log → named tests; v0.1 Playwright e2e unchanged; rollback check; reaction to the failed Tauri port (author, 2026-11-26) |
| Commands over HTTP | The UI does not edit `cmd`/`cwd`/`env`; keeps v0.1's "API never takes command text"; agents manage the registry anyway (author, 2026-11-26) |
| Process metrics | Decided by a measurement spike first in the plan: always on if within the idle budget, otherwise only while the UI is connected (author, 2026-11-26) |
| Docker stats | Only while the UI is connected, to keep the idle budget (2026-11-26) |
| Docker logs | Included, from the Engine API, only while the UI shows that log; replaces v0.1's "deferred" (2026-11-26) |
| Language | English UI and CLI, strings in one module per side for later translation; v0.1 was Russian (writer's call, 2026-11-26) |
| System folders | Built-in OS locations + `settings.system_paths`; replaces v0.1's personal hardcoded folder (2026-11-26) |
| v0.1 decisions | Each one kept or replaced on purpose, table 11.1 (2026-11-26) |
| Publication | From a new git history after the Node daemon is removed; v0.1 fixtures are not ported (2026-11-26) |
| Publication — where and how | Published, owner and name `MANikishin/porter` (author, 2026-12-07). A new repository with a two-commit history from `git archive` of a `main` commit, checked by tree hash; the existing repository renamed `porter-private`, kept private. Rejected: making the existing repository public after a force push (its Actions logs would become public, replaced commits stay reachable by SHA), and `git filter-repo` (it has to prove every removed path). Adds to the Publication row (T17d, 2026-12-07). Note (T17d merge, 2026-12-07): the names derived from the owner (service label, schema `$id`, tap) are in the row "Public identity"; the `$id` is a raw URL on the public `main`, so it resolves only once the repository is public (runbook step 9) |
| Service address | `<project>/<service>` for activity services too; service ids unique across the project and its open activities; keeps the v0.1 API key (writer's call after builder check, 2026-11-26) |
| Release guard | `release` refuses while any of the activity's ports is listening; no daemon or `state.json` needed (writer's call after builder check, 2026-11-26) |
| Bringing back | No `restore` command; `history` → `book` → `add` through the skill (writer's call after builder check, 2026-11-26) |
| e2e gate order | v0.1 Playwright tests first unchanged (Russian UI, migrated fixture, same env overrides), English and new features after (writer's call after builder check, 2026-11-26) |
| Write scope | Every write keeps everything outside the touched node; replaced or new nodes may be canonical; `migrate` writes a new file (writer's call after builder check, 2026-11-26) |
| Process metrics — result | Only while the UI is connected, like Docker stats, on every platform: spike T0 measured all-process per-tree CPU/RAM every 2 s at 1.27 % of one core on macOS (~750 processes) and 0.48 % on Linux CI (~145 processes, ≈2.5 % scaled to 750), against the 0.5 % budget; peak RSS ≤ 8.5 MB everywhere; Windows CPU is not measurable with GetProcessTimes (15.6 ms quanta), so budget tests on Windows use cycle time (`QueryProcessCycleTime`). Resolves the "Process metrics" row above (spike T0, approved by the coordinator, 2026-11-26) |
| Windows foreign cwd | Partly available: spike T0 read cwd for 28/30 same-user processes on an elevated windows-latest runner (1 access denied, 1 PEB read failed); a non-elevated daemon also misses elevated processes. When cwd is missing on any OS, the UI says "unknown" and the "looks like project X" hint is not guessed. Closes open question 2 (spike T0, 2026-11-26) |
| Listener discovery | Every tick only the listening-socket table, compared by (port, socket identity); owners resolved only when it changes. Linux: `/proc/net/tcp{,6}` (0.021 % on CI, ≲0.05 % projected for a dev machine; a per-tick fd walk would be ≈1.1 % there) + fd-walk resolve on change. Windows: `GetExtendedTcpTable` LISTENER, owners included (≤0.009 %). macOS: per-pid fd list with socket details only for new fds (0.18 % vs 0.34 % for a full walk). One path per platform; the macOS `pcblist_n` sysctl (≈0.03 %) only shows the caller's own sockets to an ungranted binary on macOS 27 — revisit after signing (open question 1). Replaces the plain "in-process sockets table" of the Discovery row (spike T0, approved by the coordinator, 2026-11-26) |
| Process classification | Project = cwd inside the project's path (longest match); "looks like project X" = cwd under a folder that contains exactly one project; no cwd → outside the registry with no guess (v0.1 treated it as system); the more specific path beats a system path, a tie goes to the project (v0.1 checked system first); `/` is system on every OS as an exact match only; Windows paths compare case-insensitively with either separator (T6, approved by the coordinator, 2026-11-27) |
| Stop buttons for unplaced processes | A process whose cwd can't be read (Windows system services, other users' processes), whose process info is missing, or whose listener has no visible owner gets no stop button: it can't be placed or checked against PID reuse, and a non-elevated daemon could not stop it anyway. On a port that a container publishes, the container is the holder, even when an unknown port forwarder (Podman `gvproxy`) holds the socket (T8 review, coordinator, 2026-11-27) |
| migrate argument | `porter migrate <v1-file>` takes the v1 file as a required argument; §6's optional `[v1-file]` had no impersonal default (v0.1's path was personal). v1 `booked` becomes the first note (T5, coordinator, 2026-11-27) |
| Starting allocation | A registry created by `porter adopt` starts at `first_block: 7600`, `block_size: 10`, and avoids 7720–7729 (Porter itself) and 5000/7000 (macOS AirPlay); allocation skips any block that overlaps an `avoid` port. 41000 was rejected: it is inside Linux's ephemeral range (T4, coordinator, 2026-11-27) |
| macOS: other users' listeners | Invisible to discovery on macOS: the per-process fd walk only reads our own user's processes, and `pcblist_n` is filtered for an ungranted binary (Listener discovery row). Root and other-user daemons do not appear in `foreign`/`system`. Ports are never trusted as free from discovery alone: `book`, `start` and the status of registry ports also probe by connecting on 127.0.0.1 and ::1, and a port that answers with no visible owner shows as held by an unknown process. Adds to the Listener discovery row (T6 review, coordinator, 2026-11-27) |
| Budget risk: macOS discovery under load | After the T6 review fixes (re-asking listening fds every tick, a full re-check every 5th tick, owners in the change key), discovery alone measured 0.14 % of one core on a quiet Mac but 0.35–0.49 % on the same Mac loaded by parallel builds (~750 processes), with the fixes' own cost inside the noise. That leaves little room in the 0.5 % daemon budget. T14 measures on a quiet machine and under load; if over, the options in order are a full re-check every 10 ticks, then skipping `PROC_PIDLISTFDS` for processes whose fd count is unchanged (T6, coordinator, 2026-11-27) |
| Exit code 4 | `porter daemon run` exits 4 when its port is held by another process (Review Focus 3), so a service manager can tell it from a crash: systemd does not restart on 4 (`RestartPreventExitStatus=4`, start limit 5 in 5 min); launchd cannot exclude a code, so `KeepAlive { SuccessfulExit = false }` with `ThrottleInterval` 30 s; Task Scheduler restarts 3 times a minute apart. Adds to §6's codes (T12, approved by the coordinator, 2026-11-30) |
| Daemon log | Every message of `porter daemon run` also goes to `~/.porter/daemon.log`, timestamped, rotated like a service log (5 MB × 3); under a service manager nobody reads stderr (T12, approved by the coordinator, 2026-11-30) |
| Live commands | `status`, `start`, `stop`, `logs [-n] [-f]` and `ui` use the panel's HTTP API and guards through a small std-only client; no second API for the CLI (T12, 2026-11-30) |
| Install | `porter daemon install` writes a marked launchd agent, `systemd --user` unit or Task Scheduler task and starts it; a file or task without the marker is refused and named; `PORTER_*` overrides set at install are carried into launchd and systemd, a Windows task gets the user's environment (T12, 2026-11-30) |
| Windows graceful stop | Every service gets a console of its own without a window (`CREATE_NO_WINDOW`) and its own group; the daemon stops it by attaching to that console and sending `CTRL_BREAK`, then detaching. A daemon that is the only process on its console (the one a logon task makes, with a window on the user's desktop) leaves it at start. The task stays InteractiveToken. Measured on windows-latest (spike `tests/windows_console.rs`, Checks #116): a console-less daemon could not send `CTRL_BREAK` to a shared console (error 6) and every stop waited 5 s for `TerminateJobObject`, each service opening a console window; with per-service windowless consoles the stop was graceful in 20 ms with no window; `AllocConsole` was graceful too but made a window; under InteractiveToken the task's process gets a visible console window, under S4U an invisible window station. Ending the task did not kill a child in either logon type (breakaway from the task's job was refused under InteractiveToken, allowed under S4U), so services outlive the daemon. S4U would avoid even the brief window at logon, but needs the "log on as a batch job" right, unproven for a standard user; kept as an option. Closes open question 4 (T12, 2026-11-30) |
| Windows restart | Changes the Task Scheduler part of the "Exit code 4" row: `RestartOnFailure` restarts a task that fails to launch, not one whose process exits non-zero, so a crashed daemon on Windows is started again only at the next logon. Measured on windows-latest by `task_restart_on_failure_after_a_failing_exit`: runs=1 in 80 s, one restart interval being 1 min (Checks #122). No wrapper loop in T12 (T12 review, coordinator, 2026-12-01; open question 5) |
| Windows console daemon | Narrows the "Windows graceful stop" row: only a daemon without a console gives services windowless consoles and attaches to send `CTRL_BREAK`. A daemon with a console (started from a terminal) shares it with its services and sends there, and never leaves it: on 1015cd0 a daemon that left its console for a stop and attached back died on its own Ctrl+Break without its handler logging the stop (Checks #122). The cause is measured by `windows_ctrl_break_after_a_console_switch_measurement` (T12 review, 2026-12-01) |
| Acceptance gate | The v0.1 `tests/e2e/column.spec.ts` and panel run unchanged against `porter daemon run` (34 of 34 on macOS; an `e2e` job on the three runners under the CI cost rule). `playwright.config.ts` changes the launch command and the fixture name, and also escapes the fixtures path it puts into the fixture's quoted `path:` (a Windows path's backslashes would read as YAML escapes); the old config stays as `playwright.v01.config.ts` for checking the Node daemon by hand until T19, not on CI. The decision map is complete: every row's test exists, passes and turned red when its protection was broken (plan, "Decision map"). No difference from the v0.1 API was found (T13, 2026-12-01) |
| e2e environment | The first ubuntu and macOS runs of the gate failed for reasons of the machine, not the daemon, and the fix is in the CI job, the spec and panel staying frozen. macOS (:256): the filter test needs a row in "вне реестра", and a fresh runner has no listener the runner user can see; the job starts one on 7726. ubuntu (:619): without Inter the panel falls back to DejaVu Sans, the expanded tunnel description wraps into 4 lines instead of 3, and the spec's centre click lands on a line boundary where Chromium keeps the drag selection; the job installs `fonts-inter` on Linux. Both reproduced in the Playwright noble image with the same Linux daemon build passing once the condition is met, and the font measured in the CI trace (click at y = box top + 38). Rejected: changing the spec's click position or bundling Inter in the panel (both frozen until T14+; open question 6) (T13, 2026-12-01) |
| One writer for new registries | `porter migrate` writes through `writer::create()`, the same as a first `porter adopt`: under `registry.lock`, and a new registry is published with a hard link from a complete temp file, never replacing a file, also one made without the lock after the last check (rename only where the file system has no hard links). migrate's own create-new write is gone; migrate now needs a usable `PORTER_HOME` for the lock, as every writer does (POR-30, coordinator after review, 2026-12-01) |
| Registry for actions | An action that looks a key up (`start`, `stop`, the logs) polls the registry watch first, as the tick does: `porter start` right after `porter add` finds the service, and an invalid edit is still not taken; the daemon still never writes the file. The skill's retry after `add` is removed. The watch has its own lock, so a lookup (opening a log too) never waits behind a tick's health checks (POR-31 and its review, 2026-12-03) |
| Docker log tail→follow gap | Option (b): the tail is read with `timestamps=true`, the follow with `since=<second of the tail's newest line>` and `tail=all`; a followed line is dropped if its exact timestamp and text match a line the tail sent (counted, so a repeat printed in the same nanosecond still comes) or if it is older than the tail's oldest line; timestamps are stripped before lines reach the UI. bollard and API 1.47 take `since` in whole seconds only, hence the overlap check. An empty tail follows with `tail=<n>`, which covers an empty log and a tail whose deadline fired before any line; a tail cut by its deadline is completed by the follow. Rejected: (a) one followed request with the tail read until a pause (never ends for a busy container, T11 B1). Limits: a backward step of the engine host's clock between the two requests hides lines older than the tail; a time past 2038 does not fit bollard's i32 `since`, and the follow then re-reads the last `n` lines with the same check (author, 2026-12-02, POR-35) |
| Docker log overlap end, long lines | Refines the "Docker log tail→follow gap" row after its review: the overlap check also ends at the first followed line stamped more than 1 s after the tail's newest line, so a tail line that never comes again (rotated away, the container recreated under the same name, a part of a long line sent whole) cannot keep it on, and a backward clock step hides lines only until the follow is past the tail, not for the life of the stream as that row's check allowed. A line over 16 KB is stamped again by the engine for every 16 KB; in a TTY container's raw stream those stamps were left in the text, now they are dropped at every 16 KB of a whole line, checked against a live `-t` container. Rejected: no timestamps for TTY containers (would bring the gap back for them) (POR-35 review, 2026-12-03) |
| Idle budget — measured | Within budget on macOS and Linux after two changes; RAM ≤ 14 MB everywhere (budget 30 MB). Method: `crates/porter/tests/idle_budget.rs`, a release `porter daemon run` with 30 made-up services (2 running processes, 1 running container, 13 stopped processes, 4 absent containers, 10 reserved), Docker running, UI closed, CPU and RSS sampled from outside every 2 s for 300 s. Before: macOS (12-core Apple Silicon, ~740 processes) 0.731 % of one core on average (peak 10 s window 0.94 %); with 6 churn workers 0.252 % (a lightly loaded Apple Silicon daemon runs on slow E-cores, so the quiet run is the binding one); Linux CI (2 vCPU, ~265 processes) 0.027 % quiet, 0.033 % with 2 workers. A profile of the macOS daemon split the CPU about half to the connect probe of unowned registry ports (a thread per address, every tick) and 40 % to discovery's `proc_pidfdinfo`. Changes: (1) the tick probes all such ports in one batch — non-blocking connects from the calling thread and one `poll`, same ports and same answer (`net::listening_among`): 0.492 / 0.507 / 0.491 %; (2) the "Budget risk" row's option 1, a full discovery re-check every 10 ticks instead of 5 (a listener reusing a non-listening descriptor shows within 20 s instead of 10 s): 0.463 / 0.433 / 0.456 %, three quiet runs each. Linux after both changes (no Linux code path changed): 0.040 % quiet, 0.047 % with 2 workers, RSS 11.7 MB (Checks run 46983342269). Option 2 of that row was not needed. The macOS margin is small (~0.05 %), and macOS is guarded only by a local run (`PORTER_MEASURE=idle`): the opt-in `idle-budget` CI job is ubuntu-only and both changed paths are macOS-only (T14 + coordinator, 2026-12-03) |
| Windows exited process | An exited process counts as gone even while Windows still lists it, creation time and all, because some handle to it is open (an antivirus, a process explorer, the test's own `Child`): liveness also waits on the process with a zero timeout (`SYNCHRONIZE`, asked on a handle of its own; a process that cannot be opened for it counts as running, as before), and a terminate refused with "access denied" is not an error once the process has exited, since `TerminateProcess` of an exited process fails with `ERROR_ACCESS_DENIED`. A running process that refuses keeps "access denied". The wait, not `GetExitCodeProcess`, because a process may exit with 259 (`STILL_ACTIVE`). Seen on windows-latest as `stop_foreign_of_a_gone_process_is_done` answering "access denied" (runs 47046474123, 47050188970) (POR-38, 2026-12-03) |
| Palette | Wada Sanzo #335, variant 3: accent Vandyke Red, main button Yellow Orange, log Slate; replaces orange `#FF6B35` (failed contrast 2.5:1 and colour-blind checks against the status dots), 2026-12-04 |
| Colour-blind threshold | Accent vs status dots ΔE ≥ 0.10 under protan/deutan/tritan (0.15 normal vision): the accent never sits in the status column; at 0.15 no vivid accent passes tritanopia against three statuses, 2026-12-03 |
| Header emblem | Mark in ink, word "porter" beside it; mark shape pending, 2026-12-04 |
| Main button and hovers | White text on the main button, `#946521` (5.1:1), hover darker `#7a5722` (6.5:1); replaces the "Palette" row's dark text on Yellow Orange `#ba7a1f` (4.5:1, where any darker hover falls below AA). Red buttons darken on hover to `#9b340a` (7.3:1) instead of fading. Hover always darkens, never fades (author, 2026-12-04) |
| Origin mark and legend | "Started by porter / outside porter" stays in the status label (tooltip, accessible name); a "?" in the header opens a legend of the panel's marks, groups, columns and keys, drawn with the rows' own components (author, 2026-12-04) |
| Re-adopted port | A re-adopted service keeps the port it was started on, saved in `state.json`; a file without one (written before POR-36) takes the registry's, which the daemon reads before it adopts, and so fixes the registry's current port even when it was changed while the service ran (unavoidable for such a file, as before the fix); with neither (an invalid or missing registry at start and an older file) the service is still adopted with port 0, so it stays the daemon's and can be stopped, only its port is not waited for. Rejected: "do not adopt until a valid registry appears", which would leave the service foreign and unstoppable from the panel; "registry port only", which loses the port whenever the registry is invalid at start and follows an edited port the process does not listen on (POR-36, 2026-12-05) |
| Releases and signing | Release 1 (this plan) ships unsigned through channels without a quarantine mark (`curl` install script, Homebrew formula, `cargo install`); release 2 adds a Rust tray / menu-bar icon with start and stop; release 3 adds the standalone panel app and signing (Apple Developer ID, notarization, Windows certificate). The quarantine mark is set by the downloading program (browser, mail, AirDrop), not by the binary, so signing matters once a browser download is the main path, which is the app's (author, 2026-12-07) |
| Public identity | Owner `MANikishin`, repository `github.com/MANikishin/porter`, the repository the work already lives in, made public from a new history (author, 2026-12-07). From it (coordinator, 2026-12-07): service label stem `io.github.manikishin.porter` (lower case, reverse-DNS of the GitHub Pages host; replaces the placeholder `org.example.porter`, which install and uninstall remove when Porter wrote it, before the new service starts, so two daemons never contend for 7720), schema `$id` a raw URL of `schema/porter-registry.v2.json` on `main` (no GitHub Pages site to keep), Homebrew tap `MANikishin/porter` (repository `MANikishin/homebrew-porter`). Not decided: the crates.io package name (`porter` is taken; release 1 uses `cargo install --git`) and the winget id (open question 3). Note (T17d merge, 2026-12-07): "the repository the work already lives in, made public" holds for the name only — the repository behind `MANikishin/porter` is a new one with a new history, and the current one becomes `porter-private` (row "Publication — where and how") |
| Label change | Refines "Public identity": install confirms the old job is gone (`launchctl print`, `systemctl is-active`) before removing its file, then waits up to 10 s for the daemon's port and stops with an error if the old daemon keeps it; the `status` note is temporary (passport) and skipped on Windows (T17c review, coordinator, 2026-12-07) |
| Standalone UI | Deferred to release 3, not dropped: the spec only said "a later Tauri shell" (section 4) and no task was planned. Compared 2026-12-07: a Tauri shell over the current panel (reuses React/shadcn, small scope; three webview engines, no WebDriver for WKWebView) against a native Rust GUI (one rendering on three OSes; the panel rewritten, weaker accessibility and text tooling). Chosen when release 3 starts (author, 2026-12-07) |
| Install channels | Release 1: `packaging/install.sh` and `packaging/install.ps1` fetched with `curl` / `irm` (checksum from `SHA256SUMS`, into `~/.local/bin` or `%LOCALAPPDATA%\Programs\porter`, no sudo, no rc edits; an upgrade re-runs `porter daemon install` for a service of that binary), the tap `MANikishin/homebrew-porter` installing the prebuilt archives, and `cargo install --git` (which builds without the panel). Replaces `cargo install porter` from crates.io and the winget manifest of section 12 for this release; winget postponed. Repository owner `MANikishin` (author, 2026-12-07; T17b, `docs/functional/04-install/install.md`) |
| Installers and PATH | Refines "Install channels": the install scripts no longer only print the PATH line. If the install folder is not on PATH they ask (default yes; `/dev/tty` under `curl \| sh`, `Read-Host` under `irm \| iex`) and with a yes append one marked block to the profile of `$SHELL` (zsh, bash, fish) or add the folder to the Windows user PATH and the open session; no terminal or no yes changes nothing; `--yes` / `--no-modify-path` and `PORTER_INSTALL_MODIFY_PATH` decide without asking. The last lines are numbered next steps, the PATH step before `porter daemon install` (author, 2026-12-09, after getting lost after `irm \| iex` on Windows; POR-46, `docs/functional/04-install/install.md`) |
| Homebrew service path | `porter daemon install` records `<prefix>/opt/<formula>/bin/porter` for a Cellar path that resolves to the same binary, since `brew upgrade` deletes the versioned folder (T17b, 2026-12-07) |
| Overrides after an upgrade | `porter daemon install --keep-env`, run by the install scripts: an override the shell leaves unset is read back from the installed agent or unit (option a of the T17b review; the alternative, the script parsing the entry itself, would duplicate both formats' escaping in sh). A Windows task carries no environment, so nothing to keep there (coordinator, 2026-12-07) |
| Linux release libc | Static musl (`x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl`), linked by the `rust-lld` that ships with Rust: one archive runs on any distribution, Alpine included, and one host links both arches with no C cross toolchain. glibc (`-gnu`) rejected: a binary built on a new runner refuses older distributions' glibc. Possible because the crate has no C dependencies (no `cc`, OpenSSL or ring in `Cargo.lock`); a future C dependency must build for musl or reopen this row (T17a, coordinator's contract, 2026-12-07) |
| Where release archives are built | Linux (x64, arm64) and Windows x64 by `.github/workflows/release.yml` on ubuntu and windows runners into a draft GitHub Release; the two macOS archives and the final `SHA256SUMS` on a Mac (`scripts/release/publish-macos.sh`), because a macOS runner minute costs ×10 (CI cost rule). The version is `crates/porter/Cargo.toml`'s; a tag must equal `v<version>`, never override it. Archive names, contents and `SHA256SUMS` are a contract shared with the install scripts and the Homebrew formula (`docs/release.md`) (T17a, 2026-12-07) |
| Rust toolchain pinned for releases | `rust-toolchain.toml` pins one stable version (1.100.0) for local builds, CI and every release archive; the Docker build uses `rust:<that version>`, the workflows read the channel from the file. Replaces the coordinator's no-pin call of earlier the same day: the review of T17a found one release would ship the output of two compilers (the Mac's stable and Docker's `rust:1`). Raising it is one commit that changes the file and passes the full matrix (T17a review, coordinator, 2026-12-07) |
| Per-command help | Every command has its own help (`porter <command> --help`, `-h`, `porter help <command>`): one-line purpose, usage, arguments and options one line each, examples, its exit codes; `porter --help` keeps one line per command. A mistake in a known command prints that command's help, an unknown command the list. `-h` / `--help` anywhere before `--` asks for help, even after another mistake on the line; after `--` it is the command's of `porter add`, and as an option's value (`--title --help`) it is that value. The text lives in `crates/porter/src/strings.rs` (module `help`), and every example in it is parsed by the real parser in a test. For non-technical users and their agents, who learn a command from its help (POR-48, author 2026-12-09) |
| Project services from the CLI | `porter service <project>/<service>` describes a project's own service with `porter add`'s target and options: a `reserved` one in place (same port and position), a new one with `--port` under the registry's rules, a described one only with `--replace` (the whole description again). A command of its own, not a second form of `add`: a `project/service` key as in `start`/`stop`/`logs` against add's three words, each refusal naming the other. `--id` renames only a reserved service without a log. `porter adopt` stays reserved-only and prints the listener's command line as a hint, never writes it (the process on the port is often not the command typed; pinned paths, secrets in arguments, an environment it cannot read). The panel still takes no commands over HTTP (POR-47, author, 2026-12-09) |
| Adopt hint masks secrets | The adopt hint (text and `--json`) replaces what may be a secret by `***` before printing: values of options named with token, password, passwd, secret, key, auth or credential, `KEY=value` words with such a key, and the user part of a URL. A safer default than printing the user's own command line as it is (coordinator, POR-47 review, 2026-12-09; the author is told) |

## 15. Open questions

1. ~~**Code signing.**~~ Deferred to release 3 on 2026-12-07 (12.1, log row "Releases and signing"). Was: unsigned binaries trip Gatekeeper on macOS and SmartScreen on Windows for people who download them directly. Signing needs an Apple Developer account and a Windows certificate. Homebrew and `cargo install` avoid most of it.
2. ~~**Foreign process cwd on Windows.**~~ Answered by spike T0 on 2026-11-26: partly available (28/30 same-user processes); see the "Windows foreign cwd" row of the log.
3. **Public identity.** ~~The repository owner and the name used for the service label, schema URL, Homebrew tap and winget id.~~ Owner, label, schema URL and tap decided on 2026-12-07 (log row "Public identity"). Still open: the crates.io package name (the name `porter` belongs to another crate; release 1 installs with `cargo install --git`) and the winget id, needed only when those channels are published. The name `MANikishin/porter` is kept, the repository behind it is new: the current one is renamed `porter-private` at publication (12a, row "Where the new history lives"; T17d, 2026-12-07).
4. ~~**Graceful stop on Windows.**~~ Answered by T12 on 2026-11-30 from the windows_console spike; see the "Windows graceful stop" row of the log. Was: `CTRL_BREAK` reaches a service only if it shares the daemon's console. A daemon started by Task Scheduler without a console terminates the service's Job Object after 5 s, with no graceful shutdown. Options: give the daemon a console, or give each service its own hidden console. T12 decides this together with the Task Scheduler setup (T9, 2026-11-27). Also for T12: without `CREATE_NO_WINDOW`, a daemon with no console opens a visible console window for every console child. And if the logon task's job kills its processes on close, services die with the daemon; the task settings must not do that (T9 review).
5. **Restart of a crashed daemon on Windows.** Task Scheduler does not restart a task whose process exits non-zero (log row "Windows restart"), so a crashed daemon stays down until the next logon. Options: a small watchdog in `porter daemon run` itself, a second trigger (on an event), or a Windows service instead of a task (needs elevation to install). Opened by the T12 review (2026-12-01).
6. **The e2e depends on the machine's font and listeners.** `column.spec.ts` clicks the centre of the expanded description, which lands on a line boundary when the font wraps it into 4 lines (DejaVu Sans); there Chromium keeps the drag selection and the panel takes the click for a selection. A user clicking exactly between two lines right after selecting text sees the same. Options once the spec and panel may change (T14+): click at a fixed point of the first line in the spec, bundle the Inter font with the panel, or collapse the selection on a single click outside it in `DescCell`. Also: the filter test assumes a listener outside the registry. Opened by T13 (2026-12-01). T15 step 3 took the first option: the spec clicks descriptions at a fixed point of their first line, since the CPU/RAM cells made the long description wrap into 5 lines with Inter; bundling Inter and collapsing the selection in `DescCell` stay open.

## 16. Left to the builder

- Crate choices inside the constraints above: HTTP/SSE server, YAML editing that preserves comments, file watching, lock, asset embedding.
- Exact JSON of new API fields, as long as the v0.1 fields stay unchanged.
- Order of work, as long as the acceptance in section 11 is the gate.
