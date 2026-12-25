#!/usr/bin/env python3
"""Retained CLI, interruption and old-client proof for selective recovery."""
from __future__ import annotations

import argparse
import json
import os
import re
from pathlib import Path
import subprocess
import time
import uuid

from test_operational_visibility import fingerprint
from release_trial_support import new_external_directory


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--ntv', type=Path, required=True)
    parser.add_argument('--old', type=Path)
    parser.add_argument('--evidence', type=Path, required=True)
    parser.add_argument('--release', action='store_true')
    args = parser.parse_args()
    binary = args.ntv.resolve(strict=True)
    base = new_external_directory(Path(__file__).resolve().parents[1], args.evidence)
    events: list[dict] = []

    def trial(name: str, starter: Path | None = None) -> tuple[Path, dict[str, str]]:
        """`starter` creates the store (a retained release keeps its format)."""
        folder = base / name
        root = folder / 'project'
        root.mkdir(parents=True, mode=0o700)
        env = {k: v for k, v in os.environ.items() if not k.startswith('NTV_TEST_')}
        env['NTV_DATA_DIR'] = str(folder / 'data')
        (root / 'a').write_text('original\n')
        (root / 'b').write_text('baseline\n')
        run(root, env, 'start', '--store', folder / 'store', selected_binary=starter or binary)
        (root / 'a').write_text('saved\n')
        run(root, env, 'save', 'second')
        (root / 'a').write_text('displaced\n')
        (root / 'b').write_text('unrelated\n')
        return root, env

    def run(root: Path, env: dict[str, str], *cmd: object, code: int = 0,
            readonly: bool = False, selected_binary: Path = binary) -> dict:
        before = fingerprint(root.parent) if readonly else None
        p = subprocess.run([str(selected_binary), '--json', *map(str, cmd)], cwd=root,
                           env=env, capture_output=True, text=True, timeout=60)
        event = {'args': list(map(str, cmd)), 'cwd': str(root), 'binary': str(selected_binary),
                 'exit': p.returncode, 'stdout': p.stdout, 'stderr': p.stderr, 'readonly': readonly}
        events.append(event)
        assert p.returncode == code, event
        if readonly:
            assert fingerprint(root.parent) == before, event
        return json.loads(p.stdout)

    def plan(root: Path, env: dict[str, str], state: str = '1') -> list[object]:
        report = run(root, env, 'restore', state, '--in-place', '--path', 'a', '--preview', readonly=True)
        return ['--request-id', str(uuid.uuid4()), 'restore', state, '--in-place', '--path', 'a',
                '--plan', report['data']['plan']]

    # With a retained release, the store is its format (4): this release keeps
    # it readable there. A format 5 store is checked separately below.
    old = args.old.resolve(strict=True) if args.old else None
    root, env = trial('normal', old)
    command = plan(root, env)
    first = run(root, env, *command)
    assert first['data']['request_id'] == command[1]
    assert (root / 'a').read_text() == 'original\n'
    assert (root / 'b').read_text() == 'unrelated\n'
    assert run(root, env, 'status')['data']['changes'] == [{'path': 'b', 'kind': 'changed'}]
    (root / 'a').write_text('later\n')
    assert run(root, env, *command, readonly=True) == first
    assert (root / 'a').read_text() == 'later\n'
    run(root, env, 'undo')
    assert (root / 'a').read_text() == 'displaced\n'
    assert run(root, env, 'status')['data']['changes'] == [{'path': 'b', 'kind': 'changed'}]
    run(root, env, 'redo')
    assert (root / 'a').read_text() == 'later\n'
    run(root, env, 'verify')
    for cmd in [
        ['restore', '--in-place', '--path', 'a'],
        ['restore', '--in-place', '--preview'],
        ['restore', '--preview', '--to', root.parent / 'wrong'],
        ['restore', '--in-place', '--path', 'a', '--preview', '--plan', 'bad'],
        ['restore', '--in-place', '--path', 'a', '--preview', '--request-id', str(uuid.uuid4())],
    ]:
        run(root, env, *cmd, code=2, readonly=True)
    if old:
        legacy = ['--request-id', str(uuid.uuid4()), 'restore', '1', '--path', 'a',
                  '--to', root.parent / 'legacy-output']
        legacy_result = run(root, env, *legacy, selected_binary=old)
        assert run(root, env, *legacy, readonly=True) == legacy_result
        for cmd in [['doctor'], ['verify'], ['read', 'a'], ['history']]:
            run(root, env, *cmd, selected_binary=old)
        bundle = root.parent / 'old-backup.ntvb'
        run(root, env, 'backup', '--output', bundle, selected_binary=old)
        run(root, env, '--request-id', str(uuid.uuid4()), 'rehearse-backup', bundle,
            '--to', root.parent / 'old-rehearsal', selected_binary=old)
        run(root, env, 'verify')
        # Format 5 (this release's own start): the same flow, and the retained
        # release refuses the store without changing it.
        root, env = trial('format5')
        command = plan(root, env)
        run(root, env, *command)
        assert (root / 'a').read_text() == 'original\n'
        run(root, env, 'undo')
        run(root, env, 'redo')
        run(root, env, 'verify')
        for cmd in [['status'], ['verify'], ['history'], ['read', 'a']]:
            run(root, env, *cmd, code=1, readonly=True, selected_binary=old)

    # No-op does not turn selected or unrelated dirty work into a save.
    root, env = trial('noop')
    (root / 'a').write_text('original\n')
    before = run(root, env, 'status')['data']['changes']
    result = run(root, env, *plan(root, env))
    assert result['data']['changed'] == 0
    assert run(root, env, 'status')['data']['changes'] == before

    root, env = trial('stale')
    command = plan(root, env)
    (root / 'b').write_text('new unrelated\n')
    assert run(root, env, *command, code=4, readonly=True)['error']['code'] == 'STALE_STATE'
    before = fingerprint(root.parent)
    rejected = subprocess.run(['python3', str(Path(__file__).resolve()), '--ntv', str(binary),
                               '--evidence', str(root / 'nested-proof')],
                              capture_output=True, text=True, timeout=30)
    assert rejected.returncode != 0 and not (root / 'nested-proof').exists()
    assert fingerprint(root.parent) == before

    faults = [] if args.release else [
        ('journal_prepared', 1), ('selected_safety_saved', 1), ('journal_prepared', 2),
        ('materialize_written', 1), ('materialization_complete', 2),
        ('locator_updated', 2), ('metadata_updated', 2), ('state_published', 2), ('receipt_ready', 1),
    ]
    for index, (point, occurrence) in enumerate(faults):
        root, env = trial(f'kill-{index}-{point}')
        command = plan(root, env, 'previous')
        ready = root.parent / 'ready'
        child_env = {**env, 'NTV_TEST_PAUSE_AT': point, 'NTV_TEST_PAUSE_OCCURRENCE': str(occurrence),
                     'NTV_TEST_READY_FILE': str(ready)}
        with (root.parent / 'interrupted.stdout').open('w') as stdout, (root.parent / 'interrupted.stderr').open('w') as stderr:
            process = subprocess.Popen([str(binary), '--json', *map(str, command)], cwd=root,
                                       env=child_env, stdout=stdout, stderr=stderr)
            deadline = time.monotonic() + 30
            while not ready.exists() and process.poll() is None and time.monotonic() < deadline:
                time.sleep(0.02)
            assert ready.exists(), (point, process.poll())
            process.kill()
            process.wait(timeout=10)
        store = root.parent / 'store'
        if (store / 'transaction.json').exists():
            report = run(root, env, 'restore', '1', '--in-place', '--path', 'a', '--preview',
                         code=5, readonly=True)
            assert report['error']['code'] == 'RECOVERY_PENDING'
        completed = run(root, env, *command)
        assert (root / 'a').read_text() == 'original\n'
        assert (root / 'b').read_text() == 'unrelated\n'
        assert run(root, env, *command, readonly=True) == completed
        run(root, env, 'verify')
        run(root, env, 'undo')
        assert (root / 'a').read_text() == 'displaced\n'
        assert run(root, env, 'status')['data']['changes'] == [{'path': 'b', 'kind': 'changed'}]

    if not args.release:
        root, env = trial('human-retry')
        command = plan(root, env)[2:]
        interrupted = subprocess.run([str(binary), '--verbose', *map(str, command)], cwd=root,
                                    env={**env, 'NTV_TEST_FAILPOINT': 'selected_safety_saved'},
                                    capture_output=True, text=True, timeout=60)
        assert interrupted.returncode == 5, interrupted
        match = re.search(r'Request ID: ([0-9a-f-]{36})', interrupted.stderr)
        assert match, interrupted.stderr
        run(root, env, '--request-id', match[1], *command)
        assert (root / 'a').read_text() == 'original\n'

        # Without --verbose no ID is shown; running the same command again
        # finds and finishes the interrupted request (0.6.5).
        root, env = trial('automatic-retry')
        command = plan(root, env)[2:]
        interrupted = subprocess.run([str(binary), *map(str, command)], cwd=root,
                                    env={**env, 'NTV_TEST_FAILPOINT': 'selected_safety_saved'},
                                    capture_output=True, text=True, timeout=60)
        assert interrupted.returncode == 5, interrupted
        assert not re.search(r'[0-9a-f]{8}-[0-9a-f]{4}-', interrupted.stderr), interrupted.stderr
        def safety_saves() -> int:
            return sum(e['intent'] == 'automatic safety save before restore'
                       for e in run(root, env, 'history')['data']['history'])
        assert safety_saves() == 1
        finished = run(root, env, *command)
        assert (root / 'a').read_text() == 'original\n'
        assert finished['data']['changed'] == 1, finished
        assert safety_saves() == 1  # the earlier request was finished, not repeated
        run(root, env, 'verify')

        root, env = trial('undo-retry')
        run(root, env, *plan(root, env))
        (root / 'a').write_text('post-recovery edit\n')
        undo = ['--request-id', str(uuid.uuid4()), 'undo']
        run(root, {**env, 'NTV_TEST_FAILPOINT': 'navigation_captured'}, *undo, code=5)
        result = run(root, env, *undo)
        assert (root / 'a').read_text() == 'displaced\n'
        assert run(root, env, *undo, readonly=True) == result
        run(root, env, 'redo')
        assert (root / 'a').read_text() == 'post-recovery edit\n'
        run(root, env, 'verify')

        root, env = trial('post-safety-edit')
        command = plan(root, env)
        run(root, {**env, 'NTV_TEST_FAILPOINT': 'selected_safety_saved'}, *command, code=5)
        (root / 'a').write_text('newer unsaved\n')
        run(root, env, *command, code=5, readonly=True)
        assert (root / 'a').read_text() == 'newer unsaved\n'
        # Reconcile deliberately to the accepted bytes, then exact retry completes.
        (root / 'a').write_text('displaced\n')
        run(root, env, *command)
        run(root, env, 'verify')
    (base / 'events.json').write_text(json.dumps(events, indent=2))
    result = {'commands': len(events), 'unchanged_tree_checks': sum(e['readonly'] for e in events),
              'sigkill_points': len(faults), 'release': args.release, 'status': 'PASS'}
    (base / 'result.json').write_text(json.dumps(result, indent=2))
    print(json.dumps(result))


if __name__ == '__main__':
    main()
