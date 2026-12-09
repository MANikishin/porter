# `porter daemon install` / `uninstall`: the daemon at login

**Block:** 02 Daemon · **Status:** done · **Spec:** [2026-11-26-porter-v2-design.md](../../superpowers/specs/2026-11-26-porter-v2-design.md), §10, §12 · **Updated:** 2026-12-07

The only setup step after installing the binary: the operating system then starts the daemon at login and restarts it if it crashes.

---

## 1. Purpose

The daemon is always on, also when the panel is closed (spec §4). Without a service manager it lives only as long as the terminal that runs `porter daemon run`, and the live commands answer "daemon is not running".

## 2. How to use it

| Step | Action | Result |
|---|---|---|
| 1 | `porter daemon install` | The daemon is registered and started now: "installed io.github.manikishin.porter as a launchd agent (…/Library/LaunchAgents/io.github.manikishin.porter.plist); it starts at login and now". A daemon Porter installed under an older label (the placeholder `org.example.porter`) is stopped and removed first |
| 2 | `porter status` | Answers: the daemon runs |
| 3 | `porter daemon install` again (after an upgrade) | Porter's own registration is replaced and the daemon restarted |
| 3a | `porter daemon install --keep-env` | The same, but `PORTER_HOME`, `PORTER_REGISTRY` and `PORTER_PORT` this shell leaves unset keep the values of the entry already installed, under the current label or, right after the label change, an older one: "kept PORTER_PORT from the installed entry". The install scripts run this after an upgrade. A Windows task carries no environment, so on Windows it does what `install` does |
| 4 | `porter daemon uninstall` | The daemon is stopped and unregistered, under the current label and any older one; services it started keep running |

What gets installed, per platform (the label stem comes from `crates/porter/src/identity.rs`: `io.github.manikishin.porter`):

| Platform | What | Where |
|---|---|---|
| macOS | a launchd agent, loaded with `launchctl bootstrap gui/<uid>` | `~/Library/LaunchAgents/<label>.plist` |
| Linux | a `systemd --user` unit, enabled for `default.target` | `$XDG_CONFIG_HOME/systemd/user/<label>.service` (`~/.config` by default) |
| Windows | a Task Scheduler task "at logon" for this user | the task `\<label>` |

**Which binary is recorded.** The path of the `porter` that runs `install`, with links resolved. Under Homebrew that is a folder per version (`<prefix>/Cellar/porter/<version>/bin/porter`), which `brew upgrade` and `brew cleanup` delete; install records `<prefix>/opt/porter/bin/porter` instead, the link Homebrew moves to each new version, when it leads back to the same binary. The install script re-runs `install` after an upgrade by itself (README, "Install").

`PORTER_HOME`, `PORTER_REGISTRY` and `PORTER_PORT` set when you run `install` are written into the agent or unit, as absolute paths. A Windows task gets the user's environment instead: install says to set them with `setx`.

