#!/usr/bin/env python3
"""Check a merge into main or release/** before it is pushed.

Runs prepush, DS approval over the merged range, the checks PR CI selects for the changed
paths (ci-changes.py categories + ci_policy.rust_jobs), the stub E2E modules of the changed
features (ci_e2e_cover.py), plus the pane motion smoke on macOS.
A pass is recorded per (target tree, merged tree) and per change, in the Git common directory.
"""
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tempfile
import time

import prepush

ROOT, RUST = prepush.ROOT, prepush.RUST
NEXTEST = ['cargo', 'nextest', '--config-file', str(ROOT / '.config/nextest.toml'), 'run']
# No GITHUB_REF_NAME: it would differ from the agent build's and relink the agent.
E2E_ENV = dict(BUTLER_E2E_TIER='stub', BUTLER_E2E_PERF='0', BUTLER_PROMPT_MAIN_RECORD='0')
EMBEDDING_ASSETS = ('tokenizer.json', 'tokenizer_config.json', 'config.json', 'onnx/model_quantized.onnx')  # butler-e2e fixtures::EMBEDDING_ASSETS
# Isolated checks get a fresh HOME; keep the browser download in one temp location (ds-site.yml does the same).
BROWSERS = {'PLAYWRIGHT_BROWSERS_PATH': str(Path(tempfile.gettempdir()) / 'butler-premerge-playwright')}
SUBPATH = dict(BROWSERS, DS_SITE_BASE='/ds/')
UI = 'packages/butler-app/client/ui'
ELECTRON = 'packages/butler-app/client/electron'
# The browser pane moving in the real App. No CI job runs this smoke: it fails on hosted macOS runners and passes on
# a real Mac, so a macOS host runs it here when one of these inputs changes.
PANE_MOTION_INPUTS = (f'{ELECTRON}/browser/', f'{UI}/src/components/browser/',
                      *(f'{UI}/src/libs/design-system/blocks/{block}/' for block in (
                          'AdaptiveShell', 'BrowserPane', 'NativeViewSlot', 'PageCard', 'TitlebarShell')),
                      'tests/smoke/browser-split-motion-electron.ts', 'tests/support/browser-agent-app.ts',
                      'tests/support/browser-shell-acceptance.ts')
MOBILE = ROOT / 'packages/butler-mobile'
# Check definitions and repo scripts: a change to them, in this merge or on incoming main, never reuses a pass.
CHECK_INPUTS = ('.github/', '.githooks/', '.config/', 'scripts/')


def pane_motion_env():
    """What the smoke needs, resolved after the build steps ran."""
    target = Path(os.environ.get('CARGO_TARGET_DIR') or RUST / 'target')
    electron = prepush.output('node', '-p', f"require('./{ELECTRON}/node_modules/electron')")
    return {'BUTLER_NATIVE_AGENT_EXECUTABLE': str(target.resolve() / 'debug/butler-agent'),
            'BUTLER_SMOKE_ELECTRON_EXECUTABLE': electron, 'BUTLER_E2E_TIER': 'stub',
            'BUTLER_BROWSER_EVIDENCE': str(Path(tempfile.gettempdir()) / 'butler-premerge-pane-motion')}


# Local form of each PR fast job that prepush does not cover; the CI file is named per job.
# An env may be a function, called just before its command.
JOB_COMMANDS = {
    'shellcheck': [  # rust-quality.yml shellcheck
        ('shellcheck', ROOT, ['shellcheck', *sorted(p.relative_to(ROOT).as_posix()
                                                    for p in (ROOT / 'deploy/macos').glob('*.sh'))], None)],
    'linux-archive': [],  # selected only so the stub E2E below runs when Rust changes
    'ui': [  # bun-checks.yml
        ('bun install', ROOT, ['bun', 'install', '--frozen-lockfile'], None),
        ('bun lint', ROOT, ['bun', 'run', 'lint'], None),
        ('bun typecheck', ROOT, ['bun', 'run', 'typecheck'], None)],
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
        ('mobile tokens', ROOT, ['packages/butler-mobile/scripts/tokens.sh', '--check'], None)],
    'pane-motion': [  # no CI job; see PANE_MOTION_INPUTS
        ('bun install', ROOT, ['bun', 'install', '--frozen-lockfile'], None),
        ('Electron install', ROOT, ['node', f'{ELECTRON}/node_modules/electron/install.js'], None),
        ('App UI build', ROOT, ['bun', 'run', 'app:ui:build'], None),
        ('agent build', RUST, ['cargo', 'build', '--locked', '-p', 'butler-agent'], None),
        ('pane motion smoke', ROOT, ['bun', 'tests/smoke/browser-split-motion-electron.ts'], pane_motion_env)],
}

