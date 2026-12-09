# porter history

**Block:** 01 Registry · **Status:** done · **Spec:** [2026-11-26-porter-v2-design.md](../../superpowers/specs/2026-11-26-porter-v2-design.md), §5.2 and §6 · **Updated:** 2026-11-27

Answers "what was on this port before, and how was it started" from the archive and the notes of every project.

---

## 1. Purpose

When a port is mixed up, or an old stand has to come back, the archive holds released activities with their commands, and the notes hold v1's history prose.

## 2. How to use it

| Step | Action | Result |
|---|---|---|
| 1 | `porter history 41005` | Archived activities with a service on 41005, and notes naming it, newest first |
| 2 | `porter history --project shop` | Everything archived or noted in `shop` |
| 3 | `porter history --since 2026-11-01` | Released or noted on or after that date |
| 4 | add `--json` | `{ "hits": [ { "project", "date", "kind": "archived", "activity": { "id", "title", "opened", "released", "services": [...] } } \| { …, "kind": "note", "note" } ] }` |

Bringing an activity back: read its services here, then `porter book` a new activity and `porter add` the same commands (spec §5.2; there is no `restore` command).

Exit codes: **0** (also for no hits), **1** bad arguments or a registry that does not parse, **2** no registry.

## 3. Rules

| # | Rule | Held by |
|---|---|---|
| 1 | By port: archived activities of every project with a service on it, newest first; archived services keep `cmd` and `cwd` | `crates/porter/tests/book.rs` `history_finds_by_port_across_projects` |
| 2 | A note names a port alone or inside a range (`41007-41009`, `41007–41009`, `41007—41009`); digits of a date (`2025-03-04`) or next to a dot (`v2.3000`) are not ports | `history_finds_by_port_across_projects`, `history_skips_dates_and_version_numbers` |
| 3 | By project and by date | `history_by_project_and_since` |
| 4 | `--json` shape | `crates/porter/tests/cli_registry.rs` `json_output_for_every_data_command` |

## 4. Messages and what to do about them

| Message | Means | What to do |
|---|---|---|
| "nothing in the archive or the notes matches" | No hit | Try `--project` or `--since` |
| "history takes one of: a port, --project P, --since YYYY-MM-DD" | None or several queries | Give exactly one |
| "\"…\" is not a date; write YYYY-MM-DD" | A bad `--since`, also an impossible one (`2026-02-30`) | Fix the date |

## 5. How it is built

- **Code:** `search()` in `crates/porter/src/registry/history.rs`; the command in `crates/porter/src/cli/local.rs`. `crates/porter/src/cli/local.rs`, `crates/porter/src/cli/mod.rs` and `crates/porter/src/strings.rs` are shared by every registry command; which part is this feature's is in [check.md](check.md), section 5 (checked 2026-11-27 at the merge of T4 with T5: this feature's parts are unchanged). The merge with T11 (2026-11-27) added `porter daemon run` to the parser and the usage, the daemon's modules `api` and `daemon` to `strings.rs`, and moved the registry commands' local date to `crates/porter/src/clock.rs`; this command is unchanged. After the merge `daemon` also gained `no_signals()` (the daemon's handlers before its port, 2026-11-27); no message of this command changed. T12 (2026-11-30) added the live commands and `daemon install` / `uninstall` to the parser (with `-n` and `-f`), modules `live` and `service` and the daemon's start, stop, Windows console and failure lines to `strings.rs` (the last in the T12 review, 2026-12-01, with the daemon's "<signal> received: stopping" line); this command is unchanged.
- **CLI:** `porter history (<port> | --project P | --since YYYY-MM-DD) [--json]`.
- **Data:** reads `archive` and `notes` only.
- **Place in C4:** `docs/architecture/c3-components.md`, section "v2".

## 6. Relations and boundaries

- **Depends on:** [release.md](release.md) (fills the archive); `porter migrate` (planned) fills the notes.
- **Out of scope:** open activities (`porter list`).

## Key decisions log

| Decision | Choice |
|---|---|
| Order | Newest first by `released` (archive) or `date` (notes) |
| Ports in notes | Single numbers and ranges, as v1 prose writes them |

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
| 2026-12-09 | Checked at POR-47: `porter service` ([service.md](service.md)) added `service()` to `cli/local.rs`, its parsing (sharing `service_spec()` with `add`) to `cli/mod.rs`, its messages and help to `strings.rs`, `add_service_to_project()` to `registry/doc.rs`; `history` is unchanged |
| 2026-12-09 | Checked at the POR-47 review: `strings.rs` gained the messages of an old log, a taken port and a bad `--id`, `--outside-block` rows in the help of `add` and `service`; `cli/mod.rs` parses `--outside-block` and checks `--id`; `cli/local.rs` masks secrets in adopt's hint; `registry/doc.rs` refuses replacing an entry whose anchor other entries use; `registry/book.rs`'s `add_service()` takes `id_has_log`; this command is unchanged |
