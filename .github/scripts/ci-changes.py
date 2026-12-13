#!/usr/bin/env python3
"""Select smoke/integration checks and reuse proven identical inputs."""
import fnmatch
import hashlib
import json
import os
import re
from pathlib import Path
import subprocess
import sys
import tempfile

# Also importable by pure-logic tests loaded from an absolute file path.
sys.path.insert(0, str(Path(__file__).resolve().parent))
from ci_policy import CI_TEST_INPUTS, rust_jobs, windows_preview_jobs
import ci_parts
import ci_rust_inputs
import ci_runtime_crates
import ci_tool_path
import ci_canon_online_path
import ci_receipts
import ci_shell
from ci_main_baseline import latest_main_run
from ci_path_map import *  # noqa: F403 (GROUPS, CI_CONSUMERS, ...)
from urllib.parse import urlencode


class UnmappedPath(ValueError):
    def __init__(self, path):
        super().__init__(f'{path}: no CI mapping; add it to .github/scripts/ci_path_map.py')


def matches(path, patterns):
    return any(fnmatch.fnmatchcase(path, pattern) for pattern in patterns)


def github_categories(path):
    if path == '.github/workflows/shell.yml':
        return {'shell'}
    if path.endswith('.md') or path.startswith('.github/releases/'):
        return set()
    # This orchestrator owns all groups, unlike the reusable rust-* jobs.
    if path == '.github/workflows/rust-quality.yml':
        return set(GROUPS) - {'shell'}
    groups = {group for consumers, patterns in CI_CONSUMERS
              if matches(path, patterns) for group in consumers}
    if not groups and not matches(path, CI_LINT_ONLY):
        raise UnmappedPath(path)
    return groups | {'workflows'}  # Lint and ci-invariants read every CI input.


def categories(path, event=None):
    if path.startswith('packages/butler-shell/tools/ds-tokens/'):
        return {'shell', 'mobile'}
    if path.startswith('packages/butler-shell/'):
        return {'shell'}
    if path.startswith('packages/butler-mobile/'):
        return {'mobile'}
    if path.startswith('.github/'):
        return github_categories(path)
    if path in ('scripts/premerge', 'scripts/prepush', '.gitattributes') or path.startswith('.githooks/'):
        return {'workflows'}
    if matches(path, NO_CHECKS):
        return set()
    notice = re.match(r'^(licen[cs]e|copying|notice|copyright)([._-]|$)', Path(path).name, re.I)
    license_input = path in LICENSE_INPUTS or bool(notice)
    external_rust = ci_rust_inputs.consumes(path, Path(__file__).resolve().parents[2])
    runtime_markdown = (path.startswith('packages/butler-agent/resources/') or
                        (path.startswith('packages/butler-agent/rust/') and '/crates/' in path and '/docs/' not in path)) and not path.endswith('/README.md')
    # Repository and CI lint is unconditional in rust-quality.yml, including docs-only PRs.
    if path.endswith('.md') and not runtime_markdown and not license_input and not external_rust:
        return set()
    result = set()
    rust = external_rust or path.startswith(('packages/butler-agent/rust/', 'packages/butler-agent/resources/', '.cargo/', '.config/', 'third_party/')) or matches(path, ('Cargo.*', '**/Cargo.toml', '**/Cargo.lock', 'rust-toolchain*'))
    package = matches(path, PACKAGING)
    shared = matches(path, SHARED)
    ui = path.startswith(('packages/butler-app/client/', 'packages/butler-i18n/'))
    if rust or path == 'VERSION':
        result.add('rust')
    if (rust and not matches(path, RUST_TEST_ONLY) and
            (event != 'pull_request' or matches(path, PR_PACKAGING))) or package or path == 'VERSION':
        result.update(('package', 'install', 'linux-package'))
    bun_source = path.startswith('packages/') and not path.startswith('packages/butler-agent/rust/') and path.endswith(('.ts', '.tsx', '.js', '.jsx', '.mjs'))
    manifest = path.startswith('packages/') and path.endswith('/package.json')
    if ui or shared or bun_source or manifest or path.startswith(('tests/', 'tools/')) or (path.startswith('packages/') and not rust and not package):
        result.add('ui')
    # DS showcase/config/smoke imports can reach any UI-check input. Retain the
    # conservative UI implication until its complete input graph is selected.
    if 'ui' in result:
        result.add('ds')
    if license_input or matches(path, ('*.lock', '*.lockb', '*-lock.json', 'Cargo.lock', 'Cargo.toml', '**/Cargo.toml', '**/package.json', 'deploy/licenses/*', '**/licenses/*', 'LICENSE*')):
        result.add('licenses')
    if matches(path, SIGNING):
        result.add('signing')
    if matches(path, CI_TEST_INPUTS):
        result.add('workflows')
    # Unknown executable/configuration inputs fail, rather than silently
    # leaving a new package or tool untested. Assets/readme are product assets.
    if not result and not path.startswith('assets/readme/'):
        raise UnmappedPath(path)
    if path.startswith('packages/butler-agent/rust/tools/source-check/'):
        result.add('shell')
    if path == MOBILE_TOKENS_SOURCE:
        result.add('mobile')
    if path.startswith(('packages/butler-protocol/', 'packages/butler-i18n/')):
        result.add('mobile')  # packages/butler-mobile consumes both.
    return result


