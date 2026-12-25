"""0.6.9 review-round regressions, rounds 4 and 5 (part of
review_regressions.py), with fake content only."""
import json
from pathlib import Path
import subprocess
from qualification_support import BIN, head_entries, immutable_hashes, manifest_entries
from mcp_support import Client
from review_support import (CANARY, ROLLBACK, agent_save, data, fresh_data_env, item, ntv, retained_version, run_env,
                            team)


def round4_regressions():
    p, work = team()
    hashes = immutable_hashes(p.store)
    # Names verify would refuse are refused when attaching (CLI and MCP).
    for name in ("new\nline.log", "c1\u0085.log"):
        p.write(name, "x\n")
        assert ntv(p, "save", "bad name", "--attach", name, code=1)[0]["outcome"] == "failed"
        (p.root / name).unlink()
    client = Client(p.root, p.env)
    bad = client.tool("save", {"intent": "x", "attach": ["c1\u0085.log"]})["structuredContent"]
    assert bad["error"]["code"] == "INVALID_ARGUMENTS", bad
    assert client.close() == 0
    assert immutable_hashes(p.store) == hashes and data(p, "verify")["objects"] > 0
    # Previews check the note as the decision would.
    agent_save(p, work, "draft", {"notes.txt": "draft\n"})
    for args in (["send-back", "task", "--note", " "], ["send-back", "task", "--note", "n" * 5000],
                 ["discard", "task", "--note", "n" * 5000]):
        assert ntv(p, "review", *args, "--preview", code=1)[0]["outcome"] == "failed", args[0]
    # A review record attributed to another work fails verify and reaches
    # neither work.
    other = Path(data(p, "work", "new", "second", "--with", "bot", "--name", "second")["work"]["directory"])
    agent_save(p, other, "second save", {"notes.txt": "second\n"})
    attributed = json.loads(max((p.store / "operations").iterdir()).read_text())["attribution"]
    data(p, "review", "send-back", "task", "--note", "only for task", "--yes")
    last = max((p.store / "operations").iterdir())
    original = last.read_text()
    record = json.loads(original)
    record["attribution"] = attributed
    last.write_text(json.dumps(record))
    assert ntv(p, "verify", code=1)[0]["error"]["code"] == "INTEGRITY"
    # Reads fail closed rather than show it to either work (round 8).
    assert ntv(p, "review", "second", code=1)[0]["error"]["code"] == "INTEGRITY"
    last.write_text(original)
    # The 64 MiB per-save limit, when attaching and in verify; reads re-check.
    for i in range(5):
        p.write(f"big{i}.bin", bytes([i]) * (16 << 20) if i < 4 else b"!")
    many = sum((["--attach", f"big{i}.bin"] for i in range(5)), [])
    hashes = immutable_hashes(p.store)
    p.call("ignore", "big0.bin")
    for i in range(1, 5):
        p.call("ignore", f"big{i}.bin")
    hashes = immutable_hashes(p.store)
    assert "MiB" in ntv(p, "save", "too much", *many, code=1)[0]["error"]["message"]
    assert immutable_hashes(p.store) == hashes
    data(p, "save", "one big", "--attach", "big0.bin")
    last = max((p.store / "operations").iterdir())
    original = last.read_text()
    record = json.loads(original)
    first = record["evidence"]["attachments"][0]
    record["evidence"]["attachments"] = [{**first, "name": f"big{i}.bin", "path": f"big{i}.bin"}
                                         for i in range(5)]
    assert all(a["size"] == 16 << 20 for a in record["evidence"]["attachments"])
    last.write_text(json.dumps(record))
    assert ntv(p, "verify", code=1)[0]["error"]["code"] == "INTEGRITY"
    record["evidence"]["attachments"] = [{**first, "size": 17 << 20}]
    last.write_text(json.dumps(record))
    assert ntv(p, "review", "attachment", "big0.bin", code=1)[0]["error"]["code"] == "INTEGRITY"
    last.write_text(original)
    assert data(p, "verify")["objects"] > 0


