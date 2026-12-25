#!/usr/bin/env python3
"""Both proof harnesses reject protected/nested destinations before any writes."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from release_trial_support import new_external_directory


def hashes(root):
    return {str(p.relative_to(root)): hashlib.sha256(p.read_bytes()).hexdigest()
            for p in root.rglob('*') if p.is_file() and not p.is_symlink()}


with tempfile.TemporaryDirectory(prefix='ntv-proof-isolation-') as directory:
    root = Path(directory)
    source = root/'source'; source.mkdir()
    (source/'.ntv').write_text('locator that must never be read by CLI')
    (source/'preserved').write_text('unchanged source bytes')
    alias = root/'alias'; alias.symlink_to(source, target_is_directory=True)
    other = root/'other';other.mkdir();(other/'.ntv').write_text('other protected project')
    unrelated = root/'unrelated';unrelated.mkdir()
    (unrelated/'.ntv').symlink_to(root/'missing-locator')
    cases=[source/'trial',alias/'trial',other/'trial',unrelated/'trial']
    checks=0
    for script in ('trial_installed_workflow.py','rehearse_local_release.py'):
        for destination in cases:
            before=hashes(root)
            argv=[sys.executable,str(Path(__file__).with_name(script)),
                '--binary',str(root/'nonexistent-binary'),'--source',str(source),'--destination',str(destination)]
            if script.startswith('rehearse'):argv.extend(['--bundle',str(root/'nonexistent-bundle')])
            result=subprocess.run(argv,capture_output=True,text=True,timeout=5)
            assert result.returncode != 0 and 'proof destination must' in result.stderr,result.stderr
            assert not destination.exists() and hashes(root)==before
            checks+=1
    good=new_external_directory(source,root/'safe-proof')
    assert good.is_dir() and good.stat().st_mode & 0o777 == 0o700
print(json.dumps({'passed':True,'rejected_before_writes':checks,'valid_external_directory':True}))
