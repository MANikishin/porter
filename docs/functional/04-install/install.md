# Install scripts and the Homebrew formula

**Block:** 04 Install · **Status:** in progress · **Spec:** [2026-11-26-porter-v2-design.md](../../superpowers/specs/2026-11-26-porter-v2-design.md), §12, §12.1 · **Updated:** 2026-12-07

One command puts a checked `porter` binary on the machine, and the same command upgrades it; when a Porter service runs the binary it replaced, the service is installed again, so the daemon restarts on the new version with the overrides it had.

---

## 1. Purpose

Release 1 is unsigned (spec §12.1). A binary a browser downloads is quarantined on macOS and refused; the install script and Homebrew fetch it without that mark. Without the scripts, a user unpacks an archive by hand, has no checksum check, and after an upgrade the daemon keeps running the old version until `porter daemon install` is run again.

## 2. How to use it

| Step | Action | Result |
|---|---|---|
| 1 | `curl -fsSL https://raw.githubusercontent.com/MANikishin/porter/main/packaging/install.sh \| sh` (Windows: `irm …/packaging/install.ps1 \| iex`) | "installed ~/.local/bin/porter (2.0.1)", then "next: run \`porter daemon install\` once to start the daemon at login", and the PATH line to add if the folder is not on PATH |
| 2 | `porter daemon install` | The daemon starts at login ([daemon-install.md](../02-daemon/daemon-install.md)) |
| 3 | The same command as step 1, later | "upgraded … to 2.0.2"; when a Porter service runs that binary, "running \`porter daemon install --keep-env\` again" and that command's own output; `--keep-env` keeps the `PORTER_*` overrides the service had ([daemon-install.md](../02-daemon/daemon-install.md)) |
| — | `brew install manikishin/porter/porter` | The formula's caveats say to run `porter daemon install` once; the service records `<prefix>/opt/porter/bin/porter`, which `brew upgrade` keeps current |

Options of `install.sh` (flags win over the environment): `--version` / `PORTER_VERSION` (`2.0.0` or `v2.0.0`; default the latest), `--dir` / `PORTER_INSTALL_DIR` (default `~/.local/bin`), `PORTER_DOWNLOAD_URL` (the releases base URL, default `https://github.com/MANikishin/porter/releases`; for mirrors and tests). `install.ps1` takes `-Version` and `-InstallDir` the same way; its default folder is `%LOCALAPPDATA%\Programs\porter`.

**What is downloaded.** From `<base>/download/v<version>/`: `porter-<version>-<target>.tar.gz` (Windows `.zip`) and `SHA256SUMS`, the names of the release archive contract (T17a). Targets: `aarch64-apple-darwin`, `x86_64-apple-darwin`, `aarch64-unknown-linux-musl`, `x86_64-unknown-linux-musl`, `x86_64-pc-windows-msvc`. "Latest" is the tag `<base>/latest` redirects to (`…/releases/tag/v<version>`), so no GitHub API call and no API rate limit.

**Upgrading a running daemon.** On macOS and Linux the new binary is copied beside the old one and renamed over it: the running daemon keeps its old file until `porter daemon install` restarts it. On Windows a running `porter.exe` cannot be replaced: the script ends the Porter task first, waits up to 10 s until no `porter.exe daemon run` of that binary is left and the daemon's port (`PORTER_PORT` or 7720) is free, moves the old file aside, puts the new one in and installs the task again. Services keep running meanwhile: ending the task does not end them, measured in both logon types (spec, log row "Windows graceful stop", Checks #116), and the new daemon adopts them. If any step from ending the task to the new file fails, the old file goes back and the task is started again.

**A download cut short.** `install.sh` runs inside `main()`, called on its last line: a connection that drops mid-script leaves a function that is never called (or a syntax error), never half a script run. `install.ps1` runs in a script block, so under `iex` nothing it sets stays in the user's session and a failure is an error the session survives.

