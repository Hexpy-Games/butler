# Release disclosures

Butler is free, MIT-licensed open-source software; HexpyGames may offer
optional paid services. The owner approved disclosure plus upstream license
links, including the six existing MPL-2.0 components and the Electron/ONNX
supplier collections. Our generated payload contains no full
license bodies or shared text store. Electron retains the license files supplied
in its original runtime; our packagers do not duplicate them.

`catalog.json` keeps reviewed license IDs, source evidence hashes, attribution
and links, without full texts. Generation validates locked input fingerprints,
production npm closure and vendored third-party notice sources. Fingerprints cover
Cargo/Bun lockfiles, Cargo and packaging manifests, the generator/collector and
their embedded config/allowlist, the static-ORT lock, and parsed model identity
constants. Rust comments, first-party code, prompts and unrelated asset bytes do
not invalidate the inventory. Added/removed manifests or notice sources do.
Staleness errors list the changed input paths and one refresh command. Every inventory component remains
disclosed with name, version, SPDX expression (or the supplier's explicit
LicenseRef), upstream link(s), and available copyright attribution lines.
Supplier collections remain collection entries; individual supplier versions and
SPDX metadata are not consistently available upstream. Attribution lines from
these collections are retained; their complete license conditions are linked.

Pinned repository license files are linked where the evidence resolves their
path. Cargo's VCS metadata supplies the commit and package subdirectory. Explicit
upstream evidence URLs retain their pinned identity. Otherwise the versioned
crates.io/npmjs.com package page or project homepage is used. The BGE-M3 model
card and license identity match the runtime's frozen revision
`4de13258303883538bd53b696b452bf8099f0858`; refresh reads that constant instead
of following the Hub's latest revision. The voice model entry follows the frozen
revision in `downloads.rs`. Complete pre-existing local model caches
retain the runtime's existing byte-derived identity behavior.

## Validation and refresh

Run checks with temporary HOME/BUTLER_DATA and preserve Cargo caches;
`.github/scripts/isolated.py` does both and removes the folders afterwards:

```sh
python3 .github/scripts/isolated.py bun install --frozen-lockfile --ignore-scripts
python3 .github/scripts/isolated.py node deploy/licenses/generate.mjs --check
python3 .github/scripts/isolated.py node deploy/licenses/check.mjs
python3 .github/scripts/isolated.py node deploy/licenses/verify-packaging.mjs
python3 .github/scripts/isolated.py npm --prefix packages/butler-app/client/ui run build
python3 .github/scripts/isolated.py bun tests/smoke/open-source-licenses-smoke.ts
```

After dependency changes, install the locked packages (including Electron's
runtime for evidence collection), run
`python3 .github/scripts/isolated.py python3 deploy/licenses/refresh.py`, review
the updated inventory, then run `node deploy/licenses/generate.mjs`. Refresh
fetches upstream evidence; generation and checks are offline and deterministic.
The renderer inventory is derived only from `bun.lock`, including the union of
platform-specific optional dependencies. Build jobs use frozen Bun installs;
legacy workspace npm locks must not replace that graph. The Vite emission check
also rejects any actual bundled package/version outside the locked inventory.

Missing/unknown licenses, missing/invalid HTTPS links, stale inventory, and a
model revision mismatch fail CI. Existing SPDX allowlist and version-scoped MPL
exceptions remain enforced; the owner accepted those exceptions.

## Artifact layout

The renderer build emits `THIRD_PARTY_NOTICES.txt.gz`. Gzip is deterministic and
built-in `DecompressionStream` expands it only when the viewer is opened. Closing
the viewer releases its parsed disclosures. Startup and idle perform no reads
and hold no inventory data. The smoke asserts the complete inventory and
measures opening time and retained browser heap, plus responsive search/expand.
App and DS-site builds also emit `THIRD_PARTY_NOTICES.txt` with the bundled
Pretendard, IBM Plex Mono, IBM Plex Sans KR and KaTeX OFL texts, preserving the
readable font notices beside `index.html` without duplicating the full
component inventory.

| Artifact | Single disclosure data file |
| --- | --- |
| macOS App | `Contents/Resources/bundled-agent/resources/app-client/dist/THIRD_PARTY_NOTICES.txt.gz` |
| Linux/Windows App | `resources/bundled-agent/resources/app-client/dist/THIRD_PARTY_NOTICES.txt.gz` |
| Agent archive | `resources/app-client/dist/THIRD_PARTY_NOTICES.txt.gz` |
| Browser renderer | `THIRD_PARTY_NOTICES.txt.gz` beside `index.html` |

App resources and the Agent archive root contain a short human-readable
`THIRD_PARTY_NOTICES.txt` pointer with a `gzip -dc` command. This exposes the full
plain-text disclosure offline without a second stored copy; the App/browser
viewer also reads it locally. The Electron app protocol maps the exact notice
URL to the bundled Agent's copy. The gateway reads that same renderer asset.

Previously the App copied the 14,658,099-byte document three times: App renderer,
bundled Agent bin, bundled Agent renderer (43,974,297 notice bytes). The reported
43,961,730-byte resource-layout delta also included a net -12,567 bytes in other
resources. The archive copied it twice. The finalizer removes the two redundant
App copies; Agent packaging adds only its readable pointer. Packaging smoke uses
the real App finalizer and Agent archive writer with isolated fixture
payloads, validating byte-for-byte completeness and size budgets. It does not
build an entire Electron release or claim signing/notarization validation.
