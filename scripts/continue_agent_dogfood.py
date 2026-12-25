#!/usr/bin/env python3
"""Owner orchestration after the two actual concurrent coding workers finish."""
import json
import os
from pathlib import Path
import sys
from qualification_support import run


def size(path):
    files=[p for p in path.rglob("*") if p.is_file()]
    return {"files":len(files),"bytes":sum(p.stat().st_size for p in files)}


def main():
    setup=json.loads(Path(sys.argv[1]).read_text());base=Path(setup["base"]);root=Path(setup["root"])
    env={**os.environ,"NTV_DATA_DIR":setup["data"]}
    before=size(base/"store")
    (root/"DOGFOOD_OWNER.txt").write_text("Owner edits preserved during worker integration.\n")
    commands=[]
    for name in setup["work"]:
        commands.append(run(root,"inspect",name,env=env))
        if commands[-1]["data"]["work"]["status"]!="combined":
            commands.append(run(root,"combine",name,env=env))
    assert (root/"DOGFOOD_OWNER.txt").is_file()
    text=(root/"crates/ntv-core/src/path.rs").read_text()
    assert "a/../x" in text and "a.txt.bak" in text
    commands.append(run(root,"verify",env=env))
    work=run(root,"work","sequential-boundary-tests","--with","coding-worker",env=env)
    receipt={"commands":commands,"store_before":before,"store_after":size(base/"store"),"sequential":work["data"]["work"]["directory"]}
    (base/"integration.json").write_text(json.dumps(receipt,indent=2))
    print(json.dumps({"base":str(base),"sequential":receipt["sequential"]}))


if __name__=="__main__":main()