def pending_handoff_comes_first():
    """Sent back, then an interrupted access replacement: the owner's
    decision is shown first (debug builds: fault hooks)."""
    from stat_cache_support import fault_hooks
    if not fault_hooks():
        return
    p, work = team()
    agent_save(p, work, "draft", {"notes.txt": "draft\n"})
    data(p, "review", "send-back", "task", "--note", "fix", "--yes")
    (work / "notes.txt").write_text("unsaved experiment\n")
    sid = data(p, "work", "access", "list", "task")["sessions"][0]["id"]
    p.kill(p.root, ["work", "access", "replace", sid], "handoff_captured")
    waiting = {w["name"]: w for w in data(p, "status")["work_waiting"]}["task"]
    if waiting["status"] != "decision_needed":
        raise AssertionError(("no pending decision", waiting))
    assert waiting["review_state"] == "sent_back", waiting
    assert waiting["review_next_action"] == waiting["next_action"], waiting
    text = ntv(p, "status", json_mode=False).stdout
    assert "Waiting for your decision: 1" in text and "Sent back, waiting" not in text, text


def round5_regressions():
    p, work = team(legacy=True)
    # A check whose evidence is partly hidden is not shown.
    p.call("share", "logs", "--with", "bot", "--read", "--write")
    p.call("work", "refresh", "task")
    (work / "logs").mkdir()
    (work / "logs" / "hidden.log").write_text("h\n")
    (work / "public.log").write_text("p\n")
    data(p, "save", "mixed", "--attach", "public.log", "--attach", "logs/hidden.log",
         "--check", "failed", root=work)
    p.call("share", "logs", "--with", "bot", "--deny", "--read", "--write")
    p.call("work", "refresh", "task")
    agent_view = item(p, root=work)
    assert agent_view["test"]["status"] == "not_recorded", agent_view["test"]
    assert [a["name"] for a in agent_view["attachments"]] == ["public.log"]
    client = Client(work, p.env)
    shown = client.tool("review_show", {"name": "task"})["structuredContent"]["data"]["work"]
    assert shown["test"]["status"] == "not_recorded" and client.close() == 0
    assert item(p)["test"]["status"] == "failed"  # the owner sees it all
    # Sent back, then a conflict: the note stays with the agent.
    agent_save(p, work, "agent side", {"notes.txt": "agent side\n"})
    p.write("notes.txt", "owner side\n")
    p.call("save", "owner edit")
    data(p, "review", "send-back", "task", "--note", "keep going", "--yes")
    ntv(p, "review", "accept", "task", "--yes", code=3)
    assert item(p)["state"] == "conflicts" and item(p)["sent_back"] is True
    assert data(p, "status", root=work)["review"]["note"] == "keep going"
    waiting = {w["name"]: w for w in data(p, "status")["work_waiting"]}["task"]
    assert waiting["status"] == "conflicts" and waiting["review_state"] == "sent_back", waiting
    # Verify refuses review notes no writer makes, and shared work identities.
    last = max((p.store / "operations").iterdir(),
               key=lambda f: f.name if "send-back" in f.read_text() else "")
    original = last.read_text()
    record = json.loads(original)
    for note in ("  padded  ", "", "n" * 5000):
        record["evidence"]["review"]["note"] = note
        last.write_text(json.dumps(record))
        assert ntv(p, "verify", code=1)[0]["error"]["code"] == "INTEGRITY", note[:5]
    last.write_text(original)
    data(p, "work", "new", "twin", "--with", "bot", "--name", "twin")
    twin = p.store / "sessions" / "twin.json"
    saved = twin.read_text()
    record = json.loads(saved)
    shared = json.loads((p.store / "sessions" / "task.json").read_text())["id"]
    record["id"] = shared
    twin.write_text(json.dumps(record))
    # Its access record names the same identity, so only uniqueness is wrong.
    execution = p.store / "executions" / f"{record['authorization']['active_session']}.json"
    kept = execution.read_text()
    access = json.loads(kept)
    access["assignment_id"] = shared
    execution.write_text(json.dumps(access))
    for args, root in ((["verify"], None), (["review"], None), (["review", "task"], work),
                       (["review"], work), (["review", "attachment", "x"], work)):
        reply = ntv(p, *args, root=root, code=1)[0]["error"]
        assert reply["code"] == "INTEGRITY", (args, reply)
    client = Client(work, p.env)
    for tool, args in (("review_show", {"name": "task"}), ("review", {})):
        shown = client.tool(tool, args)["structuredContent"]["error"]
        assert shown["code"] == "INTEGRITY", (tool, shown)
    assert client.close() == 0
    if ROLLBACK and retained_version() != "0.6.8":
        # Retained 0.6.9 (with 0.7.0) has this check itself: its backup refuses.
        assert ntv(p, "backup", "--output", p.base / "twin.ntvb", binary=ROLLBACK,
                   code=1)[0]["error"]["code"] == "INTEGRITY"
    elif ROLLBACK:
        # Through retained 0.6.8 backup and restore: 0.6.9 still refuses.
        bundle = p.base / "twin.ntvb"
        ntv(p, "backup", "--output", bundle, binary=ROLLBACK)
        env = fresh_data_env(p, "twin-restore")
        run_env(env, "admin", "backup", "restore", bundle, "--store", p.base / "twin-store",
                cwd=p.base, binary=ROLLBACK)
        copy = p.base / "twin-copy"
        project = json.loads((p.root / ".ntv").read_text())["project_id"]
        run_env(env, "admin", "recover", project, "--to", copy, cwd=p.base, binary=ROLLBACK)
        for args in (["verify"], ["review"], ["review", "task"],
                     ["review", "attachment", "x", "--work", "task"]):
            assert run_env(env, *args, cwd=copy, code=1)["error"]["code"] == "INTEGRITY", args
    twin.write_text(saved)
    execution.write_text(kept)
    assert data(p, "verify")["objects"] > 0
    # The advertised schema refuses what the server refuses.
    from mcp_support import errors
    client = Client(p.root, p.env)
    schema = client.tools()["save"]["inputSchema"]
    assert client.close() == 0
    assert errors(schema, {"intent": "x", "attach": ["c1\u0085.log"]})
    # Attachment paths: at most 1024 characters (4096 bytes) in schema and server.
    long = "\u00e9" * 1025
    assert errors(schema, {"intent": "x", "attach": [long]})
    client = Client(p.root, p.env)
    reply = client.tool("save", {"intent": "x", "attach": [long]})["structuredContent"]
    assert reply["error"]["code"] == "INVALID_ARGUMENTS" and client.close() == 0
    # Plain MCP started in a subfolder: attach names project paths.
    (p.root / "sub").mkdir()
    p.write("root.log", "project root\n")
    p.write("sub/root.log", "subfolder\n")
    client = Client(p.root / "sub", p.env)
    saved = client.tool("save", {"intent": "from sub", "attach": ["root.log"]})
    assert saved["structuredContent"]["outcome"] == "completed" and client.close() == 0
    got = subprocess.run([BIN, "review", "attachment", "root.log"], cwd=p.root, env=p.env,
                         capture_output=True, text=True).stdout
    assert got == "project root\n", got


