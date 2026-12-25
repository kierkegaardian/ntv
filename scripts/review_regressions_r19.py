"""0.6.9 review round 19 regressions (part of review_regressions.py): the
accept preview shows exactly what combine applies, and writes nothing."""
from qualification_support import head_entries
from review_support import agent_save, data, item, ntv, team
from review_regressions_r15 import whole_store
from stat_cache_support import fault_hooks


def conflicted(owner_files, agent_files):
    p, work = team()
    agent_save(p, work, "agent side", agent_files)
    for path, text in owner_files.items():
        p.write(path, text)
    p.call("save", "owner side")
    ntv(p, "review", "accept", "task", "--yes", code=3)
    return p, work


def planned(p):
    before = whole_store(p)
    plan = data(p, "review", "accept", "task", "--preview")["plan"]
    assert whole_store(p) == before  # the preview stores nothing
    return {(c["path"], c["kind"]) for c in plan["changes"]}, plan["conflicts"]


def applied(p):
    """The paths the accepted combine recorded as changed."""
    import json
    last = json.loads(max((p.store / "operations").iterdir()).read_text())
    assert last["action"] == "combine", last["action"]
    return set(last["affected_paths"])


def preview_matches_accept():
    for choice, expected, content in (
            (["--choose", "work"], {("notes.txt", "changed")}, "agent\n"),
            (["--choose", "project"], set(), "owner\n"),
            (["--delete"], {("notes.txt", "removed")}, None)):
        p, _ = conflicted({"notes.txt": "owner\n"}, {"notes.txt": "agent\n"})
        p.call("work", "resolve", "task", "notes.txt", *choice)
        changes, conflicts = planned(p)
        assert changes == expected and conflicts == [], (choice, changes)
        assert "or ntv review send-back" not in item(p)["next_action"], item(p)["next_action"]
        status = data(p, "status")["work_waiting"][0]
        assert "send-back" not in status["review_next_action"], status
        data(p, "review", "accept", "task", "--yes")
        assert applied(p) == {c[0] for c in changes}, (choice, applied(p), changes)
        target = p.root / "notes.txt"
        assert (target.read_text() if target.exists() else None) == content, choice
    # A namespace conflict: the owner's file `slot` against the work's `slot/child`.
    p, _ = conflicted({"slot": "owner file\n"}, {"slot/child": "work file\n"})
    paths = [c["path"] for c in data(p, "conflicts", "task")["conflicts"]]
    for path in paths:
        p.call("work", "resolve", "task", path, "--delete")
    changes, _ = planned(p)
    data(p, "review", "accept", "task", "--yes")
    assert applied(p) == {c[0] for c in changes}, (applied(p), changes)
    assert ("slot", "removed") in changes and not (p.root / "slot").exists(), changes
    # A text merge (no conflict) is previewed without storing the merge.
    q, qw = team()
    q.write("multi.txt", "a\nb\nc\nd\ne\n")
    q.call("save", "multi")
    q.call("share", "multi.txt", "--with", "bot", "--read", "--write")
    q.call("work", "refresh", "task")
    agent_save(q, qw, "agent line", {"multi.txt": "A\nb\nc\nd\ne\n"})
    q.write("multi.txt", "a\nb\nc\nd\nE\n")
    q.call("save", "owner line")
    changes, conflicts = planned(q)
    assert changes == {("multi.txt", "changed")} and conflicts == [], (changes, conflicts)
    data(q, "review", "accept", "task", "--yes")
    assert applied(q) == {"multi.txt"}
    assert (q.root / "multi.txt").read_text() == "A\nb\nc\nd\nE\n"


