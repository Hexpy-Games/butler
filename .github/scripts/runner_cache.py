"""Bound runner-local caches without traversing links or reparse points."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import time

MARKER = 'last-used.json'
OTHER_REFS = 3


def log(message):
    # `cargo-artifact-cache.py target` reserves stdout for the selected path.
    print(message, file=sys.stderr)


def extended(path):
    """Every filesystem call takes this form so Windows paths past MAX_PATH resolve."""
    value = str(path)
    if os.name == 'nt' and not value.startswith('\\\\?\\'):
        return '\\\\?\\UNC\\' + value[2:] if value.startswith('\\\\') else '\\\\?\\' + value
    return value


def is_link(info):
    return stat.S_ISLNK(info.st_mode) or bool(
        getattr(info, 'st_file_attributes', 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT)


def linked(path):
    return is_link(os.lstat(extended(path)))


def lexists(path):
    return os.path.lexists(extended(path))


def is_directory(path):
    return stat.S_ISDIR(os.stat(extended(path)).st_mode)


def children(path):
    return [path / name for name in os.listdir(extended(path))]


def mtime_ns(path):
    return os.stat(extended(path)).st_mtime_ns


def namespace(path):
    path = Path(os.path.abspath(path))
    for part in (path, *path.parents):
        if lexists(part) and linked(part):
            raise ValueError(f'Cache namespace contains a link: {part}')
    return path


def contained(base, path):
    path = Path(os.path.abspath(path))
    if path == base or not path.is_relative_to(base):
        raise ValueError(f'Refusing cache operation outside namespace: {path}')
    for part in path.relative_to(base).parts[:-1]:
        base = base / part
        if lexists(base) and linked(base):
            raise ValueError(f'Cache ancestor contains a link: {base}')
    return path


def remove_tree(base, path):
    """Validate the boundary once, then inspect every entry without following it."""
    base = namespace(base)
    return delete_tree(contained(base, path))


def delete_tree(path):
    """Remove a tree without following links; callers own its boundary."""
    if not lexists(path):
        return 0
    info = os.lstat(extended(path))
    if is_link(info):
        # Windows directory junctions require rmdir, not unlink or chmod.
        operation = os.rmdir if stat.S_ISDIR(info.st_mode) else os.unlink
        operation(extended(path))
        return 0
    if not info.st_mode & stat.S_IWRITE:
        os.chmod(extended(path), info.st_mode | stat.S_IWRITE | stat.S_IREAD)
    if stat.S_ISDIR(info.st_mode):
        size = sum(delete_tree(child) for child in children(path))
        os.rmdir(extended(path))
        return size
    os.unlink(extended(path))
    return info.st_size


def tree_bytes(path):
    """Only cold/missing estimates and completed builds need a metadata walk."""
    info = os.lstat(extended(path))
    if is_link(info):
        return 0
    if not stat.S_ISDIR(info.st_mode):
        return info.st_size
    return sum(tree_bytes(child) for child in children(path))


def read_marker(directory):
    marker = directory / MARKER
    if not lexists(marker):
        return {}
    if linked(marker):
        raise ValueError(f'Linked cache marker: {marker}')
    try:
        with open(extended(marker)) as source:
            value = json.load(source)
        return value if isinstance(value, dict) else {}
    except (ValueError, OSError):
        return {}


def write_marker(directory, value, preserve_time=False):
    marker = directory / MARKER
    previous = os.stat(extended(last_used_path(directory))) if preserve_time else None
    if lexists(marker) and linked(marker):
        raise ValueError(f'Linked cache marker: {marker}')
    with open(extended(marker), 'w') as output:
        json.dump(value, output)
    if previous:
        os.utime(extended(marker), ns=(previous.st_atime_ns, previous.st_mtime_ns))


def ref_key(ref):
    return hashlib.sha256(ref.encode()).hexdigest()[:16]


def last_used_path(directory):
    marker = directory / MARKER
    return marker if os.path.exists(extended(marker)) else directory


def last_used(directory):
    return mtime_ns(last_used_path(directory))


def evict(base, directory, reason):
    freed = remove_tree(base, directory)
    log(f'Runner cache evicted {directory.name}: {reason}; bytes freed={freed}')


def prune_identities(base, directory, selected=None):
    identities = []
    for child in children(directory):
        if linked(child):
            raise ValueError(f'Linked Cargo cache entry: {child}')
        if is_directory(child):
            identities.append(child)
    keep = selected or (max(identities, key=mtime_ns) if identities else None)
    changed = False
    for child in identities:
        if child != keep:
            evict(base, child, 'obsolete Cargo identity')
            changed = True
    return changed


def budget(variable, default):
    value = float(os.environ.get(variable, default))
    if not 0 < value < float('inf'):
        raise ValueError(f'{variable} must be a positive finite GiB count')
    return int(value * 1024**3)


def prepare(base, ref, identity, known_refs=()):
    base = namespace(base)
    os.makedirs(extended(base), exist_ok=True)
    if Path(identity).name != identity or identity in ('.', '..'):
        raise ValueError('Invalid Cargo identity directory')
    current = base / ref_key(ref)
    target = current / identity
    contained(base, target)
    cap = budget('BUTLER_PERSISTENT_TARGET_MAX_GB', 120)
    floor = budget('BUTLER_RUNNER_MIN_FREE_GB', 100) if 'BUTLER_RUNNER_MIN_FREE_GB' in os.environ else 0
    names = {ref_key(name): name for name in (*known_refs, 'refs/heads/main', ref)}
    entries = []
    for directory in children(base):
        if linked(directory):
            raise ValueError(f'Linked Cargo ref directory: {directory}')
        if is_directory(directory):
            metadata = read_marker(directory)
            name = names.get(directory.name, metadata.get('ref', ''))
            entries.append((directory, name, last_used(directory)))
    entries.sort(key=lambda entry: entry[2], reverse=True)
    tags = [path for path, name, _ in entries if name.startswith('refs/tags/')]
    keep = {current, base / ref_key('refs/heads/main'), *tags[:1]}
    keep.update(path for path, name, _ in entries if name.startswith('refs/heads/release/'))
    others = [path for path, name, _ in entries if path not in keep and not name.startswith('refs/tags/')]
    keep.update(others[:OTHER_REFS])
    retained = []
    for directory, name, used in entries:
        if directory not in keep:
            evict(base, directory, 'ref retention')
            continue
        changed = prune_identities(base, directory, target if directory == current else None)
        metadata = read_marker(directory)
        size = metadata.get('bytes')
        if changed or type(size) is not int or size < 0:
            size = tree_bytes(directory)
            write_marker(directory, dict(ref=name, bytes=size), preserve_time=True)
        retained.append((directory, used, size))
    total = sum(size for _, _, size in retained)
    for directory, _, size in sorted(retained, key=lambda entry: entry[1]):
        if total <= cap and shutil.disk_usage(extended(base)).free >= floor:
            break
        if directory in (current, base / ref_key('refs/heads/main')):
            continue
        evict(base, directory, 'namespace size cap or drive free-space floor')
        total -= size
    log(f'Runner Cargo cache estimated bytes={total}; cap bytes={cap}')
    log(f'Runner drive free bytes={shutil.disk_usage(extended(base)).free}; floor bytes={floor}')
    if total > cap:
        log('::warning::Protected main/current Cargo targets exceed the namespace cap')
    if not lexists(target):
        candidates = [directory / identity for directory, _, _ in retained
                      if directory != current and lexists(directory / identity / 'ci-local.json')]
        if candidates:
            seed = max(candidates, key=lambda path: last_used(path.parent))
            staging = target.with_name(target.name + '.seeding')
            remove_tree(base, staging)
            seed_size = tree_bytes(seed)
            free = shutil.disk_usage(extended(base)).free
            if free < 2 * seed_size:
                log(f'Runner Cargo seed skipped {seed.parent.name}/{identity} -> {current.name}: '
                    f'{free} bytes free, {2 * seed_size} required')
            else:
                os.makedirs(extended(current), exist_ok=True)
                started = time.monotonic()
                shutil.copytree(extended(seed), extended(staging), symlinks=True)
                os.replace(extended(staging), extended(target))
                elapsed = time.monotonic() - started
                log(f'Runner Cargo seed {seed.parent.name}/{identity} -> {current.name}: '
                    f'{seed_size / 1024**3:.2f} GiB in {elapsed:.2f} s')
    os.makedirs(extended(target), exist_ok=True)
    metadata = read_marker(current)
    write_marker(current, dict(metadata, ref=ref))
    os.utime(extended(target), None)
    return target


def record_size(base, target):
    base = namespace(base)
    target = contained(base, target)
    directory = target.parent
    if directory.parent != base or linked(target):
        raise ValueError('Invalid persistent Cargo target')
    metadata = read_marker(directory)
    size = tree_bytes(directory)
    write_marker(directory, dict(metadata, bytes=size))
    log(f'Runner Cargo ref {directory.name}: measured bytes={size}')


def point_link(link, target):
    """Point a Windows junction at target, replacing only an earlier link, never its contents."""
    link = Path(os.path.abspath(link))
    namespace(link.parent)
    if lexists(link):
        if not linked(link):
            raise ValueError(f'Build link path is not a link: {link}')
        os.rmdir(extended(link))
    subprocess.run(f'cmd /d /c mklink /J "{link}" "{target}"', check=True, stdout=sys.stderr)


def auxiliary_caches():
    base = namespace(os.environ['RUNNER_CACHE_ROOT'])
    cap = budget('BUTLER_DEPENDENCY_CACHE_MAX_GB', 10)
    for name in ('npm', 'bun', 'nuget'):
        directory = base / name
        if not lexists(directory):
            continue
        if linked(directory):
            raise ValueError(f'Linked dependency cache: {directory}')
        size = tree_bytes(directory)
        log(f'Runner {name} cache measured bytes={size}; cap bytes={cap}')
        if size > cap:
            evict(base, directory, 'dependency cache size cap')


if __name__ == '__main__':
    auxiliary_caches()
