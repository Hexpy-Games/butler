# Static ONNX Runtime and protoc recipe

`prepare-static-ort.py` prepares the pinned static ONNX Runtime (ORT) link cache and the pinned `protoc` for one native target. The build is always native: `--target` defaults to the host and must match it.

| Target | Rust host triple | Host requirements | CI coverage |
| --- | --- | --- | --- |
| `macos-arm64` | `aarch64-apple-darwin` | macOS system `/usr/bin/curl`, Xcode command-line tools (`xcrun`/clang) | official prebuilt ORT for CI; custom static build for releases |
| `linux-x64` | `x86_64-unknown-linux-gnu` | `/usr/bin/curl`, a C/C++ compiler (`CC`/`CXX`, default `cc`/`c++`) | official prebuilt ORT for CI; custom static build for packages |
| `linux-arm64` | `aarch64-unknown-linux-gnu` | as `linux-x64` | official prebuilt ORT for nightly CI; custom static build for packages |
| `windows-x64` | `x86_64-pc-windows-msvc` | `%SystemRoot%\System32\curl.exe`, Visual Studio with the x64 C++ tools; the full build runs in an x64 developer environment (`cl.exe` on `PATH`) with symlink rights and a short `CARGO_TARGET_DIR` | official prebuilt ORT for the compile check; pinned static SDK for releases |
| `windows-arm64` | `aarch64-pc-windows-msvc` | as `windows-x64` with the ARM64 C++ tools. Protoc and CI ORAS run under emulation | none yet. The SDK builds from source because no SDK is published |

The custom static recipe needs Python 3.9+, Rust 1.99.0 and more than 8 GiB free. CMake, Ninja and protoc come from pinned archives; they do not need a global installation. The script rejects other hosts and caps downloads, archive expansion, build time, parallel jobs and disk use. The `ort` crate's official prebuilt binaries cover the four CI targets; its Windows archive includes DirectML, and that job only type-checks without linking or running the agent.

`packages/butler-app/client/electron/scripts/prepare-native-agent.mjs` is the native payload producer for macOS arm64 and Linux x64/arm64. It invokes the recipe with the matching `--target` (`macos-arm64`, `linux-x64`, `linux-arm64`), then passes the returned `ORT_LIB_PATH`, `PROTOC` and `CMAKE` to a release build that selects `--no-default-features --features static-ort`. Linux package builds use that mode on release tags and use prebuilt ORT for PR smoke checks. CI/dev builds select the default `prebuilt-ort` feature; downloaded artifacts are cached through `ORT_CACHE_DIR` in the Rust cache. Setup still uses `--protoc-only` where the Lance and Whisper build scripts need their tools and never compiles ORT from source.

## Pinned inputs

`static-ort.lock.json` holds every input URL, revision, archive SHA-256 digest and digest provenance. `sources` (ORT, ONNX, Eigen) are shared by all targets; each `targets` entry pins that target's CMake, Ninja and protoc archives and its build settings (Linux and Windows build with 4 parallel jobs, macOS with 2). The ORT and ONNX digests were measured from official GitHub commit tarballs. CMake digests match Kitware's published `cmake-3.31.10-SHA-256.txt` and release API digests. The Linux and Windows protoc digests match the protobuf release API digests; the macOS protoc and all Ninja digests were measured from official release assets. ORT pins an Eigen archive SHA-1 whose current official GitLab archive bytes differ. The recipe verifies the currently observed official commit archive SHA-256 and passes its extracted source through `FETCHCONTENT_SOURCE_DIR_EIGEN`. This preserves the commit, but does not claim the archive bytes match ORT's pinned SHA-1.

