#!/usr/bin/env bash
# Prints the release version: the `version` of crates/porter/Cargo.toml,
# which `porter --version` prints (CARGO_PKG_VERSION).
#
#   scripts/release/version.sh            # 2.0.0
#   scripts/release/version.sh v2.0.0     # 2.0.0; any other tag fails
#
# The version is never taken from the tag alone: a tag that disagrees with
# Cargo.toml would ship a binary whose `--version` contradicts its archive
# name. Bump Cargo.toml (and Cargo.lock) first, then tag.
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
version="$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$root/crates/porter/Cargo.toml" | head -n 1)"
if [ -z "$version" ]; then
  echo "version.sh: no version in crates/porter/Cargo.toml" >&2
  exit 1
fi

if [ $# -gt 0 ] && [ -n "$1" ]; then
  if [ "$1" != "v$version" ]; then
    echo "version.sh: tag $1 does not match crates/porter/Cargo.toml version $version (expected v$version)" >&2
    exit 1
  fi
fi
echo "$version"
