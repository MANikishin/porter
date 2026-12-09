# porter add

**Block:** 01 Registry · **Status:** done · **Spec:** [2026-11-26-porter-v2-design.md](../../superpowers/specs/2026-11-26-porter-v2-design.md), §6 · **Updated:** 2026-12-09

Describes how a booked port is started, so nobody has to hand-edit YAML.

---

## 1. Purpose

`porter book` reserves ports; `porter add` says what runs on each: a command, a container or a compose service. With `book` → `add` → `start` → `release`, an agent's whole cycle goes through the CLI (spec §6).

## 2. How to use it

| Step | Action | Result |
|---|---|---|
| 1 | `porter add shop stand stand-web --port 41002 --cwd ./web --env LOG=debug -- npm run dev --port 41002` | A process service on 41002 |
| 2 | `porter add shop stand db --port 41003 --container shop-db` | A docker container |
| 3 | `porter add shop stand cache --port 41003 --compose compose.yaml --service cache` | A compose service |
| 4 | add `--json` | `{ "project", "activity", "service": { "key", "port", "id", … }, "warnings": [ { "rule", "message", "path" } ] }` (the service as `porter list --json` shows it) |

Everything after `--` is the command, word by word (`--json` there belongs to the command). Optional: `--title`, `--env KEY=VALUE` (repeatable), `--health /path`; `--cwd` only with a command. The service takes the place of the port's placeholder, at the same position in the list.

Warnings the new service brings (a secret-looking `env` key, a port in `avoid`) are printed after the result as `warning  <rule>  <message>`, and listed under `"warnings"` with `--json`; the service is added all the same (exit 0). An `--env` without a key (`--env =x`) is refused.

Exit codes: **0** added, **1** refused, **2** no registry.

## 3. Rules

| # | Rule | Held by |
|---|---|---|
| 1 | The service replaces the port's placeholder in place; everything else stays | `crates/porter/tests/book.rs` `add_replaces_the_placeholder_in_place` |
| 2 | A port the activity has not booked is refused (also a port of the same project outside this activity) | `add_rejects_port_outside_activity` |
| 3 | A port already described by a real service is refused | `add_rejects_port_outside_activity` |
| 4 | A service id the rules refuse (taken in the project, secret-looking env is only a warning) writes nothing | `crates/porter/tests/cli_registry.rs` `command_errors_exit_1_and_write_nothing` |
| 5 | Arguments: exactly one of `-- <cmd>`, `--container`, `--compose` + `--service`; `--env` needs `KEY=VALUE` with a key | unit tests in `crates/porter/src/cli/mod.rs` |
| 6 | Warnings the change brings are shown (text and `--json`); older warnings of the registry are not repeated | `crates/porter/tests/cli_registry.rs` `add_shows_rule_warnings` |
| 7 | An id with a log from an earlier service is refused (the new service would take it over); an entry whose YAML anchor other entries use is not replaced; `--outside-block REASON` sets `outside_block` (POR-47 review) | `crates/porter/src/registry/service.rs`, `a_new_id_with_an_old_log_is_refused_by_service_and_add`, `an_anchor_other_entries_use_is_refused_by_service_and_add`; `crates/porter/tests/cli_registry.rs`, `service_names_the_real_holder_of_a_port_and_refuses_old_logs`; `crates/porter/src/cli/mod.rs`, `service_and_add_point_to_each_other` |

## 4. Messages and what to do about them

| Message | Means | What to do |
|---|---|---|
| "added shop/stand-web on port 41002 to activity stand" | Done | `porter start shop/stand-web` (planned) |
| "port N is not booked by activity A; its ports: …. Book more with porter book" | The port is not the activity's | Use one of the listed ports, or book more |
| "port N already belongs to service S of this activity" | Already described | Another port, or edit the registry by hand |
| "shop/old has a log from an earlier service with this id (…); the new one would take it over. Pick another id, or delete that log first" | An earlier service used the id | Pick another id |
| "say how the service starts: -- <command>..., --container NAME, or --compose FILE --service S" | No target given | Add one |
| "add takes <project> <activity> <service-id>, for an activity's booked port; for a project's own service use porter service shop/web" | A `project/service` key | Use `porter service` ([service.md](service.md)) |
| "--cwd goes with a command (-- <command>...), not with docker" | `--cwd` with a container | Drop `--cwd` |
| "--env \"…\": write KEY=VALUE" | An `--env` without `=` or without a key | Fix it |
| "warning  env-secret  env key \"…\" looks like a secret: …" (exit 0) | The service was added; its env key looks like a secret | Move the value to the project's `.env` |
| "no open activity \"…\" in project …" | Unknown or released activity | `porter list P` |
| "error  service-id-duplicate  …" + "the change would make the registry invalid …" | The id is taken in the project | Another service id |

## 5. How it is built

- **Code:** `add_service()` in `crates/porter/src/registry/book.rs`, `RegistryDoc::replace_service()` in `crates/porter/src/registry/doc.rs`, the argument parsing in `crates/porter/src/cli/mod.rs`, the command in `crates/porter/src/cli/local.rs`. `crates/porter/src/cli/local.rs`, `crates/porter/src/cli/mod.rs` and `crates/porter/src/strings.rs` are shared by every registry command; which part is this feature's is in [check.md](check.md), section 5 (checked 2026-11-27 at the merge of T4 with T5: this feature's parts are unchanged). The merge with T11 (2026-11-27) added `porter daemon run` to the parser and the usage, the daemon's modules `api` and `daemon` to `strings.rs`, and moved the registry commands' local date to `crates/porter/src/clock.rs`; this command is unchanged. After the merge `daemon` also gained `no_signals()` (the daemon's handlers before its port, 2026-11-27); no message of this command changed. T12 (2026-11-30) added the live commands and `daemon install` / `uninstall` to the parser (with `-n` and `-f`), modules `live` and `service` and the daemon's start, stop, Windows console and failure lines to `strings.rs` (the last in the T12 review, 2026-12-01, with the daemon's "<signal> received: stopping" line); this command is unchanged. `crates/porter/src/registry/doc.rs` is shared too: `replace_service()` is this feature's, the other operations are the writer's and `book`'s (checked at the same merge).
- **CLI:** `porter add <project> <activity> <service-id> --port N … (-- <cmd>… | --container NAME | --compose FILE --service S) [--json]`.
- **Data:** replaces one service of an open activity.
- **Place in C4:** `docs/architecture/c4-code.md`, section "v2", "Booking".

## 6. Relations and boundaries

- **Depends on:** [book.md](book.md), [writes.md](writes.md).
- **Feeds:** `porter start` (planned); [release.md](release.md) archives the service with its command.
- **Out of scope:** adding permanent project services (edit by hand).

## Key decisions log

| Decision | Choice |
|---|---|
| Syntax | `-- <cmd>…` for a process, `--container` or `--compose` + `--service` for docker (coordinator, 2026-11-27) |
| Placement | In place of the placeholder, not appended (coordinator, 2026-11-27) |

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
| 2026-12-09 | POR-47: `porter service` ([service.md](service.md)) shares `service_spec()` of `crates/porter/src/cli/mod.rs`, which now takes the port from its caller and refuses port 0; the no-target and one-target messages name no command ("say how the service starts: …", "give only one of …"); `porter add <project>/<service>` points to `porter service` |
| 2026-12-09 | POR-47 review: `add_service()` takes whether the new id has a log; `--outside-block`; the anchor refusal of `replace_service()` (rule 7) |
