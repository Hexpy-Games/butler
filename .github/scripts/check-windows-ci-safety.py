#!/usr/bin/env python3
"""Check shared Windows runner safety and Windows E2E command coverage."""
import importlib.util
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location('windows_safety', Path(__file__).with_name('windows-ci-safety.py'))
windows_safety = importlib.util.module_from_spec(spec)
spec.loader.exec_module(windows_safety)


def check_windows_test_logs_bypass_console_pipeline_and_keep_failure_summary():
    repository = ROOT
    workflow = (repository / '.github/workflows/windows-preview-smoke.yml').read_text()
    logged_sources = [workflow]
    assert 'Tee-Object' not in workflow
    assert 'BUTLER_DEBUG_COMMAND_TIMINGS: "1"' in workflow
    assert "matrix.shard == 'basics' && '1'" in workflow
    logged_steps = {
        'Compile existing Windows E2E harness', 'Existing stub chat E2E',
        'Compile existing Windows E2E harness on a hosted runner',
        'Stub chat and durable config under a long data path',
        'Read-only real-profile Downloads command',
        'Native service recovery, full shutdown queue and memory reset',
    }
    steps = re.split(r'(?m)^      - name: ', workflow)[1:]
    for name in logged_steps:
        step = next(step for step in steps if step.splitlines()[0] == name)
        assert_raw_log_command(step, 'exit $testCode')
    matrix = next(step for step in steps if step.startswith('Native Windows command regression matrix\n'))
    assert "if: ${{ !cancelled() && steps.build.outcome == 'success' && steps.harness.outcome == 'success' }}\n" in matrix  # Every selected stub keeps its native proof.
    assert 'run: ../../../deploy/windows-command-matrix.ps1' in matrix
    source = (repository / 'deploy/windows-command-matrix.ps1').read_text()
    assert "$env:BUTLER_E2E_PERF = '1'" in source  # Self-hosted Windows runner matrix enforces the budgets.
    hosted = (repository / 'deploy/windows-e2e-artifacts.ps1').read_text()
    assert "BUTLER_E2E_PERF = '1'" not in hosted  # Hosted run records timings only.
    assert "$env:BUTLER_E2E_PERF = '0'" in hosted
    logged_sources.append(source)
    assert 'Tee-Object' not in source
    assert_raw_log_command(source, 'exit $testCode')
    for filename, action in [('windows-e2e-artifacts.ps1', '$failing = '),
                             ('windows-basic-capabilities.ps1', 'throw ')]:
        source = (repository / 'deploy' / filename).read_text()
        logged_sources.append(source)
        assert 'Tee-Object' not in source
        assert_raw_log_command(source, action)
    assert sum(source.count('cmd /d ') for source in logged_sources) == 10
    release = (repository / '.github/workflows/release.yml').read_text()
    assert 'path: ${{ runner.temp }}/windows-basic-capabilities.log' in release
    wrapper = (repository / 'deploy/windows-test-log.ps1').read_text()
    assert 'summarize-test-log.py' in wrapper
    assert '$summaryCode = $LASTEXITCODE' in wrapper


def assert_raw_log_command(source, failure_action):
    assert '*>' not in source
    commands = re.findall(r'(?m)^\s*cmd /d [^\n]+', source)
    for command in commands:
        assert re.search(r'cmd /d /c "(?!`"`")[^\n]+ > `"[^\n]+`" 2>&1"$', command)
    assert re.search(r'cmd /d /c "[^\n]+ > `"[^\n]+`" 2>&1"'
                     r'\n\s*\$testCode = \$LASTEXITCODE\n', source)
    assert re.search(r'if \(\$testCode -ne 0\) \{\s*'
                     r'& "[^"\n]+windows-test-log.ps1" -Log [^\n]+\n\s*'
                     + re.escape(failure_action), source)


