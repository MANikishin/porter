# `porter daemon run`: the daemon in the foreground

**Block:** 02 Daemon · **Status:** done · **Spec:** [2026-11-26-porter-v2-design.md](../../superpowers/specs/2026-11-26-porter-v2-design.md), §7 · **Updated:** 2026-11-30

Runs the daemon in the terminal (or under launchd, systemd, a test) until it is stopped: the panel opens at `http://127.0.0.1:7720`, and the registry, ports and services are watched every 2 seconds.

---

## 1. Purpose

The panel and the live commands need something that keeps looking at ports and services and keeps the services Porter started. Without it there is only the registry file and `porter check` / `porter list`. The OS service manager will start this same command at login (T12); until then it is started by hand.

## 2. How to use it

| Step | Action | Result |
|---|---|---|
| 1 | `porter daemon run` | It listens on `127.0.0.1:7720`; it prints one "porter <version> started on 127.0.0.1:7720" line, and every message also goes to `~/.porter/daemon.log` |
| 2 | Open `http://127.0.0.1:7720` | The panel; without a built panel, a JSON 404 "the panel is not built" |
| 3 | Ctrl+C, or SIGTERM from a service manager, at any moment from the time its port accepts connections | It exits with code 0. Services it started keep running; the next daemon adopts them from `state.json` |

Another port or folder: `PORTER_PORT=7726 porter daemon run`, `PORTER_HOME=/srv/demo-home porter daemon run`.

**Its messages.** Everything the daemon says goes to stderr and to `daemon.log`, from the moment it knows its home folder: an invalid `PORTER_HOME` or `PORTER_PORT` is reported on stderr only, since there is no `daemon.log` to write to yet.

**No registry yet.** The daemon still starts and serves the panel; the snapshot says `registry.ok: false` with the message below. It does not exit and is not restarted in a loop; once the file appears it is read on the next tick.

