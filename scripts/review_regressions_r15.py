"""0.6.9 review round 15 regressions (part of review_regressions.py)."""
import hashlib
import json
import uuid
from pathlib import Path
from review_support import (ROLLBACK, agent_save, data, fresh_data_env, ntv, retained_version,
                            run_env, team)


def whole_store(p):
    """Every file of the store (records, state, requests, journals)."""
    digest = hashlib.sha256()
    for path in sorted(p.store.rglob("*")):
        if path.is_file() and "stat-cache" not in path.parts:
            digest.update(str(path.relative_to(p.store)).encode() + path.read_bytes())
    return digest.hexdigest()


def refused_without_writing(p, code):
    before = whole_store(p)
    for args in (["--preview"], ["--yes"]):
        reply = ntv(p, "review", "accept", "task", *args, code=None)[0]
        assert reply["outcome"] == "failed" and reply["error"]["code"] == code, (args, reply)
    assert ntv(p, "review", "accept", "task", "--preview", json_mode=False, code=None).returncode
    assert whole_store(p) == before


def accept_after_archive_needs_refresh():
    p, work = team()
    p.write("old.txt", "old\n")
    p.call("save", "old file")
    p.write("old.txt", "newer\n")
    p.call("save", "newer file")
    agent_save(p, work, "ready", {"notes.txt": "ready\n"})
    args = ["admin", "archive", "preview", "--keep-from", "current", "--path", "old.txt",
            "--output", p.base / "a.ntva"]
    plan = data(p, *args)["plan"]
    data(p, "--request-id", str(uuid.uuid4()), "admin", "archive", "run", *args[3:],
         "--plan", plan)
    refused_without_writing(p, "REFRESH_REQUIRED")
    p.call("work", "refresh", "task")
    assert data(p, "review", "accept", "task", "--yes")["changed"] >= 1


def conflicted_accept_with_unsaved_edits():
    p, work = team()
    agent_save(p, work, "agent side", {"notes.txt": "agent\n"})
    p.write("notes.txt", "owner\n")
    p.call("save", "owner side")
    ntv(p, "review", "accept", "task", "--yes", code=3)
    p.write("dirty.txt", "unsaved\n")
    refused_without_writing(p, "FAILED")  # unresolved: nothing written
    p.call("work", "resolve", "task", "notes.txt", "--choose", "work")
    refused_without_writing(p, "FAILED")  # resolved: still nothing written
    (p.root / "dirty.txt").unlink()
    data(p, "review", "accept", "task", "--yes")
    assert (p.root / "notes.txt").read_text() == "agent\n"


def labels_as_writers_record_them():
    p, work = team(legacy=True)
    p.write("l.log", "l\n")
    data(p, "save", "labelled", "--attach", "l.log")
    last = max((p.store / "operations").iterdir())
    kept = last.read_text()
    for field, value in (("client", ""), ("client", " padded "), ("client", "\nforged"),
                         ("program", "p" * 300)):
        record = json.loads(kept)
        record["evidence"][field] = value
        last.write_text(json.dumps(record))
        for args in (["verify"], ["history"]):
            assert ntv(p, *args, code=1)[0]["error"]["code"] == "INTEGRITY", (field, value, args)
    record = json.loads(kept)
    record["evidence"]["client"] = "\nforged"
    last.write_text(json.dumps(record))
    if ROLLBACK and retained_version() != "0.6.8":
        # Retained 0.6.9 checks labels itself: its backup refuses the record.
        assert ntv(p, "backup", "--output", p.base / "labels.ntvb", binary=ROLLBACK,
                   code=1)[0]["error"]["code"] == "INTEGRITY"
    elif ROLLBACK:
        bundle = p.base / "labels.ntvb"
        ntv(p, "backup", "--output", bundle, binary=ROLLBACK)
        env = fresh_data_env(p, "labels-data")
        run_env(env, "admin", "backup", "restore", bundle, "--store", p.base / "labels-store",
                cwd=p.base, binary=ROLLBACK)
        copy = p.base / "labels-copy"
        project = json.loads((p.root / ".ntv").read_text())["project_id"]
        run_env(env, "admin", "recover", project, "--to", copy, cwd=p.base, binary=ROLLBACK)
        for args in (["verify"], ["history"]):
            assert run_env(env, *args, cwd=copy, code=1)["error"]["code"] == "INTEGRITY", args
    last.write_text(kept)


