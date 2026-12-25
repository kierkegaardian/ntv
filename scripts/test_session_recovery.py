#!/usr/bin/env python3
"""Process interruptions and competing commands for task/session transitions."""
from concurrent.futures import ThreadPoolExecutor
import base64
import json
from pathlib import Path
import subprocess
from qualification_support import BIN, Project, RECORDS, request, run


def setup():
    p = Project()
    a = p.work()
    p.write("edit", "saved proposal", root=a)
    run(a, "save", "proposal", env=p.env)
    p.write("edit", "unsaved experiment", root=a)
    sid = p.call("sessions", "task")["data"]["sessions"][0]["id"]
    return p, a, sid


def assert_replaced(p, a, args):
    result = p.call(*args)
    assert result == p.call(*args)
    b = Path(result["data"]["directory"])
    assert a != b
    assert (a / "edit").read_bytes() == (b / "edit").read_bytes() == b"unsaved experiment"
    assert base64.b64decode(run(b, "read", "edit", env=p.env)["data"]["bytes_base64"]) == b"saved proposal"
    assert run(a, "status", code=1, env=p.env)["error"]["code"] == "SESSION_REVOKED"
    sessions = p.call("sessions", "task")["data"]["sessions"]
    assert len(sessions) == 2 and sum(s["status"] == "active" for s in sessions) == 1
    ops = [json.loads(f.read_bytes()) for f in (p.store / "operations").glob("*.json")]
    assert sum(o["action"] == "handoff_capture" for o in ops) == 1
    assert sum(o["action"] == "session_replace" for o in ops) == 1
    p.call("verify")


def interruption_matrix():
    # All three transactions: durable revoke, capture, final activation.
    phases = [(phase, n) for n in (1, 2, 3)
              for phase in ("journal_prepared", "materialization_complete", "locator_updated",
                            "metadata_updated", "state_published")]
    phases += [(phase, 1) for phase in ("session_revoked", "handoff_captured", "handoff_destination",
               "before_file_change", "temp_created", "temp_written", "temp_synced", "file_renamed",
               "materialize_written", "session_activated")]
    for phase, occurrence in phases:
        p, a, sid = setup()
        token = p.call("status")["data"]["version"]
        args = ["session", "replace", sid, "--request-id", request(), "--expected-version", token]
        p.kill(p.root, args, phase, occurrence)
        assert_replaced(p, a, args)
    # Standalone revocation can never be lost or resurrected on recovery.
    for phase in ("journal_prepared", "metadata_updated", "state_published"):
        p, a, sid = setup()
        args = ["session", "revoke", sid, "--request-id", request()]
        p.kill(p.root, args, phase)
        first = p.call(*args)
        assert first == p.call(*args)
        run(a, "status", code=1, env=p.env)
        assert (a / "edit").read_bytes() == b"unsaved experiment"
        p.call("verify")


def unexpected_and_disk():
    p, a, sid = setup()
    rid = request()
    args = ["session", "replace", sid, "--request-id", rid]
    # The first temp_written is the pre-journal handoff capture; the second is
    # inside the final journaled materialization of the new session directory.
    p.kill(p.root, args, "temp_written", 2)
    assert (p.store / "transaction.json").exists()
    # Find the reserved root in owner-controlled recovery metadata, solely to
    # inject an out-of-band filesystem change, not to orchestrate normal work.
    h = next((p.store / "handoffs").rglob(f"{rid}.json"))
    b = Path(json.loads(h.read_bytes())["target"]["root"])
    p.write("edit", "unexpected writer", root=b)
    p.call(*args, code=5)
    assert (b / "edit").read_bytes() == b"unexpected writer"
    # Keeping edits is limited to owner views; a task directory stays blocked.
    blocked = p.call("resume", "--keep-edits", code=5)
    assert blocked["data"]["blocked_paths"] == [str(b / "edit")], blocked
    assert blocked["data"]["keep_edits_available"] is False, blocked
    assert (b / "edit").read_bytes() == b"unexpected writer"
    assert (a / "edit").read_bytes() == b"unsaved experiment"
    (b / "edit").rename(p.base / "retained-unexpected")
    assert_replaced(p, a, args)
    # ENOSPC at the destination or in the pre-journal capture (the first
    # temp_created) fails cleanly; per-file ENOSPC in the final journaled
    # materialization (before_file_change) leaves recovery pending.
    for phase, code in (("handoff_destination", 1), ("temp_created", 1), ("before_file_change", 5)):
        p, a, sid = setup()
        args = ["session", "replace", sid, "--request-id", request()]
        run(p.root, *args, code=code, env={**p.env, "NTV_TEST_DISK_FULL_AT": phase})
        assert (p.store / "transaction.json").exists() == (code == 5)
        run(a, "status", code=1, env=p.env)
        assert_replaced(p, a, args)


