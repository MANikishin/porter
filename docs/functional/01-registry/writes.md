# Writes and hand edits

**Block:** 01 Registry · **Status:** done · **Spec:** [2026-11-26-porter-v2-design.md](../../superpowers/specs/2026-11-26-porter-v2-design.md), §5.6 · **Updated:** 2026-12-09

How Porter changes the registry: one writer for every command, which keeps your comments and layout and never half-writes the file. You may still edit the file by hand.

---

## 1. Purpose

The registry is edited by people and by agents at the same time. Without one careful writer, a command would reformat the file and lose the comments, two commands could overwrite each other, and a crash mid-write could leave a broken file.

## 2. How to use it

There is nothing to run: `porter book`, `add`, `release` and `adopt` and the panel's edits ([panel-edits.md](../02-daemon/panel-edits.md)) write through it.

| Situation | What happens |
|---|---|
| A command changes the registry | Only the lines of the touched entry change; a new entry is written in a standard form at the indentation of its neighbours; every comment, blank line and the style of every other entry stay as they were. Before anything is kept, Porter reads the changed text back and checks it says exactly the intended change, nothing more — otherwise nothing is written |
| Two commands at once | The second waits for the first (up to 10 s), then works on the file as the first one left it |
| The result would be invalid | Nothing is written; the errors are reported like `porter check` reports them |
| You save the file by hand while a command is writing | The command notices before replacing the file, starts over on your version once, and keeps both changes. If you save again during that second attempt, it gives up and your version stays |
| Porter or the computer stops mid-write | The registry is either the old file or the new one, never a mix: the new text is written to a temp file next to it and renamed over it |
| A Windows file with CRLF line ends | Written back with CRLF; a file with mixed line ends keeps each line's own |
| The registry is a symlink, or has a restrictive mode | The link stays a link (its target is written); the file keeps its permissions; a read-only registry is refused, not overwritten |

**Hand edits are allowed.** They do not take the lock, so the one risk is saving by hand at the very moment a command writes — then the rule in the table applies. Agents are sent through the CLI for this reason (spec §5.6).

## 3. Rules

