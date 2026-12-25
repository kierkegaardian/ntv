"""Regressions for Codex round 7 on `ntv work run` (0.6.7)."""
import json
import os
import subprocess
import tempfile
from pathlib import Path
from qualification_support import BIN
from stat_cache_support import fault_hooks
from work_run_support import run, setup


def call(cwd, env, *args, code=0):
    r = subprocess.run([BIN, "--json", *map(str, args)], cwd=cwd, env=env, capture_output=True,
                       text=True, timeout=120)
    assert r.returncode == code, (args, r.returncode, r.stdout, r.stderr)
    return json.loads(r.stdout)


def round7_regressions():
    # Project A's data directory placed inside project B's directory (B is
    # registered elsewhere): A's work lies inside B, so nothing runs.
    base = Path(tempfile.mkdtemp(prefix="ntv-qualification-r7-"))
    b = base / "b"
    b.mkdir()
    (b / "b.txt").write_text("b\n")
    call(b, {**os.environ, "NTV_DATA_DIR": str(base / "data-b")}, "start", "--store", base / "store-b")
    a = base / "a"
    a.mkdir()
    (a / "edit").write_text("a\n")
    env = {**os.environ, "NTV_DATA_DIR": str(b / "agent-data")}
    call(a, env, "start", "--store", base / "store-a")
    call(a, env, "share", "edit", "--with", "bot", "--read", "--write")
    call(a, env, "work", "new", "nested", "--with", "bot", "--name", "task")
    marker = base / "ran"
    reply = call(a, env, "work", "run", "task", "--", "touch", marker, code=2)
    assert reply["error"]["code"] == "SANDBOX_PATH_REFUSED" and not marker.exists(), reply
    if not fault_hooks():
        return
    # A save interrupted after it may have been recorded is not "unsaved".
    p, task, _ = setup()
    reply, _ = run(p, "task", "--save", "interrupted save", "--", "sh", "-c", "echo x >> edit",
                   code=5, env={**p.env, "NTV_TEST_FAILPOINT": "state_published"})
    assert reply["error"]["code"] == "RUN_SAVE_INCOMPLETE", reply
    assert "Nothing was saved" not in reply["error"]["message"], reply
    assert "resume" in reply["error"]["next_action"], reply


def round8_regressions():
    """Codex round 8: data directory equal to another project's directory or
    store; a version read failing after a successful save."""
    for kind in ("owner", "store"):
        base = Path(tempfile.mkdtemp(prefix=f"ntv-qualification-r8-{kind}-"))
        b = base / "b"
        b.mkdir()
        (b / "b.txt").write_text("b\n")
        call(b, {**os.environ, "NTV_DATA_DIR": str(base / "data-b")}, "start", "--store", base / "store-b")
        a = base / "a"
        a.mkdir()
        (a / "edit").write_text("a\n")
        env = {**os.environ, "NTV_DATA_DIR": str(b if kind == "owner" else base / "store-b")}
        call(a, env, "start", "--store", base / "store-a")
        call(a, env, "share", "edit", "--with", "bot", "--read", "--write")
        call(a, env, "work", "new", "nested", "--with", "bot", "--name", "task")
        marker = base / "ran"
        reply = call(a, env, "work", "run", "task", "--", "touch", marker, code=2)
        assert reply["error"]["code"] == "SANDBOX_PATH_REFUSED" and not marker.exists(), (kind, reply)
    if not fault_hooks():
        return
    p, task, _ = setup()
    reply, _ = run(p, "task", "--save", "version unreadable", "--", "sh", "-c", "echo y >> edit",
                   env={**p.env, "NTV_TEST_VERSION_FAIL": "1"})
    d = reply["data"]
    assert d["saved"] and d["version"] is None, d
    assert "version unreadable" in json.dumps(p.call("history")["data"])


def round9_regressions():
    """Codex round 9: grants reported by capability; a failed wait after the
    command started says so."""
    p, task, _ = setup()
    shm = Path(tempfile.mkdtemp(prefix="ntv067-r9-", dir="/dev/shm"))
    try:
        reply, _ = run(p, "task", "--write", shm, "--", "true", env={**p.env, "TMPDIR": str(shm)})
        box = reply["data"]["sandbox"]
        assert str(shm) in box["writable"] and str(shm) in box["readable"], box
        assert any(w.startswith(str(shm) + "/ntv-run-") for w in box["writable"]), box
        assert "/dev/null" in box["writable"] and str(task.resolve()) in box["writable"], box
    finally:
        subprocess.run(["rm", "-rf", str(shm)], check=True)
    if not fault_hooks():
        return
    reply, _ = run(p, "task", "--save", "after wait failure", "--", "sh", "-c", "echo z >> edit",
                   code=1, env={**p.env, "NTV_TEST_WAIT_FAIL": "1"})
    assert reply["error"]["code"] == "RUN_NOT_SAVED" and "started" in reply["error"]["message"], reply
    assert "after wait failure" not in json.dumps(p.call("history")["data"])
