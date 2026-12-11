"""Main-only failure ranges, issue dedupe, recovery closing and revert commands."""
import json
import os
from pathlib import Path
import re
import subprocess
import time

BOT = 'github-actions[bot]'
PASSED = '<!-- passed -->'
SECTION = r'(<!-- workflow:(\d+) -->)(.*?)(<!-- /workflow:\2 -->)'
EVENTS = ('push', 'schedule')
# A scheduled run tests main's head, not a merge range: no baseline, no revert.
SCHEDULED = 'scheduled'


def git(*args):
    return subprocess.check_output(['git', *args], text=True).strip()


def api(path, method='GET', data=None):
    args = ['gh', 'api', path, '--method', method]
    if data is None:
        return json.loads(subprocess.check_output(args, text=True))
    return json.loads(subprocess.check_output(args + ['--input', '-'],
                                             input=json.dumps(data), text=True))


def pages(path):
    for page in range(1, 10001):
        value = api(f'{path}{"&" if "?" in path else "?"}per_page=100&page={page}')
        items = value if isinstance(value, list) else value.get('workflow_runs', value.get('jobs', []))
        yield from items
        if len(items) < 100:
            return
    raise ValueError('Incomplete API pagination')


def trusted(run, repository):
    return (run.get('name') != 'Main CI failure follow-up'
            and run.get('event') in EVENTS and run.get('head_branch') == 'main'
            and run.get('repository', {}).get('full_name', repository) == repository
            and run.get('head_repository', {}).get('full_name') == repository)


def failure_range(repository, run):
    runs = pages(f'repos/{repository}/actions/workflows/{run["workflow_id"]}/runs?branch=main&event=push')
    for earlier in runs:
        if (not trusted(earlier, repository) or earlier['id'] >= run['id']
                or earlier['status'] != 'completed' or earlier['conclusion'] != 'success'):
            continue
        base = earlier['head_sha']
        if subprocess.call(['git', 'merge-base', '--is-ancestor', base, run['head_sha']]) == 0:
            return base, git('rev-list', '--first-parent', '--reverse', f'{base}..{run["head_sha"]}').splitlines()
    raise ValueError('No proven green main ancestor for this workflow; refusing to guess a revert range')


def range_merges(commits):
    """First-parent merge commits in the range; each is one change that reached main."""
    return [sha for sha in commits if len(git('rev-list', '--parents', '-n', '1', sha).split()) == 3]


def unacquired(job):
    """No runner picked the job up before it was cancelled, so no step ran."""
    return job['conclusion'] == 'cancelled' and not job.get('runner_name') and not job.get('steps')


def base_name(name):
    """A job's own name without its reusable-workflow child and matrix parts."""
    return re.sub(r' \(.*', '', name.split(' / ')[0])


def workflow_graph(run):
    """Job ids by displayed name, and each job's `needs`, from the workflow file the run used."""
    try:
        source = git('show', f'{run["head_sha"]}:{run["path"]}')
    except subprocess.CalledProcessError:
        return {}, {}
    ids, needs = {}, {}
    for block in re.split(r'^(?=  [\w-]+:\n)', source.partition('\njobs:\n')[2], flags=re.M)[1:]:
        job = block.split(':', 1)[0].strip()
        name = re.search(r'^    name: (.+)$', block, re.M)
        needed = re.search(r'^    needs: (.+)$', block, re.M)
        needs[job] = re.findall(r'[\w-]+', needed[1]) if needed else []
        for key in {job, base_name(name[1] if name else job)}:
            ids[key] = None if key in ids else job  # An ambiguous name identifies no job.
    return ids, needs


def only_missing_runners(run, jobs):
    """Whether every failure only follows from a job that never got a runner.

    Anything that cannot be tied to such a job counts as a failure of its own.
    """
    missing = [job for job in jobs if unacquired(job)]
    if not missing:
        return False
    ids, needs = workflow_graph(run)
    missing = {ids.get(base_name(job['name'])) for job in missing}

    def blocked(job):
        return any(needed in missing or blocked(needed) for needed in needs.get(job, []))

    def reaches(job, other):
        return any(needed == other or reaches(needed, other) for needed in needs.get(job, []))

    failed = [job for job in jobs if job['conclusion'] not in ('success', 'skipped') and not unacquired(job)]
    ran = {ids.get(base_name(job['name'])) for job in jobs if job['conclusion'] != 'skipped'}

    def consequence(job):
        name = ids.get(base_name(job['name']))
        step = next((s.get('name') or '' for s in job.get('steps') or [] if s.get('conclusion') == 'failure'), '')
        # It could not fetch a lost job's output, or it only sums up every other job of the run.
        return blocked(name) and ('actions/download-artifact@' in step
                                  or all(reaches(name, other) for other in ran - {name}))

    return all(consequence(job) for job in failed)


