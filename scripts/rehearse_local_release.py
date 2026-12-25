#!/usr/bin/env python3
"""Restore and upgrade a supplied native bundle in a fresh isolated rehearsal."""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import time
import uuid
from release_trial_support import new_external_directory


def hashes(root):
    return {str(p.relative_to(root)): hashlib.sha256(p.read_bytes()).hexdigest()
            for p in root.rglob('*') if p.is_file() and not p.is_symlink()}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary', type=Path, required=True)
    parser.add_argument('--bundle', type=Path, required=True)
    parser.add_argument('--source', type=Path, required=True)
    parser.add_argument('--destination', type=Path, required=True)
    args = parser.parse_args()
    source = args.source.resolve()
    root = new_external_directory(source, args.destination)
    env = {**os.environ, 'NTV_DATA_DIR':str(root/'data')}
    records = []
    def run(cwd, *argv):
        started = time.monotonic()
        result = subprocess.run([str(args.binary.resolve()),'--json',*map(str,argv)],
            cwd=cwd, env=env, capture_output=True,text=True,timeout=60)
        reply = json.loads(result.stdout)
        records.append({'argv':list(map(str,argv)),'cwd':str(cwd), 'exit':result.returncode,
            'elapsed_seconds':time.monotonic()-started, 'result':reply})
        (root/'commands.json').write_text(json.dumps(records,indent=2)+'\n')
        assert result.returncode == 0, (argv,reply,result.stderr)
        return reply['data']
    kept = ('objects','manifests','snapshots','operations')
    if args.bundle.open('rb').read(1) == b'{':  # NTV 0.9 and older
        payload = json.loads(args.bundle.read_text())['payload']
        project_id = payload['project_id']
        immutable = {f['path']:hashlib.sha256(base64.b64decode(f['bytes_base64'])).hexdigest()
                     for f in payload['files'] if f['path'].split('/')[0] in kept}
    else:
        with tarfile.open(args.bundle,'r:') as archive:
            project_id = json.load(archive.extractfile('project.json'))['id']
            immutable = {m.name:hashlib.file_digest(archive.extractfile(m),'sha256').hexdigest()
                         for m in archive if m.name.split('/')[0] in kept}
    run(root,'restore-backup',args.bundle,'--store',root/'store')
    restored = hashes(root/'store')
    assert all(restored[k] == v for k,v in immutable.items())
    run(root,'upgrade','--store',root/'store','--request-id',str(uuid.uuid4()))
    run(root,'recover',project_id,'--to',root/'owner')
    owner = root/'owner'
    run(owner,'verify')
    assert all(hashes(root/'store')[k] == v for k,v in immutable.items())
    files = [p for p in source.rglob('*') if p.is_file() and not p.is_symlink()
             and not any(x in p.relative_to(source).parts for x in ('.ntv','target','__pycache__'))]
    desired = {str(p.relative_to(source)):p for p in files}
    for p in owner.rglob('*'):
        if p.is_file() and p.name != '.ntv' and str(p.relative_to(owner)) not in desired:
            p.unlink()  # Only the newly created, disposable recovered directory.
    for name,p in desired.items():
        target=owner/name;target.parent.mkdir(parents=True,exist_ok=True);shutil.copy2(p,target)
    source_hashes={name:hashlib.sha256(p.read_bytes()).hexdigest() for name,p in desired.items()}
    run(owner,'ignore','target')
    run(owner,'save','rehearse qualified local release checkpoint','--request-id',str(uuid.uuid4()))
    run(owner,'verify')
    run(owner,'restore','--to',root/'checkpoint-restored')
    assert hashes(root/'checkpoint-restored') == source_hashes
    run(owner,'backup','--output',root/'checkpoint.ntvb')
    report={'passed':True,'bundle_sha256':hashlib.sha256(args.bundle.read_bytes()).hexdigest(),
        'historical_files_preserved':len(immutable),'checkpoint_files':len(source_hashes),
        'source_hashes':source_hashes,'commands':len(records),'directory':str(root)}
    (root/'receipt.json').write_text(json.dumps(report,indent=2)+'\n')
    print(json.dumps(report,indent=2))


if __name__=='__main__':main()
