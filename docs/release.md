# Cutting a release

How Porter's release archives are built, checked and published. Why it is built this way: spec [§12.1](superpowers/specs/2026-11-26-porter-v2-design.md) and its key decisions log, rows "Releases and signing", "Linux release libc", "Where release archives are built" and "Rust toolchain pinned for releases". The install scripts and the Homebrew formula that download these archives are described separately, by their own change (plan T17b).

## Archive contract

The install scripts and the Homebrew formula read these names. Changing any of them breaks every install channel at once: change them together, never one side.

| What | Contract |
|---|---|
| Version | `crates/porter/Cargo.toml`'s `version`, without a leading `v`. `porter --version` prints `porter <version>` |
| Tag | `v<version>`. A tag that does not match `Cargo.toml` fails the build (`scripts/release/version.sh`) |
| Targets | `aarch64-apple-darwin`, `x86_64-apple-darwin`, `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl`, `x86_64-pc-windows-msvc` |
| Names | `porter-<version>-<target>.tar.gz` for macOS and Linux, `porter-<version>-x86_64-pc-windows-msvc.zip` for Windows |
| Contents | at the top of the archive, no folder: `porter` (`porter.exe` on Windows, mode 0755), `LICENSE`, `README.md`. Owner 0/0, no names; no macOS extended attributes |
| Reproducible | every file's time is `SOURCE_DATE_EPOCH`, the commit time of the built commit; ustar entries, `gzip -n`, zip in UTC without extra time fields: the same binary always packs to the same bytes |
| `SHA256SUMS` | `sha256sum` format (`<hash>  <name>`), one line per archive, all five, sorted by name |

## What builds where

