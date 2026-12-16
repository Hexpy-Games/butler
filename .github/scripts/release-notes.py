#!/usr/bin/env python3
"""Check a release's notes against its uploaded assets, then set them on the release."""
import json
from pathlib import Path
import re
import subprocess
import sys


SECTIONS = ('New', 'Improved', 'Fixed', 'Known issues', '기능 추가', '개선', '버그 수정', '알려진 이슈')
DOWNLOAD = '다운로드 / Download'


def notes_file(tag):
    path = Path(f'.github/releases/{tag}.md')
    if not path.is_file() and re.fullmatch(r'v\d+\.\d+\.\d+-preview\..+', tag):
        path = Path(f'.github/releases/{tag.split("-preview.")[0]}-preview.md')
    return path


def problems(tag, body, assets):
    if not body.strip():
        return ['the release notes are empty']
    linked = re.findall(rf'/releases/download/{re.escape(tag)}/([^)\s]+)', body)
    errors = [f'the notes link {name}, which is not a release asset' for name in linked if name not in assets]
    installer = f'ButlerSetup-{tag[1:]}-x64.exe'
    if installer not in linked:
        errors.append(f'the download table has no Windows installer row ({installer})')
    if 'SmartScreen' not in body:
        errors.append('the notes do not mention the Windows SmartScreen warning')
    if re.search(r'[가-힣]', body.split('\n---\n')[0]):
        errors.append('the Korean notes come before the English notes')
    errors += [f'the heading "{h}" is not one of {", ".join(SECTIONS)}'
               for h in re.findall(r'^#+[ \t]*(.*?)[ \t]*$', body, re.M) if h not in SECTIONS + (DOWNLOAD,)]
    return errors


if __name__ == '__main__':
    tag = sys.argv[1]
    path = notes_file(tag)
    body = path.read_text() if path.is_file() else ''
    assets = set(json.loads(subprocess.check_output(
        ['gh', 'release', 'view', tag, '--json', 'assets', '--jq', '[.assets[].name]'], text=True)))
    errors = problems(tag, body, assets)
    if errors:
        for error in errors:
            print(f'::error::{path}: {error}')
        sys.exit(1)
    subprocess.check_call(['gh', 'release', 'edit', tag, '--notes-file', str(path)])
