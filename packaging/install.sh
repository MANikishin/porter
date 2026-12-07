#!/bin/sh
# Installs or upgrades Porter on macOS and Linux from GitHub Releases.
#
#   curl -fsSL https://raw.githubusercontent.com/MANikishin/porter/main/packaging/install.sh | sh
#   curl -fsSL …/install.sh | sh -s -- --version 2.0.0 --dir "$HOME/bin"
#
# Downloads porter-<version>-<target>.tar.gz and SHA256SUMS from the release,
# checks the archive's SHA-256, and puts `porter` into ~/.local/bin (no sudo,
# no shell rc files touched). If a Porter service (`porter daemon install`)
# already runs the binary being replaced, it is installed again with
# `--keep-env`, so it runs the new one with the overrides it had.
#
# "Latest" is the release GitHub's /releases/latest redirects to
# (…/releases/tag/v<version>): no API call, so no API rate limit.
#
# Everything runs inside main(), called on the last line: a download cut
# short is a syntax error, never half a script run.

set -eu

# The marker every file `porter daemon install` writes; backticks are literal.
# shellcheck disable=SC2016
MARKER='written by `porter daemon install`'

say() { printf 'porter-install: %s\n' "$*"; }
fail() {
	printf 'porter-install: error: %s\n' "$*" >&2
	exit 1
}

usage() {
	cat <<'EOF'
Installs or upgrades Porter from GitHub Releases.

Usage: install.sh [--version X] [--dir D]

  --version X   PORTER_VERSION       a release (2.0.0 or v2.0.0); default: the latest
  --dir D       PORTER_INSTALL_DIR   where `porter` goes; default: ~/.local/bin
                PORTER_DOWNLOAD_URL  the releases base URL, for mirrors and tests;
                                     default: https://github.com/MANikishin/porter/releases
Flags win over the environment.
EOF
}

# The path as `porter daemon install` writes it into a launchd agent
# (XML entities) and a systemd unit (C escapes, `%` and `$` doubled).
xml_escaped() {
	printf '%s' "$1" | sed -e 's/&/\&amp;/g' -e 's/</\&lt;/g' -e 's/>/\&gt;/g' \
		-e 's/"/\&quot;/g' -e "s/'/\\&apos;/g"
}
unit_quoted() {
	printf '%s' "$1" | sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' -e 's/%/%%/g' -e 's/\$/$$/g'
}

# Whether the Porter entry `file` runs the binary `exe`.
runs_binary() {
	case $1 in
	*.plist) grep -qxF "		<string>$(xml_escaped "$2")</string>" "$1" ;;
	*) grep -qxF "ExecStart=\"$(unit_quoted "$2")\" daemon run" "$1" ;;
	esac
}

