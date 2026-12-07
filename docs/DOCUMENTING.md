# Where documentation goes

The single entry point. If you do not know where to put something you wrote, the answer is here.

Three layers keep the documentation honest: **this map** (what goes where), **`Docs-Touch` trailers** in commits (which docs a change touched), and an **automated audit** (`npm run docs:audit`) that checks the docs against the code.

---

## 1. Map

| Where | What goes there | Created when | Read by |
|---|---|---|---|
| `README.md` | What Porter is, status, install and run, links onward | Exists; updated when install steps, commands or status change | Anyone who finds the project |
| `CONTRIBUTING.md` | How to set up, test, commit and open a pull request | Exists; updated when the workflow changes | Contributors |
| `CODE_OF_CONDUCT.md` | Contributor Covenant 2.1 | Exists; changed only to update the covenant version or contact | Everyone in the community |
| `SECURITY.md` | How to report a vulnerability; threat model and protections of the daemon | Exists; updated with every change to request guards in `crates/porter/src/daemon/api.rs` | Security researchers, users |
| `LICENSE` | MIT | Exists | Everyone |
| `AGENTS.md` | Rules for AI agents working in the repository: where the docs are, trailers, tests first, ports, no personal data, gotchas that will hit the next agent | Exists; a paragraph is added when someone steps on a rake that will repeat | Every agent, automatically |
| `docs/PASSPORT.md` | Project summary: purpose, audience, status, what exists, open questions | Exists; updated when status, direction or open questions change | Anyone entering the project |
| `docs/architecture/` | C4 description of the **current** code: `README.md` (levels, legend, architecture key decisions log), `c1-context.md`, `c2-containers.md`, `c3-components.md`, `c4-code.md`. Checked against the code by the audit | Exists; updated in the same pull request as the code | Whoever designs, reviews or changes the code |
| `docs/functional/` | **Feature tree**: a folder per functional block (`NN-block-name/`) with a block `README.md` and a document per feature; `README.md` at the root lists blocks, features and statuses. Checked against the code by the audit | A feature document — by the change that builds the feature; a block README — with the block's first feature | Whoever changes a feature; later — the source of user guides |
| `docs/templates/` | `feature.md`, `block.md`. Outside the audit — they contain placeholders | Changes when the set of sections of a feature document changes | Whoever writes a feature document |
| `docs/superpowers/specs/` | Designs: what we build and how, before it is built. Name `YYYY-MM-DD-<topic>-design.md`. Every spec has a **"Key decisions log"** near the end, before "Open questions" | Before work on a new feature or a change of direction | Whoever plans and implements the work |
| `docs/superpowers/plans/` | Step-by-step implementation plans for a spec. Name `YYYY-MM-DD-<topic>.md` | After the spec is approved, before implementation | The implementer |
| `docs/release.md` | Release runbook: the archive contract shared with the install channels, what builds where, the checks of a release build, the steps to cut a release | Exists (T17a); updated with every change to `scripts/release/` or `.github/workflows/release.yml` | Whoever cuts a release; whoever writes an install channel |
| `docs/release-notes/` | Release notes, one file per release; a draft is `vX.Y.Z-draft.md` until the release. Measured numbers the spec asks to report (the idle budget) go here | With the first release's draft (T14); the release pipeline (T17) takes it over | Users upgrading; whoever cuts a release |
| `docs/kanban/` | Status board of one plan: same file name as the plan, a flat checklist with `[ ]` new, `[/]` in progress, `[?]` testing, `[x]` done | Together with a plan of 3+ tasks | The implementer; anyone following progress |
| Code comments | "Why it is like this" at the line where it matters | With the code | Whoever edits that line |

**History of v0.1.** The original v0.1 design spec, plans, boards and migration notes (in Russian) are not in the tree: they live in the private history under the tag `v0.1.0-node-legacy`, which the public history does not carry (spec §12a).

### Deliberately not in the map

- **User guides.** They will be written from the feature documents once the feature set of the next version is decided.

### Naming

- A date in a file or folder name is always `YYYY-MM-DD` and always **at the start**: `2026-11-26-registry-format-design.md`. Any other order sorts wrongly in every file list.
- Other names: lowercase, words separated by dashes.
- Documentation is in English only; no translations are kept.