# Linux jobs also run on macOS hosts. A macos job runs only on macOS.
JOB_OS = {'shellcheck': 'linux', 'linux-archive': 'linux',
          'ui': 'linux', 'ds': 'linux', 'mobile': 'linux', 'pane-motion': 'macos'}


def protected(branch):
    return branch == 'main' or branch.startswith('release/')


def ci_changes():
    spec = importlib.util.spec_from_file_location('ci_changes', ROOT / '.github/scripts/ci-changes.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def selected_jobs(paths, windows=prepush.HOST_IS_WINDOWS):
    """PR fast jobs plus the pane motion smoke for these paths and host OS, in JOB_COMMANDS order."""
    changes = ci_changes()
    required, _ = changes.mapped(paths, 'pull_request')
    outputs = {group: str(group in required).lower() for group in changes.GROUPS}
    outputs.update(tier='smoke', macos='false')
    jobs = changes.rust_jobs(outputs, 'pull_request')
    jobs['pane-motion'] = any(path.startswith(PANE_MOTION_INPUTS) for path in paths)
    selected = []
    for name in JOB_COMMANDS:
        if not jobs.get(name):
            continue
        if (JOB_OS[name] == 'windows') != windows or (JOB_OS[name] == 'macos' and sys.platform != 'darwin'):
            print(f'premerge: skip {name} (it does not run on this host)', flush=True)
            continue
        selected.append(name)
    return selected


def e2e_modules(paths):
    """The stub E2E modules to run, and the changed path behind each choice."""
    import ci_e2e_cover
    selected = ci_e2e_cover.select(paths)
    return sorted(set().union(*selected.values())), selected


def e2e_command(modules):
    """The stub E2E of these modules, filtered as .github/actions/e2e-stub does."""
    import ci_tool_path
    expression = (f'({ci_tool_path.filterset(modules)}) and package(=butler-e2e) and '
                  'not test(/(^|::)perf_/)')
    targets = [arg for name in ci_tool_path.binaries(modules) for arg in ('--test', name)]
    # binaries() proves every module exists; its tests may still all be perf_* or for another OS.
    return NEXTEST + ['--locked', '--no-fail-fast', '--retries', '2', '--no-tests=warn', '-p', 'butler-e2e',
                      *targets, '-E', expression]


def missing_tools(paths, jobs, modules):
    """Every tool the selected checks call, cargo-nextest included, that this host lacks."""
    commands = [command for job in jobs for _, _, command, _ in JOB_COMMANDS[job]]
    no_assets = False
    if 'linux-archive' in jobs and modules:
        commands.append(e2e_command(modules))
        assets = os.environ.get('BUTLER_E2E_EMBEDDING_ASSETS', '')
        no_assets = not assets or not all((Path(assets) / name).is_file() for name in EMBEDDING_ASSETS)
    # Repository scripts (a path, not a command name) come with the checkout.
    tools = prepush.required_tools(prepush.selection(paths)).union(
        str(command[0]) for command in commands if '/' not in str(command[0]))
    if any(command[:2] == ['cargo', 'nextest'] for command in commands):
        tools.add('cargo-nextest')
    if 'cargo' in tools and not os.environ.get('CMAKE'):
        tools.add('cmake')
    return sorted(tool for tool in tools if not shutil.which(tool)) + (['BUTLER_E2E_EMBEDDING_ASSETS'] if no_assets else [])


def use_build_config():
    """CI's -j 8; the checkout's own target if built, else BUTLER_PREMERGE_TARGET; inputs newer than a shared target's units."""
    os.environ['CARGO_BUILD_JOBS'] = '8'  # rust-archive.yml: cargo build -j 8
    own = Path(os.environ.get('CARGO_TARGET_DIR') or RUST / 'target')
    if own.resolve().is_relative_to(ROOT.resolve()) and own.is_dir():
        os.environ['CARGO_TARGET_DIR'] = str(own)
        return
    if os.environ.get('BUTLER_PREMERGE_TARGET'):
        os.environ['CARGO_TARGET_DIR'] = os.environ['BUTLER_PREMERGE_TARGET']
    if not os.environ.get('CARGO_TARGET_DIR'):
        return
    # Another worktree may have built newer units there since these files were checked out.
    import ci_rust_inputs
    root = prepush.ROOT
    names = prepush.output('git', 'ls-files', '-z', '--', 'packages/butler-agent/rust',
                           *sorted(ci_rust_inputs.external_inputs(str(root)))).split('\0')
    now = time.time()
    for name in filter(None, names):
        os.utime(root / name, (now, now))


def tree(rev):
    return prepush.output('git', 'rev-parse', rev + '^{tree}')


def stamp_path(base, tip):
    common = Path(prepush.output('git', 'rev-parse', '--path-format=absolute', '--git-common-dir'))
    return common / 'premerge' / f'{tree(base)}-{tree(tip)}'


def change_id(base, tip):
    """What the merge changes: each changed path with its old and new blob and mode."""
    raw = prepush.output('git', 'diff', '--raw', '--no-renames', '--no-abbrev', '-z', base, tip)
    return hashlib.sha256(raw.encode()).hexdigest()


def record_path(base, tip):
    return stamp_path(base, tip).parent / f'change-{change_id(base, tip)}.json'


def categories(paths):
    """ci-changes.py PR categories of these paths, sorted."""
    changes = ci_changes()
    required, _ = changes.mapped(paths, 'pull_request')
    return sorted(required)


def reusable(record, branch, paths, incoming):
    """A pass of this same change on an older base still holds for branch."""
    selected = categories(paths)
    return (record.get('branch') == branch and record.get('categories') == selected
            and not any(path.startswith(CHECK_INPUTS) for path in [*paths, *incoming])
            and not set(selected) & set(categories(incoming)))


def reused(base, tip, branch, paths):
    """Whether a recorded pass of this change on an ancestor of base can stand."""
    try:
        record = json.loads(record_path(base, tip).read_text())
        old = record['base']
        if prepush.git_optional('merge-base', '--is-ancestor', old, base) is None:
            return False
        _, incoming = prepush.changed_paths(old, base)
        if not reusable(record, branch, paths, incoming):
            return False
    except (OSError, ValueError, KeyError, TypeError, AttributeError, subprocess.CalledProcessError):
        return False
    print(f'premerge: PASS (same change passed on {old[:12]}; {len(incoming)} incoming paths touch '
          f'none of: {", ".join(record["categories"]) or "no CI categories"})', flush=True)
    return True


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
    _, paths = prepush.changed_paths(base, tip)
    if reused(base, tip, branch, paths):
        # Commit messages change on a re-merge; the DS approval trailer is checked again.
        return 0 if prepush.run('ds-approval', ['python3', '.github/scripts/ds-approval.py',
                                                '--range', f'{base}..{tip}']) else 1
    started = time.monotonic()
    jobs = selected_jobs(paths)
    modules, reasons = e2e_modules(paths)
    print(f'premerge: selected {", ".join(jobs) or "no jobs"}', flush=True)
    missing = missing_tools(paths, jobs, modules)
    if missing:
        print(f'premerge: FAIL: missing {", ".join(missing)}; a merge into {branch} runs every '
              'selected check: install them or merge on a host that has them', file=sys.stderr)
        return 1
    lock = shlex.split(os.environ.get('BUTLER_PREMERGE_LOCK', ''))
    if lock:
        # One lock around every check, so no other premerge builds in the target meanwhile.
        print(f'premerge: waiting for {shlex.join(lock)}', flush=True)
        return subprocess.call([*lock, sys.executable, str(Path(__file__).resolve()),
                                '--check', base, tip, branch], env={**os.environ, 'BUTLER_PREMERGE_LOCK': ''})
    use_build_config()
    prepush.MISSING_TOOLS.clear()
    success = prepush.check_range(base, tip, branch) == 0
    success = prepush.run('ds-approval', ['python3', '.github/scripts/ds-approval.py',
                                          '--range', f'{base}..{tip}']) and success
    for job in jobs:
        for label, cwd, command, env in JOB_COMMANDS[job]:
            if not prepush.run(label, command, cwd, env() if callable(env) else env):
                success = False
                break
    if 'linux-archive' in jobs and modules:
        for path, names in reasons.items():
            print(f'premerge: stub E2E for {path}: {", ".join(sorted(names))}', flush=True)
        success = prepush.run('changed-feature stub E2E', e2e_command(modules), RUST, E2E_ENV) and success
    if prepush.MISSING_TOOLS:
        print(f'premerge: missing {", ".join(sorted(prepush.MISSING_TOOLS))}; a merge into {branch} '
              'runs every selected check: install it or merge on a host that has it', file=sys.stderr)
        success = False
    if success:
        stamp.parent.mkdir(exist_ok=True)
        stamp.write_text(tip + '\n')
        record_path(base, tip).write_text(json.dumps(
            {'branch': branch, 'base': base, 'categories': categories(paths)}) + '\n')
    print(f'premerge: {"PASS" if success else "FAIL"} in {time.monotonic() - started:.2f}s', flush=True)
    return 0 if success else 1


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--hook', action='store_true', help='read pre-push ref updates from stdin')
    parser.add_argument('--target', default='main', help='main or release/<v> (without --hook)')
    parser.add_argument('--check', nargs=3, metavar=('BASE', 'TIP', 'BRANCH'), help=argparse.SUPPRESS)
    parser.add_argument('remote', nargs='?', default='origin')
    parser.add_argument('remote_url', nargs='?')
    args = parser.parse_args(sys.argv[1:] if argv is None else argv)
    if args.check:
        return check_target(*args.check)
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
