# porter service

**Block:** 01 Registry · **Status:** done · **Spec:** [2026-11-26-porter-v2-design.md](../../superpowers/specs/2026-11-26-porter-v2-design.md), §6 · **Updated:** 2026-12-09

Tells Porter how one of a project's own servers starts, so the panel and `porter start` can start it. No hand edit of the registry file is needed.

---

## 1. Purpose

`porter adopt` records the ports a project listens on as `reserved`: it sees the process on the port, not the command that started it. `porter add` describes services, but only an activity's booked ports. Before this command, making an adopted project startable from the panel meant editing the YAML by hand, which spec §6 says an agent should never need. The panel cannot do it either: it never accepts commands over HTTP (spec key decisions log).

## 2. How to use it

| Step | Action | Result |
|---|---|---|
| 1 | `porter adopt ~/code/demo-app` | `adopted demo-app: block(s) 7600; ports 7601 node`, then one hint line per port: `porter service demo-app/node -- <command>    (listening now: node node_modules/.bin/vite)` |
| 2 | `porter service demo-app/node --id web --cwd ./web -- npm run dev` | `renamed demo-app/node to demo-app/web`, `demo-app/web on port 7601 now starts with npm run dev (in ./web)`, `start it: porter start demo-app/web` |
| 3 | `porter service demo-app/db --port 7603 --container demo-db` | A new service: `added demo-app/db on port 7603: it starts the Docker container demo-db` |
| 4 | `porter service demo-app/web --replace -- pnpm dev` | The command changed: `… now starts with pnpm dev; if it runs, the change takes effect at its next start` |
| 5 | add `--json` (before `--`) | `{ "project", "service": { … as in porter list --json }, "outcome": "created" \| "described" \| "replaced", "renamed_from": "<key>" \| null, "warnings": [...] }` |

The registry before and after step 2:

```yaml
    services:
      - { port: 7601, id: node, kind: reserved }
```

```yaml
    services:
      - { port: 7601, id: web, kind: process, cmd: [npm, run, dev], cwd: ./web }
```

The target and its options are `porter add`'s: exactly one of `-- <command>...` (with `--cwd`), `--container NAME`, or `--compose FILE --service S`, plus `--title`, `--env K=V` (repeatable), `--health /path` and `--outside-block REASON` (why a port outside the project's blocks is used; the registry requires it for such a port). Everything after `--` belongs to the command, `--json` and `--help` included.

Exit codes: **0** written, **1** refused (nothing is written), **2** no registry.

## 3. Rules

