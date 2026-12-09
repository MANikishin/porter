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

# $1 as one word for a shell command line: as it is when that is safe,
# else in single quotes.
word() {
	case $1 in
	*[!A-Za-z0-9/._+-]*) printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")" ;;
	*) printf '%s' "$1" ;;
	esac
}

# The ways a profile may name folder $1 as a PATH entry, one per line: as
# it is, under $HOME, ${HOME} or ~, each with and without a trailing /.
path_forms() {
	printf '%s\n%s/\n' "$1" "$1"
	case $1 in
	"$HOME"/*)
		rel=${1#"$HOME"/}
		# shellcheck disable=SC2016,SC2088
		printf '%s\n' "\$HOME/$rel" "\$HOME/$rel/" "\${HOME}/$rel" "\${HOME}/$rel/" "~/$rel" "~/$rel/"
		;;
	esac
}

# Whether profile $1 already puts one of the folders $2… on PATH: its exact
# line as this script writes it, or, on a line that is about PATH (the word
# PATH or path, or fish_add_path) once comments are cut off, a word that is
# exactly one of the folder's forms. A folder that merely starts with it
# (…/bin2), fpath, an alias and a block for another folder do not count.
profile_adds() {
	f=$1
	shift
	[ -f "$f" ] || return 1
	forms=
	for d in "$@"; do
		grep -qxF -- "$(path_line "$d")" "$f" && return 0
		forms=$forms$(path_forms "$d")$nl
	done
	FORMS=$forms awk '
		BEGIN { n = split(ENVIRON["FORMS"], want, "\n") }
		{
			line = $0
			sub(/\r$/, "", line)
			sub(/(^|[ \t])#.*/, "", line)
			if (line !~ /(^|[^A-Za-z0-9_])(PATH|path)([^A-Za-z0-9_]|$)/ && line !~ /fish_add_path/) next
			m = split(line, words, /[ \t:="'"'"'();]+/)
			for (i = 1; i <= m; i++)
				for (j = 1; j <= n; j++)
					if (words[i] != "" && words[i] == want[j]) { found = 1; exit }
		}
		END { exit !found }
	' "$f"
}

# The panel port a Porter entry sets (PORTER_PORT), or nothing.
entry_port() {
	case $1 in
	*.plist) awk 'p { if (match($0, /<string>[0-9]+<\/string>/)) print substr($0, RSTART + 8, RLENGTH - 17); exit } /<key>PORTER_PORT<\/key>/ { p = 1 }' "$1" ;;
	*) sed -n 's/^Environment="\{0,1\}PORTER_PORT=\([0-9][0-9]*\)"\{0,1\}$/\1/p' "$1" | head -n 1 ;;
	esac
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

