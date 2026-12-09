# `porter status`, `start`, `stop`, `logs`: the daemon from the command line

**Block:** 02 Daemon · **Status:** done · **Spec:** [2026-11-26-porter-v2-design.md](../../superpowers/specs/2026-11-26-porter-v2-design.md), §4, §6 · **Updated:** 2026-12-07

What the panel shows and does, from a terminal or an agent: which services run, start and stop one, read or follow its log. These commands ask the running daemon; they never do the work themselves.

---

## 1. Purpose

An agent or a person in a terminal needs the live picture and the start/stop buttons without opening a browser. One path per action (spec §4): starting a service, holding it and reading its log is the daemon's job, so the CLI asks the daemon and has no fallback of its own; without the daemon it says so and stops.

## 2. How to use it

| Step | Action | Result |
|---|---|---|
| 1 | `porter status` | One row per service: key, port, status, and the PID, holder or problem when there is one. Registry errors come first |
| 2 | `porter status --json` | The daemon's snapshot as JSON, the same the panel receives |
| 3 | `porter start demo/web` | "started demo/web"; exit 0 |
| 4 | `porter logs demo/web -n 50` | The last 50 lines of its log (default 200, at most 5000) |
| 5 | `porter logs demo/web -f` | The last lines, then every new line as it is written, until Ctrl+C |
| 6 | `porter stop demo/web` | "stopped demo/web" once its port is free; exit 0 |

`--json` on `start`/`stop` prints the daemon's answer (`{ "ok": true }` or `{ "ok": false, "error": … }`), on `logs` `{ "lines": [...] }` (one such object per batch with `-f`).

**No daemon.** Every one of these prints "daemon is not running — run `porter daemon install`" and exits 3, and does nothing else: nothing is started, written or opened.

## 3. Rules

| # | Rule | Held by |
|---|---|---|
| 1 | Without a daemon: exit 3, the hint on stderr, nothing on stdout, within seconds; no file written, no port opened | `crates/porter/tests/live.rs`, `live_commands_exit_3_without_daemon_and_do_nothing` |
| 2 | `status` lists the registry's services with their state; `--json` is the snapshot | `crates/porter/tests/live.rs`, `status_start_logs_stop_through_the_daemon` |
| 3 | `start` and `stop` go through the daemon; a refusal is exit 1 with the daemon's reason; `stop` succeeds only once the port is free | the same test |
| 4 | `logs` of a key outside the registry: exit 1 "no service <key>" at once, with or without `-f` | the same test |
| 5 | `logs -f` shows the backlog cut to `-n`, then new lines in order, none twice | `crates/porter/tests/live.rs`, `logs_follow_streams_new_lines` |
| 6 | The status table keeps its columns aligned whatever the key lengths | `crates/porter/src/cli/remote.rs`, `status_rows_keep_their_columns` |

## 4. Messages and what to do about them

| Message | Means | What to do |
|---|---|---|
| "daemon is not running — run \`porter daemon install\`" (exit 3) | Nothing answers on 127.0.0.1:7720 (or `PORTER_PORT`) | `porter daemon install`, or `porter daemon run` in a terminal |
| "no service demo/nope" (exit 1) | The key is not in the registry; the daemon rereads the file before it looks the key up, so a service added a moment ago is found | Check `porter list`; keys are `<project>/<service>` |
| "already running", "port 7722 is taken: …" and the daemon's other refusals (exit 1) | The daemon refused the action | See [daemon-run.md](daemon-run.md) and `docs/architecture/c4-code.md`, "Daemon actions" |
| "the daemon gave an answer porter cannot read: …" (exit 1) | Something else answers on the daemon's port | Find it: `porter daemon run` names the holder of a taken port |
| "the daemon ended the log stream" (exit 1) | The daemon stopped while `logs -f` was following | Start it again |
| "note: the daemon is installed under its old label <old>; \`porter daemon install\` moves it to <label>" (stderr of `status`, also after "daemon is not running"; not with `--json`, not on Windows) | Porter's daemon is still registered under an older label ([daemon-install.md](daemon-install.md), "A label change") | `porter daemon install` |
| "registry: … (line N)" at the top of `status` | The registry has errors; the daemon works from the last valid one | `porter check` |

## 5. How it is built

- **Code:** `crates/porter/src/cli/remote.rs` (a small HTTP/1.1 client over `std::net`, one request per connection, with a chunked decoder for the event stream); parsing in `crates/porter/src/cli/mod.rs`; texts in `crates/porter/src/strings.rs`, module `live`.
- **API:** `GET /api/snapshot`, `POST /api/start` and `/api/stop`, `GET /api/logs`, `GET /api/events?log=` — the panel's routes with the panel's guards (`Host`, `X-Porter: 1`, no body): `docs/architecture/c3-components.md`, "HTTP API (v2)".
- **Data:** reads nothing on disk; the daemon's port comes from `PORTER_PORT` (`crates/porter/src/paths.rs`).
- **Place in C4:** `docs/architecture/c3-components.md`, the `cli/remote.rs` row.

