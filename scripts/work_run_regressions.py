"""Regressions for the Codex review findings on `ntv work run` (0.6.7)."""
import os
import subprocess
import time
from qualification_support import BIN
from stat_cache_support import fault_hooks
from work_run_support import run, setup


def round1_regressions():
    """Codex round 1: target aliasing, hard links, other projects, standard
    streams, leftover processes, TMPDIR placement and umask, subdirectories."""
    p, task, sibling = setup()
    marker = p.base / "ran"
    # The work directory replaced by a link to another work: refused.
    saved = task.with_name(task.name + ".kept")
    task.rename(saved)
    task.symlink_to(sibling)
    reply, _ = run(p, "task", "--", "touch", marker, code=1)
    assert reply["error"]["code"] == "INVALID_BINDING" and not marker.exists(), reply
    task.unlink()
    saved.rename(task)
    # A hard link placed in the work directory beforehand: refused.
    obj = next(x for x in (p.store / "objects").rglob("*") if x.is_file())
    os.link(obj, task / "linked")
    reply, _ = run(p, "task", "--", "touch", marker, code=2)
    assert reply["error"]["code"] == "SANDBOX_PATH_REFUSED" and not marker.exists(), reply
    (task / "linked").unlink()
    # Another project in the same registry, and one from another registry.
    other = p.base / "project-b"
    other.mkdir()
    (other / "b.txt").write_text("project b\n")
    subprocess.run([BIN, "--json", "start", "--store", p.base / "store-b"], cwd=other,
                   env=p.env, check=True, capture_output=True)
    foreign = p.base / "foreign"
    foreign.mkdir()
    (foreign / "f.txt").write_text("foreign\n")
    subprocess.run([BIN, "--json", "start", "--store", p.base / "store-f"], cwd=foreign,
                   env={**p.env, "NTV_DATA_DIR": str(p.base / "data-f")}, check=True,
                   capture_output=True)
    for path in (other, other / "b.txt", p.base / "store-b", foreign, foreign / "f.txt"):
        reply, _ = run(p, "task", "--read", path, "--", "touch", marker, code=2)
        assert reply["error"]["code"] == "SANDBOX_PATH_REFUSED", (path, reply)
    assert not marker.exists()
    # Standard streams that are protected files: refused; ordinary ones work.
    with open(obj, "rb") as stdin:
        reply, _ = run(p, "task", "--", "cat", code=2, stdin=stdin)
    assert reply["error"]["code"] == "SANDBOX_PATH_REFUSED", reply
    with open(p.root / "edit", "ab") as out:
        r = subprocess.run([BIN, "work", "run", "task", "--", "echo", "escaped"], cwd=p.root,
                           env=p.env, stdout=out, stderr=subprocess.PIPE, text=True)
    assert r.returncode == 2 and "escaped" not in (p.root / "edit").read_text(), r.stderr
    free = p.base / "input.txt"
    free.write_text("plain input\n")
    with open(free, "rb") as stdin:
        reply, err = run(p, "task", "--", "cat", stdin=stdin)
    assert "plain input" in err, err
    # Processes left running are stopped before saving; they cannot change .ntv.
    reply, _ = run(p, "task", "--save", "with a leftover", "--", "sh", "-c",
                   "setsid sh -c 'sleep 1; printf x >> .ntv; sleep 67.0671' & echo seven >> edit")
    d = reply["data"]
    assert d["saved"] and d["sandbox"]["stopped_processes"] >= 1, d
    time.sleep(1.5)
    assert not (task / ".ntv").read_bytes().endswith(b"x")
    left = [line for line in subprocess.run(["ps", "-eo", "pid,ppid,stat,args"], capture_output=True,
            text=True).stdout.splitlines() if line.split(None, 3)[-1].startswith(("sleep 67", "sh -c sleep 1"))]
    assert not left, left
    # TMPDIR inside NTV data: refused before anything is created there.
    before = sorted((p.base / "data").rglob("*"))
    reply, _ = run(p, "task", "--", "true", code=2, env={**p.env, "TMPDIR": str(p.base / "data")})
    assert sorted((p.base / "data").rglob("*")) == before
    # A restrictive umask still gives a usable private TMPDIR.
    reply, _ = run(p, "task", "--", "sh", "-c", 'touch "$TMPDIR/x" && test -w "$TMPDIR"',
                   preexec_fn=lambda: os.umask(0o777))
    # Launching from a subdirectory of the work directory works.
    (task / "sub").mkdir()
    run(p, "task", "--", "true", cwd=task / "sub")
    (task / "sub").rmdir()


