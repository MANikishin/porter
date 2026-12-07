# `porter ui`: open the panel

**Block:** 02 Daemon · **Status:** done · **Spec:** [2026-11-26-porter-v2-design.md](../../superpowers/specs/2026-11-26-porter-v2-design.md), §6 · **Updated:** 2026-11-30

Opens the panel, `http://127.0.0.1:7720`, in the default browser.

---

## 1. Purpose

The panel's address is easy to forget, and its port moves with `PORTER_PORT`. One command opens the right one.

## 2. How to use it

| Step | Action | Result |
|---|---|---|
| 1 | `porter ui` | The default browser opens the panel; "opened http://127.0.0.1:7720" |

Without a daemon it exits 3 like the other live commands ([live-commands.md](live-commands.md)) and opens nothing: an address with no daemon behind it would be an empty page.

## 3. Rules

| # | Rule | Held by |
|---|---|---|
| 1 | The opener is `open <url>` on macOS, `xdg-open <url>` on Linux, `cmd /C start "" <url>` on Windows (the empty argument is the window title, so the URL is not taken for one) | `crates/porter/tests/live.rs`, `ui_opens_the_daemon_address` |
| 2 | With the daemon up, the opener gets the daemon's address, `PORTER_PORT` included | `crates/porter/tests/live.rs`, `ui_runs_the_opener_with_the_address` (unix: a fake opener on `PATH`) |
| 3 | Without a daemon: exit 3, no opener run | `crates/porter/tests/live.rs`, `live_commands_exit_3_without_daemon_and_do_nothing` |

## 4. Messages and what to do about them

| Message | Means | What to do |
|---|---|---|
| "opened http://127.0.0.1:7720" | The browser was asked to open the panel | — |
| "cannot open a browser: open http://127.0.0.1:7720 yourself" (exit 1) | The opener is missing or failed (a server without a desktop) | Open the address by hand, or forward the port |
| "daemon is not running — run \`porter daemon install\`" (exit 3) | No daemon | `porter daemon install` |

## 5. How it is built

- **Code:** `ui()` and `opener()` in `crates/porter/src/cli/remote.rs`.
- **Place in C4:** `docs/architecture/c3-components.md`, the `cli/remote.rs` row.

## 6. Relations and boundaries

- **Depends on:** the running daemon, which serves the panel ([daemon-run.md](daemon-run.md)).
- **Out of scope:** the panel itself.

## Key decisions log

| Decision | Choice |
|---|---|
| Daemon check first | `ui` is a live command: no daemon, exit 3, no browser (T12, 2026-11-30) |

## Open questions

- none

## History

| Date | Change |
|---|---|
| 2026-11-30 | First version (T12) |
| 2026-12-07 | Re-checked at T17c: `crates/porter/src/cli/remote.rs` only added the old-label note to `porter status`; `porter ui` unchanged |
| 2026-12-07 | Re-checked at the T17c review: `crates/porter/tests/live.rs` runs `porter` with a home of its own; `ui_runs_the_opener_with_the_address` and the exit-3 test are unchanged |
