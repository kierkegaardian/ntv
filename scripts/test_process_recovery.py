#!/usr/bin/env python3
"""Actual SIGKILL, lost-response retries, bootstrap and recovery routes."""
import json
import os
from pathlib import Path
from qualification_support import Project, RECORDS, request, run


def combine_kills():
    for phase in ("journal_prepared", "before_file_change", "temp_created", "temp_written",
                  "temp_synced", "file_renamed", "materialize_written", "materialization_complete",
                  "locator_updated", "metadata_updated", "state_published"):
        p=Project();w=p.work()
        p.write("edit","worker-result",root=w)
        run(w,"save","worker",env=p.env)
        rid=request();args=["combine","task","--request-id",rid]
        p.kill(p.root,args,phase)
        first=p.call(*args)
        assert first==p.call(*args)
        assert (p.root/"edit").read_text()=="worker-result"
        ops=[json.loads(f.read_bytes()) for f in (p.store/"operations").glob("*.json")]
        assert sum(o["action"]=="combine" for o in ops)==1
        p.call("verify")


def namespace_kills():
    for reverse in (False,True):
        for phase in ("materialize_removed","temp_written"):
            p=Project()
            if reverse:
                (p.root/"edit").unlink();p.write("edit/child","base");p.call("save","directory base")
            w=p.work()
            if reverse:
                (w/"edit/child").unlink();(w/"edit").rmdir();p.write("edit","file result",root=w)
            else:
                (w/"edit").unlink();p.write("edit/child","directory result",root=w)
            run(w,"save","namespace change",env=p.env)
            args=["combine","task","--request-id",request()]
            p.kill(p.root,args,phase)
            first=p.call(*args);assert first==p.call(*args)
            result=p.root/("edit" if reverse else "edit/child")
            assert result.read_text()==("file result" if reverse else "directory result")
            p.call("verify")


def intermediate():
    for command in ("combine","undo","refresh"):
        p=Project();w=p.work()
        p.write("edit","worker",root=w);run(w,"save","worker",env=p.env)
        root=w if command=="refresh" else p.root
        p.write("edit","dirty",root=root)
        rid=request();token=p.call("status")["data"]["version"]
        args=[command]+([] if command=="undo" else ["task"])+["--request-id",rid,"--expected-version",token]
        p.kill(p.root,args,"journal_prepared")
        first=p.call(*args,code=3 if command=="combine" else 0)
        assert first==p.call(*args,code=3 if command=="combine" else 0)
        p.call("verify")
    p=Project();w=p.work();p.write("edit","worker",root=w);run(w,"save","worker",env=p.env)
    p.write("edit","dirty")
    args=["combine","task","--request-id",request()]
    p.kill(p.root,args,"journal_prepared")
    p.write("edit","unexpected-later")
    p.call(*args,code=5)
    assert (p.root/"edit").read_text()=="unexpected-later"


def version_after_progress():
    p=Project();w=p.work();p.write("edit","worker",root=w);run(w,"save","worker",env=p.env)
    p.write("new","dirty")
    token=p.call("status")["data"]["version"]
    args=["combine","task","--request-id",request(),"--expected-version",token]
    p.kill(p.root,args,"journal_prepared")
    p.call("status",code=5)
    p.call("resume")
    p.call("share","other","--with","another","--read")
    p.call(*args,code=4)


def unexpected():
    p=Project();w=p.work();p.write("edit","worker",root=w);run(w,"save","worker",env=p.env)
    args=["combine","task","--request-id",request()]
    p.kill(p.root,args,"journal_prepared")
    p.write("edit","unexpected")
    p.call(*args,code=5)
    # A work view is refused as on a settled store, not told of the pending owner operation (NTV-018).
    assert run(w,"upgrade","--store",p.store,code=1,env=p.env)["error"]["code"]=="UNAVAILABLE"
    assert (p.root/"edit").read_text()=="unexpected"
    p.write("edit","one\ntwo\nthree\nfour\nfive\n")
    p.call(*args)
    assert (p.root/"edit").read_text()=="worker"


def disk_failure():
    p=Project();w=p.work();p.write("edit","worker",root=w);run(w,"save","worker",env=p.env)
    args=["combine","task","--request-id",request()]
    env={**p.env,"NTV_TEST_DISK_FULL_AT":"temp_created"}
    run(p.root,*args,code=5,env=env)
    assert (p.root/"edit").read_text()=="one\ntwo\nthree\nfour\nfive\n"
    p.call(*args)
    assert (p.root/"edit").read_text()=="worker"


def bootstrap():
    for phase in ("start_store_published","start_registry_updated","start_locator_updated"):
        p=Project();root=p.base/"new";root.mkdir();p.write("x","bytes",root=root)
        args=["start","--store",p.base/"newstore","--request-id",request()]
        p.kill(root,args,phase)
        first=run(root,*args,env=p.env);assert first==run(root,*args,env=p.env)
        run(root,"start",env=p.env)
    for phase in ("journal_prepared","temp_written","locator_updated","metadata_updated","state_published"):
        p=Project();project_id=json.loads((p.root/".ntv").read_bytes())["project_id"]
        args=["recover",project_id,"--to",p.base/"recovered","--request-id",request()]
        p.kill(p.root,args,phase)
        first=p.call(*args);assert first==p.call(*args)
        assert (p.base/"recovered/edit").read_bytes()==(p.root/"edit").read_bytes()
        p.call("verify")
    for phase in ("output_published","restore_registry_updated"):
        p=Project();p.call("backup","--output",p.base/"bundle")
        args=["restore-backup",p.base/"bundle","--store",p.base/"restored","--request-id",request()]
        p.kill(p.root,args,phase)
        first=p.call(*args);assert first==p.call(*args)
    for phase in ("temp_written","locator_updated","metadata_updated","state_published"):
        p=Project();p.call("share","edit","--with","bot","--read","--write")
        args=["work","interrupted-work","--with","bot","--request-id",request()]
        p.kill(p.root,args,phase)
        first=p.call(*args);assert first==p.call(*args)
        directory=Path(first["data"]["work"]["directory"])
        assert (directory/"edit").read_bytes()==(p.root/"edit").read_bytes()
        assert len(p.call("works")["data"]["works"])==1
        p.call("verify")
    p=Project();p.call("start")


if __name__=="__main__":
    combine_kills();namespace_kills();intermediate();version_after_progress();unexpected();disk_failure();bootstrap()
    print(json.dumps({"suite":"process_recovery","passed":True,"checks":RECORDS},indent=2))
