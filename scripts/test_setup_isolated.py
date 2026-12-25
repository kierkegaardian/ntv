#!/usr/bin/env python3
"""Run the package in an empty, networkless runtime; trace every exec attempt."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
from setup_test_support import PACKAGE

records = []
with tempfile.TemporaryDirectory(prefix='ntv-isolated-', dir='/var/tmp') as directory:
    root = Path(directory)
    (root/'project').mkdir(); (root/'home').mkdir()
    (root/'project/edit').write_text('initial')
    (root/'project/.env').write_text('NTV_FAKE_ISOLATED_CANARY_78d4')
    trace = root/'trace'
    subprocess.run(['cc','-Wall','-Wextra','-Werror','-O2',str(Path(__file__).with_name('trace_setup_exec.c')),'-o',str(trace)],check=True)
    base = ['bwrap','--unshare-all','--die-with-parent','--new-session',
            '--ro-bind',str(PACKAGE),'/package','--bind',str(root),'/work',
            '--proc','/proc','--dev','/dev','--tmpfs','/tmp',
            '--dir','/usr','--dir','/usr/lib','--symlink','usr/lib','/lib','--symlink','usr/lib','/lib64',
            '--clearenv','--setenv','HOME','/work/home','--setenv','NTV_DATA_DIR','/work/data',
            '--setenv','PATH','/work/prefix/bin','--setenv','USER','qualification']
    for name in ['libc.so.6','libgcc_s.so.1','libm.so.6','ld-linux-x86-64.so.2']:
        base += ['--ro-bind','/usr/lib/'+name,'/usr/lib/'+name]
    def run(*args, cwd='/work/project', setup=False, code=0, data='/work/data'):
        binary = '/package/ntv-setup' if setup else '/work/prefix/bin/ntv'
        result = subprocess.run([*base,'--setenv','NTV_DATA_DIR',data,'--chdir',cwd,
                                 '/work/trace',binary,'--json',*map(str,args)],capture_output=True,text=True,timeout=45)
        assert result.returncode == code, (args,result.stdout,result.stderr)
        execs = [line[5:] for line in result.stderr.splitlines() if line.startswith('EXEC ')]
        assert execs and all(p in [binary] or p.startswith('/proc/self/fd/') for p in execs), execs
        assert 'NTV_FAKE_ISOLATED_CANARY_78d4' not in result.stdout+result.stderr
        reply=json.loads(result.stdout)
        records.append({'command':list(map(str,args)),'exit':code,'exec_attempts':execs})
        return reply
    run('--project','/work/project','--prefix','/work/prefix',setup=True)
    run('--project','/work/project','--prefix','/work/prefix',setup=True)
    (root/'project/edit').write_text('saved')
    run('save','first change');run('status');run('history');run('diff')
    (root/'project/edit').write_text('second');run('save','second change');run('undo')
    assert (root/'project/edit').read_text()=='saved'
    run('share','edit','--with','bot','--read','--write')
    work=run('work','task','--with','bot')['data']['work']['directory']
    local=root/Path(work).relative_to('/work')
    (local/'edit').write_text('worker saved');run('save','worker change',cwd=work)
    run('read','.env',cwd=work,code=1)
    run('refresh','task');run('combine','task');run('verify')
    run('restore','current','--to','/work/restored')
    assert (root/'restored/edit').read_text()=='worker saved'
    run('backup','--output','/work/backup.ntvb')
    run('restore-backup','/work/backup.ntvb','--store','/work/restored-store',data='/work/restored-data')
    options=['--keep-from','current','--all','--output','/work/history.ntva']
    plan=run('archive',*options,'--preview')['data']['plan']
    run('archive',*options,'--plan',plan);run('verify')
    run('unarchive','/work/history.ntva');run('verify')
print(json.dumps({'passed':True,'network':'unshared namespace','runtime_files':['glibc','libgcc_s','libm','ELF loader'],
                  'no_git_python_rust_or_shell':True,'records':records},indent=2))