main() {
	base=${PORTER_DOWNLOAD_URL:-https://github.com/MANikishin/porter/releases}
	base=${base%/}
	version=${PORTER_VERSION:-latest}
	dir=${PORTER_INSTALL_DIR:-${HOME:?HOME is not set}/.local/bin}

	while [ $# -gt 0 ]; do
		case $1 in
		--version)
			[ $# -ge 2 ] || fail "--version needs a value"
			version=$2
			shift 2
			;;
		--dir)
			[ $# -ge 2 ] || fail "--dir needs a value"
			dir=$2
			shift 2
			;;
		-h | --help)
			usage
			exit 0
			;;
		*) fail "unknown option: $1 (see --help)" ;;
		esac
	done

	command -v curl >/dev/null 2>&1 || fail "curl is needed"
	command -v tar >/dev/null 2>&1 || fail "tar is needed"
	if command -v sha256sum >/dev/null 2>&1; then
		sha256() { sha256sum "$1" | cut -d' ' -f1; }
	elif command -v shasum >/dev/null 2>&1; then
		sha256() { shasum -a 256 "$1" | cut -d' ' -f1; }
	else
		fail "sha256sum or shasum is needed to check the download"
	fi

	# Target triple.
	os=$(uname -s)
	arch=$(uname -m)
	case $os in
	Darwin)
		os_part=apple-darwin
		# A shell under Rosetta reports x86_64 on an Apple silicon Mac.
		if [ "$arch" = x86_64 ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || true)" = 1 ]; then
			arch=arm64
		fi
		;;
	Linux) os_part=unknown-linux-musl ;;
	*) fail "unsupported system: $os (macOS and Linux only; on Windows use install.ps1)" ;;
	esac
	case $arch in
	arm64 | aarch64) arch_part=aarch64 ;;
	x86_64 | amd64) arch_part=x86_64 ;;
	*) fail "unsupported processor: $arch (aarch64 and x86_64 only)" ;;
	esac
	target=$arch_part-$os_part

	# Version.
	if [ "$version" = latest ]; then
		landed=$(curl -fsSLI -o /dev/null -w '%{url_effective}' "$base/latest") ||
			fail "cannot reach $base/latest to find the latest release"
		case $landed in
		*/tag/v*) version=${landed##*/tag/v} ;;
		*) fail "$base/latest led to $landed, not to a release tag" ;;
		esac
	fi
	version=${version#v}
	case $version in
	'' | */* | *[!A-Za-z0-9.+-]*) fail "not a version: '$version'" ;;
	esac

	archive=porter-$version-$target.tar.gz
	url=$base/download/v$version

	# Cleaned up on any exit; an interrupt exits 130 (the EXIT trap still runs).
	tmp=$(mktemp -d 2>/dev/null || mktemp -d -t porter-install)
	staged=
	trap 'rm -rf "$tmp"; [ -z "$staged" ] || rm -f "$staged"' EXIT
	trap 'exit 130' INT TERM

	say "downloading Porter $version for $target"
	curl -fsSL -o "$tmp/$archive" "$url/$archive" || fail "cannot download $url/$archive"
	curl -fsSL -o "$tmp/SHA256SUMS" "$url/SHA256SUMS" || fail "cannot download $url/SHA256SUMS"

	expected=$(awk -v f="$archive" '$2 == f || $2 == "*" f { print $1; exit }' "$tmp/SHA256SUMS")
	[ -n "$expected" ] || fail "SHA256SUMS has no line for $archive"
	actual=$(sha256 "$tmp/$archive")
	if [ "$actual" != "$expected" ]; then
		fail "checksum mismatch for $archive: expected $expected, got $actual; nothing was installed"
	fi

	mkdir "$tmp/x"
	tar -xzf "$tmp/$archive" -C "$tmp/x" || fail "cannot unpack $archive"
	[ -f "$tmp/x/porter" ] || fail "$archive holds no porter binary"

	mkdir -p -- "$dir" || fail "cannot create $dir"
	dir=$(CDPATH='' cd -- "$dir" && pwd -P) || fail "cannot enter $dir"
	dest=$dir/porter
	upgrade=no
	[ -e "$dest" ] && upgrade=yes

	# Copy next to the target, then rename over it: a running daemon keeps
	# its old file, and nobody ever sees a half-written binary.
	staged=$dir/.porter.new.$$
	cp "$tmp/x/porter" "$staged" || fail "cannot write into $dir"
	chmod 755 "$staged"
	mv -f "$staged" "$dest" || fail "cannot replace $dest"
	staged=

	if [ $upgrade = yes ]; then
		say "upgraded $dest to $version"
	else
		say "installed $dest ($version)"
	fi

	# A Porter service already registered for this binary: install it again,
	# keeping its overrides, so the daemon restarts on the new version.
	case $os in
	Darwin) service_dir=$HOME/Library/LaunchAgents service_glob='*.plist' ;;
	*) service_dir=${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user service_glob='*.service' ;;
	esac
	ours=
	other=
	if [ -d "$service_dir" ]; then
		for f in "$service_dir"/$service_glob; do
			[ -f "$f" ] || continue
			grep -qF "$MARKER" "$f" 2>/dev/null || continue
			if runs_binary "$f" "$dest"; then
				ours=$f
			else
				other=$f
			fi
		done
	fi
	if [ -n "$ours" ]; then
		say "a Porter service runs this binary ($ours): running \`porter daemon install --keep-env\` again"
		"$dest" daemon install --keep-env ||
			fail "the binary is installed, but \`$dest daemon install --keep-env\` failed; run it again"
	elif [ -n "$other" ]; then
		say "a Porter service runs another binary ($other); left as it is"
		say "to switch it to this one: $dest daemon install"
	elif [ $upgrade = no ]; then
		say "next: run \`porter daemon install\` once to start the daemon at login"
	fi

	case ":$PATH:" in
	*":$dir:"*) ;;
	*)
		say "$dir is not on your PATH; add this line to your shell's profile (~/.zshrc, ~/.bashrc):"
		say "  export PATH=\"$dir:\$PATH\""
		;;
	esac
}

main "$@"
