#!/usr/bin/env python3
"""Check a merge into main or release/** before it is pushed.

Runs prepush, DS approval over the merged range, and the tests and stub E2E that
PR CI selects for the changed paths (ci-changes.py categories + ci_policy.rust_jobs).
A pass is recorded per (target tree, merged tree) in the Git common directory.
"""
import argparse
import importlib.util
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

import prepush

ROOT, RUST = prepush.ROOT, prepush.RUST
NEXTEST = ['cargo', 'nextest', '--config-file', str(ROOT / '.config/nextest.toml'), 'run']
# rust-archive.yml builds PRs with this synthetic ref; it is a fixture, not a product version.
PR_BUILD = {'GITHUB_REF_NAME': 'v0.1.0-preview.99'}
E2E_ENV = dict(PR_BUILD, BUTLER_E2E_TIER='stub', BUTLER_E2E_PERF='0', BUTLER_PROMPT_MAIN_RECORD='0')
# Isolated checks get a fresh HOME; keep the browser download in one temp location (ds-site.yml does the same).
BROWSERS = {'PLAYWRIGHT_BROWSERS_PATH': str(Path(tempfile.gettempdir()) / 'butler-premerge-playwright')}
SUBPATH = dict(BROWSERS, DS_SITE_BASE='/ds/')
UI = 'packages/butler-app/client/ui'
MOBILE = ROOT / 'packages/butler-mobile'
# Local form of each PR fast job that prepush does not cover; the CI file is named per job.
JOB_COMMANDS = {
    'ci-invariants': [  # rust-quality.yml ci-invariants
        ('ci-invariants', ROOT, ['python3', '.github/scripts/test-ci-invariants.py', '--policy'], None)],
    'shellcheck': [  # rust-quality.yml shellcheck
        ('shellcheck', ROOT, ['shellcheck', *sorted(p.relative_to(ROOT).as_posix()
                                                    for p in (ROOT / 'deploy/macos').glob('*.sh'))], None),
        ('macOS policy selftest', ROOT, ['deploy/macos/policy-selftest.sh'], None)],
    'linux-archive': [  # rust-archive.yml "Run PR workspace smoke in the build VM"
        ('workspace tests', RUST, NEXTEST + ['--workspace', '--all-targets', '--locked',
                                             '-E', 'not package(=butler-e2e)', '--no-fail-fast', '--retries', '2'], PR_BUILD)],
    'windows-smoke': [  # windows-preview-smoke.yml "Platform and portable crate tests"
        ('Windows crate tests', RUST, ['cargo', 'test', '--locked', '--target', prepush.WINDOWS,
                                      '-p', 'butler-platform', '-p', 'butler-core', '-p', 'butler-models'], None)],
    'ui': [  # bun-unit.yml fast-unit
        ('bun install', ROOT, ['bun', 'install', '--frozen-lockfile'], None),
        ('bun fast units', ROOT, ['bun', 'run', 'test:unit:fast'], None),
        ('bun UI tests', ROOT, ['bun', 'run', 'test:ui'], None)],
    'ds': [  # ds-site.yml build
        ('DS install', ROOT, ['bun', 'install', '--frozen-lockfile', '--ignore-scripts'], None),
        ('DS build', ROOT, ['npm', '--prefix', UI, 'run', 'build:ds-site'], None),
        ('DS leak check', ROOT, ['bun', 'run', 'tests/smoke/ds-site-leak-check.ts'], None),
        ('DS fonts', ROOT, ['bun', 'run', 'tests/smoke/font-assets-check.ts', UI + '/dist-ds-site'], None),
        ('Playwright Chromium', ROOT, ['bunx', 'playwright', 'install', 'chromium'], BROWSERS),
        ('DS smoke', ROOT, ['bun', 'run', 'tests/smoke/ds-site-smoke.ts'], BROWSERS),
        ('DS build /ds/', ROOT, ['npm', '--prefix', UI, 'run', 'build:ds-site:ds'], None),
        ('DS leak check /ds/', ROOT, ['bun', 'run', 'tests/smoke/ds-site-leak-check.ts', UI + '/dist-ds-site-ds'], None),
        ('DS fonts /ds/', ROOT, ['bun', 'run', 'tests/smoke/font-assets-check.ts', UI + '/dist-ds-site-ds'], SUBPATH),
        ('DS smoke /ds/', ROOT, ['bun', 'run', 'tests/smoke/ds-site-smoke.ts'], SUBPATH)],
    'mobile': [  # rust-quality.yml mobile
        ('mobile install', MOBILE, ['bun', 'install', '--frozen-lockfile'], None),
        ('mobile typecheck', MOBILE, ['bun', 'run', 'typecheck'], None),
        ('mobile tests', MOBILE, ['bun', 'test', 'src'], None),
        ('mobile tokens', ROOT, ['packages/butler-mobile/scripts/tokens.sh', '--check'], None)],
}
# OS each job runs on in CI. macOS hosts run the linux jobs as before (macos-tests runs the same
# workspace tests on main); a Windows host runs only the windows ones.
JOB_OS = {'ci-invariants': 'linux', 'shellcheck': 'linux', 'linux-archive': 'linux',
          'windows-smoke': 'windows', 'ui': 'linux', 'ds': 'linux', 'mobile': 'linux'}


def protected(branch):
    return branch == 'main' or branch.startswith('release/')


