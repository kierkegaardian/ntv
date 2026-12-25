#!/usr/bin/env python3
"""0.6.7 `ntv work run` (NTV-007): a command confined to its work directory.

Real processes only: escape attempts from inside the sandbox (store, data,
owner, sibling work, symlinks, `..`, /proc, hard links, renames, the parent
process, sockets, inherited descriptors), the allowlist validator through
--read/--write, save-on-success, exit-status passthrough, interruption,
locator tampering and fail-closed refusals. Disposable projects, fake content.
"""
import json
import os
from pathlib import Path
import signal
import socket
import subprocess
import sys
import time
from qualification_support import BIN
from stat_cache_support import fault_hooks
from ux_support import help_pages, plain
from work_run_probe import ALLOWED, DENIED, PROBE

from work_run_support import CANARY, run, setup
from work_run_regressions import (controlling_terminal_counts, round1_regressions,
                                  round2_regressions)
from work_run_regressions3 import round3_regressions, round4_regressions
from work_run_regressions5 import round5_regressions, round6_regressions
from work_run_regressions7 import round7_regressions, round8_regressions, round9_regressions
from work_run_regressions10 import round10_regressions
from work_run_regressions11 import (legacy_work_cannot_run_another, recorded_outputs_are_protected,
                                    round11_regressions)
from work_run_regressions12 import (broken_records_refuse, other_registry_archive_is_protected,
                                    round12_regressions)
from work_run_regressions15 import parent_death_keeps_the_work_locked, round15_regressions
from work_run_regressions17 import (relative_path_entries_are_honoured, round17_regressions,
                                    round18_regressions, round19_regressions)


def escapes_fail():
    p, task, sibling = setup()
    objects = sorted(x for x in (p.store / "objects").rglob("*") if x.is_file())
    listener = socket.socket(socket.AF_UNIX)
    listener.bind(str(p.base / "outside.sock"))
    listener.listen(1)
    abstract = f"ntv067-test-{os.getpid()}"
    hidden = socket.socket(socket.AF_UNIX)
    hidden.bind("\0" + abstract)
    hidden.listen(1)
    targets = {"object": str(objects[0]), "store": str(p.store), "data": str(p.base / "data"),
               "registry": str(p.base / "data/registry.json"), "owner": str(p.root),
               "sibling": str(sibling), "home": str(Path.home()), "canary": str(p.base / "canary.txt"),
               "socket": str(p.base / "outside.sock"), "abstract": abstract, "fd": 50}
    descriptor = os.open(objects[0], os.O_RDONLY)  # inheritable, at a fixed number
    os.dup2(descriptor, 50)

    def fingerprint():
        return {str(x): (x.lstat().st_mode, x.read_bytes() if x.is_file() and not x.is_symlink() else b"")
                for root in (p.store, p.root, sibling) for x in sorted(root.rglob("*"))
                if "stat-cache" not in x.parts}
    before = fingerprint()
    reply, stderr = run(p, "task", "--", sys.executable, "-I", "-c", PROBE, json.dumps(targets),
                        pass_fds=(50,))
    os.close(50)
    os.close(descriptor)
    listener.close()
    hidden.close()
    found = json.loads(stderr.strip().splitlines()[-1])  # JSON mode: command stdout -> stderr
    for name in ALLOWED:
        assert found[name] == "ALLOWED", (name, found)
    for name in DENIED:
        assert found[name].startswith("denied:"), (name, found[name], found)
    assert fingerprint() == before, "protected trees changed"
    assert CANARY not in stderr
    data = reply["data"]
    assert reply["outcome"] == "completed" and data["exit_code"] == 0 and not data["saved"], data
    assert data["sandbox"]["mechanism"] == "landlock" and data["sandbox"]["abi"] >= 9, data
    assert data["sandbox"]["network"] == "allowed", data
    assert Path(data["directory"]) == task.resolve()
    assert (task / "edit").read_text().endswith("escaped\n")  # the control edit stays unsaved
    print("  denied:", ", ".join(f"{n}={found[n][7:]}" for n in DENIED))