| # | Rule | Held by |
|---|---|---|
| 1 | Booking an activity and releasing it again changes the file only by the archived entry | `crates/porter/tests/writer.rs` `book_then_release_changes_only_intended_lines` |
| 2 | A new entry may be written in standard form; nothing outside it moves | `added_node_may_be_canonical_rest_untouched` |
| 3 | Flow entries (`{ port: …, … }`, `[41000]`) and block entries are changed in place | `flow_entries_are_edited_in_place`, `block_entries_are_edited_in_place`, `flow_project_gets_flow_additions` |
| 4 | Deleting an entry takes the comment lines directly above it at its own indentation, and nothing else: a deeper comment above it is the previous entry's note and stays; a comment on the list's key line stays when the list becomes `[]`; releasing the last activity moves its comments into the archive | `deleting_a_service_takes_its_own_comment_and_nothing_else`, `deleting_an_item_leaves_the_previous_items_trailing_comment`, `emptied_list_keeps_the_key_comment`, `empty_list_with_a_comment_becomes_a_block_list_after_it`, `multi_line_flow_list_loses_whole_lines`, `releasing_the_last_activity_moves_it_with_its_comments` |
| 5 | The last entry of a file is handled the same with and without a final newline | `last_node_at_eof_with_and_without_trailing_newline` |
| 6 | CRLF stays CRLF | `book_then_release_keeps_crlf` |
| 7 | An invalid result writes nothing, no temp file is left | `invalid_change_writes_nothing` |
| 8 | The new text goes to a temp file in the same folder, which is renamed over the registry | `write_is_atomic_temp_then_rename` |
| 9 | A second writer, in another process, waits for the lock; both changes land | `second_writer_waits_for_lock` |
| 10 | A writer that cannot get the lock in time gives up with "another porter command is writing" | `lock_works_on_windows` (all platforms) |
| 11 | A hand edit during the write is never overwritten | `writer_does_not_clobber_concurrent_hand_edit` |
| 12 | Hand-kept layouts are edited correctly: indentless lists, 4-space indents, block scalars (`|`, `>-`, `|+`) as the last key, anchors and tags, trailing commas, odd key order, unicode, about 170 cases; each result is read back and compared with the intended model | `crates/porter/tests/writer_adversarial.rs` |
| 13 | An edit whose text would read as anything but the intended change is refused and the text restored; a bug that panics inside an edit is reported, never crashes Porter | `crates/porter/src/registry/doc.rs` unit tests `a_patch_that_changes_more_than_intended_is_refused`, `a_panic_inside_an_edit_is_an_internal_error` |
| 14 | A symlinked registry stays a symlink; the file mode is kept; a read-only registry is refused; temp files left by a crash more than an hour ago are removed | `symlinked_registry_stays_a_symlink`, `file_mode_is_kept`, `read_only_registry_is_refused`, `stale_temp_files_are_removed` |
| 15 | Mixed line ends are patched without normalising; a trailing comma in a flow list stays | `mixed_line_ends_are_patched_without_normalising`, `a_trailing_comma_in_a_flow_list_stays` |
| 16 | Values other YAML tools would misread (`yes`, `off`, `1:20`) and invisible characters are quoted; an empty title is refused; a value shared through an alias is refused with a clear message | `values_other_yaml_readers_misread_are_quoted`, `editing_a_value_an_alias_refers_to_is_refused_clearly` |
| 16a | A new registry (`create()`) never replaces a file, also one made without the lock after the last check: the publish is a hard link. This holds for `porter adopt`'s first registry as well as `porter migrate`'s | `create_never_overwrites_and_leaves_no_temp`, `create_never_replaces_a_file_made_after_the_check`, unit test `an_existing_target_is_never_taken_for_missing_hard_links` |
| 16b | A home folder that cannot hold `registry.lock` is reported with the lock file's path | `an_unusable_lock_folder_names_the_lock_file` |
| 17 | A new project is written with its `notes` in the standard form, block or flow like its neighbours, one `{ date, note }` per entry; a multi-line note and one with U+2028 are quoted and read back unchanged | `crates/porter/tests/writer.rs` `add_project_with_notes_in_block_form`, `add_project_with_notes_in_flow_form` |
| 18 | Replacing a service whose entry defines an anchor that other entries use is refused (`replace_service()`), naming the anchor; the text stays as it was (POR-47 review) | `crates/porter/src/registry/service.rs`, `an_anchor_other_entries_use_is_refused_by_service_and_add` |

## 4. Messages and what to do about them

| Message | Means | What to do |
|---|---|---|
| "another porter command is writing the registry; try again in a moment" | Another writer held the lock for 10 s | Run the command again; if it repeats, look for a stuck `porter` process |
| "cannot use the lock file …/registry.lock: …; its folder (PORTER_HOME, ~/.porter by default) must be a writable folder" | Porter's home folder is missing and cannot be made, is a file, or is read-only | Make it a writable folder, or set `PORTER_HOME` to one |
| "registry changed during write, try again" | The file was saved by hand twice while the command was writing | Run the command again |
| "the change would make the registry invalid (N error(s)); nothing was written" | The result would break the schema or a rule; the errors follow, as in `porter check` | Fix the cause the errors name (often a port or id already taken), or fix the registry by hand first: an error already in the file blocks every write |
| "no project \"…\" in the registry", "no open activity \"…\" in project …", "no service … in the registry" | The command named something that is not there | Check the name with `porter list` |
| "the registry … is read-only; make it writable to change it through porter" | The file has no write permission | Make it writable (`chmod u+w`), or edit it by hand |
| "title must not be empty" | An empty title was given | Give a title, or leave the title out |
| "porter cannot edit this part of the registry automatically: the value is shared through a YAML alias (*name), so changing it would change other entries too. Edit it by hand, or rewrite it in block style" | The entry uses YAML anchors and aliases | Write the value out in each place, or edit by hand |
| "porter cannot edit this part of the registry automatically: an empty flow mapping. …" | A `- {}` entry cannot gain keys | Write the entry in block style |
| "internal error: an edit produced text that is not YAML (…); nothing was written, please report this" | A bug in Porter: the patched text did not read back as the intended change, or an edit stopped on a bug. The registry is untouched | Open an issue with a made-up copy of the registry |