**Port taken.** It exits at once with code 4 and the holder named (also when the system refuses the port: on Windows an excluded port range or another process's exclusive bind); it does not wait or retry. Code 4 tells a service manager that a restart cannot help ([daemon-install.md](daemon-install.md), "Restarts").

## 3. Rules

| # | Rule | Held by |
|---|---|---|
| 1 | A taken port → exit code 4 within seconds, "port N is held by <name> (PID <pid>)…" on stderr, no retry | `crates/porter/tests/daemon.rs`, `daemon_refuses_taken_port_with_holder` |
| 2 | No registry → it keeps serving, `GET /api/snapshot` has `registry.ok: false` and the hint; SIGTERM ends it with code 0 and frees the port | `crates/porter/tests/daemon.rs`, `daemon_run_without_registry_serves_error_snapshot` |
| 3 | A registry edit that does not parse → the last valid registry stays in use, the error has its line | `crates/porter/tests/daemon.rs`, `invalid_edit_keeps_last_valid_and_reports_line` |
| 4 | A service it started that crashes is shown before the next 2-second tick | `crates/porter/tests/daemon.rs`, `child_exit_reported_without_waiting_tick` |
| 5 | A service started by one daemon outlives it, and the next one says "re-adopted <key>" and can stop it | `crates/porter/tests/daemon.rs`, `daemon_run_says_which_services_it_re_adopted` |
| 6 | A Docker container's log: the panel's tail ends even when the container never pauses, takes up to 5000 lines, and the live view sends the last 500 lines whole, then new lines: none lost and none twice, also for lines printed between the tail and the follow, for lines stamped with the same time as the tail's last one, after an empty tail, and when the tail's 5 s deadline cut the backlog short (POR-35); a line over 16 KB shows without the engine's timestamps, from a TTY container too. Limits: a client whose line channel is full loses a batch (by design); if the engine host's clock steps back while the log opens, lines stamped before the tail's oldest one are hidden until the follow is past the tail; a log open past 2038 re-reads the last lines instead of using `since`, so lines printed between the two requests beyond those can be lost | `crates/porter/tests/daemon.rs`, `docker_log_tail_ends_for_a_chatty_container`, `docker_log_tail_up_to_5000_lines`, `docker_log_stream_has_no_duplicate_lines`, `docker_log_tail_gives_up_on_a_silent_engine`, `docker_log_lines_printed_between_tail_and_follow_arrive_once`, `docker_log_lines_stamped_like_the_last_tail_line_arrive_once`, `docker_log_lines_printed_after_an_empty_tail_arrive`, `docker_log_backlog_cut_by_the_tail_deadline_comes_through_the_follow`, `docker_follow_log_alone_has_no_gap_either`; against a real engine `crates/porter/tests/docker.rs`, `live_log_follow_after_a_tail_loses_and_repeats_nothing`, `live_long_lines_lose_every_timestamp`; the overlap check and the line splitter in the unit tests of `crates/porter/src/daemon/docker.rs` |
| 7 | A running Docker is shown as up in the first snapshot | `crates/porter/tests/daemon.rs`, `first_tick_knows_the_containers` |
| 8 | `GET /api/snapshot` has the newest time even when nothing changed | `crates/porter/tests/api.rs`, `snapshot_at_advances_on_an_idle_tick` |
| 9 | CPU, memory and Docker stats are collected only while a panel is open | `crates/porter/tests/daemon.rs`, `metrics_only_while_ui_connected`, `docker_stats_and_logs_only_while_ui_connected` |
| 10 | A service starts in its folder in the plain form: `cwd: .` is the project folder itself, and on Windows never `\\?\C:\…` | `crates/porter/tests/daemon.rs`, `start_runs_in_the_project_folder_and_stop_frees_the_port`; `crates/porter/src/daemon/tick.rs`, `launch_cwd_has_no_dot_components`, `launch_cwd_is_never_verbatim_on_windows` |
| 11 | SIGTERM sent the moment the port first accepts a connection, before the panel is served, still ends it with code 0: the handlers are installed before the port is bound (unix) | `crates/porter/tests/daemon.rs`, `daemon_handles_sigterm_as_soon_as_its_port_accepts` |
| 12 | Every message also goes to `daemon.log` as `2026-11-30T12:00:00Z <message>`, with start and stop lines; at 5 MB it rotates to `daemon.log.1`…`.3` | `crates/porter/tests/daemon.rs`, `daemon_writes_its_messages_to_daemon_log` |
| 13 | "started on 127.0.0.1:<port>" is in `daemon.log` as soon as the port is bound, before anything answers, and each line is one write: a daemon killed right after its first answer has logged its start in full | `crates/porter/tests/daemon.rs`, `daemon_logs_its_start_before_it_answers` |
| 14 | A port the system refuses (`PermissionDenied`) is exit 4 like a held one; any other bind error is exit 1 | `crates/porter/src/daemon/run.rs`, `a_port_held_or_refused_is_exit_4` |
| 15 | Every message of the daemon goes through one writer to stderr and `daemon.log`; every process it starts for itself has no console window on Windows | `crates/porter/tests/daemon_sources.rs`, `every_daemon_message_goes_through_the_log`, `every_daemon_spawn_goes_through_the_quiet_helper` |
| 16 | `start` and `stop` see the registry file as it is now: a service added a moment ago starts before the next tick, one removed a moment ago is refused, and an invalid edit in between leaves the last valid registry in use (POR-31) | `crates/porter/tests/daemon.rs`, `start_and_stop_see_a_service_added_a_moment_ago` |
| 17 | Opening a log, `start` or `stop` does not wait for a tick: a tick held for seconds by a health check that never answers leaves a log tail answering at once | `crates/porter/tests/daemon.rs`, `a_lookup_does_not_wait_for_a_slow_tick` |
| 18 | `stop` of a re-adopted service answers only once its port is free, as for a service this daemon started: a child that closes the port gracefully a moment after its wrapper died gets that moment (up to the 5 s grace), not a forced kill. The port is the one the service was started on, saved in `state.json`, so a registry that is invalid when the daemon starts does not lose it; a file written before POR-36 takes the registry's, read before re-adoption; with neither the service is still re-adopted and can be stopped, without waiting for its port (POR-36). The tests time the stop on every OS (at least the child's 1.5 s; a free port afterwards proves nothing, since a forced stop frees it too) and, on unix, read the child's own line that it closed gracefully; whether a Ctrl+Break reaches a grandchild on Windows is printed as a MEASURED line, not yet read from a Windows run | `crates/porter/tests/daemon.rs`, `readopted_service_is_stopped_once_its_port_is_free`, `readopted_service_from_an_older_state_is_stopped_once_its_port_is_free`, `readopted_service_on_an_invalid_registry_is_stopped_once_its_port_is_free`; `crates/porter/tests/supervisor.rs`, `readopted_service_keeps_its_saved_port_without_a_registry`, `readopted_service_from_an_older_state_takes_the_registry_port`, `readopted_service_without_any_port_is_still_ours`; `crates/porter/src/daemon/state.rs`, `a_bad_port_loses_only_the_port`, `an_unknown_key_in_an_entry_is_ignored` |

## 4. Messages and what to do about them

