#!/usr/bin/env python3
"""Fixture tests for main failure ranges and follow-up issues."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import ci_main_failure as failure

REPO = 'owner/repo'
RUN = dict(id=10, workflow_id=4, run_attempt=1, name='Rust quality', head_sha='bad',
           html_url='https://example.invalid/run/10', event='push', head_branch='main',
           path='.github/workflows/ci.yml',
           conclusion='failure', repository={'full_name': REPO}, head_repository={'full_name': REPO})
BOT = {'login': 'github-actions[bot]'}
FAILED_JOB = dict(name='linux-tests', html_url='job-url', conclusion='failure')
WORKFLOW = '''on: push
jobs:
  changes:
    runs-on: a
  build:
    needs: changes
    runs-on: a
  tests:
    needs: build
    uses: ./tests.yml
  shards:
    name: Shard (${{ matrix.part }})
    runs-on: a
  other:
    needs: changes
    runs-on: a
  gate:
    needs: [build, tests, shards, other]
    runs-on: a'''


def section(workflow, run=10, job='linux-tests'):
    return (f'<!-- workflow:{workflow} -->\n[w failed](https://x/actions/runs/{run})\n\n'
            f'Failing jobs:\n- [{job}](https://x/job)\n<!-- /workflow:{workflow} -->')


class FakeGitHub:
    """Issues and run jobs behind pages()/api(); `interleave` edits an issue after our next write."""

    def __init__(self, issues=(), jobs=(FAILED_JOB,), conclusions=None, interleave=None):
        self.issues = {i['number']: dict(dict(user=BOT, state='open'), **i) for i in issues}
        self.jobs, self.conclusions = list(jobs), conclusions or {}
        self.interleave, self.writes, self.paths = interleave, [], []

    def pages(self, path):
        self.paths.append(path)
        if '/issues?' in path:
            state = path.split('state=')[1].split('&')[0]
            return [dict(i) for i in self.issues.values() if state in ('all', i['state'])]
        if '/attempts/' in path:
            return list(self.jobs)
        return [dict(name=name, conclusion=value) for name, value in self.conclusions.items()]

    def api(self, path, method='GET', data=None):
        number = int(path.split('/issues/')[1].split('/')[0]) if '/issues/' in path else None
        if method == 'GET':
            return dict(self.issues[number])
        self.writes.append((path, method, data))
        if method == 'PATCH':
            self.issues[number].update(data)
            hook, self.interleave = self.interleave, None
            if hook:
                hook(self.issues[number])
        elif path.endswith('/issues'):
            number = max(self.issues, default=0) + 1
            self.issues[number] = dict(data, number=number, user=BOT, state='open')
        return {}

    def patches(self):
        return patch.multiple(failure, pages=self.pages, api=self.api)


class Followup(unittest.TestCase):
    # test-category: pure-logic
    def test_last_green_is_scoped_to_workflow_and_main_ancestor(self):
        runs = [dict(RUN, id=11, status='completed', conclusion='success', head_sha='new'),
                dict(RUN, id=9, status='completed', conclusion='failure'),
                dict(RUN, id=8, status='completed', conclusion='success', head_sha='green')]
        with patch.object(failure, 'pages', return_value=runs) as pages, \
             patch.object(failure.subprocess, 'call', return_value=0), \
             patch.object(failure, 'git', return_value='merge\nfix') as git:
            self.assertEqual(failure.failure_range(REPO, RUN), ('green', ['merge', 'fix']))
        self.assertIn('/workflows/4/runs?branch=main&event=push', pages.call_args.args[0])
        git.assert_called_once_with('rev-list', '--first-parent', '--reverse', 'green..bad')

    # test-category: pure-logic
    def test_real_first_parent_range_excludes_feature_branch_commits(self):
        with tempfile.TemporaryDirectory() as directory:
            def git(*args):
                return subprocess.check_output(['git', '-C', directory, *args], text=True).strip()
            git('init', '-q', '-b', 'main')
            git('config', 'user.name', 'Fixture')
            git('config', 'user.email', 'fixture@example.invalid')
            git('commit', '--allow-empty', '-qm', 'green')
            green = git('rev-parse', 'HEAD')
            git('switch', '-qc', 'feature')
            git('commit', '--allow-empty', '-qm', 'feature')
            git('switch', '-q', 'main')
            git('merge', '--no-ff', '-qm', 'merge', 'feature')
            head = git('rev-parse', 'HEAD')
            prior = dict(RUN, id=1, status='completed', conclusion='success', head_sha=green)
            with patch.object(failure, 'pages', return_value=[prior]), \
                 patch.object(failure, 'git', side_effect=git), \
                 patch.object(failure.subprocess, 'call', return_value=0):
                self.assertEqual(failure.failure_range(REPO, dict(RUN, head_sha=head)), (green, [head]))

    # test-category: pure-logic
    def test_merge_commits_and_ready_revert_commands(self):
        with patch.object(failure, 'git', side_effect=lambda *a: f'{a[-1]} p1 p2' if a[-1] == 'merge' else f'{a[-1]} p1'), \
             patch.object(failure, 'pages') as pages:
            self.assertEqual(failure.range_merges(['merge', 'fix']), ['merge'])
        pages.assert_not_called()
        body = failure.issue_body(RUN, 'green', ['merge', 'fix'], ['merge'],
                                  [dict(name='workspace', html_url='job-url', conclusion='failure')], 'marker')
        for expected in ['git revert -m 1 merge', 'job-url', 'green', 'bad']:
            self.assertIn(expected, body)
        self.assertNotIn('git revert -m 1 fix', body)

    # test-category: security
    def test_issue_range_deduplicates(self):
        marker = '<!-- main-ci-range:green:bad -->'
        github = FakeGitHub([dict(number=2, body=marker)])
        with patch.object(failure, 'failure_range', return_value=('green', ['merge'])), \
             patch.object(failure, 'range_merges', return_value=['merge']), \
             github.patches():
            failure.report(REPO, RUN)
        self.assertEqual([w[:2] for w in github.writes], [('repos/owner/repo/issues/2', 'PATCH')])

    # test-category: security
    def test_forks_and_non_main_events_cannot_write(self):
        for update in [dict(event='pull_request'), dict(head_branch='feature'),
                       dict(head_repository={'full_name': 'fork/repo'}), dict(conclusion='success')]:
            with patch.object(failure, 'failure_range') as ranges, patch.object(failure, 'pages', return_value=[]):
                failure.report(REPO, dict(RUN, **update))
                ranges.assert_not_called()

    # test-category: security
    def test_same_range_across_workflows_updates_one_issue_preserving_evidence(self):
        marker = '<!-- main-ci-range:green:bad -->'
        previous = marker + '\n<!-- workflow:3 -->earlier failure<!-- /workflow:3 -->'
        github = FakeGitHub([dict(number=2, body=previous)])
        with patch.object(failure, 'failure_range', return_value=('green', ['merge'])), \
             patch.object(failure, 'range_merges', return_value=['merge']), \
             github.patches():
            failure.report(REPO, RUN)
        self.assertEqual([w[:2] for w in github.writes], [('repos/owner/repo/issues/2', 'PATCH')])
        self.assertIn('earlier failure', github.issues[2]['body'])
        self.assertIn('<!-- workflow:4 -->', github.issues[2]['body'])

    # test-category: pure-logic
    def test_cancelled_run_with_failed_job_and_missing_baseline_still_reports(self):
        github = FakeGitHub()
        with patch.object(failure, 'failure_range', side_effect=ValueError('No green baseline')), \
             github.patches(), patch.object(failure, 'git') as git:
            failure.report(REPO, dict(RUN, conclusion='cancelled'))
            git.assert_not_called()
        self.assertEqual([w[:2] for w in github.writes], [('repos/owner/repo/issues', 'POST')])
        self.assertIn('No proven green baseline', github.issues[1]['body'])

    # test-category: pure-logic
    def test_pagination_stops_at_first_matching_item(self):
        with patch.object(failure, 'api', return_value=[dict(number=n) for n in range(100)]) as api:
            match = next(i for i in failure.pages('repos/owner/repo/issues') if i['number'] == 3)
            self.assertEqual(match['number'], 3)
            api.assert_called_once()

    # test-category: security
    def test_closed_matching_issue_reopens_before_body_update(self):
        marker = '<!-- main-ci-range:green:bad -->'
        github = FakeGitHub([dict(number=2, body=marker, state='closed')])
        with patch.object(failure, 'failure_range', return_value=('green', [])), github.patches():
            failure.report(REPO, RUN)
        self.assertEqual(github.writes[0][2]['state'], 'open')
        self.assertIn('job-url', github.issues[2]['body'])

    # test-category: security
    def test_success_skipped_and_self_runs_never_query_or_write(self):
        for update in [dict(conclusion='success'), dict(conclusion='skipped'),
                       dict(name='Main CI failure follow-up')]:
            with patch.object(failure, 'pages') as pages, patch.object(failure, 'api') as api:
                failure.report(REPO, dict(RUN, **update))
                pages.assert_not_called()
                api.assert_not_called()

    # test-category: security
    def test_issue_marker_is_rechecked_before_creation(self):
        marker = '<!-- main-ci-range:green:bad -->'
        github = FakeGitHub([dict(number=2, body=marker)])
        first = iter([True])

        def pages(path):
            return [] if '/issues?' in path and next(first, False) else github.pages(path)
        with patch.object(failure, 'failure_range', return_value=('green', [])), \
             patch.multiple(failure, pages=pages, api=github.api):
            failure.report(REPO, RUN)
        self.assertEqual([w[:2] for w in github.writes], [('repos/owner/repo/issues/2', 'PATCH')])
        self.assertIn('job-url', github.issues[2]['body'])

    # test-category: security
    def test_later_failing_push_on_same_baseline_reuses_issue(self):
        previous = '<!-- main-ci-range:unavailable:older -->\n<!-- workflow:4 -->old<!-- /workflow:4 -->'
        github = FakeGitHub([dict(number=5, body='<!-- main-ci-range:green:older -->'),
                             dict(number=2, body=previous)])
        with patch.object(failure, 'failure_range', side_effect=ValueError('No green baseline')), \
             github.patches():
            failure.report(REPO, RUN)
        self.assertEqual([w[:2] for w in github.writes], [('repos/owner/repo/issues/2', 'PATCH')])
        self.assertEqual(github.issues[2]['title'], 'Main CI failure: unavaila..bad')
        self.assertNotIn('>old<', github.issues[2]['body'])

    # test-category: pure-logic
    def test_scheduled_failures_reuse_open_workflow_issue(self):
        scheduled = dict(RUN, event='schedule', head_sha='abcdef0123')
        later = dict(scheduled, id=11, head_sha='1234567890', html_url='https://example.invalid/run/11')
        title = 'Main CI failure: scheduled Rust quality at abcdef01'
        github = FakeGitHub()
        with github.patches():
            failure.report(REPO, scheduled)
            self.assertEqual(len(github.issues), 1)
            self.assertEqual(github.issues[1]['title'], title)
            self.assertNotIn('git revert', github.issues[1]['body'])
            failure.report(REPO, later)
        self.assertEqual(len(github.issues), 1)
        self.assertEqual(github.issues[1]['title'], title)
        self.assertIn(later['html_url'], github.issues[1]['body'])

        marker = '<!-- main-ci-range:unavailable:bad -->'
        title = 'Main CI failure: unavaila..bad'
        github = FakeGitHub([dict(number=2, title=title, body=marker + '\n' + section(4))])
        with github.patches():
            failure.report(REPO, later)
        self.assertEqual(len(github.issues), 1)
        self.assertEqual(github.issues[2]['title'], title)
        self.assertTrue(github.issues[2]['body'].startswith(marker))
        self.assertIn(later['html_url'], github.issues[2]['body'])

        title = 'Main CI failure: green..bad'
        body = '<!-- main-ci-range:green:bad -->\n' + section(4).replace(
            '<!-- /workflow:4 -->', 'git revert -m 1 bad\n<!-- /workflow:4 -->')
        github = FakeGitHub([dict(number=2, title=title, body=body)])
        with github.patches():
            failure.report(REPO, later)
        self.assertEqual(len(github.issues), 1)
        self.assertEqual(github.issues[2]['title'], title)
        self.assertEqual(github.issues[2]['body'], body)

    # test-category: security
    def test_no_baseline_failures_get_one_issue_per_workflow(self):
        other = '<!-- main-ci-range:unavailable:older -->\n' + section(3)
        github = FakeGitHub([dict(number=2, body=other)])
        with patch.object(failure, 'failure_range', side_effect=ValueError('No green baseline')), \
             github.patches():
            failure.report(REPO, RUN)
            self.assertEqual([w[:2] for w in github.writes], [('repos/owner/repo/issues', 'POST')])
            self.assertEqual(github.issues[2]['body'], other)
            self.assertIn('<!-- workflow:4 -->', github.issues[3]['body'])
            failure.report(REPO, dict(RUN, id=11, head_sha='worse'))
        self.assertEqual(github.writes[1][:2], ('repos/owner/repo/issues/3', 'PATCH'))
        self.assertEqual(len(github.issues), 2)

    # test-category: security
    def test_issue_closed_as_not_planned_is_never_reopened(self):
        for base, failed in [('unavailable', ValueError('No green baseline')), ('green', None)]:
            dismissed = f'<!-- main-ci-range:{base}:older -->\n' + section(4)
            github = FakeGitHub([dict(number=2, body=dismissed, state='closed', state_reason='not_planned')])
            ranges = dict(side_effect=failed) if failed else dict(return_value=(base, []))
            with patch.object(failure, 'failure_range', **ranges), github.patches():
                failure.report(REPO, RUN)
            self.assertEqual([w[:2] for w in github.writes], [('repos/owner/repo/issues', 'POST')], base)
            self.assertEqual((github.issues[2]['state'], github.issues[2]['body']), ('closed', dismissed))

    # test-category: security
    def test_marker_in_issue_by_another_author_is_never_reused_or_closed(self):
        forged = '<!-- main-ci-range:unavailable:x -->\n' + section(4)
        github = FakeGitHub([dict(number=2, body=forged, user={'login': 'someone'})],
                            conclusions={'linux-tests': 'success'})
        with patch.object(failure, 'failure_range', side_effect=ValueError('No green baseline')), \
             github.patches():
            failure.report(REPO, RUN)
            failure.resolve(REPO, dict(RUN, id=12, conclusion='success'))
        # The report opens the bot's own issue (#3); the passing run then closes only that one.
        self.assertEqual(github.writes[0][:2], ('repos/owner/repo/issues', 'POST'))
        self.assertFalse(any('/issues/2' in w[0] for w in github.writes))
        self.assertEqual((github.issues[2]['body'], github.issues[2]['state']), (forged, 'open'))
        self.assertEqual(github.issues[3]['state'], 'closed')
        self.assertTrue(all('creator=github-actions%5Bbot%5D' in p for p in github.paths if '/issues?' in p))

    # test-category: security
    def test_success_closes_issue_once_every_failed_workflow_passes(self):
        both = '<!-- main-ci-range:green:bad -->\n' + section(4) + '\n' + section(3, job='macos-tests')
        github = FakeGitHub([dict(number=2, body=both)],
                            conclusions={'linux-tests': 'success', 'macos-tests': 'success'})
        passed = dict(RUN, id=12, conclusion='success', html_url='https://x/actions/runs/12')
        with github.patches():
            failure.resolve(REPO, passed)
            self.assertEqual(len(github.writes), 1)
            self.assertNotIn('state', github.writes[0][2])
            self.assertIn('passed](https://x/actions/runs/12)', github.issues[2]['body'])
            failure.resolve(REPO, dict(passed, workflow_id=3))
        close, comment = [w for w in github.writes[1:]]
        self.assertEqual((close[1], close[2]['state']), ('PATCH', 'closed'))
        self.assertEqual(comment[:2], ('repos/owner/repo/issues/2/comments', 'POST'))
        self.assertIn('https://x/actions/runs/12', comment[2]['body'])

    # test-category: security
    def test_success_that_skipped_or_failed_the_failing_job_keeps_issue_open(self):
        body = '<!-- main-ci-range:green:bad -->\n' + section(4)
        for conclusions in [{'linux-tests': 'skipped'}, {'other': 'success'}, {'linux-tests': 'failure'}]:
            github = FakeGitHub([dict(number=2, body=body)], conclusions=conclusions)
            with github.patches():
                failure.resolve(REPO, dict(RUN, id=12, conclusion='success'))
            self.assertEqual(github.writes, [], conclusions)
            self.assertIn('/actions/runs/12/jobs?filter=latest', github.paths[-1])

    # test-category: race
    def test_concurrent_report_and_resolve_reapply_lost_updates(self):
        marker = '<!-- main-ci-range:green:bad -->'
        start = marker + '\n' + section(3, job='macos-tests')

        def resolver_wins(issue):  # A resolve for workflow 3 overwrote our report and closed it.
            issue.update(body=start.replace('<!-- workflow:3 -->', '<!-- workflow:3 -->\n<!-- passed -->'),
                         state='closed')
        github = FakeGitHub([dict(number=2, body=start)], interleave=resolver_wins)
        with patch.object(failure, 'failure_range', return_value=('green', [])), github.patches():
            failure.report(REPO, RUN)
        self.assertIn('<!-- workflow:4 -->', github.issues[2]['body'])
        self.assertEqual(github.issues[2]['state'], 'open')

        def reporter_wins(issue):  # A report for workflow 5 rewrote the body after our close.
            issue.update(body=issue['body'] + '\n' + section(5), state='open')
        github = FakeGitHub([dict(number=2, body=start)], conclusions={'macos-tests': 'success'},
                            interleave=reporter_wins)
        with github.patches():
            failure.resolve(REPO, dict(RUN, id=12, workflow_id=3, conclusion='success'))
        self.assertEqual(github.issues[2]['state'], 'open')
        self.assertFalse(any(w[0].endswith('/comments') for w in github.writes))

    # test-category: security
    def test_older_success_unrelated_issues_and_untrusted_runs_never_write(self):
        body = '<!-- main-ci-range:green:bad -->\n' + section(4, run=20)
        issues = [dict(number=2, body=body),
                  dict(number=3, body=section(4)),
                  dict(number=4, body=body.replace('runs/20', 'runs/10'), pull_request={'url': 'pr'})]
        for update in [{}, dict(head_branch='feature'), dict(event='pull_request'), dict(conclusion='failure')]:
            github = FakeGitHub(issues, conclusions={'linux-tests': 'success'})
            with github.patches():
                failure.resolve(REPO, dict(dict(RUN, id=12, conclusion='success'), **update))
            self.assertEqual(github.writes, [], update)

    # test-category: pure-logic
    def test_jobs_without_a_runner_are_rerun_once_before_reporting(self):
        unacquired = dict(name='macos-archive', html_url='job-url', conclusion='cancelled', runner_name=None)
        second = dict(RUN, run_attempt=2, status='completed', conclusion='success')
        github = FakeGitHub(jobs=[unacquired, FAILED_JOB])
        with github.patches(), patch.object(failure, 'api', return_value=second) as api, \
                patch.object(failure, 'git', return_value=WORKFLOW), \
                patch.object(failure.subprocess, 'check_call') as rerun, patch.object(failure.time, 'sleep'):
            failure.report(REPO, RUN)
        rerun.assert_called_once_with(['gh', 'api', '--method', 'POST', f'repos/{REPO}/actions/runs/10/rerun-failed-jobs'])
        api.assert_called_once_with(f'repos/{REPO}/actions/runs/10')

    # test-category: pure-logic
    def test_revert_is_withheld_only_when_every_failure_needs_a_job_without_a_runner(self):
        def job(name, conclusion, runner='r', step='Run tests'):
            return dict(name=name, html_url=f'https://x/{name}', conclusion=conclusion, runner_name=runner,
                        steps=[dict(name=step, conclusion=conclusion)] if runner else [])
        lost, gate = job('build / archive', 'cancelled', ''), job('gate', 'failure')
        download = job('tests / workspace', 'failure', step='Run actions/download-artifact@v4')
        blocked = [lost, download, gate]
        lost_shard = [job('Shard (1)', 'cancelled', ''), job('gate', 'failure')]
        known = dict(return_value=WORKFLOW)
        ambiguous = dict(return_value=WORKFLOW.replace('  tests:', '  again:\n    name: tests\n    runs-on: a\n  tests:'))
        unreadable = dict(side_effect=subprocess.CalledProcessError(128, 'git'))
        for jobs, reverts, workflow in [(blocked, False, known), (lost_shard, False, known),
                                        ([job('changes', 'cancelled', ''), download, gate], False, known),
                                        ([lost, job('tests / workspace', 'failure'), gate], True, known),
                                        ([lost, job('tests / a', 'failure'), job('tests / b', 'failure'),
                                          job('other', 'success')], True, known),
                                        (blocked + [job('other', 'success'), job('docs', 'skipped')], False, known),
                                        (blocked + [job('tests / lint', 'failure')], True, known),
                                        (blocked + [job('other', 'failure')], True, known),
                                        (blocked + [job('other', 'cancelled')], True, known),
                                        (lost_shard + [job('Shard (2)', 'failure')], True, known),
                                        ([job('build / archive', 'failure'), download, gate], True, known),
                                        (blocked, True, ambiguous), (blocked, True, unreadable)]:
            github = FakeGitHub(jobs=jobs)
            with github.patches(), patch.object(failure, 'git', **workflow) as git, \
                    patch.object(failure, 'failure_range', return_value=('green', ['merge'])), \
                    patch.object(failure, 'range_merges', return_value=['merge']):
                failure.report(REPO, dict(RUN, run_attempt=2))
            for call in git.call_args_list:
                self.assertEqual(call.args, ('show', 'bad:.github/workflows/ci.yml'))
            body = github.issues[1]['body']
            self.assertEqual('git revert -m 1 merge' in body, reverts, jobs)
            self.assertEqual('no revert is proposed' in body, not reverts, jobs)
            self.assertEqual('Jobs no runner was assigned to:' in body, any(not j['runner_name'] for j in jobs))
            self.assertEqual([w[:2] for w in github.writes], [(f'repos/{REPO}/issues', 'POST')])


if __name__ == '__main__':
    unittest.main()
