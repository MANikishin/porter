# The agent skill `skills/porter/SKILL.md`

**Block:** 03 Agent · **Status:** done · **Spec:** [2026-11-26-porter-v2-design.md](../../superpowers/specs/2026-11-26-porter-v2-design.md), §9 · **Updated:** 2026-12-03

A coding agent that has the skill books its ports before it starts a server, writes down how its stand starts, starts and stops it through Porter, and releases the ports when the user's setting says so.

---

## 1. Purpose

Agents start dev servers all the time, and without a rule they pick a tool's default port, collide with another project, and leave stands running and ports booked after the task. The skill replaces a hand-written "ports only from the registry" rule in an agent's instructions (spec §9) with a file that ships with Porter and follows its CLI.

## 2. How to use it

Install it once (the skill's own "Install" section): for Claude Code, copy or link `skills/porter` into `~/.claude/skills/porter` or a project's `.claude/skills/porter`; other agents get a line in their rules file that points to the skill. From then on the agent follows it:

| Step | Action | Result |
|---|---|---|
| 1 | `porter list shop --json` | The project's services, blocks and open activities |
| 2 | `porter book shop fix-login --ports 1 --title "login fix stand" --json` | An activity with one booked port |
| 3 | `porter add shop fix-login web --port 7722 -- npm run dev` | The stand's command, on the booked port |
| 4 | `porter start shop/web` | The daemon starts it |
| 5 | `porter stop shop/web`, then `porter release shop fix-login` | The activity moves into the archive; its port is free |
| 6 | `porter history 7722` | What the port was used for |

When to release is read from `settings.release` in the registry: `end-of-task`, `next-task` (release leftovers at the start of the next task), or `manual` (the default: tell the user).

## 3. Rules

| # | Rule | Held by |
|---|---|---|
| 1 | Every `porter …` command the skill shows, in a `sh` block or inline, parses with `porter::cli::parse_args` after its placeholders are filled; a command named without arguments must still be a real command | `crates/porter/tests/skill.rs`, `every_command_in_the_skill_parses` |
| 2 | The `sh walk` blocks, run in order against `porter daemon run` in a temp `PORTER_HOME`, each exit 0: `book` gives a port, `start` makes it listen, `stop` frees it, `release` leaves no open activity, `history` finds it archived | `crates/porter/tests/skill.rs`, `the_skill_walk_books_adds_starts_and_releases` |
| 3 | The skill has the frontmatter a skill loader reads (`name: porter`, a `description`) and names every topic of spec §9, and its walk goes `book → add → start → stop → release → history` | `crates/porter/tests/skill.rs`, `skill_has_frontmatter_and_the_spec_topics` |
| 4 | Every fenced block that shows a `porter` command is a `sh` block, so none is skipped by rules 1 and 2; every placeholder the test knows is used by the skill | `crates/porter/tests/skill.rs`, `every_block_with_porter_is_sh`, `every_command_in_the_skill_parses` |
| 5 | The walk runs `porter start` once, right after `porter add`, with no retry: the daemon finds a service added a moment ago (POR-31) | `crates/porter/tests/skill.rs`, `the_skill_walk_books_adds_starts_and_releases`; `crates/porter/tests/daemon.rs`, `start_and_stop_see_a_service_added_a_moment_ago` |
| 6 | After `porter adopt` the skill tells the agent to describe each adopted service with `porter service` (the command the project is started with, not the observed process), with `--id` for a better name; its lines parse like every other command, with the placeholders `<new-id>` and `<cwd>` (POR-47) | `crates/porter/tests/skill.rs`, rule 1 |

The walk test changes only two things in the skill's lines: `<port>` becomes the port `book` printed, and the command after `--` of `porter add` becomes the test binary in a role that listens on that port.

## 4. Messages and what to do about them

The skill quotes the CLI's messages an agent meets on the way; their meaning is in the feature documents of the commands ([book.md](../01-registry/book.md), [release.md](../01-registry/release.md), [live-commands.md](../02-daemon/live-commands.md)). None is specific to the cycle: `porter start` right after `porter add` finds the new service, since the daemon rereads the registry before it looks a key up.

## 5. How it is built

- **Code:** none in the binary; the skill is `skills/porter/SKILL.md`. Its test is `crates/porter/tests/skill.rs`, a `harness = false` test (its helper role must not print the harness's lines into the service log, as in `crates/porter/tests/live.rs`).
- **API / CLI:** the commands of `crates/porter/src/cli/mod.rs`.
- **Data:** the skill tells the agent to read `settings.release` from the registry file named by `porter check --json`; it never writes the file by hand.
- **Place in C4:** outside the binary; no component in `docs/architecture/c3-components.md`.

## 6. Relations and boundaries

- **Depends on:** the registry commands and the daemon's live commands.
- **Feeds:** the author's agent instructions (plan T18 rewrites them to point at the skill).
- **Out of scope:** a command that prints `settings.release`, and one that restores an archived activity (spec §5.2: the agent re-books and re-adds from `porter history`).

## Key decisions log

| Decision | Choice |
|---|---|
| Keeping skill and test in step | The test reads `SKILL.md` at run time and runs its `sh walk` blocks; no copy of the commands lives in the test (2026-12-01) |
| Reading `settings.release` | From the registry file found by `porter check --json`; the CLI has no command that prints settings (2026-12-01) |
| `start` right after `add` | ~~The skill tells the agent to retry after 2 seconds~~ (replaced below); the daemon rereads the registry only on its tick (2026-12-01) |
| `start` retry, after review | ~~Once a second for up to 10 s, the same in the skill and the walk test, until POR-31 (2026-12-01)~~ (replaced below) |
| `start` right after `add`, POR-31 | No retry: the daemon polls the registry watch before `start` and `stop` look the key up, so the skill and the walk start at once (2026-12-03) |
| Stopping before release | `porter stop` only; when it refuses (not started by porter) or a foreign holder sits on the port, tell the user and leave the activity open — never kill by hand (2026-12-01, review) |

## Open questions

- ~~Should `porter start` (the daemon's `/api/start`) reread the registry before it looks the key up, so `add` → `start` works at once without the retry?~~ Yes, closed by POR-31 (2026-12-03).
- Should `porter list --json` (or another command) print `settings`, so an agent need not read the file?

## History

| Date | Change |
|---|---|
| 2026-12-01 | The skill and its walk test (plan T16) |
| 2026-12-01 | Review fixes: what to do when `porter stop` refuses, the retry wording, the block and placeholder checks |
| 2026-12-03 | POR-31: the retry after `add` removed from the skill and the walk test; the daemon finds a service added a moment ago |
| 2026-12-03 | Checked at the POR-31 review: `crates/porter/tests/daemon.rs` gained a lookup-latency test; rule 5's daemon test is unchanged |
| 2026-12-03 | Checked at the merge of main into POR-31: `crates/porter/tests/daemon.rs` gained POR-34's `EventStream` and Docker log changes; rule 5's `start_and_stop_see_a_service_added_a_moment_ago` is unchanged |
| 2026-12-03 | Checked at the merge of main into POR-35: `crates/porter/tests/daemon.rs` gained POR-35's Docker log tests; rule 5's `start_and_stop_see_a_service_added_a_moment_ago` is unchanged |
| 2026-12-04 | Checked at the T15 review: `crates/porter/tests/daemon.rs` gained `panel_release_refuses_while_a_port_listens`; rule 5's `start_and_stop_see_a_service_added_a_moment_ago` is unchanged |
| 2026-12-05 | Checked at POR-36: `crates/porter/tests/daemon.rs` gained re-adoption stop tests; rule 5's `start_and_stop_see_a_service_added_a_moment_ago` is unchanged |
| 2026-12-05 | Checked at the POR-36 review: `crates/porter/tests/daemon.rs` gained a third re-adoption test and a guard; rule 5's `start_and_stop_see_a_service_added_a_moment_ago` is unchanged |
| 2026-12-07 | Checked at the T17c review: `crates/porter/tests/live.rs` only gave `porter` a home of its own; the skill's commands and their tests are unchanged |
| 2026-12-07 | Checked at T17b: `cli/mod.rs` gained `--keep-env` for `porter daemon install`, which the skill does not use; `crates/porter/tests/skill.rs` passes unchanged |
| 2026-12-09 | Checked at POR-48: `cli/mod.rs` parses `--help` before the rest ([command-help.md](command-help.md)); the skill's commands parse as before, and its introduction points an agent to `porter book --help` |
| 2026-12-09 | Checked at the POR-48 review: `cli/mod.rs` takes long options from `VALUE_OPTIONS` and `FLAG_OPTIONS`; every command of the skill parses as before (`crates/porter/tests/skill.rs`) |
| 2026-12-09 | POR-47: the skill describes adopted services with `porter service` (rule 6); `crates/porter/tests/skill.rs` gained the placeholders `<new-id>` and `<cwd>`; "never hand-edit" names `porter service` |
| 2026-12-09 | Checked at the POR-47 review: `strings.rs` gained the messages of an old log, a taken port and a bad `--id`, `--outside-block` rows in the help of `add` and `service`; `cli/mod.rs` parses `--outside-block` and checks `--id`; `cli/local.rs` masks secrets in adopt's hint; `registry/doc.rs` refuses replacing an entry whose anchor other entries use; `registry/book.rs`'s `add_service()` takes `id_has_log`; the skill gained `--outside-block` and the `--replace` wording; its commands parse as before |