| # | Rule | Held by |
|---|---|---|
| 1 | A `reserved` service is described in place: same port, same position in the list; `--port` may be left out or must equal its port | `crates/porter/src/registry/service.rs`, `a_reserved_service_is_described_in_place`; `crates/porter/tests/cli_registry.rs`, `service_describes_a_reserved_service_and_start_hint` |
| 2 | An id the project does not have adds a service, which needs `--port`; the registry's rules apply (a port outside the project's blocks is refused) | `a_new_service_needs_a_port_and_joins_the_project`; `service_adds_a_new_project_service` |
| 3 | A service that already says how it starts is written over only with `--replace`, which writes the whole description again (every `--env`, `--health` and `--cwd` to keep must be repeated); its title and `outside_block` stay unless `--title` / `--outside-block` are given | `a_described_service_needs_replace`, `the_port_of_an_existing_service_stays`; `crates/porter/tests/cli_registry.rs`, `service_and_add_take_outside_block` |
| 4 | An existing service keeps its port: another `--port` is refused | `the_port_of_an_existing_service_stays`; `service_refuses_an_activity_service_and_a_moved_port` |
| 5 | A service of an open activity is refused with the `porter add` line to use; `porter add <project>/<service>` is refused with the `porter service` line | `an_activity_service_belongs_to_add`; `crates/porter/src/cli/mod.rs`, `service_and_add_point_to_each_other`; `service_refuses_an_activity_service_and_a_moved_port` |
| 6 | `--id NEW` renames only a `reserved` service that has no log (`<logs>/<project>/<service>.log`: the daemon never started it), to an id not used by the project's services or open activities | `id_renames_only_a_reserved_service_without_a_log`; `service_renames_a_reserved_service_once` |
| 7 | Every refusal leaves the registry text as it was | the tests above compare the text before and after |
| 8 | `porter adopt` writes no command: it prints the hint line per port, with the observed command line when this user can read it, and lists it under `"listening"` with `--json`. Before either, what may be a secret is replaced by `***`: the value of an option whose name holds token, password, passwd, secret, key, auth or credential (`--token=…`, `--token …`), a `KEY=value` word whose key does, and the user part of a URL (`postgres://u:p@h` → `postgres://***@h`) | `crates/porter/tests/cli_registry.rs`, `adopt_finds_what_listens_in_the_folder_and_creates_the_registry` (a helper whose command line holds `--token abc` and `postgres://u:p@h/db`); `crates/porter/src/cli/local.rs`, `secrets_in_a_command_line_are_masked` |
| 9 | An entry that defines an anchor other entries use (`title: &t …` here, `*t` there) is not replaced: the refusal names the anchor; `porter add` the same | `an_anchor_other_entries_use_is_refused_by_service_and_add` |
| 10 | A new id — a new service, or the target of `--id` — that already has a log (an earlier service had it) is refused: the new service would take over its log; `porter add` the same | `a_new_id_with_an_old_log_is_refused_by_service_and_add`; `crates/porter/tests/cli_registry.rs`, `service_names_the_real_holder_of_a_port_and_refuses_old_logs` |
| 11 | A new service on a port another entry books is refused naming that entry (and its activity), in this project or another | `a_new_service_on_a_booked_port_names_the_real_holder`; `service_names_the_real_holder_of_a_port_and_refuses_old_logs` |
| 12 | An `--id` that is not an id (empty, capitals, a leading dash, spaces) is refused before anything else is checked | `crates/porter/src/cli/mod.rs`, `service_and_add_point_to_each_other` |

## 4. Messages and what to do about them

| Message | Means | What to do |
|---|---|---|
| "shop/api is not in the registry: give --port N (a free port of the project's blocks) to add it" | A new id without a port | `porter list shop` shows the blocks; pick a free port there |
| "shop/web already starts with npm run dev; add --replace to write over it" | It is described already | Add `--replace` to change it; repeat every `--env`, `--health` and `--cwd` you want to keep |
| "shop/api is on port 7721: leave out --port, or give 7721. To move it to another port, edit it in the panel" | `--port` differs from the service's | Leave out `--port` |
| "shop/port-7722 is a service of the activity stand: describe it with porter add shop stand port-7722 …" | The id belongs to an activity | Use `porter add` |
| "add takes <project> <activity> <service-id>, for an activity's booked port; for a project's own service use porter service shop/web" | `porter add` with a `project/service` key | Use `porter service` |
| "--id renames only a reserved service: …" | The service is described already, and its logs use the name | Keep the id |
| "--id renames only a service Porter has never started: … has a log under this name (…)" | The daemon started it under this id | Keep the id |
| "--id renames a service of the registry, and shop/x is not there: …" | `--id` on a new service | Leave out `--id` and use the id you want |
| "service id \"web\" already exists in shop (services and open activities share ids)" | The id is taken | Pick another id |
| "give the service as <project>/<service>, as porter list shows it, not \"shop\"" | The key has no `/` | Write `project/service` |
| "say how the service starts: -- <command>..., --container NAME, or --compose FILE --service S" | No target | Add one |
| "port 7722 is already booked by shop/port-7722 (activity stand); pick a free port of the project's blocks" | Another entry has the port | Pick a free port; `porter list` shows the booked ones |
| "shop/old has a log from an earlier service with this id (…); the new one would take it over. Pick another id, or delete that log first" | An earlier service used the id | Pick another id |
| "\"Web\" is not an id: lowercase letters, digits and dashes, starting with a letter or a digit" | A bad `--id` | Write it in lowercase, with dashes |
| "porter cannot edit this part of the registry automatically: the entry defines the anchor &t, which other entries use (*t); …" | A YAML anchor of this entry is used elsewhere | Write the values out instead of `*t`, then run it again |
| "port 7735 is outside the blocks of shop: give the reason in outside_block (--outside-block REASON with porter add or porter service)" | The port is not in the project's blocks | Use a port of the blocks, or give `--outside-block` |

