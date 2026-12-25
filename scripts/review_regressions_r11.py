"""0.6.9 review round 11 regressions (part of review_regressions.py)."""
import json
from pathlib import Path
import subprocess
from qualification_support import BIN, immutable_hashes
from mcp_support import Client
from review_support import CANARY, agent_save, data, item, ntv, team
from work_run_support import run
from stat_cache_support import fault_hooks


def discard_names_the_last_save_not_an_undo():
    p, _ = team()
    p.call("capabilities", "bot", "--set", "inspect,save,undo")
    scope = p.base / "s.json"
    scope.write_text(json.dumps({"format": 1, "operations": ["inspect", "save", "undo"],
                                 "rules": [{"path": "", "effect": "allow", "read": True,
                                            "write": True},
                                           {"path": "secret", "effect": "deny", "read": True,
                                            "write": True}]}))
    work = Path(data(p, "work", "new", "w", "--with", "bot", "--name", "w", "--scope-file",
                     scope)["work"]["directory"])
    agent_save(p, work, "keep me", {"recover-me.txt": "precious\n"})
    agent_save(p, work, "later", {"notes.txt": "later\n"})
    data(p, "undo", "--yes", root=work)
    number = item(p, "w")["last_save_number"]
    done = data(p, "review", "discard", "w", "--yes")
    assert done["work"]["last_save"] == number
    data(p, "restore", f"#{number}", "--path", "recover-me.txt", "--yes")
    assert (p.root / "recover-me.txt").read_text() == "precious\n"


def replaced_name_is_refused():
    if not fault_hooks():  # debug-build test hooks; release builds skip
        return
    p, work = team()
    hashes = immutable_hashes(p.store)
    p.write("swap.log", "original\n")
    env = {**p.env, "NTV_TEST_ATTACH_SWAP": "1"}
    reply = subprocess.run([BIN, "--json", "save", "swap", "--attach", "swap.log"], cwd=p.root,
                           env=env, capture_output=True, text=True)
    assert json.loads(reply.stdout)["error"]["code"] == "STALE_STATE", reply.stdout
    assert immutable_hashes(p.store) == hashes
    lines = [{"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-11-25", "capabilities": {},
        "clientInfo": {"name": "inside", "version": "1"}}},
        {"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
            "name": "save", "arguments": {"intent": "swap", "attach": ["s.log"]}}}]
    script = "echo original > s.log; printf '%s\\n' " + " ".join(
        "'" + json.dumps(m) + "'" for m in lines) + " | ntv mcp --connect; rm -f s.log s.swapped"
    _, stderr = run(p, "task", "--mcp", "--", "sh", "-c", script, env=env)
    assert '"STALE_STATE"' in stderr, stderr
    assert immutable_hashes(p.store) == hashes


def plain_saves_need_valid_times():
    p, work = team()
    agent_save(p, work, "plain", {"notes.txt": "plain\n"})
    last = max((p.store / "operations").iterdir())
    kept = last.read_text()
    last.write_text(json.dumps({**json.loads(kept), "time": "yesterday"}))
    for args, root in ((["review"], None), (["review", "task"], None), (["status"], None),
                       (["review"], work), (["work", "show", "task"], work)):
        assert ntv(p, *args, root=root, code=None)[0]["error"]["code"] == "INTEGRITY", args
    client = Client(work, p.env)
    assert client.tool("review")["structuredContent"]["error"]["code"] == "INTEGRITY"
    assert client.close() == 0
    last.write_text(kept)


def misplaced_evidence_from_the_work_side():
    """The round-10 fixture (save evidence on an undo) seen from the work
    directory and its broker."""
    p, _ = team()
    p.call("capabilities", "bot", "--set", "inspect,save,undo")
    scope = p.base / "u.json"
    scope.write_text(json.dumps({"format": 1, "operations": ["inspect", "save", "undo"],
                                 "rules": [{"path": "notes.txt", "effect": "allow",
                                            "read": True, "write": True}]}))
    work = Path(data(p, "work", "new", "u", "--with", "bot", "--name", "u", "--scope-file",
                     scope)["work"]["directory"])
    agent_save(p, work, "one", {"notes.txt": "one\n"}, attach=["notes.txt"], check="passed")
    agent_save(p, work, "two", {"notes.txt": "two\n"})
    data(p, "undo", "--yes", root=work)
    ops = sorted((p.store / "operations").iterdir())
    saved = json.loads(next(f for f in reversed(ops) if '"attachments"' in f.read_text())
                       .read_text())
    record = json.loads(ops[-1].read_text())
    pins = p.store / "recovery" / f"evidence-pins-{record['sequence']:020}.json"
    pins.write_text(json.dumps({"format": 1, "operation": record["sequence"],
                                "objects": [saved["evidence"]["attachments"][0]["blob"]]}))
    ops[-1].write_text(json.dumps({**record, "evidence": saved["evidence"]}))
    for args in (["review"], ["review", "u"], ["history"]):
        reply = ntv(p, *args, root=work, code=None)[1]
        assert '"INTEGRITY"' in reply and CANARY not in reply, args
    calls = [{"name": n, "arguments": a} for n, a in
             (("review", {}), ("review_show", {"name": "u"}), ("history", {}))]
    lines = [{"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-11-25", "capabilities": {},
        "clientInfo": {"name": "inside", "version": "1"}}}]
    lines += [{"jsonrpc": "2.0", "id": i + 2, "method": "tools/call", "params": c}
              for i, c in enumerate(calls)]
    script = "printf '%s\\n' " + " ".join("'" + json.dumps(m) + "'" for m in lines) + \
        " | ntv mcp --connect"
    _, stderr = run(p, "u", "--mcp", "--", "sh", "-c", script)
    assert stderr.count('"INTEGRITY"') >= 3 and CANARY not in stderr, stderr


