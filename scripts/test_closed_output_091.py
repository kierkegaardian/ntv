#!/usr/bin/env python3
"""0.9.1: a reader that stops early (`ntv history | head`) is no failure and
no crash; a command that changed something still says it worked; a question
whose subject could not be shown is not asked; a lost result does not send
anybody to make the change again. Requires NTV_BIN. Disposable
projects only; fake data only.
"""
import os
import pty
import subprocess
from qualification_support import BIN, Project


def closed(p, *args):
    """Run with nobody left to read standard output."""
    reader, writer = os.pipe()
    os.close(reader)
    try:
        r = subprocess.run([BIN, *map(str, args)], cwd=p.root, env=p.env, stdout=writer,
                           stdin=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True, timeout=120)
    finally:
        os.close(writer)
    assert "panicked" not in r.stderr and r.returncode != 101, (args, r.stderr)
    return r.returncode, r.stderr


def reading():
    p = Project()
    p.write("big", "canary-091\n" * 50000)
    p.call("save", "big")
    for args in (["history"], ["status"], ["list"], ["diff"], ["doctor"], ["read", "big"],
                 ["search", "canary-091"], ["usage"], ["--help"], ["work", "list"]):
        assert closed(p, *args) == (0, ""), args
    # Scripts still learn that their one result was not delivered.
    assert closed(p, "--json", "status")[0] == 1
    # A real write error is still a failure.
    with open("/dev/full", "w") as full:
        r = subprocess.run([BIN, "history"], cwd=p.root, env=p.env, stdout=full,
                           stderr=subprocess.PIPE, text=True, timeout=120)
    assert r.returncode == 1 and "No space left" in r.stderr and "panicked" not in r.stderr, r


def full(p, *args, stream="stdout"):
    """Run with standard output (or error) on a full disk."""
    with open("/dev/full", "w") as sink:
        streams = {"stdout": subprocess.PIPE, "stderr": subprocess.PIPE, stream: sink}
        r = subprocess.run([BIN, *map(str, args)], cwd=p.root, env=p.env, text=True,
                           stdin=subprocess.DEVNULL, timeout=120, **streams)
    said = (r.stdout or "") + (r.stderr or "")
    assert "panicked" not in said and r.returncode != 101, (args, r)
    return r.returncode, said


def help_is_delivered_or_fails():
    p = Project()
    for args in (["--help"], ["--version"], ["--json", "--help"], ["--json", "--version"]):
        code, said = full(p, *args)
        assert code == 1 and "No space left" in said, (args, code, said)
        assert closed(p, *args)[0] == int("--json" in args), args
    assert full(p, "undo", "--no-such-flag", stream="stderr")[0] == 2
    assert full(p, "commit", stream="stderr")[0] == 2


def a_lost_result_is_not_a_failed_change():
    p = Project()
    for text in ("two\n", "three\n", "four\n"):
        p.write("app", text)
        p.call("save", text.strip())
    for json_mode, left in (([], "three\n"), (["--json"], "two\n")):
        code, said = full(p, *json_mode, "undo", "--yes")
        assert code == 1 and (p.root / "app").read_text() == left, (code, said)
        assert "the command ran" in said and "try again" not in said, said
        assert "ntv history" in said, said
        # Repeated with its request ID, it is the same undo, not another one.
        again = said.split("--request-id ")[1].split()[0]
        r = subprocess.run([BIN, *json_mode, "undo", "--yes", "--request-id", again], cwd=p.root,
                           env=p.env, capture_output=True, text=True, timeout=120)
        assert r.returncode == 0 and (p.root / "app").read_text() == left, r
    code, said = full(p, "status")
    assert code == 1 and "if this command changes something" in said, (code, said)
    # Nothing to tell a person on: the change is still not made without --yes.
    assert full(p, "undo", stream="stderr")[0] == 2
    assert (p.root / "app").read_text() == "two\n"


def three_saves():
    p = Project()
    for text in ("two\n", "three\n", "four\n"):
        p.write("app", text)
        p.call("save", text.strip())
    return p


def ntv(p, *args, code=0, **more):
    r = subprocess.run([BIN, *map(str, args)], cwd=p.root, env={**p.env, **more},
                       stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=120)
    assert r.returncode == code, (args, r)
    return r.stdout + r.stderr


def undone(p):
    app = (p.root / "app").read_text()
    return {"four\n": 0, "three\n": 1, "two\n": 2}[app]


