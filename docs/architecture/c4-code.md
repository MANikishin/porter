# C4 · Code

**Updated:** 2026-12-05 · v2

Data formats and key structures of the `porter` crate (`crates/porter/`). The registry format is defined by `schema/porter-registry.v2.json`; `schema/port-registry.v1.json`, the format of v0.1, is kept unchanged for `porter migrate`.

## Registry, format version 2

Defined by `schema/porter-registry.v2.json` (draft-07, `$id` from `crates/porter/src/identity.rs`: a raw URL of the file on the public repository's `main`); the model is in `crates/porter/src/registry/model.rs`. Changes from version 1 (its format is under "Migration from v1" below):

| Part | Version 2 |
|---|---|
| `version` | `2` |
| `settings` (optional) | `release`: `manual` (default) \| `end-of-task` \| `next-task`, read by the agent skill, never acted on by Porter; `system_paths`: folders whose processes are system ones |
| `allocation`, `avoid` | as in v1 |
| project | `id`, `title`, `path`, `blocks`, `services` as in v1; new `activities`, `archive`, `notes`; v1 `booked` and `history` are gone (`porter migrate` turns `history` into `notes` and `booked` into a first note) |
| activity | `id`, `title`, `opened` (date), `services`; an archived one also has `released` (date) |
| service | as in v1: `port`, `id`, `title`, `kind` (`process` with `cmd` and `cwd`, `docker` with exactly one of `container` and `compose`, `reserved`), `env`, `health`, `outside_block` |
| dates | quoted `"YYYY-MM-DD"` strings, checked with `pattern` (never `format: date`, which strict `ajv-cli` rejects) |

```mermaid
classDiagram
  Registry "1" --> "1" Settings
  Registry "1" --> "*" Project
  Project "1" --> "*" Service : services
  Project "1" --> "*" Activity : activities (open)
  Project "1" --> "*" Activity : archive
  Activity "1" --> "*" Service
  Service --> ServiceKind
  ServiceKind <|-- Process
  ServiceKind <|-- Docker
  ServiceKind <|-- Reserved
```

A service's address is `ServiceKey`, `<project>/<service>`, the same for project services and services of open activities. `Registry::services()` yields `(ServiceKey, &Service, Origin)` with `Origin::Project` or `Origin::Activity(id)`; archived services are never yielded, are not booked and may repeat ids.

`check::Finding { rule, message, path }` names the rule (`block-overlap`, `port-duplicate`, `port-outside-block`, `port-in-foreign-block`, `port-in-avoid`, `project-id-duplicate`, `service-id-duplicate`, `activity-id-duplicate`, `env-secret`, `path-missing`); `path` is a JSON pointer into the file, turned into a line by `parse::LineIndex`. A file that fails YAML or the schema gives `parse::ParseError { line, message }` instead. Limits of the reader: at most `MAX_NODES` (100 000) values once aliases are expanded; a plain `<<` merge key is rejected; only an exact `YYYY-MM-DD` or a full date-and-time written without quotes counts as a (rejected) date. Its messages live in `crates/porter/src/strings.rs`, module `registry`.

## Registry writer

Every write of the registry goes through `edit()` in `crates/porter/src/registry/writer.rs` (spec §5.6); the panel's edits too (`apply_edit` in `crates/porter/src/daemon/tick.rs`, whose release is the CLI's `booking::release` with its listening check, T15):

```mermaid
sequenceDiagram
  participant C as command
  participant W as writer::edit
  participant L as registry.lock
  participant F as registry.yaml
  C->>W: change(&mut RegistryDoc)
  W->>L: try_lock until lock_timeout (else Locked)
  W->>F: read bytes B
  W->>W: RegistryDoc::parse(B), apply change, parse_all + check (errors: Invalid, nothing written)
  W->>F: write .registry.yaml.porter-tmp-PID, fsync
  W->>F: read again: still B?
  alt changed (a hand edit)
    W->>W: drop temp, start over once; twice: ChangedDuringWrite
  else unchanged
    W->>F: rename temp over registry.yaml
  end
  W->>L: unlock (file closed)
```

- **Lock.** `std::fs::File::try_lock` on `registry.lock` (`flock` on unix, `LockFileEx` on Windows), polled every 20 ms up to `EditOptions::lock_timeout` (10 s by default), then `WriteError::Locked`. The lock file is always `<PORTER_HOME>/registry.lock` (`PorterPaths::lock`), also when `PORTER_REGISTRY` points elsewhere, so every writer of one Porter home meets the same lock. It is held from the first read to the rename; the OS releases it if the process dies.
- **Hand edits** do not take the lock. The writer compares the file's bytes with what it read just before the rename; if they differ it re-reads and applies the change again (the change is `FnMut`, so it can run twice), and after a second difference it fails with `WriteError::ChangedDuringWrite`, leaving the hand edit in place. The window between that comparison and the rename stays open by nature: it is microseconds, against seconds for a hand edit.
- **The file itself.** A symlinked registry is resolved to its target first: the temp file is written next to the target and renamed onto it, so the link stays a link. The temp file gets the registry's permissions (a `600` registry stays `600`). A read-only registry is refused with `WriteError::Io` (kind `PermissionDenied`) and "the registry … is read-only" before anything is written. Temp files of writers that died (`.registry.yaml.porter-tmp-<pid>` older than an hour) are removed under the lock. The new file's data is flushed (`sync_all`) before the rename; the folder entry is not flushed, so after a power cut the rename itself may be lost and the old registry stays — never a half-written one.
- **A new registry** (`create()`, for `porter adopt` and `porter migrate`) takes the same lock, writes a `create_new` temp file, checks twice that no registry exists, and publishes with a hard link from the temp file to the registry (`std::fs::hard_link`): `link(2)` and `CreateHardLinkW` fail with `AlreadyExists` on an existing target, so a file made without the lock after the check is kept (a rename would replace it). Where the file system has no hard links (`Unsupported`, `EPERM` on unix, `ERROR_INVALID_FUNCTION` on Windows) it falls back to a rename after one more check. A lock folder that cannot be made or locked is `WriteError::Lock` with the lock file's path.
- **Windows rename.** A rename refused with "permission denied" or a sharing violation (error 32: a reader has the file open) is retried for up to one second.
- **Validation** is T2's: the new text must pass `parse_all()` and `check()` without errors; warnings do not block. An unchanged text is not written at all.