| Message | Means | What to do |
|---|---|---|
| "porter 2.1.0 started on 127.0.0.1:7720", later "SIGTERM received: stopping" (or SIGINT, Ctrl+C, Ctrl+Break) and "stopped; services it started keep running" (also in `daemon.log`) | The daemon started, and later stopped | — |
| "left the console window it was started with; it runs in the background" (Windows) | The daemon was started with a console of its own (a logon task, or a double-click) and closed it | — |
| "panic: …" in `daemon.log` | A bug crashed the daemon; the service manager restarts it | Open an issue with that line |
| "port 7720 is held by node (PID 4242): stop it or set PORTER_PORT" | Something else, often a v0.1 daemon or a second copy, listens on the port | Stop that process, or run on another port with `PORTER_PORT` |
| "port 7720 is held by a process this user cannot see: …" | The holder belongs to another user (macOS hides it) | Find it with `sudo lsof -iTCP:7720 -sTCP:LISTEN`, or use `PORTER_PORT` |
| "no registry — run \`porter adopt <path>\` or \`porter migrate <v1-file>\`" (in the panel) | There is no registry file where the daemon looks | Create one with one of the two commands; the daemon picks it up by itself |
| "re-adopted demo/web" | A service an earlier daemon started still runs, with the same PID and start time: this daemon owns it again and can stop it | Nothing |
| "cannot run the login shell: …; services start with the daemon's own environment" | The login shell could not be read for `PATH` and the rest | Check `SHELL`; services that need tools from your profile may not find them |
| "PORTER_PORT=\"80\" is not a port number from 1024 to 65535" | A bad override | Fix or unset `PORTER_PORT` |

## 5. How it is built