def round7_regressions():
    p, work = team()
    # Evidence on saves later hidden from the work's history keeps a selector.
    for text in ("first public\n", "second public\n"):
        agent_save(p, work, "mixed", {"secret2/data.txt": text, "public.log": text},
                   attach=["public.log"])
    p.call("share", "secret2", "--with", "bot", "--deny", "--read", "--write")
    p.call("work", "refresh", "task")
    listed = item(p, root=work)["attachments"]
    assert [(a["name"], a["ref"], a["entry"]) for a in listed] == [
        ("public.log", 1, None), ("public.log", 2, None)], listed
    got = [ntv(p, "review", "attachment", "public.log", "--ref", str(k), root=work,
               json_mode=False).stdout for k in (1, 2)]
    assert got == ["first public\n", "second public\n"], got
    assert ntv(p, "review", "attachment", "other.log", "--ref", "1", root=work,
               code=1)[0]["error"]["code"] == "UNAVAILABLE"
    assert ntv(p, "review", "attachment", "public.log", "--ref", "3", root=work,
               code=1)[0]["error"]["code"] == "UNAVAILABLE"
    assert ntv(p, "review", "attachment", "public.log", "--ref", "1",
               code=1)[0]["outcome"] == "failed"  # the owner names the work
    assert ntv(p, "review", "attachment", "public.log", "--ref", "2", "--work", "task",
               json_mode=False).stdout == "second public\n"
    client = Client(work, p.env)
    tools = client.tools()
    assert "root" in tools["save"]["inputSchema"]["properties"]["attach"]["description"]
    shown = client.tool("review_show", {"name": "task"})["structuredContent"]["data"]["work"]
    assert [a["ref"] for a in shown["attachments"]] == [1, 2] and client.close() == 0


