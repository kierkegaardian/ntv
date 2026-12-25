"""0.6.9 review-round regressions (part of test_review_069.py): each finding
of the independent review rounds, with fake content only."""
import json
from pathlib import Path
import subprocess
from qualification_support import BIN, head_entries, immutable_hashes, manifest_entries
from mcp_support import Client
from review_support import agent_save, data, item, ntv, team
from ux_support import plain
from review_regressions_later import later_regressions
from review_regressions_r9 import round9_regressions
from review_regressions_r11 import round11_regressions
from review_regressions_r15 import round15_regressions
from review_regressions_r17 import round17_regressions
from review_regressions_r19 import round19_regressions
from stat_cache_support import fault_hooks


def round1_regressions():
    p, work = team()
    # A huge sparse file is refused before it is read; nothing is recorded.
    hashes = immutable_hashes(p.store)
    with open(work / "huge.log", "wb") as f:
        f.truncate(64 << 30)
    reply, _ = ntv(p, "save", "huge", "--attach", "huge.log", root=work, code=1)
    assert "MiB" in reply["error"]["message"], reply
    (work / "huge.log").unlink()
    assert immutable_hashes(p.store) == hashes
    # Outside files: no link in any part of the path, never the store.
    outside = p.base / "outside"
    outside.mkdir()
    (outside / "store-link.json").symlink_to(p.store / "project.json")
    (p.base / "dir-link").symlink_to(outside)
    (outside / "real.txt").write_text("real\n")
    for path in (outside / "store-link.json", p.base / "dir-link" / "real.txt",
                 p.store / "project.json"):
        assert ntv(p, "save", "x", "--attach", path, code=1)[0]["outcome"] == "failed", path
    assert immutable_hashes(p.store) == hashes
    # Two unchanged saves attaching the same name: each one by its entry.
    p.call("ignore", "run.log")
    for text in ("first run\n", "second run\n"):
        p.write("run.log", text)
        data(p, "save", "rerun", "--attach", "run.log")
    entries = [e["state"] for e in data(p, "history")["history"]
               if e.get("attachments") == ["run.log"]]
    assert len(entries) == 2, entries
    got = [ntv(p, "review", "attachment", "run.log", "--save", f"#{n}", json_mode=False).stdout
           for n in entries]
    assert got == ["first run\n", "second run\n"], got
    # Labels survive closing: the executor recorded with its saves.
    w = Path(data(p, "work", "new", "labelled", "--with", "bot", "--name", "lab", "--executor",
                  "exec-z", "--provider", "prov-z")["work"]["directory"])
    agent_save(p, w, "labelled save", {"notes.txt": "lab\n"})
    data(p, "review", "discard", "lab", "--yes")
    lab = [i for i in data(p, "review", "--all")["review"] if i["name"] == "lab"][0]
    assert (lab["author"]["executor"], lab["author"]["provider"]) == ("exec-z", "prov-z"), lab
    # A review record naming one work with another's identity fails verify.
    agent_save(p, work, "agent", {"notes.txt": "agent\n"})
    data(p, "review", "send-back", "task", "--note", "n", "--yes")
    last = max((p.store / "operations").iterdir())
    record = json.loads(last.read_text())
    lab_id = json.loads((p.store / "sessions" / "lab.json").read_text())["id"]
    record["evidence"]["review"]["assignment"] = lab_id
    last.write_text(json.dumps(record))
    assert ntv(p, "verify", code=1)[0]["error"]["code"] == "INTEGRITY", "forged record verified"


