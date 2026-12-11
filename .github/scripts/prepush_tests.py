"""Derived CI parity and local-entrypoint checks, loaded by integration-proof tests."""
import contextlib
import importlib.util
import io
import os
from pathlib import Path
import re
import shlex
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import prepush_cross

ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location('prepush', ROOT / '.github/scripts/prepush.py')
prepush = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(prepush)
PREMERGE_SPEC = importlib.util.spec_from_file_location('premerge', ROOT / '.github/scripts/premerge.py')
premerge = importlib.util.module_from_spec(PREMERGE_SPEC)
PREMERGE_SPEC.loader.exec_module(premerge)


def ci_commands(path):
    # Independent extraction: compare every literal invocation, in order.
    return [shlex.split('cargo clippy ' + args) for args in re.findall(
        r'^\s*(?:run: )?(?:python3 .*isolated.py" )?cargo clippy (.+)$',
        (ROOT / path).read_text(), re.M)]


def isolate_git(test):
    """Keep fixture Git calls in their temp repos, whatever Git state the caller exports."""
    # Hooks and `rebase --exec` in a linked worktree export GIT_DIR; fixture `git init`
    # and `git config` would then write the caller's .git/config, shared by all worktrees.
    env = {key: value for key, value in os.environ.items() if not key.startswith(('GIT_', 'BUTLER_PREMERGE_'))}
    identity = {'GIT_AUTHOR_NAME': 'Test', 'GIT_AUTHOR_EMAIL': 'test@example.invalid',
                'GIT_COMMITTER_NAME': 'Test', 'GIT_COMMITTER_EMAIL': 'test@example.invalid'}
    env.update(identity, GIT_CONFIG_NOSYSTEM='1', GIT_CONFIG_GLOBAL=os.devnull)
    patcher = patch.dict(os.environ, env, clear=True)
    patcher.start()
    test.addCleanup(patcher.stop)


