#!/usr/bin/env python3
"""Butler has no unit tests (owner decision 2026-12-22); tests live only in packages/butler-agent/rust/crates/butler-e2e and real-app smokes."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
SKIP = (
    'packages/butler-agent/rust/crates/butler-e2e/',
    'packages/butler-agent/rust/third_party/',
    'node_modules/',
)
JS = {'.ts', '.tsx', '.js', '.jsx', '.mjs', '.cjs'}
TEST_NAME = re.compile(
    r'.*\.(?:test|spec)\.(?:ts|tsx|js|jsx|mjs|cjs)|.*(?:\.test\.sh|\.bats|\.Tests\.ps1)'
    r'|test[_-].*\.py|.*_tests?\.py'
)
PYTHON_TEST = re.compile(r'^\s*(?:import unittest|from unittest|import pytest|from pytest)', re.MULTILINE)


def reason(path):
    if TEST_NAME.fullmatch(path.name):
        return 'unit test filename'
    if path.suffix in JS:
        source = path.read_text(encoding='utf-8')
        if '"bun:test"' in source or "'bun:test'" in source:
            return 'Bun test import'
    if path.suffix == '.py' and PYTHON_TEST.search(path.read_text(encoding='utf-8')):
        return 'Python test import'
    if path.name == 'package.json':
        scripts = json.loads(path.read_text(encoding='utf-8')).get('scripts', {})
        if any(re.search(r'\bbun test(\s|$)', command) for command in scripts.values()):
            return 'Bun test script'
    return None


def main():
    tracked = subprocess.check_output(['git', 'ls-files', '-z'], cwd=ROOT)
    failed = False
    for name in os.fsdecode(tracked).split('\0'):
        if not name or name.startswith(SKIP):
            continue
        hit = reason(ROOT / name)
        if hit:
            print(f'no-unit-tests: {name}: {hit}')
            failed = True
    return int(failed)


if __name__ == '__main__':
    sys.exit(main())