def check_self_hosted_jobs_reject_github_cli_requirement():
    workflow = (ROOT / '.github' / 'workflows/windows-preview-smoke.yml').read_text()
    assert workflow.count('uses: ./.github/actions/publish-windows-target\n        continue-on-error: true') == 1
    preview = (ROOT / '.github' / 'actions/windows-preview-build/action.yml').read_text()
    assert 'uses: ./.github/actions/publish-windows-target\n      continue-on-error: true' in preview
    setup = (ROOT / '.github' / 'actions/windows-runner-setup/action.yml').read_text()
    for entry in ['GIT_CONFIG_COUNT=1', 'GIT_CONFIG_KEY_0=safe.directory', 'GIT_CONFIG_VALUE_0=$workspace']:
        assert entry in setup
    assert "$env:GITHUB_WORKSPACE.Replace('\\', '/')" in setup
    publisher = (ROOT / '.github' / 'actions/publish-cargo-target/action.yml').read_text()
    assert '::warning::Cargo snapshot publish failed' in publisher


def check_volume_short_name_setup_runs_only_on_hosted_windows_jobs():
    repository = ROOT
    hosting = {}
    for workflow in sorted((repository / '.github/workflows').glob('*.y*ml')):
        jobs = workflow.read_text().split('\njobs:\n', 1)[-1]
        for block in re.split(r'(?m)^(?=  [\w-]+:\s*$)', jobs):
            if 'fsutil' in block.lower():
                # The workspace default directory does not exist before checkout.
                step = block.split('- name: Enable short names on the hosted temp volume\n', 1)[1]
                assert 'working-directory: ${{ runner.temp }}\n' in step.split('      - ', 1)[0]
                runner = re.search(r'(?m)^    runs-on:[ \t]*(.+)$', block)
                hosting[f"{workflow.name}/{block.split(':', 1)[0].strip()}"] = runner and runner[1]
    assert hosting == {'windows-preview-smoke.yml/release': 'windows-latest',
                       'windows-preview-smoke.yml/hosted': 'windows-latest'}
    for script in sorted((repository / 'deploy').rglob('*.ps1')):
        assert 'fsutil' not in script.read_text().lower(), script


def check_self_hosted_jobs_and_reachable_actions_have_no_shared_machine_hazards():
    jobs, findings = windows_safety.audit(ROOT)
    assert len(jobs) >= 6, jobs
    assert findings == [], '\n'.join(findings)
    print(f'Windows concurrency audit: {len(jobs)} self-hosted jobs, no hazards')


def check_shared_rust_setup_initializes_msvc_before_sdk_and_snapshot_selection():
    setup = (ROOT / '.github/actions/rust-agent-setup/action.yml').read_text()
    initialization = setup.index('uses: ilammy/msvc-dev-cmd@v1')
    step = setup[initialization:setup.index('    - uses:', initialization)]
    assert "if: runner.os == 'Windows'" in step
    assert 'arch: x64' in step
    assert initialization < setup.index('name: Prepare pinned protoc')
    assert initialization < setup.index('name: Fingerprint static ONNX Runtime')
    assert initialization < setup.index('cargo-artifact-cache.py')


def check_self_hosted_native_publisher_uses_powershell_not_runner_bash_alias():
    source = (ROOT / '.github/workflows/native-deps.yml').read_text()
    runner_job = source.split('  windows-self-hosted:', 1)[1]
    assert 'setup-python' not in runner_job
    assert 'rustup-init' not in runner_job
    assert 'toolchain install' not in runner_job
    assert "sys.version_info[:2] != (3, 12)" in runner_job
    assert "RUSTUP_AUTO_INSTALL: '0'" in runner_job
    assert 'no installation attempted' in runner_job
    assert 'Verify existing runner toolchain' in runner_job
    assert runner_job.index('uses: ./.github/actions/windows-runner-discovery') < runner_job.index('name: Verify existing runner toolchain')
    owner = source.split('name: Build and publish runner-toolset SDK', 1)[1]
    assert 'native-deps $env:NATIVE_TARGET' in owner
    assert 'if ($LASTEXITCODE -ne 0)' in owner
    hosted = source.split('name: Build once and publish verified SDK', 1)[1].split(
        'name: Build and publish runner-toolset SDK', 1)[0]
    assert 'shell: bash' in hosted


