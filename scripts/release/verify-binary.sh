#!/usr/bin/env bash
# Checks a built release binary before it is packed:
#
#   1. this build's panel is embedded: the line of <web-dist>/index.html that
#      loads a hashed asset, and the name of every file under
#      <web-dist>/assets, are in the binary. Vite's hashed names change with
#      the panel's content, so a stale or missing panel fails; a generic line
#      such as `<!doctype html>` would prove nothing;
#   2. it holds no path under the builder's home folder ($HOME, and on Git
#      Bash its Windows forms C:\Users\x and C:/Users/x), which would publish
#      a user name (panic locations of dependencies are paths into ~/.cargo
#      unless build.sh remaps them).
#
#   scripts/release/verify-binary.sh <binary> <web-dist>
set -euo pipefail

binary="${1:?usage: verify-binary.sh <binary> <web-dist>}"
dist="${2:?usage: verify-binary.sh <binary> <web-dist>}"

if [ ! -f "$dist/index.html" ]; then
  echo "verify-binary.sh: $dist/index.html is missing: build the panel first" >&2
  exit 1
fi
index_line="$(grep -m 1 -F '/assets/' "$dist/index.html" || true)"
if [ -z "$index_line" ] || ! ls "$dist"/assets/* >/dev/null 2>&1; then
  echo "verify-binary.sh: $dist has no hashed assets referenced by index.html: not a panel build" >&2
  exit 1
fi

needles=("$index_line")
for f in "$dist"/assets/*; do
  [ -f "$f" ] && needles+=("assets/$(basename "$f")")
done
for n in "${needles[@]}"; do
  if ! LC_ALL=C grep -aqF -- "$n" "$binary"; then
    echo "verify-binary.sh: $binary lacks this build's panel ('$n' not found): was it built with PORTER_REQUIRE_UI=1 after the panel build?" >&2
    exit 1
  fi
done

home="${HOME:-}"
home="${home%/}"
forms=()
if [ -n "$home" ] && [ "$home" != / ]; then
  forms+=("$home/")
  if command -v cygpath >/dev/null 2>&1; then
    forms+=("$(cygpath -w "$home")\\" "$(cygpath -m "$home")/")
  fi
fi
for form in ${forms[@]+"${forms[@]}"}; do
  if LC_ALL=C grep -aqF -- "$form" "$binary"; then
    echo "verify-binary.sh: $binary holds paths under the builder's home folder ($form): rebuild through scripts/release/build.sh, which remaps them" >&2
    exit 1
  fi
done
echo "verify-binary.sh: $binary ok (this build's panel embedded, no home paths)"
