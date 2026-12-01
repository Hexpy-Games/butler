#!/usr/bin/env bash
# A stable release has no Windows App asset: the Microsoft Store serves it.
set -euo pipefail
tag="${1:?Usage: verify-store-only-windows.sh vVERSION}"
fail() { printf '::error::%s\n' "$1"; exit 1; }

assets="$(gh release view "$tag" --json assets --jq '.assets[].name')"
agent="butler-agent-${tag#v}-windows-x64.zip"
for name in "$agent" "$agent.sha256" install.ps1 app-update-manifest.json; do
  grep -Fqx -- "$name" <<< "$assets" || fail "Missing release asset: $name"
done
if grep -E '^ButlerSetup-|\.nupkg|^RELEASES|windows-x64-portable|\.msix' <<< "$assets"; then
  fail 'A stable release must not publish a Windows App'
fi
platforms="$(gh release download "$tag" --pattern app-update-manifest.json --output - | jq -c '[.artifacts[].platform] | unique')"
[ "$platforms" = '["darwin-arm64","linux-arm64","linux-x64"]' ] || fail "Unexpected App update platforms: $platforms"

# The release does not wait for its Store job; the package is uploaded only after it verifies.
sha="$(gh api "repos/$GH_REPO/commits/$tag" --jq '.sha')"
package=""
runs="$(gh api "repos/$GH_REPO/actions/workflows/release.yml/runs?branch=$tag&head_sha=$sha" --jq '.workflow_runs[].id')"
for run in $runs; do
  package="$(gh api "repos/$GH_REPO/actions/runs/$run/artifacts?name=windows-store-msix-x64" --jq '.artifacts[] | select(.expired | not) | .name')"
  [ -z "$package" ] || break
done
[ -n "$package" ] || fail "No release run of $tag at $sha has the Store package (store-msix failed or is still running)"

message="Windows App install and update were NOT verified: $tag ships them through the Microsoft Store only. Checked here: no Windows App asset or update entry, the Agent archive, and that the release run built the Store package."
printf '::warning title=Windows App not verified::%s\n' "$message"
printf '%s\n' "$message" >> "${GITHUB_STEP_SUMMARY:-/dev/null}"
