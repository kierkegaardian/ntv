#!/usr/bin/env python3
"""Scripted coding trial using only JSON decisions and the installed CLI."""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import resource
import shutil
import subprocess
import sys
import time
import uuid
from release_trial_support import new_external_directory


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary',type=Path,required=True)
    parser.add_argument('--source',type=Path,required=True)
    parser.add_argument('--destination',type=Path,required=True)
    args=parser.parse_args();root=new_external_directory(args.source, args.destination)
    source=args.source.resolve();owner=root/'owner';owner.mkdir()
    shutil.copytree(source/'crates',owner/'crates')
    for name in ('Cargo.toml','Cargo.lock','README.md'):shutil.copy2(source/name,owner/name)
    env={**os.environ,'NTV_DATA_DIR':str(root/'data')}
    records=[];builds=[];started=time.monotonic()
    def run(cwd,*argv,code=0):
        start=time.monotonic()
        p=subprocess.run([str(args.binary.resolve()),'--json',*map(str,argv)],cwd=cwd,env=env,capture_output=True,text=True,timeout=60)
        reply=json.loads(p.stdout)
        records.append({'argv':list(map(str,argv)),'cwd':str(cwd),'exit':p.returncode,'result':reply,'elapsed_seconds':time.monotonic()-start})
        (root/'commands.json').write_text(json.dumps(records,indent=2)+'\n')
        assert p.returncode==code,(argv,reply,p.stderr)
        return reply
    def build(cwd,label):
        start=time.monotonic()
        wrapper=Path(__file__).resolve().with_name('cargo_disk.py')
        p=subprocess.run([sys.executable,str(wrapper),'test','--workspace','--locked','--offline'],cwd=cwd,env=env,capture_output=True,text=True,timeout=180)
        (root/f'build-{label}.log').write_text(p.stdout+p.stderr)
        builds.append({'label':label,'exit':p.returncode,'elapsed_seconds':time.monotonic()-start})
        assert p.returncode==0,p.stderr
    def storage():return sum(p.stat().st_size for p in (root/'store').rglob('*') if p.is_file())
    run(root,'interface')
    run(owner,'start','--store',root/'store')
    run(owner,'ignore','target')
    run(owner,'share','.','--with','coding-trial','--read')
    name='crates/ntv-cli/src/output.rs'
    run(owner,'share',name,'--with','coding-trial','--read','--write')
    initial_storage=storage()
    data=run(owner,'work','check display escaping','--with','coding-trial','--name','escaping','--executor','scripted-coding-trial')['data']
    a=Path(data['work']['directory']);sid=data['session']['id']
    run(a,'doctor')
    original=(a/name).read_text()
    saved=original+'\n#[cfg(test)]\nmod installed_trial {\n    #[test]\n    fn control_characters_are_escaped() {\n        assert_eq!(super::escaped("a\\nb\\t"), "a\\\\nb\\\\t");\n    }\n}\n'
    (a/name).write_text(saved)
    build(a,'a')
    run(a,'diff','--unsaved')
    rid=str(uuid.uuid4());save_args=['save','cover escaped display controls','--request-id',rid]
    receipt=run(a,*save_args)
    experiment=saved.replace('fn control_characters_are_escaped()', 'fn control_characters_remain_visible()')
    (a/name).write_text(experiment)
    assert run(a,*save_args)==receipt
    owner_note=(owner/'README.md').read_bytes()+b'\nInstalled workflow trial owner note.\n'
    (owner/'README.md').write_bytes(owner_note)
    replacement=run(owner,'session','replace',sid,'--request-id',str(uuid.uuid4()))['data']
    b=Path(replacement['directory'])
    assert b!=a and (a/name).read_text()==(b/name).read_text()==experiment
    saved_read=run(b,'read',name)['data']['bytes_base64']
    assert base64.b64decode(saved_read).decode()==saved
    assert run(a,'save','revoked attempt',code=1)['error']['code']=='SESSION_REVOKED'
    run(b,'doctor');run(b,'status');run(b,'save','keep clearer regression test name','--request-id',str(uuid.uuid4()))
    build(b,'replacement')
    run(owner,'inspect','escaping');run(owner,'combine','escaping')
    assert (owner/name).read_text()==experiment and (owner/'README.md').read_bytes()==owner_note
    build(owner,'combined')
    run(owner,'doctor');run(owner,'verify')
    run(owner,'backup','--output',root/'trial.ntvb')
    run(owner,'restore','--to',root/'restored')
    tracked={p:hashlib.sha256((owner/p).read_bytes()).hexdigest() for p in run(owner,'list')['data']['paths']}
    assert all(hashlib.sha256((root/'restored'/p).read_bytes()).hexdigest()==h for p,h in tracked.items())
    assert all(not p.startswith('target/') for p in tracked)
    report={'passed':True,'kind':'scripted coding workflow; not a human usability comparison',
        'commands':len(records),'intentional_retries':1,'unexpected_retries':0,
        'planned_owner_actions':sum(r['cwd']==str(owner) for r in records),
        'unplanned_interventions':0,'builds':builds,'elapsed_seconds':time.monotonic()-started,
        'max_child_rss_kib':resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss,
        'memory_limit':'maximum observed child RSS; not aggregate concurrent memory',
        'initial_store_bytes':initial_storage,'final_store_bytes':storage(),'source_hashes':tracked,
        'directory':str(root)}
    (root/'receipt.json').write_text(json.dumps(report,indent=2)+'\n');print(json.dumps(report,indent=2))


if __name__=='__main__':main()
