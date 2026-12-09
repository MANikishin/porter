---
name: porter
description: Use before starting any local server — dev server, API, preview, worker, a database in Docker — to take its port from the Porter registry instead of picking one, and to start, stop and release it through the `porter` CLI. Also use when a port is taken or mixed up, at the start and end of a task that ran local servers, and when bringing back a stand from an earlier task.
---

# Porter: ports and dev services

Porter keeps one registry of every port on this machine: projects own blocks of ports, permanent **services** run in them, and temporary work gets an **activity** — a named group of services with booked ports that is released when the work is done. A daemon starts and stops the services and keeps their logs.

Everything below goes through the `porter` CLI. Add `--json` to any command that prints data when you need to read the answer. Any command explains itself with `--help`, as in `porter book --help`: its options and examples.

## 1. Before starting any server

Never pick a port yourself, and never start a server on a tool's default port (3000, 5173, 8000, …) in a new project.

1. Find the project and what it already has:

   ```sh
   porter list <project> --json
   ```

   If the project already has a service for what you need, use that service and its port: `porter start <project>/<service>`.

2. For temporary work — a stand, a preview, a demo, a second copy of a service for this task — book ports for an activity. The activity id is short, lowercase, with dashes, and new within the project (archived ids count too):

   ```sh
   porter book <project> <activity> --ports <n> --title "<title>" --json
   ```

   The answer lists the booked ports. Use only those.

If the project is not in the registry (`porter list <project>` answers `no project "<project>" in the registry`), register its folder first. This also creates the registry on the very first run (exit code 2 and `no registry` mean there is none yet):

```sh
porter adopt <path> --json
```

`adopt` takes the ports the project is listening on right now and gives it a block; for a project that runs nothing yet it books a fresh block.

`adopt` only reserves those ports: it sees the process on each port, not how the project starts it. Its answer lists each new service with the command line it saw (`"listening"`). For each one, write down the command the project is started with (its README, the `scripts` of `package.json`, a `Makefile`), not the process `adopt` saw, which is often `node …/vite` under `npm run dev`:

```sh
porter service <project>/<service> --id <new-id> --cwd <cwd> -- npm run dev
```

- `--id` gives the service a name people recognise (`adopt` names it after the process: `node`, `node-7601`). It works only while Porter has never started the service.
- A container: `--container <container>`; a Compose service: `--compose <file> --service <compose-service>`.
- A server that was not running during `adopt`: `porter service <project>/<service> --port <port> -- npm run dev`, with a free port of the project's block (`porter list <project> --json` shows the blocks).
- To change a command later add `--replace`. It writes the whole description again, so repeat every `--env`, `--health` and `--cwd` you want to keep.
- A port outside the project's blocks needs a reason: `--outside-block "<title>"` (also on `porter add`).
- Pass the port to the tool itself when it does not pick it up from its config (its own `--port` flag, or `PORT=` through `--env`).

## 2. Describe the stand, then start and stop it

Write down how each service of the activity starts, on one of the activity's ports, so that Porter can start it and so that it can be brought back later. For example, for project `shop` and activity `fix-login`:

```sh walk
porter list shop --json
porter book shop fix-login --ports 1 --title "login fix stand" --json
```

```sh walk
porter add shop fix-login web --port <port> -- npm run dev
porter start shop/web
porter status
porter logs shop/web -n 50
```

