#!/usr/bin/env python3
"""Disposable CLI regressions for task/session authorization; expanded with handoff qualification."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
import uuid

BINARY = Path(os.environ["NTV_BIN"]).resolve()
ROOT = Path(tempfile.mkdtemp(prefix="ntv-task-session-proof-"))
ENV = {**os.environ, "NTV_DATA_DIR": str(ROOT / "data")}
CALLS = []
CHECKS = []


def check(condition, label):
    if not condition:
        raise AssertionError(label)
    CHECKS.append(label)


def run(cwd, *args, expected=0, binary=BINARY, env=ENV):
    argv = [str(binary), "--json", *map(str, args)]
    result = subprocess.run(argv, cwd=cwd, env=env, capture_output=True, text=True, timeout=20)
    CALLS.append({"argv": argv, "cwd": str(cwd), "exit": result.returncode,
                  "stdout": result.stdout, "stderr": result.stderr})
    check(result.returncode == expected, f"{args}: exit {expected}, got {result.returncode}: {result.stdout}")
    data = json.loads(result.stdout)
    check(data["schema_version"] == 1, "one versioned JSON result")
    return data


def immutable(store):
    return {str(p.relative_to(store)): hashlib.sha256(p.read_bytes()).hexdigest()
            for folder in ("objects", "manifests", "snapshots", "operations")
            for p in (store / folder).rglob("*") if p.is_file()}


def foundation():
    owner = ROOT / "project"
    owner.mkdir()
    (owner / "parser").mkdir()
    (owner / "parser/code").write_text("base\n")
    (owner / "secret").write_text("NTV_UNIQUE_FAKE_TASK_CANARY_a024c8\n")
    store = ROOT / "store"
    run(owner, "start", "--store", store)
    run(owner, "share", "parser", "--with", "worker", "--read", "--write")
    a = run(owner, "work", "parser", "--with", "worker")["data"]
    worker = Path(a["work"]["directory"])
    session = run(owner, "sessions", "parser")["data"]["sessions"][0]["id"]
    run(owner, "work", "sibling", "--with", "worker")
    works = run(worker, "works")["data"]["works"]
    check([w["name"] for w in works] == ["parser"], "same-principal assignment discovery is isolated")
    known = run(worker, "inspect", "sibling", expected=1)
    absent = run(worker, "inspect", "absent", expected=1)
    check(known["error"] == absent["error"], "foreign/absent work indistinguishable")
    check(run(worker, "undo", expected=1)["error"]["code"] == "OPERATION_DENIED", "undo default denied")
    token = run(worker, "status")["data"]["version"]
    run(owner, "work", "unrelated", "--with", "worker")
    check(run(worker, "status")["data"]["version"] == token, "unrelated work leaves token unchanged")
    (worker / "parser/code").write_text("saved\n")
    rid = str(uuid.uuid4())
    saved = run(worker, "save", "parser fix", "--request-id", rid)
    (worker / "parser/code").write_text("later unsaved\n")
    check(run(worker, "save", "parser fix", "--request-id", rid) == saved, "exact save receipt replay")
    check((worker / "parser/code").read_text() == "later unsaved\n", "replay preserves later bytes")
    project_id = json.loads((worker / ".ntv").read_text())["project_id"]
    for suffix, revoked in (("active", False), ("revoked", True)):
        if revoked:
            run(owner, "session", "revoke", session)
        for cmd in (("recover", project_id, "--to", ROOT / f"owner-{suffix}"),
                    ("restore-backup", ROOT / "missing-bundle", "--store", ROOT / f"restore-{suffix}"),
                    ("start",)):
            run(worker, *cmd, expected=1)
        check(not (ROOT / f"owner-{suffix}").exists(), f"{suffix} recovery cannot create owner view")
    check(run(worker, "save", "parser fix", "--request-id", rid, expected=1)["error"]["code"]
          == "SESSION_REVOKED", "revoked session cannot replay stored response")
    run(owner, "combine", "parser")
    check((owner / "parser/code").read_text() == "saved\n", "revocation retains accepted proposal")
    run(owner, "verify")
    run(owner, "capabilities", "worker", "--set", "inspect,save,close")
    scope_path = ROOT / "close-scope.json"
    scope_path.write_text(json.dumps({"format": 1, "rules": [{"path":"parser","effect":"allow","read":True,"write":True}],
                                      "operations":["inspect","save","close"]}))
    for request in (False, True):
        name = "close-request" if request else "close-direct"
        work = Path(run(owner,"work",name,"--with","worker","--scope-file",scope_path)["data"]["work"]["directory"])
        args = ["close",name] + (["--request-id",str(uuid.uuid4())] if request else [])
        run(work,*args)
        run(work,*args,expected=1)
        check(work.exists(), "closed work directory retained")
    bundle = ROOT / "backup.ntvb"
    run(owner, "backup", "--output", bundle)
    restored = ROOT / "restored"
    run(owner, "restore-backup", bundle, "--store", restored)
    original_id = json.loads((store / "project.json").read_text())["instance_id"]
    check(json.loads((restored / "project.json").read_text())["instance_id"] != original_id,
          "restore creates distinct store instance")
    for e in (restored / "executions").glob("*.json"):
        check(json.loads(e.read_text())["status"] == "revoked", "restored session is inactive")


def replay_race():
    owner = ROOT / "project"
    worker = Path(run(owner,"work","race","--with","worker")["data"]["work"]["directory"])
    sid = run(owner,"sessions","race")["data"]["sessions"][0]["id"]
    (worker / "parser/code").write_text("race saved\n")
    rid = str(uuid.uuid4())
    run(worker,"save","race","--request-id",rid)
    ready = ROOT / "replay-ready"
    argv = [str(BINARY),"--json","save","race","--request-id",rid]
    replay = subprocess.Popen(argv,cwd=worker,env={**ENV,"NTV_TEST_PAUSE_AT":"receipt_ready",
                               "NTV_TEST_READY_FILE":str(ready)},stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
    revoke = None
    try:
        deadline = time.monotonic() + 10
        while not ready.exists() and replay.poll() is None and time.monotonic() < deadline:
            time.sleep(.01)
        check(ready.exists(),"replay reaches locked receipt disclosure boundary")
        revoke_argv = [str(BINARY),"--json","session","revoke",sid]
        revoke = subprocess.Popen(revoke_argv,cwd=owner,env=ENV,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
        time.sleep(.2)
        check(revoke.poll() is None,"revocation waits while replay holds disclosure lock")
        replay.kill()
        out, err = replay.communicate(timeout=5)
        CALLS.append({"argv":argv,"cwd":str(worker),"exit":replay.returncode,"stdout":out,"stderr":err})
        out, err = revoke.communicate(timeout=10)
        CALLS.append({"argv":revoke_argv,"cwd":str(owner),"exit":revoke.returncode,"stdout":out,"stderr":err})
        check(revoke.returncode == 0 and json.loads(out)["outcome"] == "completed","revocation completes after interrupted replay releases lock")
        check(run(worker,"save","race","--request-id",rid,expected=1)["error"]["code"] == "SESSION_REVOKED",
              "revocation prevents subsequent replay disclosure")
    finally:
        for process in (replay,revoke):
            if process is not None and process.poll() is None:
                process.kill()
                process.communicate(timeout=5)


def handoff():
    owner=ROOT/"project"
    a=Path(run(owner,"work","handoff","--with","worker")["data"]["work"]["directory"])
    sid=run(owner,"sessions","handoff")["data"]["sessions"][0]["id"]
    (a/"parser/code").write_text("proposal\n")
    run(a,"save","proposal")
    (a/"parser/code").write_text("experiment\n")
    rid=str(uuid.uuid4())
    version=run(owner,"status")["data"]["version"]
    argv=["session","replace",sid,"--request-id",rid,"--expected-version",version,"--model","replacement-test-model"]
    result=run(owner,*argv)
    b=Path(result["data"]["directory"])
    check(b!=a and (a/"parser/code").read_text()=="experiment\n","fresh handoff preserves source directory")
    check((b/"parser/code").read_text()=="experiment\n","unsaved experiment carried")
    import base64
    check(base64.b64decode(run(b,"read","parser/code")["data"]["bytes_base64"])==b"proposal\n","saved proposal remains separate")
    check(run(owner,*argv)==result,"owner handoff request exactly replays despite old expected version")
    run(a,"status",expected=1)
    run(owner,"verify")


def legacy_v2():
    binary = Path(os.environ["NTV_V2_BIN"]).resolve()
    owner = ROOT / "v2-project"
    owner.mkdir()
    (owner / "code").write_text("original\n")
    store = ROOT / "v2-store"
    run(owner, "start", "--store", store, binary=binary)
    run(owner, "share", "code", "--with", "worker", "--read", "--write", binary=binary)
    w = Path(run(owner, "work", "legacy", "--with", "worker", binary=binary)["data"]["work"]["directory"])
    (w / "code").write_text("unsaved legacy\n")
    before = immutable(store)
    run(owner, "status")
    run(owner, "save", "upgrade required", expected=1)
    upgrade = run(owner, "upgrade")
    check(Path(upgrade["data"]["backup"]).is_file(), "verified upgrade backup exists")
    after = immutable(store)
    check(all(after.get(k) == v for k, v in before.items()), "v2 immutable history byte parity")
    check((w / "code").read_text() == "unsaved legacy\n", "upgrade retains dirty legacy directory")
    check(run(w, "status", expected=1)["error"]["code"] == "SESSION_REVOKED", "legacy view needs explicit issuance")
    run(owner, "save", "old client", binary=binary, expected=1)
    run(owner, "verify")


try:
    foundation()
    replay_race()
    handoff()
    legacy_v2()
finally:
    (ROOT / "commands.json").write_text(json.dumps(CALLS, indent=2) + "\n")
    (ROOT / "checks.json").write_text(json.dumps(CHECKS, indent=2) + "\n")
    print(f"Evidence: {ROOT}; passed assertions: {len(CHECKS)}")
