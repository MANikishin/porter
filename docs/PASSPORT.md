# Project passport

**Updated:** 2026-12-05

A one-page summary of Porter. Details are linked, not repeated.

## Purpose

People who build software with AI agents run many projects on one computer at once: dev servers, databases, tunnels, previews. Each tool grabs its default port, agents start servers wherever they like, and the usual result is "port already in use", a server nobody remembers starting, or two projects fighting over the same port.

Porter gives those projects one place that answers three questions: **which ports belong to which project** (a registry file), **what is actually running right now** (live discovery), and **how to start, stop and watch a project's services** without remembering the commands (a small panel).

## Audience

The primary audience is people **without a technical background who make projects with AI** — they should be able to use Porter without knowing what `lsof` or a process group is. The second audience is developers juggling many local projects. AI coding agents are users too: they read and edit the registry, so its format must stay simple, documented and machine-checkable.

## Status

| | |
|---|---|
| Version | v2 in development on `main` (`porter 2.0.0-dev`): one native Rust binary, the CLI and the daemon. v0.1, the Node.js tool, is tagged `v0.1.0-node-legacy`; its code was removed from the tree in T19 (2026-12-05) |
| Platform | macOS, Linux, Windows |
| State | Plan [2026-11-26-porter-v2.md](superpowers/plans/2026-11-26-porter-v2.md) in progress; the release pipeline (T17) is still open; the public identity is decided (2026-12-07) |
| License | [MIT](../LICENSE) |
| Documentation | English; this foundation created 2026-11-26 |

## What exists

- A YAML **port registry**, format version 2 (`schema/porter-registry.v2.json`): projects, port blocks, activities with an archive, notes. Registry commands work without a daemon — `check`, `list`, `book`, `add`, `release`, `history`, `adopt`, `migrate` (from v0.1's format 1) — and write through one locked writer that keeps comments and formatting.
- A **daemon** (`porter daemon run`) that reads sockets and processes in-process every 2 s, follows Docker through Engine API events, starts and stops services, re-adopts them after its own restart, rotates and streams their logs, measures CPU and RAM while the panel is open, and serves an HTTP API on loopback with protection against requests from other websites. Live commands: `status`, `start`, `stop`, `logs`, `ui`.
- A **web panel** (React + shadcn/ui), embedded in the binary: a narrow column next to an editor, installable as an app, with registry edits.
- **Autostart** through the OS service manager: launchd, `systemd --user`, Task Scheduler (`porter daemon install`).
- An **agent skill** (`skills/porter/SKILL.md`) for AI coding agents.
- Tests: Rust unit and integration tests with live processes on three OSes, panel unit tests, Playwright end-to-end against the Rust daemon.

How it is built: [docs/architecture/](architecture/README.md). Features: [functional/README.md](functional/README.md).

## Known limitations

- **Installation from source only**, with Rust and Node.js (to build the panel) — too technical for the primary audience until release binaries exist (plan T17).
- **Personal data in the repository's history and the v1 schema.** The v0.1 code with its personal defaults and captured fixtures is gone from the tree (T19), but the git history of v0.1 still holds the author's user name, home paths and names of private projects, and the immutable v1 schema keeps its `$id` on the author's site. Before the repository is opened to the public, the history is replaced — a new repository with a single initial commit, or a rewrite with `git filter-repo` (spec §12a). After that, `trailerSince` of the documentation audit is set to the first commit of the new history. Decided 2026-12-07: the name `MANikishin/porter` stays, the repository behind it is a new one with a two-commit history, and the current repository is renamed `porter-private` and kept private. The steps are prepared (T17d): `scripts/publish/new-history.ts` and the runbook [2026-12-07-publication.md](superpowers/plans/2026-12-07-publication.md).
- Windows: a crashed daemon is restarted only at the next logon (spec open question 5).
- **Old-label checks are temporary.** `porter daemon install` / `uninstall` and `porter status` look for a daemon left under the placeholder label `org.example.porter` (`LEGACY_SERVICE_LABEL_STEMS`). Drop the check from `status` in a later release, once installs from before 2026-12-07 are gone; install and uninstall may keep it longer.
- **The v2 schema URL resolves only after publication.** Its `$id` is a raw URL of the public repository, which is private until it is opened from a new history (spec §12a).

## Open questions

The direction questions of v0.1 (product form, registry location and format, interface language, distribution) are answered by the [v2 spec](superpowers/specs/2026-11-26-porter-v2-design.md): a CLI with a daemon and a web panel in one Rust binary on three OSes, `~/.porter/registry.yaml` in format 2, English, release binaries with Homebrew, winget and `cargo install`. Open now (the spec's "Open questions"):

1. **Public identity** — decided 2026-12-07: repository `MANikishin/porter`, service label `io.github.manikishin.porter`, schema and tap from the same owner (`crates/porter/src/identity.rs`). Still open: the crates.io package name (`porter` is taken) and the winget id. The name is kept, the repository behind it is new: at publication the current one becomes the private archive `porter-private` (question 3).
2. **Code signing** of release binaries for macOS and Windows.
3. **Publication** — decided (author, 2026-12-07): Porter is published as `MANikishin/porter`, a new repository with a new history; the current repository becomes the private archive `porter-private`. Prepared, not done: [runbook](superpowers/plans/2026-12-07-publication.md). Open: the identity of the public commits.
4. **Restart of a crashed daemon on Windows.**

## Where to look next

- [README.md](../README.md) — install and run Porter.
- [CONTRIBUTING.md](../CONTRIBUTING.md) — how to contribute.
- [DOCUMENTING.md](DOCUMENTING.md) — where every kind of document goes.
- [functional/README.md](functional/README.md) — feature tree.
