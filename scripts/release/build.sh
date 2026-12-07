#!/usr/bin/env bash
# Builds release archives for the given targets (docs/release.md):
#
#   scripts/release/build.sh [--tag vX.Y.Z] [--skip-web] [--smoke-skip <target>]... \
#                            [--smoke-runner <target>=<command>]... [--out <dir>] <target>...
#
#   1. the panel: `npm --prefix web ci && npm --prefix web run build`
#      (--skip-web when web/dist was just built from the same tree);
#   2. per target: `cargo build --release --locked` with PORTER_REQUIRE_UI=1,
#      so a build without the panel fails instead of shipping without it;
#   3. verify-binary.sh (panel embedded, no home paths), smoke.sh (`--version`
#      and the daemon serving the panel; a target this host cannot run
#      directly runs through --smoke-runner, e.g. an emulator, and is skipped
#      only when named with --smoke-skip), package.sh;
#   4. SHA256SUMS over the archives in <dir> (default target/dist).
#
# The version comes from crates/porter/Cargo.toml; --tag must match it. The
# compiler is the one rust-toolchain.toml pins. SKIPPED lines also go to
# $GITHUB_STEP_SUMMARY when it is set.
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
here="$root/scripts/release"
tag='' skip_web=0 out="$root/target/dist"
smoke_skip=() smoke_runner=() targets=()
while [ $# -gt 0 ]; do
  case "$1" in
    --tag) tag="$2"; shift 2 ;;
    --skip-web) skip_web=1; shift ;;
    --smoke-skip) smoke_skip+=("$2"); shift 2 ;;
    --smoke-runner) smoke_runner+=("$2"); shift 2 ;;
    --out) out="$2"; shift 2 ;;
    -*) echo "build.sh: unknown option $1" >&2; exit 2 ;;
    *) targets+=("$1"); shift ;;
  esac
done
if [ ${#targets[@]} -eq 0 ]; then
  echo "usage: build.sh [--tag vX.Y.Z] [--skip-web] [--smoke-skip <target>]... [--smoke-runner <target>=<command>]... [--out <dir>] <target>..." >&2
  exit 2
fi

version="$("$here/version.sh" "$tag")"
echo "build.sh: porter $version for ${targets[*]}"
# One timestamp for every archive: the commit's time (package.sh).
if [ -z "${SOURCE_DATE_EPOCH:-}" ]; then
  SOURCE_DATE_EPOCH="$(git -C "$root" log -1 --format=%ct)"
fi
export SOURCE_DATE_EPOCH

if [ "$skip_web" = 0 ]; then
  npm --prefix "$root/web" ci
  npm --prefix "$root/web" run build
fi

# A native path for rustc on Windows (Git Bash shows /d/a/..., rustc sees D:\a\...).
native() {
  if command -v cygpath >/dev/null 2>&1; then cygpath -w "$1"; else printf '%s' "$1"; fi
}
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
# Panic locations embed source paths: the dependencies' paths under
# ~/.cargo and the crate's own path. Remapped so the published binary names
# no user folder; the last matching prefix wins, so the narrow ones go last.
# CARGO_ENCODED_RUSTFLAGS (0x1f between flags) keeps a path with a space whole;
# it overrides RUSTFLAGS, so flags already in RUSTFLAGS are carried over.
sep=$'\x1f'
flags=()
for f in ${RUSTFLAGS:-}; do flags+=("$f"); done
flags+=("--remap-path-prefix=$(native "$HOME")=/home")
flags+=("--remap-path-prefix=$(native "$cargo_home")=/cargo")
flags+=("--remap-path-prefix=$(native "$root")=/porter")
encoded="$(printf "%s$sep" "${flags[@]}")"
export CARGO_ENCODED_RUSTFLAGS="${encoded%"$sep"}"
unset RUSTFLAGS
export PORTER_REQUIRE_UI=1
export CARGO_PROFILE_RELEASE_STRIP=symbols
# Linux is static musl, linked by the lld that ships with Rust: no C
# toolchain for the target is needed, so one host links both arches.
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld

# The smoke test binds a test port: on a developer machine, under the
# machine-wide lock of AGENTS.md.
lock=()
if command -v lockf >/dev/null 2>&1; then
  mkdir -p "$HOME/.cache"
  lock=(lockf -k "$HOME/.cache/porter-test-ports.lock")
elif command -v flock >/dev/null 2>&1; then
  mkdir -p "$HOME/.cache"
  lock=(flock "$HOME/.cache/porter-test-ports.lock")
fi

skipped() {
  echo "SKIPPED $*"
  if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then echo "SKIPPED $*" >>"$GITHUB_STEP_SUMMARY"; fi
}

for target in "${targets[@]}"; do
  case "$target" in *windows*) exe=porter.exe ;; *) exe=porter ;; esac
  # Into the toolchain rust-toolchain.toml pins; a no-op when present.
  if command -v rustup >/dev/null 2>&1; then
    (cd "$root" && rustup target add "$target")
  fi
  cargo build --manifest-path "$root/Cargo.toml" --release --locked -p porter --target "$target"
  bin="$root/target/$target/release/$exe"
  "$here/verify-binary.sh" "$bin" "$root/web/dist"
  skip=0
  for s in ${smoke_skip[@]+"${smoke_skip[@]}"}; do [ "$s" = "$target" ] && skip=1; done
  runner=''
  for r in ${smoke_runner[@]+"${smoke_runner[@]}"}; do
    [ "${r%%=*}" = "$target" ] && runner="${r#*=}"
  done
  if [ "$skip" = 1 ]; then
    skipped "smoke $target: --smoke-skip (this host cannot run it)"
  else
    SMOKE_RUNNER="$runner" ${lock[@]+"${lock[@]}"} bash "$here/smoke.sh" "$bin" "$version" "$root/web/dist"
  fi
  "$here/package.sh" "$version" "$target" "$bin" "$out"
done

"$here/checksums.sh" "$out"
echo "build.sh: archives in $out:"
(cd "$out" && ls -l porter-* SHA256SUMS)
