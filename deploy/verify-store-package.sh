#!/usr/bin/env bash
# The release does not wait for its Store job; the package is uploaded only after it verifies.
set -euo pipefail
tag="${1:?Usage: verify-store-package.sh vVERSION}"
fail() { printf '::error::%s\n' "$1"; exit 1; }

sha="$(gh api "repos/$GH_REPO/commits/$tag" --jq '.sha')"
package=""
runs="$(gh api "repos/$GH_REPO/actions/workflows/release.yml/runs?branch=$tag&head_sha=$sha&per_page=20" --jq '.workflow_runs[].id')"
for run in $runs; do
  package="$(gh api "repos/$GH_REPO/actions/runs/$run/artifacts?name=windows-store-msix-x64" --jq '.artifacts[] | select(.expired | not) | .name')"
  [ -z "$package" ] || break
done
[ -n "$package" ] || fail "No release run of $tag at $sha has the Store package (store-msix failed or is still running)"

printf '%s\n' 'Found the verified Store package in the release run.' >> "${GITHUB_STEP_SUMMARY:-/dev/null}"