`RegistryDoc` (`crates/porter/src/registry/doc.rs`) edits without a re-serialiser:

| Step | What it does |
|---|---|
| Span tree | The same `saphyr-parser` events as `parse`, kept as nodes with byte ranges (saphyr counts characters; a table maps them to bytes). Flow or block is decided by the bracket that matches the kind (`[` for a list, `{` for a mapping), after any `&anchor` or `!tag`: an indentless block list (`services:\n- { … }`, the dash at the key's column) starts at its first item's `{` and is still a block list. A flow collection ends right after its closing bracket (the parser's end marker runs on over a comment on the same line). A block collection ends where its last descendant ends. A scalar ends at its last character: a block scalar's (`|`, `>`) end marker sits on the next line, so it is moved back over the line break and blanks; with keep chomping (`|+`, `>+`) its blank lines are part of the value and stay in the span |
| Scalar change | The value's bytes are replaced (`update_service_fields`) |
| Item added | Block list: new lines after the last item at the same dash column. Flow list: `, item` right after the last item, so a comment or a trailing comma after it stays (`[41000,]` → `[41000, 41010,]`). `key: []` in a block mapping becomes a block list; a comment after the brackets stays on the key's line. A missing key (`activities:` in a project without one) is inserted after its neighbour key (`services`), at the mapping's key column, with the file's own list indent (taken from its first block list, 2 by default; indentless lists give 0). In a flow mapping, also one over several lines: `, key: [item]` right after its last value |
| Item removed | Block list: the item's lines, the comment lines directly above it at its dash column (no blank line between; a deeper comment above is the previous item's trailing note and stays) and comment lines below it indented deeper than its dash. Flow list: the item and the comma after it (or the one before it when it is the last); in a multi-line flow list, an item alone on its lines is cut as whole lines, comment included. The last item of `services` or `projects` leaves `key: []`, keeping a comment on the key's line; the last open activity takes the `activities:` key with it (in a flow mapping it leaves `activities: []`) |
| Moved activity | `archive_activity` cuts the activity's lines, comments included, adds `released: "…"` after `opened`, and inserts them into `archive` re-indented. An activity written in flow style is written again in canonical flow form |
| New text | Canonical: an activity or project as a block item (`- id: …`), services always as one flow mapping per line (`{ port: …, id: …, kind: …, cmd: […] }`); a project's `notes` the same way, one `{ date: "…", note: … }` per line (for `porter migrate`). A string is plain when it reads back as the same text (`plain_reads_as_text()` in `crates/porter/src/registry/parse.rs`) and double-quoted otherwise, also when other YAML readers would take it for something else (`yes`, `no`, `on`, `off`, `y`, `n` in any case; base-60 numbers such as `1:20`); controls, the byte-order mark and the Unicode line separators are escaped; dates are always quoted; a number in `cmd` stays plain |
| Line ends | A file where every line ends in CRLF is worked on as LF and written back with CRLF; a file with mixed line ends is patched as it is, so untouched lines keep theirs (new lines get LF). A byte-order mark is kept |

Every operation runs as a transaction and states its intended change to the model as well as to the text. The edit is kept only if the text still reads as YAML and, when it parses, reads as exactly the intended model (`parse_all(new) == intended`); otherwise the text is restored and `EditError::Internal` returned. A panic inside an edit is caught (`catch_unwind`) and handled the same way, so no panic leaves `RegistryDoc`. A result that fails the schema (a bad value from the caller, such as an id with capitals) is not checked against the model; the writer's validation reports it as `Invalid`. An empty title is refused up front (`EditError::EmptyValue`).

Known limits (each refused or reported, never written silently):

- **Anchors and tags** on an edited value are kept (`&t Web` → `&t New`). If other entries refer to that value through an alias (`*t`), the change would show up there too: the model check sees it and the edit is refused with `EditError::Unsupported` ("the value is shared through a YAML alias …"), never as an internal error. Aliases themselves are never edited.
- **A replaced entry that defines an anchor** other entries use (`title: &t Node` here, `title: *t` there) is not replaced: `replace_service()` finds the alias outside the entry (`anchor_used_outside()`) and refuses with `Unsupported`, naming the anchor, before it touches the text; removing the entry would leave `*t` dangling, which only showed as an internal error before (POR-47 review).
- **Comment ownership is a rule, not knowledge:** a comment directly above an item at its dash column belongs to it, a deeper one below it too; anything else stays where it is.
- **Appending to a multi-line flow list** adds `, item` after the last item on its line; the list stays valid but is not re-wrapped.
- **An empty flow mapping** (`- {}`) cannot gain keys: `EditError::Unsupported`.
- Handled since the review of 2026-11-27: indentless (zero-offset) lists, block scalars as the last key of an item, symlinked registries, file modes, trailing commas in flow collections, mixed line ends.

**Why not a YAML editing crate** (2026-11-27). `yamlpatch` 1.33 (comment-preserving patches, from zizmor) has no remove operation and refuses to append to flow lists, which `blocks: [41000]` needs, and brings in tree-sitter. `yaml-edit` 0.3 is a young lossless tree with its own parser, so the writer and the validator would read YAML differently. A span patcher over the parser `parse` already uses keeps one reading of the file and stays small (eight operations).

## Booking

An activity's ports are its services. `porter book` writes one placeholder per booked port, `{ port: N, id: port-N, kind: reserved }` (`placeholder_id()`, `is_placeholder()` in `crates/porter/src/registry/book.rs`); `porter add` replaces a placeholder, at its place in the list, by the real service (`RegistryDoc::replace_service()`); `porter release` archives the activity with whatever it holds, placeholders included. A project's own `reserved` services (what `porter adopt` records, named after their process) are filled the same way by `porter service` (`describe()` in `crates/porter/src/registry/service.rs`), which may also rename one while it has no log at the path the daemon writes, `log_path()` of `crates/porter/src/daemon/supervisor.rs`.

| Step of `book()` | Rule |
|---|---|
| Candidates | The project's blocks, ascending, each `block_size` ports |
| Skipped | Booked ports (`Registry::services()`: project services and open activities of every project; the archive books nothing), `avoid` ports, and ports `is_listening()` answers on 127.0.0.1 or ::1. A block's remaining candidates are probed in parallel, 16 at a time, because the writer's lock is held during the probes |
| More blocks | `next_free_block()`: from `allocation.first_block` in steps of `block_size`, the first block no project owns and no `avoid` port falls into; a block that yields no free port is skipped and not added |
| Adopted blocks | `grid_block()` in `crates/porter/src/registry/adopt.rs`: the block of the grid `first_block + k * block_size` that holds the port (also below `first_block`) |
| Written | New blocks (`add_block`), then the activity (`opened` = the local date, title = `--title` or the id), in one writer edit; a refusal changes nothing |

A registry created by `porter adopt` (`new_registry_text()` in `crates/porter/src/registry/adopt.rs`):

```yaml
# yaml-language-server: $schema=<identity::SCHEMA_URL>
version: 2
allocation:
  block_size: 10
  first_block: 7600        # below the Linux ephemeral range (32768 and up)
avoid:
  - ports: [7720, 7721, 7722, 7723, 7724, 7725, 7726, 7727, 7728, 7729]
    reason: Porter itself
  - ports: [5000, 7000]
    reason: macOS ControlCenter (AirPlay)
projects: []
```

## Migration from v1

`porter migrate` (`crates/porter/src/registry/migrate.rs`) maps a v1 file field by field:

| v1 (`schema/port-registry.v1.json`) | v2 (`schema/porter-registry.v2.json`) |
|---|---|
| `version: 1` | `version: 2` |
| `allocation`, `avoid` (with `checked`) | the same |
| project `id`, `title`, `path`, `blocks`, `services` | the same, in the same order |
| project `booked` | the first entry of `notes`: `{ date: <booked>, note: "blocks <blocks> booked" }` |
| project `history` | `notes`, entry by entry, in file order |
| service fields (`port`, `id`, `title`, `kind`, `cmd`, `cwd`, `env`, `health`, `container`, `compose`, `outside_block`) | the same; a plain `cmd` item or `env` value becomes the text v0.1 ran for it — its YAML 1.2 core value through JavaScript's `String` (`0755` → "755", `0o17` → "15", `1e21` → "1e+21", `yes` → "yes") |
| — | no `settings`, `activities` or `archive`: nothing is guessed |

The v1 file is read the way v0.1 read it — YAML 1.2 core rules, as `yaml` 2.x does, instead of v2's js-yaml 3 rules — and checked against the v1 schema on that reading (`parse_v1_json()`); the result is checked against the v2 schema before the model is built, with v1 line numbers. The new file starts with two comments, the schema line and "Migrated by \`porter migrate\` from <path> on <date> (UTC)…"; `tests/fixtures/e2e-registry.v2.yaml` is the e2e fixture converted this way and is checked byte for byte by `migrate_e2e_fixture`.

### Registry, format version 1

The format of v0.1, read only by `porter migrate` (`parse_v1_json()`); Porter never writes it.

```mermaid
erDiagram
  REGISTRY ||--|| ALLOCATION : has
  REGISTRY ||--o{ AVOID : has
  REGISTRY ||--o{ PROJECT : has
  PROJECT ||--o{ SERVICE : has
  PROJECT ||--o{ HISTORY : has
  REGISTRY { int version "always 1" }
  ALLOCATION { int block_size int first_block }
  AVOID { list ports string reason date checked "optional" }
  PROJECT { id id string title path path "optional" list blocks date booked "optional" }
  SERVICE { int port id id string title "optional" enum kind }
  HISTORY { date date string note }
```

| Object | Fields |
|---|---|
| Root | `version: 1`, `allocation`, optional `avoid`, `projects` |
| `allocation` | `block_size` (ports per block) and `first_block` (where allocation of new blocks starts) |
| `avoid[]` | `ports`, `reason`, optional `checked` date — ports nobody may book (tool defaults, ports of other software) |
| `projects[]` | `id` (lowercase, digits, dashes), `title`, optional `path` (folder, `~` allowed), `blocks` (start ports of the project's blocks), optional `booked` date, `services`, optional `history` of freed ports |
| `services[]` | `port` (1024–65535), `id`, optional `title`, `kind`, plus by kind: `process` — `cmd` (argument array) and optional `cwd` (relative to the project path); `docker` — exactly one of `container` (name) or `compose: { file, service }`; `reserved` — none of these. Optional for all: `env`, `health: { http: "/path" }`, `outside_block` (reason for a port outside the project's blocks) |

Dates are strings `YYYY-MM-DD` validated by a pattern, not by `format: date`, so the schema works in `ajv-cli` without extra format plugins. A published schema version is never changed; a change means a new file.

## Home folder

`PorterPaths` (`crates/porter/src/paths.rs`) resolves every file once:

| Field | Default | Override |
|---|---|---|
| `home` | `~/.porter` | `PORTER_HOME` replaces the whole folder |
| `registry` | `<home>/registry.yaml` | `PORTER_REGISTRY` points at any file; only the registry moves |
| `lock` | `<home>/registry.lock` | follows `home` |
| `state` | `<home>/state.json` | follows `home` |
| `logs` | `<home>/logs` (then `<project>/<service>.log`) | follows `home` |
| `daemon_log` | `<home>/daemon.log` | follows `home` |

`~` is the user's home folder from the operating system (`/Users/<name>`, `/home/<name>`, `C:\Users\<name>`). An override set to an empty string counts as unset.

`plain(path) -> PathBuf` and `canonical(path) -> PathBuf` live in the same file: the form a program expects from a shell. On Windows the verbatim `\\?\C:\…` that `std::fs::canonicalize` returns becomes `C:\…` whenever that names the same file (`dunce`), and `.` components are left out; `canonical()` falls back to `plain()` for a path that does not exist. The daemon gives every service its working folder in this form (`service_folder()` in `crates/porter/src/daemon/tick.rs`), because npm and cmd break on a verbatim cwd.

`PorterPaths::from_env() -> Result<PorterPaths, PathsError>` and `daemon_port() -> Result<u16, PathsError>`. A bad value is an error, never a silent default, so a typo in a test environment cannot reach a live daemon on 7720:

| `PathsError` | When | Message |
|---|---|---|
| `NoHome` | no `PORTER_HOME` and the operating system reports no home folder; there is no fallback to a relative `.porter` | cannot find the home folder; set PORTER_HOME |
| `InvalidPort` | `PORTER_PORT` is not a number, or not from 1024 to 65535 (Porter never binds privileged ports) | PORTER_PORT="<value>" is not a port number from 1024 to 65535 |

The daemon port is `PORTER_PORT` or 7720; an empty `PORTER_PORT` counts as unset. Messages live in `crates/porter/src/strings.rs`; the CLI exits 1 on either error.

## Exit codes

`ExitCode` in `crates/porter/src/lib.rs` (spec §6). `porter --help` lists all of them; each command's help (`crates/porter/src/strings.rs`, module `help`) names the ones that command returns:

| Code | Variant | Meaning |
|---|---|---|
| 0 | `Ok` | Success |
| 1 | `User` | Validation or user error; also `porter logs -f` when the daemon ends the stream |
| 2 | `NoRegistry` | The registry file was not found |
| 3 | `NoDaemon` | The command needs the daemon and it is not running |
| 4 | `PortTaken` | `porter daemon run` only: its port is held by another process; a service manager must not restart on it |

## Service manager: a label change

`service_manager::install_replacing(target, spec, legacy, runner, ports, wait)` in `crates/porter/src/service_manager/mod.rs`: `presence()` of the new label (`Absent`, `Ours`, `Foreign`; a foreign one is refused first), then `uninstall()` of each legacy label that is `Ours` (launchd: `bootout`, then `launchctl print` every 200 ms until it says "Could not find service", or `StillRunning` when `Target::stop_wait` ends, or a `Command` error for any other failure; systemd: `disable --now`, then `is-active` must answer `inactive`, `failed` or `unknown`, `StillRunning` when active, a `Command` error otherwise), then, if anything was removed, `Ports::listening()` of the spec's daemon port until false or `wait` (`PortHeld` with `Ports::holder()`), then `install()`. Errors come as `ReplaceError { removed, cause }`. The CLI passes `LivePorts` (`net::is_listening`, `supervisor::holder_of`) and `STOP_WAIT` (10 s), which is also its `Target::stop_wait`; its messages are in `crates/porter/src/strings.rs`, module `service`.

`service_manager::installed_env(target, label)` reads the overrides (`CARRIED_ENV`) back from a Porter-written agent or unit for `porter daemon install --keep-env`: the plist's `EnvironmentVariables` pairs (XML entities undone) or the unit's `Environment=` lines (the C escapes and the doubled `%` and `$` undone); a missing or foreign entry, and any Task Scheduler task, gives `None`; a Porter entry gives `InstalledEnv` (its file, the overrides with the last of two assignments, and the environment lines it could not undo). `cli::service::install` asks the current label first, then the legacy ones, and takes the first Porter entry, so the overrides survive the label change; `taken_from_entry()` names what the entry supplies and refuses a kept `PORTER_PORT` that is not a port before anything is removed; `with_kept()` lets the shell's own non-empty value win (T17b).

## Discovery

Types of `crates/porter/src/daemon/discovery.rs`; the tick is in C3 "Discovery tick (v2)". `FULL_RECHECK_TICKS` (10) is how often the macOS table asks again about descriptors cached as not listening (5 until T14).

| Type | Fields | Notes |
|---|---|---|
| `Listener` | `port`, `pid`, `addr` | One per (socket, owner): a socket shared by several processes gives one listener per owner. `pid` is `UNKNOWN_OWNER` (0) when this user cannot see the owner. Sorted by port, then PID |
| `ProcessInfo` | `pid`, `ppid`, `pgid`, `start_time`, `cwd`, `name`, `cpu`, `rss` | `ppid` is `None` without a parent; `pgid` is `None` on Windows; `start_time` is an opaque start mark compared only for equality: clock ticks since boot on Linux (from `/proc/<pid>/stat`, so a clock step does not change it), seconds since the Unix epoch on macOS and Windows; `start_time_of()` reads it for one PID; `cwd` is `None` when the OS does not let this user read it. `cpu` (percent of one core) and `rss` (bytes) are zero in tables from discovery and filled only by `Metrics::refresh()` |
| `ProcessTable` | processes by PID | From discovery: the listeners' owners and their parents. From metrics: every process, without cwd |
| `DiscoveryStats` | `ticks`, `table_reads`, `owner_resolves`, `process_reads` | Work done since `Discovery::new()`; a steady tick adds to `ticks` and `table_reads` only |
| `process_tree::Usage` | `cpu`, `rss` | `tree_usage()` of a root and every descendant; a root not in the table is zero; a parent cycle left by PID reuse is counted once |

## Classification

`classify()` in `crates/porter/src/daemon/classify.rs` takes a `ProcessInfo`, the (project id, project path) pairs, the user's `settings.system_paths` and the home folder, and returns `Class`. The caller passes canonical paths (`std::fs::canonicalize`; on macOS `/tmp` is `/private/tmp`), the same form as a cwd read from the OS; paths may start with `~`. Paths are compared component by component, so `/work/shop-old` is not inside `/work/shop`. On Windows and macOS the comparison ignores case (NTFS and APFS by default); on Windows it also accepts both separators and the verbatim `\\?\` and `\\?\UNC\` forms.

| Rule | Result | Test |
|---|---|---|
| No cwd | `Foreign { guess: None }`: the UI says "unknown" and guesses nothing. v0.1 counted it as system | `windows_cwd_missing_is_reported_not_guessed` |
| cwd inside a project path | `Project(id)`; the longest project path wins | `classify_guess_by_cwd_prefix` |
| cwd inside a system path | `System`. Built in: `/` on every OS (exact match only), `~/Library` on macOS, `/usr` and `/opt` on Linux, on Windows `%SystemRoot%`, `%ProgramFiles%` and `%ProgramFiles(x86)%` (without the variables `C:\Windows`, `C:\Program Files` and `C:\Program Files (x86)`); the rest comes from `settings.system_paths` | `classify_system_os_paths_per_platform`, `windows_system_folders_come_from_the_environment`, `classify_user_system_paths_setting`, `slash_is_system_only_as_exact_match` |
| Both a project and a system path contain the cwd | The longer path wins; a tie goes to the project. v0.1 checked system first | `project_more_specific_than_system_path_wins` |
| cwd in a folder above exactly one project | `Foreign { guess: Some(id) }`; above several projects, no guess | `classify_guess_by_cwd_prefix` |
| Spaces and non-ASCII characters in paths | Compared like any other text | `classify_path_with_spaces_and_unicode` |
| Case and path forms | `~/Code` and `~/code` match on macOS and Windows, not on Linux; `\\?\C:\x` matches `C:\x` | `mac_paths_compare_case_insensitively`, `windows_verbatim_prefixes_are_stripped` |

## Logs

`crates/porter/src/daemon/logs.rs`:

| Name | Value or shape | Notes |
|---|---|---|
| `MAX_BYTES` | 5 MB | Rotation threshold |
| `KEEP` | 3 | Files kept: `<service>.log`, `.log.1`, `.log.2` |
| `DEFAULT_TAIL`, `MAX_TAIL` | 200, 5000 | `tail()` clamps `n` to 1..=5000; `lines_param()` is v0.1 `clampLines` exactly: `Math.trunc(Number(raw))` clamped to 1..=5000, 200 for a missing, empty or non-finite value |
| `FOLLOW_INTERVAL` | 500 ms | Poll interval of a spawned follower (v0.1 value) |
| `open_for_child(path) -> io::Result<File>` | append mode, parent folders created | On Windows share mode read + write + delete |
| `rotate_if_needed(path) -> io::Result<bool>` | copytruncate | `rotate_with()` takes the threshold and the number of files, for tests. A log past the threshold keeps only its last threshold bytes in `.1`; a failed copy removes the half-made `.1` and leaves the log untruncated; the tick is the only caller |
| `tail(path, n) -> io::Result<Vec<String>>` | last lines without endings | A missing file has no lines; a truncation during the read makes it read again (up to 5 times). Reading backwards copies the window at each 64 KB step, so one line of megabytes costs time quadratic in its length; rotation at 5 MB bounds it |
| `Follower::new(path)`, `Follower::poll()` | lines since the last poll | Starts at the end; survives truncation, rotation and a replaced file (identity: device + inode on unix, volume serial + file ID on Windows, never the creation time, which NTFS tunnelling copies); an error changes no state; an unfinished line is held up to 64 KB |
| `Follower::spawn(path, interval, on_lines, on_error) -> io::Result<FollowHandle>` | a thread | `on_error` gets `FollowError::Read` or `FollowError::Handler`; panics of both handlers are caught. Dropping the handle wakes and joins the thread once the handler in flight returns, so handlers must not block or take a lock the dropper holds, and must never drop their own handle; `FollowHandle::polls()` counts polls |

## Supervisor

`crates/porter/src/daemon/supervisor.rs`:

| Type | Shape | Notes |
|---|---|---|
| `Spec` | `Process` (holding a `Launch`), `Reserved`, `Docker` | What a key stands for; the caller maps the registry onto it |
| `Launch` | `port`, `cmd`, `cwd`, `env` | `cmd[0]` is found through the `PATH` of the service's environment; `cwd` is absolute; `env` is added to the login environment |
| `Config` | `logs`, `state`, `env`, `lookup`, `stop_container`, `on_child_exit`, `start_timeout` (60 s), `stop_grace` (5 s) | `Config::new()` fills the defaults; without a Docker stop a container stop fails with "Docker is not available" |
| `StartError` | `Unknown`, `Reserved`, `NotAProcess`, `NoCommand`, `AlreadyRunning`, `PortTaken { port, holder }`, `Log`, `Spawn` | `Holder { pid, name }` prints as `name (PID n)`, or "a process this user cannot see" |
| `StopError` | `NotOurs`, `Daemon`, `PortStillTaken { port }`, `NotTheSameProcess`, `StillRunning`, `Signal`, `Container` | `Daemon`: a foreign stop aimed at the daemon or its own process group. `Signal` on Windows: "access denied" only for a process still running; one that has exited but stays listed while some handle to it is open is gone (POR-38) |
| `Target` | `Pid { pid, start_time }`, `Container(name)` | The start time comes from the snapshot's `ProcessInfo` |
| `Scope` | `Group`, `Process`, `AlreadyGone`, `Container` | What a foreign stop signalled |
| `Status` | `Starting`, `Running`, `Unhealthy`, `Exited` (holding an `Exit`) | From `status()` (probes the port) or `status_with()` (the caller says whether it listens) |
| `Exit` | `code`, `signal`, `by_us`, `problem` | `problem` only for a crash |
| `ChildExit` | `key`, `exit`, `state_error` | Passed to `on_child_exit`, always on a thread of its own |
| `Owned` | `key`, `pid`, `start_time`, `log`, `running` | `Supervisor::owned()`: every own service, ended ones too until started again; the tick reads statuses and rotates logs from it |

## State file

`state.json` (`crates/porter/src/daemon/state.rs`): an object by service key, each value `{ "pid", "start_time", "log", "port" }` and on Windows `"job"`, the name of the service's Job Object; `start_time` is the start mark discovery reads (`ProcessInfo::start_time`), and `"port"` the port the service was started on (left out when unknown, absent in files written before POR-36; a value that is not a number from 1 to 65535 is read as absent and costs only the port, and keys a later version may add are ignored). `State::load()` returns the state and, for a file that is not a JSON object, a `Broken { path, moved_to, reason }` after moving it to `state.json.bad`; entries without a PID above 1, a start time or a log are skipped. `State::save()` writes `state.json.tmp`, flushes it and renames it over (the folder is not flushed: after a power loss the previous file may be read, and a service started just before is then not re-adopted); on Windows a rename refused because another handle has the file open is tried again for up to half a second.

## Login environment

`crates/porter/src/daemon/login_env.rs`: `Env` is a map of variable names to values. `capture(shell, base)` runs `<shell> -lic "printf '\0'; env -0"` in its own process group with only `base` as its environment, stdin closed and a 15 s limit (`CAPTURE_TIMEOUT`); after the shell exits it takes the output read within half a second, and fails with `LoginEnvError::Shell` (it could not run or finish) or `LoginEnvError::NoPath` (it printed no `PATH`). `parse_env0()` drops what an interactive profile prints before the first variable and keeps values that span lines. `login_env()` uses `$SHELL`, else the user database's shell, else `/bin/sh` on macOS and Linux and the daemon's own environment on Windows.

## Docker

Types of `crates/porter/src/daemon/docker.rs` (C3, "Docker"):

| Type | Fields |
|---|---|
| `Container` | `id`; `name` without the leading `/`; `image`; `ports` — published host ports, sorted, each once (an IPv4 and an IPv6 binding of one port merge; unpublished ports are left out); `compose_project`, `compose_service`, `compose_working_dir`, `compose_config_files` from the labels `com.docker.compose.project`, `com.docker.compose.service`, `com.docker.compose.project.working_dir`, `com.docker.compose.project.config_files` (comma-separated) |
| `ContainerList` | `available: bool`, `containers` |
| `DockerState` | `Available` or `Unavailable { reason }` |
| `Target` | `Target::Name` with the container name, for `container:`; `Target::Compose { file, service }` for `compose:`, with an absolute file |
| `Event` | `Connected`, `Container { action, id }`, `Disconnected { reason }` |
| `DockerError` | `DockerError::Unreachable` with a reason — nothing answered; `DockerError::Refused` with a reason — the engine answered with an error status |
| `Stats` | `cpu` — percent of one core (`cpu_delta / system_delta × online_cpus × 100`), 0 for the first sample, which has no previous reading; `rss` — memory usage minus the inactive page cache (`inactive_file` on cgroup v2, `total_inactive_file` on cgroup v1), or the private working set on Windows |
| `LogLine` | `at` — the engine's timestamp in nanoseconds since 1970, when timestamps were asked for and the line had one; `text` without the timestamp and line end, decoded once the line is whole, so a character cut between two messages survives. A line over 16 KB comes as several messages, each stamped; the line keeps the first timestamp and loses the others. In a multiplexed stream each message is a frame, so a timestamp is looked for at each frame start and after each line end; a TTY container's raw stream has no frames and can be cut anywhere, so its lines are taken whole and a timestamp is looked for after every 16 KB of text (`PARTIAL_MESSAGE`; POR-35 review) |
| `LogStart` | Where a follow starts after a tail: `LogStart::After` with an `Overlap` — `since` the second of the tail's newest line (`tail=all`), dropping each line whose timestamp and text match a tail line in that second (counted) and every line older than the tail, until every such tail line has come again or a line stamped more than 1 s (`OVERLAP_SKEW_NS`, for stdout/stderr stamped slightly out of order) after the tail's newest one arrives; past 2038 `since` is 0 and `tail=<n>` with the same check; `LogStart::Backlog` with `n` — `tail=<n>`, after an empty tail; `LogStart::New` — `tail=0`, for a tail without timestamps |
| `ComposeCommand` | `program`, `args` (as `OsString`, so a non-UTF-8 path passes through), `cwd`, `env` of the `docker compose … up -d` call |

Constants: `DEFAULT_RETRY` 5 s, `DEFAULT_WATCHDOG` 60 s, ping limit 5 s, coalescing window 50 ms, request timeout 60 s (response headers only; streams are not cut), stop grace 10 s, `COMPOSE_TIMEOUT` 600 s. The compose timeout is generous because a first `up -d` may pull images; T9 revisits it together with the supervisor's start timeout.

Messages (`crates/porter/src/strings.rs`): "docker unavailable at <endpoint>: <error>", "docker unavailable: <error>" when the endpoint cannot be worked out, "docker context "<name>" not found", "docker context "<name>" has no docker endpoint", "docker compose up failed: <first line naming an error, or the first three lines>", "TLS endpoints are not supported: …", "cannot read the docker config <path>: <error>".

**Client crate: `bollard` 0.21** (spec §16, builder's choice, 2026-11-26). It is the maintained Docker Engine API client for Rust: async on tokio, typed models generated from the API, events / logs / stats as streams, and the three transports Porter needs — Unix socket, Windows named pipe, TCP — behind its default features. It brings tokio and hyper, which the daemon needs for its own HTTP server anyway. Rejected: writing a minimal HTTP client over the socket by hand (less to compile, but the chunked event, log and stats framing and the named-pipe transport would be ours to get right on three platforms); the smaller `docker-api` and `shiplift` crates (less used and less maintained; bollard is what most Rust Docker tools build on). bollard does not read docker contexts, so Porter resolves the endpoint itself and passes it in; its request timeout covers only the response headers, so the event stream stays open indefinitely. bollard 0.21 joins its `/v1.53` prefix with an absolute path, which drops the prefix: requests go out unversioned and every engine answers them in its own newest version. Porter still negotiates the version for each new client, in case a later bollard sends versioned paths.

## Snapshot

What the daemon pushes to the panel: `crates/porter/src/daemon/snapshot.rs`, serialised in v0.1's shape (field names in `camelCase`, optional fields left out when empty, statuses in kebab case: `running-foreign`, `docker-down`). The panel reads it through `web/src/lib/snapshot.ts`. The fields of v0.1:

| Field | Meaning |
|---|---|
| `at` | Time of the tick |
| `registry` | `{ ok, file, errors }` — whether the registry file is currently valid |
| `dockerOk` | Whether the Docker engine answers |
| `services` | One view per registry service: key `<project>/<service>`, port, kind, status, pid, holder of the port, one-line problem, and `canStart` / `canStop` / `stopNeedsConfirm` |
| `foreign` | Listeners and containers on ports outside the registry, with a guess of their project; `canStop` says which may be stopped |
| `system` | Listeners that are never stopped: system folders and the daemon itself |
| `crashed` | Number of crashed services, used for the app badge |

Statuses, decided by `reconcile()` (C3, "Reconcile", has the full order):

| Status | When |
|---|---|
| `docker-down` | A `docker` service while the engine is unavailable |
| `running` / `unhealthy` | A `docker` service whose own container (`owns()`) is up; `unhealthy` on a failed health check |
| `running` / `starting` / `unhealthy` | A service Porter started and that is still alive: `running` once a listener on the port is its own, `starting` until then, `unhealthy` after 60 s without the port or on a failed health check |
| `crashed` | A service Porter started exited on its own and the port is still free |
| `running` | The port is held by the daemon itself |
| `running-foreign` | Someone else holds the port, from inside the project's folder — probably the same service started by hand |
| `conflict` | Someone else holds the port: another process, a container, or an unknown process only a connect probe sees |
| `stopped` | Nothing holds the port |

Reserved services never get start or stop buttons. Stopping a service held by someone else requires a confirmation; a holder in a system folder, or one whose folder or process cannot be read, cannot be stopped.

v2 adds:

| Type | Added fields |
|---|---|
| `Snapshot` | `activities` — `ActivityView { project, id, title, opened, services }` (`opened` the `YYYY-MM-DD` day it was opened, T15), the keys of each open activity's services; `projects` — `ProjectView { id, blocks, cpu, rss }`, `blocks` the first ports of the project's blocks, `cpu` / `rss` present only while metrics are collected; `blockSize` — `allocation.block_size`, so the panel draws its port strip from the blocks (T15) |
| `ServiceView` | `activity` (the open activity of an activity service); `startTime` of a foreign holder — an opaque process start mark (`ProcessInfo::start_time`): compare only, never display (its unit differs by platform: boot ticks on Linux once T9 lands); `cpu` (percent of one core) and `rss` (bytes) of whatever runs on the port, while metrics are collected |
| `ForeignView` | `startTime` (the same opaque start mark), `cpu`, `rss` |

`registry.errors` items keep v0.1's `Issue { level, code, message, path, line }`, with `path` as keys and indexes (`Issue::path_from_pointer()` turns a registry finding's JSON pointer into that form).

Inputs of `reconcile()` (`crates/porter/src/daemon/reconcile.rs`): `OwnServices { services: key → OwnService { pid, start_time, status }, listener_owners: pid → key }`, `OwnStatus` = `Starting` | `Running` | `Unhealthy` | `Exited` with an `OwnExit { code, signal, by_us, problem }`, `Metrics { processes, containers: name → Stats }`, and `Context` (C3 "Reconcile"). `Probe` = `&dyn Fn(&[u16]) -> BTreeSet<u16>` is the type of `Context::probe`: it takes every registry port without a visible owner at once and returns those that answered (the tick passes `net::listening_among` on macOS, plan T14). A docker service's port is not among them while Docker is down (`docker_service_port_is_not_probed_while_docker_is_down`).

## HTTP API errors

The `{ "error": … }` texts of `crates/porter/src/daemon/api.rs` live in `crates/porter/src/strings.rs`, module `api`. A guard refusal names its guard instead, as v0.1 did: `host`, `origin`, `preflight`, `sec-fetch-site`, `x-porter`.

| Status | When | `error` |
|---|---|---|
| 400 | A POST with a body | a request body is not accepted: commands are named by a service key |
| 400 | No or empty `key` (or `log`) | a key `<project>/<service>` is needed |
| 400 | `stop-foreign` with both targets or none | exactly one target is needed: pid or container |
| 400 | A malformed `pid` | pid must be a whole number above 1 |
| 400 | An empty `container` | empty container |
| 400 | A path with a broken `%` escape | malformed path |
| 400 | An edit parameter outside its operation's list (`cmd`, `cwd`, `env`…) | the panel edits only titles, ports and activities: commands, folders and environment are changed in the registry file |
| 400 | An edit parameter given twice | each parameter is given once |
| 400 | A required edit parameter missing or empty | parameter `<name>` is needed |
| 400 | A `service` edit with neither `title` nor `port` | nothing to change: give a title or a port |
| 400 | An edit `port` that is not 1–65535 | port must be a number from 1 to 65535 |
| 404 | An unknown POST action / `/api/*` path | no such action / no such address |
| 404 | No embedded panel, or no such file and no index | the panel is not built / no such file |
| 405 | A method other than GET and POST | method not allowed |
| 500 | A handler panicked | internal error |

## Daemon actions

`crates/porter/src/daemon/tick.rs` answers the API's actions in v0.1's result shape: `{ "ok": true }`, `{ "ok": true, "scope": "group" | "process" }` for a foreign process stop (`"detail"` when the process was already gone), or `{ "ok": false, "error": … }` with a text from `crates/porter/src/strings.rs`, module `daemon`:

| Action | Refused when | `error` |
|---|---|---|
| start, stop | The key is not in the registry file as it is now (the registry watch is polled before the lookup, under the watch's own lock and never the tick's, POR-31; an invalid file leaves the last valid one) | no service `<key>` |
| start | A process service without a folder (no project `path`, a relative `cwd`) | project `<id>` has no path: nowhere to start |
| start | A reservation | a reservation without a command: nothing to start |
| start | Running already, or being started | already running |
| start | The port answers on 127.0.0.1 or ::1 | port `<port>` is taken: `<holder>` |
| start | The program could not start | did not start: `<reason>` |
| stop | Not started or re-adopted by this daemon | the service was not started by porter: stop it as a foreign process |
| stop | The port is still taken after the stop | port `<port>` is still taken |
| stop-foreign | The target is not in the server's snapshot as stoppable | porter does not stop this process |
| stop-foreign | The PID now belongs to another process | the process changed since the snapshot: look again |
| edit | The writer refused (an unknown project, activity or service; a broken rule; the lock held) | the writer's text, `WriteError` ("Registry writer" above) |

`porter daemon run` (`crates/porter/src/daemon/run.rs`) writes to stderr, from the same module: "port `<port>` is held by `<holder>`: stop it or set PORTER_PORT" (exit 4, `PortTaken`, no retry), "cannot listen on port `<port>`: `<reason>`" (exit 4 when the system refuses the port, `PermissionDenied`; exit 1 for any other bind error), "cannot watch for SIGINT and SIGTERM: `<reason>`" (exit 1, before the port is bound), "`<login shell error>`; services start with the daemon's own environment", "re-adopted `<key>`" for each service an earlier daemon started that still runs, and "`<state.json>` was set aside: `<reason>`". Every one of these also goes to `daemon.log`, timestamped, one write per line, with "porter `<version>` started on 127.0.0.1:`<port>`" (written once the port is bound, before anything can answer), "stopped; services it started keep running" and "panic: …" lines, and on Windows "left the console window it was started with; it runs in the background" when it was the only process on its console (T12). Failures the daemon only reports also go through `daemon::log::line()` (`crates/porter/src/daemon/log.rs`): "rotating `<log>` failed: …" and "following a log failed: …" from `crates/porter/src/daemon/tick.rs`, "HTTP connection: …" from `crates/porter/src/daemon/api.rs`. The commands it runs for itself (`docker compose` in `crates/porter/src/daemon/docker.rs`, the login shell in `crates/porter/src/daemon/login_env.rs`) are built by `crates/porter/src/daemon/spawn.rs`, and `crates/porter/src/daemon/run.rs` maps a refused bind to exit 4 (`bind_refusal()`) and logs "`<signal>` received: stopping" (SIGINT, SIGTERM, Ctrl+C, Ctrl+Break) before "stopped" (T12 review).

The live commands' texts are in module `live` (`docs/functional/02-daemon/live-commands.md`, section 4), `porter daemon install`'s in module `service` (`docs/functional/02-daemon/daemon-install.md`, section 4).

A Docker service starts with `Docker::start()` (`container:`, added to the T7 module for T11) or `Docker::compose_up()` (`compose:`), and stops the container it owns with `Docker::stop()`; their errors pass through as they are.

