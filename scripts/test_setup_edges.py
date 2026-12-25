#!/usr/bin/env python3
"""Package/preflight failures must preserve sources, unrelated commands and stores."""
from __future__ import annotations
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
from setup_test_support import CALLS, PACKAGE, call, snapshot, copy_package, update_manifest

with tempfile.TemporaryDirectory(prefix='ntv-setup-edges-', dir='/var/tmp') as directory:
    root=Path(directory);project=root/'project';project.mkdir();(project/'source').write_text('original')
    baseline=snapshot(root)
    for args in [[], ['--project',str(project),'--install-only'], ['--install-only','--exclude','source'], ['--install-only','--store',str(root/'store')], ['--project',str(project),'--activate','abc']]:
        call(root,*args,code=2)
        assert snapshot(root)==baseline
    for excluded in ['../outside','/absolute','.NTV','.git','a//b','a/./b','a\\b']:
        call(root,'--project',project,'--exclude',excluded,'--check',code=1)
        assert snapshot(root)==baseline
    outside=root/'outside';outside.mkdir();(outside/'keep').write_text('unrelated')
    alias=root/'alias';alias.symlink_to(project,target_is_directory=True)
    before=snapshot(root)
    call(root,'--project',alias,'--check',code=1)
    assert snapshot(root)==before
    occupied=root/'occupied';occupied.mkdir();(occupied/'keep').write_text('store bytes')
    before=snapshot(root)
    call(root,'--project',project,'--store',occupied,'--check',code=1)
    assert snapshot(root)==before
    for name in ['.git','.NTV']:
        (project/name).write_text('unsupported marker')
        before=snapshot(root);call(root,'--project',project,'--check',code=1)
        assert snapshot(root)==before;(project/name).unlink()
    (root/'prefix/bin').mkdir(parents=True);(root/'prefix/bin/ntv').write_text('user command')
    before=snapshot(root);call(root,'--install-only',code=1);assert snapshot(root)==before
    (root/'prefix/bin/ntv').unlink();(root/'prefix/bin/ntv').symlink_to(outside/'keep')
    before=snapshot(root);call(root,'--install-only',code=1);assert snapshot(root)==before
    (root/'prefix/bin/ntv').unlink()
    # Wrong target/runtime and corrupt payload fail before creating install outputs.
    for field,value in [('target','aarch64-unknown-linux-gnu'),('minimum_glibc','999.0')]:
        package=copy_package(root,field);manifest=json.loads((package/'package.json').read_text())
        manifest[field]=value;(package/'package.json').write_text(json.dumps(manifest))
        before=snapshot(root);call(root,'--install-only','--check',package=package,code=1)
        assert snapshot(root)==before
    corrupt=copy_package(root,'corrupt');(corrupt/'ntv').write_bytes(b'corrupt')
    before=snapshot(root);call(root,'--install-only',package=corrupt,code=1);assert snapshot(root)==before
    linked=copy_package(root,'linked');(linked/'ntv').unlink();(linked/'ntv').symlink_to(PACKAGE/'ntv')
    before=snapshot(root);call(root,'--install-only','--check',package=linked,code=1);assert snapshot(root)==before
    # A well-formed ELF fixture proves --check never executes the candidate.
    marker=copy_package(root,'marker')
    source=root/'marker.c';source.write_text('#include <stdio.h>\n#include <stdlib.h>\nint main(void){FILE *f=fopen(getenv("NTV_MARKER"),"w");if(f){fputs("executed",f);fclose(f);}return 1;}\n')
    subprocess.run(['cc',str(source),'-o',str(marker/'ntv')],check=True)
    update_manifest(marker)
    env={**os.environ,'NTV_MARKER':str(root/'executed')}
    call(root,'--install-only','--check',package=marker,env=env)
    assert not (root/'executed').exists()
    call(root,'--install-only',package=marker,env=env,code=1)
    assert (root/'executed').read_text()=='executed'
    # Same executable with corrected package notes retains both exact packages.
    first=call(root,'--install-only')
    changed=copy_package(root,'new-notices')
    with (changed/'THIRD_PARTY_NOTICES.txt').open('a') as stream: stream.write('\nTest correction retained separately.\n')
    update_manifest(changed)
    second=call(root,'--install-only',package=changed)
    assert first['installation']['selected']==second['installation']['selected']
    assert first['package_identity']!=second['package_identity']
    release=Path(first['installation']['binary']).parent
    for identity in [first['package_identity'],second['package_identity']]:
        assert (release/'packages'/identity/'THIRD_PARTY_NOTICES.txt').exists()
    notes=release/'packages'/second['package_identity']/'THIRD_PARTY_NOTICES.txt'
    notes.write_text('damaged retained notices')
    call(root,'--install-only',package=changed,code=1)
print(json.dumps({'passed':True,'calls':CALLS,'candidate_check_execution':False},indent=2))