## 5. How it is built

- **Code:** `describe()` in `crates/porter/src/registry/service.rs` decides on the parsed registry and writes through `RegistryDoc::replace_service()` (a described or renamed service, at its place) or `RegistryDoc::add_service_to_project()` (a new one) in `crates/porter/src/registry/doc.rs`, inside `writer::edit`. The command in `crates/porter/src/cli/local.rs` (`service()`) checks for the log with `log_path()` of `crates/porter/src/daemon/supervisor.rs`, the path the daemon writes to. The parser in `crates/porter/src/cli/mod.rs` shares `service_spec()` with `porter add`. The adopt hint reads command lines once, in the CLI, with `command_lines()` in `crates/porter/src/daemon/discovery/process.rs`: the daemon's discovery never reads them. Messages: `crates/porter/src/strings.rs`, module `cli`; the help: module `help`.
- **API / CLI:** `porter service <project>/<service> [--port N] [--id NEW] [--replace] [--title T] [--env K=V]... [--health /path] (--cwd DIR -- <command>... | --container NAME | --compose FILE --service S) [--json]`.
- **Data:** a project's `services` in the registry. The writer changes only the service's own entry: a comment inside that entry goes with it, comments around it stay.
- **Place in C4:** `crates/porter/src/registry/service.rs` in `docs/architecture/c3-components.md`.

## 6. Relations and boundaries

- **Depends on:** the registry writer ([writes.md](writes.md)); `porter adopt` ([adopt.md](adopt.md)) for the reserved services it fills.
- **Feeds:** `porter start` / `stop` / the panel ([live-commands.md](../02-daemon/live-commands.md)), which start what it describes.
- **Out of scope:** an activity's services (`porter add`, [add.md](add.md)); moving a service to another port (the panel's edit sheet); removing a service.

## Key decisions log

| Decision | Choice |
|---|---|
| A command of its own | `porter service <project>/<service>`, not a second form of `porter add`: one key with a slash (as `start`, `stop`, `logs`) against add's three words, so the two never read alike, and each refusal names the other (author, 2026-12-09, POR-47 option 1) |
| Adopt and the command line | adopt prints the observed command as a hint and never writes it: the process on the port is often not the command that was typed (`node …/vite` under `npm run dev`), its paths are pinned to a tool version, its arguments may hold secrets, its environment cannot be read (author, 2026-12-09) |
| Hint: which process | The listener's own command line, not a guessed ancestor: climbing to "the command that was typed" stops at a shell or at the agent itself as often as at `npm run dev` (POR-47, 2026-12-09) |
| `--id` | Now, for a `reserved` service without a log only: a described or started service has logs and a history under its id (author, 2026-12-09) |
| `--replace` | Writes the whole description again, not a merge: one rule, the same as the first description (POR-47, 2026-12-09) |
| Secrets in the hint | The adopt hint masks what may be a secret before printing it, in the text and in `--json` (rule 8): a safer default than printing the user's own command line as it is (coordinator, 2026-12-09, POR-47 review; the author is told) |
| `--outside-block` | Both `porter service` and `porter add` take it, so a port outside the project's blocks never needs a hand edit (POR-47 review, 2026-12-09) |
| A taken port | Named by `describe()` before writing, from the whole registry: the rule `port-duplicate` names whichever entry comes first in the file, possibly the new one (POR-47 review, 2026-12-09) |

## Open questions

- none

## History

| Date | Change |
|---|---|
| 2026-12-09 | Created (POR-47) |
| 2026-12-09 | POR-47 review: anchors used elsewhere, an old log under a new id, the real holder of a taken port, `--outside-block`, the `--id` check, `--replace` repeats `--env`/`--health`/`--cwd`, secrets masked in the adopt hint (rules 3, 8–12) |
