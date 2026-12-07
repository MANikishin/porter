# <Feature name — as in the feature tree>

<!--
Template of a feature document. Copy to docs/functional/<NN-block>/<feature>.md.
Rules: docs/DOCUMENTING.md, section 2.
Keep every section: if there is nothing to say, write "none" and why.
Paths and function names go in backticks (the audit checks them); never leave a placeholder inside backticks.
User-facing texts are quoted exactly as they appear in the CLI or the panel.
-->

**Block:** <NN block> · **Status:** <planned / in progress / done / removed> · **Spec:** <link to docs/superpowers/specs/… or "none"> · **Updated:** <YYYY-MM-DD>

<One or two sentences: what the feature gives the user, in the user's words, without technical terms.>

---

## 1. Purpose

Which problem of the user the feature solves, and what happens without it.

## 2. How to use it

The user's path step by step. Separately: what the user sees on an error (exact messages and exit codes) and in an empty state.

| Step | Action | Result |
|---|---|---|
| 1 | | |

## 3. Rules

Verifiable statements about the behaviour — what the feature guarantees. Each one with the test that holds it.

| # | Rule | Held by |
|---|---|---|
| 1 | <action → result with a number, text or code> | <test file and test name> |

## 4. Messages and what to do about them

For every check, warning or error the user can see: what it means, where it comes from, what to do — the exact command, file or button. No internal words.

| Message | Means | What to do |
|---|---|---|
| | | |

## 5. How it is built

- **Code:** modules and files, full paths from the repository root.
- **API / CLI:** routes or commands, parameters, what they return.
- **Data:** which files or registry fields it reads and writes.
- **Place in C4:** component in `docs/architecture/c3-components.md`.

## 6. Relations and boundaries

- **Depends on:** features it cannot work without.
- **Feeds:** features that use its result.
- **Out of scope:** what it deliberately does not do, and where that lives.

## Key decisions log

| Decision | Choice |
|---|---|
| | |

## Open questions

-

## History

| Date | Change |
|---|---|
| | |
