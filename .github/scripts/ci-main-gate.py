#!/usr/bin/env python3
"""Keep a PR's last full quality result when only its metadata changes."""
import json
import os
from pathlib import Path
import subprocess
import sys
import time

POLL_SECONDS = 60
# Stay below the gate job's timeout-minutes (90) so the step fails closed itself.
WAIT_SECONDS = 80 * 60
API_ERRORS = (subprocess.CalledProcessError, OSError, ValueError, KeyError, TypeError)


def command(*args):
    return subprocess.check_output(args, text=True, stderr=subprocess.PIPE)


def api(path):
    return json.loads(command('gh', 'api', path))


def latest_full_run(pr, repository):
    runs = api(f'repos/{repository}/actions/workflows/rust-quality.yml/runs?event=pull_request'
               f'&head_sha={pr["head"]["sha"]}&per_page=100')['workflow_runs']
    for run in sorted(runs, key=lambda run: run['id'], reverse=True):
        if (run['head_sha'] == pr['head']['sha']
                and run.get('display_title') == f'CI #{run["id"]}'
                and any(p['number'] == pr['number'] for p in run.get('pull_requests', []))):
            return run
    return None


def run_jobs(run, repository):
    # Pages of 50: GitHub answers 502 for 100-job pages of large runs.
    pages = json.loads(command('gh', 'api', f'repos/{repository}/actions/runs/{run["id"]}'
                               f'/attempts/{run["run_attempt"]}/jobs?per_page=50', '--paginate', '--slurp'))
    return [job for page in pages for job in page['jobs']]


def full_run_passed(run, repository):
    return any(job['name'] == 'gate' and any(
        step['name'] == 'Require every selected check' and step['conclusion'] == 'success'
        for step in job.get('steps', [])) for job in run_jobs(run, repository))


def poll(call, sleep, clock, deadline):
    """Retry a transient GitHub API error until the deadline, then re-raise it."""
    while True:
        try:
            return call()
        except API_ERRORS as error:
            print(f'::warning::GitHub API error while polling the full CI run: {error!r}', flush=True)
            if clock() >= deadline:
                raise
            sleep(POLL_SECONDS)


def quality_gate(event, repository, sleep=time.sleep, clock=time.monotonic, wait_seconds=WAIT_SECONDS):
    """A metadata-only gate must never replace failed/pending quality with green.

    A full run still in progress is awaited, so this gate finishes after the
    full run's own gate and reports its result instead of a stale failure.
    A transient API error is retried until the deadline; the deadline, a run
    still unfinished at that point, or a persistent error all fail the gate.
    """
    pr = event['pull_request']
    deadline = clock() + wait_seconds
    try:
        run = poll(lambda: latest_full_run(pr, repository), sleep, clock, deadline)
        while run and run['status'] != 'completed':
            if clock() >= deadline:
                print('Timed out waiting for the full CI run to finish.')
                return 1
            print(f'Waiting for the full CI run to finish: {run["html_url"]}', flush=True)
            sleep(POLL_SECONDS)
            run = poll(lambda: latest_full_run(pr, repository), sleep, clock, deadline)
        if run and poll(lambda: full_run_passed(run, repository), sleep, clock, deadline):
            return 0
    except API_ERRORS:
        print('GitHub API stayed unavailable; quality cannot be confirmed for this SHA.')
        return 1
    print('Quality checks have not passed for this SHA; complete a full CI run.')
    return 1


if __name__ == '__main__':
    if sys.argv[1:] != ['quality']:
        sys.exit('usage: ci-main-gate.py quality')
    event = json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text())
    repository = os.environ['GITHUB_REPOSITORY']
    sys.exit(quality_gate(event, repository))
