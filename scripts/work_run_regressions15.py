"""Regressions for Codex round 15 on `ntv work run` (0.6.7)."""
import json
import os
import subprocess
import time
from qualification_support import BIN
from work_run_support import run, setup


def round15_regressions():
    p, task, _ = setup()
    # A second run of the same work while one is running: BUSY, nothing runs.
    first = subprocess.Popen([BIN, "--json", "work", "run", "task", "--save", "first", "--", "sh",
                              "-c", "echo a >> edit; sleep 3"], cwd=p.root, env=p.env,
                             stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    time.sleep(1)
    reply, _ = run(p, "task", "--save", "second", "--", "touch", "ran-here", code=5)
    assert reply["error"]["code"] == "BUSY" and not (task / "ran-here").exists(), reply
    out, _ = first.communicate(timeout=60)
    assert first.returncode == 0 and json.loads(out)["data"]["saved"], out
    # A leftover temporary directory is reported, structurally, even when the
    # run fails (a temporary folder whose path has a space).
    spaced = p.base / "tmp with space"
    spaced.mkdir()
    reply, _ = run(p, "task", "--save", "x", "--", "sh", "-c",
                   'mkdir "$TMPDIR/d" && touch "$TMPDIR/d/f" && chmod 500 "$TMPDIR/d"; printf " " >> .ntv',
                   code=1, env={**p.env, "TMPDIR": str(spaced)})
    assert reply["error"]["code"] == "RUN_NOT_SAVED", reply
    left = reply["data"]["temporary_left"]
    assert left.startswith(str(spaced) + "/ntv-run-") and os.path.isdir(left), reply
    subprocess.run(["chmod", "-R", "u+rwx", left], check=True)
    subprocess.run(["rm", "-rf", left], check=True)


def parent_death_keeps_the_work_locked():
    """Round 16: if NTV itself is killed, the command stops with it, and a
    descendant still running keeps the work locked (inherited lock)."""
    p, task, _ = setup()
    token = "67.0676"
    process = subprocess.Popen([BIN, "--json", "work", "run", "task", "--", "sh", "-c",
                                f"setsid sleep {token} & sleep {token}1"], cwd=p.root, env=p.env,
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                               start_new_session=True)
    time.sleep(1.5)
    process.kill()
    process.wait(timeout=10)
    time.sleep(0.5)
    pids = subprocess.run(["pgrep", "-f", f"^sleep {token}"], capture_output=True, text=True).stdout.split()
    assert pids, "the detached descendant should still be running"
    try:
        reply, _ = run(p, "task", "--save", "while locked", "--", "touch", "ran-here", code=5)
        assert reply["error"]["code"] == "BUSY" and not (task / "ran-here").exists(), reply
    finally:
        for pid in pids:
            os.kill(int(pid), 9)
    time.sleep(0.5)
    run(p, "task", "--", "true")