def round2_regressions():
    p, work = team()
    # Work-view unchanged saves with evidence: each one by its entry.
    for text in ("one\n", "two\n"):
        (work / "notes.txt").write_text("fixed\n")
        p.write("w.log", text, root=work)
        data(p, "save", "same files", "--attach", "w.log", root=work)
    entries = [a["entry"] for a in item(p, root=work)["attachments"] if a["name"] == "w.log"]
    assert None not in entries and len(entries) == 2, entries
    got = [ntv(p, "review", "attachment", "w.log", "--save", f"#{n}", root=work,
               json_mode=False).stdout for n in entries]
    assert got == ["one\n", "two\n"], got
    # Attachment names are in the recorded result, replays included.
    p.write("r.log", "r\n")
    rid = "5d1e5c2a-0d6b-4a43-9c6a-3a2f8e1b7d10"
    first = data(p, "--request-id", rid, "save", "with id", "--attach", "r.log")
    again = data(p, "--request-id", rid, "save", "with id", "--attach", "r.log")
    assert first["attachments"] == again["attachments"] == ["r.log"], (first, again)
    # A note sent while the work needs a refresh still reaches the agent.
    p.call("share", "notes2.txt", "--with", "bot", "--read")
    assert item(p)["state"] == "refresh_needed"
    data(p, "review", "send-back", "task", "--note", "after refresh", "--yes")
    assert data(p, "status", root=work)["review"]["note"] == "after refresh"
    assert "after refresh" in ntv(p, "work", "show", "task", root=work, json_mode=False).stdout
    assert item(p)["sent_back"] is True
    # A file growing while it is read is refused; nothing recorded.
    if fault_hooks():  # debug-build test hooks; release builds skip
        hashes = immutable_hashes(p.store)
        p.write("grow.log", "small\n")
        env = {**p.env, "NTV_TEST_ATTACH_GROW": "1"}
        reply = subprocess.run([BIN, "--json", "save", "grow", "--attach", "grow.log"], cwd=p.root,
                               env=env, capture_output=True, text=True)
        assert reply.returncode != 0 and json.loads(reply.stdout)["outcome"] == "failed", reply
        assert immutable_hashes(p.store) == hashes
    # Accept applies the work's deletion; the file comes back from history.
    p2, w2 = team()
    (w2 / "notes.txt").unlink()
    data(p2, "save", "drop notes", root=w2)
    data(p2, "review", "accept", "task", "--yes")
    assert not (p2.root / "notes.txt").exists()
    data(p2, "restore", "owner files", "--path", "notes.txt", "--yes")
    assert (p2.root / "notes.txt").read_text() == "shared notes\n"
    # Forged actor or action on a review record fails verify.
    for field, value in (("actor", "bot"), ("action", "save")):
        q, qw = team()
        agent_save(q, qw, "a", {"notes.txt": "a\n"})
        data(q, "review", "send-back", "task", "--note", "n", "--yes")
        last = max((q.store / "operations").iterdir())
        record = json.loads(last.read_text())
        record[field] = value
        last.write_text(json.dumps(record))
        assert ntv(q, "verify", code=1)[0]["error"]["code"] == "INTEGRITY", field


