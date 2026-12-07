# Contributing to Porter

Thanks for helping. Porter v2 is being finished and several questions are still open ([docs/PASSPORT.md](docs/PASSPORT.md), "Open questions"), so **for anything bigger than a bug fix, open an issue first** and describe what you want to change. That saves you from writing code for a direction the project is leaving.

By participating you agree to the [Code of Conduct](CODE_OF_CONDUCT.md).

## License of contributions

Porter is released under the [MIT License](LICENSE). By submitting a pull request you agree that your contribution is licensed under the same MIT License.

## Ways to help

- **Report a bug** — use the bug report form. Include your OS and its version, the output of `porter --version`, the Porter commit and, if relevant, a minimal registry that reproduces the problem. Replace real project names, paths and anything personal with made-up ones.
- **Suggest a feature** — use the feature request form; describe the problem you have before the solution you imagine.
- **Fix something** — pick an issue, say you are on it, open a pull request.
- **Security problems** — never in a public issue; see [SECURITY.md](SECURITY.md).

## Set up

Requirements: macOS, Linux or Windows; Rust through rustup, which installs the version `rust-toolchain.toml` pins, with `rustfmt` and `clippy`, on the first `cargo` command in the repository; Node.js 22.18+ and npm for the panel, the end-to-end tests and the documentation audit. Docker is optional (tests that need it are skipped without it).

Porter is one Rust crate, `crates/porter/`, in a Cargo workspace at the repository root:

```bash
cargo build                                # builds the porter binary into target/debug/
cargo test                                 # unit and integration tests
cargo fmt --all --check                    # formatting
cargo clippy --all-targets -- -D warnings  # lints; a warning fails CI
```

The panel (`web/`) and the checks that run on Node:

```bash
npm ci
npm --prefix web ci
npx vitest run       # panel logic, schema checks, the documentation audit's own tests
npx tsc --noEmit     # type check of the tests and scripts
npm --prefix web run typecheck
npm run e2e          # Playwright tests of the panel against `porter daemon run` (builds the panel first)
                     # run `cargo build -p porter` once first: a cold build can outlast the 120 s start timeout
npm run docs:audit   # documentation-vs-code audit
```

`cargo build` embeds the panel from `web/dist` when it exists; without `npm --prefix web run build` the daemon answers `/` with "the panel is not built". Running the panel while you work on it: start a daemon (`porter daemon run`, or the one `porter daemon install` keeps running), then `npm --prefix web run dev` serves the panel with hot reload on port 7721 and proxies `/api` to the daemon on 7720.

Tests start real processes on ports 7722–7725. If something else on your machine uses them, those tests fail; stop it or change the ports locally.

## How we work

### Tests first

Write a failing test before the code that makes it pass, for bug fixes too: the test reproduces the bug. Rust tests sit next to the code (`#[cfg(test)]`) or in `crates/porter/tests/`; the panel's logic is tested in `tests/web/` and the panel itself in `tests/e2e/`.

Tests must not depend on what happens to run on your computer. Use made-up fixtures (`crates/porter/tests/fixtures/`, `tests/fixtures/`) and the ports above, never a port or a process that only exists on your machine.

### No personal data

This is a rule for everything you add: no real home paths, user names, project names from your own registry, e-mail addresses, tokens or captured command output from your machine. New fixtures and examples must use made-up values (`~/code/my-app`, `demo`, `example.com`). This includes commit messages.

The git history of v0.1 still holds personal data — see "Known limitations" in [docs/PASSPORT.md](docs/PASSPORT.md). Never copy values from it into new files.

### Ports

Porter's own block is 7720–7729: 7720 — the daemon, 7721 — the panel dev server, 7722–7725 — tests. Do not use tool defaults such as 3000, 5173 or 8000 in code, tests or examples.

### Interface

The panel is built on [shadcn/ui](https://ui.shadcn.com) (Radix primitives) with Tailwind; components live in `web/src/components/ui/` and are restyled through the theme tokens in `web/src/index.css` (the palette is the author's decision, recorded in `docs/functional/02-daemon/panel.md`; one `--radius` of 2 px stands for the whole radius scale, line icons end square (`.lucide` there), focus is the `focus-line` utility (a solid 1 px outline); a text in a line of the list or the header is a block with the `cap-line` utility, which centres it by its cap height (the row's ":", whose ink stops at the x-height, takes `ex-line`), never nudged by a margin in pixels; a control's box stands on whole CSS pixels, never on a half, which each browser rounds its own way; hovers darken through the `--primary-hover` and `--destructive-hover` tokens, never fade with opacity). Prefer an existing component, then a shadcn component, then a composition of shadcn primitives, and only then a hand-written one — and say in the pull request why the earlier options did not fit.

### Documentation

Every change that alters behaviour updates the docs in the same pull request. Where each kind of document lives and how the documentation audit works is described in [docs/DOCUMENTING.md](docs/DOCUMENTING.md). In short:

- Architecture of the current code — `docs/architecture/`.
- Designs for new work — `docs/superpowers/specs/YYYY-MM-DD-<topic>-design.md`, each with a "Key decisions log".
- Dates in file names always as `YYYY-MM-DD` at the start.

### Commits

One logical change per commit, message in English, imperative mood. A commit that touches `web/src/`, `crates/` or `schema/` must end with a `Docs-Touch` trailer saying which docs it updated:

```
Fix log follow after rotation

Docs-Touch: docs/architecture/c3-components.md
```

Other forms: `Docs-Touch: none (refactor, behaviour unchanged)` or `Docs-Touch: ?` when you changed behaviour but do not know which doc it belongs to — that is a valid answer and better than a guess. All trailers go in the **last paragraph** of the message, with no blank line between them (otherwise git does not see them). CI fails on a domain commit without the trailer.

### Pull requests

- Keep them small and focused; describe what changed and why.
- The three `cargo` checks above pass, and so do `npx vitest run`, `npx tsc --noEmit`, `npm --prefix web run typecheck` and `npm run docs:audit -- --check`.
- CI runs on every push. To keep the bill of a private repository down, branch pushes and pull requests run the Rust checks on Linux only; the full matrix (macOS, Linux, Windows) runs on a manual `workflow_dispatch` before a merge and on every push to `main`. A branch is merged only after a green full-matrix run on its last commit.
- Screenshots for visible changes to the panel.
- Pull requests are merged into `main` with a **merge commit only**. Squash and rebase merges are switched off on purpose: they rewrite commit SHAs and break the documentation audit, which counts trailers from a fixed commit (`trailerSince`, see [docs/DOCUMENTING.md](docs/DOCUMENTING.md), section 4). For the same reason, do not rewrite history that is already on `main`.
