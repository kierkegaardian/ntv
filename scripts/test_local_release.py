#!/usr/bin/env python3
"""Read-only readiness, discovery and pre-upgrade backup regressions."""
import hashlib
import json
import subprocess
import time
from pathlib import Path
from qualification_support import BIN, Project, RECORDS, request, run


def hashes(root):
    return {str(p.relative_to(root)): hashlib.sha256(p.read_bytes()).hexdigest()
            for p in root.rglob('*') if p.is_file() and not p.is_symlink()}


def discovery_and_binding():
    p = Project()
    info = run(p.base, 'interface', env=p.env)['data']
    assert info['release_version'] == '0.3.0'
    assert len(info['build']['source_blake3']) == 64
    names = {c['name'] for c in info['syntax']['commands']}
    assert {'doctor', 'interface', 'session', 'backup'} <= names
    commands = {c['name']:c for c in info['syntax']['commands']}
    permissions = next(g for g in commands['share']['groups'] if g['name'] == 'permissions')
    assert permissions['required'] and permissions['multiple']
    assert set(permissions['arguments']) == {'read','write'}
    resolution = next(g for g in commands['resolve']['groups'] if g['name'] == 'resolution')
    assert resolution['required'] and not resolution['multiple']
    assert next(a for a in commands['ignore']['arguments'] if a['name']=='remove')['requires'] == ['path']
    assert next(a for a in commands['save']['arguments'] if a['name']=='description')['position'] == 1
    run(p.root, 'interface', '--request-id', request(), code=2, env=p.env)
    before = hashes(p.base)
    p.call('doctor')
    assert hashes(p.base) == before
    assert run(p.base, 'doctor', code=1, env=p.env)['error']['code'] == 'NOT_STARTED'
    original = (p.root / '.ntv').read_bytes()
    locator = json.loads(original)
    locator['view_version'] += 1
    (p.root / '.ntv').write_text(json.dumps(locator))
    assert p.call('doctor', code=4)['error']['code'] == 'STALE_STATE'
    (p.root / '.ntv').unlink()
    kept = p.base / 'locator-copy'
    kept.write_bytes(original)
    (p.root / '.ntv').symlink_to(kept)
    assert p.call('doctor', code=1)['error']['code'] == 'INVALID_BINDING'
    assert kept.read_bytes() == original


def scoped_diagnostics():
    p = Project()
    worker = p.work()
    expected = run(worker, 'doctor', env=p.env)
    assert expected['data']['scope'] == 'assigned_view'
    assert all(c['check'] != 'recovery' for c in expected['data']['checks'])
    for word in ('objects', str(p.store), 'project_id', 'manifest', 'snapshots'):
        assert word not in json.dumps(expected)
    p.write('private', 'NTV_FAKE_READINESS_CANARY_9c01')
    p.call('save', 'private owner progress')
    assert run(worker, 'doctor', env=p.env) == expected
    # Global pending activity must not become a worker existence signal.
    (p.store / 'transaction.json').write_text('{}')
    before = hashes(p.base)
    assert run(worker, 'doctor', env=p.env) == expected
    assert p.call('doctor', code=5)['error']['code'] == 'RECOVERY_PENDING'
    assert hashes(p.base) == before
    (p.store / 'transaction.json').unlink()
    p.call('share', 'edit', '--with', 'bot', '--write', '--deny')
    assert run(worker, 'doctor', code=4, env=p.env)['error']['code'] == 'REFRESH_REQUIRED'
    sid = p.call('sessions', 'task')['data']['sessions'][0]['id']
    p.call('session', 'revoke', sid)
    assert run(worker, 'doctor', code=1, env=p.env)['error']['code'] == 'SESSION_REVOKED'
    # Interface is static public syntax even when view authority is revoked.
    run(worker, 'interface', env=p.env)


