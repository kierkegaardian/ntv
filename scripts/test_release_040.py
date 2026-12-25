#!/usr/bin/env python3
"""Retained exact-release feature, old-client and installer rollback qualification."""
from __future__ import annotations
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import uuid


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--package', required=True, type=Path)
    parser.add_argument('--old-package', required=True, type=Path)
    parser.add_argument('--evidence', required=True, type=Path)
    parser.add_argument('--expected-release', default='0.4.0')
    args = parser.parse_args()
    package = args.package.resolve(strict=True)
    old_package = args.old_package.resolve(strict=True)
    candidate, old = package / 'ntv', old_package / 'ntv'
    root = args.evidence.absolute()
    assert not root.exists()
    assert all(not (p / '.ntv').exists() for p in root.parents)
    root.mkdir(parents=True, mode=0o700)
    owner = root / 'project'
    owner.mkdir(mode=0o700)
    (owner / 'edit').write_text('first\n')
    env = {k: v for k, v in os.environ.items() if not k.startswith('NTV_TEST_')}
    env['NTV_DATA_DIR'] = str(root / 'data')
    events: list[dict] = []

    def run(*cmd: str | Path, cwd: Path = owner, binary: Path = candidate,
            data: Path | None = None, code: int = 0) -> dict:
        p = subprocess.run([str(binary), '--json', *map(str, cmd)], cwd=cwd,
                           env={**env, **({'NTV_DATA_DIR': str(data)} if data else {})},
                           capture_output=True, text=True, timeout=60)
        entry = {'binary': str(binary), 'cwd': str(cwd), 'args': list(map(str, cmd)),
                 'exit': p.returncode, 'stdout': p.stdout, 'stderr': p.stderr}
        events.append(entry)
        (root / 'events.json').write_text(json.dumps(events, indent=2))
        assert p.returncode == code, entry
        result = json.loads(p.stdout)
        return result.get('data', result) if code == 0 else result

    info = run('interface')
    assert info['release_version'] == args.expected_release
    assert info['build']['profile'] == 'release' and not info['build']['development_fault_hooks']
    assert {'owner-operational-visibility', 'adoption-execution', 'owner-project-overview',
            'history-navigation', 'backup-coverage', 'recovery-rehearsal'} <= set(info['features'])
    run('start', '--store', root / 'store')
    (owner / 'edit').write_text('second\n')
    run('save', 'candidate saved intent')
    found = run('history', '--text', 'candidate saved intent')['history'][0]['state']
    assert base64.b64decode(run('read', 'edit', '--at', str(found))['bytes_base64']) == b'second\n'
    assert '+second' in run('diff', '--from', 'previous', '--to', 'current')['changes'][0]['patch']
    assert run('usage')['local']['files'] > 0
    assert run('projects')['projects']
    run('share', 'edit', '--with', 'worker', '--read', '--write')
    assignment = run('work', 'release work', '--with', 'worker')['work']
    work = Path(assignment['directory'])
    (work / 'edit').write_text('worker saved\n')
    run('save', 'old client work save', binary=old, cwd=work)
    run('inspect', assignment['name'], binary=old)
    run('combine', assignment['name'])
    assert (owner / 'edit').read_text() == 'worker saved\n'
    run('undo', binary=old)
    assert (owner / 'edit').read_text() == 'second\n'
    (owner / 'edit').write_text('old client saved\n')
    run('save', 'old client owner save', binary=old)
    for binary in [old, candidate]:
        run('doctor', binary=binary)
        run('verify', binary=binary)
        assert base64.b64decode(run('read', 'edit', binary=binary)['bytes_base64']) == b'old client saved\n'
    backup = root / 'candidate.ntvb'
    run('backup', '--output', backup)
    assert run('check-backup', backup)['valid']
    (owner / 'edit').write_text('unsaved preserved\n')
    coverage = run('backup-coverage', backup, '--unsaved')
    assert coverage['current_saved_covered'] and coverage['unsaved']['changes']
    request = str(uuid.uuid4())
    rehearsal = root / 'rehearsal'
    first = run('--request-id', request, 'rehearse-backup', backup, '--to', rehearsal)
    assert run('--request-id', request, 'rehearse-backup', backup, '--to', rehearsal) == first
    assert (rehearsal / 'files/edit').read_text() == 'old client saved\n'
    assert (owner / 'edit').read_text() == 'unsaved preserved\n'
    for binary, name in [(old, 'old'), (candidate, 'new')]:
        data = root / (name + '-restore-data')
        restored_store = root / (name + '-restore-store')
        restored_owner = root / (name + '-restore-owner')
        run('restore-backup', backup, '--store', restored_store, cwd=root, binary=binary, data=data)
        project_id = json.loads((restored_store / 'project.json').read_text())['id']
        run('recover', project_id, '--to', restored_owner, cwd=root, binary=binary, data=data)
        run('verify', cwd=restored_owner, binary=binary, data=data)
        assert (restored_owner / 'edit').read_bytes() == (rehearsal / 'files/edit').read_bytes()
        (restored_owner / 'edit').write_text(name + ' roundtrip\n')
        run('save', 'restored client save', cwd=restored_owner, binary=binary, data=data)
        run('backup', '--output', root / (name + '-roundtrip.ntvb'), cwd=restored_owner, binary=binary, data=data)
        run('verify', cwd=restored_owner, binary=candidate, data=data)
    # Adoption and old-client writes in a second disposable project.
    adopt = root / 'adopt'
    adopt.mkdir(mode=0o700)
    (adopt / 'file').write_text('adopted\n')
    copy = root / 'preserved'
    shutil.copytree(adopt, copy)
    plan = run('adopt', '--preview', adopt, cwd=root)['plan']
    rid = str(uuid.uuid4())
    adopt_args = ['adopt', adopt, '--plan', plan, '--preserved-copy', copy,
                  '--store', root / 'adopt-store', '--request-id', rid]
    run(*adopt_args, cwd=root)
    run(*adopt_args, cwd=root)
    (adopt / 'file').write_text('old adopted save\n')
    run('save', 'old client adopted project', cwd=adopt, binary=old)
    run('verify', cwd=adopt)
    assert (copy / 'file').read_text() == 'adopted\n'
    # Actual package installation and switching occur only in a fresh prefix.
    prefix, setup_data = root / 'prefix', root / 'setup-data'
    install_args = ['--install-only', '--prefix', prefix, '--data-dir', setup_data]
    run(*install_args, cwd=root, binary=old_package / 'ntv-setup')
    old_id = hashlib.sha256(old.read_bytes()).hexdigest()
    new_id = hashlib.sha256(candidate.read_bytes()).hexdigest()
    run(*install_args, '--check', cwd=root, binary=package / 'ntv-setup')
    run(*install_args, cwd=root, binary=package / 'ntv-setup')
    assert (prefix / 'bin/ntv').resolve().parent.name == new_id
    run(*install_args, '--activate', old_id, '--request-id', str(uuid.uuid4()),
        cwd=root, binary=old_package / 'ntv-setup')
    assert (prefix / 'bin/ntv').resolve().parent.name == old_id
    run('verify', binary=prefix / 'bin/ntv')
    run(*install_args, '--activate', new_id, '--request-id', str(uuid.uuid4()),
        cwd=root, binary=package / 'ntv-setup')
    assert (prefix / 'bin/ntv').resolve().parent.name == new_id
    run('verify', binary=prefix / 'bin/ntv')
    report = {'status': 'passed', 'commands': len(events), 'candidate_sha256': new_id,
              'retained_sha256': old_id, 'same_store_backward_forward': True,
              'candidate_backup_old_restore': True, 'installer_rollback_forward': True,
              'unsaved_preserved': (owner / 'edit').read_text() == 'unsaved preserved\n'}
    (root / 'result.json').write_text(json.dumps(report, indent=2))
    print(json.dumps(report))


if __name__ == '__main__':
    main()
