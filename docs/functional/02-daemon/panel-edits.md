# Registry edits from the panel

**Block:** 02 Daemon · **Status:** done (API; the panel's screen: T15, [panel.md](panel.md)) · **Spec:** [2026-11-26-porter-v2-design.md](../../superpowers/specs/2026-11-26-porter-v2-design.md), §7.8 · **Updated:** 2026-11-27

The panel can rename a service, move it to another port, open or release an activity, and delete a service or a project. Commands, folders and environment stay in the file.

---

## 1. Purpose

Small changes that a person makes while looking at the panel should not need an editor. Each one goes through the same locked writer as the CLI, so comments and formatting of the file are kept and a change that breaks a rule is not written.

## 2. How to use it

Every edit is `POST /api/edit/<op>` with `X-Porter: 1`, no body, and its parameters in the query:

| Operation | Parameters | Changes |
|---|---|---|
| `service` | `key`, and `title` and/or `port` | A service's title or port |
| `delete-service` | `key` | Removes the service |
| `delete-project` | `project` | Removes the project |
| `activity` | `project`, `id`, `title` | Opens an activity, `opened` = today (local date) |
| `release` | `project`, `activity` | Moves the activity to the archive, `released` = today; refused while any of its ports is listening, whoever holds it, as `porter release` is |

The answer is `{ "ok": true }`, or `{ "ok": false, "error": … }` when the writer refused (unknown service, a rule broken, the file locked). The panel sees the change at once: the daemon reads the file again and publishes the snapshot before it answers, so both the event stream and `GET /api/snapshot` already show it.

## 3. Rules

| # | Rule | Held by |
|---|---|---|
| 1 | Any parameter outside the operation's list — `cmd`, `cwd`, `env`, `kind`… — is 400 and nothing is written | `crates/porter/tests/api.rs`, `edit_rejects_cmd_cwd_env` |
| 2 | A missing required parameter, a repeated one, a `service` edit with neither title nor port, a port that is not 1–65535: 400; an unknown operation: 404 | `crates/porter/tests/api.rs`, `edit_routes_take_only_their_parameters` |
| 3 | An edit reaches the file and the next snapshot; a refused one leaves the file byte for byte | `crates/porter/tests/daemon.rs`, `panel_edits_go_through_the_writer` |
| 4 | `release` is refused while a port of the activity listens, with the CLI's message, and the file stays as it was; once the port is free it releases | `crates/porter/tests/daemon.rs`, `panel_release_refuses_while_a_port_listens` |

## 4. Messages and what to do about them

| Message | Means | What to do |
|---|---|---|
| "the panel edits only titles, ports and activities: commands, folders and environment are changed in the registry file" | The request named something the panel may not change | Edit the file, or ask an agent to use the CLI |
| "parameter key is needed" (or another name) | A required parameter is missing or empty | Send it |
| "nothing to change: give a title or a port" | A `service` edit without either | Send `title` or `port` |
| "port must be a number from 1 to 65535" | `port` is not a number | Send a number |
| "port(s) … of the activity are listening right now; stop them first, then release" | A port of the activity is in use, so releasing it would leave a running service outside Porter | Stop the activity's services (`porter stop`, or the panel), then release |
| The writer's messages ("the registry is locked…", "N errors…", "no service …") | The writer refused the change; the file is unchanged | See [writes.md](../01-registry/writes.md) |

## 5. How it is built

- **Code:** the parameter lists are the `EDITS` table in `crates/porter/src/daemon/api.rs`; `apply_edit` in `crates/porter/src/daemon/tick.rs` calls `writer::edit` with one typed operation of `RegistryDoc` (`release` through `booking::release`, the CLI's, with its listening check); the date comes from `crates/porter/src/clock.rs` (`today()`, the local date through jiff, as the CLI commands write it).
- **Data:** the registry file, through its lock.
- **Place in C4:** "HTTP API (v2)" in `docs/architecture/c3-components.md`.

## 6. Relations and boundaries

- **Depends on:** the writer ([writes.md](../01-registry/writes.md)).
- **The panel's screen** for these edits is the edit sheet ([panel.md](panel.md), T15).
- **Out of scope:** editing `cmd`, `cwd`, `env` or `health` (file or CLI only, spec §7.8).

## Key decisions log

| Decision | Choice |
|---|---|
| Request shape | Query parameters with no body, like the v0.1 routes; one allow-list per operation, checked before the writer (2026-11-27) |
| Dates | The local date of the daemon's machine, as the CLI writes it (2026-11-27); through jiff, shared with the CLI, instead of own `localtime_r`/`GetLocalTime` code (T11 review, 2026-11-27) |

## Open questions

- none

## History

| Date | Change |
|---|---|
| 2026-11-27 | First version (T11) |
| 2026-11-27 | T11 review: the date through jiff; `GET /api/snapshot` right after an edit has the edit and the newest time |
| 2026-11-27 | Checked at the T11 Windows fixes: `crates/porter/src/daemon/tick.rs` and `crates/porter/tests/daemon.rs` changed service folders and test teardown, not the edits |
| 2026-11-27 | Checked at the signal fix (full matrix #105): `crates/porter/tests/daemon.rs` gained a SIGTERM test of `porter daemon run`, not an edit test |
| 2026-11-30 | Checked at T12: `crates/porter/tests/daemon.rs` gained the daemon.log test and expects exit code 4 for a taken port; the edits are unchanged |
| 2026-11-30 | Checked after the start-line fix: `crates/porter/tests/daemon.rs` gained a start-line test, not an edit test |
| 2026-11-30 | Checked at the Windows console change: `crates/porter/tests/daemon.rs` gained two Windows stop tests, not edit tests |
| 2026-12-01 | Checked at the T12 review: `crates/porter/src/daemon/api.rs` and `crates/porter/src/daemon/tick.rs` now report failures through `daemon::log`; `crates/porter/tests/daemon.rs` gained a Windows console test; the edits are unchanged |
| 2026-12-01 | Checked at the Windows console fix: `crates/porter/tests/daemon.rs` gained Windows Ctrl+Break tests and a measurement; the edits are unchanged |
| 2026-12-01 | Checked at the T13 review: `crates/porter/tests/api.rs` — `percent_url_is_400` checks a broken escape and a non-UTF-8 byte each on its own, not an edit test; the edits are unchanged |
| 2026-12-02 | Checked at POR-34: `crates/porter/tests/daemon.rs` reads event streams through `EventStream`, not an edit test; the edits are unchanged |
| 2026-12-02 | Checked at the POR-34 review: `crates/porter/tests/daemon.rs` changed the Docker log test and the stream reader, not an edit test; the edits are unchanged |
| 2026-12-03 | Checked at POR-31: `crates/porter/src/daemon/tick.rs` polls the registry watch in `find()` (start, stop, logs); `edit` still writes through `writer::edit` and runs a tick after it; `crates/porter/tests/daemon.rs` gained a start/stop test, not an edit test |
| 2026-12-03 | Checked at the POR-31 review: the registry watch moved out of the tick's state into its own lock in `crates/porter/src/daemon/tick.rs`; `edit` still writes through `writer::edit` and its tick polls the watch; `crates/porter/tests/daemon.rs` gained a lookup test, not an edit test |
| 2026-12-03 | Checked at POR-35: `crates/porter/src/daemon/api.rs` and `crates/porter/src/daemon/tick.rs` open a Docker log through `open_log()`, and `crates/porter/tests/daemon.rs` gained Docker log tests, not edit tests; the edits are unchanged |
| 2026-12-03 | Checked at the POR-35 review: `crates/porter/src/daemon/tick.rs` routes a Docker `follow_log()` through `open_log()`, and `crates/porter/tests/daemon.rs` gained a Docker log test; the edits are unchanged |
| 2026-12-03 | Re-checked at T14: `crates/porter/src/daemon/tick.rs` passes the batched probe to reconcile; the edits are unchanged |
| 2026-12-04 | Re-checked at T15 step 2: `crates/porter/src/daemon/tick.rs` changed only in a test helper; the edits are unchanged |
| 2026-12-04 | The panel's edit sheet uses these five operations (T15 step 6); the API is unchanged |
| 2026-12-04 | `release` refuses while a port of the activity listens, like `porter release` (T15 review) |
| 2026-12-05 | Checked at POR-36: `crates/porter/src/daemon/tick.rs` polls the registry watch in `Daemon::adopt()` before re-adoption, and `crates/porter/tests/daemon.rs` gained re-adoption stop tests, not edit tests; the edits are unchanged |
| 2026-12-05 | Checked at the POR-36 review: `crates/porter/tests/daemon.rs` gained a re-adoption test that breaks and restores the registry file directly, not through an edit, and the `GrandchildOnDrop` guard; the edits are unchanged |