def check_self_hosted_portable_oras_is_reachable_without_persistent_host_changes():
    repository = ROOT
    publisher = (repository / '.github/workflows/native-deps.yml').read_text().split(
        '  windows-self-hosted:', 1)[1]
    consumer = (repository / '.github/actions/windows-runner-setup/action.yml').read_text()
    for source, operation in [(publisher, 'name: Build and publish runner-toolset SDK'),
                              (consumer, 'name: Verify or prepare pinned static ORT')]:
        assert "'oras'" not in source
        assert source.index('uses: ./.github/actions/setup-oras') < source.index(operation)
    assert consumer.index('prepare-windows-zstd.py') < consumer.index(
        'name: Verify or prepare pinned static ORT')


def check_installed_selection_uses_target_feature_requirement():
    script = (ROOT / 'deploy/windows-e2e-artifacts.ps1').read_text()
    assert '[switch]$WithoutE2eFixtures' in script
    assert "if ($WithoutE2eFixtures) { @('--skip', '::requires_e2e_fixtures::') } else { @() }" in script
    assert '"$Module`::" @selection --list' in script
    assert '$selection --test-threads=$threads' in script
    basic = (ROOT / 'deploy/windows-basic-capabilities.ps1').read_text()
    assert '[switch]$WithoutE2eFixtures' in basic
    assert "if ($WithoutE2eFixtures) { '--skip ::requires_e2e_fixtures::' } else { '' }" in basic
    release = (ROOT / '.github/workflows/release.yml').read_text()
    assert 'windows-basic-capabilities.ps1 -Agent $agent -WithoutE2eFixtures' in release


def check_native_command_proofs_keep_machine_and_binary_coverage():
    repository = ROOT
    workflow = (repository / '.github/workflows/windows-preview-smoke.yml').read_text()
    triggers = workflow.split('permissions:', 1)[0]
    assert '  pull_request:\n    types: [opened, synchronize, reopened]\n' in triggers
    assert '  workflow_dispatch:' in triggers
    assert "branches: [main, 'release/**']" in triggers
    assert 'main' in triggers.split('push:', 1)[1].split('workflow_dispatch:', 1)[0]
    release = workflow.split('  release:\n', 1)[1].split('  hosted:\n', 1)[0]
    matrix = release.split('      - name: Installed release native command regression matrix\n', 1)[1]
    matrix = matrix.split('      - name:', 1)[0]
    assert 'run: ../../../deploy/windows-installed-e2e.ps1 -Tests windows_commands' in matrix
    script = (repository / 'deploy/windows-installed-e2e.ps1').read_text()
    assert "Join-Path $env:BUTLER_E2E_INSTALLED_ROOT 'butler-agent.exe'" in script
    assert '-Mode Run -Tests $Tests -WithoutE2eFixtures' in script
    assert 'if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }' in script
    installed = "@('windows_startup_xml','installed_preview','windows_commands','projection_settlement')"
    assert '$expected = ' + installed in release
    gate = (repository / '.github/actions/windows-preview-gate/action.yml').read_text()
    assert 'release = ' + installed in gate
    assert "'cli_remote','windows_commands','project_workspace'" in gate
    parts = (ROOT / '.github/scripts/ci_parts.py').read_text()
    assert "dict(shard='basics', tests='windows_commands,local_zone')" in parts


def main():
    check_windows_test_logs_bypass_console_pipeline_and_keep_failure_summary()
    check_self_hosted_jobs_reject_github_cli_requirement()
    check_volume_short_name_setup_runs_only_on_hosted_windows_jobs()
    check_self_hosted_jobs_and_reachable_actions_have_no_shared_machine_hazards()
    check_shared_rust_setup_initializes_msvc_before_sdk_and_snapshot_selection()
    check_self_hosted_native_publisher_uses_powershell_not_runner_bash_alias()
    check_self_hosted_portable_oras_is_reachable_without_persistent_host_changes()
    check_installed_selection_uses_target_feature_requirement()
    check_native_command_proofs_keep_machine_and_binary_coverage()


if __name__ == '__main__':
    main()
