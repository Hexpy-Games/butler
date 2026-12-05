#!/usr/bin/env python3
"""Lists every skipped E2E test with its reason, in the log and the job's step summary."""
import os
from pathlib import Path
import sys


def main(skipped_file):
    file = Path(skipped_file)
    lines = file.read_text(errors='replace').splitlines() if skipped_file and file.is_file() else []
    skips = sorted({tuple(line.split('\t', 1)) for line in lines if '\t' in line})
    report = [f'E2E skipped: {len(skips)}', *(f'SKIPPED {name}: {reason}' for name, reason in skips)]
    print('\n'.join(report))
    summary = os.environ.get('GITHUB_STEP_SUMMARY')
    if summary:
        with open(summary, 'a') as out:
            out.write('\n'.join(['```', *report, '```', '']))
    return 0


if __name__ == '__main__':
    sys.exit(main(sys.argv[1] if len(sys.argv) > 1 else ''))
