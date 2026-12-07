#!/usr/bin/env bash
# Packs one release binary under the archive contract (docs/release.md):
#
#   porter-<version>-<target>.tar.gz   macOS and Linux: porter, LICENSE, README.md
#   porter-<version>-<target>.zip      Windows: porter.exe, LICENSE, README.md
#
#   scripts/release/package.sh <version> <target> <binary> <out-dir>
#
# Prints the archive's path. The files sit at the top of the archive, with
# no folder. The archive is published, so it carries no owner names (numeric
# 0/0) and no macOS extended attributes. It is reproducible: every timestamp
# is SOURCE_DATE_EPOCH (default: the commit time of HEAD), the gzip header
# has no name or time, so the same binary packs to the same bytes.
set -euo pipefail

if [ $# -ne 4 ]; then
  echo "usage: package.sh <version> <target> <binary> <out-dir>" >&2
  exit 2
fi
version="$1" target="$2" binary="$3" out="$4"
root="$(cd "$(dirname "$0")/../.." && pwd)"

case "$version" in
  v*|'') echo "package.sh: version '$version' must be bare, without a leading v" >&2; exit 1 ;;
esac
case "$target" in
  aarch64-apple-darwin|x86_64-apple-darwin|x86_64-unknown-linux-musl|aarch64-unknown-linux-musl)
    exe=porter ext=tar.gz ;;
  x86_64-pc-windows-msvc)
    exe=porter.exe ext=zip ;;
  *) echo "package.sh: target $target is not one of the release targets" >&2; exit 1 ;;
esac
if [ ! -f "$binary" ]; then
  echo "package.sh: no binary at $binary" >&2
  exit 1
fi

epoch="${SOURCE_DATE_EPOCH:-$(git -C "$root" log -1 --format=%ct 2>/dev/null || true)}"
case "$epoch" in
  ''|*[!0-9]*) echo "package.sh: set SOURCE_DATE_EPOCH (seconds), or run inside the git checkout" >&2; exit 1 ;;
esac
# touch -t reads local time: format and apply it in UTC (GNU date -d, BSD date -r).
stamp="$(TZ=UTC date -u -d "@$epoch" +%Y%m%d%H%M.%S 2>/dev/null || TZ=UTC date -u -r "$epoch" +%Y%m%d%H%M.%S)"

mkdir -p "$out"
out="$(cd "$out" && pwd)"
archive="$out/porter-$version-$target.$ext"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

cp "$binary" "$stage/$exe"
chmod 0755 "$stage/$exe"
cp "$root/LICENSE" "$root/README.md" "$stage/"
chmod 0644 "$stage/LICENSE" "$stage/README.md"
(cd "$stage" && TZ=UTC touch -t "$stamp" "$exe" LICENSE README.md)
rm -f "$archive"

if [ "$ext" = zip ]; then
  # -X leaves out the uid/gid and extended-time fields; zip stores local
  # DOS time, so it runs in UTC.
  if command -v zip >/dev/null 2>&1; then
    (cd "$stage" && TZ=UTC zip -q -X "$archive" "$exe" LICENSE README.md)
  elif command -v 7z >/dev/null 2>&1; then
    # GitHub's Windows runners ship 7-Zip but no zip. -mtc=off: no NTFS
    # timestamps, only the modification time set above.
    (cd "$stage" && TZ=UTC 7z a -tzip -mtc=off -bso0 -bsp0 "$archive" "$exe" LICENSE README.md)
  else
    echo "package.sh: neither zip nor 7z is installed" >&2
    exit 1
  fi
else
  # ustar: no pax headers with access or change times. The files are named
  # in a fixed order; gzip -n leaves the name and time out of its header.
  if tar --version 2>/dev/null | grep -q 'GNU tar'; then
    flags=(--format=ustar --owner=0 --group=0 --numeric-owner --mtime="@$epoch")
  else
    # bsdtar (macOS): no AppleDouble files, no xattrs such as com.apple.provenance.
    export COPYFILE_DISABLE=1
    flags=(--format ustar --uid 0 --gid 0 --numeric-owner --no-xattrs --no-mac-metadata)
  fi
  (cd "$stage" && tar "${flags[@]}" -cf - "$exe" LICENSE README.md) | gzip -n -9 >"$archive"
fi
echo "$archive"