def competing(root, env, jobs):
    def invoke(args):
        r = subprocess.run([BIN, "--json", *map(str, args)], cwd=root, env=env,
                           capture_output=True, text=True, timeout=20)
        reply = json.loads(r.stdout)
        RECORDS.append({"race_command": args[0], "exit": r.returncode})
        return r.returncode, reply
    with ThreadPoolExecutor(max_workers=len(jobs)) as pool:
        return list(pool.map(invoke, jobs))


def concurrency():
    for same_request in (False, True):
        p, a, sid = setup()
        rid = request()
        jobs = [["session", "replace", sid, "--request-id", rid],
                ["session", "replace", sid, "--request-id", rid if same_request else request()]]
        results = competing(p.root, p.env, jobs)
        assert sum(code == 0 for code, _ in results) == (2 if same_request else 1)
        if same_request:
            assert results[0] == results[1]
        else:
            assert sorted(code for code, _ in results) == [0, 1]
        assert len(p.call("sessions", "task")["data"]["sessions"]) == 2
        p.call("verify")
    p, a, sid = setup()
    p.call("session", "revoke", sid)
    results = competing(p.root, p.env, [["session", "issue", "task", "--request-id", request()]
                                       for _ in range(2)])
    assert sorted(code for code, _ in results) == [0, 1]
    p.call("verify")
    p = Project()
    a = p.work(operations=["inspect", "save", "close"])
    p.write("edit", "race bytes", root=a)
    results = competing(a, p.env, [["save", "racing save", "--request-id", request()],
                                  ["close", "task", "--request-id", request()]])
    assert results[1][0] == 0 and results[0][0] in (0, 1)
    assert (a / "edit").read_bytes() == b"race bytes"
    p.call("verify")
    p, a, sid = setup()
    with ThreadPoolExecutor(max_workers=2) as pool:
        saved = pool.submit(run, a, "save", "racing save", env=p.env)
        revoked = pool.submit(p.call, "session", "revoke", sid)
        try:
            saved.result()
        except AssertionError as failure:
            assert "SESSION_REVOKED" in str(failure)
        revoked.result()
    run(a, "status", code=1, env=p.env)
    assert (a / "edit").read_bytes() == b"unsaved experiment"
    p.call("verify")
    p, a, sid = setup()
    bundle = p.base / "racing-backup"
    results = competing(p.root, p.env, [["backup", "--output", str(bundle)],
                                       ["session", "revoke", sid]])
    assert all(code == 0 for code, _ in results)
    restored = p.base / "restored"
    run(p.base, "restore-backup", bundle, "--store", restored,
        env={**p.env, "NTV_DATA_DIR": str(p.base / "restore-data")})
    records = [json.loads(f.read_bytes()) for f in (restored / "executions").glob("*.json")]
    assert all(r["status"] == "revoked" for r in records)


if __name__ == "__main__":
    interruption_matrix()
    unexpected_and_disk()
    concurrency()
    print(json.dumps({"suite": "session_recovery", "passed": True, "checks": RECORDS}, indent=2))
