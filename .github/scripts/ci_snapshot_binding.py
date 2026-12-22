"""Verify a Cargo snapshot against its producer run's artifact."""
import hashlib
import json
import os
from pathlib import Path
import tempfile
import urllib.error
import urllib.request
import zipfile


MAX_BINDING_BYTES = 1024 * 1024


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def api_download(endpoint, path):
    request = urllib.request.Request('https://api.github.com/' + endpoint, headers={
        'Authorization': 'Bearer ' + (os.environ.get('GITHUB_TOKEN') or os.environ['GH_TOKEN']),
        'Accept': 'application/vnd.github+json',
        'X-GitHub-Api-Version': '2022-11-28',
    })
    opener = urllib.request.build_opener(NoRedirect)
    try:
        response = opener.open(request, timeout=60)
    except urllib.error.HTTPError as error:
        response = error
    with response:
        location = response.headers.get('Location', '')
        if response.getcode() != 302 or not location.startswith('https://'):
            raise ValueError('Invalid GitHub artifact download redirect')
    with urllib.request.urlopen(location, timeout=60) as source, path.open('wb') as output:
        remaining = MAX_BINDING_BYTES
        while chunk := source.read(min(64 * 1024, remaining + 1)):
            remaining -= len(chunk)
            if remaining < 0:
                raise ValueError('Cargo snapshot binding download exceeds 1 MiB')
            output.write(chunk)


def check(metadata, name, list_artifacts):
    try:
        repository = os.environ['GITHUB_REPOSITORY']
        run_id = int(metadata['run_id'])
        artifacts = list_artifacts(
            f'repos/{repository}/actions/runs/{run_id}/artifacts?name={name}&per_page=100')['artifacts']
        artifact, = [entry for entry in artifacts if not entry['expired']]
        if not artifact.get('digest'):
            raise ValueError('Cargo snapshot binding lacks a digest')
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / 'binding.zip'
            api_download(f'repos/{repository}/actions/artifacts/{int(artifact["id"])}/zip', path)
            with path.open('rb') as stream:
                digest = 'sha256:' + hashlib.file_digest(stream, 'sha256').hexdigest()
            if digest != artifact['digest']:
                raise ValueError('Cargo snapshot binding digest mismatch')
            with zipfile.ZipFile(path) as archive:
                if (archive.namelist() != ['metadata.json']
                        or archive.getinfo('metadata.json').file_size > MAX_BINDING_BYTES
                        or json.loads(archive.read('metadata.json')) != metadata):
                    raise ValueError('Cargo snapshot binding metadata mismatch')
    except Exception as error:
        raise ValueError('Could not verify Cargo snapshot binding') from error
