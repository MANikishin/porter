# porter book

**Block:** 01 Registry · **Status:** done · **Spec:** [2026-11-26-porter-v2-design.md](../../superpowers/specs/2026-11-26-porter-v2-design.md), §5.4 and §6 · **Updated:** 2026-11-27

Gives you free ports for a piece of temporary work (an "activity"), and writes them into the registry so nobody else takes them.

---

## 1. Purpose

An agent or a person needs a few ports for a stand, a demo or a test run. Picking them by eye collides with other projects, with ports in use and with ports the system grabs. `porter book` picks them by one rule and records the booking.

## 2. How to use it

| Step | Action | Result |
|---|---|---|
| 1 | `porter book shop client-stand --ports 2 --title "stand on client data"` | `booked shop/client-stand: 41002, 41003` |
| 2 | add `--json` | `{ "project", "activity", "ports": [...], "blocks_added": [...], "opened": "YYYY-MM-DD" }` |
| 3 | `porter add …` for each port | describes how the stand is started ([add.md](add.md)) |

The activity is written with `opened` = today (local date) and one placeholder per port, `{ port: 41002, id: port-41002, kind: reserved }`, which `porter add` replaces. Without `--title` the title is the activity id.

Exit codes: **0** booked, **1** refused (messages below), **2** no registry.

## 3. Rules