def controlling_terminal_counts():
    """Codex round 1: redirected streams with a controlling terminal still
    count as a terminal when TIOCSTI typing is enabled (debug hook)."""
    if not fault_hooks():
        return
    import pty
    p, task, _ = setup()
    marker = p.base / "ran"
    pid, leader = pty.fork()
    if pid == 0:
        null = os.open(os.devnull, os.O_RDWR)
        for fd in (0, 1, 2):
            os.dup2(null, fd)
        os.chdir(p.root)
        os.execve(BIN, [BIN, "work", "run", "task", "--", "touch", str(marker)],
                  {**p.env, "NTV_TEST_LEGACY_TIOCSTI": "1"})
    _, status = os.waitpid(pid, 0)
    os.close(leader)
    assert os.waitstatus_to_exitcode(status) == 1 and not marker.exists(), status


def round2_regressions():
    """Codex round 2: records nested below the target, aliases below
    caller-chosen grants, exact TMPDIR mode."""
    p, task, sibling = setup()
    marker = p.base / "ran"
    # Another registered project's store placed inside this work directory.
    nested = p.base / "project-n"
    nested.mkdir()
    (nested / "n.txt").write_text("n\n")
    subprocess.run([BIN, "--json", "start", "--store", task / "nested-store"], cwd=nested,
                   env=p.env, check=True, capture_output=True)
    reply, _ = run(p, "task", "--", "touch", marker, code=2)
    assert reply["error"]["code"] == "SANDBOX_PATH_REFUSED" and not marker.exists(), reply
    p2, task2, _ = setup()
    marker = p2.base / "ran"
    grant = p2.base / "grant"
    (grant / "deep").mkdir(parents=True)
    obj = next(x for x in (p2.store / "objects").rglob("*") if x.is_file())
    # A hard link to a protected file below a granted directory, or granted exactly.
    os.link(obj, grant / "deep" / "linked")
    for flag, path in (("--read", grant), ("--write", grant), ("--read", grant / "deep" / "linked")):
        reply, _ = run(p2, "task", flag, path, "--", "touch", marker, code=2)
        assert reply["error"]["code"] == "SANDBOX_PATH_REFUSED", (flag, path, reply)
    (grant / "deep" / "linked").unlink()
    # Hard links among the grant's own files are fine.
    (grant / "a").write_text("a\n")
    os.link(grant / "a", grant / "b")
    run(p2, "task", "--read", grant, "--", "cat", grant / "b")
    # A project of another registry below a granted directory.
    foreign = grant / "deep" / "foreign"
    foreign.mkdir()
    (foreign / "f.txt").write_text("f\n")
    subprocess.run([BIN, "--json", "start", "--store", p2.base / "store-f"], cwd=foreign,
                   env={**p2.env, "NTV_DATA_DIR": str(p2.base / "data-f")}, check=True,
                   capture_output=True)
    for flag in ("--read", "--write"):
        reply, _ = run(p2, "task", flag, grant, "--", "touch", marker, code=2)
        assert reply["error"]["code"] == "SANDBOX_PATH_REFUSED", (flag, reply)
    assert not marker.exists()
    # TMPDIR is exactly 0700 even with umask 000.
    reply, err = run(p2, "task", "--", "sh", "-c", 'stat -c %a "$TMPDIR"',
                     preexec_fn=lambda: os.umask(0))
    assert err.strip().splitlines()[-1] == "700", err