## 6. Relations and boundaries

- **Depends on:** the running daemon ([daemon-run.md](daemon-run.md)).
- **Out of scope:** stopping a process outside the registry (the panel's confirmed foreign stop); the registry commands, which never need the daemon ([01 Registry](../01-registry/README.md)).

## Key decisions log

| Decision | Choice |
|---|---|
| Transport | The panel's own HTTP API and guards, through a std-only client; no second API for the CLI (T12, 2026-11-30) |
| Unknown key in `logs` | Checked against the snapshot first: the daemon would answer an empty log and a stream that never ends (T12, 2026-11-30) |
| `logs -f` default backlog | The same 200 lines as `logs`, cut from the stream's first batch (T12, 2026-11-30) |

## Open questions

- none

## History

| Date | Change |
|---|---|
| 2026-11-30 | First version (T12) |
| 2026-11-30 | Checked at the Windows console change: `strings.rs` gained a daemon line, no live command text changed |
| 2026-12-01 | Checked at the T12 review: `strings.rs` gained daemon failure lines and the task's name in the install message; no live command text changed |
| 2026-12-01 | Checked at the Windows console fix: `strings.rs` gained the daemon's stop-signal line; no live command text changed |
| 2026-12-01 | Checked at the POR-30 review: `strings.rs` gained the writer's `lock_unusable` message (module `registry`); nothing of this feature changed |
| 2026-12-03 | POR-31: `start` and `stop` reread the registry before the lookup; `start` right after `porter add` works at once |
| 2026-12-07 | T17c: `status` notes on stderr a daemon left under an older label (`legacy_note()` in `crates/porter/src/cli/service.rs`) |
| 2026-12-07 | T17c review: the old-label note also follows "daemon is not running"; none on Windows (`status_from()` in `crates/porter/src/cli/remote.rs`); `crates/porter/tests/live.rs` runs `porter` with a home of its own, so a machine with an old-label agent does not add the note to the expected "not running" |
| 2026-12-07 | Checked at the T17c re-review: `strings.rs` reworded only `service` messages and `cli/service.rs` changed only install's waits; the `status` note and its test are unchanged |
| 2026-12-07 | Checked at T17b: `cli/service.rs` gained `--keep-env` and the Homebrew path for install, `strings.rs` the `kept_env` message; the `status` note and the live commands are unchanged |
| 2026-12-07 | Checked at the T17b re-review: `cli/service.rs` changed only `--keep-env` of install (`taken_from_entry()`), `strings.rs` gained two install messages; the `status` note and the live commands are unchanged |
| 2026-12-07 | Checked at POR-45: `cli/service.rs` changed only a test of `--keep-env`; the `status` note and the live commands are unchanged |
| 2026-12-09 | Checked at POR-48: `strings.rs` gained module `help` (each command's help; the usage is built from it), `cli/mod.rs` gained `help_request()` and `Command::Help` names a command; an argument error of this command now prints this command's help instead of the list of every command ([command-help.md](../03-agent/command-help.md)). The help of `status`, `start`, `stop` and `logs` names exit code 3; the commands are unchanged |
| 2026-12-09 | Checked at the POR-48 review: `cli/mod.rs` now takes long options from `VALUE_OPTIONS` and `FLAG_OPTIONS` (`--lines` joined the first, `-n` stays its short form) and treats a bundle such as `-fh` as help again; the help of `logs` says `-f` ends with exit 1 when the daemon stops (the message row "the daemon ended the log stream" above); the commands are unchanged |
| 2026-12-09 | Checked at POR-47: `porter service` ([service.md](service.md)) added `service()` to `cli/local.rs`, its parsing (sharing `service_spec()` with `add`) to `cli/mod.rs`, its messages and help to `strings.rs`, `add_service_to_project()` to `registry/doc.rs`; the live commands are unchanged; `porter start` starts what `porter service` describes |
| 2026-12-09 | Checked at the POR-47 review: `strings.rs` gained the messages of an old log, a taken port and a bad `--id`, `--outside-block` rows in the help of `add` and `service`; `cli/mod.rs` parses `--outside-block` and checks `--id`; `cli/local.rs` masks secrets in adopt's hint; `registry/doc.rs` refuses replacing an entry whose anchor other entries use; `registry/book.rs`'s `add_service()` takes `id_has_log`; this command is unchanged |
