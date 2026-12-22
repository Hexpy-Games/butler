#!/usr/bin/env python3
"""Check or change the product version: VERSION is the single source."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
ELECTRON = 'packages/butler-app/client/electron'
RUST = 'packages/butler-agent/rust'
MANIFESTS = ['package.json', f'{ELECTRON}/package.json', 'packages/butler-progress-projection/package.json',
             f'{RUST}/crates/butler-agent-cli/Cargo.toml', f'{RUST}/crates/butler-agent/Cargo.toml']
# bun.lock records these workspaces' versions; `bun install` leaves them as they are.
LOCKED = re.compile(r'("packages/(?:butler-app/client/electron|butler-progress-projection)": \{\n\s+"name": "[^"]+",\n\s+"version": ")([^"]+)')
PATTERN = {'.json': r'^  "version": "([^"]+)"', '.toml': r'^version = "([^"]+)"'}


def find(path):
    return re.search(PATTERN[Path(path).suffix], (ROOT / path).read_text(), re.M)


def next_patch():
    version = (ROOT / 'VERSION').read_text().strip().split('-', 1)[0]
    prefix, patch = version.rsplit('.', 1)
    return f'{prefix}.{int(patch) + 1}'


def check():
    want = (ROOT / 'VERSION').read_text().strip()
    lock = json.loads((ROOT / ELECTRON / 'package-lock.json').read_text())
    found = {path: find(path).group(1) for path in MANIFESTS}
    found[f'{ELECTRON}/package-lock.json'] = lock['version']
    found[f'{ELECTRON}/package-lock.json packages[""]'] = lock['packages']['']['version']
    locked = LOCKED.findall((ROOT / 'bun.lock').read_text())
    if len(locked) != 2:
        raise SystemExit(f'bun.lock: expected 2 workspace versions (electron, progress-projection), found {len(locked)}; update LOCKED in version.py')
    for index, (_, value) in enumerate(locked):
        found[f'bun.lock workspace {index}'] = value
    bad = [f'{path}: {value}' for path, value in found.items() if value != want]
    if bad:
        print(f'VERSION is {want}, but: ' + '; '.join(bad))
        print('Change the version only with: python3 .github/scripts/version.py set X.Y.Z')
        raise SystemExit(1)


def run(*command, cwd='.'):
    subprocess.run(command, cwd=ROOT / cwd, check=True)


def set_version(version):
    if not re.fullmatch(r'[0-9]+\.[0-9]+\.[0-9]+', version):
        raise SystemExit('Usage: version.py set X.Y.Z (previews use the base version)')
    (ROOT / 'VERSION').write_text(f'{version}\n')
    for path in MANIFESTS:
        file = ROOT / path
        text = file.read_text()
        file.write_text(re.sub(PATTERN[file.suffix], lambda m: m.group(0).replace(m.group(1), version), text, count=1, flags=re.M))
    lock = ROOT / 'bun.lock'
    lock.write_text(LOCKED.sub(lambda m: m.group(1) + version, lock.read_text()))
    run('bun', 'install')
    run('npm', '--prefix', ELECTRON, 'install')
    run('cargo', 'update', '--workspace', cwd=RUST)
    run('python3', 'deploy/licenses/refresh.py')
    run('node', 'deploy/licenses/generate.mjs')
    check()


if __name__ == '__main__':
    if sys.argv[1:2] == ['check'] and len(sys.argv) == 2:
        check()
    elif sys.argv[1:2] == ['next-patch'] and len(sys.argv) == 2:
        print(next_patch())
    elif sys.argv[1:2] == ['set'] and len(sys.argv) == 3:
        set_version(sys.argv[2])
    else:
        raise SystemExit('Usage: version.py check | next-patch | set X.Y.Z')
