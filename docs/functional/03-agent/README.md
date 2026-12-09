# 03 Agent

**Updated:** 2026-12-09

What Porter gives coding agents: one skill file that teaches an agent to take ports from the registry and run its stands through the CLI, instead of guessing a port and starting servers by hand, and a help for every command, which agents and people read to learn it.

## Features

| Feature | Status | Document |
|---|---|---|
| The agent skill `skills/porter/SKILL.md` | done | [agent-skill.md](agent-skill.md) |
| Command help: `porter <command> --help` | done | [command-help.md](command-help.md) |

## How the block relates to the others

The skill adds no behaviour of its own: every step it teaches is a command of [01 Registry](../01-registry/README.md) (`list`, `book`, `add`, `service`, `release`, `history`, `adopt`, `check`) or of [02 Daemon](../02-daemon/README.md) (`start`, `stop`, `status`, `logs`). Those documents describe what the commands do; the skill describes when an agent runs them.

## Rules shared by the block

- **The code is the source of truth for the skill.** Every `porter …` command the skill shows is parsed by the real argument parser, and its cycle is run against the real binary and daemon, by `crates/porter/tests/skill.rs`. A renamed command or option turns that test red, and so does a fenced command block whose language is not sh (it would otherwise be skipped). The walk starts a service right after `porter add` with no retry (POR-31, 2026-12-03).
