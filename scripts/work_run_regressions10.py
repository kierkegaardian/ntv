"""Regressions for Codex round 10 on `ntv work run` (0.6.7)."""
import json
import os
import sys
from work_run_support import run, setup

PROBE = r'''
import errno, json, os, sys
out = {}
for name, fn in (("list_pts", lambda: os.listdir("/dev/pts")),
                 ("read_other", lambda: os.close(os.open(sys.argv[1], os.O_RDONLY | os.O_NOCTTY))),
                 ("write_other", lambda: os.close(os.open(sys.argv[1], os.O_WRONLY | os.O_NOCTTY)))):
    try:
        fn(); out[name] = "ALLOWED"
    except OSError as e:
        out[name] = "denied:" + errno.errorcode.get(e.errno, str(e.errno))
print(json.dumps(out))
'''


def round10_regressions():
    p, task, _ = setup()
    # Another terminal of the same user is neither listed nor opened.
    leader, follower = os.openpty()
    try:
        other = os.ttyname(follower)
        reply, err = run(p, "task", "--", sys.executable, "-I", "-c", PROBE, other)
    finally:
        os.close(leader)
        os.close(follower)
    found = json.loads(err.strip().splitlines()[-1])
    assert all(v.startswith("denied:") for v in found.values()), found
    assert "/dev/pts" not in reply["data"]["sandbox"]["readable"], reply
    # A grant whose resolved path is not UTF-8 is refused before running.
    odd = os.fsencode(str(p.base)) + b"/odd-\xff-name"
    os.mkdir(odd)
    marker = p.base / "ran"
    import subprocess
    from qualification_support import BIN
    r = subprocess.run([os.fsencode(BIN), b"--json", b"work", b"run", b"task", b"--read", odd, b"--",
                        b"touch", os.fsencode(str(marker))], cwd=p.root, env=p.env,
                       capture_output=True)
    reply = json.loads(r.stdout)
    assert r.returncode == 2 and reply["error"]["code"] == "SANDBOX_PATH_REFUSED", reply
    assert not marker.exists()