def issue_body(run, base, commits, merges, jobs, marker):
    lines = [marker, f'[{run["name"]} failed]({run["html_url"]})']
    if base == SCHEDULED:
        lines.append(f'Scheduled run on main at `{run["head_sha"]}`')
    else:
        lines += [f'Workflow green baseline: `{base}` → `{run["head_sha"]}`', '', 'First-parent commits:']
        lines += [f'- `{sha}`' for sha in commits]
    lines += ['', 'Failing jobs:'] + [f'- [{j["name"]}]({j["html_url"]})' for j in jobs if j['conclusion'] == 'failure']
    missing = [job for job in jobs if unacquired(job)]
    if missing:
        lines += ['', 'Jobs no runner was assigned to:'] + [f'- [{j["name"]}]({j["html_url"]})' for j in missing]
    if only_missing_runners(run, jobs):
        return '\n'.join(lines + ['', 'No runner was assigned, and every failed job depends on those jobs; no revert is proposed.'])
    if base == SCHEDULED:
        return '\n'.join(lines + ['', 'A scheduled run tests the main head, not one merge; no revert is proposed. '
                                      'Find the cause in the failing jobs.'])
    if base == 'unavailable':
        lines += ['', 'No proven green baseline is available; no revert is proposed.']
    lines += ['', 'Confirm the cause before reverting; no automatic merge.', '```sh']
    lines += [f'git revert -m 1 {sha}' for sha in reversed(merges)]
    return '\n'.join(lines + ['```'])


def rerun_unacquired(repository, run, jobs):
    """GitHub cancels a hosted job no runner picked up within ~15 minutes; that job never ran.

    Rerun the failed jobs once and return the finished second attempt, or None when every job got a runner.
    """
    if run['run_attempt'] != 1 or not any(unacquired(job) for job in jobs):
        return None
    subprocess.check_call(['gh', 'api', '--method', 'POST', f'repos/{repository}/actions/runs/{run["id"]}/rerun-failed-jobs'])
    while True:
        time.sleep(60)
        latest = api(f'repos/{repository}/actions/runs/{run["id"]}')
        if latest['run_attempt'] > 1 and latest['status'] == 'completed':
            return latest


def report(repository, run):
    if not trusted(run, repository) or run.get('conclusion') in ('success', 'skipped'):
        return
    jobs = list(pages(f'repos/{repository}/actions/runs/{run["id"]}/attempts/{run["run_attempt"]}/jobs'))
    if not any(job['conclusion'] == 'failure' for job in jobs):
        return
    retried = rerun_unacquired(repository, run, jobs)
    if retried:
        return report(repository, retried)
    if run['event'] == 'schedule':
        base, commits = SCHEDULED, []
    else:
        try:
            base, commits = failure_range(repository, run)
        except ValueError:
            base, commits = 'unavailable', []
    merges = range_merges(commits)
    # One issue per green baseline (per workflow when there is none): later
    # failing pushes and other workflows failing since that baseline update
    # it, each with separate evidence.
    marker = f'<!-- main-ci-range:{base}:{run["head_sha"]} -->'
    family = f'<!-- main-ci-range:{base}:'
    start, end = f'<!-- workflow:{run["workflow_id"]} -->', f'<!-- /workflow:{run["workflow_id"]} -->'
    section = issue_body(run, base, commits, merges, jobs, start) + '\n' + end
    pattern = re.escape(start) + '.*?' + re.escape(end)

    def put_section(body):
        body = body or marker
        if start in body:
            return re.sub(pattern, lambda match: section, body, flags=re.S)
        return body + '\n\n' + section

    def same_failure(issue):
        body = issue.get('body') or ''
        if base == SCHEDULED:
            return start in body
        # An issue closed as not planned stays closed; a new failure gets a new issue.
        if family not in body or issue.get('state_reason') == 'not_planned':
            return False
        # Without a green baseline there is no shared range: one issue per workflow.
        return base != 'unavailable' or start in body

    title = (f'Main CI failure: scheduled {run["name"]} at {run["head_sha"][:8]}' if base == SCHEDULED
             else f'Main CI failure: {base[:8]}..{run["head_sha"][:8]}')
    state = 'open' if base == SCHEDULED else 'all'
    # Query the baseline at the mutation boundary, after range discovery.
    existing = next((i for i in bot_issues(repository, state) if same_failure(i)), None)
    if existing is None:
        existing = next((i for i in bot_issues(repository, state) if same_failure(i)), None)
    if existing:
        if base == SCHEDULED:
            body = existing.get('body') or ''
            current = re.search(pattern, body, re.S)
            if (not re.search(rf'<!-- main-ci-range:(?:{SCHEDULED}|unavailable):', body)
                    and not (current and PASSED in current[0])):
                return
        apply(f'repos/{repository}/issues/{existing["number"]}', put_section,
              lambda _: dict(state='open') if base == SCHEDULED else dict(title=title, state='open'))
    else:
        api(f'repos/{repository}/issues', 'POST', dict(title=title, body=put_section(marker)))


