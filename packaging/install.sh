#!/bin/sh
# Installs or upgrades Porter on macOS and Linux from GitHub Releases.
#
#   curl -fsSL https://raw.githubusercontent.com/MANikishin/porter/main/packaging/install.sh | sh
#   curl -fsSL …/install.sh | sh -s -- --version 2.0.0 --dir "$HOME/bin"
#
# Downloads porter-<version>-<target>.tar.gz and SHA256SUMS from the release,
# checks the archive's SHA-256, and puts `porter` into ~/.local/bin (no sudo).
# If a Porter service (`porter daemon install`) already runs the binary being
# replaced, it is installed again with `--keep-env`, so it runs the new one
# with the overrides it had.
#
# If that folder is not on PATH, it asks on the terminal (/dev/tty: under
# `curl | sh` standard input is the script) whether to add it, and with a yes
# appends one marked block to the profile of the user's shell ($SHELL: zsh,
# bash, fish). No terminal, no answer or no yes: nothing is written. The last
# lines it prints are the numbered next steps.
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

Usage: install.sh [--version X] [--dir D] [--yes | --no-modify-path]

  --version X   PORTER_VERSION       a release (2.0.0 or v2.0.0); default: the latest
  --dir D       PORTER_INSTALL_DIR   where `porter` goes; default: ~/.local/bin
  --yes         PORTER_INSTALL_MODIFY_PATH=yes
                                     add the folder to your shell's profile
                                     without asking, if it is not on PATH
  --no-modify-path
                PORTER_INSTALL_MODIFY_PATH=no
                                     never touch a profile; print the line instead
                                     default: ask on the terminal; no terminal, no change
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

# The first line of the block this script adds to a shell profile.
# shellcheck disable=SC2016
PATH_MARK='# Added by the Porter installer: puts `porter` on your PATH.'

# A line for a POSIX shell's profile that puts folder $1 first on PATH.
# shellcheck disable=SC2016
path_line() {
	case $1 in
	*[\"\$\`\\]*) printf "export PATH='%s':\"\$PATH\"" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")" ;;
	*) printf 'export PATH="%s:$PATH"' "$1" ;;
	esac
}

# $1 in fish's single quotes.
fish_quoted() {
	printf "'%s'" "$(printf '%s' "$1" | sed -e 's/\\/\\\\/g' -e "s/'/\\\\'/g")"
}

