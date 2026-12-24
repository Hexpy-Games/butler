"""Select the stub E2E modules of the features a merge changes.

e2e-coverage.json (written by e2e-coverage.py) records which Rust files each module runs. A changed file selects its
modules, unless more than one fifth of the mapped modules run it: that is shared code, left to the daily full E2E.
An added or edited E2E module always runs, and a tool-call path change adds its fixed set (ci_tool_path.py).
"""
import json
from pathlib import Path

import ci_tool_path

ROOT = Path(__file__).resolve().parents[2]
E2E_TESTS = ci_tool_path.RUST + '/crates/butler-e2e/tests/e2e/'
MAP = Path(__file__).with_name('e2e-coverage.json')


def owners(file, declared):
    """The module a file under tests/e2e belongs to, or the modules that include the file with #[path]."""
    name = file.split('/')[0].removesuffix('.rs')
    if name in declared:
        return {name}
    return set().union(*(owners(source.name, declared) for source in (ROOT / E2E_TESTS).glob('*.rs')
                         if f'#[path = "{file}"]' in source.read_text(encoding='utf-8')))


def select(paths):
    """Each changed path that selects E2E modules, with those modules."""
    data = json.loads(MAP.read_text(encoding='utf-8'))
    declared = set().union(*ci_tool_path.targets().values())
    selected = {}
    for path in paths:
        mask = int(data['files'].get(path, '0'), 16)
        modules = set()
        if mask.bit_count() * 5 <= len(data['modules']):
            modules = {name for index, name in enumerate(data['modules']) if mask >> index & 1} & declared
        if path.startswith(E2E_TESTS):
            modules |= owners(path[len(E2E_TESTS):], declared)
        if ci_tool_path.selected(path):
            modules.update(ci_tool_path.E2E)
        if modules:
            selected[path] = modules
    return selected
