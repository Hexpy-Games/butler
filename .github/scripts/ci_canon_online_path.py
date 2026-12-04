#!/usr/bin/env python3
"""Select the Canon online E2E (real butler-cloud Worker) for PRs that change the Canon online path."""
import os

RUST = 'packages/butler-agent/rust'
# Module trees (`<module>.rs` plus `<module>/**`): the host's online Canon client and its App/gateway entry points,
# the online store, and the real-Worker harness (Worker + per-device proxy).
ROOTS = (
    'butler-agent::host::canon_online',
    'butler-agent::host::app::canon::online',
    'butler-agent::host::app::runtime_ports::setup::canon_cloud',
    'butler-gateway::gateway::application::setup::canon_online',
    'butler-gateway::gateway::http::canon_online',
    'butler-canon::store::online',
    'butler-e2e::e2e::cloud_worker',
)
FILES = (
    RUST + '/crates/butler-canon/src/work_schema/online.sql',   # the online store's schema
    RUST + '/crates/butler-e2e/cloud-commit',                # the butler-cloud pin
    RUST + '/crates/butler-agent/src/host/app/runtime_ports/setup/butler_account.rs',  # sign-in, dev_code
    '.github/scripts/ci_canon_online_path.py',
    '.github/actions/butler-cloud/action.yml',
    '.config/nextest.toml',                                      # schedules the set, as in ci_tool_path.py
)
TESTS = RUST + '/crates/butler-e2e/tests/e2e/canon_online'
SUMMARY = 'Canon online E2E (real butler-cloud Worker)'
NOTICE = ('Canon online real-server tests were skipped: this PR cannot read the butler-cloud key (fork or '
          'Dependabot). A maintainer must run them before merge; the release tier always runs them.')


def module_base(root):
    crate, *modules = root.split('::')
    return '/'.join((RUST, 'crates', crate, 'src', *modules))


def selected(path):
    return (path in FILES or path == TESTS + '.rs' or path.startswith(TESTS + '/') or any(
        path == base + '.rs' or path.startswith(base + '/') for base in map(module_base, ROOTS)))


def runs(event, paths):
    """PR smoke builds in place; Canon online path changes add the real-Worker E2E there."""
    return str(event == 'pull_request' and any(map(selected, paths))).lower()


def output(event, paths, pr, repository):
    """`canon-online-e2e`: 'true' for a PR from this repository on the path. A fork or Dependabot PR on the path
    (GitHub gives it no repository secrets) gets 'false' and a visible notice."""
    if runs(event, paths) != 'true':
        return 'false'
    head = ((pr.get('head') or {}).get('repo') or {}).get('full_name')
    if head == repository and os.environ.get('GITHUB_ACTOR') != 'dependabot[bot]':
        return 'true'
    print('::notice::' + NOTICE)
    with open(os.environ['GITHUB_STEP_SUMMARY'], 'a') as summary:
        summary.write(NOTICE + '\n\n')
    return 'false'
