#!/usr/bin/env python3
"""Complete real-source dogfood with conflict, refresh, interruption and metrics."""
import hashlib
import json
import os
from pathlib import Path
import resource
import subprocess
import sys
import time
from qualification_support import BIN, RECORDS, request, run
from continue_agent_dogfood import size


def main():
    setup=json.loads(Path(sys.argv[1]).read_text());base=Path(setup["base"]);root=Path(setup["root"])
    env={**os.environ,"NTV_DATA_DIR":setup["data"]};before=size(base/"store")
    run(root,"combine","sequential-boundary-tests",env=env)
    def work(name):return Path(run(root,"work",name,"--with","coding-worker",env=env)["data"]["work"]["directory"])
    left=work("real-conflict-left");right=work("real-conflict-right")
    for view,label in [(left,"left"),(right,"right")]:
        path=view/"README.md";lines=path.read_text().splitlines(True);lines[0]=f"# NTV dogfood {label}\n";path.write_text("".join(lines))
        run(view,"save",f"real source {label}","--request-id",request(),env=env)
    run(root,"combine","real-conflict-left",env=env)
    result=run(root,"combine","real-conflict-right",code=3,env=env)
    assert result["data"]["conflicts"]==["README.md"]
    resolution=base/"reviewed-readme.md";resolution.write_text("# NTV dogfood reviewed integration\n"+"".join((root/"README.md").read_text().splitlines(True)[1:]))
    run(root,"resolve","real-conflict-right","README.md","--from-file",resolution,env=env)
    run(root,"combine","real-conflict-right",env=env)
    scoped=work("real-permission-refresh");(scoped/"README.md").write_text("revoked draft remains recoverable\n")
    run(root,"share","README.md","--with","coding-worker","--read","--write","--deny",env=env)
    run(scoped,"save","revoked draft",code=4,env=env)
    run(root,"refresh","real-permission-refresh",env=env)
    assert not (scoped/"README.md").exists()
    run(root,"combine","real-permission-refresh",env=env)
    run(root,"share","README.md","--with","coding-worker","--read","--write",env=env)
    interrupted=work("real-interrupted-save")
    (interrupted/"README.md").write_text((interrupted/"README.md").read_text()+"\nInterrupted save is replayable.\n")
    args=["save","interrupted real-source save","--request-id",request()]
    ready=base/"real-kill-ready";started=time.monotonic()
    proc=subprocess.Popen([BIN,"--json",*args],cwd=interrupted,env={**env,"NTV_TEST_PAUSE_AT":"metadata_updated","NTV_TEST_READY_FILE":str(ready)},stdout=subprocess.PIPE,stderr=subprocess.PIPE)
    while not ready.exists():
        assert proc.poll() is None
        assert time.monotonic()-started<15
        time.sleep(.01)
    proc.kill();proc.communicate(timeout=5)
    saved=run(interrupted,*args,env=env);assert saved==run(interrupted,*args,env=env)
    run(root,"combine","real-interrupted-save",env=env)
    run(root,"verify",env=env)
    start=time.monotonic()
    with (base/"final-build.log").open("w") as log:
        wrapper=Path(__file__).resolve().with_name("cargo_disk.py")
        completed=subprocess.run([sys.executable,str(wrapper),"test","--workspace","--offline"],cwd=root,env=env,stdout=log,stderr=subprocess.STDOUT,timeout=120)
    assert completed.returncode==0
    build={"elapsed_seconds":time.monotonic()-start,"peak_rss_kib":resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss,"measurement":"Python monotonic/RUSAGE_CHILDREN"}
    status=run(root,"status",env=env);assert not status["data"]["changes"]
    hashes={str(p.relative_to(root)):hashlib.sha256(p.read_bytes()).hexdigest() for p in root.rglob("*") if p.is_file() and "target" not in p.relative_to(root).parts and p.name!=".ntv"}
    report={"passed":True,"root":str(root),"command_checks":RECORDS,"build":build,"store_before_final_scenarios":before,"store_after":size(base/"store"),"final_source_hashes":hashes,"owner_edit_preserved":(root/"DOGFOOD_OWNER.txt").exists(),"unresolved_conflicts":0,"intentional_sigkill":1,"lost_response_retry":1,"explicit_resolution":1,"refresh_intervention":1,"user_interventions":0}
    (base/"final.json").write_text(json.dumps(report,indent=2))
    print(json.dumps({k:v for k,v in report.items() if k not in ("command_checks","final_source_hashes")},indent=2))


if __name__=="__main__":main()
