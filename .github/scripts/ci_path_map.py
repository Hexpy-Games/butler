"""Path-to-CI-group mapping tables for ci-changes.py."""
import json
from pathlib import Path

GROUPS = ('shell', 'rust', 'ui', 'ds', 'package', 'install', 'linux-package', 'workflows', 'licenses', 'signing', 'mobile')
SHARED = ('VERSION', 'LICENSE', 'package.json', 'bun.lock*', 'bunfig.toml', 'tsconfig*.json',
          '*eslint*', '*stylelint*', '*prettier*')
MOBILE_TOKENS_SOURCE = 'packages/butler-app/client/ui/src/libs/design-system/tokens.css'  # input of packages/butler-mobile/scripts/tokens.sh
WINDOWS_BROWSER_INPUTS = ('tests/smoke/composer-permission-agent-smoke.ts', 'tests/support/electron-page-cdp*', 'tests/support/smoke-capture.ts')
PACKAGING = ('packages/butler-app/client/electron/*', 'packages/butler-app/electron/*',
             'packages/butler-app/main/*', 'packages/butler-app/scripts/release/*',
             'packages/butler-app/scripts/windows/*', 'deploy/*',
             'tests/smoke/*update*', 'tests/smoke/quick-fixes*', 'tests/smoke/settings-release*',
             'tests/support/quick-fixes*', 'tests/support/native-app-server*',
             'tests/support/update-work*', 'tests/support/electron-page-cdp*',
             'packages/butler-app/client/ui/src/components/layout/SessionObserverTimeline.tsx',
             'packages/butler-app/client/ui/src/components/settings/Update*') + WINDOWS_BROWSER_INPUTS
# PR packaging exceptions; main/release still exercise every Rust payload change.
PR_PACKAGING = PACKAGING + ('VERSION', 'Cargo.toml', 'Cargo.lock', '**/Cargo.toml',
                            '**/Cargo.lock', 'packages/butler-agent/rust/scripts/*',
                            'packages/butler-agent/rust/crates/butler-platform/**')
BUN_MACOS = ('tests/unit/prepare-native-agent-script.test.ts',
             'tests/unit/run-fast-unit-tests.sh', 'tools/validation/*',
             '.github/workflows/bun-unit.yml')
MACOS = ('packages/butler-agent/rust/crates/butler-platform/**',
         '**/*macos*', '**/*darwin*', 'deploy/macos*')
# These harness inputs are never shipped in a production Agent payload.
RUST_TEST_ONLY = ('packages/butler-agent/rust/crates/butler-e2e/tests/*',
                  'packages/butler-agent/rust/crates/butler-e2e/fixtures/*')
SIGNING = ('deploy/macos*', 'packages/butler-app/scripts/release/*',
           'packages/butler-app/client/electron/*',
           'packages/butler-agent/rust/scripts/package-standalone-agent.py',
           'packages/butler-agent/rust/scripts/check_host_links.py',
           'VERSION', 'package.json', 'bun.lock', 'bun.lockb')
# Native Windows smoke inputs beyond Rust; other CI configuration stays out.
WINDOWS = ('deploy/windows**', '.github/workflows/**windows**', '.github/actions/**windows**/**',
           '.github/actions/release-python/**', '.github/actions/rust-agent-setup/**', '.github/scripts/**windows**',
           'windows**', '**/windows**', '**/windows**/**',
           'packages/butler-agent/rust/crates/butler-platform/**',
           'packages/butler-agent/rust/crates/butler-vault/**',
           'packages/butler-agent/rust/crates/butler-e2e/src/bin/e2e-vault.rs',
           'packages/butler-agent/rust/crates/butler-e2e/tests/vault.rs',
           'packages/butler-agent/rust/crates/butler-e2e/tests/vault/**',
           'packages/butler-agent/rust/crates/butler-e2e/tests/e2e/windows_**',
           'packages/butler-agent/rust/third_party/notify-windows-ledger/**', '.gitattributes') + WINDOWS_BROWSER_INPUTS
# Tracked files that no check consumes.
NO_CHECKS = ('.dockerignore', '.env.example', '.env.template', '.gitignore', '.mcp.json',
             '.vscode/*', 'butler.config.template.json', 'assets/butler_banner.png', 'scripts/demo/*')