def windows_native(path):
    return matches(path, WINDOWS)


def windows_runtime(path, event=None):
    # Crates the Windows agent links, from the checked-in Cargo graph closure.
    return 'rust' in categories(path, event) and ci_runtime_crates.selects(path, ci_rust_inputs.consumes)


def command(*args):
    return subprocess.check_output(args, text=True).strip()


def changed(base, head='HEAD'):
    # Diff from the merge base so commits that reached the base branch after
    # this branch forked are not counted as this change's paths.
    try:
        base = command('git', 'merge-base', base, head)
    except subprocess.CalledProcessError:
        pass
    # --no-renames includes both removed and added paths; NUL handles any name.
    raw = subprocess.check_output(['git', 'diff', '--no-renames', '--name-only', '-z', base, head])
    return raw.decode().split('\0')[:-1]


def version_key(version):
    # A preview sorts before the stable release of the same number.
    major, minor, patch, preview = re.fullmatch(r'(\d+)\.(\d+)\.(\d+)(?:-preview\.(\d+))?', version).groups()
    return int(major), int(minor), int(patch), preview is None, int(preview or 0)


def release_base(candidate):
    """The highest release tag merged into HEAD below the candidate; never a full fallback."""
    tags = [tag for tag in command('git', 'tag', '--list', 'v*', '--merged', 'HEAD').split()
            if re.fullmatch(r'v\d+\.\d+\.\d+(-preview\.\d+)?', tag) and version_key(tag[1:]) < version_key(candidate)]
    if not tags:
        raise ValueError(f'No release tag below {candidate} is merged into HEAD')
    return max(tags, key=lambda tag: version_key(tag[1:]))


def hashes(base):
    digests = {group: hashlib.sha256(b'ci-inputs-v1') for group in GROUPS}
    raw = subprocess.check_output(['git', 'ls-tree', '-rz', 'HEAD'])
    for entry in raw.split(b'\0'):
        if not entry:
            continue
        path = entry.split(b'\t', 1)[1].decode()
        for group in categories(path):
            digests[group].update(entry + b'\0')
    return {group: digest.hexdigest() for group, digest in digests.items()}


trusted_run = ci_receipts.trusted_run


def api_items(path, key):
    pages = json.loads(command('gh', 'api', path, '--paginate', '--slurp'))
    return [item for page in pages for item in page[key]]


def previous(repository, pr, workflow, branch=None, base_ref=None, current_head=None):
    return ci_receipts.previous(repository, pr, workflow, branch, base_ref, api_items, current_head)


def tier():
    ref = os.environ.get('GITHUB_REF', '')
    integration = ref.startswith('refs/heads/release/') and os.environ['GITHUB_EVENT_NAME'] in ('push', 'workflow_dispatch')
    candidate = ref.removeprefix('refs/heads/release/') if integration else ''
    if integration and not re.fullmatch(r'\d+\.\d+\.\d+(-preview\.\d+)?', candidate):
        raise ValueError(f'Invalid release candidate: {candidate}')
    return ('integration' if integration else 'smoke'), candidate


