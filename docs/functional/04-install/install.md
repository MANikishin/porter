# Install scripts and the Homebrew formula

**Block:** 04 Install · **Status:** in progress · **Spec:** [2026-11-26-porter-v2-design.md](../../superpowers/specs/2026-11-26-porter-v2-design.md), §12, §12.1 · **Updated:** 2026-12-09

One command puts a checked `porter` binary on the machine, offers to put its folder on PATH, and ends with numbered next steps; the same command upgrades it, and when a Porter service runs the binary it replaced, the service is installed again, so the daemon restarts on the new version with the overrides it had.

---

## 1. Purpose

Release 1 is unsigned (spec §12.1). A binary a browser downloads is quarantined on macOS and refused; the install script and Homebrew fetch it without that mark. Without the scripts, a user unpacks an archive by hand, has no checksum check, and after an upgrade the daemon keeps running the old version until `porter daemon install` is run again.

## 2. How to use it

| Step | Action | Result |
|---|---|---|
| 1 | `curl -fsSL https://raw.githubusercontent.com/MANikishin/porter/main/packaging/install.sh \| sh` (Windows: `irm …/packaging/install.ps1 \| iex`) | "installed ~/.local/bin/porter (2.0.1)"; if the folder is not on PATH, "Add Porter to your PATH so you can type \`porter\`? [Y/n]"; then the numbered **Next steps**, the last lines printed (below) |
| 2 | Answer `y` or press Enter | macOS and Linux: one marked block is appended to the profile of your shell ("added … to your PATH in ~/.zshrc"); Windows: the folder goes into your user PATH and into the open window's, so `porter` works there at once. `n`: nothing is changed and step 1 of the next steps is the line to add by hand |
| 3 | `porter daemon install` (in a new terminal window on macOS and Linux) | The daemon starts at login ([daemon-install.md](../02-daemon/daemon-install.md)) |
| 4 | The same command as step 1, later | "upgraded … to 2.0.2"; when a Porter service runs that binary, "running \`porter daemon install --keep-env\` again" and that command's own output, and the daemon step of the next steps says "Porter already runs in the background and was restarted on 2.0.2"; `--keep-env` keeps the `PORTER_*` overrides the service had ([daemon-install.md](../02-daemon/daemon-install.md)) |
| — | `brew install manikishin/porter/porter` | The formula's caveats say to run `porter daemon install` once; the service records `<prefix>/opt/porter/bin/porter`, which `brew upgrade` keeps current |

Options of `install.sh` (flags win over the environment): `--version` / `PORTER_VERSION` (`2.0.0` or `v2.0.0`; default the latest), `--dir` / `PORTER_INSTALL_DIR` (default `~/.local/bin`), `--yes` / `PORTER_INSTALL_MODIFY_PATH=yes` (add the folder to PATH without asking), `--no-modify-path` / `PORTER_INSTALL_MODIFY_PATH=no` (never change PATH, print the line instead), `PORTER_DOWNLOAD_URL` (the releases base URL, default `https://github.com/MANikishin/porter/releases`; for mirrors and tests). Any other value of `PORTER_INSTALL_MODIFY_PATH` stops the script before it downloads. `install.ps1` takes `-Version`, `-InstallDir`, `-Yes` and `-NoModifyPath` the same way; its default folder is `%LOCALAPPDATA%\Programs\porter`.

**Adding the folder to PATH.** Only when the folder is not on PATH already, and only with consent: the answer to the question (an empty answer is the default yes), `--yes`, or `PORTER_INSTALL_MODIFY_PATH=yes`. `install.sh` reads the answer from `/dev/tty`, since under `curl | sh` standard input is the script; with no terminal (CI, a pipe into a log, `ssh` without `-t`) it asks nothing and changes nothing. Where it writes, by `$SHELL`:

