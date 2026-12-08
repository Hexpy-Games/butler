#!/usr/bin/env bash
# A release publishes the unsigned Windows App and its update entry.
# The Store package is built separately.
set -euo pipefail
tag="${1:?Usage: verify-windows-release.sh vVERSION}"
fail() { printf '::error::%s\n' "$1"; exit 1; }

assets="$(gh release view "$tag" --json assets --jq '.assets[].name')"
v=${tag#v}
agent="butler-agent-$v-windows-x64.zip"
setup="ButlerSetup-$v-x64.exe"
portable="butler-app-$v-windows-x64-portable.zip"
nupkg="$(grep -E -- '-full\.nupkg$' <<< "$assets")" || fail 'Expected exactly one full nupkg release asset'
[[ "$nupkg" != *$'\n'* ]] || fail 'Expected exactly one full nupkg release asset'
for name in "$agent" "$agent.sha256" install.ps1 app-update-manifest.json \
  "$setup" "$setup.sha256" "$portable" "$portable.sha256" RELEASES RELEASES.sha256 "$nupkg.sha256"; do
  grep -Fqx -- "$name" <<< "$assets" || fail "Missing release asset: $name"
done
platforms="$(gh release download "$tag" --pattern app-update-manifest.json --output - | jq -c '[.artifacts[].platform] | unique')"
[ "$platforms" = '["darwin-arm64","linux-arm64","linux-x64","windows-x64"]' ] || fail "Unexpected App update platforms: $platforms"

# The release does not wait for its Store job; the package is uploaded only after it verifies.
sha="$(gh api "repos/$GH_REPO/commits/$tag" --jq '.sha')"
package=""
runs="$(gh api "repos/$GH_REPO/actions/workflows/release.yml/runs?branch=$tag&head_sha=$sha" --jq '.workflow_runs[].id')"
for run in $runs; do
  package="$(gh api "repos/$GH_REPO/actions/runs/$run/artifacts?name=windows-store-msix-x64" --jq '.artifacts[] | select(.expired | not) | .name')"
  [ -z "$package" ] || break
done
[ -n "$package" ] || fail "No release run of $tag at $sha has the Store package (store-msix failed or is still running)"

printf '%s\n' 'Checked the Windows release assets, update entry and Store package. The verify job checks install and update.' >> "${GITHUB_STEP_SUMMARY:-/dev/null}"
