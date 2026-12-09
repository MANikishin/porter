# porter list

**Block:** 01 Registry · **Status:** done · **Spec:** [2026-11-26-porter-v2-design.md](../../superpowers/specs/2026-11-26-porter-v2-design.md), §6 · **Updated:** 2026-11-26

Shows the projects, their services and their open activities with the ports the registry books for them.

---

## 1. Purpose

Answers "which ports does this project have, and what runs on them" from the registry alone, without the daemon and without reading YAML by hand. Agents use `--json`.

## 2. How to use it

| Step | Action | Result |
|---|---|---|
| 1 | `porter list` | Every project: a header line `id  title  blocks <ranges>  path`, then one line per service `port  project/service  kind  command`, then each open activity with its services |
| 2 | `porter list <project>` | One project only |
| 3 | add `--json` | The same as JSON |

A port booked with `porter book` but not yet described with `porter add` shows as a `reserved` service named `port-<n>` in its activity ([book.md](book.md)). Services of an open activity are indented one level deeper than the project's own services; the kind and command columns still line up across all projects and activities of the listing. Archived activities are not listed: they book no ports (`porter history`, planned, shows them).

`--json` prints `{ "projects": [ { "id", "title", "path", "blocks", "services": [...], "activities": [ { "id", "title", "opened", "services": [...] } ] } ] }`. A service is `{ "key", "port", "id", "title", "kind", "outside_block", "health", "env" }` plus `"cmd"` and `"cwd"` for `process`, `"container"` or `"compose": { "file", "service" }` for `docker`. Absent optional fields are `null`; `key` is `<project>/<service>`, the address every other command uses.

A registry with Windows (CRLF) line endings is read exactly like the same file with LF ([check.md](check.md), rule 12f).

Exit codes: **0** listed, **1** unknown project or a file that cannot be parsed, **2** no registry.

## 3. Rules

| # | Rule | Held by |
|---|---|---|
| 1 | The JSON shape above, archive left out | `crates/porter/tests/cli.rs` `list_json_shape` |
| 2 | The human listing shows projects, block ranges, service keys, commands and open activities, not archived services; activity services are indented one level deeper with the columns still aligned | `list_prints_projects_services_and_activities` |
| 3 | No registry → exit 2 with the hint; unknown project → exit 1; a file the parser rejects → exit 1 with the schema error | `list_errors` |
| 4 | Only project services and open activities are addressable services | `crates/porter/tests/registry.rs` `services_yields_project_and_open_activity_services_but_not_archive` |

## 4. Messages and what to do about them

| Message | Means | What to do |
|---|---|---|
| "no registry — run \`porter adopt <path>\` or \`porter migrate <v1-file>\`" (exit 2) | There is no registry yet | Create one |
| "no project \"<id>\" in the registry" (exit 1) | The id is not in the file | `porter list` without an id shows the ids |
| "note: the registry has 1 error; run \`porter check\`" (stderr, exit 0) | The file parses but breaks a rule; the listing is still printed. Warnings (an `avoid` port, a secret-looking `env` key, a missing folder) do not trigger the note | Run `porter check` and fix it |
| "<file>:<line>  error  schema  <message>" (stderr, exit 1) | The file does not parse | See [check.md](check.md), section 4 |
| "no projects in the registry" | The file has no projects yet | Add one (`porter adopt`, planned) |

## 5. How it is built

- **Code:** `crates/porter/src/cli/local.rs` (`list()`), on top of `parse_all()` in `crates/porter/src/registry/parse.rs` and `Registry::services()` in `crates/porter/src/registry/model.rs`.
- **CLI:** `porter list [project] [--json]`.
- **Data:** reads the registry only, without the writer's lock (checked 2026-11-27 after the T4 review fixes: `list()` is unchanged). A listing made while a command writes sees the old file or the new one, never a mix: the writer renames a complete temp file over the registry ([writes.md](writes.md)).
- **Place in C4:** `docs/architecture/c3-components.md`, section "v2".

## 6. Relations and boundaries

- **Depends on:** [check.md](check.md) for parsing and rules.
- **Feeds:** agents choosing a service key for `start`, `stop` and `logs` (planned).
- **Out of scope:** what is running right now — that is `porter status` through the daemon (planned).

## Key decisions log

| Decision | Choice |
|---|---|
| A registry with rule errors | Still listed, with a note on stderr: listing is read-only and helps to find the problem; only a file that cannot be parsed fails |
| Archive | Left out; it books nothing |
| Absent fields in JSON | `null`, so agents see a stable set of keys |

## Open questions

- none

## History

| Date | Change |
|---|---|
| 2026-11-26 | First version (T2) |
| 2026-11-27 | Re-checked at T5 and its review fixes: `crates/porter/src/cli/local.rs` gained `migrate()` and `crates/porter/src/registry/parse.rs` the v1 reader with v0.1's YAML 1.2 reading; `list()` and `parse_all()` are unchanged |
| 2026-12-01 | Re-checked at POR-30: in `crates/porter/src/cli/local.rs`, `migrate()` writes through `writer::create()` instead of its own create-new write; this command is unchanged |
| 2026-12-07 | Re-checked at T17c: `crates/porter/tests/registry.rs` only renamed the schema `$id` test; `list` unchanged |
| 2026-12-09 | Checked at POR-48: `strings.rs` gained module `help` (each command's help; the usage is built from it), `cli/mod.rs` gained `help_request()` and `Command::Help` names a command; an argument error of this command now prints this command's help instead of the list of every command ([command-help.md](../03-agent/command-help.md)). `crates/porter/tests/cli.rs` gained the help tests only; `list` is unchanged |
| 2026-12-09 | Checked at the POR-48 review: `cli/mod.rs` now takes long options from `VALUE_OPTIONS` and `FLAG_OPTIONS` (`--lines` joined the first, `-n` stays its short form) and treats a bundle such as `-fh` as help again; this command parses and prints as before ([command-help.md](../03-agent/command-help.md)) |
| 2026-12-09 | Checked at POR-47: `porter service` ([service.md](service.md)) added `service()` to `cli/local.rs`, its parsing (sharing `service_spec()` with `add`) to `cli/mod.rs`, its messages and help to `strings.rs`, `add_service_to_project()` to `registry/doc.rs`; `crates/porter/tests/cli.rs` lists 15 commands for the help test; `list` is unchanged |
| 2026-12-09 | Checked at the POR-47 review: `strings.rs` gained the messages of an old log, a taken port and a bad `--id`, `--outside-block` rows in the help of `add` and `service`; `cli/mod.rs` parses `--outside-block` and checks `--id`; `cli/local.rs` masks secrets in adopt's hint; `registry/doc.rs` refuses replacing an entry whose anchor other entries use; `registry/book.rs`'s `add_service()` takes `id_has_log`; this command is unchanged |