| `$SHELL` | File | What is appended |
|---|---|---|
| zsh | `$ZDOTDIR/.zshrc`, or `~/.zshrc` | a blank line, the marker `# Added by the Porter installer: puts \`porter\` on your PATH.`, and `export PATH="<dir>:$PATH"` (single quotes when the folder's name holds `"`, `$`, a backtick or `\`) |
| bash on Linux | `~/.bashrc` | the same |
| bash on macOS | the first of `~/.bash_profile`, `~/.bash_login`, `~/.profile` that exists, else a new `~/.bash_profile` | the same. Terminal starts bash as a login shell, which reads only the first of these files: a new `~/.bash_profile` would hide an existing `~/.profile` |
| fish | `$XDG_CONFIG_HOME/fish/conf.d/porter.fish` (default `~/.config/…`) | the marker and `if not contains -- '<dir>' $PATH; set -gx PATH '<dir>' $PATH; end`, on four lines |
| anything else, or empty | nothing | the next steps print the line to add to "your shell's profile" |

The block is added once: a file holding the marker, or a line of the user's own that is not a comment, mentions PATH and names the folder (as an absolute path, under `$HOME`, `${HOME}` or `~`), counts as done; the script then says "~/.zshrc already adds … to your PATH". To undo, delete the marker line and the line(s) under it. `install.ps1` asks with `Read-Host` (it works under `irm | iex`; a non-interactive session throws, which counts as no answer) and, with a yes, puts the folder first in the user PATH: read from and written to `HKCU\Environment` as `REG_EXPAND_SZ`, so `%USERPROFILE%\…` entries stay unexpanded, which `[Environment]::SetEnvironmentVariable` would not keep; no administrator rights. It also puts the folder first in the open session's `$env:Path`. An entry already in the user PATH, compared after expanding `%VAR%`, ignoring case and a trailing `\`, is not added again; when only the open session lacks it, the session gets it without a question.

**Next steps.** The last lines printed, numbered, after everything else, so the daemon is never mentioned before PATH is sorted:

```text
Next steps:
  1. Open a new terminal window (or run: source ~/.zshrc)
  2. Run: porter daemon install   (starts Porter now and at every login)
  3. Open http://127.0.0.1:7720 in your browser
```

Step 1 is "Open a new terminal window" when the profile was changed now or before; "Add Porter to your PATH: add this line to ~/.zshrc, then open a new terminal window:" with the line under it when it was not (fish: `fish_add_path '<dir>'`); absent when the folder was on PATH. On Windows the open window already has the folder, so step 1 appears only when the user declined (with the `[Environment]::SetEnvironmentVariable` line). The daemon step is "Porter already runs in the background and was restarted on <version>" when the script re-installed a service, or "A Porter service runs another copy of porter (…); to switch it to this one, run: porter daemon install". The panel's port is `PORTER_PORT` when set, else 7720.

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
| 6 | Without consent no shell profile and no user PATH is written: no terminal, `n`, any other answer, Ctrl-D, `--no-modify-path` / `-NoModifyPath` (which win over `PORTER_INSTALL_MODIFY_PATH=yes`), `PORTER_INSTALL_MODIFY_PATH=no`, a non-interactive PowerShell; the line to add is printed as step 1 instead, and a shell read back from it finds `porter` | "installs the latest release for the detected target and checks its sum", "asks, and \"n\" leaves every profile alone" (also "no", "later", Ctrl-D), "--no-modify-path: does not ask and writes nothing" and its two siblings, "fish without consent prints its own line", the `install.ps1` tests "installs the latest release and checks its sum", "asks, and \"n\" changes nothing", "-NoModifyPath wins over PORTER_INSTALL_MODIFY_PATH=yes and asks nothing" |
| 7 | `install.ps1`: install, checksum refusal, unknown processor and upgrade over an existing binary, as rules 1–3 (run on Linux under pwsh; the Task Scheduler part, the wait and the restore on failure are not covered: checked by hand on Windows, runbook) | the `install.ps1` tests of the same file, skipped where no `pwsh` is on PATH |
| 8 | The rendered formula has the version and each target's sum from `SHA256SUMS`, parses as Ruby, and rendering fails with no output when a sum is missing | "fills the version and each archive sum from SHA256SUMS", "prints nothing and fails when an archive is missing from SHA256SUMS" |
| 9 | A script cut short anywhere downloads nothing, writes nothing and prints nothing; `--help` needs no download, also from standard input | "does nothing when the download is cut short", "prints its help without downloading, also from standard input" |
| 10 | `install.ps1` run through `iex` leaves the session alive after a failure and keeps none of its variables or `$ErrorActionPreference`; a success with consent leaves the folder on that session's PATH | "run through iex, leaves the session alive and unchanged, failing or not" |
| 11 | With consent (a yes, an empty answer, `--yes`, `PORTER_INSTALL_MODIFY_PATH=yes`) `install.sh` appends the block to the file of the table above for zsh, `ZDOTDIR`, bash on Linux and on macOS (each existing-file case), fish; a shell that reads the file finds `porter`, also for a folder whose name needs quoting; any other `$SHELL` gets no file | "asks, and \"y\" adds the folder to ~/.zshrc once" (also "", "Yes"), "--yes with … writes …", "zsh with ZDOTDIR writes the .zshrc there", "fish gets a file of its own in conf.d", "--yes with an unknown shell (…) writes nothing and prints the line", "PORTER_INSTALL_MODIFY_PATH=yes consents without a terminal", "a folder whose name needs quoting is written so a shell reads it back" |
| 12 | The block is never added twice: a second run, or a PATH line the user wrote for the folder, leaves the file as it is; a file without a final newline gets one before the block | "run twice, the profile holds one block, and the second run says so", "a line the user wrote (…) counts as done", "a folder whose name needs quoting …" |
| 13 | `install.ps1` with consent puts the folder first in the user PATH once, keeping the other entries as written (`%VAR%` unexpanded), and first in the session's PATH; a folder already in the user PATH (as `%VAR%`, in another case, with a trailing `\`) is not added again, and the session gets it without a question | "-Yes adds the folder to the user PATH once, and to this session", "PORTER_INSTALL_MODIFY_PATH=yes adds …", "an empty user PATH becomes the folder alone", "asks, and \"y\" adds the folder" (also ""), "a folder already in the user PATH (…) is not added again; this session gets it" |
| 14 | The numbered next steps are the last lines; the PATH step, when there is one, comes first, and nothing names `porter daemon install` before it; a re-installed service replaces the daemon step with "restarted on <version>"; a folder already on PATH asks nothing and starts the steps with the daemon | "the daemon is never mentioned before the PATH is sorted", "a folder already on PATH: nothing is asked, and the steps start with the daemon", "upgrades over an existing binary and re-installs its service (…)", "leaves a service that runs another binary alone, …", and every test that reads `nextSteps` |
| 15 | A `PORTER_INSTALL_MODIFY_PATH` other than `yes` or `no` stops either script before any download | "refuses a PORTER_INSTALL_MODIFY_PATH that is not yes or no, before downloading" (both scripts) |

## 4. Messages and what to do about them

| Message | Means | What to do |
|---|---|---|
| "porter-install: error: checksum mismatch for <archive>: expected …, got …; nothing was installed" | The download is not the file the release lists | Run it again; if it repeats, do not install and report it |
| "porter-install: error: unsupported processor: <arch>" / "unsupported system: <os>" | No build for this machine | Build from source (README) |
| "porter-install: error: cannot download <url>" / "cannot reach <base>/latest …" | Network, a wrong `--version`, or a release without that archive | Check the version on the releases page |
| "Add Porter to your PATH so you can type \`porter\`? [Y/n]" | The folder is not on PATH | Press Enter (or `y`) to add it; `n` to add it yourself later |
| "porter-install: added <dir> to your PATH in ~/.zshrc" | The block was appended | Open a new terminal window, or run the `source` line of step 1 |
| "porter-install: ~/.zshrc already adds <dir> to your PATH" | An earlier run, or you, already added it; this window was opened before | Open a new terminal window |
| "1. Add Porter to your PATH: add this line to …" | You answered no, there is no terminal, or the shell is not zsh, bash or fish | Add the printed line to that file, then open a new terminal window |
| "porter-install: error: PORTER_INSTALL_MODIFY_PATH must be yes or no, not '…'" | A misspelt value | Set `yes` or `no`, or unset it |
| "porter-install: a Porter service runs another binary (<file>); left as it is" | The daemon at login runs another copy (for example Homebrew's) | Nothing, or run the printed `daemon install` to switch |
| "porter-install: error: the old daemon (…) still runs 10 s after its task was ended …" / "port 7720 is still held 10 s after the Porter task was ended …" (Windows) | The old daemon did not stop, or another program holds its port; the old binary is back and the task started again | End `porter.exe` in Task Manager or free the port, then run the script again |
| "porter-install: error: the binary is installed, but \`… daemon install\` failed; run it again" | The upgrade worked, the service was not re-installed | Read the error above it; run `porter daemon install` |

## 5. How it is built

- **Code:** `packaging/install.sh` (POSIX sh), `packaging/install.ps1` (Windows PowerShell 5.1 and PowerShell 7), `packaging/homebrew/porter.rb`, `packaging/homebrew/render-formula.sh`.
- **Tests of the question:** `tests/scripts/with-tty.py` runs the script on a new pseudo-terminal and types the answer when the question shows (BSD `script` ends its input before the script asks). Every other run of the tests starts in a session of its own, without a controlling terminal, so no test ever asks on the terminal it was started from. `install.ps1` reads and writes the user PATH through `Get-PorterInstallUserPath` and `Set-PorterInstallUserPath`, defined only when the caller has not defined them: the tests define both over a temp file, so no test touches a real user PATH (on Linux .NET would not keep one anyway).
- **Finding the service:** files with `MARKER` (from `crates/porter/src/service_manager/mod.rs`) in `~/Library/LaunchAgents` or `$XDG_CONFIG_HOME/systemd/user`, and the binary's path in them; on Windows the scheduled task whose description holds the marker and whose action runs the binary. Not the label: it changes at publication (T17c), the marker does not.
- **Place in C4:** outside the binary; the release pipeline publishes what it downloads.

## 6. Relations and boundaries

- **Depends on:** the release archives and `SHA256SUMS` (T17a); [`porter daemon install`](../02-daemon/daemon-install.md), which records Homebrew's `opt` path.
- **Out of scope:** removing the PATH block on uninstall (the README says which lines to delete); publishing the formula to the tap and the release itself (T17a, T17d); winget (postponed, 2026-12-07); signing (release 3).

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
| PATH | The scripts offer to add the folder to PATH, default yes, and change nothing without consent; replaces the "no PATH or rc edits, the line printed instead" part of "Install folder" (author, after getting lost after `irm \| iex` on Windows, 2026-12-09; POR-46) |
| Asking under `curl \| sh` | `/dev/tty`, since standard input is the script; no terminal means no question and no change, rather than a default yes (POR-46, 2026-12-09) |
| Profile per shell | By `$SHELL`: `.zshrc`; `.bashrc` on Linux; on macOS the first existing of `.bash_profile`, `.bash_login`, `.profile` (bash as Terminal's login shell reads only that one), else a new `.bash_profile`; fish's `conf.d/porter.fish`; any other shell is printed the line (POR-46, 2026-12-09) |
| Windows user PATH | Through `HKCU\Environment` as `REG_EXPAND_SZ` plus a dummy user variable to broadcast the change, not `[Environment]::SetEnvironmentVariable('Path', …, 'User')`, which stores the expanded `REG_SZ`; the folder goes first, as in the old printed line (POR-46, 2026-12-09) |
| Next steps | Numbered, last, the PATH step first; one plain ASCII line each (no em dash, for Windows PowerShell 5.1 consoles) (POR-46, 2026-12-09) |
| Opt-outs | `--yes` / `-Yes`, `--no-modify-path` / `-NoModifyPath`, `PORTER_INSTALL_MODIFY_PATH=yes\|no`; the flags win; another value is an error before downloading (POR-46, 2026-12-09) |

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
| 2026-12-09 | POR-46: the scripts offer to add the folder to PATH (a marked profile block on macOS and Linux, the user PATH and the session on Windows) and end with numbered next steps; rules 6 and 10 changed, rules 11–15 added, key decisions "PATH" and five more |
