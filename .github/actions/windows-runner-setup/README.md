Self-hosted Windows jobs (labels `butler-win` and `butler-win-release`) run for
release branches, tags, the daily scheduled run and manual dispatch. Pushes to
`main` and pull requests use GitHub-hosted runners. The runner must start in a
signed-in desktop session: as a Windows service it has no visible desktop, MXC
is unavailable and the jobs that require it fail. A maintainer registers the
labels in GitHub runner settings. Installer, protocol, lifecycle and LAN
verification runs on disposable `windows-latest` with compiled artifacts.
No self-hosted job may register protocols, services, login items, shortcuts,
credentials or firewall rules. A temporary profile does not isolate the registry.

Cargo targets, ORT, Bun, npm and NuGet caches live under
`butler-windows-runner` beside `github.workspace`, inside each runner's own `_work` tree.
Targets are separated by workflow, ref and compiler/build identity; checkout
cleanup cannot remove them. Matching targets restore validated source mtimes
without downloading or replacing compiled outputs. Only job profiles are temporary.
Release-lane jobs (release `stub`, `build`, `e2e-live`) share the job concurrency group `windows-release-lane` and never overlap; dispatched `stub` and `build` jobs keep per-ref groups. Cargo's shared download cache
uses its own locks; installed Rust toolchains are read without updating them.
The pinned ORT recipe verifies archive and output hashes before reuse.
The compiler wrapper is cleared to avoid a shared sccache daemon/port.
Cleanup removes only the job's GUID profile under `RUNNER_TEMP` and checks the
user's protocol key unchanged; it never deletes another job's target cache.
Workflow concurrency groups coalesce runs by ref; only `windows-release-lane` spans refs.
Installer and Task Scheduler smokes remain on disposable hosted runners;
Squirrel resolves Windows known folders, so changing LOCALAPPDATA alone would
not protect the user's real install on a self-hosted runner.

Branch previews use `ci-fast` (release optimization, no LTO, 16 codegen units).
Windows tags use `release` with action-scoped thin LTO and one codegen unit. If the self-hosted runner is offline, select the
release tag in Actions → Butler Release → Run workflow, set `runner` to `hosted`.
The hosted fallback builds the same release profile and native dependency recipe.
Do not dispatch on a branch: this workflow publishes release assets.
