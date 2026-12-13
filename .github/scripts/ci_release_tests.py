"""Release candidates select by changes since the previous release tag, exercised by test-ci-changes.py."""
import importlib.util
import json
import os
from pathlib import Path
import re
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parent
SPEC = importlib.util.spec_from_file_location('release_changes', ROOT / 'ci-changes.py')
changes = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(changes)


def candidate_jobs(paths, required=None):
    required = set().union(*(changes.categories(p, 'push') for p in paths)) if required is None else required
    _, selected = changes.plan('rust-quality.yml', 'push', paths, required, False, False, 'integration')
    return {name for name, enabled in selected.items() if enabled}, selected


class ReleaseSelection(unittest.TestCase):
    # test-category: pure-logic
    def test_release_base_is_the_previous_merged_release_tag(self):
        original = Path.cwd()
        with tempfile.TemporaryDirectory(dir=os.environ.get('TMPDIR')) as temporary:
            try:
                os.chdir(temporary)
                def git(*args):
                    return changes.command('git', *args)
                git('init', '-q', '-b', 'main')
                git('config', 'user.email', 'ci@example.invalid')
                git('config', 'user.name', 'CI test')
                git('commit', '-q', '--allow-empty', '-m', 'preview')
                git('tag', 'v0.1.0-preview.9')
                git('switch', '-qc', 'side')
                git('commit', '-q', '--allow-empty', '-m', 'unmerged')
                git('tag', 'v0.1.1-preview.1')
                git('switch', '-q', 'main')
                git('commit', '-q', '--allow-empty', '-m', 'stable')
                git('tag', 'v0.1.0')
                self.assertEqual(changes.release_base('0.1.1'), 'v0.1.0')
                self.assertEqual(changes.release_base('0.1.0'), 'v0.1.0-preview.9')
                with self.assertRaises(ValueError):
                    changes.release_base('0.1.0-preview.9')
            finally:
                os.chdir(original)

    # test-category: pure-logic
    def test_candidate_selects_only_jobs_its_paths_reach(self):
        names = set(candidate_jobs([])[1])
        perf = {name for name in names if 'perf' in name}
        ui_off = perf | {'linux-arm64-tests', 'macos-native', 'macos-package', 'macos-updates',
                         'install-x64', 'install-arm64', 'install-macos', 'install-merge', 'linux-canon-online'}
        rust = 'packages/butler-agent/rust/crates/butler-core/src/lib.rs'
        canon = 'packages/butler-agent/rust/crates/butler-canon/src/store/online.rs'
        for paths, on, off in [
            (['README.md'], {'lint'}, names - {'lint'}),
            (['packages/butler-app/client/ui/src/x.tsx'], {'ui', 'ds'}, ui_off),
            ([rust], {'linux-perf', 'macos-perf', 'linux-arm64-perf', 'linux-arm64-tests', 'macos-native'}, {'linux-canon-online'}),
            ([canon], {'linux-canon-online'}, set()),
        ]:
            with self.subTest(paths=paths):
                enabled, _ = candidate_jobs(paths)
                self.assertLessEqual(on, enabled)
                self.assertFalse(enabled & off, enabled & off)
        # The macOS UI host checks follow the same inputs as smoke.
        for path, macos in [('packages/butler-app/client/ui/src/x.tsx', False), ('packages/butler-app/main/x.ts', True)]:
            with self.subTest(path=path), tempfile.TemporaryDirectory() as directory:
                env = dict(GITHUB_EVENT_NAME='push', GITHUB_REF='refs/heads/release/0.1.7', GITHUB_REPOSITORY='owner/repo',
                           GITHUB_RUN_ID='2', GITHUB_OUTPUT=directory + '/output', GITHUB_STEP_SUMMARY=directory + '/summary')
                with patch.dict(os.environ, env), patch.object(changes, 'command', return_value='head'), \
                     patch.object(changes, 'release_base', return_value='v0.1.6'), \
                     patch.object(changes, 'changed', return_value=[path]), \
                     patch.object(changes, 'previous', return_value=iter([])), \
                     patch.object(changes, 'hashes', return_value=dict.fromkeys(changes.GROUPS, 'hash')):
                    changes.select({}, 'rust-quality.yml')
                output = dict(line.split('=', 1) for line in Path(env['GITHUB_OUTPUT']).read_text().splitlines())
                self.assertEqual(json.loads(output['parts'])['ui']['macos'], macos)
        # A ui receipt without the macOS part never proves a run that needs it.
        with patch.object(changes, 'command', return_value='tree'):
            digests = [changes.candidate_inputs('rust-quality.yml', dict.fromkeys(changes.GROUPS, 'hash'), '0.1.7',
                                                {'ui': True}, ui_mac)['ui'] for ui_mac in (False, True)]
        self.assertNotEqual(*digests)

    # test-category: pure-logic
    def test_every_tracked_path_has_a_ci_mapping(self):
        for path in changes.command('git', '-C', str(ROOT.parents[1]), 'ls-files').splitlines():
            with self.subTest(path=path):
                changes.categories(path)
        with self.assertRaises(changes.UnmappedPath):
            changes.categories('newdir/x.bin')
        # A deleted unmapped path has no consumer left and is dropped; an existing one still fails.
        gone = '.github/workflows/gone.yml'
        with patch.dict(os.environ, GITHUB_STEP_SUMMARY=os.devnull):
            self.assertEqual(changes.mapped([gone, 'README.md'], 'push'), (set(), ['README.md']))
            with patch.object(changes.os.path, 'lexists', return_value=True), self.assertRaises(SystemExit):
                changes.mapped([gone], 'push')

    # test-category: pure-logic
    def test_candidate_selection_includes_every_selected_jobs_producers(self):
        source = (ROOT.parent / 'workflows/rust-quality.yml').read_text()
        needs = {}
        for block in re.split(r'(?=^  [a-z][a-z0-9-]*:\n)', source, flags=re.M):
            found = re.search(r'^    needs: (.+)$', block, re.M)
            if found:
                needs[block.split(':', 1)[0].strip()] = set(re.findall(r'[a-z][a-z0-9-]*', found[1])) - {'changes'}
        for group in changes.GROUPS:
            enabled, _ = candidate_jobs([], {group})
            for name in enabled:
                with self.subTest(group=group, job=name):
                    self.assertLessEqual(needs.get(name, set()), enabled)
