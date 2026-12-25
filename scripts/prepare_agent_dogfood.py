#!/usr/bin/env python3
"""Prepare a disposable copy of NTV for explicitly scoped real coding workers."""
import hashlib
import json
from pathlib import Path
import shutil
import tempfile
from qualification_support import run
import os
from cargo_disk import disk_directory


def main():
    parent=disk_directory(Path.home()/".cache"/"ntv-build"/"dogfood")
    base=Path(tempfile.mkdtemp(prefix="ntv-real-agent-dogfood-",dir=parent))
    root=base/"project";root.mkdir()
    source=Path(__file__).resolve().parents[1]
    for name in ("Cargo.toml","Cargo.lock","AGENTS.md","README.md"):
        shutil.copy2(source/name,root/name)
    shutil.copytree(source/"crates",root/"crates")
    (root/"scripts").mkdir()
    shutil.copy2(source/"scripts"/"cargo_disk.py",root/"scripts"/"cargo_disk.py")
    env={**os.environ,"NTV_DATA_DIR":str(base/"data")}
    run(root,"start","--store",base/"store",env=env)
    run(root,"ignore","target",env=env)
    run(root,"share",".","--with","coding-worker","--read","--write",env=env)
    work={}
    for name in ("path-alias-tests","case-collision-tests"):
        work[name]=run(root,"work",name,"--with","coding-worker",env=env)["data"]["work"]["directory"]
    receipt={"base":str(base),"root":str(root),"data":env["NTV_DATA_DIR"],"work":work,
             "source_hashes":{str(p.relative_to(root)):hashlib.sha256(p.read_bytes()).hexdigest()
                              for p in root.rglob("*") if p.is_file() and p.name!=".ntv"}}
    (base/"setup.json").write_text(json.dumps(receipt,indent=2))
    print(json.dumps(receipt))


if __name__=="__main__":main()