Linux and Windows builds pass `--compile_no_warning_as_error`: the pinned ORT predates the runners' compilers, whose new warnings would otherwise fail the build. Linux builds also compile C++ with `-include cstdint`, because GCC 15's libstdc++ no longer includes `<cstdint>` transitively and the pinned ORT relies on it (GCC 13 on the CI runners is unaffected). Off Apple, ORT always builds its loader for shared execution providers (`libonnxruntime_providers_shared.so`, `onnxruntime_providers_shared.dll`); the static CPU build neither links nor loads it, so it is the one dynamic library the output check allows. Windows sources nest past `MAX_PATH`: the recipe extracts through extended-length paths and uses short staging names, and the cache root (`CARGO_TARGET_DIR`) must be short (the CI runner's `D:\a\_temp\ort-cache` is). The macOS build arguments are unchanged.

## Cache

A target added after the SDKs were published is defined in its own `static_ort_<target>.py` and listed in `static_ort_registry.py`. Its key also covers that file, and the other targets' keys do not change.

The custom static cache lives under `${CARGO_TARGET_DIR:-packages/butler-agent/rust/target}/native-deps/`, outside the packaged application. Its stable SHA-256 key (`--fingerprint`) covers the target's projected lock, all build flags, `static_ort_build.py`, target definitions and the pinned Rust toolchain. Extraction, placement and verification code do not change this key. Keys use namespace 2. Changed build inputs use a new key. Producer compiler/SDK and Python identities remain recorded as provenance; consumers verify the published bytes rather than rebuilding on runner-image changes. A cache is adopted only with a matching completion manifest, archive digests, all static-library digests, the configured static/nonminimal build (and arm64 on macOS), the `ort-sys` dependency layout and no ORT dynamic library. Incomplete or changed caches fail closed. The build stage is renamed after completion; its Unix `_deps` link is relative; Windows uses `build/Release/_deps` directly without a link or copy. With `ORT_LIB_PATH=build/Release` and an empty profile, ort-sys selects that real dependency directory. Cargo consumes the final libraries and protoc path. The retained CMake cache is not reused for incremental rebuilding. The producer forces static linking and checks the dependency closure before copying a payload: Mach-O on macOS, ELF `NEEDED` entries on Linux (glibc, libgcc and libstdc++ only). It never copies an ORT shared library. `packages/butler-app/scripts/release/package-linux-app.ts` bundles the Linux payload into the DEB and Arch App packages (`.github/workflows/linux-packages.yml`).

`--fingerprint` prints the static cache key without preparing anything, so a release cache keyed by it is reused exactly when the script would reuse the cache. `--protoc-only` prepares just the pinned protoc under the same root; CI/dev builds use that mode and let `ort` download its official prebuilt binary rather than running the custom ORT build.

Run the existing producer on a macOS arm64 build host:

```sh
node packages/butler-app/client/electron/scripts/prepare-native-agent.mjs darwin arm64 /path/to/output/bundled-agent
```

Prepare a Linux or Windows cache directly (prints `ort_lib_path`, `protoc` and `fingerprint` as JSON):

```sh
python3 packages/butler-agent/rust/scripts/prepare-static-ort.py              # host target, full build
python3 packages/butler-agent/rust/scripts/prepare-static-ort.py --protoc-only
```

The previously isolated static ORT 1.21.0 build and API-21 link probe established the recipe inputs. A clean build through this repository-owned recipe and a full release package remain unverified until the combined release check.

## Published native SDKs

The `native-deps.yml` push run on main publishes each hosted target's `native-deps-<target>-<key>.zip` to GHCR. CI trusts a published SDK only when its digest matches the key's pin in `static-ort-published.json`.

The ZIP retains pinned source and tool archives, every static library, CMake settings, protoc and the complete digest manifest, without build intermediates or source trees. Consumers verify the pinned digest and recorded size before safe extraction, reconstruct the relative `_deps` link, and run the existing archive, library, configuration and protoc digest checks. Local builds can compile from source. `--build-only` is reserved for the publisher.

Merge a recipe, toolchain or lock change first so `native-deps.yml` can publish the SDKs on main. Static ORT preparation fails closed on every non-Windows GitHub Actions run that consumes the SDK until a follow-up commit pins the digests. Use the `Published verified … run=` lines from the latest successful `native-deps.yml` run on main because a re-run can republish the tag. Never pin a digest from an `Already published` line. Self-hosted Windows runners build the SDK from source and cache it locally. No SDKs are published for these runners.

Removing the static ORT Actions-cache restore/save steps stops new SDK cache entries. Existing `static-ort-*` entries can be removed by the coordinator with `gh cache delete <cache-id> --repo Hexpy-Games/butler` after listing them with `gh cache list`; Cargo caches should be retained.

## Host package isolation and load-path guard

ORT uses `FETCHCONTENT_TRY_FIND_PACKAGE_MODE=NEVER` and disables both CMake
package registries. Optional Git discovery is disabled: these source archives
have no Git checkout metadata. The child environment removes inherited package, header,
library, compiler-flag and dynamic-loader search redirects, including package
`*_ROOT`/`*_DIR` variables. pkg-config searches an empty stage directory.
Unix PATH contains pinned Ninja/CMake, Python's directory and system tool
locations. Linux resolves CC/CXX before narrowing PATH. Windows retains the
MSVC developer-shell PATH in the child process only.

The CMake cache rejects dependency paths outside recipe and platform roots;
protobuf, abseil and re2 package directories must be inside the build stage.
The recorded producer stage, platform roots, Python prefix and cache digest
allow the same check after SDK relocation. Release preparation also refuses Rust dependency environment
switches and Rust link-search overrides. `--fingerprint` and `--protoc-only`
remain inspection/tool-only modes. Release CI exposes its selected Python on PATH
without setup-python package-search environment exports; inherited overrides
still fail preflight. Cargo's pinned protoc is unchanged; ORT
builds the protoc matching its own vendored protobuf.

`check_host_links.py` checks Mach-O dylib loads and LC_RPATH, and ELF NEEDED
paths and RPATH/RUNPATH, after native payload builds and standalone packaging.
Mac App packaging checks every Mach-O in the signed bundle, including Electron
helpers with parentheses in their names. Only system/relative Mach-O loads,
loader/executable-relative LC_RPATH and `$ORIGIN`-relative ELF search paths
pass. Existing ELF library and Windows DLL allowlists still apply.

The isolation changes `static_ort_build.py`, so all four SDK fingerprints
change. No compatibility mapping is added; publish the new SDKs before
release consumers request them with `--require-prebuilt`.
