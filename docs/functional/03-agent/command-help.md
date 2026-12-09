# Command help

**Block:** 03 Agent · **Status:** done · **Spec:** [2026-11-26-porter-v2-design.md](../../superpowers/specs/2026-11-26-porter-v2-design.md), §6 · **Updated:** 2026-12-09

A person or an agent who does not remember a command asks Porter itself: `porter book --help` says what the command is for, what to type, and shows examples that work.

---

## 1. Purpose

Porter is used by people who are not programmers and by their AI agents. Both learn a command from its help. One global list with every option of every command was too dense to read and gave no examples; a mistake printed that whole list, not the part that mattered.

## 2. How to use it

| Step | Action | Result |
|---|---|---|
| 1 | `porter --help` (or `porter`, `porter help`) | Every command on one line, how to get a command's help, the exit codes |
| 2 | `porter book --help` (or `porter book -h`, `porter help book`) | The command's purpose, usage, arguments, options (one line each), a note when one is needed, examples, its exit codes |
| 3 | `porter book shop` (a mistake) | The message, "missing <activity>", then the help of `book` on stderr; exit 1 |
| 4 | `porter help nope`, `porter nope --help` | "unknown command \"nope\"", then the list of commands on stderr; exit 1 |

Help goes to stdout and exits 0. `--json` does not change it: help is always text. After `porter help`, options are ignored (`porter help book --json` is the help of `book`). The daemon's subcommands share one help: `porter daemon --help`, also `porter daemon install --help`.

## 3. Rules

| # | Rule | Held by |
|---|---|---|
| 1 | Each of the 15 commands answers `--help`, `-h` and `porter help <command>` with the same text, exit 0, nothing on stderr; it starts with `porter <command> — `, holds `usage: porter <command>`, examples and exit codes, and is unlike every other command's | `crates/porter/tests/cli.rs`, `every_command_prints_help_of_its_own`; `crates/porter/src/cli/mod.rs`, `every_command_has_help_of_its_own` |
| 2 | `porter --help` names every command as `porter <command>` and says how to get one command's help | `every_command_prints_help_of_its_own` |
| 3 | `-h` / `--help` anywhere before `--` asks for the command's help, also after another mistake on the line (`porter book --frobnicate --help`) | `help_anywhere_before_the_double_dash_is_the_commands` |
| 4 | After `--` it belongs to the command of `porter add`; as an option's value (`--title --help`) it is that value | `help_that_is_a_value_or_after_the_double_dash_is_not_help`; `crates/porter/tests/cli.rs`, `help_after_the_double_dash_belongs_to_the_command` |
| 5 | An unknown command, with `help` or `--help`, exits 1 with the message and the list of commands | `help_for_an_unknown_command_is_an_error`, `help_for_an_unknown_command_exits_1_with_the_usage` |
| 6 | A mistake in a known command prints that command's help, not the list (also `porter migrate` without its file) | `a_mistake_in_a_command_prints_that_commands_help` |
| 7 | Every example in every help is parsed by the real parser as a call of its own command | `every_example_in_the_help_parses_as_its_command` |
| 8 | For every command and every long option the parser knows (`VALUE_OPTIONS` and `FLAG_OPTIONS` in `crates/porter/src/cli/mod.rs`), the command's help has a row naming the option exactly when the command accepts it (tried on the command's first example); a row for an option the parser does not know fails too | `every_option_a_command_takes_has_a_row_in_its_help` |
| 9 | A bundle of short flags holding `h` (`-fh`) asks for help too; `porter help help` prints the list of commands | `bundled_short_flags_still_ask_for_help`, `help_help_is_the_list` |

## 4. Messages and what to do about them

| Message | Means | What to do |
|---|---|---|
| "unknown command \"nope\"" | The first word is not a Porter command | Pick one from the list printed under it |
| Any argument error of a command (as "missing <activity>") | The line does not match the command's usage | Read the help printed under it and its examples |

## 5. How it is built

- **Code:** the text in `crates/porter/src/strings.rs`, module `help`: one `Topic` per command (summary, usage lines, arguments, options, note, examples, exit codes) in the order of the list; `global()` builds the list from them and `command()` one command's help. `strings::usage()` is the list. The parser in `crates/porter/src/cli/mod.rs` finds a request for help before parsing the rest (`help_request()`), skipping the value of every option that takes one, and returns `Command::Help` with the command or none; `run()` prints it, and on an argument error picks the command's help or the list.
- **API / CLI:** `porter --help`, `porter <command> --help`, `-h`, `porter help [command]`.
- **Data:** none.
- **Place in C4:** `crates/porter/src/cli/mod.rs` in `docs/architecture/c3-components.md`.

## 6. Relations and boundaries

- **Depends on:** the commands of [01 Registry](../01-registry/README.md) and [02 Daemon](../02-daemon/README.md): their documents are the full description; the help is the short one.
- **Feeds:** the agent skill ([agent-skill.md](agent-skill.md)) sends an agent to `porter <command> --help`.
- **Out of scope:** manual pages and shell completion.

## Key decisions log

| Decision | Choice |
|---|---|
| Help of a mistake | A mistake in a known command prints that command's help, not the whole list: the reader needs the one command (POR-48, 2026-12-09) |
| `daemon` subcommands | One help for `daemon install`, `uninstall` and `run`, under the command `daemon` (POR-48, 2026-12-09) |
| Exit codes | Each command's help lists the codes it can return, in its own words; the list gives all five (POR-48, 2026-12-09) |

## Open questions

- none

## History

| Date | Change |
|---|---|
| 2026-12-09 | Created: per-command help (POR-48) |
| 2026-12-09 | POR-48 review: the option test checks each command's own rows (rule 8), `-fh` and `porter help help` (rule 9); the help of `check` and `migrate` names Porter's home, of `logs -f` the exit when the daemon stops |
| 2026-12-09 | POR-47: the help of `service` (15 commands); every option test covers `--replace` and `service`'s `--id` |
| 2026-12-09 | POR-47 review: `--outside-block` rows in the help of `add` and `service`, held by rule 8; the `--replace` note names `--env`, `--health` and `--cwd` |