- Everything after `--` is the command, word by word. Pass the booked port to the tool itself (its own `--port` flag or `PORT=` variable through `--env`), or it will listen on its default.
- Optional: `--cwd <cwd>` (relative to the project folder), `--env KEY=value` (repeat it), `--health /health` (an HTTP path on the service's port that answers when it is ready), `--title "<title>"`.
- A container instead of a command: `porter add <project> <activity> <service> --port <port> --container <container>`; a Compose service: `porter add <project> <activity> <service> --port <port> --compose <file> --service <compose-service>`.
- `porter start` and `porter stop` go through the daemon. A service is ready to start as soon as `porter add` has printed its key.
- Exit code 3 and `daemon is not running — run porter daemon install` mean the daemon is not installed or not running. Tell the user; do not start servers by hand instead.
- `porter status` shows what is running now; `porter logs <project>/<service> -n <n>` shows the last lines of a service's log, `-f` follows it.

## 3. Release

Release is a move of the activity into the project's archive; its ports become free for others, and its services are kept there with their commands. For example, for project `shop` and activity `fix-login`:

```sh walk
porter stop shop/web
porter release shop fix-login
porter history <port>
```

`porter release` refuses while any port of the activity is listening (`port(s) … of the activity are listening right now; stop them first, then release`): stop the activity's services with `porter stop <project>/<service>` first. If `porter stop` answers `the service was not started by porter: stop it as a foreign process`, or a port of the activity is held by something that is not one of its services (`porter status` shows who), do not kill it by hand: tell the user and leave the activity open.

**When to release is the user's setting `settings.release`** in the registry file. No command prints it: find the file with `porter check --json` (its `file` field) and read the `settings:` section. It is one of:

| `settings.release` | What you do |
|---|---|
| `end-of-task` | Release your activities when you finish the task. |
| `next-task` | At the start of the next task in the project: `porter list <project> --json`, look at its open `activities`, and release the ones left over from earlier tasks (stop their services with `porter stop` first; when it refuses, as above, tell the user and leave that activity open). |
| `manual` (also when `settings` or `release` is missing) | Never release on your own. Tell the user which activities you left open. |

## 4. When a port is mixed up

When a port is taken, a stand answers on the wrong port, or you need to know what a port was used for:

```sh
porter history <port> --json
porter history --project <project> --json
porter history --since <date> --json
```

`porter status` shows who is listening now, `porter history` shows what the registry booked on that port before.

**Bringing a stand back.** There is no restore command. Read the archived activity in `porter history --project <project> --json`, then book a new activity (a new id: `porter book <project> <new-activity> --ports <n> --json`) and `porter add` each archived service again with its `cmd`, `cwd` and `env`, on the new ports.

## 5. Never

- **Never hand-edit the registry when the CLI can do it.** Hand edits bypass the write lock and the checks. `porter book`, `porter add`, `porter service`, `porter release` and `porter adopt` change only the lines they touch and keep the user's comments (a comment inside an entry that `porter add` or `porter service` replaces goes with that entry). Reading the file is fine.
- **Never put a secret in `--env`.** Every agent and the panel read the registry. Secrets stay in the project's `.env`, which the tool reads itself.
- Never stop a process or container that you did not start without asking the user. `porter stop` is for services of your own activities, and of the project when the user asked for it. On a `docker` service, `porter stop` stops the matching container whoever started it, so check `porter status` first and ask when it was not you.
- Never move or delete archived activities or `notes`: they are the history.

After any hand edit the user asked for, run `porter check`; it must report 0 errors.

## Install

The skill is one file, `skills/porter/SKILL.md` in the Porter repository. It needs the `porter` binary on the `PATH` and, for `start`, `stop`, `status` and `logs`, the daemon (`porter daemon install`).

**Claude Code.** Copy or link the `skills/porter` folder into `~/.claude/skills/porter` (for every project) or into `.claude/skills/porter` of one project. Claude Code loads the skill when its description matches the task. Then replace any older "ports only from the registry" rule in your `CLAUDE.md` with one line: `Ports and local servers: use the porter skill.`

**Other agents** (Codex, Cursor, Gemini CLI, and any agent that reads `AGENTS.md` or rules files). If the agent supports skills in this format, copy the folder into its skills directory. Otherwise add to its rules file (`AGENTS.md`, `.cursor/rules`, `GEMINI.md`, …) a short rule that points to this file:

> Before starting any local server, read and follow the Porter skill (`SKILL.md` in the folder where you put it): ports come from `porter book`, never from a guess.
