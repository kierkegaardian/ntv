"""Regressions for Codex round 3 on `ntv work run` (0.6.7)."""
import json
import os
import signal
import subprocess
import time
from qualification_support import BIN
from work_run_support import run, setup


def start_foreign(p, where, store, data):
    """A project of another registry (another NTV_DATA_DIR)."""
    where.mkdir(parents=True)
    (where / "f.txt").write_text("foreign\n")
    subprocess.run([BIN, "--json", "start", "--store", store], cwd=where,
                   env={**p.env, "NTV_DATA_DIR": str(data)}, check=True, capture_output=True)


def refused(p, *args):
    marker = p.base / "ran"
    reply, _ = run(p, "task", *args, "--", "touch", marker, code=2)
    assert reply["error"]["code"] == "SANDBOX_PATH_REFUSED" and not marker.exists(), (args, reply)


def round3_regressions():
    p, task, sibling = setup()
    grant = p.base / "grant"
    grant.mkdir()
    # Another registry's store inside the work directory (no .ntv there).
    start_foreign(p, p.base / "fa", task / "foreign-store", p.base / "data-a")
    refused(p)
    subprocess.run(["rm", "-rf", str(task / "foreign-store")], check=True)
    # Another registry's store or data directory below a grant.
    start_foreign(p, p.base / "fb", grant / "deep" / "store-b", grant / "data-b")
    refused(p, "--read", grant / "deep")
    refused(p, "--write", grant)
    subprocess.run(["rm", "-rf", str(grant / "deep"), str(grant / "data-b")], check=True)
    # An exact --write file, and a command file, hard-linked to protected files.
    obj = next(x for x in (p.store / "objects").rglob("*") if x.is_file())
    os.link(obj, grant / "obj-link")
    refused(p, "--write", grant / "obj-link")
    (grant / "obj-link").unlink()
    tool = p.root / "tool.sh"
    tool.write_text("#!/bin/sh\ntrue\n")
    tool.chmod(0o700)
    os.link(tool, grant / "tool")
    reply, _ = run(p, "task", "--", grant / "tool", code=2)
    assert reply["error"]["code"] == "SANDBOX_PATH_REFUSED", reply
    (grant / "tool").unlink()
    # A protected tree that cannot be read completely refuses when it must be
    # searched (a grant holds a multi-link file).
    (grant / "a").write_text("a\n")
    os.link(grant / "a", grant / "b")
    closed = sibling / "closed"
    closed.mkdir()
    closed.chmod(0)
    try:
        refused(p, "--read", grant)
    finally:
        closed.chmod(0o700)
        closed.rmdir()
    run(p, "task", "--read", grant, "--", "true")
    # A directory named only in a nested handoff record is protected.
    hidden = p.base / "handoff-only"
    hidden.mkdir()
    nested = p.store / "handoffs" / "fixture-view"
    nested.mkdir(parents=True, exist_ok=True)
    (nested / "fixture.json").write_text(json.dumps({"directory": str(hidden)}))
    refused(p, "--read", hidden)
    (nested / "fixture.json").unlink()
    nested.rmdir()
    # With SIGCHLD ignored by the caller, leftovers are still stopped and
    # reaped before the save.
    reply, _ = run(p, "task", "--save", "sigchld", "--", "sh", "-c",
                   "setsid sh -c 'sleep 1; printf x >> .ntv; sleep 67.0672' & echo nine >> edit",
                   preexec_fn=lambda: signal.signal(signal.SIGCHLD, signal.SIG_IGN))
    assert reply["data"]["saved"] and reply["data"]["sandbox"]["stopped_processes"] >= 1, reply
    time.sleep(1.5)
    assert not (task / ".ntv").read_bytes().endswith(b"x")


def round4_regressions():
    """Codex round 4: grants inside an unregistered store or data directory,
    completed access replacements, non-regular records, blocked SIGINT."""
    p, task, _ = setup()
    vault = p.base / "vault"
    start_foreign(p, p.base / "fv", vault / "store-v", vault / "data-v")
    obj = next(x for x in (vault / "store-v" / "objects").rglob("*") if x.is_file())
    for flag, path in (("--read", vault / "store-v" / "objects"), ("--write", vault / "store-v" / "objects"),
                       ("--read", obj), ("--read", vault / "data-v" / "registry.json"),
                       ("--write", vault / "data-v" / "views")):
        refused(p, flag, path)
    tool = vault / "store-v" / "tool.sh"
    tool.write_text("#!/bin/sh\ntrue\n")
    tool.chmod(0o700)
    reply, _ = run(p, "task", "--", tool, code=2)
    assert reply["error"]["code"] == "SANDBOX_PATH_REFUSED", reply
    reply, _ = run(p, "task", "--", "true", code=2,
                   env={**p.env, "TMPDIR": str(vault / "data-v")})
    assert reply["error"]["code"] == "SANDBOX_PATH_REFUSED", reply
    # After an access replacement the work runs in its new directory.
    session = p.call("work", "show", "task")["data"]["work"]["session_id"]
    p.call("work", "access", "replace", session)
    moved = p.call("work", "show", "task")["data"]["work"]["directory"]
    assert moved != str(task)
    reply, _ = run(p, "task", "--save", "after replacement", "--", "sh", "-c", "echo ten >> edit")
    assert reply["data"]["saved"] and reply["data"]["directory"] == moved, reply
    # A symbolic link among the store's records is damage: nothing runs.
    record = p.store / "views" / "linked.json"
    record.symlink_to(next((p.store / "views").glob("*.json")))
    marker = p.base / "ran"
    reply, _ = run(p, "task", "--", "touch", marker, code=1)
    assert reply["error"]["code"] == "INTEGRITY" and not marker.exists(), reply
    record.unlink()
    # Ctrl-C reaches the command even if the caller had SIGINT blocked.
    process = subprocess.Popen(
        [BIN, "--json", "work", "run", "task", "--", "sleep", "30"], cwd=p.root, env=p.env,
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, start_new_session=True,
        preexec_fn=lambda: signal.pthread_sigmask(signal.SIG_BLOCK, {signal.SIGINT}))
    time.sleep(1.5)
    os.killpg(process.pid, signal.SIGINT)
    out, err = process.communicate(timeout=30)
    assert process.returncode == 130 and json.loads(out)["data"]["signal"] == 2, (out, err)
