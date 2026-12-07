#!/usr/bin/env bash
# The draft step of .github/workflows/release.yml (docs/release.md):
#
#   TAG=<tag or empty> GITHUB_SHA=<commit> scripts/release/draft.sh <dist-dir>
#
# Creates the draft release v<version> at GITHUB_SHA, or refills the draft
# that is already there, with the archives in <dist-dir>. A published
# release is never touched. A draft that already holds SHA256SUMS (from an
# earlier publish-macos.sh) gets it deleted: the archives just uploaded are
# new, so those sums are stale, and publish-macos.sh must run again. What
# happened goes to $GITHUB_STEP_SUMMARY when it is set.
set -euo pipefail

dist="${1:?usage: draft.sh <dist-dir>}"
root="$(cd "$(dirname "$0")/../.." && pwd)"
version="$("$root/scripts/release/version.sh" "${TAG:-}")"
tag="v$version"
: "${GITHUB_SHA:?draft.sh: GITHUB_SHA must name the commit the draft points at}"

summary() {
  echo "$*"
  if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then echo "$*" >>"$GITHUB_STEP_SUMMARY"; fi
}

shopt -s nullglob
archives=("$dist"/porter-*.tar.gz "$dist"/porter-*.zip)
if [ ${#archives[@]} -eq 0 ]; then
  echo "draft.sh: no archives in $dist" >&2
  exit 1
fi

if draft="$(gh release view "$tag" --json isDraft --jq .isDraft 2>/dev/null)"; then
  if [ "$draft" != true ]; then
    echo "draft.sh: release $tag is already published; bump the version in crates/porter/Cargo.toml" >&2
    exit 1
  fi
  if gh release view "$tag" --json assets --jq '.assets[].name' | grep -qx SHA256SUMS; then
    gh release delete-asset "$tag" SHA256SUMS -y
    summary "**SHA256SUMS removed** from draft $tag: its archives were rebuilt. Run \`scripts/release/publish-macos.sh $tag\` on the Mac again."
  fi
else
  notes="$root/docs/release-notes/$tag.md"
  [ -f "$notes" ] || notes="$root/docs/release-notes/$tag-draft.md"
  if [ -f "$notes" ]; then
    gh release create "$tag" --draft --target "$GITHUB_SHA" --title "Porter $version" --notes-file "$notes"
  else
    gh release create "$tag" --draft --target "$GITHUB_SHA" --title "Porter $version" --notes "Porter $version"
  fi
fi

gh release upload "$tag" "${archives[@]}" --clobber
summary "### Draft $tag"
summary '```'
for a in "${archives[@]}"; do summary "$(basename "$a")"; done
summary '```'
summary "Next: \`scripts/release/publish-macos.sh $tag\` on a Mac (docs/release.md)."
