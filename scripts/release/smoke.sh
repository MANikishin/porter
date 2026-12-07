#!/usr/bin/env bash
# Runs a release binary for real: `porter --version` must print the release
# version, and `porter daemon run` must serve the embedded panel's index.html
# byte for byte at `/`.
#
#   scripts/release/smoke.sh <binary> <version> <web-dist> [port]
#
# SMOKE_RUNNER, when set, is a command put before the binary: an emulator
# such as qemu-aarch64-static for a binary of another architecture.
#
# The daemon runs on <port> (default 7722, one of Porter's test ports) with a
# throwaway PORTER_HOME, and is stopped at the end. On a developer machine run
# it under the machine-wide test port lock (AGENTS.md); build.sh does.
# Every wait is bounded: a hang costs seconds, never a CI job's timeout.
set -euo pipefail

binary="${1:?usage: smoke.sh <binary> <version> <web-dist> [port]}"
version="${2:?usage: smoke.sh <binary> <version> <web-dist> [port]}"
dist="${3:?usage: smoke.sh <binary> <version> <web-dist> [port]}"
port="${4:-7722}"
runner=()
for w in ${SMOKE_RUNNER:-}; do runner+=("$w"); done

# Exit 7 is "could not connect": the port is free. Anything else, an answer
# or a timeout, means something holds it and would answer in our place.
probe() {
  curl -fsS --connect-timeout 1 --max-time 2 "$@" "http://127.0.0.1:$port/"
}
set +e
probe -o /dev/null 2>/dev/null
code=$?
set -e
if [ "$code" != 7 ]; then
  echo "smoke.sh: something already listens on 127.0.0.1:$port (curl exit $code); free the port first" >&2
  exit 1
fi

got="$(${runner[@]+"${runner[@]}"} "$binary" --version)"
if [ "$got" != "porter $version" ]; then
  echo "smoke.sh: '$binary --version' printed '$got', expected 'porter $version'" >&2
  exit 1
fi

home="$(mktemp -d)"
log="$home/daemon.out"
# A Windows binary under Git Bash needs a Windows path in the environment.
porter_home="$home"
command -v cygpath >/dev/null 2>&1 && porter_home="$(cygpath -w "$home")"
PORTER_HOME="$porter_home" PORTER_PORT="$port" ${runner[@]+"${runner[@]}"} "$binary" daemon run >"$log" 2>&1 &
pid=$!
winpid=''
[ -r "/proc/$pid/winpid" ] && winpid="$(cat "/proc/$pid/winpid")"

cleanup() {
  if kill -0 "$pid" 2>/dev/null; then
    kill "$pid" 2>/dev/null || true
    for _ in $(seq 1 50); do
      kill -0 "$pid" 2>/dev/null || break
      sleep 0.1
    done
    if kill -0 "$pid" 2>/dev/null; then
      echo "smoke.sh: the daemon did not stop within 5 s; killing it" >&2
      if [ -n "$winpid" ]; then
        taskkill //F //T //PID "$winpid" >/dev/null 2>&1 || true
      fi
      kill -9 "$pid" 2>/dev/null || true
    fi
  elif [ -n "$winpid" ]; then
    # Git Bash may lose track of a native process it started.
    taskkill //F //T //PID "$winpid" >/dev/null 2>&1 || true
  fi
  wait "$pid" 2>/dev/null || true
  rm -rf "$home"
}
trap cleanup EXIT

body="$home/index.html"
for _ in $(seq 1 100); do
  if probe -o "$body" 2>/dev/null; then
    break
  fi
  rm -f "$body"
  if ! kill -0 "$pid" 2>/dev/null; then
    echo "smoke.sh: the daemon exited before answering; its output:" >&2
    cat "$log" >&2
    exit 1
  fi
  sleep 0.1
done
if [ ! -s "$body" ]; then
  echo "smoke.sh: no answer on 127.0.0.1:$port within about 10 s; daemon output:" >&2
  cat "$log" >&2
  exit 1
fi
if ! kill -0 "$pid" 2>/dev/null; then
  echo "smoke.sh: an answer came, but the daemon had exited: another process answered on :$port" >&2
  exit 1
fi
if ! cmp -s "$body" "$dist/index.html"; then
  echo "smoke.sh: / is not the panel's index.html; got:" >&2
  head -c 300 "$body" >&2
  echo >&2
  exit 1
fi
echo "smoke.sh: $got, panel served on :$port${SMOKE_RUNNER:+ (through $SMOKE_RUNNER)}"