def job_groups(workflow, integration=False):
    source = (Path(__file__).resolve().parents[1] / 'workflows' / workflow).read_text()
    match = re.search(r"groups: '([^']+)'", source)
    groups = json.loads(match[1]) if match else {}
    mapping = {name: {group for group, names in groups.items() if name in names}
               for names in groups.values() for name in names}
    for name, inputs in mapping.items():
        if integration and inputs & {'package', 'install', 'linux-package'}:
            inputs.update(('rust', 'ui'))
    dependencies = {}
    for block in re.split(r'(?=^  [a-z][a-z0-9-]*:\n)', source, flags=re.M):
        name = block.split(':', 1)[0].strip()
        needs = re.search(r'^    needs: (.+)$', block, re.M)
        if needs:
            dependencies[name] = re.findall(r'[a-z][a-z0-9-]*', needs[1])
    # Consumer input hashes include their producers' inputs, even when the
    # consumer does not itself compile/package those files.
    for _ in range(len(mapping)):
        for name, inputs in mapping.items():
            for dependency in dependencies.get(name, []):
                inputs.update(mapping.get(dependency, set()))
    return {name: sorted(inputs) for name, inputs in mapping.items()}


# Producer artifacts required when an unchanged producer is skipped. Rehydrate
# them in the changes workflow, so consumers use their existing artifact paths.
ARTIFACTS = {
    'linux-archive': ['rust-linux-x64'], 'macos-archive': ['rust-darwin-arm64'],
    'linux-arm64-archive': ['rust-linux-arm64'],
    'linux-perf-archive': ['perf-rust-linux-x64'],
    'macos-perf-archive': ['perf-rust-darwin-arm64'],
    'linux-arm64-perf-archive': ['perf-rust-linux-arm64'],
    'linux-native': ['agent-payload-linux-x64'],
    'macos-native': ['agent-payload-darwin-arm64'],
    'linux-arm64-native': ['agent-payload-linux-arm64'],
    'macos-updates': ['macos-update-agent-builds'],
    'install-x64': ['agent-linux-x64'], 'install-arm64': ['agent-linux-arm64'],
    'install-macos': ['agent-darwin-arm64'],
    'build': ['agent-windows-x64', 'windows-installer-preview'], 'stub': ['windows-e2e'],
    'release': ['windows-completed-installed'],
    'hosted': [f'windows-completed-{n}' for n in ('remote', 'recovery', 'data', 'basics', 'outputs')],
}


def integration_inputs(workflow, current, candidate):
    inputs = {name: hashlib.sha256(json.dumps([candidate, 'integration',
              [(group, current[group]) for group in groups]]).encode()).hexdigest()
              for name, groups in job_groups(workflow, integration=True).items()}
    if 'lint' in inputs:
        # Whitespace lint observes all changed paths, including documentation.
        inputs['lint'] = hashlib.sha256(json.dumps([candidate, 'integration',
                         command('git', 'rev-parse', 'HEAD^{tree}')]).encode()).hexdigest()
    return inputs


def candidate_inputs(workflow, current, candidate, selected, ui_mac):
    """Selected jobs' integration inputs; the ui digest also records whether its macOS part runs."""
    inputs = {name: digest for name, digest in integration_inputs(workflow, current, candidate).items() if selected.get(name)}
    if workflow == 'rust-quality.yml' and 'ui' in inputs:
        inputs['ui'] = hashlib.sha256(json.dumps([inputs['ui'], ui_mac]).encode()).hexdigest()
    return inputs


def ui_macos(event_name, required, paths, full):
    """The ui job's macOS host part follows package, signing and Bun macOS inputs on both tiers."""
    return event_name != 'pull_request' and (full or 'package' in required or 'signing' in required or
                                             any(matches(p, BUN_MACOS + SHARED) for p in paths))


def producer_artifacts(workflow, name):
    return ARTIFACTS.get(name, [])


