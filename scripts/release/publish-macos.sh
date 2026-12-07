#!/usr/bin/env bash
# The Mac half of a release (docs/release.md), after the release workflow has
# filled the draft v<version> with the Linux and Windows archives:
#
#   scripts/release/publish-macos.sh vX.Y.Z
#
# Builds the two macOS archives here (build.sh), downloads the draft's other
# archives, writes SHA256SUMS over all five, and uploads the macOS archives
# and SHA256SUMS to the draft. It never publishes: the draft is published by
# hand once its assets are checked. Needs `gh` signed in with write access.
set -euo pipefail

tag="${1:?usage: publish-macos.sh vX.Y.Z}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
here="$root/scripts/release"
version="$("$here/version.sh" "$tag")"

if [ "$(uname -s)" != Darwin ]; then
  echo "publish-macos.sh: run it on a Mac" >&2
  exit 1
fi
# The macOS archives must come from the tagged commit, like the CI ones.
head="$(git -C "$root" rev-parse HEAD)"
tagged="$(git -C "$root" rev-parse --verify --quiet "$tag^{commit}" || true)"
if [ -z "$tagged" ]; then
  echo "publish-macos.sh: no local tag $tag: git fetch --tags first" >&2
  exit 1
fi
if [ "$head" != "$tagged" ]; then
  echo "publish-macos.sh: HEAD is $head, but $tag is $tagged: check out $tag first" >&2
  exit 1
fi
if [ -n "$(git -C "$root" status --porcelain)" ]; then
  echo "publish-macos.sh: the tree has uncommitted changes; the archives must be built from $tag as committed" >&2
  exit 1
fi
draft="$(gh release view "$tag" --json isDraft --jq .isDraft)" || {
  echo "publish-macos.sh: no release $tag yet: run the release workflow first" >&2
  exit 1
}
if [ "$draft" != true ]; then
  echo "publish-macos.sh: release $tag is already published; nothing is uploaded" >&2
  exit 1
fi

out="$root/target/release-$tag"
rm -rf "$out"
mkdir -p "$out/ci"
"$here/build.sh" --tag "$tag" --out "$out" aarch64-apple-darwin x86_64-apple-darwin

gh release download "$tag" --pattern 'porter-*' --dir "$out/ci"
for f in "$out"/ci/porter-*; do
  case "$f" in
    *-apple-darwin.tar.gz) ;; # an earlier upload from a Mac: replaced by this build
    *) mv "$f" "$out/" ;;
  esac
done
rm -rf "$out/ci"

"$here/checksums.sh" --expect-all "$version" "$out"
(cd "$out" && shasum -a 256 -c SHA256SUMS)
gh release upload "$tag" --clobber \
  "$out/porter-$version-aarch64-apple-darwin.tar.gz" \
  "$out/porter-$version-x86_64-apple-darwin.tar.gz" \
  "$out/SHA256SUMS"
echo "publish-macos.sh: $tag has all five archives and SHA256SUMS; check the draft, then publish it"