def round16_regressions():
    # combine itself refuses dirty conflicted work before any write.
    p, work = team()
    agent_save(p, work, "agent side", {"notes.txt": "agent\n"})
    p.write("notes.txt", "owner\n")
    p.call("save", "owner side")
    ntv(p, "review", "accept", "task", "--yes", code=3)
    p.call("work", "resolve", "task", "notes.txt", "--choose", "work")
    p.write("dirty.txt", "unsaved\n")
    before = whole_store(p)
    rid = str(uuid.uuid4())
    assert ntv(p, "--request-id", rid, "work", "combine", "task", code=1)[0]["outcome"] == "failed"
    assert whole_store(p) == before
    # An uppercase digest is a record no writer makes.
    q, qw = team()
    agent_save(q, qw, "e", {"notes.txt": "e\n"}, attach=["notes.txt"])
    last = max(f for f in (q.store / "operations").iterdir() if '"attachments"' in f.read_text())
    kept = last.read_text()
    record = json.loads(kept)
    record["evidence"]["attachments"][0]["blob"] = record["evidence"]["attachments"][0]["blob"].upper()
    last.write_text(json.dumps(record))
    for args, root in ((["history"], None), (["review"], None), (["review"], qw), (["status"], None)):
        assert ntv(q, *args, root=root, code=None)[0]["error"]["code"] == "INTEGRITY", args
    last.write_text(kept)
    # After an archive the queue and dashboard say refresh, as accept does.
    r, rw = team()
    r.write("old.txt", "old\n")
    r.call("save", "old")
    r.write("old.txt", "new\n")
    r.call("save", "new")
    agent_save(r, rw, "ready", {"notes.txt": "ready\n"})
    args = ["admin", "archive", "preview", "--keep-from", "current", "--path", "old.txt",
            "--output", r.base / "a.ntva"]
    plan = data(r, *args)["plan"]
    data(r, "--request-id", str(uuid.uuid4()), "admin", "archive", "run", *args[3:], "--plan", plan)
    assert data(r, "review", "task")["work"]["state"] == "refresh_needed"
    assert data(r, "status")["work_waiting"][0]["status"] == "refresh_needed"
    # Evidence without file changes: worded as such, and status routes to it.
    t, tw = team()
    t.call("ignore", "only.log")
    (tw / "only.log").write_text("evidence\n")
    data(t, "save", "evidence only", "--attach", "only.log", root=tw)
    i = data(t, "review", "task")["work"]
    assert i["state"] == "no_changes" and i["saves"] == 1, i
    assert "no saved file changes" in ntv(t, "review", "task", json_mode=False).stdout
    waiting = data(t, "status")["work_waiting"][0]
    assert waiting["review_next_action"] == i["next_action"], waiting


def round15_regressions():
    accept_after_archive_needs_refresh()
    conflicted_accept_with_unsaved_edits()
    labels_as_writers_record_them()
    round16_regressions()
    real_legacy_store()


def real_legacy_store():
    """A format-1 store written by retained 0.1.0 (NTV_V0_BIN): work
    directories get no review, of their own or a sibling's; status and work
    show still work there without review data; the owner reviews."""
    import os
    import subprocess
    from qualification_support import BIN
    old = os.environ.get("NTV_V0_BIN")
    if not old:
        return
    base = Path(os.environ.get("TMPDIR", "/tmp")) / f"ntv069-legacy-{uuid.uuid4().hex[:8]}"
    root = base / "p"
    root.mkdir(parents=True)
    env = {**os.environ, "NTV_DATA_DIR": str(base / "data")}
    (root / "a.txt").write_text("a\n")

    def call(binary, *args, cwd=root, code=0):
        r = subprocess.run([binary, *map(str, args)], cwd=cwd, env=env, capture_output=True,
                           text=True, timeout=120)
        assert code is None or r.returncode == code, (args, r.stdout, r.stderr)
        return r
    call(old, "start", "--store", base / "store")
    call(old, "share", "a.txt", "--with", "bot", "--read", "--write")
    call(old, "work", "one", "--with", "bot")
    call(old, "work", "two", "--with", "bot")
    assert json.loads((base / "store" / "project.json").read_text())["format"] == 1
    views = sorted((base / "data" / "views").glob("*/*"))
    for w in views:
        (w / "a.txt").write_text("changed\n")
        call(old, "save", "w", cwd=w)
    one = next(w for w in views if w.name.startswith("one"))
    for args in (["review"], ["review", "one"], ["review", "two"]):
        reply = json.loads(call(BIN, "--json", *args, cwd=one, code=1).stdout)
        assert reply["error"]["code"] == "UPGRADE_REQUIRED", (args, reply)
    status = json.loads(call(BIN, "--json", "status", cwd=one).stdout)["data"]
    assert status["review"] is None, status
    shown = json.loads(call(BIN, "--json", "work", "show", "one", cwd=one).stdout)["data"]
    assert shown["review"] is None, shown
    owner = json.loads(call(BIN, "--json", "review").stdout)["data"]["review"]
    assert sorted(w["name"] for w in owner) == ["one", "two"], owner