def reuse_inputs(repository, pr, workflow, branch, current, job_inputs, receipts=None):
    reuse, job_reuse, seen = {}, {}, set()
    try:
        for receipt in (previous(repository, pr, workflow, branch) if receipts is None else receipts):
            if job_inputs:
                for name, digest in job_inputs.items():
                    # A later failure invalidates older passing results, even
                    # with identical inputs. Never rerun a flaky test to green.
                    if name in seen or receipt.get('job_inputs', {}).get(name) != digest:
                        continue
                    seen.add(name)
                    if (receipt.get('job_hashes', {}).get(name) == digest
                            and (pr is None or ci_receipts.passed_job(receipt, name))):
                        job_reuse[name] = receipt['run']
            else:
                for group, digest in current.items():
                    if receipt['hashes'].get(group) == digest:
                        reuse.setdefault(group, receipt['run'])
    except (subprocess.CalledProcessError, ValueError, OSError, KeyError, TypeError) as error:
        print(f'Reuse unavailable ({type(error).__name__}); unmatched checks will run.')
    return reuse, job_reuse


def main_base(workflow):
    """Include merges whose selecting workflow was superseded before completion."""
    try:
        # Only a green run proves its commit; a failed one never becomes the
        # baseline, so later pushes reselect (and keep failing) its checks.
        run = latest_main_run(workflow, os.environ['GITHUB_REPOSITORY'], command,
                              exclude_sha=os.environ.get('GITHUB_SHA'), conclusions=('success',))
        if run is None:
            return None
        base = run['head_sha']
        if not re.fullmatch(r'[0-9a-f]{40}', base):
            return None
        command('git', 'merge-base', '--is-ancestor', base, 'HEAD')
        return base
    except (subprocess.CalledProcessError, ValueError, OSError, KeyError, TypeError):
        print('Main baseline unavailable; all checks will run.')
    return None


def selection_base(event, workflow):
    if (os.environ['GITHUB_EVENT_NAME'] == 'push'
            and os.environ.get('GITHUB_REF') == 'refs/heads/main'):
        return main_base(workflow)
    return (event.get('pull_request', {}).get('base', {}).get('sha')
            or event.get('merge_group', {}).get('base_sha') or event.get('before'))


def plan(workflow, event_name, paths, required, full, label, level):
    """Path-selected jobs of both tiers; receipt reuse applies afterwards."""
    required = set(required)
    if workflow == 'windows-preview-smoke.yml':
        native = (full or label or any(windows_native(p) or windows_runtime(p, event_name) for p in paths) or
                  (event_name != 'pull_request' and 'rust' in required))
        # Windows stub receipts use the package group, including all Rust harness inputs.
        if native:
            required.add('package')
    outputs = {group: str(group in required).lower() for group in GROUPS}
    if workflow == 'rust-quality.yml':
        canon_online = full or any(ci_canon_online_path.selected(p) for p in paths)
        selected = rust_jobs(dict(outputs, tier=level, macos=str(full or any(matches(p, MACOS) for p in paths)).lower(),
                                  **{'canon-online': str(canon_online).lower()}), event_name)
        return required, selected | {'lint': level == 'smoke' or full or bool(paths)}
    if workflow == 'windows-preview-smoke.yml':
        return required, windows_preview_jobs(dict(outputs, tier=level, windows=str(native).lower(),
                                                   label=str(label).lower()), event_name)
    if workflow == 'e2e.yml':
        return required, {'e2e-live': full or 'rust' in required}
    return required, {name: any(group in required for group in groups) for name, groups in job_groups(workflow).items()}


def mapped(paths, event_name):
    """Groups and kept paths; a deleted path that no rule maps has no consumer left."""
    root = Path(__file__).resolve().parents[2]
    required, kept, deleted, unmapped = set(), [], [], []
    for path in paths:
        try:
            required |= categories(path, event_name)
            kept.append(path)
        except UnmappedPath as error:
            if os.path.lexists(root / path):
                unmapped.append(str(error))
            else:
                deleted.append(path)
    lines = (['Deleted unmapped paths (no consumer): ' + ', '.join(deleted)] if deleted else []) + (
        ['### Unmapped CI paths', '', *unmapped] if unmapped else [])
    if lines and os.environ.get('GITHUB_STEP_SUMMARY'):
        with open(os.environ['GITHUB_STEP_SUMMARY'], 'a') as output:
            output.write('\n'.join(lines) + '\n\n')
    if unmapped:
        print('\n'.join(unmapped), file=sys.stderr)
        sys.exit(1)
    return required, kept