# Lint-only inputs have no product consumer. Matching consumer rules below also
# apply: integration reuse hashes must observe release-only workflow changes.
CI_LINT_ONLY = (
    '.github/workflows/linux-apparmor-smoke.yml',
    '.github/workflows/ci-windows-main-failure.yml', '.github/workflows/release*.yml',
    '.github/workflows/post-release-verify.yml', '.github/workflows/macos-release-recovery.yml',
    '.github/workflows/e2e.yml', '.github/workflows/ds-approval.yml', '.github/workflows/ci-store-maintenance.yml',
    '.github/scripts/integration-proof.py', '.github/scripts/recover-release.py', '.github/scripts/release-notes.py', '.github/scripts/publish-release-checksums.py', '.github/scripts/test-*.py',
    '.github/scripts/ci-changes.py', '.github/scripts/ci_path_map.py', '.github/scripts/version.py', '.github/scripts/ci_parts.py', '.github/scripts/ci_consumer_test_support.py',
    '.github/scripts/ci_rust_inputs.py', '.github/scripts/ci_input_tests.py', '.github/scripts/ci_tier_tests.py', '.github/scripts/ci_release_tests.py', '.github/scripts/ci_receipts.py',
    '.github/scripts/ci_runtime_crates.py', '.github/scripts/runtime-crates.json', '.github/scripts/ci_runtime_tests.py',
    '.github/scripts/ci_ds_approval_tests.py', '.github/scripts/ci_main_failure.py', '.github/scripts/ci_main_baseline.py',
    '.github/scripts/ci-main-gate.py', '.github/scripts/ci_windows_cascade_tests.py', '.github/scripts/ci-check-selected.py', '.github/scripts/ds-approval.py',
    # Selection, receipt and hook machinery, and post-release tools.
    '.github/actionlint.yaml', '.github/workflows/cla.yml', '.github/workflows/native-deps.yml', '.github/workflows/ci-changes.yml',
    '.github/actions/changes/*', '.github/actions/ci-input-receipt/*', '.github/scripts/ci_shell.py', '.github/scripts/ci_shell_tests.py',
    '.github/scripts/ci-timings.py', '.github/scripts/migrate-ci-releases.py', '.github/scripts/verify-released-agent.py', '.github/scripts/branch-name.py',
    '.github/scripts/work-docs-lint.py', '.github/scripts/premerge.py', '.github/scripts/prepush*.py', '.github/scripts/fixtures/**',
)
# Integration packaging keys include Rust/UI and transitive producer inputs.
NATIVE_CI = ('rust', 'ui', 'package', 'install', 'linux-package')
CI_CONSUMERS = (
    # Lint publishes both workflow and license receipts. Its tested scripts and
    # their transitive imports must invalidate the license receipt as well.
    (('licenses',), (
        '.github/scripts/test-*.py', '.github/scripts/ds-approval.py', '.github/scripts/cargo-artifact-cache.py', '.github/scripts/agent-provenance.py', '.github/scripts/version.py',
        '.github/scripts/integration-proof.py', '.github/scripts/recover-release.py', '.github/scripts/release-notes.py', '.github/scripts/check-gate.py', '.github/scripts/ci_tool_path.py', '.github/scripts/ci_canon_online_path.py',
        '.github/scripts/ci-check-selected.py', '.github/scripts/cargo-target-release.py',
        '.github/scripts/runner_cache.py', '.github/scripts/ci-changes.py',
        '.github/scripts/ci_policy.py', '.github/scripts/ci_path_map.py', '.github/scripts/ci_parts.py',
        '.github/scripts/ci_consumer_test_support.py', '.github/scripts/ci_rust_inputs.py',
        '.github/scripts/ci_input_tests.py', '.github/scripts/ci_tier_tests.py', '.github/scripts/ci_release_tests.py',
        '.github/scripts/ci_ds_approval_tests.py', '.github/scripts/ci_runtime_crates.py',
        '.github/scripts/runtime-crates.json', '.github/scripts/ci_runtime_tests.py',
        '.github/scripts/ci_receipts.py', '.github/scripts/ci_main_failure.py',
        '.github/scripts/ci_main_baseline.py', '.github/scripts/ci-main-gate.py',
        '.github/scripts/ci_windows_cascade_tests.py',
        '.github/scripts/prepare-windows-zstd.py',
        '.github/scripts/*windows*safety.py', '.github/scripts/ci_shell.py', '.github/scripts/ci_shell_tests.py',
        '.github/scripts/prepush*.py', '.github/scripts/branch-name.py', '.github/scripts/work-docs-lint.py',
        '.github/scripts/migrate-ci-releases.py', '.github/scripts/balance-e2e.py', '.github/scripts/run-archive-libtest.py',
        '.github/scripts/summarize-test-log.py', '.github/scripts/cargo-source-times.py', '.github/scripts/cargo_units.py',
        '.github/actions/setup-oras/*', '.github/scripts/setup-oras.py')),
    (('rust',), ('.github/workflows/rust-*.yml', '.github/scripts/ci_runtime_crates.py',
                  '.github/scripts/runtime-crates.json')),
    (NATIVE_CI, (
        '.github/workflows/rust-archive.yml', '.github/workflows/rust-tests.yml',
        '.github/actions/e2e-stub/*', '.github/actions/butler-cloud/*', '.github/workflows/native-agent.yml', '.github/scripts/report-e2e-skips.py',
        '.github/actions/test-report/*', '.github/scripts/ci-test-report.py',
        '.github/actions/publish-cargo-target/*', '.github/workflows/install-smoke.yml',
        '.github/workflows/merge-agent-manifests.yml',
        '.github/scripts/test-ci-invariants.py', '.github/scripts/test-native-archive-safety.py',
        '.github/scripts/test-windows-ci-safety.py',
        '.github/scripts/test-windows-command-coverage.py', '.github/scripts/balance-e2e.py', '.github/scripts/e2e-durations.json',
        '.github/scripts/e2e-perf-filter.py', '.github/scripts/check-nextest-status.py', '.github/scripts/run-archive-libtest.py',
        '.github/scripts/ci-store-publish.py', '.github/scripts/summarize-test-log.py')),
    (NATIVE_CI + ('workflows',), (
        '.github/scripts/agent-provenance.py', '.github/scripts/cargo-artifact-cache.py',
        '.github/scripts/cargo-target-release.py', '.github/scripts/runner_cache.py',
        '.github/scripts/check-gate.py', '.github/scripts/ci_policy.py', '.github/scripts/ci_path_map.py',
        '.github/scripts/ci_tool_path.py', '.github/scripts/ci_canon_online_path.py', '.github/actions/release-python/**',
        '.github/actions/rust-agent-setup/*', '.github/actions/build-agent-archive/*',
        '.github/workflows/linux-packages.yml', '.github/workflows/macos-app-package.yml',
        '.github/scripts/*windows*safety.py', '.github/scripts/prepare-windows-zstd.py',
        '.github/scripts/cargo-source-times.py', '.github/scripts/cargo_units.py', '.github/actions/setup-oras/*', '.github/scripts/setup-oras.py')),
    (NATIVE_CI + ('ui',), ('.github/actions/assert-home-untouched/*',)),
    # Every job runs through it: a real dependency, not a fallback.
    (tuple(g for g in GROUPS if g != 'shell'), ('.github/scripts/isolated.py',)),
    (NATIVE_CI, ('.github/workflows/macos-*.yml',)),
    (('signing',), ('.github/workflows/macos-selftest.yml',)),
    (('ui',), ('.github/workflows/bun-*.yml',)),
    (NATIVE_CI + ('ds', 'mobile', 'workflows'), ('.github/actions/bun-setup/*',)),
    (('ds', 'workflows'), ('.github/workflows/*site*.yml',)),
    (('rust', 'ui', 'package'), ('.github/workflows/*windows*.yml',
                               '.github/actions/*windows*/**', '.github/scripts/*windows*',
                               '.github/scripts/prepare-native-embedding.py')),
    (('workflows',), ('.github/actions/build-windows-agent/*',
                      '.github/actions/package-windows-app/*',
                      '.github/actions/windows-runner-*/*',
                      '.github/actions/windows-preview-gate/*',
                      '.github/workflows/windows-powershell-diagnostics.yml',
                      '.github/workflows/windows-released-smoke.yml')),
)

# The locked inventory declares the non-manifest inputs it fingerprints too.
# Read the checkout, never an owner's runtime data directory.
LICENSE_INPUTS = set(json.loads((Path(__file__).resolve().parents[2] /
                                'deploy/licenses/catalog.json').read_text(encoding='utf-8'))['inputs'])
