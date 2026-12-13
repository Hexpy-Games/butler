"""Shared smoke job policy; integration uses per-job receipt selection."""


# On PRs linux-archive owns both compilation and workspace smoke results.
# shellcheck is a hosted Linux lint, so packaging script findings fail the PR.
# ci-invariants proves CI policy before merge; the archive step runs only on main/release.
PR_FAST_JOBS = frozenset(('lint', 'windows-check', 'shellcheck', 'ci-invariants', 'linux-clippy',
                          'linux-archive', 'ui', 'ds', 'mobile'))
# Repository files outside .github that the CI policy tests load.
CI_TEST_INPUTS = ('packages/butler-agent/rust/scripts/*-standalone-agent.py',)

def rust_jobs(outputs, event):
    rust = outputs['rust'] == 'true'
    package = outputs['package'] == 'true'
    signing = outputs.get('signing') == 'true'
    install = outputs['install'] == 'true'
    linux_package = outputs['linux-package'] == 'true'
    integration = outputs['tier'] == 'integration'
    arm_tests = rust and integration
    macos = rust and (event != 'pull_request' or outputs.get('macos') == 'true')
    # ARM64 Clippy/doctests live on main push and release, never on PRs.
    selected = {
        'windows-check': rust, 'shellcheck': package or signing, 'selftest': package or signing,
        'ci-invariants': outputs['workflows'] == 'true',
        'linux-clippy': rust, 'linux-archive': rust,
        'linux-tests': rust and event != 'pull_request',
        'linux-canon-online': rust and integration and outputs.get('canon-online') == 'true',
        'linux-perf-archive': rust and integration, 'linux-perf': rust and integration,
        'linux-native': linux_package or install or (rust and integration),
        'macos-archive': macos, 'macos-native': integration and (rust or package or install),
        'macos-tests': macos, 'macos-perf-archive': rust and integration, 'macos-perf': rust and integration, 'macos-package': package and integration, 'macos-updates': package and integration,
        'install-x64': install, 'install-arm64': install, 'install-macos': install and integration, 'install-merge': install and integration,
        'linux-arm64-archive': rust and event != 'pull_request',
        'linux-arm64-native': arm_tests or linux_package or install,
        'linux-arm64-tests': arm_tests, 'linux-arm64-perf-archive': arm_tests, 'linux-arm64-perf': arm_tests,
        'linux-package-x64': linux_package, 'linux-package-arm64': linux_package,
        'ui': outputs['ui'] == 'true',
        'ds': outputs['ds'] == 'true' and (event != 'push' or integration),
        'mobile': outputs.get('mobile') == 'true',
    }
    if event == 'pull_request':
        selected = {name: enabled and name in PR_FAST_JOBS for name, enabled in selected.items()}
    return selected


def windows_preview_jobs(outputs, event):
    """Smoke runs wherever its Windows inputs changed; installers are release-only.

    The owner-PC native stub runs on main/release, dispatch and ci:windows-native
    PRs; other PRs build the hosted shards' harness on a GitHub-hosted runner.
    """
    windows = outputs['windows'] == 'true'
    native = windows and (event != 'pull_request' or outputs.get('label') == 'true')
    installer = outputs['package'] == 'true' and outputs.get('tier') == 'integration'
    # Installer verification consumes the stub's harness, so it selects its producer.
    return {'build': installer, 'stub': native or installer, 'hosted-build': windows and not native,
            'release': installer and native, 'installer': installer, 'hosted': windows}
