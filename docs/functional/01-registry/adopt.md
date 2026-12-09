# porter adopt

**Block:** 01 Registry · **Status:** done · **Spec:** [2026-11-26-porter-v2-design.md](../../superpowers/specs/2026-11-26-porter-v2-design.md), §5.5 and §6 · **Updated:** 2026-12-09

Registers a project you already have, with the ports it uses right now — and creates the registry on the very first run.

---

## 1. Purpose

Existing projects run on ports chosen long ago, often tool defaults (3000, 5173). Instead of moving them, `adopt` records what is there, so the next bookings avoid them.

## 2. How to use it

| Step | Action | Result |
|---|---|---|
| 1 | Start the project as usual | It listens on its ports |
| 2 | `porter adopt ~/code/demo-app` | `adopted demo-app: block(s) 3000, 5170; ports 3000 node, 5173 vite` |
| 3 | read the hint lines it prints after the result: `porter service demo-app/node -- <command>    (listening now: node node_modules/.bin/vite)`, one per port | Run `porter service` for each, with the command the project is started with ([service.md](service.md)) |
| 4 | add `--json` | `{ "project": { … as in porter list --json }, "created_registry": true\|false, "listening": [ { "key", "port", "cmd": [...] \| null } ], "warnings": [...] }`; `cmd` is the command line of the process on the port with what may be a secret replaced by `***` ([service.md](service.md), rule 8), `null` when this user cannot read it |

Options: `--id` (default: the folder name as a slug, `Demo App` → `demo-app`), `--title` (default: the folder name), `--skip-port N` (repeatable: a port found in the folder that is not to be adopted). The path is stored as `~/…` when it is under your home folder. A folder is "already registered" when its real path (links and `..` resolved) is a project's, however either is spelled.

**First run.** Without a registry, and only once the id, the folder and the ports have passed every check (a refused adopt leaves no registry behind), `adopt` creates `~/.porter/registry.yaml` (or `PORTER_REGISTRY`) first: `allocation: { block_size: 10, first_block: 7600 }` — below Linux's ephemeral range (32768 and up), where the OS hands out ports to outgoing connections — and `avoid` holding Porter's own 7720–7729 and macOS AirPlay's 5000 and 7000.

Exit codes: **0** adopted, **1** refused, **2** never (the registry is created).

## 3. Rules

| # | Rule | Held by |
|---|---|---|
| 1 | Ports are those whose owning process works inside the folder (discovery + classification on real paths); a project nested inside keeps its own | `crates/porter/tests/cli_registry.rs` `adopt_finds_what_listens_in_the_folder_and_creates_the_registry` |
| 2 | One `reserved` service per port, named after its process (`node`, then `node-3001`); blocks = the blocks of the allocation grid (`first_block + k * block_size`) that hold the ports | `crates/porter/tests/adopt.rs` `adopt_registers_listening_ports_and_warns_on_avoid`, `adopt_rounds_ports_down_to_blocks`, `adopt_rounds_to_the_allocation_grid` |
| 3 | An `avoid` port in use is only a warning (spec §5.5) | `adopt_registers_listening_ports_and_warns_on_avoid` |
| 4 | Nothing listening: the next free block by `allocation` | `adopt_with_nothing_listening_gets_the_next_free_block` |
| 5 | A folder already registered (compared by real path), a taken or unusable id: refused, nothing written | `adopt_refuses_known_paths_and_ids`; `crates/porter/tests/cli_registry.rs` `adopt_refuses_a_folder_registered_under_another_spelling` |
| 5a | A port found in the folder that another project holds (in its block or by a service) is refused with a hint; `--skip-port` leaves it out | `adopt_refuses_ports_booked_by_another_project`; unit test `adopt_takes_repeated_skip_ports` |
| 5b | A refused adopt on a first run creates no registry | `a_failed_adopt_creates_no_registry` |
| 6 | The new registry starts at 7600 and avoids 7720–7729, 5000, 7000 | `new_registry_starts_outside_the_ephemeral_range_and_avoids_porter` |
| 7 | The hint names each adopted service and the observed command line, which is never written into the registry (POR-47) | `crates/porter/tests/cli_registry.rs` `adopt_finds_what_listens_in_the_folder_and_creates_the_registry` |

## 4. Messages and what to do about them

| Message | Means | What to do |
|---|---|---|
| "created the registry …" | First run | Nothing |
| "adopted ID: block(s) …; ports …" / "…; nothing listens in the folder right now" | Done | Say how each service starts with `porter service` |
| "next, say how each one starts, with the command you use to start it (Porter sees only the process on the port):" and "  porter service ID/SERVICE -- <command>    (listening now: …)" | The hint: the services are only reserved | Run the line with the command you use (often `npm run dev`, not the `node …` it saw); `--id` gives a better name |
| "warning  port-in-avoid  …" | A port in use is on the avoid list | Nothing required |
| "… is already registered as project …" | The folder is known | `porter list` |
| "project id \"…\" is taken; give another with --id" / "\"…\" is not a usable project id …" | Id problem | `--id` |
| "no folder …" | The path does not exist | Check the path |
| "cannot read which ports are listening: …" | Discovery failed | Retry; report if it repeats |
| "port 3001 is booked by project X — stop it there, or run adopt with --skip-port 3001" | A process in the folder holds a port of another project | Stop it there, or leave the port out with `--skip-port` |
| errors from the rules (`block-overlap`) | A grid block of the new project overlaps a hand-written block of another | Edit by hand |

