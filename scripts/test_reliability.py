#!/usr/bin/env python3
"""Retained disposable reliability CLI, process-recovery and RSS qualification."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time
import uuid
import threading

parser = argparse.ArgumentParser()
parser.add_argument('--binary', type=Path, required=True)
parser.add_argument('--evidence', type=Path, required=True)
parser.add_argument('--retained', type=Path, action='append', default=[])
parser.add_argument('--release', action='store_true', help='skip development fault hooks')
args = parser.parse_args()
assert not args.evidence.exists(), 'use a fresh evidence directory'
args.evidence.mkdir(parents=True)
records = []

def fixture(name):
    base = args.evidence / name
    base.mkdir()
    root = base / 'project'
    root.mkdir()
    env = {**os.environ, 'NTV_DATA_DIR': str(base / 'data')}
    return base, root, env

def run(root, env, *command, code=0, binary=None, measured=False):
    command = [str(binary or args.binary), '--json', *map(str, command)]
    start = time.monotonic()
    if measured:
        stdout=args.evidence/f'stdout-{len(records)}.json'
        stderr=args.evidence/f'stderr-{len(records)}.txt'
        with stdout.open('w') as out, stderr.open('w') as err:
            process=subprocess.Popen(command,cwd=root,env=env,stdout=out,stderr=err)
            timer=threading.Timer(180,process.kill)
            timer.start()
            try:
                _, status, usage=os.wait4(process.pid,0)
            finally:
                timer.cancel()
            process.returncode=os.waitstatus_to_exitcode(status)
        result=subprocess.CompletedProcess(command,process.returncode,stdout.read_text(),stderr.read_text())
        rss=usage.ru_maxrss
    else:
        result=subprocess.run(command,cwd=root,env=env,capture_output=True,text=True,timeout=180)
        rss=None
    reply = json.loads(result.stdout)
    assert result.returncode == code, (command, result.returncode, reply, result.stderr)
    records.append({'command': command, 'exit': code, 'seconds': time.monotonic()-start,'rss_kib':rss})
    return reply

def fingerprint(*roots):
    return {str(p): (p.stat().st_ino, p.stat().st_mode, p.stat().st_mtime_ns,
                     hashlib.sha256(p.read_bytes()).hexdigest())
            for root in roots for p in root.rglob('*') if p.is_file()}

def pause_kill(root, env, command, point, base):
    ready = base / f'ready-{uuid.uuid4()}'
    process = subprocess.Popen([str(args.binary), '--json', *command], cwd=root,
        env={**env, 'NTV_TEST_PAUSE_AT': point, 'NTV_TEST_READY_FILE': str(ready)},
        stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    deadline = time.monotonic()+30
    while not ready.exists():
        assert process.poll() is None, process.communicate()
        assert time.monotonic() < deadline, point
        time.sleep(.01)
    process.kill()
    process.communicate(timeout=5)
    records.append({'phase':point,'signal':'SIGKILL'})

rss = {}
for mib in (64, 256, 1024):
    base, root, env = fixture(f'rss-{mib}')
    chunk = bytes(range(256))*4096
    with (root/'large').open('wb') as f:
        for _ in range(mib):
            f.write(chunk)
    run(root, env, 'start', '--store', base/'store')
    with (root/'large').open('r+b') as f:
        f.write(b'changed')
    rss[mib] = {}
    for command in (('save','large changed'), ('status',), ('undo',), ('redo',)):
        run(root, env, *command, measured=True)
        rss[mib][command[0]] = records[-1]['rss_kib']
    with (root/'large').open('rb') as file:
        assert file.read(7) == b'changed'
    assert not list((base/'data/capture-spool').glob('*')), 'successful staging was retained'
for command in rss[64]:
    assert rss[1024][command] <= rss[64][command]+32768, (command, rss)

base,root,env=fixture('small-files-and-fences')
for index in range(1000):
    (root/f'file-{index:04}').write_bytes(b'original duplicate bytes')
run(root,env,'start','--store',base/'store')
note=root/'file-0000';stamp=note.stat()
note.write_bytes(b'modified duplicate bytes')
os.utime(note,ns=(stamp.st_atime_ns,stamp.st_mtime_ns))
assert note.stat().st_size==stamp.st_size
assert run(root,env,'save','same size and mtime')['data']['changed']==1
run(root,env,'undo');assert note.read_bytes()==b'original duplicate bytes'
run(root,env,'redo');assert note.read_bytes()==b'modified duplicate bytes'
note.chmod(0o700);assert run(root,env,'save','mode only')['data']['changed']==1
run(root,env,'undo');assert not note.stat().st_mode & 0o111
run(root,env,'redo');assert note.stat().st_mode & 0o111
run(root,env,'verify')

kill_points = () if args.release else ('journal_prepared','temp_created','temp_written','temp_synced','file_renamed','state_published','navigation_captured','navigation_record_installed','snapshot_installed_before_journal')
for point in kill_points:
    base, root, env = fixture('kill-'+point)
    (root/'note').write_bytes(b'one')
    run(root, env, 'start','--store',base/'store')
    (root/'note').write_bytes(b'two')
    run(root, env, 'save','two')
    if point == 'navigation_captured':
        (root/'note').write_bytes(b'unsaved')
    rid = str(uuid.uuid4())
    command = ['undo','--request-id',rid]
    pause_kill(root,env,command,point,base)
    before=fingerprint(root,base/'store',base/'data')
    pending=(base/'store/transaction.json').exists()
    for inspect in (('status',),('diff','--unsaved'),('history',),('verify',)):
        run(root,env,*inspect,code=5 if pending else 0)
        assert before==fingerprint(root,base/'store',base/'data'), inspect
    run(root,env,'resume')
    first=run(root,env,*command)
    assert first==run(root,env,*command)
    assert (root/'note').read_bytes()==(b'two' if point=='navigation_captured' else b'one')
    run(root,env,'redo')
    assert (root/'note').read_bytes()==(b'unsaved' if point=='navigation_captured' else b'two')
    run(root,env,'verify')

for index, retained in enumerate(args.retained):
    base, root, env = fixture(f'compat-{index}')
    (root/'note').write_bytes(b'one')
    run(root,env,'start','--store',base/'store',binary=retained)
    (root/'note').write_bytes(b'two')
    run(root,env,'save','two',binary=retained)
    run(root,env,'undo')
    run(root,env,'verify',binary=retained)
    run(root,env,'backup','--output',base/'old-backup',binary=retained)
    run(root,env,'redo')
    run(root,env,'verify',binary=retained)
    (root/'note').write_bytes(b'old-client advance')
    run(root,env,'save','old advance',binary=retained)
    run(root,env,'undo')
    assert (root/'note').read_bytes()==b'two'
    run(root,env,'verify')
    run(root,env,'backup','--output',base/'backup')
    restored_env={**env,'NTV_DATA_DIR':str(base/'restored-data')}
    run(base,restored_env,'restore-backup',base/'backup','--store',base/'restored')
    project=json.loads((base/'restored/project.json').read_bytes())['id']
    run(base,restored_env,'recover',project,'--to',base/'recovered')
    run(base/'recovered',restored_env,'redo')
    assert (base/'recovered/note').read_bytes()==b'old-client advance'
    run(base/'recovered',restored_env,'verify')

summary={'passed':True,'rss_kib':rss,'records':records,'retained':list(map(str,args.retained))}
(args.evidence/'summary.json').write_text(json.dumps(summary,indent=2)+'\n')
print(json.dumps({'passed':True,'events':len(records),'rss_kib':rss,'evidence':str(args.evidence)},indent=2))
