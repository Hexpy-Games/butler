#!/usr/bin/env python3
"""Record a native build, or reuse a successful release-branch CI artifact at the same commit.

SHA equality alone is insufficient: version, native mode, profile, assertions,
compiler and flags must also match. A miss builds normally; corruption fails.
"""
import hashlib
import json
import os
import re
from pathlib import Path
import subprocess
import shutil
import sys
import tempfile
import tomllib
from urllib.parse import quote
import zipfile

# semver.org's grammar, which semver::Version::parse in butler-agent-cli/build.rs implements.
SEMVER = re.compile(r'(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)'
                    r'(-(0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*)(\.(0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*))*)?'
                    r'(\+[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?')
AGENT_MANIFEST = Path(__file__).resolve().parents[2] / 'packages/butler-agent/rust/crates/butler-agent-cli/Cargo.toml'


def expected_version(ref):
    """The version build.rs embeds for a build ref; workflows build release/<v> as v<v>."""
    if ref.startswith('release/'):
        ref = 'v' + ref.removeprefix('release/')
    version = ref.removeprefix('v')
    if SEMVER.fullmatch(version):
        return version
    return tomllib.loads(AGENT_MANIFEST.read_text())['package']['version'] + '-dev'


def output(*args, env=None):
    return subprocess.check_output(args, text=True, env=env).strip()


