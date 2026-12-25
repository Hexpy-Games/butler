#!/usr/bin/env python3
"""Run a check with disposable home/data directories and stable tool caches."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

def raise_open_file_limit():
    """Checks get at least the Linux default of 1024 open files; macOS shells default to 256."""
    try:
        import resource
    except ImportError:
        return
    soft, hard = resource.getrlimit(resource.RLIMIT_NOFILE)
    target = min(hard, 1024)  # RLIM_INFINITY compares as the largest value
    if target > soft:
        try:
            resource.setrlimit(resource.RLIMIT_NOFILE, (target, hard))
        except (ValueError, OSError):
            pass


base = os.environ.get('RUNNER_TEMP') or tempfile.gettempdir()
with tempfile.TemporaryDirectory(prefix='ci-home-', dir=base) as home, tempfile.TemporaryDirectory(prefix='ci-data-', dir=base) as data:
    # Hooks export repository-local Git state; it must not redirect nested repos
    # or cargo/build-script Git calls into the repository that invoked the hook.
    env = {key: value for key, value in os.environ.items() if not key.startswith('GIT_')}
    env.update(HOME=home, BUTLER_DATA=data, TMPDIR=base)
    env.setdefault('CARGO_HOME', str(Path.home() / '.cargo'))
    env.setdefault('RUSTUP_HOME', str(Path.home() / '.rustup'))
    cache = os.environ.get('XDG_CACHE_HOME') or Path.home() / ('Library/Caches' if sys.platform == 'darwin' else '.cache')
    env.setdefault('ORT_CACHE_DIR', str(Path(cache) / 'ort.pyke.io'))
    raise_open_file_limit()
    sys.exit(subprocess.call(sys.argv[1:], env=env))
