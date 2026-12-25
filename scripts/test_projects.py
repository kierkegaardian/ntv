#!/usr/bin/env python3
"""Disposable owner project overview, CLI privacy and no-write qualification."""
from __future__ import annotations

import argparse
import fcntl
import hashlib
import json
import os
from pathlib import Path
import subprocess
import uuid

from test_operational_visibility import fingerprint


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--ntv', type=Path, required=True)
    parser.add_argument('--evidence', type=Path, required=True)
    parser.add_argument('--without-fault-hooks', action='store_true',
                        help='qualify ordinary release behavior; omit interrupted-transaction injection')
    args = parser.parse_args()
    binary, base = args.ntv.resolve(strict=True), args.evidence.absolute()
    assert not base.exists(), 'use new evidence'
    assert all(not (p / '.ntv').exists() for p in base.parents), 'use external evidence'
    base.mkdir(mode=0o700, parents=True)
    root, store, data = base / 'owner', base / 'store', base / 'data'
    root.mkdir(mode=0o700)
    canary = 'FAKE-PROJECTS-CONTENT-' + str(uuid.uuid4())
    (root / 'private').write_text(canary)
    (root / 'edit').write_text('first\n')
    env = {**os.environ, 'NTV_DATA_DIR': str(data)}
    env.pop('NTV_TEST_FAILPOINT', None)
    records: list[dict] = []

    def run(*command: str | Path, cwd: Path = root, code: int = 0,
            readonly: bool = True, human: bool = False, extra: dict | None = None):
        before = fingerprint(base) if readonly else None
        result = subprocess.run([str(binary), *([] if human else ['--json']), *map(str, command)],
                                cwd=cwd, env={**env, **(extra or {})}, capture_output=True,
                                text=True, timeout=20)
        assert result.returncode == code, (command, result.returncode, result.stdout, result.stderr)
        assert canary not in result.stdout + result.stderr
        if readonly:
            assert before == fingerprint(base), command
        records.append({'args': list(map(str, command)), 'cwd': str(cwd), 'exit': code,
                        'stdout': result.stdout, 'stderr': result.stderr, 'unchanged_tree': readonly})
        return result.stdout if human else json.loads(result.stdout)

    run('projects', cwd=base)
    assert not data.exists()
    run('start', '--store', store, readonly=False)
    run('share', 'edit', '--with', 'agent', '--read', '--write', readonly=False)
    worker = Path(run('work', 'overview trial', '--with', 'agent', readonly=False)['data']['work']['directory'])
    first = run('projects')
    assert first == run('projects') == run('projects', cwd=base)
    assert first == run('projects', extra={'USER': 'FAKE-OTHER-ATTRIBUTION-' + str(uuid.uuid4())})
    assert 'Last save #1' in run('projects', human=True)
    assert first['data']['projects'][0]['store_format'] == 5
    (root / 'edit').write_text('unsaved\n')
    assert first == run('projects')
    assert first == run('projects', '--data-dir', data, '--data-dir', data)
    run('--request-id', str(uuid.uuid4()), 'projects', code=2)
    run('--expected-version', 'v-unused', 'projects', code=2)
    for path in [data, base / 'missing', base / 'fifo-selection']:
        if path.name == 'fifo-selection':
            os.mkfifo(path, 0o600)
        result = run('projects', '--data-dir', path, cwd=worker, code=1)
        assert result['error']['code'] == 'UNAVAILABLE'
        assert result == run('projects', cwd=worker, code=1)
    run('share', 'edit', '--with', 'agent', '--read', '--deny', readonly=False)
    run('projects', cwd=worker, code=1)
    for path in ['', 'a/../b', 'a//b', 'a/./b', 'a\\b', 'data/', '//data']:
        run('projects', '--data-dir', path, code=2 if path == '' else 1)
    run('projects', *sum((['--data-dir', str(data)] for _ in range(17)), []), code=1)
    alias = base / 'data-alias'
    alias.symlink_to(data, target_is_directory=True)
    empty = run('projects', '--data-dir', alias)
    assert empty['data']['projects'] == []
    assert run('projects', '--data-dir', base / 'missing')['data']['projects'] == []

    # An unrelated authenticated caller does not authorize malformed target views.
    hidden = base / ('FAKE-HIDDEN-' + str(uuid.uuid4()))
    hidden.mkdir(mode=0o700)
    hidden_store = base / ('FAKE-STORE-' + str(uuid.uuid4()))
    run('start', '--store', hidden_store, cwd=hidden, readonly=False)
    locator = (hidden / '.ntv').read_bytes()
    (hidden / '.ntv').unlink()
    assert first == run('projects')
    (hidden / '.ntv').write_bytes(locator)
    current = run('projects')
    assert len(current['data']['projects']) == 2
    with (hidden_store / 'lock').open('rb') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        assert first == run('projects')
        run('projects', cwd=hidden, code=1)
    # Concurrent callers with overlapping registries cannot deadlock each other.
    before = fingerprint(base)
    commands = [subprocess.Popen([str(binary), '--json', 'projects'], cwd=p, env=env,
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
                for p in [root, hidden]]
    completed = 0
    for process in commands:
        stdout, stderr = process.communicate(timeout=10)
        reply = json.loads(stdout)
        assert not stderr and canary not in stdout
        if process.returncode == 0:
            assert reply['outcome'] == 'completed'
            completed += 1
        else:
            # A peer may already hold this caller's store while enumerating it.
            # Caller authorization fails closed under the nonblocking contract.
            assert process.returncode == 1, (stdout, stderr)
            assert reply['outcome'] == 'failed' and reply['data'] is None
            assert reply['error']['code'] == 'UNAVAILABLE'
    assert completed >= 1
    assert before == fingerprint(base)
    for caller in [root, hidden]:
        assert len(run('projects', cwd=caller)['data']['projects']) == 2
    records.append({'event': 'concurrent overlapping registry callers', 'unchanged_tree': True})

    backup = base / 'good.ntvb'
    run('backup', '--output', backup, readonly=False)
    alternate = base / 'alternate-data'
    alternate_env = {'NTV_DATA_DIR': str(alternate)}
    detached = base / 'detached-store'
    run('restore-backup', backup, '--store', detached, cwd=base, extra=alternate_env, readonly=False)
    project_id = json.loads((detached / 'project.json').read_text())['id']
    recovered = base / 'detached-owner'
    run('recover', project_id, '--to', recovered, cwd=base, extra=alternate_env, readonly=False)
    selected = ['--data-dir', data, '--data-dir', alternate]
    both = run('projects', *selected)
    assert len(both['data']['projects']) == 3
    assert both == run('projects', '--data-dir', alternate, '--data-dir', data)
    run('projects', '--data-dir', alternate, cwd=recovered, code=1)
    assert len(run('projects', cwd=recovered, extra=alternate_env)['data']['projects']) == 1
    # A second owner directory can become stale despite matching its own locator.
    second_owner = base / 'second-owner'
    run('recover', project_id, '--to', second_owner, cwd=base, readonly=False)
    (second_owner / 'edit').write_text('new saved content\n')
    run('save', 'current head\nwith escaped line', cwd=second_owner, readonly=False)
    run('projects', code=1)
    overview = run('projects', cwd=second_owner)
    owner_row = next(p for p in overview['data']['projects'] if p['store'] == str(store))
    assert [p['code'] for p in owner_row['owner_directories']] == ['STALE_STATE', 'READY']
    assert '\\nwith escaped line' in run('projects', cwd=second_owner, human=True)

    # A real interrupted transaction stays untouched and suppresses saved metadata.
    (second_owner / 'edit').write_text('pending\n')
    if args.without_fault_hooks:
        assert not run('interface')['data']['build']['development_fault_hooks']
        run('save', 'release overview test', cwd=second_owner, readonly=False)
    else:
        run('save', 'pending overview test', cwd=second_owner, code=5, readonly=False,
            extra={'NTV_TEST_FAILPOINT': 'journal_prepared'})
        pending = run('projects', cwd=base)
        row = next(p for p in pending['data']['projects'] if p['store'] == str(store))
        assert row['code'] == 'RECOVERY_PENDING' and row['saved'] is None
        run('projects', cwd=second_owner, code=1)
        run('status', cwd=second_owner, code=5)
        run('resume', cwd=second_owner, readonly=False)
    # Offline archive payload is neither opened nor required by metadata overview.
    archive = base / 'history.ntva'
    options = ['--keep-from', 'current', '--all', '--output', archive]
    plan = run('archive', *options, '--preview', cwd=second_owner)['data']['plan']
    run('archive', *options, '--plan', plan, cwd=second_owner, readonly=False)
    archive.rename(base / 'offline.ntva')
    run('projects', cwd=second_owner)
    # Legacy, corrupt and oversized state are metadata diagnostics, not recovery.
    project_file = store / 'project.json'
    saved_project = project_file.read_bytes()
    for version in [1, 2, 3]:
        v = json.loads(saved_project)
        v['format'] = version
        project_file.write_text(json.dumps(v))
        row = next(p for p in run('projects', cwd=base)['data']['projects'] if p['store'] == str(store))
        assert row['compatibility'] == 'UPGRADE_REQUIRED'
    project_file.write_bytes(saved_project)
    state = store / 'state.json'
    saved_state = state.read_bytes()
    for value in [b'corrupt', b'{}', b'x' * (1024 * 1024 + 1)]:
        state.write_bytes(value)
        row = next(p for p in run('projects', cwd=base)['data']['projects'] if p['store'] == str(store))
        assert row['code'] == 'METADATA_UNAVAILABLE' and row['saved'] is None
    state.write_bytes(saved_state)
    original_state = json.loads(saved_state)
    for next_operation in [0, 1]:
        damaged = {**original_state, 'next_operation': next_operation}
        state.write_text(json.dumps(damaged))
        row = next(p for p in run('projects', cwd=base)['data']['projects'] if p['store'] == str(store))
        assert row['code'] == 'METADATA_UNAVAILABLE'
        run('projects', cwd=second_owner, code=1)
    state.write_bytes(saved_state)
    head = store / 'snapshots' / (original_state['head'] + '.json')
    head_bytes = head.read_bytes()
    for field, value in [('sequence', original_state['next_operation']), ('manifest', 'not-a-manifest-digest')]:
        head.write_text(json.dumps({**json.loads(head_bytes), field: value}))
        row = next(p for p in run('projects', cwd=base)['data']['projects'] if p['store'] == str(store))
        assert row['code'] == 'METADATA_UNAVAILABLE'
        run('projects', cwd=second_owner, code=1)
    head.write_bytes(head_bytes)
    interface = run('interface')['data']
    assert 'owner-project-overview' in interface['features']
    assert 'projects' in interface['request_flags']['read_only_exclusions']
    assert any(c['name'] == 'projects' for c in interface['syntax']['commands'])
    report = {'result': 'PASS', 'commands_and_events': len(records),
              'unchanged_tree_checks': sum(r['unchanged_tree'] for r in records),
              'binary': str(binary), 'binary_sha256': hashlib.sha256(binary.read_bytes()).hexdigest(),
              'limits': 'Disposable trusted-host proof; atime excluded; no live activation or pilot credit.',
              'records': records}
    (base / 'report.json').write_text(json.dumps(report, indent=2) + '\n')
    print(json.dumps({k: v for k, v in report.items() if k != 'records'}, indent=2))


if __name__ == '__main__':
    main()