| Targets | Where | How |
|---|---|---|
| macOS arm64, x64 | a Mac | `scripts/release/build.sh` (Rust's `x86_64-apple-darwin` target; Rosetta runs the x64 smoke test) |
| Linux x64, arm64 | `.github/workflows/release.yml` on ubuntu; locally in Docker | static musl, linked by `rust-lld` for both arches. On the runner the arm64 binary's smoke test runs through user-mode QEMU (`qemu-aarch64-static`, or `qemu-aarch64` from `qemu-user` on images that no longer ship `qemu-user-static`). Locally: `scripts/release/build-linux-docker.sh` |
| Windows x64 | `.github/workflows/release.yml` on windows | `scripts/release/build.sh` under Git Bash; zipped with 7-Zip |

Every build uses the compiler `rust-toolchain.toml` pins: rustup picks it on the Mac and in CI (the workflows read the channel from the file), and the Docker build's image is `rust:<that version>`. So all five binaries carry the same `/rustc/<commit>` paths of the standard library; one release from two compilers was the reason to pin.

No macOS runner is used (a macOS minute costs ×10, `AGENTS.md`). One release workflow run is about 12 ubuntu minutes for Linux (QEMU included), 15 Windows minutes (×2) and a minute for the draft: roughly 45 units of a task's 100 (an estimate, not yet measured on a run). The job timeouts cap a hung run at 30 + 30 × 2 + 5 = 95 units. The two macOS archives took 1 min 47 s on a 12-core Apple Silicon Mac from a cold `target` folder.

## What every build checks

`scripts/release/build.sh <target>...` does, per target:

1. Builds the panel (`npm --prefix web ci`, `npm --prefix web run build`) once, unless `--skip-web`.
2. `cargo build --release --locked` with `PORTER_REQUIRE_UI=1`: `crates/porter/build.rs` fails the build when `web/dist` has no `index.html`, instead of shipping a binary that answers "the panel is not built". Symbols are stripped.
3. Remaps source paths (`--remap-path-prefix` for the home folder, `CARGO_HOME` and the checkout) so panic locations read `/cargo/registry/...` and `/porter/crates/...`. The flags go through `CARGO_ENCODED_RUSTFLAGS`, so a path with a space stays whole; flags already in `RUSTFLAGS` are kept. Without it a binary built on a developer's machine holds that person's home path; measured 2026-12-07, and `scripts/release/verify-binary.sh` failed that binary.
4. `scripts/release/verify-binary.sh`: the binary contains the line of the built panel's index.html that loads a hashed asset and the name of every hashed file under `web/dist/assets` (a generic `<!doctype html>` would prove nothing), and no path under `$HOME`, in its Windows forms too under Git Bash.
5. `scripts/release/smoke.sh`: the port must be free first; `porter --version` prints `porter <version>`, and `porter daemon run` with a throwaway `PORTER_HOME` on port 7722 serves the panel's `index.html` byte for byte while the daemon is still alive (so no other process answered). Every wait is bounded: each request 2 s, the start about 10 s, the stop 5 s before a forced kill (`taskkill /F /T` on Windows). On a developer machine it runs under the test port lock (`AGENTS.md`). `--smoke-runner <target>=<command>` runs a binary of another arch through an emulator; `--smoke-skip <target>` skips the test and prints a `SKIPPED` line, also to the run's Summary page in CI.
6. `scripts/release/package.sh` packs the archive; at the end `scripts/release/checksums.sh` writes `SHA256SUMS` over the archives in the output folder (`target/dist` by default).

`tests/scripts/release.test.ts` holds the contract: names, contents, owner, timestamps and byte-identical repacking, `SHA256SUMS`, the tag check, the failures of `verify-binary.sh`, the draft step's handling of a stale `SHA256SUMS` (against a fake `gh`) and the smoke test's refusal of a taken port.

## Steps

1. **Prepare on a branch.** Set the version in `crates/porter/Cargo.toml` and refresh `Cargo.lock` (`cargo update -p porter --offline`). Turn `docs/release-notes/v<version>-draft.md` into `docs/release-notes/v<version>.md`. Merge into `main` after a green full matrix, as for any branch.
2. **Tag `main`.** `git tag v<version>` on the merge commit, then `git push origin v<version>`. The tag starts only `release.yml`: `checks.yml` runs for branches, and `main` already ran the matrix. The workflow builds Linux and Windows and `scripts/release/draft.sh` creates the draft release `v<version>` with those three archives (the notes are `docs/release-notes/v<version>.md`, else the draft file). A re-run refills the draft; a published release is never touched. If the draft already holds `SHA256SUMS`, the re-run deletes it, since it no longer matches, and says on the run's Summary page that step 3 must run again.
3. **The Mac half.** On a Mac with `gh` signed in, with the tag checked out and a clean tree (the script refuses otherwise): `scripts/release/publish-macos.sh v<version>`. Run it as it is, not under `lockf`: `build.sh` takes the test-port lock itself for the smoke test, and an outer lock makes it wait for itself (v2.0.0, 2026-12-08). It builds and checks both macOS archives, downloads the three from the draft, writes `SHA256SUMS` over all five (it refuses if one is missing), checks them with `shasum -c` and uploads the macOS archives and `SHA256SUMS`.
4. **Check the draft.** Six assets: five archives and `SHA256SUMS`. Download one archive for your platform, unpack it and run `porter --version`.
5. **Publish** the draft on GitHub. Only then do the install scripts and the Homebrew formula see it.

A dry run without a tag: `workflow_dispatch` of `release.yml` on a branch creates a draft named after `Cargo.toml`'s version (between releases a `-dev` version, for example `v2.1.0-dev`). Delete that draft afterwards; it creates no tag until published.

## Building locally only

```bash
scripts/release/build.sh aarch64-apple-darwin x86_64-apple-darwin   # on a Mac
scripts/release/build-linux-docker.sh                                # Linux, from HEAD
ls target/dist
```

`scripts/release/build-linux-docker.sh` feeds `git archive HEAD` plus the panel built on the host into a `rust:<pinned version>` container (`PORTER_RUST_IMAGE` overrides it) with `CARGO_BUILD_JOBS=2`, and reads the archives back from its output: commit first. The container is removed at the end. Rust targets it needs on a Mac: `rustup target add x86_64-apple-darwin`.

## Not covered yet

- `cargo install --git` builds without the panel: `web/dist` is not in git, so the daemon answers "the panel is not built". Open for the install channels (T17b).
- The macOS and Windows binaries are unsigned (spec §12.1: signing is release 3).
