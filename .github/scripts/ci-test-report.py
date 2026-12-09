#!/usr/bin/env python3
"""Collect failed and flaky tests for the CI gate summary."""
import argparse
import os
from pathlib import Path
import re
import subprocess


def parse_nextest(lines) -> list[tuple[str, str]]:
    status_line = re.compile(
        r'^\s*(?:TRY \d+ )?([A-Z][A-Z-]*)(?: \d+/\d+)? +\[[^\]]*\]\s+(?:\(\s*\d+/\d+\)\s+)?(.+?)\s*$'
    )
    rows = []
    in_summary = False
    for line in lines:
        line = re.sub(r'\x1b\[[0-9;]*m', '', line)
        if 'Summary [' in line:
            in_summary = True
            rows.clear()
        elif in_summary and (match := status_line.match(line)):
            status, test = match.groups()
            rows.append(('flaky' if status == 'FLAKY' else 'failed', test))
    return rows


def render(failed_jobs: list[str], rows: list[tuple[str, str, str]]) -> str:
    if not failed_jobs and not rows:
        return '### Test failures\n\nNone.\n'
    failed = sum(status == 'failed' for _, status, _ in rows)
    flaky = sum(status == 'flaky' for _, status, _ in rows)
    lines = [
        f'### Test failures ({failed} failed, {flaky} flaky)',
        '',
        '| Job | Result | Test |',
        '|---|---|---|',
    ]
    lines.extend(f'| {job} | failed | — |' for job in failed_jobs)
    for result in ('failed', 'flaky'):
        lines.extend(f'| {job} | {status} | `{test}` |' for job, status, test in rows if status == result)
    return '\n'.join(lines) + '\n'


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest='command', required=True)
    nextest = commands.add_parser('nextest')
    nextest.add_argument('log', type=Path)
    nextest.add_argument('out', type=Path)
    summary = commands.add_parser('summary')
    summary.add_argument('directory', type=Path)
    args = parser.parse_args()

    if args.command == 'nextest':
        try:
            with args.log.open(encoding='utf-8', errors='replace') as log:
                rows = parse_nextest(log)
        except FileNotFoundError:
            return
        if rows:
            args.out.parent.mkdir(parents=True, exist_ok=True)
            args.out.write_text(''.join(f'{status}\t{test}\n' for status, test in rows), encoding='utf-8')
        return

    rows = []
    for artifact in sorted(args.directory.glob('test-results-*')):
        job = artifact.name.removeprefix('test-results-')
        for path in sorted(artifact.glob('*.tsv')):
            for line in path.read_text(encoding='utf-8-sig').splitlines():
                status, test = line.split('\t', 1)
                rows.append((job, status, test))
    repo = os.environ['GITHUB_REPOSITORY']
    run = os.environ['GITHUB_RUN_ID']
    attempt = os.environ['GITHUB_RUN_ATTEMPT']
    jobs = subprocess.run(
        ['gh', 'api', '--paginate', f'repos/{repo}/actions/runs/{run}/attempts/{attempt}/jobs',
         '--jq', '.jobs[] | select(.conclusion == "failure" or .conclusion == "timed_out" or .conclusion == "cancelled") | .name'],
        capture_output=True, text=True,
    )
    # The report never decides the gate; an API error only drops the job rows.
    if jobs.returncode != 0:
        print(f'::warning::Could not list failed jobs: {jobs.stderr.strip()}')
    failed_jobs = jobs.stdout.splitlines() if jobs.returncode == 0 else []
    report = render(failed_jobs, rows)
    with open(os.environ['GITHUB_STEP_SUMMARY'], 'a', encoding='utf-8') as output:
        output.write(report)
    print(report, end='')


if __name__ == '__main__':
    main()