def round3_regressions():
    p, work = team()
    # Evidence the work may no longer see leaves no trace in its history.
    data(p, "ignore", "logs")
    count = len(data(p, "history", root=work)["history"])
    (work / "logs").mkdir()
    (work / "logs" / "run.log").write_text("hidden later\n")
    data(p, "save", "logs only", "--attach", "logs/run.log", root=work)
    assert len(data(p, "history", root=work)["history"]) == count + 1
    p.call("share", "logs", "--with", "bot", "--deny", "--read", "--write")
    p.call("work", "refresh", "task")
    hist = ntv(p, "history", root=work)[1]
    assert len(json.loads(hist)["data"]["history"]) == count and "logs only" not in hist, hist
    # Undo after a send-back does not answer it; a save does.
    q, qw = team()
    q.call("capabilities", "bot", "--set", "inspect,save,undo")
    scope = q.base / "undo-scope.json"
    scope.write_text(json.dumps({"format": 1, "operations": ["inspect", "save", "undo"],
                                 "rules": [{"path": "notes.txt", "effect": "allow",
                                            "read": True, "write": True}]}))
    qw = Path(data(q, "work", "new", "undoable", "--with", "bot", "--name", "u",
                   "--scope-file", scope)["work"]["directory"])
    agent_save(q, qw, "one", {"notes.txt": "one\n"})
    agent_save(q, qw, "two", {"notes.txt": "two\n"})
    data(q, "review", "send-back", "u", "--note", "redo it", "--yes")
    data(q, "undo", "--yes", root=qw)
    assert item(q, "u")["sent_back"] is True
    agent_save(q, qw, "three", {"notes.txt": "three\n"})
    assert item(q, "u")["sent_back"] is False
    # Owner status keeps a sent-back work that also needs a refresh.
    data(q, "review", "send-back", "u", "--note", "again", "--yes")
    q.call("share", "other.txt", "--with", "bot", "--read")
    waiting = {w["name"]: w for w in data(q, "status")["work_waiting"]}
    assert waiting["u"]["status"] == "refresh_needed" and waiting["u"]["review_state"] == "sent_back"
    assert "Sent back, waiting for the agent" in ntv(q, "status", json_mode=False).stdout
    # The human accept preview names every change, deletions included.
    r, rw = team()
    (rw / "notes.txt").unlink()
    data(r, "save", "drop notes", root=rw)
    shown = plain(ntv(r, "review", "accept", "task", "--preview", json_mode=False).stdout)
    assert "removed: notes.txt" in shown, shown
    # Evidence-only replay keeps the attachment names (CLI and MCP).
    p.write("again.log", "again\n")
    p.call("ignore", "again.log")
    rid = "8c0f3a4e-77d1-4b8e-9a1e-0d5c2b6a9e33"
    first = data(p, "--request-id", rid, "save", "evidence only", "--attach", "again.log")
    again = data(p, "--request-id", rid, "save", "evidence only", "--attach", "again.log")
    assert first["unchanged"] is True and first["attachments"] == again["attachments"] == ["again.log"]
    client = Client(p.root, p.env)
    args = {"intent": "mcp evidence", "attach": ["again.log"],
            "request_id": "1f7c2b9d-3e4a-4c5b-8d6e-7f8091a2b3c4"}
    one = client.tool("save", args)["structuredContent"]["data"]
    two = client.tool("save", args)["structuredContent"]["data"]
    assert one["attachments"] == two["attachments"] == ["again.log"], (one, two)
    assert client.close() == 0
    # Verify enforces the size limits and a check needs evidence.
    s, sw = team()
    s.write("big.bin", b"x" * (17 << 20))
    data(s, "save", "big source")
    s.write("a.log", "a\n")
    data(s, "save", "small evidence", "--attach", "a.log", "--check", "passed")
    ops = sorted((s.store / "operations").iterdir())
    big = [m for m in json.loads(Path(ops[-2]).read_text())["affected_paths"]]
    assert big == ["big.bin"], big
    manifest = manifest_entries(s.store, json.loads((s.store / "snapshots" / (json.loads(
        ops[-2].read_text())["resulting_state"] + ".json")).read_text())["manifest"])
    blob = [e for e in manifest if e["path"] == "big.bin"][0]["blob"]
    original = ops[-1].read_text()
    for change in ("oversized", "check_only"):
        record = json.loads(original)
        if change == "oversized":
            record["evidence"]["attachments"][0].update({"blob": blob, "size": 17 << 20})
            pins = s.store / "recovery" / f"evidence-pins-{record['sequence']:020}.json"
            kept_pins = pins.read_text()
            pins.write_text(json.dumps({**json.loads(kept_pins), "objects": [blob]}))
        else:
            record["evidence"]["attachments"] = []
        ops[-1].write_text(json.dumps(record))
        assert ntv(s, "verify", code=1)[0]["error"]["code"] == "INTEGRITY", change
        ops[-1].write_text(original)
        if change == "oversized":
            pins.write_text(kept_pins)
    assert data(s, "verify")["objects"] > 0


def regressions():
    round1_regressions()
    round2_regressions()
    round3_regressions()
    later_regressions()
    round9_regressions()
    round11_regressions()
    round15_regressions()
    round17_regressions()
    round19_regressions()