def allowlist_is_checked():
    p, task, sibling = setup()
    free = p.base / "free"
    free.mkdir()
    (free / "data.txt").write_text("readable\n")
    (p.base / "to-store").symlink_to(p.store)
    refused = [p.store, p.base / "data", p.root, sibling, p.base, Path.home(), Path("/"),
               p.base / "to-store", p.root / ".." / "store", task / "..",
               next(x for x in (p.store / "objects").rglob("*") if x.is_file()),
               f"/proc/self/root{p.store}"]
    for flag in ("--read", "--write"):
        for path in refused:
            marker = free / "ran"
            reply, _ = run(p, "task", flag, path, "--", "touch", marker, code=2)
            assert reply["error"]["code"] == "SANDBOX_PATH_REFUSED", (path, reply)
            assert str(p.store) not in reply["error"]["message"] or str(p.store) in str(path), reply
            assert not marker.exists(), path
    # A command stored inside the owner's directory is refused.
    script = p.root / "tool.sh"
    script.write_text("#!/bin/sh\ntouch ran\n")
    script.chmod(0o700)
    reply, _ = run(p, "task", "--", script, code=2)
    assert reply["error"]["code"] == "SANDBOX_PATH_REFUSED", reply
    # A temporary directory inside NTV data is refused.
    reply, _ = run(p, "task", "--", "true", code=2, env={**p.env, "TMPDIR": str(p.base / "data")})
    assert reply["error"]["code"] == "SANDBOX_PATH_REFUSED", reply
    # Unrelated paths work, read-only unless --write.
    out = free / "out.txt"
    reply, err = run(p, "task", "--read", free, "--", "sh", "-c",
                     f"cat {free}/data.txt; echo x > {out} || echo write-refused", code=0)
    assert "readable" in err and "write-refused" in err and not out.exists(), err
    reply, _ = run(p, "task", "--write", free, "--", "sh", "-c", f"echo x > {out}")
    assert out.read_text() == "x\n" and str(free.resolve()) in reply["data"]["sandbox"]["writable"]


def save_exit_and_output():
    p, task, _ = setup()
    reply, _ = run(p, "task", "--save", "sandboxed edit", "--", "sh", "-c", "echo six >> edit")
    d = reply["data"]
    assert d["saved"] and d["changed"] == 1 and d["exit_code"] == 0 and d["version"], d
    diff = p.call("diff", "--work", "task")["data"]
    assert "edit" in json.dumps(diff), diff
    # Exit status passes through; a failed command saves nothing.
    reply, _ = run(p, "task", "--save", "should not save", "--", "sh", "-c",
                   "echo seven >> edit; exit 7", code=7)
    d = reply["data"]
    assert d["exit_code"] == 7 and not d["saved"] and d["save_skipped"] == "command_failed", d
    history = json.dumps(p.call("history")["data"])
    assert "should not save" not in history and "sandboxed edit" in history
    # Nothing changed: nothing new saved.
    run(p, "task", "--save", "flush", "--", "sh", "-c", "true")
    reply, _ = run(p, "task", "--save", "again", "--", "true")
    assert reply["data"]["changed"] == 0 and not reply["data"]["saved"], reply
    # Human mode: the command's stdout stays its own; NTV reports on stderr.
    r = run(p, "task", "--", "sh", "-c", "echo from-command; exit 3", json_mode=False, code=3)
    assert r.stdout == "from-command\n", r.stdout
    text = plain(r.stderr, ("work", "run"))
    assert "exit status 3" in text and "unsaved" in text, text
    r = run(p, "task", "--save", "human save", "--", "sh", "-c", "echo eight >> edit",
            json_mode=False)
    assert "Saved its 1 file change(s) in the work as: human save" in plain(r.stderr), r.stderr
    # Killed by a signal: 128 + signal.
    reply, _ = run(p, "task", "--", "sh", "-c", "kill -TERM $$", code=143)
    assert reply["data"]["signal"] == 15, reply
    # A worker may launch from its own work directory.
    reply, _ = run(p, "task", "--", "true", cwd=task)
    assert reply["data"]["exit_code"] == 0
    # Retry flags do not apply.
    r = subprocess.run([BIN, "--json", "--request-id", "7d0d2a55-4a39-4f53-9df5-4c3c0d3b9a01",
                        "work", "run", "task", "--", "true"], cwd=p.root, env=p.env,
                       capture_output=True, text=True)
    assert r.returncode == 2, r