**Homebrew formula.** `packaging/homebrew/porter.rb` is a template; for a release, `packaging/homebrew/render-formula.sh <version> SHA256SUMS > Formula/porter.rb` fills the version and the four macOS and Linux sums and the result goes to the tap repository `MANikishin/homebrew-porter`. The formula installs the prebuilt archive (no Rust or Node build); its `test` runs `porter --version`.

## 3. Rules

| # | Rule | Held by |
|---|---|---|
| 1 | The script picks the archive of the detected system and processor, resolves "latest" through the redirect, installs an executable `porter` and leaves no temp file in the folder | `tests/scripts/install-script.test.ts`, "installs the latest release for the detected target and checks its sum", "takes a version with or without v, and picks the Apple silicon archive" |
| 2 | An archive whose SHA-256 differs from `SHA256SUMS`, or has no line there, is refused (exit 1) and nothing is installed; an existing binary stays | "refuses an archive whose checksum does not match and installs nothing", "fails when SHA256SUMS has no line for the archive" |
| 3 | An unknown processor or system stops the script before any download (exit 1) | "stops on an unknown processor or system before downloading" |
| 4 | Upgrading a binary that a Porter service (a file with `MARKER`) runs renames the new file over the old one (a new inode) and re-runs `porter daemon install --keep-env` with the new binary, on macOS and Linux; the entry is matched exactly as `porter daemon install` renders it (the golden files of `crates/porter/tests/fixtures/service_manager/`), also for a folder whose name needs escaping | "upgrades over an existing binary and re-installs its service (…)" |
| 4a | With entries under the old label `org.example.porter`, the new one `io.github.manikishin.porter`, or both, `daemon install --keep-env` runs once; the binary moves the old one (02 Daemon, rule 13) | "re-installs once with entries under … (…)" |
| 5 | A Porter service for another binary (also one whose path merely contains this one), or an unmarked file naming this one, is left alone | "leaves a service that runs another binary alone, and an unmarked file too (Linux)", "… (Darwin)" |
| 6 | No shell rc file is written; the PATH line is printed | "installs the latest release for the detected target and checks its sum" |
| 7 | `install.ps1`: install, checksum refusal, unknown processor and upgrade over an existing binary, as rules 1–3 (run on Linux under pwsh; the Task Scheduler part, the wait and the restore on failure are not covered: checked by hand on Windows, runbook) | the `install.ps1` tests of the same file, skipped where no `pwsh` is on PATH |
| 8 | The rendered formula has the version and each target's sum from `SHA256SUMS`, parses as Ruby, and rendering fails with no output when a sum is missing | "fills the version and each archive sum from SHA256SUMS", "prints nothing and fails when an archive is missing from SHA256SUMS" |
| 9 | A script cut short anywhere downloads nothing, writes nothing and prints nothing; `--help` needs no download, also from standard input | "does nothing when the download is cut short", "prints its help without downloading, also from standard input" |
| 10 | `install.ps1` run through `iex` leaves the session alive after a failure and keeps none of its variables or `$ErrorActionPreference` | "run through iex, leaves the session alive and unchanged, failing or not" |

## 4. Messages and what to do about them

