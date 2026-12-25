#!/usr/bin/env python3
"""Retained-client archive/prefix compatibility and worker navigation."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time
import uuid

p=argparse.ArgumentParser()
p.add_argument('--binary',type=Path,required=True)
p.add_argument('--retained',type=Path,action='append',required=True)
p.add_argument('--legacy-debug',type=Path,required=True)
p.add_argument('--evidence',type=Path,required=True)
a=p.parse_args()
assert not a.evidence.exists()
a.evidence.mkdir(parents=True)
events=[]
def fixture(name,files):
    base=a.evidence/name;base.mkdir();root=base/'project';root.mkdir()
    for path,bytes in files.items():
        dest=root/path;dest.parent.mkdir(parents=True,exist_ok=True);dest.write_bytes(bytes)
    return base,root,{**os.environ,'NTV_DATA_DIR':str(base/'data')}
def run(root,env,*args,binary=None,code=0):
    proc=subprocess.run([str(binary or a.binary),'--json',*map(str,args)],cwd=root,env=env,capture_output=True,text=True,timeout=60)
    reply=json.loads(proc.stdout)
    event={'args':list(map(str,args)),'binary':str(binary or a.binary),'exit':proc.returncode,'reply':reply}
    events.append(event);assert proc.returncode==code,(event,proc.stderr)
    return reply
def fingerprints(*roots):
    return {str(f):hashlib.sha256(f.read_bytes()).hexdigest() for root in roots for f in root.rglob('*') if f.is_file()}
def apply(root,env,state,path):
    options=['restore',state,'--in-place','--path',path]
    token=run(root,env,*options,'--preview')['data']['plan']
    return run(root,env,*options,'--plan',token)

for i,old in enumerate(a.retained):
    base,root,env=fixture('archived-nav-'+str(i),{'a':b'old a','b':b'old b'})
    run(root,env,'start','--store',base/'store',binary=old)
    (root/'a').write_bytes(b'new a');(root/'b').write_bytes(b'new b');run(root,env,'save','new',binary=old)
    options=['archive','--keep-from','current','--path','b','--output',base/'pack']
    plan=run(root,env,*options,'--preview')['data']['plan']
    token=plan['id'] if isinstance(plan,dict) else plan
    run(root,env,*options,'--plan',token)
    (root/'a').write_bytes(b'unsaved a')
    apply(root,env,'1','a');run(root,env,'undo');run(root,env,'redo')
    run(root,env,'verify',binary=old);run(root,env,'backup','--output',base/'old-backup',binary=old)
    run(root,env,'verify')
    preview=run(root,env,'archive','--keep-from','current','--all','--output',base/'pin-preview','--preview')
    events.append({'pin_preview':preview['data']})

    base,root,env=fixture('historical-prefix-'+str(i),{'.ntv-tmp-legacy':b'preserved bytes','a':b'old'})
    run(root,env,'start','--store',base/'store',binary=old)
    run(root,env,'read','.ntv-tmp-legacy')
    run(root,env,'backup','--output',base/'bundle')
    run(root,env,'export-git',base/'git')
    assert (base/'git/.ntv-tmp-legacy').read_bytes()==b'preserved bytes'
    (root/'.ntv-tmp-legacy').unlink();(root/'a').write_bytes(b'new');run(root,env,'save','remove obsolete name')
    before=fingerprints(root,base/'store',base/'data')
    run(root,env,'restore','1','--in-place','--path','.ntv-tmp-legacy','--preview',code=1)
    run(root,env,'undo',code=1)
    assert before==fingerprints(root,base/'store',base/'data')
    assert not (base/'store/transaction.json').exists()
    # A pending old writer can finish its exact previously authorized namespace.
    if i == 0:
        fail={**env,'NTV_TEST_FAILPOINT':'journal_prepared'}
        run(root,fail,'undo',binary=a.legacy_debug,code=5)
        run(root,env,'resume')
        assert (root/'.ntv-tmp-legacy').read_bytes()==b'preserved bytes'
        run(root,env,'status',code=1)
        run(root,env,'verify')

base,root,env=fixture('worker',{'a':b'one','hidden':b'fake-secret-canary-worker-602'})
run(root,env,'start','--store',base/'store');run(root,env,'share','a','--with','bot','--read','--write')
run(root,env,'capabilities','bot','--set','inspect,save,undo')
scope=base/'scope.json'
scope.write_text(json.dumps({'format':1,'operations':['inspect','save','undo'],
    'rules':[{'path':'a','effect':'allow','read':True,'write':True}]}))
work=Path(run(root,env,'work','edit','--with','bot','--scope-file',scope)['data']['work']['directory'])
(work/'a').write_bytes(b'two');run(work,env,'save','two');run(work,env,'undo');run(work,env,'redo')
assert (work/'a').read_bytes()==b'two' and not (work/'hidden').exists()
run(root,env,'refresh','edit');run(work,env,'redo',code=1)
run(root,env,'capabilities','bot','--set','inspect,save');run(work,env,'redo',code=1)
run(root,env,'verify')
(a.evidence/'summary.json').write_text(json.dumps({'passed':True,'events':events},indent=2)+'\n')
print(json.dumps({'passed':True,'events':len(events),'evidence':str(a.evidence)}))
