# porter check

**Block:** 01 Registry · **Status:** done · **Spec:** [2026-11-26-porter-v2-design.md](../../superpowers/specs/2026-11-26-porter-v2-design.md), §5.3 and §6 · **Updated:** 2026-12-09

Tells you whether the registry is valid, and if not, which line is wrong and why.

---

## 1. Purpose

The registry is edited by hand and by agents. A typo, a port booked twice or a port in someone else's block would otherwise show up later as a service that does not start or a conflict nobody understands. `porter check` finds these before anything runs.

## 2. How to use it

| Step | Action | Result |
|---|---|---|
| 1 | `porter check` | Checks the registry in use (`~/.porter/registry.yaml`, or `PORTER_REGISTRY`) |
| 2 | `porter check path/to/file.yaml` | Checks that file instead |
| 3 | add `--json` | The same result as JSON, for agents |

Every problem is one line, `<file>:<line>  <error|warning>  <rule>  <message>`, sorted by line, followed by a summary: `OK: 2 projects, 8 services` (plus `, 1 warning` when there are warnings) or `INVALID: 1 error, 0 warnings`.

Exit codes: **0** valid (warnings allowed), **1** invalid, **2** no file.

`--json` prints `{ "file", "valid", "errors": [...], "warnings": [...], "projects", "services" }`; each finding is `{ "rule", "message", "path", "line" }`, where `path` is a JSON pointer into the file (`/projects/0/services/1/port`). Schema and YAML errors have `"rule": "schema"` and `"path": null`, and no `projects` / `services` counts.

## 3. Rules

| # | Rule | Held by |
|---|---|---|
| 1 | Valid file → exit 0 and `OK: …`; warnings only → exit 0; any error → exit 1 and `INVALID: …`; missing file → exit 2 | `crates/porter/tests/cli.rs` `check_exit_codes` |
| 2 | Project blocks do not overlap | `crates/porter/tests/registry.rs` `rule_blocks_overlap` |
| 3 | A port is booked once across the project services and open activities of all projects | `rule_port_booked_twice_across_services_and_activities` |
| 4 | A port outside the project's blocks needs `outside_block` with a reason | `rule_outside_block_requires_reason` |
| 5 | A port from `avoid` already in the registry is a warning, not an error | `rule_avoid_port_in_registry_is_warning_only` |
| 6 | Project ids are unique; a service id is unique in its project across services and open activities; an activity id is unique in its project, the archive included | `rule_ids_unique_project_service_activity` |
| 7 | A port inside another project's block is one error, with no `outside_block` advice next to it | `rule_port_in_foreign_block_single_error` |
| 8 | Archived services are not checked against bookings, blocks or ids | `rule_archive_ports_not_checked_against_bookings` |
| 9 | An `env` key that looks like a secret (`*_KEY`, `*_SECRET`, `*_TOKEN`, anything with `PASSWORD`, any case) is a warning | `env_secret_like_key_warns` |
| 10 | A project `path` that does not exist on this computer is a warning | `missing_project_path_is_a_warning` |
| 11 | An unquoted date and a `cmd` written as one string are schema errors with the right line | `unquoted_date_rejected`, `cmd_as_string_rejected` |
| 12 | Every schema error is reported, each with its line | `schema_errors_are_all_reported_with_lines` |
| 12a | Text that starts with a date (`2026-11-26 demo`, `2026-11-26T10:00`) is text; only js-yaml 3's two timestamp forms are dates | `text_starting_with_a_date_is_text`, unit test `timestamps_match_js_yaml_3_exactly` |
| 12b | A whole number written as a float (`41000.0`, `version: 2.0`) is that integer, as in JavaScript | `integral_floats_are_integers` |
| 12c | A file whose aliases expand to more than 100 000 values fails at once instead of hanging | `alias_bomb_fails_fast` |
| 12d | A plain `<<` key is rejected as a merge key; a quoted `"<<"` is an ordinary (here: unknown) key | `quoted_merge_key_is_a_plain_key` |
| 12e | A port in another project's block is one error even when project ids repeat | `foreign_block_with_duplicate_project_ids_is_still_one_error` |
| 12f | A registry with Windows (CRLF) line endings reads exactly like the same file with LF: same result, same line numbers | `crlf_registry_parses_like_lf`; `crates/porter/tests/cli.rs` `check_reads_a_crlf_registry` |
| 13 | `--json` shape as described above | `crates/porter/tests/cli.rs` `check_json_shape` |
| 14 | Porter and `ajv-cli` agree on every fixture | `tests/ajv-cli-parity.test.ts` "ajv-cli on the v2 schema" |

## 4. Messages and what to do about them

