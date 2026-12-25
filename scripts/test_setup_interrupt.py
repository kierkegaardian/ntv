#!/usr/bin/env python3
"""SIGKILL actual release setup after activation, then resume exact arguments."""
from __future__ import annotations
import json
import os
from pathlib import Path
import signal
import subprocess
import tempfile
import time
from setup_test_support import PACKAGE, call, native

with tempfile.TemporaryDirectory(prefix='ntv-setup-interrupt-',dir='/var/tmp') as directory:
    root=Path(directory);project=root/'project';project.mkdir()
    for n in range(2500): (project/f'file-{n:04}').write_text('source-'+str(n))
    args=[str(PACKAGE/'ntv-setup'),'--json','--project',str(project),'--prefix',str(root/'prefix'),'--data-dir',str(root/'data')]
    child=subprocess.Popen(args,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
    phase=None
    try:
        deadline=time.monotonic()+40
        records=root/'prefix/share/ntv/setup'
        while time.monotonic()<deadline:
            for path in records.glob('*.json'):
                try: receipt=json.loads(path.read_text())
                except (OSError,json.JSONDecodeError): continue
                if receipt['phase']=='installed':
                    phase='installed';child.send_signal(signal.SIGKILL);break
            if phase: break
            assert child.poll() is None,child.communicate()
            time.sleep(.001)
        assert phase=='installed'
        child.communicate(timeout=10)
        assert child.returncode==-signal.SIGKILL
        assert (root/'prefix/bin/ntv').exists()
        result=call(root,'--project',project)
        assert result['phase']=='complete'
        history=native(root,project,'history')['data']['history'];assert len(history)==1
        restored=root/'restored';native(root,project,'restore','current','--to',restored)
        assert all((restored/p.name).read_bytes()==p.read_bytes() for p in project.iterdir() if p.name!='.ntv')
        print(json.dumps({'passed':True,'killed_phase':phase,'files_restored':2500,'history_entries':len(history)},indent=2))
    finally:
        if child.poll() is None: child.kill();child.communicate()
