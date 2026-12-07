#!/usr/bin/env bash
# Writes <dir>/SHA256SUMS over the release archives in <dir>, in sha256sum
# format ("<hash>  <name>"), one line per archive, sorted by name.
#
#   scripts/release/checksums.sh <dir>
#   scripts/release/checksums.sh --expect-all <version> <dir>
#
# --expect-all first requires the archives of all five release targets: the
# published SHA256SUMS must cover every archive the install scripts fetch.
set -euo pipefail

targets=(aarch64-apple-darwin x86_64-apple-darwin x86_64-unknown-linux-musl aarch64-unknown-linux-musl x86_64-pc-windows-msvc)

expect=''
if [ "${1:-}" = --expect-all ]; then
  expect="${2:?--expect-all needs a version}"
  shift 2
fi
dir="${1:?usage: checksums.sh [--expect-all <version>] <dir>}"

if [ -n "$expect" ]; then
  missing=()
  for t in "${targets[@]}"; do
    case "$t" in *windows*) ext=zip ;; *) ext=tar.gz ;; esac
    [ -f "$dir/porter-$expect-$t.$ext" ] || missing+=("porter-$expect-$t.$ext")
  done
  if [ ${#missing[@]} -gt 0 ]; then
    echo "checksums.sh: missing archives: ${missing[*]}" >&2
    exit 1
  fi
fi

if command -v sha256sum >/dev/null 2>&1; then
  sum=(sha256sum)
else
  sum=(shasum -a 256)
fi

cd "$dir"
shopt -s nullglob
archives=(porter-*.tar.gz porter-*.zip)
if [ ${#archives[@]} -eq 0 ]; then
  echo "checksums.sh: no porter-*.tar.gz or porter-*.zip in $dir" >&2
  exit 1
fi
# bash 3.2 (macOS) has no mapfile.
sorted=()
while IFS= read -r name; do sorted+=("$name"); done < <(printf '%s\n' "${archives[@]}" | LC_ALL=C sort)
"${sum[@]}" "${sorted[@]}" > SHA256SUMS.tmp
mv SHA256SUMS.tmp SHA256SUMS
