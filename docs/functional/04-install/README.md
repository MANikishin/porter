# 04 Install

**Updated:** 2026-12-09

How a user gets the `porter` binary onto a machine and keeps it current: the install scripts and the Homebrew formula of release 1 (spec §12.1).

## Features

| Feature | Status | Document |
|---|---|---|
| Install scripts and the Homebrew formula | in progress (scripts and formula done; the release that publishes the archives is T17a) | [install.md](install.md) |

## How the block relates to the others

The block downloads what the release pipeline (T17a, `.github/workflows/`) publishes on GitHub Releases, and hands over to [`porter daemon install`](../02-daemon/daemon-install.md), which the scripts re-run after an upgrade. It adds no command of its own to `porter`.

## Rules shared by the block

- **Only channels that set no quarantine mark** (spec §12.1): `curl`, PowerShell's `Invoke-WebRequest`, Homebrew, `cargo install`. A browser download is documented, not supported: the README gives the `xattr` line.
- **Nothing outside the install folder is written without consent**: no sudo, no administrator rights. The one exception is PATH, and only after a yes (or `--yes` / `-Yes`): one marked block in the profile of the user's shell, or the user PATH on Windows (since 2026-12-09, POR-46; before, the scripts only printed the line).
