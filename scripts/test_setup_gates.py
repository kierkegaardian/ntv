#!/usr/bin/env python3
"""Negative license and exact build-metadata release gates in disposable inputs."""
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
from unittest.mock import patch

ROOT=Path(__file__).resolve().parent.parent
DENY=Path(os.environ['NTV_CARGO_DENY']).resolve()
spec=importlib.util.spec_from_file_location('package_setup',ROOT/'scripts/package_setup.py')
module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)
records=[]
with tempfile.TemporaryDirectory(prefix='ntv-license-gates-',dir='/var/tmp') as directory:
    root=Path(directory)
    for label,license_line in [('permissive','license = "MIT"'),('copyleft','license = "GPL-3.0-only"'),('unknown','')]:
        crate=root/label;(crate/'src').mkdir(parents=True)
        (crate/'src/lib.rs').write_text('pub fn fixture() {}\n')
        (crate/'Cargo.toml').write_text(f'[package]\nname="license-fixture"\nversion="0.1.0"\nedition="2024"\n{license_line}\n')
        shutil.copyfile(ROOT/'deny.toml',crate/'deny.toml')
        subprocess.run(['python3',str(ROOT/'scripts/cargo_disk.py'),'metadata','--format-version','1','--offline'],cwd=crate,check=True,capture_output=True)
        result=subprocess.run([str(DENY),'--offline','--locked','check','licenses'],cwd=crate,capture_output=True,text=True)
        assert (result.returncode==0)==(label=='permissive'),(label,result.stdout,result.stderr)
        records.append({'fixture':label,'exit':result.returncode})
    # Exercise the complete package entrypoint with a declared build mismatch;
    # all gate results remain real except the specific setup metadata under test.
    binary=Path(os.environ['NTV_PACKAGE']).resolve()
    real_run=module.run
    for field,value in [('development_fault_hooks',True),('compiler','different compiler'),('source_sha256','0'*64),('target','other')]:
        def fake_run(argv,**kwargs):
            result=real_run(argv,**kwargs)
            if argv[-1]=='--build-info':
                info=json.loads(result);info[field]=value;return json.dumps(info)
            return result
        with patch.object(module,'run',fake_run):
            try: module.package(binary,root/field,DENY)
            except ValueError as error:
                assert 'identical source' in str(error),str(error)
            else: raise AssertionError(field)
        assert not (root/field).exists()
        records.append({'setup_metadata_mismatch':field,'rejected':True})
    with patch.object(module,'source_identity',return_value='f'*64):
        try: module.package(binary,root/'stale',DENY)
        except ValueError as error: assert 'does not match current source' in str(error)
        else: raise AssertionError('stale source accepted')
    # Notices without the crates in the standard library are not enough.
    page='share/doc/rust/COPYRIGHT-library.html'
    for label,text in [('short','<html></html>'),('complete','<h3>hashbrown-0.1</h3>')]:
        (root/label/page).parent.mkdir(parents=True);(root/label/page).write_text(text)
    assert module.runtime_notices('0.0.0',root/'complete')=='<h3>hashbrown-0.1</h3>'
    for label in ('short','none'):
        try: module.runtime_notices('0.0.0',root/label)
        except ValueError as error: assert 'Rust 0.0.0' in str(error)
        else: raise AssertionError(label)
        assert len(module.runtime_notices('1.100.1',root/label))>1_000_000
    records.append({'incomplete_runtime_notices':'rejected'})
    # An older glibc than the one here only by name, and never below what the binaries use.
    assert module.supported_glibc('2.39','2.44',None)=='2.44'
    assert module.supported_glibc('2.39','2.44','2.43')=='2.43'
    for wrong in ('','2.38','2.45','2.4','2.43 ','2.43\n','2','٢.٤٣'):
        try: module.supported_glibc('2.39','2.44',wrong)
        except ValueError as error: assert wrong in str(error) or repr(wrong) in str(error)
        else: raise AssertionError(wrong)
    records.append({'glibc_below_binaries_above_build_or_malformed':'rejected'})
print(json.dumps({'passed':True,'records':records,'stale_graph_rejected':True},indent=2))
