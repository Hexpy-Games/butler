#!/usr/bin/env bash
# A release publishes the unsigned Windows App and its update entry.
# The Store package is checked by verify-store-package.sh.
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

printf '%s\n' 'Checked the Windows release assets and update entry. The verify job checks install and update.' >> "${GITHUB_STEP_SUMMARY:-/dev/null}"
