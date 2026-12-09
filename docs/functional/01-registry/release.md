# porter release

**Block:** 01 Registry · **Status:** done · **Spec:** [2026-11-26-porter-v2-design.md](../../superpowers/specs/2026-11-26-porter-v2-design.md), §5.2 and §6 · **Updated:** 2026-11-27

Ends a piece of temporary work: its ports become free again, and it is kept in the archive so it can be brought back.

---

## 1. Purpose

Bookings that are never released fill the blocks. Releasing moves the activity into `archive` with the date, keeping its commands and folders, so `porter history` can find it later.

## 2. How to use it

| Step | Action | Result |
|---|---|---|
| 1 | Stop the activity's services | Nothing listens on its ports |
| 2 | `porter release shop stand` | `released shop/stand into the archive (ports 41002, 41003)` |
| 3 | add `--json` | `{ "project", "activity", "ports": [...], "released": "YYYY-MM-DD" }` |

Exit codes: **0** released, **1** refused, **2** no registry.

## 3. Rules

| # | Rule | Held by |
|---|---|---|
| 1 | Refused while any of the activity's ports is listening, whoever holds it (a foreign process, a container, a plain socket) — checked on 127.0.0.1 and ::1, without the daemon | `crates/porter/tests/book.rs` `release_refuses_while_port_listening`; `crates/porter/tests/cli_registry.rs` `release_refuses_a_listening_port` |
| 2 | The whole activity moves, with every service's `cmd` and `cwd` and its unused placeholders; `released` = today | `release_moves_whole_activity_with_cmd_cwd` |
| 3 | Comments of the activity move with it; booking and releasing leaves no other trace | `crates/porter/tests/writer.rs` `book_then_release_changes_only_intended_lines` ([writes.md](writes.md)) |

## 4. Messages and what to do about them

| Message | Means | What to do |
|---|---|---|
| "port(s) 41002 of the activity are listening right now; stop them first, then release" | Something runs on its ports | Stop it (`porter stop`, planned, or by hand), then retry |
| "no open activity \"…\" in project …" | Unknown or already released | `porter list P`, `porter history --project P` |

## 5. How it is built

- **Code:** `release()` in `crates/porter/src/registry/book.rs` (the check), `RegistryDoc::archive_activity()` in `crates/porter/src/registry/doc.rs` (the move), the command in `crates/porter/src/cli/local.rs`. `crates/porter/src/cli/local.rs`, `crates/porter/src/cli/mod.rs` and `crates/porter/src/strings.rs` are shared by every registry command; which part is this feature's is in [check.md](check.md), section 5. The merge with T11 (2026-11-27) changed the shared files for this command only in one place: the local date for `released` now comes from `today()` in `crates/porter/src/clock.rs`, the same jiff call, shared with the daemon's panel edits. The parser also takes `porter daemon run`, and `strings.rs` gained the daemon's modules `api` and `daemon`; neither changes this command. After the merge `daemon` also gained `no_signals()` (the daemon's handlers before its port, 2026-11-27); no message of this command changed. T12 (2026-11-30) added the live commands and `daemon install` / `uninstall` to the parser (with `-n` and `-f`), modules `live` and `service` and the daemon's start, stop, Windows console and failure lines to `strings.rs` (the last in the T12 review, 2026-12-01, with the daemon's "<signal> received: stopping" line); this command is unchanged. In `crates/porter/src/registry/doc.rs`, `archive_activity()` is this feature's, and its golden test in `crates/porter/tests/writer.rs` (`book_then_release_changes_only_intended_lines`) still holds (checked 2026-11-27 at the merge of T4 with T5: release is unchanged).
- **CLI:** `porter release <project> <activity> [--json]`.
- **Data:** moves one activity from `activities` to `archive`. (Checked 2026-11-27 after the T4 review fixes: `release()` and its command are unchanged; the changes in `crates/porter/src/registry/book.rs` and `crates/porter/src/cli/local.rs` concern `book`, `add` and `adopt`.)
- **Place in C4:** `docs/architecture/c4-code.md`, section "v2", "Booking".

## 6. Relations and boundaries

- **Depends on:** [book.md](book.md), [writes.md](writes.md).
- **Feeds:** [history.md](history.md).
- **Out of scope:** stopping services; when to release is `settings.release`, read by the agent skill (spec §9).

## Key decisions log

| Decision | Choice |
|---|---|
| A port still in use | Refuse, whoever holds it; works without the daemon (spec §6) |

## Open questions

- none

## History

| Date | Change |
|---|---|
| 2026-11-27 | First version (T4) |
| 2026-12-01 | Re-checked at POR-30: in `crates/porter/src/cli/local.rs`, `migrate()` writes through `writer::create()` instead of its own create-new write; this command is unchanged |
| 2026-12-01 | Re-checked at the POR-30 review: `crates/porter/src/strings.rs` gained the writer's `lock_unusable` message. When Porter's home folder cannot hold `registry.lock`, this command now names the lock file ("cannot use the lock file …") instead of printing the bare system error; nothing else changed |
| 2026-12-07 | Re-checked at T17c and its two reviews (`strings.rs` gained or reworded only `service` messages each time): `crates/porter/src/strings.rs` gained only `porter daemon install` messages (module `service`); nothing of this feature changed |
| 2026-12-07 | Checked at T17b: `strings.rs` gained only the `service` message `kept_env` and the `--keep-env` line of the usage; nothing of this feature changed |
| 2026-12-07 | Checked at the T17b re-review: `strings.rs` gained only the `service` messages `kept_port_invalid` and `unreadable_env`; nothing of this feature changed |
| 2026-12-09 | Checked at POR-48: `strings.rs` gained module `help` (each command's help; the usage is built from it), `cli/mod.rs` gained `help_request()` and `Command::Help` names a command; an argument error of this command now prints this command's help instead of the list of every command ([command-help.md](../03-agent/command-help.md)). This command's messages and behaviour are unchanged |
| 2026-12-09 | Checked at the POR-48 review: `cli/mod.rs` now takes long options from `VALUE_OPTIONS` and `FLAG_OPTIONS` (`--lines` joined the first, `-n` stays its short form) and treats a bundle such as `-fh` as help again; this command parses and prints as before ([command-help.md](../03-agent/command-help.md)) |
| 2026-12-09 | Checked at POR-47: `porter service` ([service.md](service.md)) added `service()` to `cli/local.rs`, its parsing (sharing `service_spec()` with `add`) to `cli/mod.rs`, its messages and help to `strings.rs`, `add_service_to_project()` to `registry/doc.rs`; `release` and its tests are unchanged |
| 2026-12-09 | Checked at the POR-47 review: `strings.rs` gained the messages of an old log, a taken port and a bad `--id`, `--outside-block` rows in the help of `add` and `service`; `cli/mod.rs` parses `--outside-block` and checks `--id`; `cli/local.rs` masks secrets in adopt's hint; `registry/doc.rs` refuses replacing an entry whose anchor other entries use; `registry/book.rs`'s `add_service()` takes `id_has_log`; this command is unchanged |
