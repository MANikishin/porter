# Feature tree

**Updated:** 2026-12-09

What Porter does, feature by feature: one folder per functional block (`NN-block-name/`), a `README.md` per block and one document per feature. This tree is the source of truth for "what is done": every feature has a status and a link to its document.

The tree describes Porter v2 (the Rust binary, spec [2026-11-26-porter-v2-design.md](../superpowers/specs/2026-11-26-porter-v2-design.md)) and grows ticket by ticket. v0.1 is described at the architecture level only — [docs/architecture/](../architecture/README.md).

## Blocks

| Block | Features | Status |
|---|---|---|
| [01 Registry](01-registry/README.md) | `check`, `list`, writes and hand edits, `book`, `add`, `service`, `release`, `history`, `adopt`, `migrate` | in progress |
| [02 Daemon](02-daemon/README.md) | `daemon run`, registry edits from the panel, `status`, `start`, `stop`, `logs`, `ui`, `daemon install` / `uninstall` | in progress |
| [03 Agent](03-agent/README.md) | the agent skill `skills/porter/SKILL.md`, command help | done |
| [04 Install](04-install/README.md) | install scripts, the Homebrew formula | in progress |

## How to add a feature

1. The block folder exists? If not, create it with a `README.md` from [docs/templates/block.md](../templates/block.md).
2. Copy [docs/templates/feature.md](../templates/feature.md) into the block folder, fill every section.
3. Add a row to the block README and to the table above.
4. Run `npm run docs:audit` — paths and function names in the new document must resolve.

Rules of what goes where: [DOCUMENTING.md](../DOCUMENTING.md).