## 5. How it is built

- **Code:** `crates/porter/src/registry/writer.rs` (`edit()`, `edit_with()`, `WriteError`; `create()` makes a new registry — the first one for `porter adopt`, the migrated one for `porter migrate` — under the same lock: a temp file (`create_new`), checked — at the start and again right before the publish — that no registry exists, then published with a hard link, which refuses a file made without the lock in between (a rename would replace it); a rename is the fallback only where hard links are unsupported. `create_with()` and `CreateOptions::before_publish` are the test seam for that race), `crates/porter/src/registry/doc.rs` (`RegistryDoc` and its operations; `add_service_to_project()` appends a service to a project's own `services`, which `porter service` uses for a new id; `replace_service()` puts a service in place of another at the same position, which `porter add` uses for a booked port's placeholder). Messages: `crates/porter/src/strings.rs`, module `registry`: the `WRITE_*`, `edit_*`, `read_only`, `lock_unusable` and `at_line` items. `crates/porter/src/strings.rs` and `crates/porter/src/cli/local.rs` are shared by several features. `strings.rs`: Docker and supervisor messages at its top level (the supervisor's are described in `docs/architecture/c3-components.md`, "Supervisor (v2)"); module `reconcile`; module `migrate` ([migrate.md](migrate.md)); module `registry`, which holds `check`'s parse, schema and rule messages, the writer's `WRITE_*`, `edit_*`, `read_only` and `at_line` ([writes.md](writes.md)) and `adopt`'s `NEW_REGISTRY_HEADER` and `AVOID_*` ([adopt.md](adopt.md)); module `help`, which holds the usage and each command's help ([command-help.md](../03-agent/command-help.md)), module `cli`, which holds `check`'s and `list`'s `line` formatter and summaries, and the messages of `book`, `add`, `release`, `history` and `adopt` (their own documents). `cli/local.rs`: `check()`, `list()`, `migrate()` and the six registry commands `book()`, `add()`, `service()`, `release()`, `history()`, `adopt()` (`service()` since POR-47, [service.md](service.md)). A change to one of these features does not change the others (checked 2026-11-27 at the T7, T9 and T8 merges, the T3 review fixes, T4 and its review fixes, T5, and the merge of T4 with T5). T11 adds modules `api` and `daemon` to `strings.rs` (the daemon's HTTP API and actions: `docs/architecture/c4-code.md`, "HTTP API errors" and "Daemon actions") and, in `cli`, the usage's `daemon run` line and `needs_subcommand()`; the local date of `cli/local.rs` comes from `crates/porter/src/clock.rs`, shared with the daemon. None of them changes this feature (checked 2026-11-27 at the merge of T11 with main, and again when `daemon` gained `no_signals()`, and at T12, 2026-11-30, which added modules `live` and `service` and the daemon's start, stop, Windows console and failure lines, the last in the T12 review on 2026-12-01, with the daemon's "<signal> received: stopping" line).
- **Data:** reads and writes the registry; creates `registry.lock` in Porter's home folder: `edit()` only for a registry that exists (a write to a missing registry fails before the lock and leaves no lock file); `create()` before the registry exists, for `porter adopt` and `porter migrate`. A home folder that cannot hold the lock is `WriteError::Lock` with the lock file's path and a short-lived `.registry.yaml.porter-tmp-<pid>` next to the registry.
- **Place in C4:** `docs/architecture/c4-code.md`, "Registry writer"; components in `docs/architecture/c3-components.md`, section "v2".

## 6. Relations and boundaries

- **Depends on:** [check.md](check.md) — the same parser and rules validate every write.
- **Feeds:** `porter book`, `add`, `release`, `adopt` and the panel's edits ([panel-edits.md](../02-daemon/panel-edits.md)).
- **Out of scope:** `porter migrate` writes a new file (spec §5.6): it makes it with `create()`, never with `edit()`, and borrows `RegistryDoc::add_project()` only to render the projects of that file, notes included, in the standard form ([migrate.md](migrate.md)). Reloading after a change is the daemon's ([daemon-run.md](../02-daemon/daemon-run.md)).