def round8_regressions():
    p, work = team()
    agent_save(p, work, "evidence", {"notes.txt": "e\n", "e.log": "e\n"}, attach=["e.log"])
    blob = [e for e in head_entries(p.store) if e["path"] == "secret/key.txt"][0]["blob"]
    last = max((p.store / "operations").iterdir())
    original = last.read_text()
    # A record pointing a readable-looking path at the denied file.
    record = json.loads(original)
    forged = "notes.txt/../secret/key.txt"
    record["evidence"]["attachments"][0].update({"name": forged, "path": forged, "blob": blob,
                                                 "size": len(CANARY) + 1})
    last.write_text(json.dumps(record))
    pins = p.store / "recovery" / f"evidence-pins-{record['sequence']:020}.json"
    pin = json.loads(pins.read_text())
    pins.write_text(json.dumps({**pin, "objects": pin["objects"] + [blob]}))
    for args in (["review"], ["review", "task"], ["history"], ["status"], ["work", "show", "task"],
                 ["review", "attachment", forged, "--ref", "1"]):
        reply = ntv(p, *args, root=work, code=None)[1]
        assert CANARY not in reply and '"INTEGRITY"' in reply, (args, reply[:200])
    client = Client(work, p.env)
    for tool, args in (("review", {}), ("review_show", {"name": "task"}), ("history", {})):
        got = client.tool(tool, args)["structuredContent"]
        assert got["error"]["code"] == "INTEGRITY", (tool, got)
    assert client.close() == 0
    last.write_text(original)
    # A decision for one work carrying another's identity reaches neither.
    other = Path(data(p, "work", "new", "other", "--with", "bot", "--name", "other")
                 ["work"]["directory"])
    data(p, "review", "send-back", "task", "--note", "for task only", "--yes")
    last = max((p.store / "operations").iterdir())
    kept = last.read_text()
    record = json.loads(kept)
    record["evidence"]["review"]["assignment"] = json.loads(
        (p.store / "sessions" / "other.json").read_text())["id"]
    last.write_text(json.dumps(record))
    for root in (other, p.root):
        reply = ntv(p, "review", "other", root=root, code=None)[1]
        assert "for task only" not in reply and '"INTEGRITY"' in reply, reply[:200]
    last.write_text(kept)
    # Discard: the note is previewed and kept in the suggested retry.
    reply = ntv(p, "review", "discard", "other", "--note", "superseded by task", json_mode=False,
                code=2)
    assert "superseded by task" in reply.stdout, reply.stdout
    assert "--note='superseded by task' --yes" in reply.stderr, reply.stderr
    preview = data(p, "review", "discard", "other", "--note", "superseded by task", "--preview")
    assert preview["note"] == "superseded by task", preview


def later_regressions():
    round4_regressions()
    pending_handoff_comes_first()
    round5_regressions()
    round7_regressions()
    round8_regressions()