def round20_regressions():
    import json
    from review_regressions_r15 import refused_without_writing
    # Unsaved owner edits: accept (preview, question, apply) refuses until
    # they are saved, so the preview is what accept does.
    p, work = team()
    p.write("notes.bin", b"\x00base")
    p.call("save", "binary")
    p.call("share", "notes.bin", "--with", "bot", "--read", "--write")
    p.call("work", "refresh", "task")
    agent_save(p, work, "agent binary", {"notes.bin": b"\x00agent"})
    p.write("notes.bin", b"\x00owner unsaved")
    refused_without_writing(p, "FAILED")
    p.call("save", "owner binary")
    changes, conflicts = planned(p)
    assert conflicts == ["notes.bin"], (changes, conflicts)
    reply = ntv(p, "review", "accept", "task", "--yes", code=3)[0]
    assert reply["data"]["conflicts"] == conflicts
    # A conflict decided with a supplied file: preview equals the result.
    resolved = p.base / "resolved.bin"
    resolved.write_bytes(b"\x00decided")
    resolved.chmod(0o755)
    p.call("work", "resolve", "task", "notes.bin", "--from-file", resolved)
    changes, conflicts = planned(p)
    assert changes == {("notes.bin", "changed")} and conflicts == [], changes
    data(p, "review", "accept", "task", "--yes")
    assert applied(p) == {"notes.bin"}
    assert (p.root / "notes.bin").read_bytes() == b"\x00decided"
    entries = head_entries(p.store)
    mode = [e for e in entries if e["path"] == "notes.bin"][0].get("executable")
    assert bool(mode) == bool((p.root / "notes.bin").stat().st_mode & 0o100), mode


def round21_regressions():
    import json
    import subprocess
    from mcp_support import Client
    from qualification_support import BIN
    # Hidden evidence leaves no trace in the review summary.
    p, work = team()
    p.call("share", "logs", "--with", "bot", "--read", "--write")
    p.call("work", "refresh", "task")
    agent_save(p, work, "visible save", {"notes.txt": "v\n"})
    data(p, "review", "send-back", "task", "--note", "add logs", "--yes")
    keys = ("saves", "last_save", "last_save_number", "author", "attachments", "test",
            "state", "sent_back", "next_action", "notes")
    before = {k: item(p, root=work)[k] for k in keys}
    data(p, "ignore", "logs")
    (work / "logs").mkdir()
    (work / "logs" / "run.log").write_text("hidden later\n")
    client = Client(work, p.env)  # states clientInfo "test 1"
    saved = client.tool("save", {"intent": "evidence only", "attach": ["logs/run.log"],
                                 "check": "passed"})["structuredContent"]
    assert saved["data"]["unchanged"] is True and client.close() == 0
    assert item(p, root=work)["saves"] == before["saves"] + 1
    p.call("share", "logs", "--with", "bot", "--deny", "--read", "--write")
    p.call("work", "refresh", "task")
    after = {k: item(p, root=work)[k] for k in keys}
    assert after == before, (before, after)
    client = Client(work, p.env)
    shown = client.tool("review_show", {"name": "task"})["structuredContent"]["data"]["work"]
    assert {k: shown[k] for k in keys} == before and client.close() == 0
    assert {k: data(p, "work", "show", "task", root=work)["review"][k] for k in keys} == before
    assert data(p, "status", root=work)["review"]["note"] == "add logs"
    # An edit between accept's last check and combine's own look: refused.
    for path in ("notes.txt", "elsewhere.txt") if fault_hooks() else ():
        q, qw = team()
        agent_save(q, qw, "agent", {"notes.txt": "agent\n"})
        snapshot = whole_store(q)
        env = {**q.env, "NTV_TEST_ACCEPT_EDIT": path}
        reply = subprocess.run([BIN, "--json", "review", "accept", "task", "--yes"], cwd=q.root,
                               env=env, capture_output=True, text=True)
        assert json.loads(reply.stdout)["outcome"] == "failed", reply.stdout
        assert whole_store(q) == snapshot, path
        assert (q.root / path).read_text() == "edited after the check\n"


def round19_regressions():
    preview_matches_accept()
    round20_regressions()
    round21_regressions()
