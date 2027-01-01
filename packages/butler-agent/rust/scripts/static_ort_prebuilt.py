"""Content-addressed native SDK OCI artifacts trusted only through repo pins."""
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
import urllib.parse
import zipfile

import ci_oci
import static_ort_host as host
from static_ort_registry import TARGETS

REPOSITORY = 'Hexpy-Games/butler'
MAX_BYTES = 2 * 1024**3


def key(script, lock, target):
    recipe = {}
    for path in (script.with_name('static_ort_build.py'), script.with_name('static_ort_targets.py'),
                 script.parent.parent / 'rust-toolchain.toml'):
        recipe[path.name] = hashlib.sha256(path.read_bytes()).hexdigest()
    recipe_file = TARGETS[target].get('recipe_file')
    if recipe_file:
        recipe[recipe_file] = hashlib.sha256(script.with_name(recipe_file).read_bytes()).hexdigest()
    inputs = {'lock': lock, 'target': target, 'recipe': recipe}
    inputs['namespace'] = 2
    if target.startswith('windows-'):
        inputs['msvc'] = host.visual_studio_identity(target)
    return hashlib.sha256(json.dumps(inputs, sort_keys=True).encode()).hexdigest()


def names(fingerprint, target):
    return f'native-deps-{fingerprint}', f'native-deps-{target}-{fingerprint}.zip'


def pin(fingerprint, target):
    pins = json.loads(Path(__file__).with_name('static-ort-published.json').read_text(encoding='utf-8'))
    if pins.get('schema') != 1:
        return None
    digest = pins['sdks'].get(f'{target}-{fingerprint}', {}).get('digest')
    return digest if isinstance(digest, str) else None


class SafeRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, request, *args, **kwargs):
        redirected = super().redirect_request(request, *args, **kwargs)
        if redirected is not None:
            redirected.remove_header('Authorization')
        return redirected


def request(url, *, binary=False):
    headers = {'Accept': 'application/octet-stream' if binary else 'application/vnd.github+json',
               'User-Agent': 'butler-native-deps'}
    token = os.environ.get('GH_TOKEN') or os.environ.get('GITHUB_TOKEN')
    if token and urllib.parse.urlparse(url).netloc == 'api.github.com':
        headers['Authorization'] = f'Bearer {token}'
    return urllib.request.build_opener(SafeRedirect()).open(
        urllib.request.Request(url, headers=headers), timeout=60)


def release(fingerprint, target, *, anonymous=True):
    reference = f'{ci_oci.REGISTRY}/native-deps:{target}-{fingerprint}'
    if shutil.which(os.environ.get('BUTLER_ORAS_EXECUTABLE', 'oras')) is None:
        return None  # Developer builds can compile the SDK without oras installed.
    published = ci_oci.manifest(reference, anonymous=anonymous)
    if published is None:
        return None
    asset = names(fingerprint, target)[1]
    matches = [entry for entry in published['assets'] if entry['name'] == asset]
    if len(matches) != 1:
        raise RuntimeError('Published native OCI artifact has no unique matching asset')
    return matches[0]


def download_asset(entry, destination):
    if 'reference' in entry:
        ci_oci.fetch(entry, destination)
        return
    if not 0 < entry['size'] <= MAX_BYTES:
        raise RuntimeError('Native asset exceeds size bound')
    if shutil.disk_usage(destination.parent).free <= entry['size'] + 8 * 1024**3:
        raise RuntimeError('Insufficient disk space for native asset')
    digest = hashlib.sha256()
    size = 0
    started = time.monotonic()
    with request(entry['url'], binary=True) as source, destination.open('wb') as output:
        while block := source.read(1024 * 1024):
            if time.monotonic() - started > 20 * 60:
                raise RuntimeError('Native asset download exceeded twenty minutes')
            size += len(block)
            if size > entry['size']:
                raise RuntimeError('Native download exceeds recorded size')
            digest.update(block)
            output.write(block)
    if size != entry['size'] or f'sha256:{digest.hexdigest()}' != entry['digest']:
        raise RuntimeError('Native asset SHA-256/size mismatch')


def unpack(archive, stage):
    with zipfile.ZipFile(archive) as source:
        members = source.infolist()
        total = sum(item.file_size for item in members)
        if total > 4 * 1024**3 or shutil.disk_usage(stage).free <= total + 8 * 1024**3:
            raise RuntimeError('Native asset expansion exceeds disk bound')
        for item in members:
            parts = item.filename.split('/')
            if ('\\' in item.filename or ':' in item.filename or item.filename.startswith('/')
                    or '..' in parts or (item.external_attr >> 16) & 0o170000 == 0o120000):
                raise RuntimeError('Unsafe native archive member')
        if len({item.filename for item in members}) != len(members):
            raise RuntimeError('Duplicate native archive member')
        source.extractall(stage)
        for item in members:
            path = stage / item.filename
            if path.is_file():
                path.chmod((item.external_attr >> 16) & 0o777 or 0o644)
    create_deps_alias(stage / 'build')


def create_deps_alias(build_root):
    """ort-sys's empty profile reads Release/_deps directly on Windows."""
    if sys.platform == 'win32':
        verify_deps_alias(build_root / 'Release')
    else:
        (build_root / '_deps').symlink_to('Release/_deps', target_is_directory=True)