def ci_changes():
    spec = importlib.util.spec_from_file_location('ci_changes', ROOT / '.github/scripts/ci-changes.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def selected_jobs(paths, windows=prepush.HOST_IS_WINDOWS):
    """PR fast jobs CI would run for these paths on this host's OS, in JOB_COMMANDS order."""
    changes = ci_changes()
    required = set().union(*(changes.categories(path, 'pull_request') for path in paths))
    outputs = {group: str(group in required).lower() for group in changes.GROUPS}
    outputs.update(tier='smoke', macos='false')
    jobs = changes.rust_jobs(outputs, 'pull_request')
    # windows-preview-smoke runs these crate tests on Windows wherever Rust CI runs.
    jobs['windows-smoke'] = jobs['linux-archive']
    selected = []
    for name in JOB_COMMANDS:
        if not jobs.get(name):
            continue
        if (JOB_OS[name] == 'windows') != windows:
            print(f'premerge: skip {name} (CI runs it on {JOB_OS[name]} only)', flush=True)
            continue
        selected.append(name)
    return selected


def tool_path(paths):
    import ci_tool_path
    return any(map(ci_tool_path.selected, paths))


def e2e_command():
    """The tool-call path stub E2E set, filtered as .github/actions/e2e-stub does."""
    import ci_tool_path
    expression = (f'(({ci_tool_path.filterset()}) and package(=butler-e2e) and '
                  'not test(idle_disk_writes_and_cpu_stay_bounded)) and not test(/(^|::)perf_/)')
    return NEXTEST + ['--locked', '--no-fail-fast', '--retries', '2', '--workspace', '--all-targets',
                      '-E', expression]


def missing_tools(paths, jobs):
    """Every tool the selected checks call, cargo-nextest included, that this host lacks."""
    commands = [command for job in jobs for _, _, command, _ in JOB_COMMANDS[job]]
    if 'linux-archive' in jobs and tool_path(paths):
        commands.append(e2e_command())
    # Repository scripts (a path, not a command name) come with the checkout.
    tools = prepush.required_tools(prepush.selection(paths)).union(
        str(command[0]) for command in commands if '/' not in str(command[0]))
    if any(command[:2] == ['cargo', 'nextest'] for command in commands):
        tools.add('cargo-nextest')
    return sorted(tool for tool in tools if not shutil.which(tool))


def tree(rev):
    return prepush.output('git', 'rev-parse', rev + '^{tree}')


def stamp_path(base, tip):
    common = Path(prepush.output('git', 'rev-parse', '--path-format=absolute', '--git-common-dir'))
    return common / 'premerge' / f'{tree(base)}-{tree(tip)}'


def check_target(base, tip, branch):
    if not base or prepush.git_optional('merge-base', '--is-ancestor', base, tip) is None:
        print(f'premerge: {branch} has commits this push lacks; run `git fetch origin` and '
              f'recreate the merge on origin/{branch}', file=sys.stderr)
        return 1
    if (prepush.output('git', 'status', '--porcelain', '--untracked-files=no')
            or tree('HEAD') != tree(tip)):
        print('premerge: check out the pushed commit with no uncommitted changes; '
              'checks run on the working tree', file=sys.stderr)
        return 1
    stamp = stamp_path(base, tip)
    if stamp.exists():
        print(f'premerge: PASS (already passed for this content: {stamp.name})', flush=True)
        return 0
    started = time.monotonic()
    _, paths = prepush.changed_paths(base, tip)
    jobs = selected_jobs(paths)
    print(f'premerge: selected {", ".join(jobs) or "no test jobs"}', flush=True)
    missing = missing_tools(paths, jobs)
    if missing:
        print(f'premerge: FAIL: missing {", ".join(missing)}; a merge into {branch} runs every '
              'selected check: install them or merge on a host that has them', file=sys.stderr)
        return 1
    prepush.MISSING_TOOLS.clear()
    success = prepush.check_range(base, tip, branch) == 0
    success = prepush.run('ds-approval', ['python3', '.github/scripts/ds-approval.py',
                                          '--range', f'{base}..{tip}']) and success
    for job in jobs:
        for label, cwd, command, env in JOB_COMMANDS[job]:
            success = prepush.run(label, command, cwd, env) and success
    if 'linux-archive' in jobs and tool_path(paths):
        success = prepush.run('tool-call path stub E2E', e2e_command(), RUST, E2E_ENV) and success
    if prepush.MISSING_TOOLS:
        print(f'premerge: missing {", ".join(sorted(prepush.MISSING_TOOLS))}; a merge into {branch} '
              'runs every selected check: install it or merge on a host that has it', file=sys.stderr)
        success = False
    if success:
        stamp.parent.mkdir(exist_ok=True)
        stamp.write_text(tip + '\n')
    print(f'premerge: {"PASS" if success else "FAIL"} in {time.monotonic() - started:.2f}s', flush=True)
    return 0 if success else 1


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--hook', action='store_true', help='read pre-push ref updates from stdin')
    parser.add_argument('--target', default='main', help='main or release/<v> (without --hook)')
    parser.add_argument('remote', nargs='?', default='origin')
    parser.add_argument('remote_url', nargs='?')
    args = parser.parse_args(sys.argv[1:] if argv is None else argv)
    if args.hook:
        ranges = prepush.push_ranges(sys.stdin, args.remote)
        if not ranges:
            print('prepush: no branch updates; no checks')
        results = [(check_target if protected(branch) else prepush.check_range)(base, tip, branch)
                   for base, tip, branch in ranges]
        return 0 if all(result == 0 for result in results) else 1
    if not protected(args.target):
        parser.error('--target must be main or release/<version>')
    prepush.output('git', 'fetch', '--quiet', args.remote, args.target)
    return check_target(prepush.output('git', 'rev-parse', f'{args.remote}/{args.target}'),
                        prepush.output('git', 'rev-parse', 'HEAD'), args.target)


if __name__ == '__main__':
    try:
        sys.exit(main())
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f'premerge: {error}')