def select(event, workflow):
    level, candidate = tier()
    event_name = os.environ['GITHUB_EVENT_NAME']
    pr = event.get('pull_request', {})
    base = release_base(candidate) if candidate else selection_base(event, workflow)
    # A full run is an owner request; only non-release runs without a base fall back to it.
    full = (event.get('inputs') or {}).get('full') in (True, 'true') or (not candidate and (not base or set(base) == {'0'}))
    if not full:
        command('git', 'cat-file', '-e', f'{base}^{{commit}}')
    paths = [] if full else changed(base)
    required, paths = (set(GROUPS), paths) if full else mapped(paths, event_name)
    ci_shell.select(required, full, workflow, base, event, changed, categories, command)
    current = hashes(base or 'full')
    label = any(label['name'] == 'ci:windows-native' for label in pr.get('labels', []))
    required, selected = plan(workflow, event_name, paths, required, full, label, level)
    if workflow == 'windows-preview-smoke.yml':
        current['package'] = hashlib.sha256(
            json.dumps([current['package'], current['rust']]).encode()).hexdigest()
    repository = os.environ['GITHUB_REPOSITORY']
    branch = os.environ.get('GITHUB_REF', '').removeprefix('refs/heads/') if candidate else pr.get('head', {}).get('ref')
    smoke_pr = bool(pr and ((pr.get('head') or {}).get('repo') or {}).get('full_name') == repository
                    and pr.get('base', {}).get('repo', {}).get('full_name') == repository
                    and branch and pr.get('base', {}).get('ref'))
    ui_mac = ui_macos(event_name, required, paths, full)
    job_inputs = (candidate_inputs(workflow, current, candidate, selected, ui_mac) if candidate else
                  ci_receipts.smoke_inputs(workflow, current, job_groups(workflow), command) if smoke_pr else {})
    receipts = [] if ci_receipts.fresh(event) else None
    if receipts is None and (candidate or smoke_pr):
        try:
            receipts = list(previous(repository, pr.get('number'), workflow, branch,
                                     pr.get('base', {}).get('ref'), pr.get('head', {}).get('sha')))
        except (subprocess.CalledProcessError, ValueError, OSError, KeyError, TypeError) as error:
            print(f'Reuse unavailable ({type(error).__name__}); unmatched checks will run.')
            receipts = []
    reuse, job_reuse = reuse_inputs(repository, pr.get('number'), workflow, branch, current, job_inputs, receipts) if smoke_pr or candidate else ({}, {})
    if candidate and workflow == 'rust-quality.yml':
        ci_parts.couple_perf_native(job_reuse, job_inputs)
    parts, part_reuse, part_artifacts = ci_parts.select(workflow, job_inputs, receipts or []) if candidate else ({}, {}, [])
    outputs = {group: str(group in required and group not in reuse).lower() for group in GROUPS}
    # Smoke Windows jobs never skip on a receipt: smoke restores no producer artifacts.
    jobs = (selected if level == 'smoke' and workflow == 'windows-preview-smoke.yml' else
            {name: bool(enabled) and name not in job_reuse for name, enabled in selected.items()})
    artifacts = [dict(name=artifact, run=run) for name, run in job_reuse.items()
                 for artifact in producer_artifacts(workflow, name)
                 if candidate or (name == 'linux-archive' and jobs.get('linux-tests'))]
    # Smoke uses the full workspace inventory; E2E is disabled separately.
    if level == 'smoke' and workflow == 'rust-quality.yml':
        parts = {name: dict(workspace=True, e2e=ci_parts.E2E, perf=ci_parts.PERF) for name in ci_parts.inventory(workflow)}
    if workflow == 'rust-quality.yml':
        parts['ui'] = dict(macos=ui_mac)
    restored = {artifact['name'] for artifact in artifacts}
    artifacts += [artifact for artifact in part_artifacts if artifact['name'] not in restored]
    if level == 'smoke' and workflow == 'windows-preview-smoke.yml':
        parts = {'hosted': ci_parts.HOSTED}
    if os.environ['GITHUB_EVENT_NAME'] == 'pull_request' and workflow not in ('rust-quality.yml', 'windows-preview-smoke.yml'):
        jobs = dict.fromkeys(jobs, False)
    outputs.update({'parts': json.dumps(parts), 'docs-only': str(not required).lower(), 'electron': outputs['package'],
                    'tool-e2e': ci_tool_path.runs(os.environ['GITHUB_EVENT_NAME'], paths),
                    'canon-online-e2e': ci_canon_online_path.output(os.environ['GITHUB_EVENT_NAME'], paths, pr, repository), 'tier': level,
                    'candidate': candidate, 'jobs': json.dumps(jobs), 'selected': json.dumps(selected), 'artifacts': json.dumps(artifacts)})
    state = dict(schema=1, repository=repository, workflow=workflow, pr=pr.get('number'),
                 run=int(os.environ['GITHUB_RUN_ID']), base=base, checkout=command('git', 'rev-parse', 'HEAD'), hashes=current,
                 outputs=outputs, reuse=reuse, paths=paths, previous_paths=None,
                 head=pr.get('head', {}).get('sha'), tier=level, branch=branch,
                 base_ref=pr.get('base', {}).get('ref'), head_repository=((pr.get('head') or {}).get('repo') or {}).get('full_name'),
                 job_inputs=job_inputs, job_reuse=job_reuse, part_reuse=part_reuse)
    with open(os.environ['GITHUB_OUTPUT'], 'a') as output:
        for key, value in outputs.items():
            output.write(f'{key}={value}\n')
        output.write('selection=' + json.dumps(state, separators=(',', ':')) + '\n')
    summary = ['### Changed inputs', f'Tier: **{level}**; candidate: `{candidate}`',
               f'Base: `{base}`; paths: {len(paths)}',
               f'Run groups: {", ".join(k for k, v in outputs.items() if v == "true")}',
               'Reused: ' + json.dumps(job_reuse or reuse),
               'E2E / perf: ' + ('integration only' if candidate else
                   (', '.join(s for s, on in ((ci_tool_path.SUMMARY, outputs['tool-e2e']),
                       (ci_canon_online_path.SUMMARY, outputs['canon-online-e2e'])) if on == 'true') or 'NONE (smoke)')),
               'Jobs: ' + json.dumps(jobs)]
    with open(os.environ['GITHUB_STEP_SUMMARY'], 'a') as output:
        output.write('\n\n'.join(summary) + '\n')