| Message | Means | What to do |
|---|---|---|
| "porter-install: error: checksum mismatch for <archive>: expected …, got …; nothing was installed" | The download is not the file the release lists | Run it again; if it repeats, do not install and report it |
| "porter-install: error: unsupported processor: <arch>" / "unsupported system: <os>" | No build for this machine | Build from source (README) |
| "porter-install: error: cannot download <url>" / "cannot reach <base>/latest …" | Network, a wrong `--version`, or a release without that archive | Check the version on the releases page |
| "porter-install: <dir> is not on your PATH; add this line to your shell's profile …" | The folder is not on PATH | Add the printed line to `~/.zshrc` or `~/.bashrc` |
| "porter-install: a Porter service runs another binary (<file>); left as it is" | The daemon at login runs another copy (for example Homebrew's) | Nothing, or run the printed `daemon install` to switch |
| "porter-install: error: the old daemon (…) still runs 10 s after its task was ended …" / "port 7720 is still held 10 s after the Porter task was ended …" (Windows) | The old daemon did not stop, or another program holds its port; the old binary is back and the task started again | End `porter.exe` in Task Manager or free the port, then run the script again |
| "porter-install: error: the binary is installed, but \`… daemon install\` failed; run it again" | The upgrade worked, the service was not re-installed | Read the error above it; run `porter daemon install` |

## 5. How it is built

- **Code:** `packaging/install.sh` (POSIX sh), `packaging/install.ps1` (Windows PowerShell 5.1 and PowerShell 7), `packaging/homebrew/porter.rb`, `packaging/homebrew/render-formula.sh`.
- **Finding the service:** files with `MARKER` (from `crates/porter/src/service_manager/mod.rs`) in `~/Library/LaunchAgents` or `$XDG_CONFIG_HOME/systemd/user`, and the binary's path in them; on Windows the scheduled task whose description holds the marker and whose action runs the binary. Not the label: it changes at publication (T17c), the marker does not.
- **Place in C4:** outside the binary; the release pipeline publishes what it downloads.

## 6. Relations and boundaries

- **Depends on:** the release archives and `SHA256SUMS` (T17a); [`porter daemon install`](../02-daemon/daemon-install.md), which records Homebrew's `opt` path.
- **Out of scope:** publishing the formula to the tap and the release itself (T17a, T17d); winget (postponed, 2026-12-07); signing (release 3).

## Key decisions log

| Decision | Choice |
|---|---|
| Channels | `curl` script, own Homebrew tap, `cargo install --git`; winget postponed (author, 2026-12-07) |
| Latest version | The redirect of `/releases/latest`, not the GitHub API: no rate limit, no JSON parsing in sh (T17b, 2026-12-07) |
| Install folder | `~/.local/bin` and `%LOCALAPPDATA%\Programs\porter`, no sudo, no PATH or rc edits, the line printed instead (T17b, 2026-12-07) |
| Service after upgrade | Re-run `porter daemon install` only when a marked service names the replaced binary; another binary's service is left alone (T17b, 2026-12-07) |
| Script location | `packaging/` in the repository, fetched from `raw.githubusercontent.com/…/main`; not a release asset, so the archive contract stays as T17a owns it (T17b, 2026-12-07) |
| Windows on Arm | The x64 build, run under emulation; any other processor refused (T17b, 2026-12-07) |
| Overrides on upgrade | The scripts run `porter daemon install --keep-env`, which reads the overrides back from the installed entry (T17b review, coordinator, 2026-12-07) |
| Windows stop before swap | Wait for a condition (no old `daemon run`, port free; 10 s deadline, then fail and restore) instead of a fixed second; services outliving the ended task is cited from "Windows graceful stop", not re-measured (T17b review, coordinator, 2026-12-07) |
| Cut-short downloads | `install.sh` in `main()`, `install.ps1` in `& { }` (T17b review, 2026-12-07) |
| Script tests | A local HTTP server on 7724 with fake archives; `uname` faked; `install.ps1` runs under pwsh on Linux (T17b, 2026-12-07) |

## Open questions

- `cargo install --git` builds without the panel: `web/dist` is not in git and `crates/porter/build.rs` does not run npm.
- The Task Scheduler part of `install.ps1` (ending and re-installing the task) runs only on Windows and has no test.
- The script's `raw.githubusercontent.com/…/main` URL follows `main`, not a release.

## History

| Date | Change |
|---|---|
| 2026-12-07 | First version (T17b) |
| 2026-12-07 | T17b review: `--keep-env` on re-install, exact entry match against the golden renderings, `main()` wrapper, rename-over checked by inode, Windows wait and restore, `iex` safety, the formula without `version` |
| 2026-12-07 | T17b re-review: `installed_env()` in `crates/porter/src/service_manager/mod.rs` returns the first Porter entry (02 Daemon, rule 23); the cut-short test in `tests/scripts/install-script.test.ts` also asserts a non-zero exit inside `main()`; the scripts are unchanged |
