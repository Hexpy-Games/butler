# Instructions for coding agents

The standing rules of this repository. When a mistake repeats, add or sharpen a rule here; leave out the story behind it.

## Repository rules

- **Nothing personal.** Nothing about a person, or specific to one person's computer, goes into the repo, a commit message, an issue or a pull request: no names, quotes, home paths, host names, private addresses, private folders or services, and no stories about what happened on someone's machine. `lint:repo` checks tracked files for home paths and private network addresses. Set `BUTLER_PRIVATE_TERMS_FILE` to a file outside the repo (one term per line) to check for your own terms too.
- **Tests:** No unit tests, no exceptions. Verify behaviour with E2E in `packages/butler-agent/rust/crates/butler-e2e` (stub tier) and real-app smokes. Never write a test outside butler-e2e: source-check fails on Rust tests, `cfg(test)` code and `tests/` dirs outside it, and `.github/scripts/no-unit-tests.py` fails on `*.test.*` files, `bun test` scripts and Python unittest. No screen recordings.
- **Code shape:** files ≤500 lines, production functions ≤80 lines. OS-specific code only in `butler-platform`. Keep code readable and minimal; never game checks.
- **Unsafe code:** none, with one exception: `butler-platform/src/package_host/launch.rs`. It starts the packaged Agent's relaunched copy with `PROC_THREAD_ATTRIBUTE_DESKTOP_APP_POLICY` and `PROC_THREAD_ATTRIBUTE_JOB_LIST`, which std and winsafe cannot set, so commands the Agent runs leave the MSIX package and write the user's real AppData and HKCU. Microsoft Store policy 10.6.3 rules out the `unvirtualizedResources` capability that would replace it. Only butler-platform lowers `unsafe_code` to deny, and only that module allows it; every unsafe block carries a `// SAFETY:` comment, and no raw pointer or handle leaves the module.
- **Performance design:** No full scans on request paths, blocking I/O on Tokio workers (use `spawn_blocking`), or per-poll whole-file reads. Idle work must be change-driven.
- **E2E auth and models:** stub or replay only. Live calls and authorized cassette recording use only the provider and model set in the `live-e2e` environment variables `BUTLER_E2E_LIVE_PROVIDER`/`BUTLER_E2E_LIVE_MODEL`, even when existing cassettes name other models. Never hard-code one provider.
- **UI copy:** a few words, disabled state with tooltip, or brief toast; no banners. Korean: “예약 작업” (never “자동화”), “버틀러”. English: “schedule”. Korean copy stays plain and terse, never needlessly friendly, and matches the register of the neighbouring strings; never convert other strings' register as a side effect. Text the user says or taps (reply buttons, example inputs) may stay 해요체. Model-generated text follows the user's persona, not this rule.
- **Design system:** never change DS components or blocks inside a product commit. A change under `libs/design-system/{components,blocks,shadcn}` or the root DS CSS needs the project owner's approval: a `DS-Approved: <who, when, where>` trailer in a commit or the merge commit, or the `ds-approved` label on an external PR. `scripts/premerge` and the PR `ds-approval` check fail when both are missing. Fix a DS bug in the DS, never with a product-side workaround, and never edit a test only to match new CSS.
- **UI changes:** include and compare before and after screenshots of every screen the change can affect. For shared DS blocks that means both themes, desktop and mobile, wallpaper and plain, and pending and completed onboarding.
- **Focus rings** must never be clipped. A container that clips its content (overflow, clip-path, mask or edge fades) must leave `--focus-ring-room` for focus rings, and a card that clips its own content must draw the ring on the card. Run `bun run app:focus-ring:smoke` for any UI change.
- **Security:** never print tokens, keys or other secrets, and never widen access defaults. Approval cards show the exact action.
- **Versions:** never hardcode a product version in CI or scripts, and never edit a version-bearing file by hand; bump only with `.github/scripts/version.py set`. CI and scripts derive the version from `VERSION` or a file the version lint keeps equal to it. A literal version is allowed only as a fixture no bump changes.
- **Issue links:** a merge commit message (or an external PR body) names each issue with a closing keyword (`Fixes #N`), or `Part of #N` / `Related #N` when it stays open; never a bare `#N` or `Refs #N`. GitHub closes `Fixes` issues when the merge reaches `main`; a fix merged into `release/**` closes when the release merges back.
- **Native dependencies:** static ORT recipe: [Rust README](packages/butler-agent/rust/README.md) and #293.
- **Self-hosted Windows runners:** use only the existing toolchain and job files in the workspace or `RUNNER_TEMP`; never run installer/setup actions, machine/user package installs, or registry, startup, service or PATH writes. Missing required tools must fail clearly, without installation.

