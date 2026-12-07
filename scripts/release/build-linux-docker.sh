#!/usr/bin/env bash
# Builds the two Linux archives (x86_64 and aarch64, static musl) in a Docker
# container, from the committed tree, on a developer machine:
#
#   scripts/release/build-linux-docker.sh [--tag vX.Y.Z] [--out <dir>]
#
# The tree goes in as `git archive HEAD` plus the panel built here (AGENTS.md:
# copy the tree, never bind-mount it), so commit first. The archives come
# back as a tar on stdout; SHA256SUMS of <dir> is rewritten afterwards.
# The image is $PORTER_RUST_IMAGE (default rust:<the version rust-toolchain.toml
# pins>, so the Linux binaries come from the same compiler as the macOS ones).
# The release workflow builds the same targets on an ubuntu runner without Docker.
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
tag='' out="$root/target/dist"
while [ $# -gt 0 ]; do
  case "$1" in
    --tag) tag="$2"; shift 2 ;;
    --out) out="$2"; shift 2 ;;
    *) echo "build-linux-docker.sh: unknown argument $1" >&2; exit 2 ;;
  esac
done
"$root/scripts/release/version.sh" "$tag" >/dev/null
if [ -n "$(git -C "$root" status --porcelain)" ]; then
  echo "build-linux-docker.sh: the tree has uncommitted changes; the container gets HEAD only" >&2
fi

npm --prefix "$root/web" ci
npm --prefix "$root/web" run build

work="$(mktemp -d)"
name="porter-release-linux-$$"
trap 'docker rm -f "$name" >/dev/null 2>&1 || true; rm -rf "$work"' EXIT
git -C "$root" archive --format=tar HEAD >"$work/tree.tar"
COPYFILE_DISABLE=1 tar --no-xattrs -rf "$work/tree.tar" -C "$root" web/dist 2>/dev/null \
  || tar -rf "$work/tree.tar" -C "$root" web/dist

mkdir -p "$out"
channel="$(sed -n 's/^channel = "\(.*\)"/\1/p' "$root/rust-toolchain.toml")"
epoch="$(git -C "$root" log -1 --format=%ct)"
docker run -i --rm --name "$name" -e CARGO_BUILD_JOBS=2 -e TAG="$tag" -e SOURCE_DATE_EPOCH="$epoch" \
  "${PORTER_RUST_IMAGE:-rust:$channel}" bash -c '
  set -euo pipefail
  mkdir /src && cd /src && tar -x
  {
    scripts/release/build.sh ${TAG:+--tag "$TAG"} --skip-web --out /out \
      x86_64-unknown-linux-musl aarch64-unknown-linux-musl
  } >&2
  tar -c -C /out --exclude SHA256SUMS .
' <"$work/tree.tar" | tar -x -C "$out"

"$root/scripts/release/checksums.sh" "$out"
(cd "$out" && ls -l porter-*linux* SHA256SUMS)