def record():
    jobs = json.loads(os.environ['RESULTS'])
    assert jobs['changes']['result'] == 'success', jobs
    state = json.loads(jobs['changes']['outputs']['selection'])
    groups = json.loads(os.environ['JOB_GROUPS'])
    passed = {}
    selected = json.loads(state['outputs'].get('jobs', '{}'))
    for group, names in groups.items():
        results = [jobs[name]['result'] if jobs[name].get('outputs', {}).get('compile') != 'failure' else 'failure' for name in names]
        expected = ['success' if selected.get(name, True) else 'skipped' for name in names]
        if state['outputs'][group] == 'true' and results == expected:
            passed[group] = state['hashes'][group]
        elif group in state['reuse'] and all(result == 'skipped' for result in results):
            passed[group] = state['hashes'][group]
    job_passed = {}
    for name, digest in state.get('job_inputs', {}).items():
        if jobs[name]['result'] == ('skipped' if name in state['job_reuse'] else 'success') and jobs[name].get('outputs', {}).get('compile') != 'failure':
            job_passed[name] = digest
    part_state = {}
    if state.get('tier') == 'integration' and state.get('job_inputs') and ci_parts.inventory(state['workflow']):
        actual = api_items(f'repos/{state["repository"]}/actions/runs/{state["run"]}/attempts/{os.environ["GITHUB_RUN_ATTEMPT"]}/jobs?per_page=50', 'jobs')
        part_state = ci_parts.record(state, actual)
    directory = Path(os.environ['RUNNER_TEMP']) / 'ci-inputs'
    directory.mkdir(exist_ok=True)
    (directory / 'inputs.json').write_text(json.dumps(dict(state, **part_state, hashes=passed, job_hashes=job_passed,
                                                        job_results={name: jobs[name]['result'] for name in state.get('job_inputs', {})})) + '\n')


if __name__ == '__main__':
    if sys.argv[1] == 'record':
        record()
    else:
        select(json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text()), sys.argv[2])