class PrepushChecks(unittest.TestCase):
    def setUp(self):
        isolate_git(self)

    # test-category: format-pin
    def test_clippy_targets_and_flags_are_derived_from_ci(self):
        quality = (ROOT / '.github/workflows/rust-quality.yml').read_text()
        arm_job = quality.split('\n  linux-arm64-archive:', 1)[1].split('\n  linux-arm64-perf', 1)[0]
        self.assertIn('runner: ubuntu-24.04-arm', arm_job)
        self.assertIn('clippy: true', arm_job)
        self.assertIn('uses: ./.github/workflows/rust-archive.yml', arm_job)
        windows = (ROOT / '.github/workflows/windows-preview-smoke.yml').read_text()
        self.assertIn('run: ../../../deploy/windows-preview-quality.ps1', windows)
        host = 'x86_64-unknown-linux-gnu'
        expected = []
        sources = [(host, '.github/workflows/rust-clippy.yml'),
                   ('aarch64-unknown-linux-gnu', '.github/workflows/rust-archive.yml'),
                   ('x86_64-pc-windows-msvc', 'deploy/windows-preview-quality.ps1')]
        for target, source in sources:
            commands = ci_commands(source)
            self.assertTrue(commands, source)
            for command in commands:
                if target != host and '--target' not in command:
                    command[2:2] = ['--target', target]
                if target != host:
                    self.assertEqual(command[command.index('--target') + 1], target)
                expected.append((target, command))
        self.assertEqual(prepush.clippy_commands(host), expected)
        entry = (ROOT / 'scripts/prepush').read_text()
        self.assertIn('isolated.py python3 .github/scripts/prepush.py', entry)

    # test-category: pure-logic
    def test_rust_toolchain_discovery_uses_pinned_workspace(self):
        with patch.object(prepush.subprocess, 'check_output', return_value='installed\n') as call:
            for command in [('rustc', '-vV'), ('rustup', 'target', 'list', '--installed')]:
                self.assertEqual(prepush.output(*command), 'installed')
                self.assertEqual(call.call_args.kwargs['cwd'], prepush.RUST)
            prepush.output('git', 'rev-parse', 'HEAD')
            self.assertEqual(call.call_args.kwargs['cwd'], prepush.ROOT)

    # test-category: pure-logic
    def test_path_selection_and_deleted_inputs(self):
        docs = prepush.selection(['AGENTS.md'])
        self.assertTrue(docs['docs'])
        self.assertFalse(docs['rust'])
        self.assertFalse(docs['licenses'])
        rust = prepush.selection(['packages/butler-agent/rust/crates/deleted/src/lib.rs'])
        self.assertTrue(rust['rust'])
        self.assertFalse(rust['licenses'])
        self.assertTrue(prepush.selection(['packages/butler-agent/rust/Cargo.lock'])['licenses'])
        self.assertFalse(prepush.selection(['clock.rs'])['licenses'])
        self.assertTrue(prepush.selection(['.github/workflows/rust-clippy.yml'])['workflows'])

    # test-category: pure-logic
    def test_changed_paths_include_commits_staged_unstaged_untracked_and_deletions(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            def git(*args):
                return subprocess.check_output(['git', *args], cwd=root, text=True)
            git('init', '-q', '-b', 'ci/checks')
            for name in ('deleted', 'unstaged', 'staged'):
                (root / name).write_text('base\n')
            git('add', '.')
            git('-c', 'core.hooksPath=/dev/null', 'commit', '-qm', 'base')
            git('update-ref', 'refs/remotes/origin/main', 'HEAD')
            (root / 'committed').write_text('committed\n')
            git('add', '.')
            git('-c', 'core.hooksPath=/dev/null', 'commit', '-qm', 'change')
            (root / 'deleted').unlink()
            (root / 'staged').write_text('new\n')
            git('add', '.')
            (root / 'unstaged').write_text('new\n')
            (root / 'untracked space').write_text('new\n')
            with patch.object(prepush, 'ROOT', root):
                _, paths = prepush.changed_paths()
            self.assertEqual(paths, ['committed', 'deleted', 'staged', 'unstaged', 'untracked space'])

    # test-category: security
    def test_each_check_has_fresh_home_and_data_and_preserves_cache(self):
        command = ['python3', '-c',
                   'import os; from pathlib import Path; '
                   'assert os.environ["HOME"] != os.environ["BUTLER_DATA"]; '
                   'assert not (Path.home()/"marker").exists(); '
                   '(Path.home()/"marker").touch(); '
                   'assert os.environ.get("CARGO_HOME"); assert os.environ.get("RUSTUP_HOME")']
        self.assertTrue(prepush.run('isolation 1', command))
        self.assertTrue(prepush.run('isolation 2', command))

    # test-category: pure-logic
    def test_cross_targets_skip_missing_prerequisites_but_host_runs(self):
        calls = []
        host = 'aarch64-apple-darwin'
        with patch.object(prepush, 'output', side_effect=['host: ' + host, host]), \
                patch.object(prepush, 'prerequisites', return_value=['C compiler missing']), \
                patch.object(prepush, 'run', side_effect=lambda *a: calls.append(a) or True), \
                contextlib.redirect_stderr(io.StringIO()) as errors, \
                contextlib.redirect_stdout(io.StringIO()) as summary:
            self.assertTrue(prepush.rust_checks())
        self.assertEqual(len(errors.getvalue().splitlines()), 2)
        self.assertIn('WARNING: SKIP ' + prepush.ARM + ': C compiler missing', errors.getvalue())
        self.assertIn('cargo-zigbuild/zig', errors.getvalue())
        self.assertIn('xwin', errors.getvalue())
        self.assertIn('ran 0, skipped 2 (CI still checks them)', summary.getvalue())
        self.assertTrue(all(c[0] in ('fmt', 'source-check', 'runtime-crates', 'clippy ' + host) for c in calls))

    # test-category: pure-logic
    def test_ready_cross_targets_run_and_lint_or_build_failure_fails(self):
        host = 'aarch64-apple-darwin'
        for passed in (True, False):
            with self.subTest(passed=passed), \
                    patch.object(prepush, 'output', side_effect=['host: ' + host, host]), \
                    patch.object(prepush, 'prerequisites', return_value=[]), \
                    patch.object(prepush, 'run', side_effect=lambda label, *a:
                                 passed if label == 'clippy ' + prepush.ARM else True) as run, \
                    contextlib.redirect_stdout(io.StringIO()) as summary:
                self.assertEqual(prepush.rust_checks(), passed)
                self.assertIn('ran 2, skipped 0', summary.getvalue())
                self.assertIn('clippy ' + prepush.ARM, [c.args[0] for c in run.call_args_list])

    # test-category: pure-logic
    def test_cross_probe_checks_std_compiler_linker_and_headers(self):
        target = prepush.ARM
        with patch.dict(os.environ, {}, clear=True), \
                patch.object(prepush_cross.shutil, 'which', return_value=None):
            missing = prepush_cross.prerequisites(target, set(), ROOT)
            self.assertIn('rustup target add ' + target, missing[0])
            self.assertIn('C compiler unavailable', missing[1])
        env = {'CC_' + target.replace('-', '_'): 'clang',
               'CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER': 'missing-ld'}
        with patch.dict(os.environ, env, clear=True), \
                patch.object(prepush_cross.shutil, 'which', side_effect=lambda c: c != 'missing-ld'):
            self.assertEqual(prepush_cross.probe_c_toolchain(target, ROOT),
                             'linker unavailable: missing-ld')
        for code in (0, 1):
            with patch.dict(os.environ, {'CC_' + target: 'clang'}, clear=True), \
                    patch.object(prepush_cross.shutil, 'which', return_value='clang'), \
                    patch.object(prepush_cross.subprocess, 'run', return_value=
                                 subprocess.CompletedProcess([], code, '', 'fatal: stdlib.h missing')) as run:
                reason = prepush_cross.probe_c_toolchain(target, ROOT)
                self.assertEqual(bool(reason), bool(code))
                if code:
                    self.assertIn('stdlib.h missing', reason)
                self.assertIn('--target=' + target, run.call_args.args[0])

    # test-category: pure-logic
    def test_cross_compiler_env_precedence_and_linker_driver(self):
        target = prepush.ARM
        env = {'CC': 'cc', 'TARGET_CC': 'target-cc',
               'CC_' + target.replace('-', '_'): 'underscore-cc',
               'CC_' + target: 'clang', 'CFLAGS': '-O1', 'TARGET_CFLAGS': '-O2',
               'CFLAGS_' + target.replace('-', '_'): '-O3'}
        with patch.dict(os.environ, env, clear=True):
            self.assertEqual(prepush_cross.compiler_command(target),
                             ['clang', '--target=' + target, '-O1', '-O2', '-O3'])
        with patch.dict(os.environ, {
                'CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER': '/cross/bin/aarch64-linux-gnu-gcc'
                }, clear=True):
            self.assertEqual(prepush_cross.compiler_command(target), ['/cross/bin/aarch64-linux-gnu-gcc'])

    # test-category: pure-logic
    def test_clippy_lint_and_non_lint_exit_codes_both_fail(self):
        for code in (1, 101):
            with self.subTest(code=code), \
                    patch.object(prepush.subprocess, 'call', return_value=code), \
                    contextlib.redirect_stderr(io.StringIO()) as errors, \
                    contextlib.redirect_stdout(io.StringIO()):
                self.assertFalse(prepush.run('clippy', ['cargo', 'clippy']))
                self.assertIn(f'exit {code}; diagnostics above', errors.getvalue())

    # test-category: pure-logic
    def test_missing_tools_skip_but_real_check_failure_propagates(self):
        with patch.object(prepush, 'changed_paths', return_value=('HEAD', ['.github/workflows/rust-clippy.yml'])), \
                patch.object(prepush, 'output', return_value='ci/checks'), \
                patch.object(prepush, 'run', return_value=True), \
                patch.object(prepush.shutil, 'which', return_value=None), \
                contextlib.redirect_stdout(io.StringIO()), \
                contextlib.redirect_stderr(io.StringIO()) as errors:
            self.assertEqual(prepush.main([]), 0)
            self.assertIn('tool missing: actionlint', errors.getvalue())
            self.assertTrue(prepush.powershell_check(['deploy/test.ps1']))
            self.assertIn('tool missing: pwsh', errors.getvalue())
        with patch.object(prepush, 'changed_paths', return_value=('HEAD', [])), \
                patch.object(prepush, 'output', return_value='ci/checks'), \
                patch.object(prepush, 'run', return_value=False), \
                contextlib.redirect_stdout(io.StringIO()), \
                contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(prepush.main([]), 1)

    # test-category: pure-logic
    def test_ci_script_tests_run_only_on_the_lint_runner_os_family(self):
        for windows in (False, True):
            with self.subTest(windows=windows), \
                    patch.object(prepush, 'HOST_IS_WINDOWS', windows), \
                    patch.object(prepush, 'changed_paths', return_value=('HEAD', ['.github/scripts/ci_policy.py'])), \
                    patch.object(prepush, 'output', return_value='ci/checks'), \
                    patch.object(prepush, 'run', return_value=True) as run, \
                    contextlib.redirect_stderr(io.StringIO()) as errors, \
                    contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(prepush.main([]), 0)
                labels = [call.args[0] for call in run.call_args_list]
                self.assertEqual(any(l.startswith('CI-script ') for l in labels), not windows)
                self.assertEqual('SKIP CI-script tests: the lint job runs on ubuntu-latest' in errors.getvalue(),
                                 windows)

    # test-category: format-pin
    def test_hook_is_executable_and_cannot_silently_skip_checks(self):
        hook = ROOT / '.githooks/pre-push'
        self.assertTrue(os.access(hook, os.X_OK))
        self.assertTrue(os.access(ROOT / 'scripts/premerge', os.X_OK))
        self.assertEqual(hook.read_text().splitlines()[-1], 'exec "$root/scripts/premerge" --hook "$@"')
        self.assertNotRegex(hook.read_text(), r'\|\| true|SKIP|NO_VERIFY')
        tests = prepush.python_tests(['scripts/premerge', '.github/scripts/prepush.py'])
        self.assertTrue(any(c[1] == '.github/scripts/test-integration-proof.py' for c in tests))

    # test-category: pure-logic
    def test_missing_rust_and_node_tools_warn_once_without_running(self):
        for tool in ('cargo', 'rustc', 'node'):
            with self.subTest(tool=tool), \
                    patch.object(prepush, 'MISSING_TOOLS', set()), \
                    patch.object(prepush.shutil, 'which', side_effect=lambda name:
                                 None if name == tool else '/tools/' + name), \
                    patch.object(prepush.subprocess, 'call') as call, \
                    contextlib.redirect_stderr(io.StringIO()) as errors:
                for _ in range(2):
                    if tool == 'node':
                        self.assertTrue(prepush.run('notices', ['node', 'generate.mjs']))
                    else:
                        self.assertTrue(prepush.rust_checks())
                call.assert_not_called()
                self.assertEqual(errors.getvalue().splitlines(),
                                 [f'prepush: WARNING: tool missing: {tool} — skipped, CI checks it'])

    # test-category: format-pin
    def test_ci_script_commands_match_lint_job_with_identical_arguments(self):
        source = (ROOT / '.github/workflows/rust-quality.yml').read_text()
        job = source.split('\n  lint:\n', 1)[1].split('\n  gate:\n', 1)[0]
        expected = [shlex.split(line.strip().removeprefix('run: ').split(
            'python3 .github/scripts/isolated.py ', 1)[1])
            for line in job.splitlines() if 'python3 .github/scripts/test-' in line]
        self.assertTrue(expected)
        self.assertEqual(prepush.python_tests(['.github/scripts/cargo-target-release.py']), expected)
        with patch.object(prepush.shutil, 'which', return_value='/tools/oras'), \
                contextlib.redirect_stderr(io.StringIO()) as errors:
            local = [prepush.local_ci_command(command) for command in expected]
        ci_input = [command for command in expected if '--active-workflows' in command]
        self.assertEqual(len(ci_input), 1)
        offline = ci_input[0][:2]
        self.assertEqual({tuple(c) for c in local} - {tuple(offline)},
                         {tuple(c) for c in expected} - {tuple(c) for c in ci_input})
        self.assertIn(offline, local)  # The offline proof and hook tests remain covered.
        self.assertEqual(len(errors.getvalue().splitlines()), 1)
        self.assertIn('workflow-state file', errors.getvalue())
        invariants = next(c for c in local if c[1].endswith('test-ci-invariants.py'))
        self.assertEqual(invariants[2:], ['--windows-safety'])
        self.assertEqual(prepush.python_tests(['unrelated.py']), [])

    # test-category: pure-logic
    def test_missing_oras_skips_only_its_cases_and_preserves_failures(self):
        for passed in (True, False):
            class Cases(unittest.TestCase):
                # test-category: pure-logic
                def test_oci(self):
                    raise AssertionError('must skip missing input')

                # test-category: pure-logic
                def test_offline(self):
                    self.assertTrue(passed)
            with patch.object(prepush.runpy, 'run_path', return_value={'Cases': Cases}) as load, \
                    contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(prepush.ci_unittest('test.py', ['Cases.test_oci']), int(not passed))
                load.assert_called_once_with(str(Path('test.py').resolve()))
        for script, cases in prepush.ORAS_TESTS.items():
            command = ['python3', '.github/scripts/' + script]
            with patch.object(prepush.shutil, 'which', return_value=None), \
                    contextlib.redirect_stderr(io.StringIO()) as errors:
                local = prepush.local_ci_command(command)
            self.assertEqual(local[2:], ['--ci-unittest', command[1], *cases])
            self.assertEqual(len(errors.getvalue().splitlines()), 1)
            self.assertIn('missing oras', errors.getvalue())
            # Pin actual existing test IDs so a renamed OCI test fails visibly.
            namespace = prepush.runpy.run_path(str(ROOT / command[1]))
            for name in cases:
                case, method = name.split('.')
                self.assertTrue(callable(getattr(namespace[case], method)))
            with patch.object(prepush.shutil, 'which', return_value='/tools/oras'):
                self.assertEqual(prepush.local_ci_command(command), command)


class PremergeChecks(unittest.TestCase):
    def setUp(self):
        isolate_git(self)

    # test-category: pure-logic
    def test_selected_jobs_follow_pr_ci_classification(self):
        cases = [
            (['packages/butler-agent/rust/crates/butler-core/src/lib.rs'], ['linux-archive']),
            (['packages/butler-app/client/ui/src/app.tsx'], ['ui', 'ds']),
            (['packages/butler-mobile/src/App.tsx'], ['mobile']),
            (['CONTRIBUTING.md'], []),
            ([], []),
        ]
        for paths, expected in cases:
            with self.subTest(paths=paths):
                self.assertEqual(premerge.selected_jobs(paths, windows=False), expected)

    # test-category: pure-logic
    def test_windows_host_runs_only_jobs_ci_runs_on_windows(self):
        paths = ['packages/butler-agent/rust/crates/butler-core/src/lib.rs', '.github/workflows/rust-quality.yml']
        with contextlib.redirect_stdout(io.StringIO()) as out:
            self.assertEqual(premerge.selected_jobs(paths, windows=True), ['windows-smoke'])
        self.assertIn('premerge: skip linux-archive (CI runs it on linux only)', out.getvalue())
        self.assertIn('premerge: skip ci-invariants (CI runs it on linux only)', out.getvalue())

    # test-category: pure-logic
    def test_missing_tools_are_listed_before_any_check(self):
        with patch.dict(premerge.os.environ, {'BUTLER_E2E_EMBEDDING_ASSETS': ''}):
            paths = ['.github/workflows/rust-quality.yml']
            which = lambda tool: None if tool in ('cargo-nextest', 'actionlint', 'shellcheck') else '/tools/' + tool
            with patch.object(premerge.shutil, 'which', which):
                self.assertEqual(premerge.missing_tools(paths, ['shellcheck', 'linux-archive']),
                                 ['actionlint', 'cargo-nextest', 'shellcheck'])

    # test-category: pure-logic
    def test_stub_e2e_needs_embedding_assets(self):
        paths = ['packages/butler-agent/rust/crates/butler-core/src/tool_protocol.rs']
        with tempfile.TemporaryDirectory() as assets, \
                patch.object(premerge.shutil, 'which', lambda tool: '/tools/' + tool):
            with patch.dict(premerge.os.environ, {'BUTLER_E2E_EMBEDDING_ASSETS': assets}):
                self.assertEqual(premerge.missing_tools(paths, ['linux-archive']), ['BUTLER_E2E_EMBEDDING_ASSETS'])
                for name in premerge.EMBEDDING_ASSETS:
                    (Path(assets) / name).parent.mkdir(parents=True, exist_ok=True)
                    (Path(assets) / name).write_text('x')
                self.assertEqual(premerge.missing_tools(paths, ['linux-archive']), [])

    # test-category: pure-logic
    def test_tool_call_path_adds_stub_e2e(self):
        self.assertTrue(premerge.tool_path(
            ['packages/butler-agent/rust/crates/butler-core/src/tool_protocol.rs']))
        self.assertFalse(premerge.tool_path(
            ['packages/butler-agent/rust/crates/butler-core/src/lib.rs']))
        command = premerge.e2e_command()
        self.assertIn('-E', command)
        self.assertIn('binary(/^e2e_/)', command[-1])
        self.assertIn('not test(idle_disk_writes_and_cpu_stay_bounded)', command[-1])
        self.assertIn('not test(/(^|::)perf_/)', command[-1])

    # test-category: format-pin
    def test_commands_match_ci_sources(self):
        anchors = {
            '.github/workflows/rust-archive.yml': [
                "-E 'not package(=butler-e2e)'",
                '--no-fail-fast --retries 2',
                'BUILD_VERSION_REF: v0.1.0-preview.99',
            ],
            '.github/workflows/windows-preview-smoke.yml': [
                'cargo test --locked --target x86_64-pc-windows-msvc -p butler-platform -p butler-core -p butler-models',
            ],
            '.github/workflows/bun-unit.yml': [
                'bun run test:unit:fast',
                'bun run test:ui',
            ],
            '.github/workflows/ds-site.yml': [
                'run build:ds-site',
                'run build:ds-site:ds',
                'tests/smoke/ds-site-leak-check.ts',
                'tests/smoke/font-assets-check.ts',
                'tests/smoke/ds-site-smoke.ts',
                'DS_SITE_BASE: /ds/',
            ],
            '.github/workflows/rust-quality.yml': [
                'test-ci-invariants.py --policy',
                'shellcheck deploy/macos/*.sh',
                'deploy/macos/policy-selftest.sh',
                'bun test src',
                'tokens.sh --check',
            ],
            '.github/actions/e2e-stub/action.yml': [
                'not test(idle_disk_writes_and_cpu_stay_bounded)',
                'not test(/(^|::)perf_/)',
                'BUTLER_PROMPT_MAIN_RECORD: "0"',
            ],
        }
        for file, items in anchors.items():
            text = (ROOT / file).read_text()
            for anchor in items:
                self.assertIn(anchor, text)

    # test-category: pure-logic
    def test_package_tests_cover_changed_packages_and_their_inputs(self):
        rust = 'packages/butler-agent/rust/crates/'
        dirs = {rust + 'butler-agent': 'butler-host', rust + 'butler-runtime': 'butler-runtime',
                rust + 'butler-e2e': 'butler-e2e'}
        paths = [rust + 'butler-agent/src/main.rs', rust + 'butler-e2e/tests/e2e_x.rs',
                 'packages/butler-app/client/electron/browser/page/text.mjs',
                 'packages/butler-app/client/ui/src/app.tsx']
        with patch.object(premerge, 'package_dirs', return_value=dirs):
            self.assertEqual(premerge.job_commands('linux-archive', paths), [(
                'package tests', premerge.RUST,
                premerge.NEXTEST + ['-p', 'butler-host', '-p', 'butler-runtime'] + premerge.PACKAGE_TEST_ARGS,
                premerge.PR_BUILD)])

    # test-category: pure-logic
    def test_workspace_root_cargo_change_runs_clippy_and_no_package_tests(self):
        paths = ['packages/butler-agent/rust/Cargo.toml', 'packages/butler-agent/rust/Cargo.lock']
        self.assertTrue(prepush.selection(paths)['rust'])
        self.assertIn('linux-archive', premerge.selected_jobs(paths, windows=False))
        dirs = {'packages/butler-agent/rust/crates/butler-core': 'butler-core'}
        with patch.object(premerge, 'package_dirs', return_value=dirs), \
                contextlib.redirect_stdout(io.StringIO()) as out:
            self.assertEqual(premerge.job_commands('linux-archive', paths), [])
        self.assertIn('premerge: no package tests', out.getvalue())

    # test-category: pure-logic
    def test_pass_is_reused_when_incoming_main_touches_no_selected_category(self):
        paths = ['packages/butler-agent/rust/crates/butler-core/src/lib.rs']
        record = {'branch': 'main', 'base': 'old', 'categories': ['rust']}
        incoming = ['packages/butler-app/client/ui/src/app.tsx', 'CONTRIBUTING.md']
        self.assertTrue(premerge.reusable(record, 'main', paths, incoming))

    # test-category: pure-logic
    def test_pass_is_not_reused_when_incoming_main_is_related(self):
        paths = ['packages/butler-agent/rust/crates/butler-core/src/lib.rs']
        record = {'branch': 'main', 'base': 'old', 'categories': ['rust']}
        for incoming in (['packages/butler-agent/rust/crates/butler-runtime/src/lib.rs'],
                         ['.github/scripts/premerge.py']):
            with self.subTest(incoming=incoming):
                self.assertFalse(premerge.reusable(record, 'main', paths, incoming))