def round12_regressions():
    # Format 4 (flat lists): the synthetic format 2 relabel below would make a
    # format 5 store damaged (0.7.0 refuses folder trees outside format 5).
    p, work = team(legacy=True)
    agent_save(p, work, "plain", {"notes.txt": "plain\n"})
    # verify and history refuse a bad time on any record, evidence or not.
    last = max((p.store / "operations").iterdir())
    kept = last.read_text()
    last.write_text(json.dumps({**json.loads(kept), "time": "yesterday"}))
    for args in (["verify"], ["history"]):
        assert ntv(p, *args, code=1)[0]["error"]["code"] == "INTEGRITY", args
    last.write_text(kept)
    # The pin record must be exactly what the save wrote.
    p.write("a.log", "a\n")
    p.write("b.log", "b\n")
    data(p, "save", "two files", "--attach", "a.log", "--attach", "b.log")
    seq = json.loads(max((p.store / "operations").iterdir()).read_text())["sequence"]
    pins = p.store / "recovery" / f"evidence-pins-{seq:020}.json"
    good = json.loads(pins.read_text())
    first, second = good["objects"]
    for bad in ({**good, "format": 999}, {**good, "objects": [first]},
                {**good, "objects": [first, second, first]}, {**good, "objects": [second, first]},
                {**good, "objects": [first, second, "0" * 64]}, {**good, "operation": seq - 1},
                {**good, "hold": json.loads(max((p.store / "operations").iterdir()).read_text())
                 ["evidence"]["attachments"][0]["blob"]}):
        pins.write_text(json.dumps(bad))
        assert ntv(p, "verify", code=1)[0]["error"]["code"] == "INTEGRITY", bad
    pins.write_text(json.dumps(good))
    assert data(p, "verify")["objects"] > 0
    # A name that disappears after opening: STALE_STATE, nothing recorded.
    if fault_hooks():  # debug-build test hooks; release builds skip
        hashes = immutable_hashes(p.store)
        p.write("gone.log", "g\n")
        env = {**p.env, "NTV_TEST_ATTACH_UNLINK": "1"}
        reply = subprocess.run([BIN, "--json", "save", "gone", "--attach", "gone.log"], cwd=p.root,
                               env=env, capture_output=True, text=True)
        assert json.loads(reply.stdout)["error"]["code"] == "STALE_STATE", reply.stdout
        assert immutable_hashes(p.store) == hashes
        lines = [{"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": {"name": "inside", "version": "1"}}},
            {"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
                "name": "save", "arguments": {"intent": "gone", "attach": ["g.log"]}}}]
        script = "echo g > g.log; printf '%s\\n' " + " ".join(
            "'" + json.dumps(m) + "'" for m in lines) + " | ntv mcp --connect"
        _, stderr = run(p, "task", "--mcp", "--", "sh", "-c", script, env=env)
        assert '"STALE_STATE"' in stderr, stderr
        assert immutable_hashes(p.store) == hashes
    # Before format 3 a work directory has no review (synthetic legacy store),
    # neither its own nor another work of the same agent.
    data(p, "work", "new", "sibling job", "--with", "bot", "--name", "sibling")
    project = p.store / "project.json"
    kept = project.read_text()
    project.write_text(json.dumps({**json.loads(kept), "format": 2}))
    for args in (["review"], ["review", "task"], ["review", "sibling"],
                 ["review", "attachment", "x", "--work", "sibling"]):
        assert ntv(p, *args, root=work, code=1)[0]["error"]["code"] == "UPGRADE_REQUIRED", args
    client = Client(work, p.env)
    for tool, args in (("review", {}), ("review_show", {"name": "task"}),
                       ("review_show", {"name": "sibling"})):
        got = client.tool(tool, args)["structuredContent"]["error"]["code"]
        assert got == "UPGRADE_REQUIRED", (tool, got)
    assert client.close() == 0
    # (status and work show are not checked here: on this synthetic store
    # they fail for 0.6.8 too, before any review code runs.)
    assert [w["name"] for w in data(p, "review")["review"]] == ["sibling", "task"]  # the owner
    project.write_text(kept)


def accept_refused_while_refresh_pending():
    """Round 14: accept's preview and apply refuse work that needs a refresh,
    before any safety save."""
    p, work = team()
    agent_save(p, work, "ready", {"notes.txt": "ready\n"})
    p.call("share", "extra.txt", "--with", "bot", "--read")
    p.write("dirty.txt", "owner edit\n")  # would be safety-saved by combine
    hashes = immutable_hashes(p.store)
    preview = ntv(p, "review", "accept", "task", "--preview", code=None)[0]
    applied = ntv(p, "review", "accept", "task", "--yes", code=None)[0]
    human = ntv(p, "review", "accept", "task", "--preview", json_mode=False, code=None)
    assert preview["outcome"] == applied["outcome"] == "failed" and human.returncode != 0
    assert preview["error"]["code"] == applied["error"]["code"], (preview, applied)
    assert immutable_hashes(p.store) == hashes
    p.call("work", "refresh", "task")
    (p.root / "dirty.txt").unlink()  # accept needs no unsaved edits (round 20)
    assert data(p, "review", "accept", "task", "--yes")["changed"] >= 1


def round11_regressions():
    discard_names_the_last_save_not_an_undo()
    replaced_name_is_refused()
    plain_saves_need_valid_times()
    misplaced_evidence_from_the_work_side()
    round12_regressions()
    accept_refused_while_refresh_pending()
