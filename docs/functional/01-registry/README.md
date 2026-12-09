# 01 Registry

**Updated:** 2026-12-09

The registry is one YAML file that says which ports belong to which project and how each service is started. This block covers reading it, checking it, showing it and migrating a v1 file into it, all without the daemon. Porter v2, crate `crates/porter/`; the v0.1 TypeScript registry is described in `docs/architecture/c3-components.md`.

## Features

| Feature | Status | Document |
|---|---|---|
| `porter check`: validate the registry | done | [check.md](check.md) |
| `porter list`: what the registry books | done | [list.md](list.md) |
| Writes and hand edits: how the registry is changed | done | [writes.md](writes.md) |
| `porter book`: free ports for an activity | done | [book.md](book.md) |
| `porter add`: how a booked port is started | done | [add.md](add.md) |
| `porter service`: how a project's own service starts | done | [service.md](service.md) |
| `porter release`: an activity into the archive | done | [release.md](release.md) |
| `porter history`: the archive and the notes | done | [history.md](history.md) |
| `porter adopt`: register an existing project | done | [adopt.md](adopt.md) |
| `porter migrate`: a v1 registry → a new v2 registry | done | [migrate.md](migrate.md) |

## How the block relates to the others

The daemon ([02 Daemon](../02-daemon/README.md)) reads the same file through the same parser and rules, and keeps working from the last valid version when an edit breaks it. Components: `docs/architecture/c3-components.md`, section "v2"; the data model: `docs/architecture/c4-code.md`, section "v2".

## Rules shared by the block

- **Where the file is.** `~/.porter/registry.yaml`; `PORTER_HOME` moves the whole folder, `PORTER_REGISTRY` points at another file (`crates/porter/src/paths.rs`, which also holds the plain-path helpers the daemon uses for service folders).
- **Format version 2** is defined by `schema/porter-registry.v2.json`, whose `$id` is the file's raw URL on the public repository (spec §12a). The Rust parser embeds that same file and validates against it, and reads plain YAML values the way js-yaml 3 (inside `ajv-cli`) does, so the two agree on every shared fixture (`tests/ajv-cli-parity.test.ts` runs both over `crates/porter/tests/fixtures/registry/`). The few known differences are deliberate and listed in [check.md](check.md), key decisions log. `schema/port-registry.v1.json` is never changed.
- **Dates are quoted strings** (`"2026-11-26"`). An unquoted date is an error: `ajv-cli` reads YAML through js-yaml 3, which turns it into a date object that the schema rejects, and Porter resolves plain values the same way. Only an exact date or a full date-and-time counts; text that merely starts with a date (`title: 2026-11-26 demo`) is text.
- **Commands that write** (`book`, `add`, `service`, `release`, `adopt`) go through the one writer ([writes.md](writes.md)) and never need the daemon (spec §4).
- **No registry yet** is exit code 2 with "no registry — run \`porter adopt <path>\` or \`porter migrate <v1-file>\`".