- **Code:** `crates/porter/src/daemon/run.rs` (the command), `crates/porter/src/daemon/tick.rs` (the tick and the actions), `crates/porter/src/daemon/api.rs` (HTTP), `crates/porter/src/daemon/watch.rs` (the registry watch), `crates/porter/src/cli/mod.rs` (the `daemon run` argument, in T4's argument parser since the merge with main, 2026-11-27: `porter daemon` alone, `porter daemon stop` or any option is an argument error).
- **API:** the routes in `docs/architecture/c3-components.md`, "HTTP API (v2)".
- **Data:** reads the registry and `state.json`, writes `state.json` and the services' logs under `logs/`; never writes the registry except for an edit from the panel ([panel-edits.md](panel-edits.md)).
- **Place in C4:** "Daemon tick (v2)" and "HTTP API (v2)" in `docs/architecture/c3-components.md`.

## 6. Relations and boundaries

- **Depends on:** the registry parser and rules ([check.md](../01-registry/check.md)).
- **Feeds:** the panel, and the live commands ([live-commands.md](live-commands.md)).
- **Out of scope:** starting at login and restarting after a crash ([daemon-install.md](daemon-install.md)).

## Key decisions log

| Decision | Choice |
|---|---|
| Port taken | Exit 1 at once with the holder, no internal retry; the service manager owns back-off (Review Focus 3, 2026-11-27) |
| Port taken, exit code | Exit 4 instead of 1, so a service manager can tell it from a crash; replaces the code of the row above (T12, coordinator, 2026-11-30) |
| Daemon log | Every message also in `daemon.log`, timestamped, rotated 5 MB × 3 (T12, coordinator, 2026-11-30) |
| No registry | Serve an error snapshot and keep running instead of exiting with code 2, so the panel can say what to do (Review Focus 2, 2026-11-27) |
| On stop | Own services keep running and are adopted by the next daemon; stopping the daemon is not stopping the work (2026-11-27) |
| Runtime threads | Two workers instead of one per core: same idle CPU, 14 → 4 threads (T11 review, 2026-11-27) |
| Signals before the port | The handlers are installed before the bind, not just before waiting: a SIGTERM in the gap killed the daemon by the signal instead of a clean exit (full matrix #105, 2026-11-27) |
| Docker log tail → follow | The tail asks for timestamps and the follow starts `since` the second of the tail's newest line, dropping each line the tail sent (same timestamp and text) and anything older than the tail; replaces "follow with `tail=0`", which lost the lines printed between the two requests and, after the tail's deadline, the newest backlog (author, 2026-12-02, POR-35) |
| Re-adopted port | Saved in `state.json`, the registry's only for an older file, port 0 with neither; the full row is in the spec's log, "Re-adopted port" (POR-36, 2026-12-05) |

## Open questions

- Where the daemon's messages go under a service manager was answered in T12: `daemon.log`.

## History

| Date | Change |
|---|---|
| 2026-11-27 | First version (T11) |
| 2026-11-27 | Review fixes: Docker log tail and stream, the snapshot's time, "re-adopted" lines, Docker known at start |
| 2026-11-27 | Windows fixes (full matrix #94): plain service folders; the daemon tests stop their services even when an assertion fails (`StopOnDrop`), and their helper accepts connections so a leftover is never taken for a free port (`helper_keeps_answering_probes`) |
| 2026-11-27 | Signal handlers installed before the port is bound (full matrix #105: a SIGTERM right after start ended the daemon by the signal) |
| 2026-11-30 | T12: exit code 4 for a taken port; every message also in `daemon.log`, rotated |
| 2026-11-30 | The start line is logged when the port is bound, each line in one write (full matrix on Windows: a hard-killed daemon had answered without logging its start) |
| 2026-11-30 | Windows: a daemon that is the only process on its console leaves it; services get windowless consoles and a graceful `CTRL_BREAK` (spec log row "Windows graceful stop") |
| 2026-12-01 | T12 review: every message through `daemon::log`, every own command through `daemon::spawn`, a refused port is exit 4 |
| 2026-12-01 | Checked at the T13 review: `crates/porter/tests/api.rs` — `percent_url_is_400` checks a broken escape and a non-UTF-8 byte each on its own; nothing described here changed |
| 2026-12-02 | POR-34: row 6 says what the stream guarantees (the last 500 lines whole, none twice), and the missed-lines gap is an open question |
| 2026-12-03 | POR-31: `start` and `stop` poll the registry watch before the lookup (`Daemon::find()` in `crates/porter/src/daemon/tick.rs`); rule 16 |
| 2026-12-03 | POR-31 review: the registry watch has its own lock, so a lookup never waits behind a tick; rule 17 |
| 2026-12-03 | POR-35: the live Docker log loses no line between the tail and the follow; the open question is closed |
| 2026-12-03 | POR-35 review: row 6 names its limits and the long-line case; `follow_log` of a Docker service has no gap either |
| 2026-12-03 | T14 idle budget: on macOS the tick probes registry ports without a visible owner in one batch (non-blocking connects, one `poll`, no thread per connect) and discovery's full re-check runs every 10 ticks; measured within budget (spec log row "Idle budget — measured", `docs/release-notes/v2.0.0.md`) |
| 2026-12-04 | Re-checked at T15 step 2: `crates/porter/src/daemon/tick.rs` changed only in a test helper (the snapshot gained `blockSize` and each project's `blocks`, `docs/architecture/c4-code.md`); the daemon's behaviour is unchanged |
| 2026-12-04 | Re-checked at the T15 review: `crates/porter/src/daemon/tick.rs` releases an activity from the panel through the CLI's check (refused while a port listens, [panel-edits.md](panel-edits.md)); the daemon's run is unchanged |
| 2026-12-05 | POR-36: a re-adopted service keeps its port (`state.json`, then the registry read before `Daemon::adopt()` adopts); rule 18 |
| 2026-12-05 | POR-36 review: rule 18 is held by the stop's duration on every OS, a test with the registry broken at the restart, and a MEASURED line for Ctrl+Break on Windows; `state.json` reads a bad port as absent |
| 2026-12-07 | Checked at T17b: `cli/mod.rs` gained `--keep-env` for `porter daemon install` only; `daemon run` is parsed as before and refuses the flag |
| 2026-12-09 | Checked at POR-48: `strings.rs` gained module `help` (each command's help; the usage is built from it), `cli/mod.rs` gained `help_request()` and `Command::Help` names a command; an argument error of this command now prints this command's help instead of the list of every command ([command-help.md](../03-agent/command-help.md)). `daemon run` shares the help of `daemon`, which names exit code 4; the command is unchanged |
| 2026-12-09 | Checked at the POR-48 review: `cli/mod.rs` now takes long options from `VALUE_OPTIONS` and `FLAG_OPTIONS` (`--lines` joined the first, `-n` stays its short form) and treats a bundle such as `-fh` as help again; `daemon run` parses as before |
| 2026-12-09 | Checked at POR-47: `porter service` ([service.md](service.md)) added `service()` to `cli/local.rs`, its parsing (sharing `service_spec()` with `add`) to `cli/mod.rs`, its messages and help to `strings.rs`, `add_service_to_project()` to `registry/doc.rs`; `daemon run` is unchanged |
| 2026-12-09 | Checked at the POR-47 review: `strings.rs` gained the messages of an old log, a taken port and a bad `--id`, `--outside-block` rows in the help of `add` and `service`; `cli/mod.rs` parses `--outside-block` and checks `--id`; `cli/local.rs` masks secrets in adopt's hint; `registry/doc.rs` refuses replacing an entry whose anchor other entries use; `registry/book.rs`'s `add_service()` takes `id_has_log`; this command is unchanged |