def bot_issues(repository, state):
    # Anyone can open an issue carrying a marker; only the follow-up's own count.
    path = f'repos/{repository}/issues?state={state}&creator={BOT.replace("[", "%5B").replace("]", "%5D")}'
    return (i for i in pages(path)
            if not i.get('pull_request') and (i.get('user') or {}).get('login') == BOT)


def apply(path, change, fields):
    """Write change(body) over the latest body and re-read until it holds.

    Report and resolve runs for different workflows may edit one issue at
    once. A fixed concurrency group would cancel all but one pending run and
    drop evidence, so each writer re-applies its idempotent change to the
    current body until a read after its write still contains it.
    """
    for _ in range(5):
        updated = change(api(path).get('body') or '')
        api(path, 'PATCH', dict(fields(updated), body=updated))
        latest = api(path)
        if change(latest.get('body') or '') == (latest.get('body') or ''):
            return latest.get('body') or ''
    raise RuntimeError(f'{path} kept changing during the follow-up; rerun this job')


def failing_jobs(section):
    """Job names listed under the section's 'Failing jobs:' heading."""
    listed = section.split('Failing jobs:', 1)[1].split('\n\n', 1)[0] if 'Failing jobs:' in section else ''
    return re.findall(r'^- \[(.+)\]\([^)\n]*\)$', listed, re.M)


def resolve(repository, run):
    """Mark this workflow's failures passed; close issues with no failing workflow left."""
    if not trusted(run, repository) or run.get('conclusion') != 'success':
        return
    note = f'{PASSED}\n[{run["name"]} passed]({run["html_url"]})\n'
    start = f'<!-- workflow:{run["workflow_id"]} -->'
    jobs = None

    def mark(match):
        failed = re.search(r'/actions/runs/(\d+)', match[3])
        names = failing_jobs(match[3])
        # A success older than the recorded failure does not resolve it, and a
        # run whose path selection skipped a failed job proves nothing about it.
        if (match[2] != str(run['workflow_id']) or PASSED in match[3] or not names
                or (failed and int(failed[1]) > run['id'])
                or any(jobs.get(name) != 'success' for name in names)):
            return match[0]
        return match[1] + '\n' + note + match[3] + match[4]

    def mark_all(body):
        return re.sub(SECTION, mark, body, flags=re.S)

    def close_when_clear(body):
        if any(PASSED not in match[3] for match in re.finditer(SECTION, body, re.S)):
            return {}
        return dict(state='closed', state_reason='completed')

    for issue in bot_issues(repository, 'open'):
        body = issue.get('body') or ''
        if '<!-- main-ci-range:' not in body or start not in body:
            continue
        if jobs is None:
            jobs = {job['name']: job['conclusion'] for job in
                    pages(f'repos/{repository}/actions/runs/{run["id"]}/jobs?filter=latest')}
        if mark_all(body) == body:
            continue
        path = f'repos/{repository}/issues/{issue["number"]}'
        if close_when_clear(apply(path, mark_all, close_when_clear)):
            api(f'{path}/comments', 'POST', dict(body=f'CI passed again: [{run["name"]}]({run["html_url"]}).'))


if __name__ == '__main__':
    event = json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text())
    if os.environ['GITHUB_EVENT_NAME'] == 'workflow_run':
        run = event['workflow_run']
        (resolve if run.get('conclusion') == 'success' else report)(os.environ['GITHUB_REPOSITORY'], run)