**Console windows (Windows).** No service and no command the daemon runs for itself (`docker compose`) opens a console window. A daemon without a console (the logon task's) gives each a console without a window; a daemon started from a terminal shares the terminal's console with its services and never leaves it. Known limitation: when a service's leader process has exited but its children still hold the port, there is no console left to send `CTRL_BREAK` into, so the stop ends the service's job after the 5 s grace.

**A label change.** The daemon used to be installed under the placeholder label `org.example.porter`; the label is `io.github.manikishin.porter` since 2026-12-07. Both run the same daemon on the same port, so `porter daemon install` goes in this order:

1. The new place is checked: a foreign file or task there is refused before anything else is touched.
2. Porter's own service under an older label is stopped, and its file or task is removed only once the stop is confirmed. launchd: `launchctl print` is asked every 200 ms, up to 10 s, until it answers "Could not find service"; systemd: after `disable --now`, `is-active` answers `inactive`, `failed` or `unknown`. A job still there is an error, and so is any other failure of the question (no GUI session, no user bus): the file stays, so `porter status` still notes it.
3. Install waits up to 10 s for the daemon's port (the `PORTER_PORT` of this install, or 7720) to be released. If the old daemon still holds it, install stops with an error naming the holder, and the new service is not started. A reinstall under the same label does not wait for the port: its own `bootout` stops the old copy, and if the new one starts before the port is free it exits 4 and launchd starts it again after its 30 s throttle (`KeepAlive`), systemd after its restart delay.
4. The new service is installed and started.

A failure after step 2 still prints which old service was removed, then the error, then "run \`porter daemon install\` again". A file or task under an older label that Porter did not write is somebody else's and is left alone. The new entry takes `PORTER_HOME`, `PORTER_REGISTRY` and `PORTER_PORT` from the shell that runs install, not from the old entry. `porter daemon uninstall` removes both. `porter status` prints a note on stderr while Porter's service under an older label is left (human view only, also after "daemon is not running"; not on Windows, where the check would cost a `schtasks` query on every `status`). The older labels are listed in `LEGACY_SERVICE_LABEL_STEMS` of `identity.rs`.

**Restarts.** A crash restarts the daemon; a clean stop does not. A daemon whose port is held by another process exits 4, which a restart cannot fix: systemd does not restart on 4 and stops after 5 starts in 5 minutes; launchd cannot exclude an exit code, so it waits 30 s between restarts. **Windows: no automatic restart after a crash; the daemon starts again at the next logon** (Task Scheduler's restart-on-failure covers a task that fails to launch, not a process that exits with an error: measured on windows-latest, a task that exited 1 ran once in 80 s, Checks #122; spec open question 5).

## 3. Rules

| # | Rule | Held by |
|---|---|---|
| 1 | The agent, unit and task match their golden files | `crates/porter/tests/service_manager.rs`, `launchd_plist_contents`, `systemd_unit_contents`, `task_scheduler_xml_contents` |
| 2 | Paths with spaces, `&`, `"`, `%`, `$`, `<`… are escaped for each format | `crates/porter/tests/service_manager.rs`, `awkward_values_are_escaped`; on macOS also `rendered_plist_is_valid_for_plutil` |
| 3 | A file or task at Porter's place that Porter did not write is never overwritten or removed; the error names it and nothing is run | `crates/porter/tests/service_manager.rs`, `install_refuses_a_foreign_file_and_names_it` |
| 4 | Install writes, then (re)loads: launchd boots out an older copy first; systemd reloads, enables and restarts; Task Scheduler creates from UTF-16 XML and runs | `launchd_install_writes_the_agent_then_bootstraps_it`, `systemd_install_enables_and_restarts_the_unit`, `task_install_creates_and_runs_the_task`, `task_xml_file_is_utf16` |
| 5 | A failed command is an error with its output; uninstall without an install says so | `a_failed_bootstrap_is_an_error_with_its_output`, `uninstall_without_an_install_says_so` |
| 6 | For real: install, the daemon answers, install again, uninstall, the port is free (CI runners only) | `crates/porter/tests/service_manager.rs`, `install_uninstall_roundtrip` |
| 7 | A taken port is exit 4, which systemd does not restart on | `crates/porter/tests/daemon.rs`, `daemon_refuses_taken_port_with_holder`; the unit's golden file |
| 8 | Windows: a daemon with no console stops a service gracefully in under 3 s, and the service has no console window | `crates/porter/tests/daemon.rs`, `windows_stop_is_graceful_and_windowless_without_a_console` |
| 9 | Windows: a daemon started with a console of its own (as a logon task starts it) leaves it and says so in `daemon.log` | `crates/porter/tests/daemon.rs`, `windows_daemon_leaves_a_console_made_for_it` |
| 10 | Windows: a daemon that keeps its console (started from a terminal whose shell has since exited) still ends cleanly (exit 0) on Ctrl+Break, also after stopping a service | `crates/porter/tests/daemon.rs`, `windows_daemon_keeps_its_console_after_a_stop`, `windows_daemon_ends_cleanly_on_ctrl_break` |
| 11 | Windows: the task is not restarted after its process exits 1 (measured over one restart interval) | `crates/porter/tests/service_manager.rs`, `task_restart_on_failure_after_a_failing_exit` |
| 12 | A failed `launchctl bootstrap` right after `bootout` is tried three times; a task list that cannot be read is an error, never "not installed" | `bootstrap_is_retried_after_bootout`, `an_unreadable_task_list_is_an_error` |
| 13 | Install removes Porter's own service under an older label before it starts the new one (launchd, systemd, Task Scheduler), and says it is gone | `launchd_install_removes_the_agent_of_an_old_label_first`, `systemd_install_removes_the_unit_of_an_old_label_first`, `task_install_removes_the_task_of_an_old_label_first` |
| 14 | An older label's service that cannot be removed stops the install; a foreign file at the new place is refused before the old service is touched; a foreign file under an older label is left alone | `a_failed_removal_of_the_old_task_installs_nothing`, `a_foreign_new_place_is_refused_before_the_old_service_goes`, `a_foreign_file_under_an_old_label_is_left_alone` |
| 15 | Uninstall removes an older label's service too | `uninstall_removes_the_old_label_too` |
| 16 | The label stem and its predecessor; Porter's agent under `org.example.porter` moves to the published label; a legacy list naming the current label never removes it | `the_public_label_and_its_predecessor`, `the_placeholder_agent_moves_to_the_public_label`, `the_current_label_in_the_legacy_list_is_not_removed` |
| 17 | After a removal install waits for the daemon's port; an old daemon that keeps it stops the install before the new service starts; without a removal the port is not probed | `install_waits_for_the_old_daemon_to_release_its_port`, `an_old_daemon_that_keeps_its_port_stops_the_install`, `without_an_old_service_the_port_is_not_probed` |
| 18 | A job still loaded after `bootout` (asked until the stop wait ends) or a unit still active after `disable --now` keeps its file and is an error; a job that takes a moment to go is waited for; only "Could not find service" / `inactive`, `failed`, `unknown` count as gone, any other failure of the question is an error | `an_old_job_still_running_after_its_stop_keeps_its_file`, `a_job_that_takes_a_while_to_go_is_waited_for`, `a_service_manager_that_cannot_be_asked_keeps_the_old_file`, `a_failed_or_unknown_unit_counts_as_stopped`; every uninstall test checks the job is gone |
| 19 | A failure after a removal reports the removal | `a_failed_start_after_a_removal_reports_the_removal` |
| 20 | The `status` note: after the table and after "not running", never with `--json`; not on Task Scheduler | `crates/porter/src/cli/remote.rs`, `status_prints_the_old_label_note_in_the_human_view_only`; `crates/porter/src/cli/service.rs`, `the_note_names_a_daemon_left_under_the_old_label`, `no_note_on_task_scheduler` |
| 21 | For real (macOS CI runners only, skipped when this user has either label installed): a daemon running under `org.example.porter` on 7725 is moved by `install_replacing()` with the CLI's 10 s waits and the real commands; launchd no longer has the old job, its plist is gone, and the new daemon answers within 5 s after the install returned (the install's own time, the old job's stop and the port wait included, is printed, not bounded: `MEASURED … install took X ms, print tries N`) | `install_moves_a_running_daemon_from_the_old_label` |
| 22 | A Homebrew Cellar path is recorded through `<prefix>/opt/<formula>` when that link resolves to the same binary, and stays as it is otherwise | `crates/porter/src/cli/service.rs`, `a_homebrew_cellar_path_is_recorded_through_opt`, `the_canonical_path_stays_when_opt_does_not_lead_back`, `service_exe_records_opt_for_a_real_cellar`; through the binary with fake `launchctl` / `systemctl`, `crates/porter/tests/install_cli.rs`, `install_from_a_cellar_records_the_opt_link` |
| 23 | `--keep-env` reads the overrides back from a Porter-written agent or unit, whatever their escaping: the first Porter entry found, under the current label or else an older one (then moved to the new label), is the one, even with no overrides; a missing, foreign or Windows entry gives none; of two assignments the last wins; a line the reader cannot undo (a unit edited by hand, an unescaped `"`) is reported, not kept; the shell's own non-empty value wins; a kept `PORTER_PORT` that is not a port stops install before anything is removed; an entry that cannot be read is an error naming its file | `crates/porter/tests/service_manager.rs`, `installed_env_reads_back_what_was_rendered`, `installed_env_ignores_a_missing_foreign_or_windows_entry`, `installed_env_reports_unreadable_lines_and_takes_the_last_assignment`, `installed_env_names_the_file_it_cannot_read`; `crates/porter/src/cli/service.rs`, `keep_env_fills_only_the_overrides_this_shell_leaves_unset`, `a_kept_port_must_be_a_port_unless_the_shell_sets_one`; through the binary, `crates/porter/tests/install_cli.rs`, `keep_env_keeps_the_installed_overrides_this_shell_lacks`, `keep_env_reads_an_entry_under_the_old_label`, `keep_env_stops_at_the_first_porter_entry`, `keep_env_refuses_a_kept_port_that_is_not_a_port` |

## 4. Messages and what to do about them

| Message | Means | What to do |
|---|---|---|
| "installed <label> as a <manager> (<file>); it starts at login and now" | Done | `porter status` |
| "<file> exists and was not written by porter: not touching it; remove it yourself if it is stale" (exit 1) | Another agent, unit or task has Porter's label | Look at it; remove it if it is a stale copy |
| "\`launchctl bootstrap …\` failed: …" (and the same for `systemctl`, `schtasks`) (exit 1) | The service manager refused | Read its message; on Linux, `systemctl --user` needs a user session |
| "note: a Windows task gets the user's environment, not this shell's; set PORTER_HOME as user variables (\`setx\`) …" | Windows, with an override set | `setx PORTER_HOME …`, then log in again or run the task |
| "left the console window it was started with; it runs in the background" (in `daemon.log`, Windows) | The logon task gave the daemon a console window; it closed it | — |
| "stopped and removed <label>; services it started keep running" | Uninstalled | — |
| "<label> is not installed" | Nothing to remove | — |
| "stopped and removed <old label>, the daemon under its old label" | Install moved the daemon from an older label | — |
| "<label> is still running after its stop: its file is kept; …" (exit 1) | `launchctl bootout` or `systemctl --user disable --now` did not stop it | Try again; or stop it with `launchctl bootout gui/$(id -u)/<label>` / `systemctl --user stop <label>.service` |
| "\`launchctl print gui/<uid>/<label>\` failed: …" or "\`systemctl --user is-active <label>.service\` failed: …" (exit 1) | The service manager could not say whether the old job is gone (no GUI session, no user bus); its file is kept | Run install from the user's own session |
| "port <port> is still held by <holder> after <label> was removed: the new daemon is not started", then "run \`porter daemon install\` again" (exit 1) | The old service is removed but its process still listens | Wait for it to exit (or stop the holder), then install again |
| "note: the daemon is installed under its old label <old>; \`porter daemon install\` moves it to <label>" (stderr of `porter status`) | An older label's service is still there | `porter daemon install` |
| "kept <names> from the installed entry" | `--keep-env` took these overrides from the entry already installed | — |
| "kept PORTER_PORT=<value> is not a port" (exit 1) | The installed entry's port, which `--keep-env` would carry over, is not a port from 1024 to 65535; nothing was removed or installed | Set `PORTER_PORT` in this shell, or run `porter daemon install` without `--keep-env` |
| "note: <file>: cannot read \`<line>\`; that value is not kept" | The installed entry has an environment line `--keep-env` cannot undo (edited by hand) | Set that override in this shell before installing |

## 5. How it is built

- **Code:** `crates/porter/src/service_manager/mod.rs` (`Spec`, `Target`, `install()`, `uninstall()`, `installed_env()`, the `Runner` the commands go through, `MARKER`), `crates/porter/src/service_manager/launchd.rs`, `crates/porter/src/service_manager/systemd.rs`, `crates/porter/src/service_manager/task_scheduler.rs`; the CLI glue in `crates/porter/src/cli/service.rs` (`spec_from()`, `with_kept()`, `service_exe()`, `stable_exe()`); texts in `crates/porter/src/strings.rs`, module `service`.
- **Data:** the agent, unit or task; for Windows a short-lived `<label>.task.xml` in Porter's home.
- **Place in C4:** `docs/architecture/c3-components.md`, the `service_manager` rows.

## 6. Relations and boundaries

- **Depends on:** `porter daemon run` ([daemon-run.md](daemon-run.md)), which the service runs; its own log is `daemon.log` there.
- **Out of scope:** installing the binary: [04 Install](../04-install/install.md), whose scripts re-run `install` after an upgrade.

## Key decisions log

| Decision | Choice |
|---|---|
| Taken port | Exit 4, not restarted by systemd (`RestartPreventExitStatus`); launchd throttled to 30 s; Task Scheduler 3 restarts (T12, 2026-11-30) |
| Windows restart | Replaces the Task Scheduler part of the row above: a crashed daemon is not restarted on Windows, only started at the next logon; no wrapper loop in T12 (T12 review, coordinator, 2026-12-01; spec open question 5) |
| Foreign files | A marker in every file; anything without it is refused and named (T12, 2026-11-30) |
| Overrides | Carried into launchd and systemd at install time; a Windows task uses the user's environment (`setx`) (T12, 2026-11-30) |
| Tests | Golden files plus a fake runner against a temp home; nothing installed except on CI runners (T12, 2026-11-30) |
| Label change | Install and uninstall remove Porter's own service under an older label (`LEGACY_SERVICE_LABEL_STEMS`) before the new one starts; a foreign file under it is left alone; `porter status` notes one left. Rejected: install the new one first and remove the old after, which leaves two daemons contending for 7720 for a moment (T17c, 2026-12-07) |
| Label change: proof of the stop | Replaces the "never two at once" of the row above with what is enforced: the old job is confirmed gone (`launchctl print`, `is-active`) before its file is removed, and install waits up to 10 s for the daemon's port before starting the new one, stopping with an error otherwise. Rejected: trusting `bootout`'s return, which can fail or return before the process exits (T17c review, coordinator, 2026-12-07) |
| Homebrew path | Record `<prefix>/opt/<formula>/…` for a Cellar path when it resolves to the same binary; mise/asdf layouts not handled (their shims are scripts) (T17b, 2026-12-07) |
| Overrides on re-install | `--keep-env` reads them back from the installed entry; the shell's own value wins; plain `install` keeps the old rule (only this shell's overrides) (T17b review, coordinator, 2026-12-07) |
| Windows console | The task stays InteractiveToken; the daemon leaves the console made for it at start; services get windowless consoles of their own and are stopped with `CTRL_BREAK` sent inside them. Ending the task does not kill services (measured, spike, Checks #116) (T12, 2026-11-30) |

## Open questions

- Windows: a crashed daemon stays down until the next logon (spec open question 5).
- Windows: an S4U task would avoid the brief console window at logon, but needs the "log on as a batch job" right; unproven for a standard user (spec log row "Windows graceful stop").

## History

| Date | Change |
|---|---|
| 2026-11-30 | First version (T12) |
| 2026-11-30 | Checked after the start-line fix: `crates/porter/tests/daemon.rs` still holds exit code 4 for a taken port |
| 2026-12-01 | T12 review: Windows restart corrected (no restart after a crash), re-attach to the console the daemon left, `docker compose` without a window, bootstrap retried, task existence from the task list, the task named in the output |
| 2026-12-01 | A daemon with a console shares it with its services and never leaves it (Checks #122: leaving and attaching back cost it its own Ctrl+Break) |
| 2026-12-01 | Checked at the POR-30 review: `strings.rs` gained the writer's `lock_unusable` message (module `registry`); nothing of this feature changed |
| 2026-12-02 | Checked at POR-34: `crates/porter/tests/daemon.rs` reads event streams through `EventStream` and its Docker log test waits for a condition; exit code 4 and the Windows console tests are unchanged |
| 2026-12-02 | Checked at the POR-34 review: `crates/porter/tests/daemon.rs` checks every Docker log line once and ends a stream read on a reset; exit code 4 and the Windows console tests are unchanged |
| 2026-12-03 | Checked at POR-31: `crates/porter/tests/daemon.rs` gained `start_and_stop_see_a_service_added_a_moment_ago`; the install tests and exit codes are unchanged |
| 2026-12-03 | Checked at the POR-31 review: `crates/porter/tests/daemon.rs` gained `a_lookup_does_not_wait_for_a_slow_tick`; the install tests and exit codes are unchanged |
| 2026-12-03 | Checked at POR-35: `crates/porter/tests/daemon.rs` gained Docker log tests; exit code 4 and the install tests are unchanged |
| 2026-12-03 | Checked at the POR-35 review: `crates/porter/tests/daemon.rs` gained a Docker log test; the install tests are unchanged |
| 2026-12-04 | Checked at the T15 review: `crates/porter/tests/daemon.rs` gained `panel_release_refuses_while_a_port_listens`; the install tests are unchanged |
| 2026-12-05 | Checked at POR-36: `crates/porter/tests/daemon.rs` gained two re-adoption stop tests and their `graceful-group` helper; exit code 4 and the install tests are unchanged |
| 2026-12-05 | Checked at the POR-36 review: `crates/porter/tests/daemon.rs` gained a third re-adoption test and the `GrandchildOnDrop` guard; exit code 4 and the install tests are unchanged |
| 2026-12-07 | T17c: the public label `io.github.manikishin.porter`; install and uninstall move a daemon from the placeholder label, `porter status` notes one left |
| 2026-12-07 | T17c review: the old job is confirmed gone before its file is removed, install waits for the daemon's port and stops if the old daemon keeps it, a failure reports what was removed; the `status` note also after "not running" and not on Windows |
| 2026-12-07 | T17c re-review: launchd is asked until the stop wait ends (10 s), only "Could not find service" counts as gone, systemd only `inactive` / `failed` / `unknown`; the port message reworded; the CI test measures the install and skips where a real Porter daemon is installed; a same-label reinstall does not wait for the port |
| 2026-12-07 | T17b: a Homebrew Cellar path is recorded through `opt`, so `brew upgrade` no longer leaves the service pointing at a deleted binary |
| 2026-12-07 | T17b review: `--keep-env`; the Homebrew path and `--keep-env` also tested through the binary with fake managers (`crates/porter/tests/install_cli.rs`) |
| 2026-12-07 | T17b re-review: `--keep-env` stops at the first Porter entry, reports unreadable lines, takes the last assignment, refuses a kept port that is not a port, names the file it cannot read; `crates/porter/tests/install_cli.rs` guards every label's entry of the user running it |
| 2026-12-07 | Checked at POR-45: `keep_env_fills_only_the_overrides_this_shell_leaves_unset` keeps a path absolute on the OS running it, and `installed_env_names_the_file_it_cannot_read` builds the agent's path part by part, so both pass on Windows; rule 23 and the code are unchanged |
| 2026-12-09 | Checked at POR-48: `strings.rs` gained module `help` (each command's help; the usage is built from it), `cli/mod.rs` gained `help_request()` and `Command::Help` names a command; an argument error of this command now prints this command's help instead of the list of every command ([command-help.md](../03-agent/command-help.md)). `daemon install` and `uninstall` share the help of `daemon`; their messages are unchanged |
| 2026-12-09 | Checked at the POR-48 review: `cli/mod.rs` now takes long options from `VALUE_OPTIONS` and `FLAG_OPTIONS` (`--lines` joined the first, `-n` stays its short form) and treats a bundle such as `-fh` as help again; `daemon install --keep-env` parses as before; its messages are unchanged |
| 2026-12-09 | Checked at POR-47: `porter service` ([service.md](service.md)) added `service()` to `cli/local.rs`, its parsing (sharing `service_spec()` with `add`) to `cli/mod.rs`, its messages and help to `strings.rs`, `add_service_to_project()` to `registry/doc.rs`; `daemon install` and its messages are unchanged |
| 2026-12-09 | Checked at the POR-47 review: `strings.rs` gained the messages of an old log, a taken port and a bad `--id`, `--outside-block` rows in the help of `add` and `service`; `cli/mod.rs` parses `--outside-block` and checks `--id`; `cli/local.rs` masks secrets in adopt's hint; `registry/doc.rs` refuses replacing an entry whose anchor other entries use; `registry/book.rs`'s `add_service()` takes `id_has_log`; this command is unchanged |
