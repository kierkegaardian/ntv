#!/usr/bin/env python3
"""Process-level protocol, permission and concurrency regression qualification."""
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import subprocess
from qualification_support import BIN, Project, RECORDS, request, run


def protocol():
    p = Project()
    for args in [("share","edit","--with","bot"), ("save",), ("resolve", "task", "edit"), ("ignore",),
                 ("status", "--request-id", request()), ("start", "--expected-version", "bad")]:
        assert p.call(*args, code=2)["error"]["code"] == "INVALID_ARGUMENTS"
    token = p.call("status")["data"]["version"]
    p.write("edit", "saved")
    rid = request()
    first = p.call("save", "intent", "--request-id", rid, "--expected-version", token)
    p.write("edit", "later edits")
    assert first == p.call("save", "intent", "--request-id", rid, "--expected-version", token)
    assert p.call("save", "different", "--request-id", rid, code=1)["error"]["code"] == "REQUEST_ID_REUSED"
    p.call("save", "stale", "--expected-version", token, code=4)
    assert p.call("status")["data"]["changes"]
    p.call("undo")
    assert (p.root/"edit").read_text() == "saved"
    p.write("odd\nname", "content")
    result = subprocess.run([BIN, "status"], cwd=p.root, env=p.env, text=True, capture_output=True)
    assert "odd\\nname" in result.stdout and "odd\nname" not in result.stdout


def permissions():
    p = Project()
    p.write("private", "fake-private-data")
    p.call("save", "owner")
    w = p.work(operations=["inspect", "save", "close"])
    scoped = run(w, "status", env=p.env)["data"]["version"]
    p.write("private", "private-later")
    p.call("save", "hidden owner activity")
    assert run(w, "status", env=p.env)["data"]["version"] == scoped
    for command in ("read", "list"):
        hidden = run(w, command, "private", code=1 if command=="read" else 0, env=p.env)
        absent = run(w, command, "never-existed", code=1 if command=="read" else 0, env=p.env)
        assert hidden == absent
    p.call("work", "other", "--with", "other-agent")
    assert len(run(w,"works",env=p.env)["data"]["works"]) == 1
    for command in ("inspect", "conflicts", "close"):
        assert run(w,command,"other",code=1,env=p.env) == run(w,command,"absent",code=1,env=p.env)
    run(w,"verify",code=1,env=p.env)
    p.write("edit", "bot-saved", root=w)
    rid=request()
    run(w,"save","bot","--request-id",rid,env=p.env)
    p.call("share","edit","--with","bot","--deny","--read","--write")
    for args in [("save","revoked"),("close","task"),("save","bot","--request-id",rid)]:
        run(w,*args,code=4,env=p.env)
    for args in [("status",),("diff",),("diff","--unsaved"),("inspect","task"),("conflicts","task"),("history",)]:
        result=run(w,*args,env=p.env)
        assert "private" not in json.dumps(result) and "bot-saved" not in json.dumps(result)
    p.call("refresh","task")
    run(w,"save","bot","--request-id",rid,code=4,env=p.env)


def concurrency():
    p=Project()
    p.write("edit","concurrent")
    rid=request()
    with ThreadPoolExecutor(2) as pool:
        replies=list(pool.map(lambda _:p.call("save","one","--request-id",rid),range(2)))
    assert replies[0] == replies[1]
    operations=[json.loads(f.read_bytes()) for f in (p.store/"operations").glob("*.json")]
    assert sum(o["intent"]=="one" for o in operations)==1
    with ThreadPoolExecutor(2) as pool:
        processes=list(pool.map(lambda _:subprocess.run([BIN,"--json","work","same","--with","bot"],cwd=p.root,env=p.env,capture_output=True,text=True),range(2)))
    assert sorted(x.returncode for x in processes)==[0,1]
    token=p.call("status")["data"]["version"]
    p.write("edit","concurrent expected version")
    with ThreadPoolExecutor(2) as pool:
        processes=list(pool.map(lambda i:subprocess.run([BIN,"--json","save",f"writer-{i}","--expected-version",token],cwd=p.root,env=p.env,capture_output=True,text=True),range(2)))
    assert sorted(x.returncode for x in processes)==[0,4]
    with ThreadPoolExecutor(2) as pool:
        a=pool.submit(p.call,"backup","--output",p.base/"bundle")
        b=pool.submit(p.call,"save","during backup")
        a.result();b.result()
    fresh={**p.env,"NTV_DATA_DIR":str(p.base/"new-data")}
    run(p.root,"restore-backup",p.base/"bundle","--store",p.base/"restored",env=fresh)
    p.call("verify")


if __name__ == "__main__":
    protocol();permissions();concurrency()
    print(json.dumps({"suite":"agent_protocol","passed":True,"checks":RECORDS},indent=2))