## Documents

Never add work documents (plans, specs, reports, audits, handoffs, checkpoints, notes, PR-body drafts) to the repo; put a plan or report in your final message. Scratch belongs in `$TMPDIR`, never the tree. The repo holds code, product READMEs, these rules, release notes and explicitly allowed source assets.

## Working rules

- **Isolation.** Run every test and check command with `HOME` and `BUTLER_DATA` pointed at a fresh temp dir. This covers Bun lint/typecheck, lifecycle-check and E2E. Use, for example, `python3 .github/scripts/isolated.py <command>` (path from the repo root), which removes both when the command ends.
- **Installed Butler.** Never touch a Butler that someone uses: its data folder (`~/.butler`), its port, its install folder or its service.
  - Only an explicit request in the task changes that. Then back up the databases first and stop the agent gracefully with `butler-agent stop --data <folder>`.
  - When the task grants read access, read through Butler's own APIs or a read-only copy. Never open state, token or secret files directly.
- **Processes.** Never kill processes by name pattern (`pkill`, `killall`); kill only PIDs you started and recorded. An App or agent a test starts must not outlive its harness: send its stdio to a file and kill the child PID on every exit path.
- **Scope of writes.** Write only inside your worktree, plus the build caches (`~/.cargo`, `~/.bun`, temp dirs).
- **Refused commands.** When a sandbox or guard rejects a command, stop and report. Never reach the same effect through another tool, interpreter, API or script.
- **Resource floors.** When a rule sets a floor, such as free disk space, stop your own work at the floor, not under it.
- **Evidence builds.** Take evidence from a binary built from a clean checkout in your own target, with its hash recorded. A version string doesn't prove which build a binary is.
- **TypeScript validation.** `bun run check` runs lifecycle-check, lint and typecheck; don't run all of it for every change.
  - For changes to `packages/butler-app/**`, `packages/butler-i18n/**` or any `*.ts`/`*.tsx`, run `bun run lint` and `bun run typecheck`. Run lifecycle-check only when UI lifecycle assets or inputs change.
  - For Rust-only changes, skip all Bun checks. E2E and real-app verification remain the primary evidence.
- **Covering tests.** Run the existing E2E and smokes that cover the paths you touched, not only the ones you add. Find them by searching for the module, config file, CLI command or data-folder writes you changed. For shutdown paths, cover the full queue: an active turn plus queued follow-ups.
- **Root causes.** Fix the cause, not the symptom. Never skip, weaken or retry tests to get green. Never raise timeouts or loosen performance budgets. If you can't reproduce a failure, say so; don't claim a cause you haven't shown.
- **No special cases (zero tolerance).** Production code must never contain domain-specific or test-specific cases. That means no branches, strings, paths or names keyed to a test fixture, cassette, E2E command, acceptance scenario, site, app, one person's values (host name, user name, folder) or CI environment. The same holds for tool descriptions and prompts: never tailor them to an acceptance scenario. A fix must be a general rule that would also be correct for inputs no test uses. If only a special case makes a test pass, stop and report. Every change by a coding agent gets an independent review for this.
- **Scope discipline.** Do only the task. Report a problem only with evidence on the task's path (a reproduced failure or a measured number); no hypothetical or "potential" issues. Something clearly broken outside the task gets one line in the final message under "Out of scope, not touched"; no investigation, no fix. Touch only the files the task needs: no extra refactors, renames, cleanups or tests. Don't tune differences within noise (tens of ms or under ~5%) unless the task's stated budget is missed.
- **Complete work.** Deliver every item of the plan or spec. Work is done only when every acceptance item is met; before merging, name each item left undone, with the reason.
- **Performance failure criteria.** Work on real problems, not numbers. Performance is a problem only when a user would actually notice it:
  - a visible stall or freeze;
  - typing or clicking that feels laggy;
  - waits of seconds the user sits through;
  - Butler holding the machine's CPU, memory, disk or network while the user does nothing.
  Keep perf checks, but put each failure line at an incident-level threshold: the point where the result is a real problem. A path that normally takes about 10 ms fails at a few hundred ms, not at 11 or 20 ms. Base each line on today's measured normal, an order of magnitude above it or where a user would notice, whichever comes first. A small change below that line, such as 10 ms becoming 20 ms, is not a failure, not a fix task and not an issue. The existing product budgets stay: startup, idle disk writes ≤1 MB/60 s, 1 s refusal latency. Test timeouts detect hangs only.
  - Idle cost is performance too. Never preload, prewarm or keep a resident worker or process for a speculative speedup, such as loading a model or spawning a spare shell. Load on demand. A rare wait of a few seconds is acceptable; a constant background cost is not.
