#!/usr/bin/env python3
"""Developer wrapper and existing Python-format release interoperability."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import uuid
from setup_test_support import PACKAGE, call

with tempfile.TemporaryDirectory(prefix='ntv-legacy-install-', dir='/var/tmp') as directory:
    root=Path(directory); prefix=root/'prefix'
    # Construct the already established receipt format; no second installer implementation.
    binary=PACKAGE/'ntv'; raw=binary.read_bytes()+b'\0legacy-format-fixture'
    digest=hashlib.sha256(raw).hexdigest()
    release=prefix/'share/ntv/releases'/digest;release.mkdir(parents=True,mode=0o700)
    candidate=release/'ntv';candidate.write_bytes(raw);candidate.chmod(0o700)
    info=json.loads(subprocess.check_output([str(candidate),'--json','interface'],cwd=root))['data']
    (release/'receipt.json').write_text(json.dumps({'schema_version':1,'sha256':digest,'interface':info}))
    (prefix/'bin').mkdir();(prefix/'bin/ntv').symlink_to(candidate)
    result=subprocess.run(['python3',str(Path(__file__).with_name('install_local.py')),
                           '--package',str(PACKAGE),'--prefix',str(prefix)],env={**os.environ,'NTV_DATA_DIR':str(root/'data')},
                          capture_output=True,text=True,check=True)
    assert json.loads(result.stdout)['installation']['previous']==digest
    call(root,'--install-only','--activate',digest)
    assert (prefix/'bin/ntv').resolve()==candidate
    candidate.chmod(0)
    current=hashlib.sha256(binary.read_bytes()).hexdigest()
    recovered=call(root,'--install-only','--activate',current,'--request-id',str(uuid.uuid4()))
    assert recovered['installation']['previous_integrity']=='unreadable'
    assert candidate.stat().st_mode & 0o777 == 0
    candidate.chmod(0o700)
print(json.dumps({'passed':True,'legacy_receipt_activation':True,'unreadable_current_preserved':True}))