| # | Rule | Held by |
|---|---|---|
| 1 | Ports come from the project's own blocks, lowest first | `crates/porter/tests/book.rs` `book_takes_lowest_free_in_own_blocks` |
| 2 | A port is skipped when it is booked (by any project's service or open activity), in `avoid`, or listening right now | `book_skips_booked_avoid_and_listening` |
| 3 | "Listening" means 127.0.0.1 **or** ::1 answers: a server on ::1 only (Vite on macOS) counts | `book_listening_on_ipv6_only_counts` |
| 4 | Archived activities book nothing: their ports can be booked again | `book_ignores_archived_ports` |
| 5 | Too few free ports: the next free block by `allocation` is added to the project and searched the same way | `book_adds_next_block_by_allocation` |
| 6 | A block that holds an `avoid` port is never handed out (Porter's own 7720–7729 are in `avoid` in a new registry) | `next_block_skips_blocks_that_overlap_avoid` |
| 6a | A new block that yields no free port (all listening) is not kept | `a_new_block_without_a_usable_port_is_not_kept` |
| 6b | The listening probes of a block run in parallel (16 at a time): a probe of a free port can take 400 ms on Windows, and the registry lock is held meanwhile | `book_probes_a_block_in_parallel` |
| 7 | An unknown project, a taken activity id (open or archived), `--ports 0`, an exhausted port range: refused, nothing written | `book_errors`; `crates/porter/tests/cli_registry.rs` `command_errors_exit_1_and_write_nothing` |
| 8 | Without a registry: exit 2 with the hint | `cli_without_registry_exits_2_with_hint` |

## 4. Messages and what to do about them

| Message | Means | What to do |
|---|---|---|
| "booked shop/stand: 41002, 41003" | Done | Use the ports; describe them with `porter add` |
| "new block(s) for the project: 41020" | The project's blocks were full; a block was added | Nothing |
| "no project \"…\" in the registry" | Unknown project id | `porter list`, or `porter adopt <path>` |
| "project … already has an activity \"…\" (open or archived); choose another id" | The id is taken | Another id; `porter history --project P` shows the archived ones |
| "--ports must be at least 1" | `--ports 0` | Ask for at least one |
| "not enough free ports for N: the port range is used up" | No free block is left up to 65535 | Release activities, or lower `allocation.first_block` |
| "no registry — run `porter adopt <path>` or `porter migrate <v1-file>`" (exit 2) | No registry yet | Create one |
| errors from the rules, "the change would make the registry invalid …" | The registry already breaks a rule | `porter check`, fix, retry |

## 5. How it is built

- **Code:** `crates/porter/src/registry/book.rs` (`book()`, `next_free_block()`), the CLI in `crates/porter/src/cli/local.rs`; the probe is `is_listening()` in `crates/porter/src/net.rs`. The write goes through the writer ([writes.md](writes.md)). `crates/porter/src/cli/local.rs`, `crates/porter/src/cli/mod.rs` and `crates/porter/src/strings.rs` are shared by every registry command; which part is this feature's is in [check.md](check.md), section 5 (checked 2026-11-27 at the merge of T4 with T5: this feature's parts are unchanged). The merge with T11 (2026-11-27) changed the shared files for this command only in one place: the local date for `opened` now comes from `today()` in `crates/porter/src/clock.rs`, the same jiff call, shared with the daemon's panel edits. The parser also takes `porter daemon run`, and `strings.rs` gained the daemon's modules `api` and `daemon`; neither changes this command. After the merge `daemon` also gained `no_signals()` (the daemon's handlers before its port, 2026-11-27); no message of this command changed. T12 (2026-11-30) added the live commands and `daemon install` / `uninstall` to the parser (with `-n` and `-f`), modules `live` and `service` and the daemon's start, stop, Windows console and failure lines to `strings.rs` (the last in the T12 review, 2026-12-01, with the daemon's "<signal> received: stopping" line); this command is unchanged.
- **CLI:** `porter book <project> <activity> --ports N [--title T] [--json]`.
- **Data:** adds an activity (and maybe blocks) to the project.
- **Place in C4:** `docs/architecture/c4-code.md`, section "v2", "Booking".

## 6. Relations and boundaries

- **Depends on:** [writes.md](writes.md), [check.md](check.md).
- **Feeds:** [add.md](add.md), [release.md](release.md); `porter start` (planned).
- **Out of scope:** starting anything; bringing an archived activity back is `history` → `book` → `add` (spec §5.2).

## Key decisions log

| Decision | Choice |
|---|---|
| How booked ports are recorded | `reserved` placeholders `port-<n>` in the activity; `add` replaces them in place (coordinator, 2026-11-27) |
| Blocks next to `avoid` | A block holding an `avoid` port is skipped when allocating (coordinator, 2026-11-27) |
| Default title | The activity id |

## Open questions

- none

## History

| Date | Change |
|---|---|
| 2026-11-27 | First version (T4) |
| 2026-12-01 | Re-checked at POR-30: in `crates/porter/src/cli/local.rs`, `migrate()` writes through `writer::create()` instead of its own create-new write; this command is unchanged |
| 2026-12-01 | Re-checked at the POR-30 review: `crates/porter/src/strings.rs` gained the writer's `lock_unusable` message. When Porter's home folder cannot hold `registry.lock`, this command now names the lock file ("cannot use the lock file …") instead of printing the bare system error; nothing else changed |
| 2026-12-03 | Re-checked at T14: `crates/porter/src/net.rs` gained `listening_among()`, the batched probe of the daemon's macOS tick; `book` still probes with `is_listening()`, unchanged |
| 2026-12-03 | Re-checked at the T14 review: `crates/porter/src/net.rs` — `listening_among()` falls back to the blocking connect when a socket cannot be made non-blocking, and its batch test is unix-only; `book` and `is_listening()` are unchanged |
| 2026-12-07 | Re-checked at T17c and its two reviews (`strings.rs` gained or reworded only `service` messages each time): `crates/porter/src/strings.rs` gained only `porter daemon install` messages (module `service`); nothing of this feature changed |
| 2026-12-07 | Checked at T17b: `strings.rs` gained only the `service` message `kept_env` and the `--keep-env` line of the usage; nothing of this feature changed |
| 2026-12-07 | Checked at the T17b re-review: `strings.rs` gained only the `service` messages `kept_port_invalid` and `unreadable_env`; nothing of this feature changed |
| 2026-12-09 | Checked at POR-48: `strings.rs` gained module `help` (each command's help; the usage is built from it), `cli/mod.rs` gained `help_request()` and `Command::Help` names a command; an argument error of this command now prints this command's help instead of the list of every command ([command-help.md](../03-agent/command-help.md)). This command's messages and behaviour are unchanged |
| 2026-12-09 | Checked at the POR-48 review: `cli/mod.rs` now takes long options from `VALUE_OPTIONS` and `FLAG_OPTIONS` (`--lines` joined the first, `-n` stays its short form) and treats a bundle such as `-fh` as help again; this command parses and prints as before ([command-help.md](../03-agent/command-help.md)) |
| 2026-12-09 | Checked at POR-47: `porter service` ([service.md](service.md)) added `service()` to `cli/local.rs`, its parsing (sharing `service_spec()` with `add`) to `cli/mod.rs`, its messages and help to `strings.rs`, `add_service_to_project()` to `registry/doc.rs`; `crates/porter/tests/cli_registry.rs` gained the `service` tests; `book` is unchanged |
| 2026-12-09 | Checked at the POR-47 review: `strings.rs` gained the messages of an old log, a taken port and a bad `--id`, `--outside-block` rows in the help of `add` and `service`; `cli/mod.rs` parses `--outside-block` and checks `--id`; `cli/local.rs` masks secrets in adopt's hint; `registry/doc.rs` refuses replacing an entry whose anchor other entries use; `registry/book.rs`'s `add_service()` takes `id_has_log`; `book` and its tests are unchanged (`crates/porter/tests/book.rs` passes `false` to `add_service()`) |
