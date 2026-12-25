"""0.6.9 review round 17 regressions (part of review_regressions.py)."""
import json
import os
from pathlib import Path
import subprocess
import uuid
from qualification_support import BIN
from review_support import agent_save, data, item, ntv, team
from stat_cache_support import fault_hooks


def late_edits_are_kept():
    """An edit made after combine looked at the directory is never
    replaced: the change stops, names the file, and resume keeps it."""
    if not fault_hooks():
        return
    for path, agent_files in (("notes.txt", {"notes.txt": "agent\n"}),
                              ("added.txt", {"added.txt": "agent added\n"})):
        p, work = team()
        agent_save(p, work, "agent", agent_files)
        env = {**p.env, "NTV_TEST_COMBINE_EDIT": path}
        reply = subprocess.run([BIN, "--json", "review", "accept", "task", "--yes"], cwd=p.root,
                               env=env, capture_output=True, text=True)
        assert reply.returncode == 5, reply
        assert any(b.endswith(path) for b in json.loads(reply.stdout)["data"]["blocked_paths"])
        assert (p.root / path).read_text() == "late edit\n"
        data(p, "admin", "resume", "--keep-edits")
        assert (p.root / path).read_text() == "late edit\n"
        assert path in [c["path"] for c in data(p, "status")["changes"]]


def archive_leaves_finished_work_alone():
    p, work = team()
    agent_save(p, work, "done", {"notes.txt": "done\n"})
    data(p, "review", "accept", "task", "--yes")
    p.write("old.txt", "old\n")
    p.call("save", "old")
    p.write("old.txt", "new\n")
    p.call("save", "new")
    args = ["admin", "archive", "preview", "--keep-from", "current", "--path", "old.txt",
            "--output", p.base / "a.ntva"]
    plan = data(p, *args)["plan"]
    data(p, "--request-id", str(uuid.uuid4()), "admin", "archive", "run", *args[3:], "--plan", plan)
    shown = data(p, "work", "show", "task")["work"]
    assert shown["refresh_required"] is False and "refresh" not in shown["next_action"], shown
    assert item(p)["state"] == "accepted"


def idle_run_records_nothing_new():
    p, work = team()
    agent_save(p, work, "first", {"notes.txt": "first\n"})
    before = item(p)["saves"]
    reply = subprocess.run([BIN, "--json", "work", "run", "task", "--save", "nothing", "--", "true"],
                           cwd=p.root, env=p.env, capture_output=True, text=True, timeout=120)
    assert json.loads(reply.stdout)["data"]["saved"] is False, reply.stdout
    i = item(p)
    assert i["saves"] == before and i["author"]["program"] is None, i
    last = json.loads(max((p.store / "operations").iterdir()).read_text())
    assert "evidence" not in last, last


def decided_conflicts_route_to_accept():
    """Round 18: with every conflict decided the work is ready (or needs a
    refresh), not 'conflicts to decide'."""
    from mcp_support import Client
    p, work = team()
    agent_save(p, work, "agent side", {"notes.txt": "agent\n"})
    p.write("notes.txt", "owner\n")
    p.call("save", "owner side")
    ntv(p, "review", "accept", "task", "--yes", code=3)
    assert item(p)["state"] == "conflicts"
    p.call("work", "resolve", "task", "notes.txt", "--choose", "work")
    i = item(p)
    assert i["state"] == "ready" and "review accept" in i["next_action"], i
    waiting = data(p, "status")["work_waiting"][0]
    assert waiting["status"] == "conflicts" and waiting["review_state"] == "ready", waiting
    client = Client(p.root, p.env)
    shown = client.tool("review_show", {"name": "task"})["structuredContent"]["data"]["work"]
    assert shown["state"] == "ready" and client.close() == 0
    assert ntv(p, "review", "send-back", "task", "--note", "n", "--yes", code=1)[0]["outcome"] == "failed"
    # Archived history arrives: refresh first, and accept agrees.
    p.write("old.txt", "old\n")
    p.call("save", "old")
    p.write("old.txt", "new\n")
    p.call("save", "new")
    args = ["admin", "archive", "preview", "--keep-from", "current", "--path", "old.txt",
            "--output", p.base / "a.ntva"]
    plan = data(p, *args)["plan"]
    data(p, "--request-id", str(uuid.uuid4()), "admin", "archive", "run", *args[3:], "--plan", plan)
    assert item(p)["state"] == "refresh_needed"
    assert data(p, "status")["work_waiting"][0]["review_state"] == "refresh_needed"
    assert ntv(p, "review", "accept", "task", "--yes", code=None)[0]["error"]["code"] == "REFRESH_REQUIRED"


def round17_regressions():
    late_edits_are_kept()
    archive_leaves_finished_work_alone()
    idle_run_records_nothing_new()
    decided_conflicts_route_to_accept()
