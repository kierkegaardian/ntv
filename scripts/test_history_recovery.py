#!/usr/bin/env python3
"""Retained disposable CLI qualification for history and backup recovery."""
from __future__ import annotations

import argparse
import base64
import json
import os
from pathlib import Path
import subprocess
import time
import uuid

from test_operational_visibility import fingerprint


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--ntv', type=Path, required=True)
    parser.add_argument('--evidence', type=Path, required=True)
    args = parser.parse_args()
    binary = args.ntv.resolve(strict=True)
    base = args.evidence.absolute()
    assert not base.exists()
    assert all(not (p / '.ntv').exists() for p in base.parents)
    base.mkdir(parents=True, mode=0o700)
    root, store, data = (base / n for n in ['project', 'store', 'data'])
    root.mkdir(mode=0o700)
    env = {**os.environ, 'NTV_DATA_DIR': str(data)}
    for key in list(env):
        if key.startswith('NTV_TEST_'):
            env.pop(key)
    events: list[dict] = []
    (root / 'edit').write_text('one\n')
    (root / 'hidden').write_text('FAKE-HISTORY-CANARY-' + str(uuid.uuid4()))

    def run(*cmd: str | Path, cwd: Path = root, code: int = 0,
            readonly: bool = False, human: bool = False) -> dict | str:
        before = fingerprint(base) if readonly else None
        p = subprocess.run([str(binary), *([] if human else ['--json']), *map(str, cmd)],
                           cwd=cwd, env=env, capture_output=True, text=True, timeout=60)
        events.append({'args': list(map(str, cmd)), 'cwd': str(cwd), 'exit': p.returncode,
                       'stdout': p.stdout, 'stderr': p.stderr, 'unchanged_tree': readonly})
        (base / 'events.json').write_text(json.dumps(events, indent=2)) if not readonly else None
        assert p.returncode == code, events[-1]
        if readonly:
            assert before == fingerprint(base), cmd
        return p.stdout if human else json.loads(p.stdout)

    def body(*cmd: str | Path, **kwargs: object) -> dict:
        result = run(*cmd, **kwargs)
        assert isinstance(result, dict)
        return result['data']

    body('start', '--store', store)
    (root / 'edit').write_text('two\n')
    body('save', 'second visible save')
    old_backup = base / 'old.ntvb'
    body('backup', '--output', old_backup)
    (root / 'edit').write_text('three\n')
    body('save', 'third visible save')
    (root / 'edit').write_text('unsaved\n')
    found = body('history', '--text', 'second', '--path', 'edit', readonly=True)
    assert len(found['history']) == 1
    selected = str(found['history'][0]['state'])
    assert base64.b64decode(body('read', 'edit', '--at', selected, readonly=True)['bytes_base64']) == b'two\n'
    assert run('read', 'edit', '--at', selected, human=True, readonly=True) == 'two\n'
    compared = body('diff', '--from', selected, '--to', 'current', '--path', 'edit', readonly=True)
    assert '+three' in compared['changes'][0]['patch']
    assert 'changed: edit' in run('diff', '--from', selected, '--to', 'current', '--summary', human=True, readonly=True)
    assert '--offset 1' in run('history', '--limit', '1', readonly=True, human=True)
    first = body('history', '--limit', '1', readonly=True)
    second = body('history', '--limit', '1', '--offset', str(first['next_offset']), readonly=True)
    assert first['history'][0]['state'] != second['history'][0]['state']
    day = first['history'][0]['time'][:10]
    assert body('history', '--since', day, '--until', day, readonly=True)['history']
    for commands, code in [
        (['history', '--limit', '0'], 1), (['history', '--since', 'bad'], 1),
        (['diff', '--from', '1'], 2), (['diff', '--from', '1', '--to', 'current', '--unsaved'], 2),
        (['read', '../edit', '--at', '1'], 1), (['history', '--path', '.NTV'], 1),
        (['rehearse-backup', old_backup, '--to', base / 'unused'], 2),
    ]:
        run(*commands, code=code, readonly=True)
    coverage = body('backup-coverage', old_backup, readonly=True)
    assert not coverage['current_saved_covered'] and coverage['unsaved']['status'] == 'not_inspected'
    coverage = body('backup-coverage', old_backup, '--unsaved', readonly=True)
    assert coverage['unsaved']['changes'][0]['path'] == 'edit'
    assert 'not fully covered' in run('backup-coverage', old_backup, human=True, readonly=True)
    body('share', 'edit', '--with', 'agent', '--read', '--write')
    work = Path(body('work', 'history trial', '--with', 'agent')['work']['directory'])
    (work / 'edit').write_text('agent saved\n')
    body('save', 'unique agent intent', cwd=work)
    visible = body('history', '--text', 'unique agent', cwd=work, readonly=True)
    selector = str(visible['history'][0]['state'])
    assert base64.b64decode(body('read', 'edit', '--at', selector, cwd=work, readonly=True)['bytes_base64']) == b'agent saved\n'
    for command in [['read', 'hidden', '--at', 'current'], ['read', 'hidden', '--at', '99999'],
                    ['diff', '--from', '99999', '--to', 'current', '--path', 'hidden'],
                    ['history', '--path', 'hidden'], ['backup-coverage', old_backup],
                    ['backup-coverage', base / 'missing']]:
        denied = run(*command, cwd=work, code=1, readonly=True)
        assert denied['error']['code'] == 'UNAVAILABLE'
    latest = base / 'latest.ntvb'
    body('backup', '--output', latest)
    for command in [['history'], ['read', 'edit', '--at', 'current'],
                    ['backup-coverage', latest]]:
        run('--request-id', str(uuid.uuid4()), *command, code=2, readonly=True)
    live_before = {str(p): fingerprint(p) for p in [root, store, data]}
    target = base / 'rehearsal'
    request = str(uuid.uuid4())
    report = body('--request-id', request, 'rehearse-backup', latest, '--to', target)
    assert report['files'] == 2 and (target / 'files/edit').read_bytes() == b'three\n'
    assert body('--request-id', request, 'rehearse-backup', latest, '--to', target, readonly=True) == report
    assert live_before == {str(p): fingerprint(p) for p in [root, store, data]}
    existing = base / 'existing'
    existing.mkdir(mode=0o700)
    run('--request-id', str(uuid.uuid4()), 'rehearse-backup', latest, '--to', existing, code=1, readonly=True)
    linked = base / 'link'
    linked.symlink_to(existing, target_is_directory=True)
    run('--request-id', str(uuid.uuid4()), 'rehearse-backup', latest, '--to', linked, code=1, readonly=True)
    for destination in [root / 'out', store / 'out', data / 'out']:
        run('--request-id', str(uuid.uuid4()), 'rehearse-backup', latest, '--to', destination, code=1, readonly=True)
    run('--request-id', str(uuid.uuid4()), 'rehearse-backup', latest, '--to', base / 'denied', cwd=work, code=1, readonly=True)
    for point in ['rehearsal_requested', 'rehearsal_extracted', 'rehearsal_verified',
                  'rehearsal_materialized', 'rehearsal_ready', 'rehearsal_published']:
        destination = base / point
        ready = base / (point + '.ready')
        request = str(uuid.uuid4())
        cmd = [str(binary), '--json', '--request-id', request, 'rehearse-backup', str(latest), '--to', str(destination)]
        child_env = {**env, 'NTV_TEST_PAUSE_AT': point, 'NTV_TEST_READY_FILE': str(ready)}
        with (base / (point + '.stdout')).open('w') as out, (base / (point + '.stderr')).open('w') as err:
            process = subprocess.Popen(cmd, cwd=root, env=child_env, stdout=out, stderr=err)
            try:
                deadline = time.monotonic() + 45
                while not ready.exists() and process.poll() is None and time.monotonic() < deadline:
                    time.sleep(0.025)
                assert ready.exists() and process.poll() is None, point
                process.kill()
                assert process.wait(timeout=10) == -9
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait(timeout=10)
        events.append({'SIGKILL': point, 'request': request})
        body('--request-id', request, 'rehearse-backup', latest, '--to', destination)
        assert (destination / 'files/edit').read_bytes() == b'three\n'
        assert live_before == {str(p): fingerprint(p) for p in [root, store, data]}
    (base / 'events.json').write_text(json.dumps(events, indent=2))
    result = {'cli_events': len(events), 'unchanged_tree_checks': sum(bool(e.get('unchanged_tree')) for e in events),
              'sigkill_points': 6, 'live_source_store_registry_unchanged': True}
    (base / 'result.json').write_text(json.dumps(result, indent=2))
    print(json.dumps(result))


if __name__ == '__main__':
    main()
