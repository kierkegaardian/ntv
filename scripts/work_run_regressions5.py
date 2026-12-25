"""Regressions for Codex round 5 on `ntv work run` (0.6.7)."""
import json
import os
import subprocess
from qualification_support import BIN
from stat_cache_support import fault_hooks
from work_run_support import run, setup


def round5_regressions():
    p, task, _ = setup()
    grant = p.base / "grant"
    grant.mkdir()
    (grant / "a").write_text("a\n")
    os.link(grant / "a", grant / "b")
    # Reading a tree with its own hard links is fine; writing it is refused.
    run(p, "task", "--read", grant, "--", "cat", grant / "b")
    marker = p.base / "ran"
    reply, _ = run(p, "task", "--write", grant, "--", "touch", marker, code=2)
    assert reply["error"]["code"] == "SANDBOX_PATH_REFUSED" and not marker.exists(), reply
    if not fault_hooks():
        return
    # A cleanup failure after the command ran says so, and saves nothing.
    env = {**p.env, "NTV_TEST_CLEANUP_FAIL": "1"}
    reply, _ = run(p, "task", "--save", "cleanup failed", "--", "sh", "-c",
                   "echo eleven >> edit", code=1, env=env)
    assert reply["error"]["code"] == "SANDBOX_CLEANUP_FAILED", reply
    assert "ran" in reply["error"]["message"] and "nothing was saved" in reply["error"]["message"]
    assert (task / "edit").read_text().endswith("eleven\n")
    assert "cleanup failed" not in json.dumps(p.call("history")["data"])
    r = subprocess.run([BIN, "work", "run", "task", "--", "true"], cwd=p.root, env=env,
                       capture_output=True, text=True)
    assert r.returncode == 1 and "the command ran" in r.stderr and "nothing ran" not in r.stderr, r.stderr


def round6_regressions():
    """Codex round 6: post-run failures say the command ran; protected paths
    stay out of refusal messages."""
    p, task, sibling = setup()
    marker = p.base / "ran"
    # A blank description is refused before anything runs.
    reply, _ = run(p, "task", "--save", " ", "--", "touch", marker, code=1)
    assert not marker.exists(), reply
    # A save that fails after the command ran: RUN_NOT_SAVED, effects stay.
    reply, _ = run(p, "task", "--save", "with a link", "--", "sh", "-c",
                   "touch ran-here; ln -s edit link-in-work", code=1)
    assert reply["error"]["code"] == "RUN_NOT_SAVED" and (task / "ran-here").exists(), reply
    assert "ran" in reply["error"]["next_action"] and not reply["error"]["retryable"], reply
    r = subprocess.run([BIN, "work", "run", "task", "--save", "again", "--", "true"],
                       cwd=p.root, env=p.env, capture_output=True, text=True)
    assert r.returncode == 1 and "Nothing was saved" in r.stderr, r.stderr
    (task / "link-in-work").unlink()
    (task / "ran-here").unlink()
    # An unreadable protected subtree is reported without its path.
    grant = p.base / "grant"
    grant.mkdir()
    (grant / "a").write_text("a\n")
    os.link(grant / "a", grant / "b")
    closed = sibling / "canary-protected-name-067"
    closed.mkdir()
    closed.chmod(0)
    try:
        reply, _ = run(p, "task", "--read", grant, "--", "true", code=2)
        r = subprocess.run([BIN, "work", "run", "task", "--read", str(grant), "--", "true"],
                           cwd=p.root, env=p.env, capture_output=True, text=True)
    finally:
        closed.chmod(0o700)
        closed.rmdir()
    for text in (json.dumps(reply), r.stdout + r.stderr):
        assert "canary-protected-name-067" not in text and str(sibling) not in text, text
