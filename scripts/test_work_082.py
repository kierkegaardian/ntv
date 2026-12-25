#!/usr/bin/env python3
"""Run the worker/owner decision regressions with NTV_BIN in disposable projects."""
import os
import re

from qualification_support import Project, request, run
from ux_support import human, on_terminal


def worker_receipt_and_diff():
    p = Project()
    p.write("private", "owner only\n")
    p.call("save", "private edit")
    work = p.work()
    status = human(p, "status")
    assert "Agent work with nothing saved yet: 1" in status and "Agent work to review" not in status
    assert "nothing saved yet" in human(p, "review")
    assert p.call("review")["data"]["review"][0]["state"] == "awaiting_save"
    assert p.call("status")["data"]["work_waiting"][0]["status"] == "awaiting_save"
    clean = human(p, "diff", cwd=work)
    p.write("private", "FAKE-NTV082-" + request(), root=work)
    assert human(p, "diff", cwd=work) == clean
    (work / "private").unlink()
    original = run(work, "diff", env=p.env)["data"]["changes"]
    p.write("edit", "proposal\n", root=work)
    diff = human(p, "diff", cwd=work)
    assert "Saved proposal compared with its starting point" in diff and "No file changes" in diff
    assert "unsaved edits" in diff and "ntv diff --unsaved" in diff and "+proposal" not in diff
    assert "+proposal" in human(p, "diff", "--unsaved", cwd=work)
    assert run(work, "diff", env=p.env)["data"]["changes"] == original == []
    code, out = on_terminal(p, "first proposal", "save", cwd=work)
    assert code == 0 and "ntv undo" not in out and "ntv history" in out, out
    number = int(re.search(r"Saved #(\d+): first proposal", out).group(1))

    def proposal_number(entries):
        return next(e["state"] for e in entries if e["intent"] == "first proposal")

    assert number == proposal_number(run(work, "history", env=p.env)["data"]["history"])
    assert number != proposal_number(p.call("history")["data"]["history"])
    assert "Agent work to review: 1" in human(p, "status")
    assert "unsaved edits" not in human(p, "diff", cwd=work)
    p.write("edit", "updated\n", root=work)
    args = ("--request-id", request(), "save", "update")
    reply = run(work, *args, env=p.env)["data"]
    assert run(work, *args, env=p.env)["data"] == reply
    assert set(reply) <= {"changed", "unchanged", "version", "work", "attachments"}
    assert set(reply.get("work", {})) <= {"name", "status", "directory"}
    assert reply["changed"] == 1


def save_without_inspect():
    p = Project()
    work = p.work(operations=["save"])
    p.write("edit", "limited proposal\n", root=work)
    out = human(p, "save", "limited", cwd=work)
    assert "Saved: limited" in out and "#" not in out and "ntv " not in out, out


def accept_with_conflicts():
    p = Project()
    for path in ("extra", "second"):
        p.write(path, "base\n")
        p.call("share", path, "--with", "bot", "--read", "--write")
    p.call("save", "two more files")
    work = p.work()
    for path in ("edit", "extra", "second"):
        p.write(path, "proposal\n", root=work)
    human(p, "save", "proposal", cwd=work)
    for path in ("edit", "second"):
        p.write(path, "owner\n")
    p.call("save", "owner edits")
    accept = ("review", "accept", "task")

    def plan():
        return p.call(*accept, "--preview")["data"]["plan"]

    assert plan() == {"changes": [], "conflicts": ["edit", "second"]}
    out = human(p, *accept, "--preview")
    assert "changes no files yet" in out and "  edit\n" in out and "  second\n" in out
    assert p.call(*accept, "--yes", code=3)["outcome"] == "conflicts"
    assert (p.root / "edit").read_text() == "owner\n" and (p.root / "extra").read_text() == "base\n"
    p.call("work", "resolve", "task", "edit", "--choose", "project")
    assert plan() == {"changes": [], "conflicts": ["second"]}
    p.call("work", "resolve", "task", "second", "--choose", "work")
    resolved = plan()
    assert not resolved["conflicts"] and {c["path"] for c in resolved["changes"]} == {"extra", "second"}
    p.call(*accept, "--yes")
    assert all((p.root / path).read_text() == "proposal\n" for path in ("extra", "second"))


if __name__ == "__main__":
    assert os.environ.get("NTV_BIN"), "set NTV_BIN to the debug build"
    for test in (worker_receipt_and_diff, save_without_inspect, accept_with_conflicts):
        test()
        print("ok", test.__name__)
