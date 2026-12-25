"""Format 5 permission conflicts (Codex round 15): when owner and work change
the same file's permissions differently, `conflicts` names the reason and shows
each side's mode, for the owner and for the agent's own view."""
import subprocess

from format5_support import BIN, new
from qualification_support import Project


def conflicted(owner_bits, work_bits):
    p = Project()
    (p.root / "edit").chmod(0o600)
    p.write("private.txt", "owner only\n")
    new(p, "save", "base")
    work = p.work("task")
    (work / "edit").chmod(work_bits)
    new(p, "save", "agent permissions", root=work)
    (p.root / "edit").chmod(owner_bits)
    new(p, "save", "owner permissions")
    new(p, "work", "combine", "task", code=3)
    return p, work


def sides(view):
    return {side: [(f["path"], f.get("mode")) for f in view[side]]
            for side in ("base", "project", "work")}


def mode_only_conflict_shows_modes():
    p, work = conflicted(0o640, 0o604)
    expected = {"base": [("edit", "0600")], "project": [("edit", "0640")],
                "work": [("edit", "0604")]}
    for root in (p.root, work):
        views = new(p, "conflicts", "task", root=root)["data"]["conflicts"]
        assert [(v["path"], v["reason"]) for v in views] == [("edit", "permissions")], views
        assert sides(views[0]) == expected, views
        assert "private.txt" not in str(views)
    text = subprocess.run([str(BIN), "conflicts", "task"], cwd=p.root, env=p.env,
                          capture_output=True, text=True, timeout=60).stdout
    assert "edit: permissions" in text, text
    p.call("work", "resolve", "task", "edit", "--choose", "project")
    new(p, "work", "combine", "task")
    assert (p.root / "edit").stat().st_mode & 0o777 == 0o640
    new(p, "verify")


def executable_conflict_keeps_its_reason():
    p, _ = conflicted(0o700, 0o640)
    views = new(p, "conflicts", "task")["data"]["conflicts"]
    assert [(v["path"], v["reason"]) for v in views] == [("edit", "executable")], views
    assert sides(views[0])["project"] == [("edit", "0700")], views


def same_flag_other_bits_is_a_permissions_conflict():
    """Review round 16: both sides make the file executable but differ in the
    other bits; the conflict is about permissions, not the executable flag."""
    p, _ = conflicted(0o740, 0o704)
    views = new(p, "conflicts", "task")["data"]["conflicts"]
    assert [(v["path"], v["reason"]) for v in views] == [("edit", "permissions")], views
    assert sides(views[0])["work"] == [("edit", "0704")], views


def main():
    for check in (mode_only_conflict_shows_modes, executable_conflict_keeps_its_reason,
                  same_flag_other_bits_is_a_permissions_conflict):
        check()
        print("ok", check.__name__)
