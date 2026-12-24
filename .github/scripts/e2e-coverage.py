#!/usr/bin/env python3
"""Measure stub E2E file coverage from a clean checkout on the Linux x64 build host."""
from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import threading

import ci_e2e_cover
import ci_tool_path
import premerge

ROOT, RUST = premerge.ROOT, premerge.RUST
TARGET = RUST / 'target' / 'e2e-coverage'
# Each finished module is appended here, outside the deleted target, so a rerun resumes.
PARTIAL = RUST / 'target' / 'e2e-coverage-partial.jsonl'


def llvm_tools():
    if (platform.system(), platform.machine()) != ('Linux', 'x86_64'):
        raise SystemExit('e2e-coverage requires a Linux x64 build host')
    sysroot = Path(subprocess.check_output(['rustc', '--print', 'sysroot'], text=True).strip())
    version = subprocess.check_output(['rustc', '-vV'], text=True)
    host = next(line.split()[1] for line in version.splitlines() if line.startswith('host: '))
    tools = [sysroot / 'lib' / 'rustlib' / host / 'bin' / name for name in ('llvm-profdata', 'llvm-cov')]
    if not all(tool.is_file() for tool in tools):
        raise SystemExit('Missing llvm-profdata or llvm-cov; run rustup component add llvm-tools')
    return tools


def covered_files(tools, profiles, objects, env):
    """Repository Rust files with a covered line, or None when no profile is valid."""
    profdata, cov = tools
    merged = profiles / 'merged.profdata'
    # A process killed mid-write leaves a corrupt profile; measure from the valid ones.
    if subprocess.call([profdata, 'merge', '-sparse', '--failure-mode=all',
                        *sorted(profiles.glob('*.profraw')), '-o', merged], cwd=RUST, env=env):
        return None
    coverage = json.loads(subprocess.check_output(
        [cov, 'export', '-summary-only', '-instr-profile', merged, *objects], cwd=RUST, env=env))
    files = set()
    for entry in coverage['data'][0]['files']:
        path = Path(os.path.normpath(entry['filename']))
        if entry['summary']['lines']['covered'] > 0 and path.is_relative_to(ROOT) and not path.is_relative_to(TARGET):
            relative = path.relative_to(ROOT).as_posix()
            if relative.startswith(ci_tool_path.RUST + '/'):
                files.add(relative)
    return files


def resumed(commit):
    done = {}
    if PARTIAL.exists():
        for line in PARTIAL.read_text().splitlines():
            record = json.loads(line)
            if record['commit'] == commit:
                done[record['module']] = (set(record['files']), record['status'])
    return done


def main():
    tools = llvm_tools()
    try:
        assets = os.environ.get('BUTLER_E2E_EMBEDDING_ASSETS')
        if not assets or not all((Path(assets) / name).is_file() for name in premerge.EMBEDDING_ASSETS):
            raise SystemExit('Set BUTLER_E2E_EMBEDDING_ASSETS to the directory with the pinned embedding assets')
        # %4m merges every process of one binary into a pool of 4 files, so profiles stay small.
        env = {**os.environ, **premerge.E2E_ENV, 'CARGO_TARGET_DIR': str(TARGET),
               'RUSTFLAGS': (os.environ.get('RUSTFLAGS', '') + ' -C instrument-coverage').strip(),
               'LLVM_PROFILE_FILE': str(TARGET / 'build-profiles' / '%4m.profraw')}
        inventory = json.loads(subprocess.check_output(
            ['cargo', 'nextest', 'list', '--locked', '-p', 'butler-e2e', '--message-format', 'json',
             '-E', premerge.e2e_command(sorted(set().union(*ci_tool_path.targets().values())))[-1]], cwd=RUST, env=env))
        modules = sorted({name.split('::', 1)[0] for suite in inventory['rust-suites'].values()
                          if suite['binary-name'].startswith('e2e_')
                          for name, case in suite['testcases'].items()
                          if case['filter-match']['status'] == 'matches'})
        commit = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=ROOT, text=True).strip()
        done = resumed(commit)
        lock = threading.Lock()

        def measure(module):
            if module in done:
                return done[module]
            profiles = TARGET / 'profiles' / module
            shutil.rmtree(profiles, ignore_errors=True)
            profiles.mkdir(parents=True)
            status = subprocess.call(
                premerge.NEXTEST + ['--locked', '--no-fail-fast', '-p', 'butler-e2e',
                                   '-E', premerge.e2e_command([module])[-1]], cwd=RUST,
                env={**env, 'LLVM_PROFILE_FILE': str(profiles / '%4m.profraw')})
            # Listed after the run: `nextest list` builds only the test binaries, not the agent they start.
            debug = TARGET / 'debug'
            objects = [arg for binary in sorted(debug.iterdir()) +
                       sorted(p for p in (debug / 'deps').glob('e2e_*') if '.' not in p.name)
                       if binary.is_file() and os.access(binary, os.X_OK) for arg in ('-object', binary)]
            files = covered_files(tools, profiles, objects, env)
            if files is None:
                files, status = set(), status or 'no valid profile'
            shutil.rmtree(profiles)
            # A child started with a cleared environment writes default_*.profraw into its working directory.
            strays = [p for d in (RUST, RUST / 'crates' / 'butler-e2e') for p in d.glob('default_*.profraw')]
            for stray in strays:
                stray.unlink(missing_ok=True)
            print(f'{module}: {len(files)} files, exit {status}, {len(strays)} stray profiles', flush=True)
            with lock, PARTIAL.open('a') as output:
                output.write(json.dumps({'commit': commit, 'module': module,
                                         'files': sorted(files), 'status': status}) + '\n')
            return files, status

        # Tests mostly wait on processes and I/O; four modules at once keep the host busy.
        with ThreadPoolExecutor(max_workers=4) as pool:
            results = list(pool.map(measure, modules))
        masks = {}
        for index, (files, _) in enumerate(results):
            for path in files:
                masks[path] = masks.get(path, 0) | (1 << index)
        # A module that failed or left no valid profile: its recorded files may be incomplete.
        unmeasured = [module for module, (_, status) in zip(modules, results) if status]
        data = {'commit': commit, 'modules': modules, 'unmeasured': unmeasured,
                'files': {p: format(m, 'x') for p, m in masks.items()}}
        ci_e2e_cover.MAP.write_text(json.dumps(data, indent=0, sort_keys=True) + '\n')
        PARTIAL.unlink()
        print(f'Unmeasured modules ({len(unmeasured)}): ' + (', '.join(unmeasured) or 'none'))
    finally:
        shutil.rmtree(TARGET, ignore_errors=True)


if __name__ == '__main__':
    main()
