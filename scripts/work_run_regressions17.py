"""Regressions for Codex round 17 on `ntv work run` (0.6.7)."""
import json
import os
import subprocess
import time
from qualification_support import BIN
from stat_cache_support import fault_hooks
from work_run_support import run, setup


def round17_regressions():
    # Closed standard streams cannot make the run lock collide with them:
    # with stdout closed in JSON mode, a surviving descendant still locks.
    p, task, _ = setup()
    token = "67.0677"
    process = subprocess.Popen([BIN, "--json", "work", "run", "task", "--", "sh", "-c",
                                f"setsid sleep {token} & sleep {token}1"], cwd=p.root, env=p.env,
                               stdin=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                               preexec_fn=lambda: os.close(1), start_new_session=True)
    time.sleep(1.5)
    process.kill()
    process.wait(timeout=10)
    pids = subprocess.run(["pgrep", "-f", f"^sleep {token}"], capture_output=True, text=True).stdout.split()
    try:
        assert pids, "descendant expected"
        reply, _ = run(p, "task", "--", "touch", "ran-here", code=5)
        assert reply["error"]["code"] == "BUSY" and not (task / "ran-here").exists(), reply
    finally:
        for pid in pids:
            os.kill(int(pid), 9)
    time.sleep(0.5)
    # A result that cannot be written still reports that the command ran and
    # saved, and keeps the command's exit status.
    with open("/dev/full", "w") as full:
        r = subprocess.run([BIN, "--json", "work", "run", "task", "--save", "full stdout", "--",
                            "sh", "-c", "echo full >> edit"], cwd=p.root, env=p.env, stdout=full,
                           stderr=subprocess.PIPE, text=True)
    assert r.returncode == 0 and "ran and its changes were saved" in r.stderr, r.stderr
    assert "full stdout" in json.dumps(p.call("history")["data"])
    if not fault_hooks():
        return
    # The work changing between resolving and locking: resolved again under
    # the lock, so nothing runs.
    ready, resume = p.base / "ready", p.base / "resume"
    env = {**p.env, "NTV_TEST_RUN_READY_FILE": str(ready), "NTV_TEST_RUN_RESUME_FILE": str(resume)}
    process = subprocess.Popen([BIN, "--json", "work", "run", "task", "--", "touch", "ran-here"],
                               cwd=p.root, env=env, stdout=subprocess.PIPE,
                               stderr=subprocess.PIPE, text=True)
    deadline = time.monotonic() + 30
    while not ready.exists():
        assert process.poll() is None and time.monotonic() < deadline, process.communicate()
        time.sleep(0.02)
    p.call("work", "close", "task")
    resume.write_text("go")
    out, err = process.communicate(timeout=60)
    assert process.returncode == 1 and json.loads(out)["outcome"] == "failed", (out, err)
    assert not (task / "ran-here").exists()


def round18_regressions():
    """Round 18: a post-run failure with an unwritable result keeps exit 1 and
    says the command ran; an initially closed JSON output is reported."""
    p, task, _ = setup()
    with open("/dev/full", "w") as full:
        r = subprocess.run([BIN, "--json", "work", "run", "task", "--save", "x", "--", "sh", "-c",
                            "ln -s edit link-here"], cwd=p.root, env=p.env, stdout=full,
                           stderr=subprocess.PIPE, text=True)
    assert r.returncode == 1 and "the command ran" in r.stderr, (r.returncode, r.stderr)
    p, task, _ = setup()
    r = subprocess.run([BIN, "--json", "work", "run", "task", "--save", "closed stdout", "--",
                        "sh", "-c", "echo closed >> edit"], cwd=p.root, env=p.env,
                       stderr=subprocess.PIPE, text=True, preexec_fn=lambda: os.close(1))
    assert r.returncode == 0 and "ran and its changes were saved" in r.stderr, (r.returncode, r.stderr)
    assert "closed stdout" in json.dumps(p.call("history")["data"])


def round19_regressions():
    """Round 19: post-run failures with nowhere to deliver JSON are announced;
    an unwritable stderr never changes the exit status; a caller's own fd 250
    does not disturb the run lock."""
    for target in ("closed", "devnull"):
        p, task, _ = setup()
        out = subprocess.DEVNULL if target == "devnull" else None
        r = subprocess.run([BIN, "--json", "work", "run", "task", "--save", "x", "--", "sh", "-c",
                            "printf ' ' >> .ntv"], cwd=p.root, env=p.env, stdout=out,
                           stderr=subprocess.PIPE, text=True,
                           preexec_fn=(lambda: os.close(1)) if target == "closed" else None)
        assert r.returncode == 1 and "the command ran" in r.stderr, (target, r.returncode, r.stderr)
    if fault_hooks():
        p, task, _ = setup()
        with open("/dev/full", "w") as full:
            r = subprocess.run([BIN, "--json", "work", "run", "task", "--save", "cache", "--", "sh",
                                "-c", "echo cache >> edit"], cwd=p.root, stderr=full,
                               stdout=subprocess.PIPE, text=True,
                               env={**p.env, "NTV_TEST_FAILPOINT": "stat_cache_written"})
        assert r.returncode == 0 and json.loads(r.stdout)["data"]["saved"], (r.returncode, r.stdout)
    p, task, _ = setup()
    spare = os.open(os.devnull, os.O_RDONLY)
    os.dup2(spare, 250)
    try:
        reply, _ = run(p, "task", "--", "sh", "-c", "ls /proc/self/fd", pass_fds=(250,))
        assert reply["data"]["exit_code"] == 0, reply
    finally:
        os.close(250)
        os.close(spare)


def relative_path_entries_are_honoured():
    """Round 20: a relative PATH entry is searched (relative to the caller's
    directory), not skipped: here it names a tool inside the owner's
    directory, so the run is refused instead of using /usr/bin/true."""
    p, task, _ = setup()
    tools = p.root / "tools"
    tools.mkdir()
    (tools / "true").write_text("#!/bin/sh\nexit 0\n")
    (tools / "true").chmod(0o700)
    reply, _ = run(p, "task", "--", "true", code=2, env={**p.env, "PATH": "tools:/usr/bin:/bin"})
    assert reply["error"]["code"] == "SANDBOX_PATH_REFUSED", reply