| Message | Means | What to do |
|---|---|---|
| `block-overlap`: "block 41005–41014 (beta) overlaps block 41000–41009 (alpha)" | Two projects own the same ports | Move one block to a free range (`allocation.block_size` apart) |
| `port-duplicate`: "port 41001 is already booked by alpha/web" | Two services want one port | Give one of them another port of its project's blocks |
| `port-outside-block`: "port 45000 is outside the blocks of alpha: give the reason in outside_block (--outside-block REASON with porter add or porter service)" | The port is not in the project's blocks | Use a port from the blocks, or write `outside_block: <why>` on the service |
| `port-in-foreign-block`: "port 41012 is inside block 41010–41019 of project beta: that is someone else's booking" | The port belongs to another project | Pick a port from your own blocks; `outside_block` does not help here |
| `port-in-avoid` (warning): "port 41009 is on the avoid list: <reason>" | A port Porter would never book is already used | Nothing is required; move the service when convenient |
| `project-id-duplicate`, `service-id-duplicate`, `activity-id-duplicate` | An id repeats where it must be unique | Rename one of them |
| `env-secret` (warning): "env key \"API_TOKEN\" looks like a secret: keep secrets in the project's .env, every agent reads the registry" | A secret would be readable by every agent. The check only looks at the key name, so a harmless key such as `TOKEN_URL` can trigger it too | Move the value into the project's `.env`; if it is not a secret, ignore the warning |
| `path-missing` (warning): "folder ~/code/demo does not exist on this computer" | The project folder is not here | Fix `path`, or ignore on a machine without that project |
| `schema`: "unquoted date: write \"2026-11-24\". Without quotes YAML reads it as a date, not a string" | A date without quotes | Put the date in double quotes |
| `schema`: "cmd must be a list" | `cmd: npm run dev` instead of a list | Write `cmd: [npm, run, dev]` |
| `schema`: "aliases expand the file to more than 100000 values; write the values out" | YAML aliases (`*name`) copy so much that the file would be huge in memory | Write the values out instead of nesting aliases |
| `schema`: "internal error: the schema accepted … but its value cannot be read; please report this" | A bug in Porter: the schema let through something the reader cannot handle | Open an issue with the file (made-up values) |
| `schema`: "unknown field \"…\"", "missing required field \"…\"", "…: allowed values are …", "version must be 2" | The file does not match `schema/porter-registry.v2.json` | Fix the field named in the message |
| "no registry — run \`porter adopt <path>\` or \`porter migrate <v1-file>\`" (exit 2) | There is no registry yet | Create one with `porter adopt` or `porter migrate` |
| "no file <path>" (exit 2) | The file named on the command line does not exist | Check the path |

## 5. How it is built

- **Code:** `crates/porter/src/registry/parse.rs` (`parse()`, `parse_all()`: YAML events → a tree with lines → JSON resolved like js-yaml 3 → the embedded schema → the model; the same file embeds the v1 schema and reads a v1 file the way v0.1 read it, with YAML 1.2 core rules instead of js-yaml 3's, for [migrate.md](migrate.md) only, `parse_v1_json()`), `crates/porter/src/registry/rules.rs` (`apply()`, one pass over all rules), `crates/porter/src/registry/check.rs` (`check()`, `check_with()`: the report), `crates/porter/src/cli/local.rs` (printing, exit codes). Messages: `crates/porter/src/strings.rs`, modules `registry` and `cli` (the parts named below). `crates/porter/src/strings.rs` and `crates/porter/src/cli/local.rs` are shared by several features. `strings.rs`: Docker and supervisor messages at its top level (the supervisor's are described in `docs/architecture/c3-components.md`, "Supervisor (v2)"); module `reconcile`; module `migrate` ([migrate.md](migrate.md)); module `registry`, which holds `check`'s parse, schema and rule messages, the writer's `WRITE_*`, `edit_*`, `read_only` and `at_line` ([writes.md](writes.md)) and `adopt`'s `NEW_REGISTRY_HEADER` and `AVOID_*` ([adopt.md](adopt.md)); module `help`, which holds the usage and each command's help ([command-help.md](../03-agent/command-help.md)), module `cli`, which holds `check`'s and `list`'s `line` formatter and summaries, and the messages of `book`, `add`, `release`, `history` and `adopt` (their own documents). `cli/local.rs`: `check()`, `list()`, `migrate()` and the six registry commands `book()`, `add()`, `service()`, `release()`, `history()`, `adopt()` (`service()` since POR-47, [service.md](service.md)). A change to one of these features does not change the others (checked 2026-11-27 at the T7, T9 and T8 merges, the T3 review fixes, T4 and its review fixes, T5, and the merge of T4 with T5). `check()` and its messages are this feature's. T11 adds modules `api` and `daemon` to `strings.rs` (the daemon's HTTP API and actions: `docs/architecture/c4-code.md`, "HTTP API errors" and "Daemon actions") and, in `cli`, the usage's `daemon run` line and `needs_subcommand()`; the local date of `cli/local.rs` comes from `crates/porter/src/clock.rs`, shared with the daemon. None of them changes this feature (checked 2026-11-27 at the merge of T11 with main, and again when `daemon` gained `no_signals()`, and at T12, 2026-11-30, which added modules `live` and `service` and the daemon's start, stop, Windows console and failure lines, the last in the T12 review on 2026-12-01, with the daemon's "<signal> received: stopping" line).
- **CLI:** `porter check [file] [--json]`.
- **Data:** reads the registry file only; never writes.
- **Place in C4:** `docs/architecture/c3-components.md`, section "v2".

