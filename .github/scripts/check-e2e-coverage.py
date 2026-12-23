#!/usr/bin/env python3
"""Check E2E archive shard completeness."""
import json
from pathlib import Path
import sys
import traceback


def check_compiled_ordinary_install_and_perf_are_complete(inventory_dir):
    if inventory_dir is None:
        raise AssertionError('Supply the compiled inventory directory; coverage must be proven')
    listing = 'e2e-list.json' if (inventory_dir / 'e2e-list.json').exists() else 'list.json'
    directory = inventory_dir / 'shards' if (inventory_dir / 'shards').exists() else inventory_dir
    inventory = json.loads((inventory_dir / listing).read_text())
    tests = {(suite['binary-name'], name): test for suite in inventory['rust-suites'].values()
             if suite['package-name'] == 'butler-e2e' for name, test in suite['testcases'].items()}
    selections = json.loads((directory / 'selection.json').read_text())
    ordinary = [(binary, name) for shard in selections for binary, name in shard]
    expected = {case for case in tests
                if not any(part.startswith(('ins_', 'perf_')) for part in case[1].split('::'))
                and not case[1].endswith('idle_disk_writes_and_cpu_stay_bounded')}
    assert len(ordinary) == len(set(ordinary))
    assert set(ordinary) == expected
    installs = {case for case in tests if any(part.startswith('ins_') for part in case[1].split('::'))}
    groups = [{case for case in installs if '::ins_02_' in case[1]},
              {case for case in installs if '::ins_14_' in case[1]},
              {case for case in installs if '::ins_02_' not in case[1] and '::ins_14_' not in case[1]}]
    assert sum(map(len, groups)) == len(installs)
    perf_inventory = json.loads((inventory_dir / 'perf-list.json').read_text())
    perf = {(suite['binary-name'], name) for suite in perf_inventory['rust-suites'].values()
            if suite['package-name'] == 'butler-e2e'
            for name, test in suite['testcases'].items()
            if test['filter-match']['status'] == 'matches'}
    perf_selections = json.loads((directory / 'perf-selection.json').read_text())
    selected = [(binary, name) for shard in perf_selections for binary, name in shard]
    assert len(selected) == len(set(selected))
    assert set(selected) == perf
    runnable = {case for case, test in tests.items() if not test['ignored']}
    disk = {case for case in tests if case[1].endswith('idle_disk_writes_and_cpu_stay_bounded')}
    assert (set(ordinary) | installs | perf | disk) & runnable == runnable
    print(f'Compiled inventory: {len(tests)} tests, {len(tests) - len(runnable)} existing ignored; '
          f'ordinary {list(map(len, selections))}, install {list(map(len, groups))}, '
          f'perf {list(map(len, perf_selections))}.')


def main():
    inventory_dir = Path(sys.argv[1]) if len(sys.argv) > 1 else None
    try:
        check_compiled_ordinary_install_and_perf_are_complete(inventory_dir)
    except (AssertionError, OSError, ValueError, KeyError):
        traceback.print_exc()
        return 1
    return 0


if __name__ == '__main__':
    sys.exit(main())
