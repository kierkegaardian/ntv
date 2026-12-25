#!/usr/bin/env python3
"""Pause native bootstrap and substitute owned paths; assert fail-closed publication."""
from __future__ import annotations
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time

binary = Path(os.environ['NTV_BIN']).resolve()
records: list[dict[str, object]] = []
for point in ('start_store_published', 'start_registry_updated'):
    for target in ('project', 'store', 'data'):
        with tempfile.TemporaryDirectory(prefix='ntv-start-race-') as directory:
            root = Path(directory)
            project, store, data = (root / name for name in ('project', 'store', 'data'))
            project.mkdir()
            (project / 'source').write_text('initial bytes')
            ready, resume = root / 'ready', root / 'resume'
            env = {**os.environ, 'NTV_DATA_DIR': str(data),
                   'NTV_TEST_PAUSE_AT': point, 'NTV_TEST_READY_FILE': str(ready),
                   'NTV_TEST_RESUME_FILE': str(resume)}
            child = subprocess.Popen([str(binary), '--json', 'start', '--store', str(store)],
                                     cwd=project, env=env, stdout=subprocess.PIPE,
                                     stderr=subprocess.PIPE, text=True)
            try:
                deadline = time.monotonic() + 15
                while not ready.exists():
                    assert child.poll() is None, child.communicate()
                    assert time.monotonic() < deadline, 'pause timeout'
                    time.sleep(0.02)
                changed = root / target
                preserved = root / ('preserved-' + target)
                changed.rename(preserved)
                changed.mkdir()
                (changed / 'canary').write_text('NTV_UNIQUE_SUBSTITUTION_D7')
                resume.touch()
                stdout, stderr = child.communicate(timeout=15)
                assert child.returncode != 0, (stdout, stderr)
                assert json.loads(stdout)['outcome'] == 'failed'
                assert sorted(p.name for p in changed.iterdir()) == ['canary']
                assert (changed / 'canary').read_text() == 'NTV_UNIQUE_SUBSTITUTION_D7'
                assert 'NTV_UNIQUE_SUBSTITUTION_D7' not in stdout + stderr
                assert not project.joinpath('.ntv').exists()
                records.append({'point': point, 'substitution': target, 'passed': True})
            finally:
                if child.poll() is None:
                    child.kill()
                    child.communicate()
print(json.dumps({'passed': True, 'cases': records}, indent=2))
