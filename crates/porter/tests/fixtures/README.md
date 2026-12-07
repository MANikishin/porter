# Test fixtures of the `porter` crate

Every value here is made up. Never copy values from a real machine's registry, process table or Docker list into a fixture.

| Path | What it is | How it is made |
|---|---|---|
| `registry/` | Registry v2 files for the parser, the rules and the writer. The first line of each (`# expect: …`) states the expected result; `tests/ajv-cli-parity.test.ts` runs `ajv-cli` over the same files | By hand |
| `service_manager/` | The launchd plist, systemd unit and Task Scheduler XML that `porter daemon install` renders for a made-up `Spec` | By hand: golden files of `crates/porter/tests/service_manager.rs`, compared with LF line endings; after a deliberate change to a renderer, update the file to its new output and review the diff |
| `v01-cmd-scalars.json` | What v0.1 ran for each plain scalar in a service's `cmd` or `env`: its YAML 1.2 core reading through JavaScript's `String`. `porter migrate` must write the same text (`crates/porter/tests/migrate.rs`) | `node scripts/v01-cmd-scalars-golden.ts > crates/porter/tests/fixtures/v01-cmd-scalars.json`. The script needs only the `yaml` package at v0.1's version (a dev dependency of the root `package.json`), so it still runs |
| `v01-snapshot.json` | A snapshot of the v0.1 daemon in which every optional field appears; the Rust snapshot must keep every field with the same JSON type (`snapshot_json_field_names_match_v01` in `crates/porter/tests/reconcile.rs`) | **Frozen.** It was written by v0.1's own reconcile, which was removed with the Node daemon in T19, so it cannot be regenerated from this tree. To reproduce it, check out the tag `v2-last-with-node` (commit `d90cb26`, the last one with the v0.1 sources and the script), run `npm ci` there and then `npx tsx scripts/v01-snapshot-golden.ts`. This works only in the private history: once Porter is published from a new history (spec §12a), neither the tag nor the commit exists there, and the fixture stays frozen with no way to regenerate it. That is deliberate: v0.1's snapshot shape does not change any more. Never edit it by hand: it is the record of what v0.1 sent |

The e2e registry `tests/fixtures/e2e-registry.v2.yaml` is not here: it is generated from `tests/fixtures/e2e-registry.yaml` by `migrate_e2e_fixture` with `PORTER_REGENERATE_FIXTURES=1` (`crates/porter/tests/migrate.rs`).