nl='
'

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
	# The folder as given, when absolute, and as resolved: PATH and a
	# profile may name either (a symlinked home, a trailing /).
	given=
	case $dir in
	/*) given=$dir ;;
	esac
	while [ "${given%/}" != "$given" ] && [ "$given" != / ]; do given=${given%/}; done
	dir=$(CDPATH='' cd -- "$dir" && pwd -P) || fail "cannot enter $dir"
	[ "$given" != "$dir" ] || given=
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
	# The service: re-installed when it runs this binary.
	port=7720
	if [ -n "$ours" ]; then
		say "a Porter service runs this binary ($ours): running \`porter daemon install --keep-env\` again"
		"$dest" daemon install --keep-env ||
			fail "the binary is installed, but \`$dest daemon install --keep-env\` failed; run it again"
		say "Porter already runs in the background and was restarted on $version"
		port=$(entry_port "$ours")
	elif [ -n "$other" ]; then
		say "a Porter service runs another binary ($other); left as it is"
		port=$(entry_port "$other")
	fi
	[ -n "$port" ] || port=7720

	# PATH. The profile is the one a new terminal window of $SHELL reads.
	profile=
	kind=posix
	case ${SHELL:-} in
	*/zsh)
		# ZDOTDIR is often set in ~/.zshenv, which only zsh reads.
		zdot=${ZDOTDIR:-}
		if [ -x "$SHELL" ]; then
			# shellcheck disable=SC2016
			out=$("$SHELL" -c 'printf "\n%s" "${ZDOTDIR:-}"' </dev/null 2>/dev/null) && zdot=${out##*"$nl"}
		fi
		profile=${zdot:-$HOME}/.zshrc
		;;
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
	*/tcsh | */csh) kind=csh ;;
	esac
	path_step=
	path_line=
	on_path=no
	case ":$PATH:" in
	*":$dir:"* | *":$dir/:"*) on_path=yes ;;
	esac
	if [ -n "$given" ]; then
		case ":$PATH:" in
		*":$given:"* | *":$given/:"*) on_path=yes ;;
		esac
	fi
	if [ $on_path = no ]; then
		if [ -n "$profile" ] && profile_adds "$profile" "$dir" ${given:+"$given"}; then
			say "$(shown "$profile") already adds $dir to your PATH"
			path_step="Open a new terminal window (or run: source $(shown "$profile"))"
		else
			if [ -n "$profile" ] && [ "$modify" = ask ] && (true </dev/tty) 2>/dev/null; then
				say "$dir is not on your PATH yet, so typing \`porter\` would not work"
				if ask_path; then modify=yes; else modify=no; fi
			fi
			written=no
			if [ -n "$profile" ] && [ "$modify" = yes ]; then
				# A blank line before the block, and one first if the file
				# does not end with a newline (fish's file of its own starts
				# with the block). A symlinked profile is appended through
				# the link.
				gap='\n'
				if [ ! -s "$profile" ]; then
					[ $kind = posix ] || gap=
				elif [ -n "$(tail -c 1 -- "$profile")" ]; then
					gap='\n\n'
				fi
				# A profile that cannot be written (read-only, a link into a
				# read-only store) does not fail the install: the line is
				# printed instead.
				if mkdir -p -- "$(dirname -- "$profile")" 2>/dev/null && {
					if [ $kind = fish ]; then
						q=$(fish_quoted "$dir")
						# shellcheck disable=SC2016
						printf "$gap"'%s\nif not contains -- %s $PATH\n    set -gx PATH %s $PATH\nend\n' "$PATH_MARK" "$q" "$q"
					else
						printf "$gap%s\n%s\n" "$PATH_MARK" "$(path_line "$dir")"
					fi
				} 2>/dev/null >>"$profile"; then
					written=yes
					say "added $dir to your PATH in $(shown "$profile")"
					path_step="Open a new terminal window (or run: source $(shown "$profile"))"
				else
					say "warning: cannot write to $(shown "$profile"); nothing was changed there"
				fi
			fi
			if [ $written = yes ]; then
				:
			elif [ $kind = fish ]; then
				path_step="Add Porter to your PATH: run this line, then open a new terminal window:"
				path_line="fish_add_path $(fish_quoted "$dir")"
			elif [ $kind = csh ]; then
				# shellcheck disable=SC2088
				rc='~/.cshrc'
				# shellcheck disable=SC2088
				case $SHELL in */tcsh) rc='~/.tcshrc' ;; esac
				path_step="Add Porter to your PATH: add this line to $rc, then open a new terminal window:"
				case $dir in
				*[!A-Za-z0-9/._+-]*) path_line="set path = (\"$dir\" \$path)" ;;
				*) path_line="set path = ($dir \$path)" ;;
				esac
			else
				where=$(shown "$profile")
				[ -n "$profile" ] || where="your shell's profile"
				path_step="Add Porter to your PATH: add this line to $where, then open a new terminal window:"
				path_line=$(path_line "$dir")
			fi
		fi
	fi

	# The step about the daemon: by the absolute path when `porter` would
	# run another copy, or when a service of another copy is left alone.
	run_porter=porter
	found=$(command -v porter 2>/dev/null || true)
	if [ -n "$other" ] || { [ -n "$found" ] && ! [ "$found" -ef "$dest" ]; }; then
		run_porter=$(word "$dest")
	fi
	daemon_step=
	if [ -n "$other" ]; then
		daemon_step="A Porter service runs another copy of porter ($other); to switch it to this one, run: $run_porter daemon install"
	elif [ -z "$ours" ]; then
		daemon_step="Run: $run_porter daemon install   (starts Porter now and at every login)"
	fi

	# The next steps, the last lines printed.
	printf '\nNext steps:\n'
	n=1
	if [ -n "$path_step" ]; then
		printf '  %s. %s\n' $n "$path_step"
		[ -z "$path_line" ] || printf '       %s\n' "$path_line"
		n=$((n + 1))
	fi
	if [ -n "$daemon_step" ]; then
		printf '  %s. %s\n' $n "$daemon_step"
		n=$((n + 1))
	fi
	printf '  %s. Open http://127.0.0.1:%s in your browser\n' $n "$port"
}

main "$@"