## 5. How it is built

- **Code:** `adopt()`, `slug()`, `new_registry_text()` in `crates/porter/src/registry/adopt.rs`; finding the listeners and the command in `crates/porter/src/cli/local.rs` (discovery: `crates/porter/src/daemon/discovery.rs`, classification: `crates/porter/src/daemon/classify.rs`); `create()` in `crates/porter/src/registry/writer.rs` makes the first registry under the lock with `create_new`. `crates/porter/src/cli/local.rs`, `crates/porter/src/cli/mod.rs` and `crates/porter/src/strings.rs` are shared by every registry command; which part is this feature's is in [check.md](check.md), section 5 (checked 2026-11-27 at the merge of T4 with T5: this feature's parts are unchanged). The merge with T11 (2026-11-27) added `porter daemon run` to the parser and the usage, the daemon's modules `api` and `daemon` to `strings.rs`, and moved the registry commands' local date to `crates/porter/src/clock.rs`; this command is unchanged. After the merge `daemon` also gained `no_signals()` (the daemon's handlers before its port, 2026-11-27); no message of this command changed. T12 (2026-11-30) added the live commands and `daemon install` / `uninstall` to the parser (with `-n` and `-f`), modules `live` and `service` and the daemon's start, stop, Windows console and failure lines to `strings.rs` (the last in the T12 review, 2026-12-01, with the daemon's "<signal> received: stopping" line); this command is unchanged.
- **CLI:** `porter adopt <path> [--id ID] [--title T] [--json]`.
- **Data:** creates the registry if missing; adds one project.
- **Place in C4:** `docs/architecture/c4-code.md`, section "v2", "Booking".

## 6. Relations and boundaries

- **Depends on:** discovery (T6), [writes.md](writes.md).
- **Feeds:** [book.md](book.md) (blocks), the daemon (planned).
- **Out of scope:** commands of the adopted services (unknown; describe by hand); `porter migrate` for v1 registries (planned).

## Key decisions log

| Decision | Choice |
|---|---|
| First run | `adopt` creates the registry under the lock with `create_new` (coordinator, 2026-11-27) |
| Starting allocation | ~~41000~~ → 7600, below the Linux ephemeral range; `avoid` holds 7720–7729 and 5000/7000 (coordinator, 2026-11-27) |
| Ids, blocks | Folder-name slug; ports rounded down to `block_size` (spec §5.5; coordinator, 2026-11-27) |
| Services | `reserved`, named after the process: the command is unknown |
| Blocks | ~~ports rounded down to a multiple of `block_size`~~ → the allocation grid `first_block + k * block_size` (review, 2026-11-27) |
| A port of another project | Refused with a hint and `--skip-port`, not the raw rule errors (coordinator, 2026-11-27) |

## Open questions

- none

## History

| Date | Change |
|---|---|
| 2026-11-27 | First version (T4) |
| 2026-12-01 | Re-checked at POR-30: `porter migrate` now makes its registry with the same `writer::create()` as a first `adopt`, under the same lock; this command is unchanged |
| 2026-12-01 | POR-30 review: `create()` publishes the first registry with a hard link, so a file made without the lock after its last check is no longer replaced; a Porter home that cannot hold `registry.lock` is reported with the lock file's path. The command itself is unchanged |
| 2026-12-03 | Re-checked at T14: `crates/porter/src/daemon/discovery.rs` re-checks cached non-listening descriptors on macOS every 10 ticks instead of 5; `adopt` reads discovery once, so it is unchanged |
| 2026-12-07 | Re-checked at T17c and its two reviews (`strings.rs` gained or reworded only `service` messages each time): `crates/porter/src/strings.rs` gained only `porter daemon install` messages (module `service`); nothing of this feature changed |
| 2026-12-07 | Checked at T17b: `strings.rs` gained only the `service` message `kept_env` and the `--keep-env` line of the usage; nothing of this feature changed |
| 2026-12-07 | Checked at the T17b re-review: `strings.rs` gained only the `service` messages `kept_port_invalid` and `unreadable_env`; nothing of this feature changed |
| 2026-12-09 | Checked at POR-48: `strings.rs` gained module `help` (each command's help; the usage is built from it), `cli/mod.rs` gained `help_request()` and `Command::Help` names a command; an argument error of this command now prints this command's help instead of the list of every command ([command-help.md](../03-agent/command-help.md)). This command's messages and behaviour are unchanged |
| 2026-12-09 | Checked at the POR-48 review: `cli/mod.rs` now takes long options from `VALUE_OPTIONS` and `FLAG_OPTIONS` (`--lines` joined the first, `-n` stays its short form) and treats a bundle such as `-fh` as help again; this command parses and prints as before ([command-help.md](../03-agent/command-help.md)) |
| 2026-12-09 | POR-47: adopt prints a `porter service` hint line per port with the observed command line (`--json`: `"listening"`), read once by `command_lines()` in `crates/porter/src/daemon/discovery/process.rs`; step 3 and the messages point to [service.md](service.md); the registry it writes is unchanged |
| 2026-12-09 | POR-47 review: the hint and `"listening"` mask secrets (`mask_secrets()` in `crates/porter/src/cli/local.rs`) |