## 6. Relations and boundaries

- **Depends on:** `crates/porter/src/paths.rs` for where the registry is (`PorterPaths`); its `plain()` and `canonical()` serve the daemon's service folders and are not part of `check` (checked 2026-11-27, T11 Windows fixes).
- **Feeds:** every command that reads the registry; the daemon (planned) applies the same checks before adopting an edit; the writer ([writes.md](writes.md)) validates every write with the same parser and rules, so a change that `porter check` would reject is never written. The writer also asks the parser (`plain_reads_as_text()`) whether a new value can be written without quotes.
- **Out of scope:** whether a port is free right now (that is `porter book`, planned) and whether services run (the daemon).

## Key decisions log

| Decision | Choice |
|---|---|
| One source for structure | The Rust parser embeds `schema/porter-registry.v2.json` and validates with the `jsonschema` crate, instead of re-implementing the structure in Rust types; the parity test keeps `ajv-cli` and Porter in agreement |
| YAML reading | `saphyr-parser` events turned into a tree with line numbers; plain values resolved like js-yaml 3, so unquoted dates fail the same way as in `ajv-cli`. Merge keys (`<<`) are rejected instead of half-supported |
| `env` secrets | ~~An error in v2 (was a warning in v0.1): the plan names it `env_secret_like_key_rejected`, and every agent reads the registry~~ (replaced 2026-11-26) |
| `env` secrets | A warning, as in v0.1 (coordinator, 2026-11-26): the check is a guess from the key name with possible false positives, and from T3 on any error blocks every write, `porter book` included |
| Missing project folder | Stays a warning, as in v0.1: the same registry is used on machines without every project |
| Archive | Not checked against bookings, blocks or ids (spec §5.3 rule 7); its entries are history |
| Known differences from js-yaml 3 (coordinator, 2026-11-26) | Kept on purpose; v2 users edit through YAML 1.2 tools (yaml-language-server), not `ajv-cli`. (1) Sexagesimal `1:30` is text in Porter, a number in js-yaml 3. (2) Keys are used as written: js-yaml 3 turns a number-like key such as `0x10` or `1.0` into a number and back (`"16"`, `"1"`). (3) A plain `<<` merge key is rejected; js-yaml 3 merges. (4) Aliases may expand to at most 100 000 values; js-yaml 3 has no cap. The parity test covers everything else in the fixtures |
| Values the schema guarantees | A lookup that misses after the schema accepted the file is an internal error naming the JSON pointer, never a default 0 or "" (review, 2026-11-26) |

## Open questions

- none

## History

| Date | Change |
|---|---|
| 2026-11-26 | First version (T2) |
| 2026-11-27 | Re-checked at T5: `porter migrate` reuses the reader with the v1 schema; `check` itself is unchanged |
| 2026-12-01 | Re-checked at POR-30: in `crates/porter/src/cli/local.rs`, `migrate()` writes through `writer::create()` instead of its own create-new write; this command is unchanged |
| 2026-12-01 | Re-checked at the POR-30 review: `crates/porter/src/strings.rs` gained the writer's `lock_unusable` message (module `registry`); this command is unchanged |
| 2026-12-07 | Re-checked at T17c and its two reviews (`strings.rs` gained or reworded only `service` messages each time): the v2 schema's `$id` is now the public raw URL (`schema_v2_id_is_the_public_schema_url` in `crates/porter/tests/registry.rs`, renamed from `…_identity_placeholder`); no rule changed; `strings.rs` gained only `service` messages |
| 2026-12-07 | Checked at T17b: `strings.rs` gained only the `service` message `kept_env` and the `--keep-env` line of the usage; nothing of this feature changed |
| 2026-12-07 | Checked at the T17b re-review: `strings.rs` gained only the `service` messages `kept_port_invalid` and `unreadable_env`; nothing of this feature changed |
| 2026-12-09 | Checked at POR-48: `strings.rs` gained module `help` (each command's help; the usage is built from it), `cli/mod.rs` gained `help_request()` and `Command::Help` names a command; an argument error of this command now prints this command's help instead of the list of every command ([command-help.md](../03-agent/command-help.md)). Section 5 names module `help` as the usage's place; `check` is unchanged |
| 2026-12-09 | Checked at the POR-48 review: `cli/mod.rs` now takes long options from `VALUE_OPTIONS` and `FLAG_OPTIONS` (`--lines` joined the first, `-n` stays its short form) and treats a bundle such as `-fh` as help again; the help of `check` now names the default file as registry.yaml in Porter's home (~/.porter or PORTER_HOME) or the file PORTER_REGISTRY names; `check` is unchanged |
| 2026-12-09 | Checked at POR-47: `porter service` ([service.md](service.md)) added `service()` to `cli/local.rs`, its parsing (sharing `service_spec()` with `add`) to `cli/mod.rs`, its messages and help to `strings.rs`, `add_service_to_project()` to `registry/doc.rs`; section 5 counts six registry commands; `check` is unchanged |
| 2026-12-09 | POR-47 review: the `port-outside-block` message names `--outside-block` of `porter add` and `porter service` |