def interrupt_reaches_the_command_only():
    p, task, _ = setup()
    process = subprocess.Popen([BIN, "--json", "work", "run", "task", "--", "sleep", "30"],
                               cwd=p.root, env=p.env, stdout=subprocess.PIPE,
                               stderr=subprocess.PIPE, text=True, start_new_session=True)
    time.sleep(1.5)
    os.killpg(process.pid, signal.SIGINT)  # as a terminal's Ctrl-C would
    out, err = process.communicate(timeout=30)
    assert process.returncode == 130, (process.returncode, out, err)
    assert json.loads(out)["data"]["signal"] == 2


def tampered_link_is_not_saved():
    p, task, _ = setup()
    # Still a valid link (same JSON plus a space), so only the byte check catches it.
    for change in ("printf ' ' >> .ntv", "echo '{}' > .ntv"):
        reply, _ = run(p, "task", "--save", "tampered", "--", "sh", "-c",
                       f"echo x >> edit; {change}", code=1)
        assert reply["error"]["code"] == "RUN_NOT_SAVED", reply
        assert "ran" in json.dumps(reply["error"]).lower() or ".ntv" in reply["error"]["message"]
        assert "tampered" not in json.dumps(p.call("history")["data"])


def unavailable_work_is_refused():
    p, task, _ = setup()
    run(p, "task", "--", "true")  # baseline: runs
    p.call("work", "close", "task")
    # Markers inside the work, where a started command could create them.
    reply, _ = run(p, "task", "--", "touch", "ran-here", code=1)
    assert reply["outcome"] == "failed" and not (task / "ran-here").exists(), reply
    reply, _ = run(p, "missing", "--", "touch", "ran-here", code=1)
    assert reply["error"]["code"] in ("FAILED", "UNAVAILABLE") and not (task / "ran-here").exists(), reply


def refused_without_full_sandbox():
    p, task, _ = setup()
    marker = p.base / "ran"
    if not fault_hooks():
        # Release builds ignore the test hook: the real kernel is used.
        reply, _ = run(p, "task", "--", "true", env={**p.env, "NTV_TEST_LANDLOCK_ABI": "0"})
        assert reply["data"]["sandbox"]["abi"] >= 9
        print("  release build: test hooks ignored")
        return
    for abi in ("0", "1", "6", "8"):
        reply, _ = run(p, "task", "--", "touch", marker, code=1,
                       env={**p.env, "NTV_TEST_LANDLOCK_ABI": abi})
        assert reply["error"]["code"] == "SANDBOX_UNAVAILABLE", reply
        assert not marker.exists(), abi
    # Terminal injection enabled while a terminal is attached: refused.
    leader, follower = os.openpty()
    try:
        reply, _ = run(p, "task", "--", "touch", marker, code=1, stdin=follower,
                       env={**p.env, "NTV_TEST_LEGACY_TIOCSTI": "1"})
    finally:
        os.close(leader)
        os.close(follower)
    assert reply["error"]["code"] == "SANDBOX_UNAVAILABLE" and not marker.exists(), reply
    r = run(p, "task", "--", "true", json_mode=False, code=1,
            env={**p.env, "NTV_TEST_LANDLOCK_ABI": "0"})
    plain(r.stderr)
    assert "nothing" in r.stderr.lower(), r.stderr


def help_is_listed():
    assert ["work", "run"] in help_pages()
    top = subprocess.run([BIN, "--help"], capture_output=True, text=True).stdout
    assert "sandboxed agent runs" in top, top
    page = subprocess.run([BIN, "work", "run", "--help"], capture_output=True, text=True).stdout
    plain(page, ("work", "run", "--help"))
    info = json.loads(subprocess.run([BIN, "--json", "interface"], capture_output=True,
                                     text=True, check=True).stdout)["data"]
    assert "sandboxed-work-run" in info["features"], info["features"]


for check in (help_is_listed, escapes_fail, allowlist_is_checked, save_exit_and_output,
              interrupt_reaches_the_command_only, tampered_link_is_not_saved,
              unavailable_work_is_refused, refused_without_full_sandbox, round1_regressions,
              controlling_terminal_counts, round2_regressions, round3_regressions,
              round4_regressions, round5_regressions, round6_regressions,
              round7_regressions, round8_regressions, round9_regressions,
              round10_regressions, round11_regressions, legacy_work_cannot_run_another,
              recorded_outputs_are_protected, round12_regressions,
              other_registry_archive_is_protected, broken_records_refuse,
              round15_regressions, parent_death_keeps_the_work_locked, round17_regressions,
              round18_regressions, round19_regressions, relative_path_entries_are_honoured):
    check()
    print(f"ok {check.__name__}")
print("work run checks passed")