---

## 2. Adding to a doc or starting a new one

1. **Is there a doc about this?** Find it in the map or in the feature tree and extend it.
2. **New feature?** Start it from the template and add a row to the feature tree.
3. **The change touched several features?** Describe it **once**, where the mechanism lives, and link from the others. The same thing told in two docs will diverge — it is a matter of time.
4. **A mechanism shared by several places?** A candidate for its own doc. The sign: two docs started retelling it.
5. **A decision was made?** A row in the key decisions log of the spec, of the feature doc or of `docs/architecture/README.md`. A replaced decision is struck through and stays — the history of choices is the point of the log. Never split a log table with a blank line: the part after it stops being part of the table.

> **Draw a boundary in both directions.** When doc A hands a topic to doc B, A keeps a link and B says "this is here, that is in A". A one-sided boundary turns into two descriptions of the same thing within a month.

What goes into a feature doc:

- **Rules** are verifiable statements about behaviour, each with the test that holds it.
- **Messages the user sees** — each with what it means and what to do, in words a person who has never seen the code understands.
- **How it is built** — full paths from the repository root and names from the code: the audit checks them. Do not retell the code; write what the code does not show: relations, reasons, measured numbers.
- **The code is the source of truth**, not a neighbouring doc: the neighbouring doc is usually the outdated one.
- **Found a defect while documenting?** Do not fix code in a documentation change. Write it down as an open question and raise an issue.

---

## 3. Trailers: `Docs-Touch` in commits

A commit that touches the domain carries a trailer:

```
Docs-Touch: docs/architecture/c3-components.md, docs/functional/01-registry/check.md
Docs-Touch: none (refactor, behaviour unchanged)
Docs-Touch: ?  (behaviour of X changed, not sure which doc)
```

**`?` is a valid answer** and better than a guessed `none`: the first ends up in the queue of whoever does the next documentation pass, the second disappears forever.

> **Gotcha.** Git reads trailers **only from the last paragraph** of the message. A blank line between `Docs-Touch:` and `Co-Authored-By:` breaks the block — the trailer is there for your eyes but not for git. All trailers go together at the end. Check with `git log -1 --format='%(trailers:key=Docs-Touch,valueonly)'`.

### A trailer is a hypothesis

The author of a change sees the change but not every doc it affects. A documentation pass **checks and extends** the trailer: who else references the changed module, whether a shared mechanism appeared, whether a topic moved between docs, whether there is a new module.

### What needs a trailer

A commit touching `web/src/`, `crates/` or `schema/` (kept in sync with `domainPrefixes` in `docs-audit.config.json`, which also lists `src/` and `bin/`, the v0.1 code removed in T19, so the trailers of commits from that time stay checked). Commits that touch only tests, scripts, configuration or docs do not need one.

A domain commit without a trailer fails `npm run docs:audit -- --check` and CI.

---

## 4. The automated audit

`scripts/docs-audit.ts`, configured by `docs-audit.config.json`, tested by `tests/scripts/docs-audit.test.ts`.

```bash
npm run docs:audit                       # report
npm run docs:audit -- --check            # exit 1 on findings not in the baseline (CI runs this)
npm run docs:audit -- --update-baseline  # rewrite the baseline — only with an explicit decision
```

It reads every `.md` under `docs/functional/` and `docs/architecture/`, plus the root documents listed in `extraDocFiles` (`README.md`, `SECURITY.md`, `CONTRIBUTING.md`, `AGENTS.md`), and checks:

| Check | Finds |
|---|---|
| `path` | A path in backticks that does not exist in the repository |
| `ambiguous` | A shortened path that matches several files — write it out in full |
| `api` | A backticked call `name(...)` whose name is not declared anywhere in the code. TypeScript and Rust declarations both count; a Rust path call `Type::name()` is checked by its last segment |
| `module` | A module of the domain (`web/src/lib/`, `web/src/hooks/`, `crates/*/src/**` two levels deep) mentioned in no doc |
| `drift` | A code file committed later than a doc that references it (references to other Markdown documents are not tracked). Times are compared as instants, so commits in different time zones (a UTC merge on GitHub, a local commit in UTC+3) order correctly; notes print both times in UTC. A merge counts as touching the files it changed itself (a conflict resolution), not the files it merely brought in: newer code merged in under a doc nobody re-read is real drift |
| `trailer` | A domain commit without `Docs-Touch` since `trailerSince` |