def interruption():
    p = Project()
    p.write('edit', 'preserve a pending save')
    args = ['save', 'pending', '--request-id', request()]
    p.kill(p.root, args, 'journal_prepared')
    before = hashes(p.base)
    for _ in range(2):
        assert p.call('doctor', code=5)['error']['code'] == 'RECOVERY_PENDING'
    assert hashes(p.base) == before
    p.call(*args)
    p.call('doctor')
    p.call('verify')


def legacy_backup():
    p = Project()
    # Minimal legacy fixture; real format-1 source store is rehearsed separately.
    meta = json.loads((p.store / 'project.json').read_text())
    meta['format'] = 1
    (p.store / 'project.json').write_text(json.dumps(meta))
    before = hashes(p.store)
    assert p.call('doctor', code=1)['error']['code'] == 'UPGRADE_REQUIRED'
    bundle = p.base / 'pre-upgrade.ntvb'
    p.call('backup', '--pre-upgrade', '--output', bundle)
    assert hashes(p.store) == before
    assert p.call('backup', '--pre-upgrade', '--output', bundle, code=1)['outcome'] == 'failed'
    p.call('backup', '--pre-upgrade', '--output', p.store / 'bad.ntvb', code=1)
    p.call('backup', '--pre-upgrade', '--output', p.root / 'bad.ntvb', code=1)
    for parent in (p.root / 'must-not-create', p.store / 'must-not-create', p.base / 'missing-parent'):
        p.call('backup', '--pre-upgrade', '--output', parent / 'bad.ntvb', code=1)
        assert not parent.exists()
    p.call('backup', '--pre-upgrade', '--output', p.base / 'unused', '--request-id', request(), code=2)
    p.call('upgrade')
    p.call('doctor')
    p.call('verify')
    worker = p.work()
    run(worker, 'backup', '--pre-upgrade', '--output', p.base / 'denied', code=1, env=p.env)
    assert not (p.base / 'denied').exists()


def backup_publication():
    p = Project()
    output = p.base / 'dangling-output'
    output.symlink_to(p.base / 'absent-target')
    p.call('backup', '--pre-upgrade', '--output', output, code=1)
    assert output.is_symlink() and output.readlink() == p.base / 'absent-target'
    # Pause one store after selection; another store publishes to the same
    # destination. Kill/retry the first and prove the existing bundle is preserved.
    q = Project()
    shared = p.base / 'competing.ntvb'
    ready = p.base / 'backup-ready'
    env = {**p.env, 'NTV_TEST_PAUSE_AT':'backup_output_ready', 'NTV_TEST_READY_FILE':str(ready)}
    process = subprocess.Popen([BIN,'--json','backup','--pre-upgrade','--output',str(shared)],
        cwd=p.root,env=env,stdout=subprocess.PIPE,stderr=subprocess.PIPE)
    deadline=time.monotonic()+10
    while not ready.exists():
        assert process.poll() is None and time.monotonic()<deadline
        time.sleep(.01)
    q.call('backup','--pre-upgrade','--output',shared)
    preserved=shared.read_bytes()
    process.kill();process.communicate(timeout=5)
    p.call('backup','--pre-upgrade','--output',shared,code=1)
    assert shared.read_bytes()==preserved
    # Separate processes racing without the pause exercise atomic publication.
    raced=p.base/'raced.ntvb'
    workers=[subprocess.Popen([BIN,'--json','backup','--pre-upgrade','--output',str(raced)],
        cwd=x.root,env=x.env,stdout=subprocess.PIPE,stderr=subprocess.PIPE) for x in (p,q)]
    replies=[]
    for worker in workers:
        stdout,stderr=worker.communicate(timeout=10);json.loads(stdout);replies.append(worker.returncode)
    assert sorted(replies)==[0,1]


if __name__ == '__main__':
    discovery_and_binding()
    scoped_diagnostics()
    interruption()
    legacy_backup()
    backup_publication()
    print(json.dumps({'suite':'local_release','passed':True,'recorded_steps':len(RECORDS), 'extra_publication_processes':3, 'sigkills':2, 'checks':RECORDS}, indent=2))
