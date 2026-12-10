#!/usr/bin/env python3
"""Offline fixtures for metadata-only gate safety."""
import contextlib
import importlib.util
import io
import json
import re
import subprocess
from pathlib import Path
import unittest
from unittest.mock import Mock, patch

SPEC = importlib.util.spec_from_file_location('main_gate', Path(__file__).with_name('ci-main-gate.py'))
gate = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(gate)
REPO = 'owner/repo'
PR = dict(number=7, head=dict(ref='feat/change', sha='a' * 40, repo=dict(full_name=REPO)),
          base=dict(ref='main', repo=dict(full_name=REPO)), labels=[], body='')


class MainGate(unittest.TestCase):
    # test-category: security
    def test_metadata_preserves_latest_full_quality_result(self):
        run = dict(id=12, run_attempt=2, display_title='CI #12', head_sha=PR['head']['sha'],
                   pull_requests=[dict(number=7)], status='completed')
        for conclusion in ['success', 'failure', 'skipped', 'cancelled']:
            jobs = [dict(name='gate', steps=[dict(name='Require every selected check', conclusion=conclusion)])]
            with patch.object(gate, 'api', side_effect=[dict(workflow_runs=[run])]) as api, patch.object(gate, 'run_jobs', return_value=jobs):
                self.assertEqual(gate.quality_gate(dict(pull_request=PR), REPO), 0 if conclusion == 'success' else 1)
                self.assertIn(f'&head_sha={PR["head"]["sha"]}&', api.call_args_list[0].args[0])
        for update in [dict(head_sha='old'), dict(pull_requests=[dict(number=8)]),
                       dict(display_title='Gate re-evaluation #12')]:
            with patch.object(gate, 'api', return_value=dict(workflow_runs=[dict(run, **update)])) as api:
                self.assertEqual(gate.quality_gate(dict(pull_request=PR), REPO), 1)
                api.assert_called_once()

    # test-category: race
    def test_metadata_waits_for_running_full_run_then_reports_its_result(self):
        run = dict(id=12, run_attempt=1, display_title='CI #12', head_sha=PR['head']['sha'],
                   pull_requests=[dict(number=7)], html_url='https://github.com/owner/repo/actions/runs/12')
        older = dict(run, id=11, display_title='CI #11', status='completed')
        pending = [dict(workflow_runs=[dict(run, status=status), older]) for status in ['queued', 'in_progress']]
        for conclusion in ['success', 'failure']:
            jobs = [dict(name='gate', steps=[dict(name='Require every selected check', conclusion=conclusion)])]
            done = dict(workflow_runs=[dict(run, status='completed'), older])
            sleep = Mock()
            with patch.object(gate, 'api', side_effect=[*pending, done]) as api, \
                 patch.object(gate, 'run_jobs', return_value=jobs) as run_jobs, \
                 contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(gate.quality_gate(dict(pull_request=PR), REPO, sleep=sleep),
                                 0 if conclusion == 'success' else 1)
            self.assertEqual(sleep.call_count, 2)
            self.assertEqual(run_jobs.call_args.args[0]['id'], 12)

    # test-category: race
    def test_metadata_retries_transient_api_errors_but_stays_fail_closed(self):
        run = dict(id=12, run_attempt=1, display_title='CI #12', head_sha=PR['head']['sha'],
                   pull_requests=[dict(number=7)], html_url='https://github.com/owner/repo/actions/runs/12')
        listing = lambda status: dict(workflow_runs=[dict(run, status=status)])
        error = subprocess.CalledProcessError(1, 'gh')
        for conclusion, expected in [('success', 0), ('failure', 1)]:
            jobs = [dict(name='gate', steps=[dict(name='Require every selected check', conclusion=conclusion)])]
            sleep = Mock()
            with patch.object(gate, 'api', side_effect=[listing('in_progress'), error, listing('completed')]), \
                 patch.object(gate, 'run_jobs', side_effect=[error, jobs]), \
                 contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(gate.quality_gate(dict(pull_request=PR), REPO, sleep=sleep), expected)
            self.assertEqual(sleep.call_count, 3)
        # A persistent error fails at the deadline instead of crashing or passing.
        ticks = iter(range(0, 100000, 1000))
        with patch.object(gate, 'api', side_effect=error), contextlib.redirect_stdout(io.StringIO()) as out:
            self.assertEqual(gate.quality_gate(dict(pull_request=PR), REPO, sleep=Mock(),
                                               clock=lambda: next(ticks), wait_seconds=3000), 1)
        self.assertIn('stayed unavailable', out.getvalue())

    # test-category: pure-logic
    def test_full_run_reads_every_job_page(self):
        gate_job = dict(name='gate', steps=[dict(name='Require every selected check', conclusion='success')])
        pages = [dict(jobs=[dict(name=f'job {n}', steps=[]) for n in range(50)]), dict(jobs=[gate_job])]
        with patch.object(gate, 'command', return_value=json.dumps(pages)) as command:
            self.assertTrue(gate.full_run_passed(dict(id=12, run_attempt=1), REPO))
        self.assertIn('--paginate', command.call_args.args)

    # test-category: race
    def test_metadata_times_out_when_full_run_never_completes(self):
        run = dict(id=12, run_attempt=1, display_title='CI #12', head_sha=PR['head']['sha'],
                   pull_requests=[dict(number=7)], status='in_progress', html_url='u')
        ticks = iter(range(0, 100000, 1000))
        with patch.object(gate, 'api', return_value=dict(workflow_runs=[run])) as api, \
             contextlib.redirect_stdout(io.StringIO()) as out:
            self.assertEqual(gate.quality_gate(dict(pull_request=PR), REPO, sleep=Mock(),
                                               clock=lambda: next(ticks), wait_seconds=3000), 1)
        self.assertIn('Timed out', out.getvalue())
        self.assertNotIn('/jobs', ' '.join(call.args[0] for call in api.call_args_list))

    # test-category: format-pin
    def test_gate_job_has_a_timeout_above_the_wait_deadline(self):
        source = (Path(__file__).parent.parent / 'workflows/rust-quality.yml').read_text()
        job = source.split('\n  gate:\n')[1].split('\n    steps:')[0]
        minutes = int(re.search(r'^    timeout-minutes: (\d+)$', job, re.M)[1])
        self.assertGreater(minutes * 60, gate.WAIT_SECONDS)

    # test-category: format-pin
    def test_metadata_skips_changes_and_has_separate_concurrency(self):
        source = (Path(__file__).parent.parent / 'workflows/rust-quality.yml').read_text()
        self.assertIn('types: [opened, synchronize, reopened, labeled, unlabeled, edited]', source)
        changes = source.split('\n  changes:\n')[1].split('\n  windows-check:')[0]
        self.assertIn('!contains(fromJSON', changes)
        self.assertIn("format('rust-quality-metadata-{0}'", source)
        self.assertIn('Preserve existing quality result on metadata edits', source)


if __name__ == '__main__':
    unittest.main()