## Key decisions log

| Decision | Choice |
|---|---|
| How to keep comments | Patch the text at the touched node's byte span (same `saphyr-parser` events as the validator), not a YAML editing crate; reasons in `docs/architecture/c4-code.md`, "Registry writer" (2026-11-27) |
| Lock | `std::fs::File::try_lock` on `registry.lock`, polled up to 10 s; no lock crate |
| A hand edit during a write | Detected by comparing bytes before the rename; the change is applied again once (so it is `FnMut`, not `FnOnce` as first planned), then `ChangedDuringWrite` |
| A comment above an entry | ~~Belongs to that entry: deleted or moved with it~~ (replaced 2026-11-27) |
| A comment above an entry | Belongs to it only at the entry's own indentation (no blank line between); a deeper comment above is the previous entry's trailing note and stays (review, 2026-11-27) |
| Guarantee of "only the intended change" | Every edit is checked against the model: the patched text must read back as exactly the intended registry, else it is refused (coordinator, 2026-11-27) |
| Panics | Caught inside each edit and reported as an internal error; the text is restored (review, 2026-11-27) |
| Symlinks, mode, read-only | The link's target is written, the mode is copied, a read-only file is refused (review, 2026-11-27) |
| Mixed line ends | CRLF mode only when every line is CRLF; otherwise the bytes are patched as they are (review, 2026-11-27) |
| Emptied lists | `services` and `projects` become `[]`; the last open activity takes `activities:` with it, so booking and releasing leaves no trace |
| Publishing a new registry | Hard link from the temp file (`link(2)`, `CreateHardLinkW` refuse an existing target); rename only on file systems without hard links (`Unsupported`, `EPERM` on unix, `ERROR_INVALID_FUNCTION` on Windows; never `AlreadyExists`). Chosen over rename, which replaced a file made without the lock (POR-30 review S1, coordinator, 2026-12-01) |

## Open questions

- none

## History

| Date | Change |
|---|---|
| 2026-11-27 | First version (T3) |
| 2026-11-27 | Fixes from the adversarial review: block scalars, indentless lists, model check, comments, symlinks, modes, quoting |
| 2026-11-27 | New projects are rendered with their `notes` in the standard form (one `{ date, note }` per line), for `porter migrate` (T5) |
| 2026-12-01 | `create()` also makes the migrated registry of `porter migrate` (POR-30) |
| 2026-12-01 | `create()` publishes with a hard link, so a file made without the lock after its check is never replaced, for `adopt` too; a lock folder that cannot be used is `WriteError::Lock` (POR-30 review) |
| 2026-12-07 | Re-checked at T17c and its two reviews (`strings.rs` gained or reworded only `service` messages each time): `crates/porter/src/strings.rs` gained only `porter daemon install` messages (module `service`); nothing of this feature changed |
| 2026-12-07 | Checked at T17b: `strings.rs` gained only the `service` message `kept_env` and the `--keep-env` line of the usage; nothing of this feature changed |
| 2026-12-07 | Checked at the T17b re-review: `strings.rs` gained only the `service` messages `kept_port_invalid` and `unreadable_env`; nothing of this feature changed |
| 2026-12-09 | Checked at POR-48: `strings.rs` gained module `help` and `cli/local.rs` changed only `migrate()`'s missing-file message; section 5 names module `help` as the usage's place; the writer is unchanged |
| 2026-12-09 | Checked at the POR-48 review: `strings.rs` changed only three help lines (`check`, `migrate`, `logs`); the writer is unchanged |
| 2026-12-09 | Checked at POR-47: `porter service` ([service.md](service.md)) added `service()` to `cli/local.rs`, its parsing (sharing `service_spec()` with `add`) to `cli/mod.rs`, its messages and help to `strings.rs`, `add_service_to_project()` to `registry/doc.rs`; section 5 names `add_service_to_project()` and six registry commands; the writer itself is unchanged |
| 2026-12-09 | POR-47 review: rule 18, the anchor check of `replace_service()` |
