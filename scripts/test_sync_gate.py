#!/usr/bin/env python3
"""The key gate for a sync server: `ntv sync` works through it, and nothing
else does. Requires NTV_BIN."""
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys
import tempfile

import ntv_sync_gate as gate

HERE = Path(__file__).resolve().parent
SOURCE = HERE.parent / 'crates/ntv-core/src/sync/place_scripts.rs'
FOLDER = '/srv/it\'s "here"/$(touch pwned)'
NAME, DIGEST = '00000007.ntvsync', 'a' * 64
UUID = '01234567-89ab-cdef-0123-456789abcdef'


def request(body: str, folder: str = FOLDER) -> str:
    quoted = "'" + folder.replace("'", "'\\''") + "'"
    script = f'umask 077\nd={quoted}\n{body}\n'
    return "sh -c '" + script.replace("'", "'\\''") + "'"


def filled(script: str, **changed: str) -> str:
    values = {'KNOWN': DIGEST, 'PREVIOUS': '00000006.ntvsync', 'DIGEST': DIGEST,
              'TEMP': UUID, 'SIZE': '68', 'NAME': NAME, **changed}
    script = script.replace('@FLUSH@', gate.FLUSH)
    for name, value in values.items():
        script = script.replace(f'@{name}@', value)
    return script


def same_scripts() -> None:
    found = dict(re.findall(r'const (\w+): &str = r#"(.*?)"#;', SOURCE.read_text(), re.S))
    assert found == {n: getattr(gate, n) for n in ('LATEST', 'FLUSH', 'FOLLOWS', 'ADD')}, \
        'place_scripts.rs changed: change ntv_sync_gate.py with it'


def only_those() -> None:
    first = gate.ADD.replace('@FOLLOWS@', '')
    later = gate.ADD.replace('@FOLLOWS@', gate.FOLLOWS)
    good = [filled(gate.LATEST), filled(gate.LATEST, KNOWN=''), filled(gate.READ),
            filled(first), filled(later)]
    for body in good:
        run = gate.permitted(request(body), FOLDER)
        assert run and re.sub(gate.VALUES['TEMP'], UUID, run) == shlex.split(request(body))[2], body
        assert UUID not in run, 'the name of the copy comes from the server'
        for bad in (body + '\nid', 'id\n' + body, body + '; id', body + '\n', body + ' ',
                    body.replace('$d', '$d/..', 1), body.replace('"', '', 1)):
            assert gate.permitted(request(bad), FOLDER) is None, bad
        assert gate.permitted(request(body, '/srv/other'), FOLDER) is None
        # The team's messages are in the one folder below it.
        assert gate.permitted(request(body, FOLDER + '/team'), FOLDER)
        assert gate.permitted(request(body, FOLDER + '/team/team'), FOLDER) is None
        assert gate.permitted(request(body, FOLDER + '/../team'), FOLDER) is None
        assert gate.permitted(request(body, FOLDER + '/x'), FOLDER) is None
        assert gate.permitted(request(body) + ' x', FOLDER) is None
        assert gate.permitted(request(body) + '; id', FOLDER) is None
    injected = ('$(id)', '`id`', '"; id; "', '../../x', '1 ]; id; [ 1', '', '1\n', '٣')
    for script, names in ((gate.LATEST, ['KNOWN']), (gate.READ, ['NAME']),
                          (later, ['PREVIOUS', 'DIGEST', 'TEMP', 'SIZE', 'NAME'])):
        for name in names:
            for value in injected:
                if name == 'KNOWN' and value == '':
                    continue
                body = filled(script, **{name: value})
                assert gate.permitted(request(body), FOLDER) is None, (name, value)
    # One name has to be the same file throughout.
    mixed = filled(later).replace(NAME, '00000009.ntvsync', 1)
    assert gate.permitted(request(mixed), FOLDER) is None
    for other in ('', 'id', 'bash', 'sh', 'sh -c id', "sh -c '", 'scp -t /tmp',
                  '/usr/lib/openssh/sftp-server', 'internal-sftp', 'rsync --server . /'):
        assert gate.permitted(other, FOLDER) is None, other
    assert gate.permitted(request(filled(gate.READ), './ntv/p'), 'ntv/p')


def leftover_copy(base: Path) -> None:
    """A copy left by a killed upload is the synced file under a second name."""
    folder = base / 'leftover'
    folder.mkdir()
    synced, left = folder / '00000001.ntvsync', folder / f'.ntv-incoming-{UUID}'
    synced.write_text('first' + DIGEST)
    os.link(synced, left)
    data = b'other' + DIGEST.encode()
    for script, name in ((gate.ADD.replace('@FOLLOWS@', ''), synced.name),
                         (gate.ADD.replace('@FOLLOWS@', gate.FOLLOWS), '00000002.ntvsync')):
        body = filled(script, NAME=name, PREVIOUS=synced.name, SIZE=str(len(data)))
        result = subprocess.run([sys.executable, '-I', HERE / 'ntv_sync_gate.py', folder], input=data,
                                env={'SSH_ORIGINAL_COMMAND': request(body, str(folder))},
                                capture_output=True, check=True)
        expected = b'ntv-sync taken\n' if name == synced.name else b'ntv-sync stored\n'
        assert result.stdout == expected, result
        assert synced.read_text() == 'first' + DIGEST, 'a synced file was changed'
        assert left.exists()
    assert len(list(folder.iterdir())) == 3 and (folder / name).stat().st_nlink == 1


def as_a_server(base: Path) -> None:
    """The gate where sshd runs it, with a real NTV on the other end."""
    folder = base / "server/it's a project"
    folder.parent.mkdir()
    ssh = base / 'ssh-to-gate'
    ssh.write_text(f'#!/bin/sh\nSSH_ORIGINAL_COMMAND=$1 exec {sys.executable} -I '
                   f'{shlex.quote(str(HERE / "ntv_sync_gate.py"))} {shlex.quote(str(folder))}\n')
    ssh.chmod(0o755)
    env = {**os.environ, 'NTV_SYNC_PLACE': f'server:{folder}', 'NTV_SYNC_SSH': str(ssh)}
    subprocess.run([sys.executable, HERE / 'test_sync.py'], env=env, check=True, timeout=600)
    assert sorted(p.name for p in folder.iterdir())[0] == '00000001.ntvsync'
    refused = subprocess.run([ssh, 'id'], capture_output=True, text=True)
    assert refused.returncode == 1 and refused.stdout == '' and 'can only sync' in refused.stderr


if __name__ == '__main__':
    same_scripts()
    only_those()
    with tempfile.TemporaryDirectory(prefix='ntv-gate-') as directory:
        leftover_copy(Path(directory))
        as_a_server(Path(directory))
    print('sync gate: ok')
