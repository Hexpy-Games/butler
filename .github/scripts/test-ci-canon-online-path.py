#!/usr/bin/env python3
"""Check selection of the real-Worker Canon online E2E."""
import importlib.util
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import ci_canon_online_path as canon_path

ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location('canon_changes', Path(__file__).with_name('ci-changes.py'))
changes = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(changes)


class Selection(unittest.TestCase):
    # test-category: pure-logic
    def test_selected_paths_exist(self):
        files = [canon_path.module_base(root) + '.rs' for root in canon_path.ROOTS]
        files.extend(canon_path.FILES)
        files.append(canon_path.TESTS + '.rs')
        for path in files:
            with self.subTest(path=path):
                self.assertTrue((ROOT / path).is_file())

    # test-category: pure-logic
    def test_only_pull_requests_touching_the_path_run_the_set(self):
        pr = dict(number=12, head=dict(ref='fix/example', sha='head', repo=dict(full_name='o/r')),
                  base=dict(ref='main', sha='base', repo=dict(full_name='o/r')))
        crates = canon_path.RUST + '/crates/'
        worker = crates + 'butler-agent/src/host/canon_online/worker.rs'
        cases = [('pull_request', [worker, 'README.md'], 'true', 'o/r', ''),
                 ('pull_request', [crates + 'butler-e2e/cloud-commit'], 'true', 'o/r', ''),
                 ('pull_request', [canon_path.TESTS + '/work.rs'], 'true', 'o/r', ''),
                 ('pull_request', [crates + 'butler-memory/src/lib.rs'], 'false', 'o/r', ''),
                 ('pull_request', [crates + 'butler-e2e/src/e2e/fake_butler_cloud.rs'], 'false', 'o/r', ''),
                 ('pull_request', ['README.md'], 'false', 'o/r', ''),
                 ('push', [worker], 'false', 'o/r', ''),
                 ('pull_request', [worker], 'false', 'someone/r', ''),
                 ('pull_request', [worker], 'false', None, ''),
                 ('pull_request', [worker], 'false', 'o/r', 'dependabot[bot]')]
        for event, paths, expected, head, actor in cases:
            with self.subTest(event=event, paths=paths), tempfile.TemporaryDirectory() as directory:
                env = dict(GITHUB_EVENT_NAME=event, GITHUB_REF='refs/pull/12/merge',
                           GITHUB_REPOSITORY='o/r', GITHUB_RUN_ID='2', GITHUB_SHA='head', GITHUB_ACTOR=actor,
                           GITHUB_OUTPUT=directory + '/out', GITHUB_STEP_SUMMARY=directory + '/summary')
                payload_pr = dict(pr, head=dict(pr['head'], repo=None if head is None else dict(full_name=head)))
                with patch.dict(os.environ, env), patch.object(changes, 'command', return_value='tree'), \
                     patch.object(changes, 'changed', return_value=paths), \
                     patch.object(changes, 'main_base', return_value='base'), \
                     patch.object(changes, 'hashes', return_value=dict.fromkeys(changes.GROUPS, 'hash')), \
                     patch.object(changes, 'previous', return_value=[]):
                    changes.select({'pull_request': payload_pr} if event == 'pull_request' else {'before': 'base'},
                                   'rust-quality.yml')
                outputs = dict(line.split('=', 1) for line in Path(env['GITHUB_OUTPUT']).read_text().splitlines())
                self.assertEqual(outputs['canon-online-e2e'], expected)
                if head != 'o/r' or actor == 'dependabot[bot]':
                    self.assertIn(canon_path.NOTICE, Path(env['GITHUB_STEP_SUMMARY']).read_text())


if __name__ == '__main__':
    unittest.main()