# $1 with $HOME shown as ~.
shown() {
	case $1 in
	"$HOME"/*) printf '~%s' "${1#"$HOME"}" ;;
	*) printf '%s' "$1" ;;
	esac
}

# Whether profile $1 already puts folder $2 on PATH: our block, or a line
# of the user's own that names the folder (as written, under $HOME or ~) and
# PATH, and is not a comment.
profile_adds() {
	[ -f "$1" ] || return 1
	grep -qF "$PATH_MARK" "$1" && return 0
	set -- "$1" "$2"
	# shellcheck disable=SC2088
	case $2 in
	"$HOME"/*) set -- "$1" "$2" "\$HOME/${2#"$HOME"/}" "\${HOME}/${2#"$HOME"/}" "~/${2#"$HOME"/}" ;;
	esac
	f=$1
	shift
	for form in "$@"; do
		grep -F -- "$form" "$f" | grep -i path | grep -qv '^[[:space:]]*#' && return 0
	done
	return 1
}

# Asks on the terminal whether to change the PATH; true for yes. No terminal
# or no answer (Ctrl-D) is a no; an empty answer is the default yes.
ask_path() {
	(true </dev/tty) 2>/dev/null || return 1
	# shellcheck disable=SC2016
	printf 'Add Porter to your PATH so you can type `porter`? [Y/n] ' >/dev/tty
	answer=
	read -r answer </dev/tty || {
		printf '\n' >/dev/tty
		return 1
	}
	case $answer in
	'' | [Yy] | [Yy][Ee][Ss]) return 0 ;;
	*) return 1 ;;
	esac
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
	modify=${PORTER_INSTALL_MODIFY_PATH:-ask}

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
		--yes)
			modify=yes
			shift
			;;
		--no-modify-path)
			modify=no
			shift
			;;
		-h | --help)
			usage
			exit 0
			;;
		*) fail "unknown option: $1 (see --help)" ;;
		esac
	done

	case $modify in
	ask | yes | no) ;;
	*) fail "PORTER_INSTALL_MODIFY_PATH must be yes or no, not '$modify'" ;;
	esac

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
	# The step about the daemon, kept for the end.
	if [ -n "$ours" ]; then
		say "a Porter service runs this binary ($ours): running \`porter daemon install --keep-env\` again"
		"$dest" daemon install --keep-env ||
			fail "the binary is installed, but \`$dest daemon install --keep-env\` failed; run it again"
		daemon_step="Porter already runs in the background and was restarted on $version"
	elif [ -n "$other" ]; then
		say "a Porter service runs another binary ($other); left as it is"
		daemon_step="A Porter service runs another copy of porter ($other); to switch it to this one, run: porter daemon install"
	else
		daemon_step="Run: porter daemon install   (starts Porter now and at every login)"
	fi

	# PATH. The profile is the one a new terminal window of $SHELL reads.
	profile=
	kind=posix
	case ${SHELL:-} in
	*/zsh) profile=${ZDOTDIR:-$HOME}/.zshrc ;;
	*/bash)
		if [ "$os" = Darwin ]; then
			# Terminal starts bash as a login shell, which reads the first of
			# these that exists; a new .bash_profile would hide .profile.
			profile=$HOME/.bash_profile
			for f in "$HOME/.bash_profile" "$HOME/.bash_login" "$HOME/.profile"; do
				if [ -f "$f" ]; then
					profile=$f
					break
				fi
			done
		else
			profile=$HOME/.bashrc
		fi
		;;
	*/fish)
		profile=${XDG_CONFIG_HOME:-$HOME/.config}/fish/conf.d/porter.fish
		kind=fish
		;;
	esac
	path_step=
	path_line=
	case ":$PATH:" in
	*":$dir:"*) ;;
	*)
		if [ -n "$profile" ] && profile_adds "$profile" "$dir"; then
			say "$(shown "$profile") already adds $dir to your PATH"
			path_step="Open a new terminal window (or run: source $(shown "$profile"))"
		else
			if [ -n "$profile" ] && [ "$modify" = ask ] && (true </dev/tty) 2>/dev/null; then
				say "$dir is not on your PATH yet, so typing \`porter\` would not work"
				if ask_path; then modify=yes; else modify=no; fi
			fi
			if [ -n "$profile" ] && [ "$modify" = yes ]; then
				mkdir -p -- "$(dirname -- "$profile")" || fail "cannot create the folder of $profile"
				# A blank line before the block, and one first if the file
				# does not end with a newline.
				# (fish's file of its own starts with the block).
				gap='\n'
				if [ ! -s "$profile" ]; then
					[ $kind = posix ] || gap=
				elif [ -n "$(tail -c 1 -- "$profile")" ]; then
					gap='\n\n'
				fi
				{
					if [ $kind = fish ]; then
						q=$(fish_quoted "$dir")
						# shellcheck disable=SC2016
						printf "$gap"'%s\nif not contains -- %s $PATH\n    set -gx PATH %s $PATH\nend\n' "$PATH_MARK" "$q" "$q"
					else
						printf "$gap%s\n%s\n" "$PATH_MARK" "$(path_line "$dir")"
					fi
				} >>"$profile" || fail "cannot write to $profile"
				say "added $dir to your PATH in $(shown "$profile")"
				path_step="Open a new terminal window (or run: source $(shown "$profile"))"
			elif [ $kind = fish ]; then
				path_step="Add Porter to your PATH: run this line, then open a new terminal window:"
				path_line="fish_add_path $(fish_quoted "$dir")"
			else
				where=$(shown "$profile")
				[ -n "$profile" ] || where="your shell's profile"
				path_step="Add Porter to your PATH: add this line to $where, then open a new terminal window:"
				path_line=$(path_line "$dir")
			fi
		fi
		;;
	esac

	# The next steps, the last lines printed.
	printf '\nNext steps:\n'
	n=1
	if [ -n "$path_step" ]; then
		printf '  %s. %s\n' $n "$path_step"
		[ -z "$path_line" ] || printf '       %s\n' "$path_line"
		n=$((n + 1))
	fi
	printf '  %s. %s\n' $n "$daemon_step"
	printf '  %s. Open http://127.0.0.1:%s in your browser\n' $((n + 1)) "${PORTER_PORT:-7720}"
}

main "$@"