def verify_deps_alias(lib_path):
    if not (lib_path / '_deps').is_dir() or (lib_path / '_deps').is_symlink():
        raise RuntimeError('ORT dependency directory is missing or linked')
    if sys.platform == 'win32':
        return
    alias = lib_path.parent / '_deps'
    if not alias.is_symlink() or alias.resolve() != (lib_path / '_deps').resolve():
        raise RuntimeError('ort-sys _deps link does not point to Release/_deps')


def notice(line):
    print(line, file=sys.stderr)
    summary = os.environ.get('GITHUB_STEP_SUMMARY')
    if summary:
        with open(summary, 'a', encoding='utf-8') as output:
            print(line, file=output)


def restore(root, fingerprint, lock, target, adopt):
    reference = f'{ci_oci.REGISTRY}/native-deps:{target}-{fingerprint}'
    pinned = pin(fingerprint, target)
    if pinned is None:
        notice(f'Native SDK {reference} is not pinned in static-ort-published.json; not using it')
        return False
    entry = release(fingerprint, target)
    if entry is None:
        notice(f'Pinned native SDK {reference} is absent from the registry')
        return False
    if entry['digest'] != pinned:
        notice(f"Native SDK {reference} digest {entry['digest']} does not match pin {pinned}; investigate before re-pinning")
        return False
    with tempfile.TemporaryDirectory(prefix='.prebuilt-', dir=root) as temporary:
        archive = Path(temporary) / 'sdk.zip'
        stage = Path(temporary) / 'sdk'
        stage.mkdir()
        download_asset(entry, archive)
        unpack(archive, stage)
        adopt(stage, fingerprint, lock, target)
        stage.rename(root / f'ort-{fingerprint}')
    print('Verified and extracted pinned native OCI artifact', file=sys.stderr)
    return True


def pack(complete, destination):
    record = json.loads((complete / 'complete.json').read_text())
    selected = [complete / 'complete.json', complete / 'build/Release/CMakeCache.txt']
    selected.extend(complete / 'build' / name for name in record['libraries'])
    selected.extend(path for path in (complete / 'downloads').iterdir() if path.is_file())
    selected.extend(path for path in (complete / 'tools/protoc').rglob('*') if path.is_file())
    if sum(path.stat().st_size for path in set(selected)) > 4 * 1024**3:
        raise RuntimeError('Native SDK expansion exceeds consumer bound')
    with zipfile.ZipFile(destination, 'w', compression=zipfile.ZIP_DEFLATED, compresslevel=6) as output:
        for path in sorted(set(selected)):
            if path.is_symlink():
                raise RuntimeError('Unexpected link in native SDK asset')
            output.write(path, path.relative_to(complete).as_posix())

    if destination.stat().st_size > MAX_BYTES:
        raise RuntimeError('Native SDK exceeds consumer download bound')


def summary_line(line):
    print(line)
    summary = os.environ.get('GITHUB_STEP_SUMMARY')
    if summary:
        with open(summary, 'a', encoding='utf-8') as output:
            print(line, file=output)


def publish(script, target):
    """Publish a verified artifact unless the current artifact matches the pin."""
    fingerprint = subprocess.check_output([sys.executable, str(script), '--target', target, '--fingerprint'], encoding="utf-8", errors="replace").strip()
    reference = f'{ci_oci.REGISTRY}/native-deps:{target}-{fingerprint}'
    published = release(fingerprint, target, anonymous=False)
    pinned = pin(fingerprint, target)
    if pinned is not None and published is not None and published['digest'] == pinned:
        summary_line(f'Already published {reference} digest={pinned} (matches pin)')
        return
    result = json.loads(subprocess.check_output([sys.executable, str(script), '--target', target, '--build-only'], encoding="utf-8", errors="replace"))
    complete = Path(result['ort_lib_path']).parent.parent
    asset = names(fingerprint, target)[1]
    with tempfile.TemporaryDirectory() as temporary:
        archive = Path(temporary) / asset
        pack(complete, archive)
        ci_oci.push(reference, [archive])
        # Verify the registry's stored blob, not just the local upload descriptor.
        entry = dict(reference=reference.rsplit(':', 1)[0], digest=ci_oci.digest(archive), size=archive.stat().st_size)
        ci_oci.fetch(entry, Path(temporary) / 'verified.zip', anonymous=False)
        run = os.environ.get('GITHUB_RUN_ID') or '0'
        summary_line(f"Published verified {reference} digest={entry['digest']} size={entry['size']} run={run}")


def check_pins(script):
    spec = importlib.util.spec_from_file_location('recipe', script)
    recipe = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(recipe)
    lock = json.loads(recipe.LOCK.read_text())
    for target, definition in TARGETS.items():
        if definition['host'][0] == 'win32':
            continue
        fingerprint = key(script, recipe.target_lock(lock, target), target)
        if pin(fingerprint, target) is None:
            print(f'warning: native SDK key {target}-{fingerprint} is not pinned; '
                  'non-Windows static-ort CI fails until main publishes it and its digest is pinned')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest='command', required=True)
    commands.add_parser('publish').add_argument('target', choices=sorted(TARGETS))
    commands.add_parser('check-pins')
    args = parser.parse_args()
    script = Path(__file__).resolve().with_name('prepare-static-ort.py')
    if args.command == 'publish':
        publish(script, args.target)
    else:
        check_pins(script)