- **Performance without cutting quality.** Meet a latency or throughput budget by doing less *work*, never by returning less *content*. Truncating, dropping fields, skipping items, lowering fidelity or serving stale cached data to pass a budget is a failure. Every timed perf check must also assert that the response is complete and correct (counts, order, latest state).
- **Main failures: fix it or don't file it.** Don't retry, skip, or mark tests ignored to get green. When a test fails on main without a code change, file a GitHub issue only together with a fix: start the fix the same day, and close the issue from the fix merge with `Fixes #<n>`. One issue per root cause: search first (`gh issue list --search "<test name or file>"`) and comment on a matching open issue instead of filing another. Never file an issue only to justify a CI re-run; re-run only with the run linked on that in-progress issue.
- **Before pushing:** Fetch origin and merge your base if it moved, then run `scripts/prepush`; it must pass; if TS/UI changed, also follow the TypeScript validation rule. A push to `main` or `release/**` runs `scripts/premerge` in the pre-push hook.
- **Git hooks.** Never skip them: no `--no-verify` on a commit or a push. When a host lacks a tool a hook needs, push from a host that has it. A commit already pushed without hooks must pass the real hook before it merges.
- **Pushing.** Push only when the task allows it. Main-push CI is an alarm: a red run opens a `Main CI failure` issue proposing `git revert -m 1 <merge>`.
- **Missing PR checks.** When `gh pr checks` lists nothing, look for a merge conflict before you report success.
- **Final message:**
  - what changed;
  - each check and test you ran, with its result;
  - measured numbers;
  - anything left undone, with file:line.

## Branches and pushing

- Branch from `origin/main` as `<type>/<slug>`: `feat`, `fix`, `perf`, `refactor`, `ci`, `build`, `docs`, `test`, `chore` or `research`. Name the work, never the tool; `codex/`, `claude/` and other agent prefixes are forbidden. `scripts/prepush` checks the name on every branch push. There are no bot exceptions in this repo.
- Only when the task names a release branch, branch from `origin/release/<v>` as `fix/<v>-<slug>`. Release branches are `release/<v>`, where `<v>` is `X.Y.Z` or `X.Y.Z-preview.N`.
- Push only your own branch. Never push to `main` or `release/**` unless the task says to merge; then merge exactly as CONTRIBUTING.md "Branches and CI" describes. Never force-push, create or delete release branches or `v*` tags, and never merge pull requests.
- Don't open pull requests; work reaches `main` as a merge commit. Pull requests are for external contributors.
- Before pushing, fetch and merge your base if it moved. Never rebase a pushed branch.
- Merges into `main` run `scripts/premerge` (prepush checks, workspace Clippy, DS approval, the CI jobs selected by the changed paths, the stub E2E of the changed features, and on macOS the pane motion smoke). A re-merge onto a moved `main` reuses the earlier pass when the change is identical and the incoming commits share no CI category with it. The host sets the build target and lock (`BUTLER_PREMERGE_TARGET`, `BUTLER_PREMERGE_LOCK`). Run the existing stub E2E and perf tests covering your changed paths locally, isolated, and report every result.
- Cherry-pick into a release fix only when asked, with `-x`. Release fixes merge into `release/<v>`, and the release merges back into `main`; both are merge commits pushed directly.
- Never add workflow branch allowlists or advisory flags. A coordinator can waive a named known-flaky failure for a preview in an open issue, then notify the owner. Stable waivers require the owner's approval. Follow the waiver record format in CONTRIBUTING.md.
