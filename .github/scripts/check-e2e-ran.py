#!/usr/bin/env python3
"""An E2E test counted as passed must have launched a process or said why it skipped."""
import os
from pathlib import Path
import re
import sys

NEXTEST = re.compile(r'\s*PASS \[[^\]]*\](?: \(\s*\d+/\d+\))? +butler-e2e::(?!bin/)\S+ (\S+)\s*$')
LIBTEST = re.compile(r'test (\S+) \.\.\. ok\s*$')


def lines(path):
    file = Path(path)
    return file.read_text(errors='replace').splitlines() if path and file.is_file() else []


def main(log, ran_file, skipped_file):
    passed = {match.group(1) for line in lines(log) for match in [NEXTEST.match(line) or LIBTEST.match(line)] if match}
    ran = set(lines(ran_file))
    skipped = dict(line.split('\t', 1) for line in lines(skipped_file) if '\t' in line)
    explicit = sorted(name for name in passed - ran if name in skipped)
    silent = sorted(passed - ran - set(skipped))
    enforce = os.environ.get('GITHUB_REF', '').startswith('refs/heads/release/') or os.environ.get('E2E_REQUIRE_RUN') == '1'
    report = [f'E2E passed: {len(passed)}, ran: {len(passed & ran)}, skipped: {len(explicit)}, passed without running: {len(silent)}']
    report += [f'SKIPPED {name}: {skipped[name]}' for name in explicit]
    report += [f'NOT RUN {name}' for name in silent]
    print('\n'.join(report))
    summary = os.environ.get('GITHUB_STEP_SUMMARY')
    if summary:
        with open(summary, 'a') as file:
            file.write('\n'.join(['```', *report, '```', '']))
    for name in silent:
        print(f'::{"error" if enforce else "warning"}::{name} passed without running; use skip_unless! with the reason')
    return 1 if enforce and silent else 0


if __name__ == '__main__':
    sys.exit(main(*sys.argv[1:4]))
