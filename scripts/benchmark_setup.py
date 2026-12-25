#!/usr/bin/env python3
"""Measured disposable setup latency and per-process peak RSS; no performance promise."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
from setup_test_support import PACKAGE

records=[]
with tempfile.TemporaryDirectory(prefix='ntv-setup-benchmark-',dir='/var/tmp') as directory:
    root=Path(directory)
    for name,count,size in [('small',20,1024),('larger',4000,16384)]:
        base=root/name;project=base/'project';project.mkdir(parents=True)
        for index in range(count): (project/f'file-{index:05}').write_bytes(bytes([index%251])*size)
        command=[str(PACKAGE/'ntv-setup'),'--json','--project',str(project),'--prefix',str(base/'prefix'),'--data-dir',str(base/'data')]
        for phase in ['fresh','repeat']:
            started=time.monotonic()
            pid=os.fork()
            if pid==0:
                with (base/(phase+'.json')).open('w') as out:
                    os.dup2(out.fileno(),1)
                    os.execv(command[0],command)
            _,status,usage=os.wait4(pid,0)
            elapsed=time.monotonic()-started
            assert os.waitstatus_to_exitcode(status)==0
            assert json.loads((base/(phase+'.json')).read_text())['project_readiness']=='ready'
            records.append({'fixture':name,'files':count,'bytes':count*size,'phase':phase,'elapsed_seconds':round(elapsed,3),'peak_rss_kib':usage.ru_maxrss})
print(json.dumps({'records':records,'scope':'one local machine; cold filesystem cache not enforced'},indent=2))