def a_change_with_a_damaged_record_is_not_made_twice():
    """Debug builds only: the disk fails after the change was made or decided."""
    if "debug" not in ntv(Project(), "--version"):
        print("not run: a_change_with_a_damaged_record (release build has no test faults)")
        return
    # Between the change and its receipt.
    p = three_saves()
    said = ntv(p, "undo", "--yes", code=1, NTV_TEST_DISK_FULL_AT="receipt_ready")
    assert undone(p) == 1 and "the command ran" in said and "try again" not in said, said
    again = said.split("--request-id ")[1].split()[0]
    # Records that cannot be looked at are not absent.
    for folder in (p.store / "requests").iterdir():
        folder.chmod(0)
        ntv(p, "undo", "--yes", "--request-id", again, code=1)
        folder.chmod(0o700)
        assert undone(p) == 1
    ntv(p, "undo", "--yes", "--request-id", again)
    assert undone(p) == 1
    # Decided, but not yet done: it is finished, not started again.
    p = three_saves()
    said = ntv(p, "undo", "--yes", code=5, NTV_TEST_DISK_FULL_AT="journal_prepared")
    assert undone(p) == 0 and "ntv admin resume" in said and "try again" not in said, said
    ntv(p, "admin", "resume")
    assert undone(p) == 1 and "transaction.json" not in os.listdir(p.store)


def nothing_recorded_is_an_ordinary_failure():
    """A restore that changes nothing, whose record cannot be written."""
    p = three_saves()
    operations = p.store / "operations"
    operations.chmod(0o500)
    said = ntv(p, "restore", "#4", "--path", "app", "--yes", code=1)
    operations.chmod(0o700)
    assert "the command ran" not in said and "--request-id" not in said, said


def answering(p, command):
    """Run COMMAND in a shell on a terminal whose user answers `y`."""
    pid, terminal = pty.fork()
    if pid == 0:
        os.chdir(p.root)
        os.execve("/bin/sh", ["sh", "-c", command], {**p.env, "NTV": BIN})
    shown = b""
    os.write(terminal, b"y\n")
    while True:
        try:
            part = os.read(terminal, 4096)
        except OSError:
            break
        if not part:
            break
        shown += part
    os.close(terminal)
    return os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1]), shown.decode()


def a_question_shows_what_it_is_about():
    p = Project()
    p.write("app", "two\n")
    p.call("save", "two")
    p.write("app", "three\n")
    p.call("save", "three")
    # Nowhere to show it: not asked, not applied.
    for command in ('"$NTV" undo >&- 2>&-', '"$NTV" undo >../lost.txt 2>/dev/null'):
        code, said = answering(p, command)
        assert code == 1 and (p.root / "app").read_text() == "three\n", (command, code, said)
    # The question is on the terminal, so what it is about is there too.
    for command, left in (('"$NTV" undo >&-', "two\n"), ('"$NTV" redo >/dev/null', "three\n"),
                          ('"$NTV" undo >../kept.txt', "two\n"), ('"$NTV" redo', "three\n"),
                          ('"$NTV" undo 2>&1 >../kept.txt | cat', "two\n"),
                          ('"$NTV" redo 2>&1 | cat', "three\n")):
        code, said = answering(p, command)
        assert code == 0 and (p.root / "app").read_text() == left, (command, code, said)
        assert said.count("will change 1 file(s)") == 1, (command, said)
        assert said.index("will change") < said.index("[y/N]"), (command, said)
    assert "will change 1 file(s)" in (p.base / "kept.txt").read_text()
    # Shown on another terminal only: not the one the question is on.
    other, far = os.openpty()
    code, said = answering(p, f'"$NTV" undo >{os.ttyname(far)}')
    assert code == 0 and said.index("will change") < said.index("[y/N]"), (code, said)
    os.close(other)
    os.close(far)


def changing():
    p = Project()
    p.write("app", "two\n")
    assert closed(p, "save", "two") == (0, "")
    assert p.call("status")["data"]["last_save"]["intent"] == "two"
    # The change could not be shown: nothing is asked and nothing applied.
    for args in (["undo"], ["restore", "1", "--path", "app"]):
        assert closed(p, *args)[0] == 1, args
        assert (p.root / "app").read_text() == "two\n"
    assert closed(p, "undo", "--yes") == (0, "")
    assert not (p.root / "app").exists()


if __name__ == "__main__":
    reading()
    changing()
    help_is_delivered_or_fails()
    a_lost_result_is_not_a_failed_change()
    a_change_with_a_damaged_record_is_not_made_twice()
    nothing_recorded_is_an_ordinary_failure()
    a_question_shows_what_it_is_about()
    print("closed output checks passed")