The baseline (`docs/functional/.audit-baseline.json`) is the accepted debt — a **list of findings, not a counter**, so closing an old finding cannot pay for a new one. Do not rewrite it to make the check pass: that buries other people's findings in the snapshot.

| Step | State |
|---|---|
| Script, config, tests | Enabled 2026-11-26 |
| Baseline | Taken 2026-11-26 |
| `Docs-Touch` trailers (`trailerSince`) | Required for every commit after `trailerSince` of `docs-audit.config.json`: `324c089` (2026-11-26) in the private history, the first commit of the public history once Porter is published from a new one (spec §12a; set by `scripts/publish/new-history.ts`). `trailerSince` never moves forward: that would be an amnesty for everything in between |
| CI | `.github/workflows/checks.yml` runs the audit, the type checks and the tests on every branch push (not on tags, which start only the release workflow), every pull request and on `workflow_dispatch`. The Rust job runs on ubuntu for branches and pull requests, and on macOS, Linux and Windows for `workflow_dispatch` and `main` (the CI cost rule in `AGENTS.md`) |

### Merging into `main`: merge commits only

`trailerSince` is a commit SHA, and the trailer check walks `trailerSince..HEAD`. **Branches go into `main` with a merge commit only** (`git merge --no-ff`, or "Create a merge commit" on GitHub). Squash and rebase merges are forbidden: they rewrite commits, so the SHA in `trailerSince` may disappear from `main`, and the commits of the branch lose their trailers or get new SHAs.

An unknown or unreachable `trailerSince` makes `npm run docs:audit -- --check` fail with an explanation instead of silently skipping the check.

If a squash or rebase merge has happened anyway, there is exactly one allowed exception to "`trailerSince` never moves forward": move it to the SHA of the merge result — **and only if no commits lie between the old and the new value**, so nothing is amnestied. Anything else is fixed by restoring history, not by moving the value.

The public history is the other case where the value changes: `324c089` is not a commit there. `scripts/publish/new-history.ts` builds that history as two commits, the whole tree and then `trailerSince` set to the first commit, so no commit lies between them and nothing is amnestied (runbook `docs/superpowers/plans/2026-12-07-publication.md`).

### What the audit does not catch

- **The reverse direction.** It sees "the doc names a function that does not exist", but not "the code gained behaviour the doc is silent about". That is the job of the person — or agent — doing the documentation pass: read the diff.
- **Correctness of content.** A doc can name every function correctly and still describe last year's model.

> **Editing a doc clears all its `drift` findings at once**, because the check compares commit dates. Touch a doc only together with actually checking its content against the code; otherwise the cleared finding is a lie recorded in git.

---

## 5. Gotchas of this project

- **The `api` check treats any backticked `name(` as a call** — including `max(a)` or `Promise.all(...)` written without the object. Mentioning a removed function with parentheses, even in a "removed decisions" section, creates a finding: write it without parentheses.
- **Root documents are audited too.** `SECURITY.md` names `crates/porter/src/daemon/api.rs`, so any change to the request guards flags `SECURITY.md` with `drift` until its protection table is re-checked.
- **Paths under `~` are not checked.** `~/.porter/logs/...` and similar runtime locations are prose for the audit; only repository paths are.
- **The architecture docs reference every module**, so most code commits create `drift` findings on `docs/architecture/c3-components.md`. That is intended: it is the reminder to re-read C3. Clear it by checking the component's row, not by touching the file.

---

## 6. Checklist for a change

- [ ] Behaviour changed → the feature doc and its row in the feature tree; architecture changed → `docs/architecture/`
- [ ] A decision was made → a row in the right key decisions log
- [ ] `Docs-Touch` in every domain commit (or `none` with a reason, or `?`)
- [ ] Stepped on a rake that will repeat → a paragraph in `AGENTS.md`
- [ ] Status, direction or open questions changed → `docs/PASSPORT.md`
- [ ] `npm run docs:audit -- --check` passes
