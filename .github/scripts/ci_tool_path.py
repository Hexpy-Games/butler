#!/usr/bin/env python3
"""Select the stub E2E set for PRs that change the tool-call path."""
from pathlib import Path
import re
import sys
import tomllib

RUST = 'packages/butler-agent/rust'
# Module trees (`<module>.rs` plus `<module>/**`) that define, enforce, dispatch
# and parse model tool calls.
ROOTS = (
    'butler-core::tool_catalog',                 # catalog loading and $ref expansion
    'butler-core::tool_protocol',                # tool names and call stream protocol
    'butler-runtime::capabilities',              # catalog.json, schemas, file tool handlers
    'butler-models::models::provider::result',   # provider tool-call decoding
    'butler-turn::btcc::tool_arguments',         # schema normalization and enforcement
    'butler-turn::btcc::agent_loop',             # tool batches and their dispatch
    'butler-agent::host::guided::catalog',       # host catalog translation
    'butler-agent::host::guided::tools',         # dispatch and handler argument parsing
    'butler-agent::host::guided::project_tools',
    'butler-agent::host::guided::work_tools',
    'butler-agent::host::guided::registered_edit',
)
SUMMARY = 'tool-call path stub E2E'
# Stub-tier E2E modules that drive model tool calls through dispatch and handlers.
# The last three compare the model's tool list with its pinned hash.
E2E = ('tools', 'tools_effects', 'tools_direct_args', 'browser_tool_args',
       'memory_wiring_more', 'ask_user', 'turn_continuation', 'prompt_history',
       'steward_results')


def module_base(root):
    crate, *modules = root.split('::')
    return '/'.join((RUST, 'crates', crate, 'src', *modules))


def selected(path):
    # A change to this definition, or to the nextest config that schedules the
    # set, also runs it.
    return path in ('.github/scripts/ci_tool_path.py', '.config/nextest.toml') or any(
        path == base + '.rs' or path.startswith(base + '/') for base in map(module_base, ROOTS))


def runs(event, paths):
    """PR smoke builds in place; tool-call path changes add their stub E2E set there."""
    return str(event == 'pull_request' and any(map(selected, paths))).lower()


def filterset(modules=E2E):
    return 'package(=butler-e2e) and binary(/^e2e_/) and test(/^(' + '|'.join(modules) + ')::/)'


def targets():
    """Each e2e_* test binary and the modules its root file declares."""
    crate = Path(__file__).resolve().parents[2] / RUST / 'crates' / 'butler-e2e'
    manifest = tomllib.loads((crate / 'Cargo.toml').read_text(encoding='utf-8'))
    return {target['name']: set(re.findall(r'^mod (\w+);', (crate / target['path']).read_text(encoding='utf-8'), re.M))
            for target in manifest.get('test', []) if target['name'].startswith('e2e_')}


def binaries(modules=E2E):
    declared = targets()
    for m in modules:
        if not any(m in found for found in declared.values()):
            raise SystemExit(f'ci_tool_path: no e2e_* test target declares module {m}')
    return sorted(name for name, found in declared.items() if found.intersection(modules))


if __name__ == '__main__':
    assert sys.argv[1:] == ['filterset'], sys.argv
    print(filterset())