def digest(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def identity(platform, mode, profile, version):
    prefix = 'CARGO_PROFILE_DEV' if profile == 'dev' else 'CARGO_PROFILE_RELEASE'
    checked = 'true' if profile == 'dev' else 'false'
    return dict(schema=1, sha=output('git', 'rev-parse', 'HEAD'), platform=platform,
                native_mode=mode, profile=profile, version=version, toolchain='1.99.0',
                debug_assertions=os.environ.get(f'{prefix}_DEBUG_ASSERTIONS', checked),
                overflow_checks=os.environ.get(f'{prefix}_OVERFLOW_CHECKS', checked),
                rustflags=os.environ.get('RUSTFLAGS', ''),
                lto=os.environ.get('CARGO_PROFILE_RELEASE_LTO', ''),
                codegen_units=os.environ.get('CARGO_PROFILE_RELEASE_CODEGEN_UNITS', ''))


def verify(directory, expected):
    metadata = json.loads((directory / 'provenance.json').read_text())
    if any(metadata.get(key) != value for key, value in expected.items()):
        return False
    filename = 'butler-agent.exe' if expected['platform'] == 'windows-x64' else 'butler-agent'
    if metadata.get('binary') != filename or digest(directory / filename) != metadata.get('sha256'):
        raise ValueError('Matching Agent artifact has invalid binary/digest')
    if expected['platform'].startswith(('linux-', 'windows-')):
        helper = directory / ('butler-sandbox.exe' if expected['platform'].startswith('windows-') else 'butler-sandbox')
        if expected['platform'].startswith('windows-') and 'sandbox_sha256' not in metadata:
            return False
        if not helper.is_file() or digest(helper) != metadata.get('sandbox_sha256'):
            raise ValueError('Matching native artifact has invalid sandbox helper/digest')
        helper.chmod(0o755)
    verify_version(directory / filename, expected['version'])
    return True


def verify_version(binary, version):
    binary.chmod(0o755)
    env = os.environ.copy()
    env.pop('GH_TOKEN', None)
    env.pop('GITHUB_TOKEN', None)
    actual = output(sys.executable, str(Path(__file__).with_name('isolated.py')),
                    str(binary.resolve()), '--version', env=env)
    if not actual.startswith(f'butler {version} ('):
        raise ValueError(f'Agent embedded version does not match provenance: {actual}')


def record(directory, expected):
    filename = 'butler-agent.exe' if expected['platform'] == 'windows-x64' else 'butler-agent'
    verify_version(directory / filename, expected['version'])
    metadata = dict(expected, binary=filename, sha256=digest(directory / filename))
    if expected['platform'].startswith(('linux-', 'windows-')):
        helper = 'butler-sandbox.exe' if expected['platform'].startswith('windows-') else 'butler-sandbox'
        metadata['sandbox_sha256'] = digest(directory / helper)
    (directory / 'provenance.json').write_text(json.dumps(metadata, indent=2) + '\n')


def reuse(directory, expected):
    repository = os.environ['GITHUB_REPOSITORY']
    branch = f'release/{expected["version"]}'
    endpoint = (f'repos/{repository}/actions/workflows/rust-quality.yml/runs'
                f'?branch={quote(branch)}&head_sha={expected["sha"]}&status=success&per_page=100')
    runs = json.loads(output('gh', 'api', endpoint))['workflow_runs']
    for run in runs:
        if (run['event'] not in ('push', 'workflow_dispatch')
                or run['head_branch'] != branch or run['head_sha'] != expected['sha']
                or (run['head_repository'] or {}).get('full_name') != repository
                or run['path'] != '.github/workflows/rust-quality.yml'
                or run['status'] != 'completed' or run['conclusion'] != 'success'):
            continue
        artifacts = json.loads(output('gh', 'api', f'repos/{repository}/actions/runs/{run["id"]}/artifacts?per_page=100'))['artifacts']
        name = f'agent-payload-{expected["platform"]}'
        manifest_name = f'agent-provenance-{expected["platform"]}'
        names = [a['name'] for a in artifacts if not a['expired']]
        if names.count(name) > 1 or names.count(manifest_name) > 1:
            print(f'Run {run["id"]}: duplicate unexpired Agent artifacts.')
            continue
        available = {a['name']: a for a in artifacts if not a['expired']}
        if name not in available or manifest_name not in available:
            continue
        with tempfile.TemporaryDirectory(dir=os.environ.get('RUNNER_TEMP', os.environ.get('TMPDIR'))) as temporary:
            candidate = Path(temporary) / 'payload'
            manifest = Path(temporary) / 'manifest'
            for artifact_name, destination in ((manifest_name, manifest), (name, candidate)):
                artifact = available[artifact_name]
                archive_path = destination.with_suffix('.zip')
                with archive_path.open('wb') as stream:
                    subprocess.run(['gh', 'api', f'repos/{repository}/actions/artifacts/{artifact["id"]}/zip'],
                                   stdout=stream, check=True)
                if artifact.get('digest') != f'sha256:{digest(archive_path)}':
                    print(f'Run {run["id"]}: missing or mismatched artifact digest.')
                    break
                with zipfile.ZipFile(archive_path) as archive:
                    names = (member.orig_filename for member in archive.infolist())
                    if any(not member or '/' in member or '\\' in member or '..' in member
                           or Path(member).is_absolute() for member in names):
                        print(f'Run {run["id"]}: artifact contains a member without a plain file name.')
                        break
                    archive.extractall(destination)
                if artifact_name == manifest_name:
                    metadata = json.loads((manifest / 'provenance.json').read_text())
                    if any(metadata.get(key) != value for key, value in expected.items()):
                        # Reject using the small manifest before transferring a complete Agent.
                        break
            else:
                if not verify(candidate, expected):
                    print(f'Run {run["id"]}: incompatible SHA/version/native build; using a native build.')
                    continue
                directory.mkdir(parents=True, exist_ok=True)
                filename = 'butler-agent.exe' if expected['platform'] == 'windows-x64' else 'butler-agent'
                shutil.copyfile(candidate / filename, directory / filename)
                (directory / filename).chmod(0o755)
                if expected['platform'].startswith(('linux-', 'windows-')):
                    helper = 'butler-sandbox.exe' if expected['platform'].startswith('windows-') else 'butler-sandbox'
                    shutil.copyfile(candidate / helper, directory / helper)
                    (directory / helper).chmod(0o755)
                with open(os.environ['GITHUB_ENV'], 'a') as env:
                    env.write(f'BUTLER_NATIVE_AGENT_EXECUTABLE={directory.resolve() / filename}\n')
                print(f'Reusing verified {expected["sha"]} Agent from run {run["id"]}.')
                return True
    print('No compatible exact-commit Agent artifact; building normally.')
    return False


if __name__ == '__main__':
    command, directory, platform, mode, profile, ref = sys.argv[1:]
    expected = identity(platform, mode, profile, expected_version(ref))
    if command == 'record':
        record(Path(directory), expected)
    elif command == 'reuse':
        found = reuse(Path(directory), expected)
        with open(os.environ['GITHUB_OUTPUT'], 'a') as result:
            result.write(f'reused={str(found).lower()}\n')
    else:
        raise SystemExit(f'Unknown command: {command}')
