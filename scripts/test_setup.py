#!/usr/bin/env python3
"""Native offline package: preservation, repeat, authority and release activation."""
from __future__ import annotations
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import uuid
from setup_test_support import CALLS, PACKAGE, call, native, snapshot, copy_package, update_manifest

with tempfile.TemporaryDirectory(prefix='ntv-setup-proof-', dir='/var/tmp') as directory:
    root = Path(directory)
    project = root / 'project'
    project.mkdir()
    (project / 'source').write_text('first')
    (project / 'source').chmod(0o751)
    (project / '.env').write_text('NTV_FAKE_CAPTURE_CANARY_F3')
    (project / 'generated').mkdir()
    (project / 'generated/output').write_text('NTV_FAKE_EXCLUDED_CANARY_F4')
    before = snapshot(root)
    call(root, '--project', project, '--exclude', 'generated', '--check')
    assert snapshot(root) == before
    result = call(root, '--project', project, '--exclude', 'generated')
    store = Path(result['store'])
    source_before = before['project/source']
    assert snapshot(project)['source'] == source_before
    assert store.stat().st_mode & 0o077 == 0
    for text in ('NTV_FAKE_CAPTURE_CANARY_F3', 'NTV_FAKE_EXCLUDED_CANARY_F4'):
        assert text not in json.dumps(result)
    native(root, project, 'restore', 'current', '--to', root / 'restored')
    assert (root / 'restored/source').read_text() == 'first'
    assert (root / 'restored/source').stat().st_mode & 0o111
    assert not (root / 'restored/generated').exists()
    # It looks private, so it is on this computer only.
    assert not (root / 'restored/.env').exists()
    assert (project / '.env').read_text() == 'NTV_FAKE_CAPTURE_CANARY_F3'
    (project / 'source').write_text('unsaved')
    history = snapshot(store)
    call(root, '--project', project, '--exclude', 'generated')
    assert snapshot(store) == history and (project / 'source').read_text() == 'unsaved'
    call(root, '--project', project, code=1)
    call(root, '--project', project, '--exclude', 'different', code=1)
    call(root, '--project', project, '--exclude', 'generated', '--store', root / 'elsewhere', code=1)
    # Restricted views cannot become setup owners.
    native(root, project, 'share', 'source', '--with', 'worker', '--read')
    work = native(root, project, 'work', 'inspect', '--with', 'worker', '--name', 'inspect')['data']['work']['directory']
    call(root, '--project', work, code=1)
    # Explicit request identity cannot be reused for another operation.
    request = str(uuid.uuid4())
    call(root, '--install-only', '--request-id', request)
    call(root, '--project', project, '--exclude', 'generated', '--request-id', request, code=1)
    # A synthetic ELF suffix changes package identity without introducing new behavior.
    variant = copy_package(root, 'variant')
    with (variant / 'ntv').open('ab') as stream:
        stream.write(b'\0ntv-test-variant')
    update_manifest(variant)
    other = call(root, '--install-only', package=variant)
    selected = result['installation']['selected']
    original = Path(result['installation']['binary'])
    assert original.exists() and other['installation']['selected'] != selected
    restored = call(root, '--install-only', '--activate', selected)
    assert (root / 'prefix/bin/ntv').resolve() == original
    # Rollback must not read/execute or overwrite a damaged active release.
    call(root, '--install-only', '--request-id', str(uuid.uuid4()), package=variant)
    damaged = Path(other['installation']['binary'])
    damaged.write_text('damaged, retained for recovery')
    rollback = call(root, '--install-only', '--activate', selected, '--request-id', str(uuid.uuid4()))
    assert rollback['installation']['previous_integrity'] == 'damaged'
    assert damaged.read_text() == 'damaged, retained for recovery'
    call(root, '--install-only', '--activate', other['installation']['selected'], code=1)
    # Competing invocations serialize and share one native initial state.
    fresh = root / 'concurrent'
    fresh.mkdir()
    argv = [str(PACKAGE / 'ntv-setup'), '--json', '--prefix', str(root / 'prefix'),
            '--data-dir', str(root / 'data'), '--project', str(fresh)]
    children = [subprocess.Popen(argv, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True) for _ in range(2)]
    for child in children:
        out, err = child.communicate(timeout=40)
        assert child.returncode == 0, (out, err)
    assert len(native(root, fresh, 'history')['data']['history']) == 1

with tempfile.TemporaryDirectory(prefix='ntv-setup-defaults-', dir='/var/tmp') as directory:
    root = Path(directory)
    home = root / 'home'
    project = root / 'project'
    home.mkdir(); project.mkdir()
    env = {**os.environ, 'HOME': str(home), 'PATH': '/missing', 'SHELL': '/bin/bash'}
    env.pop('NTV_DATA_DIR', None); env.pop('XDG_DATA_HOME', None)
    result = subprocess.run([str(PACKAGE / 'ntv-setup'), '--project', str(project), '--json'],
                            env=env, text=True, capture_output=True, check=True)
    value = json.loads(result.stdout)
    assert value['data_dir'] == str(home / '.local/share/ntv')
    assert value['path_instruction'] and (home / '.local/bin/ntv').exists()
    assert not (home / '.bashrc').exists()

print(json.dumps({'passed': True, 'calls': CALLS, 'defaults': True, 'concurrent': 2}, indent=2))
