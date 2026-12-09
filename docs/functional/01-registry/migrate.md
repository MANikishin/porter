# porter migrate

**Block:** 01 Registry · **Status:** done · **Spec:** [2026-11-26-porter-v2-design.md](../../superpowers/specs/2026-11-26-porter-v2-design.md), §5.6, §5.7 and §12 · **Updated:** 2026-12-09

Turns a Porter v0.1 registry (format version 1) into a new v2 registry, once, and leaves the old file where it is.

---

## 1. Purpose

v0.1 kept its registry in a version 1 file. v2 reads only version 2 and keeps it in `~/.porter/registry.yaml`. `porter migrate` carries every booking and every start command over, so nothing has to be typed again, and changes nothing in the old file: until the v0.1 daemon is switched off, it keeps reading the old file as before (spec §12, the author's rollout).

## 2. How to use it

| Step | Action | Result |
|---|---|---|
| 1 | `porter migrate path/to/port-registry.yaml` | Writes the v2 registry to the registry path: `~/.porter/registry.yaml`, or `registry.yaml` in `PORTER_HOME`, or the file `PORTER_REGISTRY` names |
| 2 | read the summary | `migrated 2 projects, 5 services and 2 notes to …`, and a reminder that the old file is left in place |
| 3 | `porter check` | The new registry is valid: migrate checks it before writing, so this only confirms it |
| 4 | move temporary services into activities | By hand or with an agent; migrate does not guess which services are temporary |

The v1 file has to be named: there is no default, because v0.1's default path was a personal one. `--json` prints `{ "source", "target", "projects", "services", "notes" }`.

Exit codes: **0** written; **1** the v1 file is not a valid v1 registry, the result breaks a rule, or the registry path already holds a file; **2** the v1 file is not found. In every case but 0 nothing is written.

## 3. Rules

| # | Rule | Held by |
|---|---|---|
| 1 | Every project and every service is kept with all its fields — `title`, `path`, `blocks`, `cmd` (numbers become text, as v2 reads them), `cwd`, `env`, `health`, `container`, `compose`, `outside_block` — and so are `allocation` and `avoid` with `checked`; projects and services keep their order | `crates/porter/tests/migrate.rs` `migrate_keeps_every_project_and_service`, `migrate_writes_a_header_and_keeps_the_project_order` |
| 1a | A plain `cmd` item or `env` value is kept as the text v0.1 ran for it: v0.1 read the file with YAML 1.2 core rules and passed each value through `String`, so `0755` stays 755 (not 493), `0o17` becomes 15, `1_000` stays "1_000", `1e21` becomes "1e+21", `yes` and `1:20` stay text. The new file reads back as exactly these strings | `migrate_keeps_what_v01_ran_for_plain_cmd_and_env_values`, against `crates/porter/tests/fixtures/v01-cmd-scalars.json`, written by v0.1's own reader (`scripts/v01-cmd-scalars-golden.ts`) |
| 2 | `history` becomes `notes`, line by line and in file order, text unchanged (port ranges, quotes, colons, several lines, any language); a project's v1 `booked` date becomes the first note, "blocks 7700, 7710 booked" | `migrate_history_becomes_notes` |
| 3 | No service is moved into an activity and nothing goes to the archive | `migrate_history_becomes_notes` |
| 4 | The result passes `porter check`; a result that breaks a rule (a port booked twice) is not written, and the errors are shown with the v1 file's lines | `migrate_result_checks_clean`, `migrate_refuses_a_result_that_fails_check` |
| 5 | A file that is not a valid v1 registry, read the way v0.1 read it, is refused with every error and its line (a boolean `cmd` item, which v0.1 refused too); a v2 file is not a v1 file | `migrate_refuses_an_invalid_v1_file_with_its_line`, `migrate_keeps_what_v01_ran_for_plain_cmd_and_env_values` |
| 5a | A valid v1 file that the v2 schema does not allow (a `block_size` above 1000) is refused with the v1 file's lines, before anything is built | `migrate_refuses_what_v2_does_not_allow_with_v1_lines`, `migrate_exit_codes` |
| 6 | The v1 file is not changed | `migrate_leaves_v1_file_in_place` |
| 7 | An existing file at the registry path is never replaced, not even one that appears while migrate runs: the file is written by the one writer, under `registry.lock`, so migrate waits for another writer (a first `porter adopt`) and then refuses the registry it made; and the file is published with a hard link, which refuses a target made without the lock (by hand, by an editor, under another `PORTER_HOME` with the same `PORTER_REGISTRY`) after the last check | `migrate_refuses_existing_target`, `migrate_waits_for_the_lock_and_refuses_a_registry_made_meanwhile`; the publish: `crates/porter/tests/writer.rs` `create_never_replaces_a_file_made_after_the_check` |
| 7a | The new file appears whole: a complete temp file published as the registry, none left behind; a registry path that cannot be written is exit 1 with that path | `migrate_leaves_no_temp_file`, `migrate_names_the_registry_it_cannot_write` |
| 7b | migrate needs a usable `PORTER_HOME`, as every writer does, because `registry.lock` lives there also when `PORTER_REGISTRY` points elsewhere; a `PORTER_HOME` that cannot hold it is exit 1 naming the lock file | `migrate_names_the_lock_when_porter_home_is_unusable` |
| 8 | Exit codes 0 / 1 / 2 as above; no argument prints "migrate needs the v1 registry file: porter migrate <v1-file>" and the help of `migrate` (POR-48), exit 1 | `migrate_exit_codes`, `migrate_json_reports_what_it_wrote` |
| 9 | The e2e fixture registry becomes `tests/fixtures/e2e-registry.v2.yaml`, byte for byte | `migrate_e2e_fixture` |

## 4. Messages and what to do about them

| Message | Means | What to do |
|---|---|---|
| "no file …" | The v1 path is wrong | Check the path; v0.1 kept the file where its agent instructions said |
| "… already exists: migrate writes a new registry and never replaces one…" | A v2 registry is already there | If it is yours, keep using it; to migrate again, move it away first |
| "<file>:<line>  error  schema  …" then "not a valid v1 registry…" | The old file is not a version 1 registry as v0.1 accepted it — often an unquoted date | Fix that line in the v1 file (v0.1's `porter check` shows the same errors) and run migrate again |
| "<file>:<line>  error  schema  …" then "a valid v1 registry that the v2 schema does not allow…" | v2 has a limit v1 did not have, such as `block_size` at most 1000 | Change that line in the v1 file and run migrate again |
| "<file>:<line>  error  <rule>  …" then "the migrated registry breaks … rule(s)…" | The old file has a problem v0.1's `check` would also have reported, such as a port booked twice | Fix the v1 file and run migrate again |
| "another porter command is writing the registry; try again in a moment" | Another command held `registry.lock` for 10 s | Run migrate again; if it repeats, look for a stuck porter process |
| "cannot write <path>: …" | The registry file or its folder cannot be made — the folder of `PORTER_REGISTRY` when it is set, else `PORTER_HOME` — for example a file stands where the folder should be | Fix that folder or point `PORTER_REGISTRY` elsewhere, then run migrate again |
| "cannot use the lock file <PORTER_HOME>/registry.lock: …; its folder (PORTER_HOME, ~/.porter by default) must be a writable folder" | `PORTER_HOME` is missing and cannot be made, is a file, or is read-only; migrate needs it for the lock even when `PORTER_REGISTRY` is set | Make `PORTER_HOME` a writable folder or set it to one, then run migrate again |
| "migrate failed: …; nothing written. Please report this" | The written text did not read back as the migrated registry | Report it with the v1 file (made-up values are enough to reproduce) |

## 5. How it is built

- **Code:** `crates/porter/src/registry/migrate.rs` (`migrate()`: v1 text → JSON checked against `schema/port-registry.v1.json` → v2 JSON → model → text → read back and compared → `check()`), `crates/porter/src/registry/parse.rs` (the v1 schema embedded next to the v2 one, the same YAML reading for both), `crates/porter/src/registry/doc.rs` (the canonical text of projects, with notes), `crates/porter/src/cli/local.rs` (the command, exit codes), `crates/porter/src/registry/writer.rs` (`create()`: the write, shared with `porter adopt`). Messages: `crates/porter/src/strings.rs`, module `migrate`. `crates/porter/src/cli/local.rs`, `crates/porter/src/cli/mod.rs` and `crates/porter/src/strings.rs` are shared by every registry command; which part is this feature's is in [check.md](check.md), section 5 (checked 2026-11-27 at the merge of T4 with T5: this feature's parts are unchanged). The merge with T11 (2026-11-27) added `porter daemon run` to the parser and the usage, the daemon's modules `api` and `daemon` to `strings.rs`, and moved the registry commands' local date to `crates/porter/src/clock.rs`; this command is unchanged. After the merge `daemon` also gained `no_signals()` (the daemon's handlers before its port, 2026-11-27); no message of this command changed. T12 (2026-11-30) added the live commands and `daemon install` / `uninstall` to the parser (with `-n` and `-f`), modules `live` and `service` and the daemon's start, stop, Windows console and failure lines to `strings.rs` (the last in the T12 review, 2026-12-01, with the daemon's "<signal> received: stopping" line); this command is unchanged. `crates/porter/src/registry/doc.rs` is shared too: migrate builds the new text on a fresh document with `RegistryDoc::add_project()` and its `quoted`/`scalar` emitters, and writes the file through `writer::create()`, the writer's way to make a new registry (POR-30, 2026-12-01); the other operations belong to [writes.md](writes.md) and the registry commands (checked at the same merge).
- **The new file:** two header comments — the schema line for editors, and "Migrated by \`porter migrate\` from <path as given> on <date> (UTC). The v1 file is left in place." — then `version: 2`, `allocation`, `avoid`, and the projects in `registry::doc`'s canonical block form (one service per line, in flow form). Comments of the v1 file are not carried over: migrate is the one write that produces a new file (spec §5.6).
- **Reading the v1 file:** the way v0.1 read it, YAML 1.2 core rules (`yaml` 2.x) instead of js-yaml 3, which v2 uses; v1 is checked against its schema on that reading, so a file v0.1 accepted is accepted. `cmd` items and `env` values become the text v0.1's `String` gave them, and the writer quotes any of them that would read differently.
- **Writing:** after every check has passed, through `writer::create()`, as `porter adopt` makes a first registry: under `registry.lock` (waiting up to 10 s), a `create_new` temp file next to the target, with the target's absence checked under the lock and again right before the publish; the publish is a hard link from the temp file to the target, which fails if the target exists by then (a rename would replace it), and only on a file system without hard links a rename after one more check. `registry.lock` is made in `PORTER_HOME`, so migrate needs a usable `PORTER_HOME` even with `PORTER_REGISTRY` set: before POR-30 it did not. The folder and `registry.lock` stay after a failed write (they used to be removed when migrate made the folder). The success message says the v1 file's comments are not carried over.
- **Place in C4:** `docs/architecture/c3-components.md`, section "v2".

## 6. Relations and boundaries

- **Depends on:** the parser and rules of [check](check.md); the canonical rendering of [writes](writes.md).
- **Feeds:** the v0.1 Playwright gate (T13) reads `tests/fixtures/e2e-registry.v2.yaml`; the author's rollout (spec §12).
- **Out of scope:** moving services into activities; rewriting the agent instructions that point to the old path; reading anything but a version 1 file.

## Key decisions log

| Decision | Choice |
|---|---|
| Output | A new file rendered from the model by `registry::doc`, checked before writing; comment-preserving conversion of the v1 text rejected — spec §5.6 makes migrate the one exception (2026-11-27) |
| v1 `booked` | Becomes the project's first note "blocks … booked": v2 has no field for it and dropping it would lose the date (2026-11-27) |
| v1 input check | The v1 schema, with v2's YAML reading; v0.1's rules are not run on the v1 file, the v2 rules on the result catch the same problems (2026-11-27) |
| No default v1 path | The argument is required; v0.1's default was a personal path (spec §12a) (2026-11-27) |
| Header date | UTC, computed without a time-zone database; it is a comment only (2026-11-27) |
| Existing target | Refused, never replaced; created with "create new" so a race cannot replace it either (2026-11-27) |
| Write path | Through `writer::create()` under `registry.lock`, the same as `porter adopt`; migrate's own `create_new` write removed, so there is one writer for new registry files (POR-30, 2026-12-01; replaces the write of "Existing target", whose guarantee stays) |
| Publishing a new registry | A hard link from the temp file, which refuses an existing target atomically; rename only where hard links are unsupported. A rename replaced a file made without the lock between the last check and the publish (review S1, coordinator, 2026-12-01) |
| `PORTER_HOME` for migrate | Required, as for every writer (the lock lives there); its failure names the lock file, not the registry (review S2, coordinator, 2026-12-01) |
| Plain `cmd` and `env` values | The text v0.1 ran: YAML 1.2 core reading plus `String`, so a migrated service runs exactly what v0.1 ran (`0755` → 755, not js-yaml's 493). The v1 file is read and checked the same way. Chosen over js-yaml's reading (silently changes commands) and over refusing such values (the author would have to edit the file) (review B1, coordinator, 2026-11-27) |
| v2 limits on a v1 file | Checked by the v2 schema before the model is built, reported with v1 lines; it was an internal error (review S1, 2026-11-27) |

## Open questions

- none

## History

| Date | Change |
|---|---|
| 2026-11-27 | Written with the command (plan T5) |
| 2026-11-27 | Review fixes: v0.1's reading of plain `cmd` / `env` values, v2 schema limits reported with v1 lines, comments note in the success message |
| 2026-12-01 | Writes through `writer::create()` under the lock (POR-30) |
| 2026-12-01 | Review of POR-30: the publish refuses a file made without the lock (hard link); a `PORTER_HOME` that cannot hold the lock is named as such |
| 2026-12-05 | Re-checked at T19: `scripts/v01-cmd-scalars-golden.ts` now runs on plain Node and `crates/porter/tests/migrate.rs` only changed a comment; rule 1a and its golden are unchanged (the script needs no v0.1 source and still reproduces the fixture byte for byte) |
| 2026-12-05 | Re-checked at the T19 review: `scripts/v01-cmd-scalars-golden.ts` changed only a comment (the v0.1 source files it names are under the tag `v0.1.0-node-legacy`); rule 1a is unchanged |
| 2026-12-07 | Re-checked at T17c and its two reviews (`strings.rs` gained or reworded only `service` messages each time): the regenerated `tests/fixtures/e2e-registry.v2.yaml` changed only its `$schema` comment line to the public schema URL; `strings.rs` gained only `service` messages |
| 2026-12-07 | Checked at T17b: `strings.rs` gained only the `service` message `kept_env` and the `--keep-env` line of the usage; nothing of this feature changed |
| 2026-12-07 | Checked at the T17b re-review: `strings.rs` gained only the `service` messages `kept_port_invalid` and `unreadable_env`; nothing of this feature changed |
| 2026-12-09 | POR-48: without its file `migrate` prints its own help after the message, not the list of every command ([command-help.md](../03-agent/command-help.md)); the rest is unchanged |
| 2026-12-09 | Checked at the POR-48 review: `cli/mod.rs` now takes long options from `VALUE_OPTIONS` and `FLAG_OPTIONS` (`--lines` joined the first, `-n` stays its short form) and treats a bundle such as `-fh` as help again; the help of `migrate` names the target the same way as section 2 (Porter's home or PORTER_REGISTRY); `migrate` is unchanged |
| 2026-12-09 | Checked at POR-47: `porter service` ([service.md](service.md)) added `service()` to `cli/local.rs`, its parsing (sharing `service_spec()` with `add`) to `cli/mod.rs`, its messages and help to `strings.rs`, `add_service_to_project()` to `registry/doc.rs`; migrate builds its text with `add_project()` as before; unchanged |
| 2026-12-09 | Checked at the POR-47 review: `strings.rs` gained the messages of an old log, a taken port and a bad `--id`, `--outside-block` rows in the help of `add` and `service`; `cli/mod.rs` parses `--outside-block` and checks `--id`; `cli/local.rs` masks secrets in adopt's hint; `registry/doc.rs` refuses replacing an entry whose anchor other entries use; `registry/book.rs`'s `add_service()` takes `id_has_log`; this command is unchanged |
