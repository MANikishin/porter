#!/bin/sh
# Prints the Homebrew formula for one release: packaging/homebrew/porter.rb
# with the version and each archive's SHA-256 filled in from the release's
# SHA256SUMS (sha256sum format).
#
#   packaging/homebrew/render-formula.sh 2.0.1 SHA256SUMS > Formula/porter.rb
#
# Fails, printing nothing, if SHA256SUMS lacks an archive the formula needs.

set -eu

[ $# -eq 2 ] || {
	echo "usage: $0 <version> <SHA256SUMS>" >&2
	exit 2
}
version=${1#v}
sums=$2
template=$(dirname "$0")/porter.rb

case $version in
'' | */* | *[!A-Za-z0-9.+-]*)
	echo "render-formula: not a version: '$version'" >&2
	exit 1
	;;
esac

script="s|@VERSION@|$version|g"
for target in aarch64-apple-darwin x86_64-apple-darwin aarch64-unknown-linux-musl x86_64-unknown-linux-musl; do
	archive=porter-$version-$target.tar.gz
	sum=$(awk -v f="$archive" '$2 == f || $2 == "*" f { print $1; exit }' "$sums")
	case $sum in
	*[!0-9a-f]*) sum= ;;
	esac
	[ ${#sum} -eq 64 ] || sum=
	if [ -z "$sum" ]; then
		echo "render-formula: $sums has no SHA-256 for $archive" >&2
		exit 1
	fi
	script="$script;s|@SHA256:$target@|$sum|g"
done

# The template's comment header is for this repository, not the tap.
sed -e "$script" "$template" | sed -e '1,/^class /{/^#/d;}'
