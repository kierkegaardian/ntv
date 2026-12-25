"""0.6.9 review round 9 regressions (part of review_regressions.py): forged
evidence through retained 0.6.8 backup/restore and the per-run broker,
untied names, and lossless retry suggestions. Fake content only."""
import json
import subprocess
from qualification_support import BIN, head_entries
from review_support import (CANARY, ROLLBACK, agent_save, data, fresh_data_env, ntv, retained_version, run_env,
                            team)
from work_run_support import run


def forge_traversal(p):
    """Point the work's last evidence at the denied canary object; returns
    a function that puts the original record back."""
    entries = head_entries(p.store)
    blob = [e for e in entries if e["path"] == "secret/key.txt"][0]["blob"]
    last = max(f for f in (p.store / "operations").iterdir() if '"attachments"' in f.read_text())
    original = last.read_text()
    record = json.loads(original)
    forged = "notes.txt/../secret/key.txt"
    record["evidence"]["attachments"][0].update({"name": forged, "path": forged, "blob": blob,
                                                 "size": len(CANARY) + 1})
    last.write_text(json.dumps(record))
    pins = p.store / "recovery" / f"evidence-pins-{record['sequence']:020}.json"
    pin = json.loads(pins.read_text())
    pins.write_text(json.dumps({**pin, "objects": pin["objects"] + [blob]}))
    return lambda: last.write_text(original)


def through_068(p, name):
    """0.6.8 backs up and restores the store; returns (env, owner copy).
    A retained 0.6.9 (the rollback for 0.7.0) checks these records itself:
    its backup refuses the forged store, and there is nothing to restore."""
    bundle = p.base / f"{name}.ntvb"
    if retained_version() != "0.6.8":
        reply = ntv(p, "backup", "--output", bundle, binary=ROLLBACK, code=1)[0]
        assert reply["error"]["code"] == "INTEGRITY", reply
        return None
    ntv(p, "backup", "--output", bundle, binary=ROLLBACK)
    env = fresh_data_env(p, f"{name}-data")
    run_env(env, "admin", "backup", "restore", bundle, "--store", p.base / f"{name}-store",
            cwd=p.base, binary=ROLLBACK)
    copy = p.base / f"{name}-copy"
    project = json.loads((p.root / ".ntv").read_text())["project_id"]
    run_env(env, "admin", "recover", project, "--to", copy, cwd=p.base, binary=ROLLBACK)
    return env, copy


def fails_closed(env, copy, *commands):
    for args in commands:
        result = subprocess.run([BIN, "--json", *args],
                                cwd=copy, env=env, capture_output=True, text=True, timeout=120)
        assert CANARY not in result.stdout + result.stderr, args
        assert json.loads(result.stdout)["error"]["code"] == "INTEGRITY", (args, result.stdout)


def forged_records_after_068_restore_and_in_the_broker():
    p, work = team(legacy=True)
    agent_save(p, work, "evidence", {"notes.txt": "e\n", "e.log": "e\n"}, attach=["e.log"])
    restore = forge_traversal(p)
    # The per-run broker: its review tools fail closed, nothing leaks.
    calls = [{"name": "review_show", "arguments": {"name": "task"}},
             {"name": "review", "arguments": {}}, {"name": "history", "arguments": {}}]
    lines = [{"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-11-25", "capabilities": {},
        "clientInfo": {"name": "inside", "version": "1"}}}]
    lines += [{"jsonrpc": "2.0", "id": i + 2, "method": "tools/call", "params": c}
              for i, c in enumerate(calls)]
    script = "printf '%s\\n' " + " ".join("'" + json.dumps(m) + "'" for m in lines) + \
        " | ntv mcp --connect"
    _, stderr = run(p, "task", "--mcp", "--", "sh", "-c", script)
    assert CANARY not in stderr and stderr.count('"INTEGRITY"') >= 3, stderr
    if ROLLBACK:
        got = through_068(p, "traversal")
        got and fails_closed(*got, ["history"], ["review"], ["review", "task"], ["status"],
                     ["review", "attachment", "notes.txt/../secret/key.txt", "--work", "task",
                      "--ref", "1"], ["verify"])
    restore()
    # A decision naming one work with another's identity, through 0.6.8.
    data(p, "work", "new", "other", "--with", "bot", "--name", "other")
    data(p, "review", "send-back", "task", "--note", "for task only", "--yes")
    last = max((p.store / "operations").iterdir())
    record = json.loads(last.read_text())
    record["evidence"]["review"]["assignment"] = json.loads(
        (p.store / "sessions" / "other.json").read_text())["id"]
    last.write_text(json.dumps(record))
    if ROLLBACK:
        got = through_068(p, "identity")
        got and fails_closed(*got, ["review"], ["review", "other"], ["status"], ["history"])


def untied_names_are_file_names():
    p, _ = team()
    outside = p.base / "plain.log"
    outside.write_text("plain\n")
    data(p, "save", "untied", "--attach", outside)
    last = max((p.store / "operations").iterdir())
    record = json.loads(last.read_text())
    record["evidence"]["attachments"][0]["name"] = "fake/sub.log"
    last.write_text(json.dumps(record))
    for args in (["verify"], ["history"], ["review", "attachment", "fake/sub.log"]):
        assert ntv(p, *args, code=1)[0]["error"]["code"] == "INTEGRITY", args


def printed_retry_runs_as_shown():
    """Round 22: the printed retry, run whole through bash, applies the
    decision with the exact note (one beginning with '#' included)."""
    p, work = team()
    agent_save(p, work, "draft", {"notes.txt": "draft\n"})
    for note in ("#fix-tests: it's C:\\tmp", "-x starts with a dash"):
        reply = ntv(p, "review", "send-back", "task", f"--note={note}", json_mode=False, code=2)
        retry = reply.stderr.split("without being asked: ", 1)[1].strip()
        assert retry.startswith("ntv review send-back task --note="), retry
        done = subprocess.run(["bash", "-c", retry.replace("ntv", f"'{BIN}'", 1)], cwd=p.root,
                              env=p.env, capture_output=True, text=True)
        assert done.returncode == 0, (retry, done.stderr)
        notes = data(p, "review", "task")["work"]["notes"]
        assert notes[-1]["note"] == note, notes
    # The discard retry too (a note beginning with '-' and holding '#').
    data(p, "work", "new", "drop me", "--with", "bot", "--name", "drop")
    note = "-not needed #dup"
    reply = ntv(p, "review", "discard", "drop", f"--note={note}", json_mode=False, code=2)
    retry = reply.stderr.split("without being asked: ", 1)[1].strip()
    assert retry.startswith("ntv review discard drop --note="), retry
    done = subprocess.run(["bash", "-c", retry.replace("ntv", f"'{BIN}'", 1)], cwd=p.root,
                          env=p.env, capture_output=True, text=True)
    assert done.returncode == 0, (retry, done.stderr)
    dropped = [w for w in data(p, "review", "--all")["review"] if w["name"] == "drop"][0]
    assert dropped["state"] == "discarded" and dropped["notes"][-1]["note"] == note, dropped


def retry_suggestions_keep_the_note():
    p, work = team()
    agent_save(p, work, "draft", {"notes.txt": "draft\n"})
    for note in ("use C:\\tmp, it's fine", "two\nlines \"quoted\""):
        for action in (["discard", "task"], ["send-back", "task"]):
            reply = ntv(p, "review", *action, "--note", note, json_mode=False, code=2)
            retry = reply.stderr.split("without being asked: ", 1)[1].strip()
            quoted = retry.split(" --note=", 1)[1].rsplit(" --yes", 1)[0]
            echoed = subprocess.run(["bash", "-c", f"printf %s {quoted}"], capture_output=True,
                                    text=True).stdout
            assert echoed == note, (note, retry, echoed)
            assert "\n" not in retry, retry


def round9_regressions():
    forged_records_after_068_restore_and_in_the_broker()
    untied_names_are_file_names()
    retry_suggestions_keep_the_note()
    printed_retry_runs_as_shown()
    evidence_only_where_writers_put_it()
    untied_names_after_068()
    interface_lists_read_only_review_forms()


def evidence_only_where_writers_put_it():
    """Round 10: evidence on a non-save record, an empty member, a decision
    with attachments, a bad time: all fail closed, also after 0.6.8."""
    p, _ = team(legacy=True)
    p.call("capabilities", "bot", "--set", "inspect,save,undo")
    scope = p.base / "undo-scope.json"
    scope.write_text(json.dumps({"format": 1, "operations": ["inspect", "save", "undo"],
                                 "rules": [{"path": "notes.txt", "effect": "allow",
                                            "read": True, "write": True}]}))
    from pathlib import Path
    work = Path(data(p, "work", "new", "undoable", "--with", "bot", "--name", "u",
                     "--scope-file", scope)["work"]["directory"])
    agent_save(p, work, "one", {"notes.txt": "one\n"}, attach=["notes.txt"], check="passed")
    agent_save(p, work, "two", {"notes.txt": "two\n"})
    data(p, "undo", "--yes", root=work)
    ops = sorted((p.store / "operations").iterdir())
    saved = json.loads(next(f for f in reversed(ops) if '"attachments"' in f.read_text())
                       .read_text())
    undo = ops[-1]
    original = undo.read_text()
    record = json.loads(original)
    assert record["action"] == "undo_work", record["action"]
    pins = p.store / "recovery" / f"evidence-pins-{record['sequence']:020}.json"
    pins.write_text(json.dumps({"format": 1, "operation": record["sequence"],
                                "objects": [saved["evidence"]["attachments"][0]["blob"]]}))
    record["evidence"] = saved["evidence"]
    undo.write_text(json.dumps(record))
    for args in (["verify"], ["review"], ["review", "u"], ["history"]):
        assert ntv(p, *args, code=1)[0]["error"]["code"] == "INTEGRITY", args
    if ROLLBACK:
        got = through_068(p, "on-undo")
        got and fails_closed(*got, ["verify"], ["review"], ["review", "u"], ["history"])
    for change in ({}, {"review": {"work": "u", "assignment": record["attribution"]["assignment_id"],
                                   "decision": "send_back", "note": "x"}, **saved["evidence"]}):
        undo.write_text(json.dumps({**json.loads(original), "evidence": change}))
        assert ntv(p, "verify", code=1)[0]["error"]["code"] == "INTEGRITY", change
    undo.write_text(original)
    pins.unlink()
    last_save = next(f for f in reversed(ops) if '"attachments"' in f.read_text())
    kept = last_save.read_text()
    last_save.write_text(json.dumps({**json.loads(kept), "time": "yesterday"}))
    assert ntv(p, "review", "u", code=1)[0]["error"]["code"] == "INTEGRITY"
    last_save.write_text(kept)
    assert data(p, "verify")["objects"] > 0


def untied_names_after_068():
    if not ROLLBACK:
        return
    p, _ = team(legacy=True)
    outside = p.base / "plain.log"
    outside.write_text("plain\n")
    data(p, "save", "untied", "--attach", outside)
    last = max((p.store / "operations").iterdir())
    record = json.loads(last.read_text())
    record["evidence"]["attachments"][0]["name"] = "fake/sub.log"
    last.write_text(json.dumps(record))
    got = through_068(p, "untied")
    got and fails_closed(*got, ["verify"], ["history"], ["review", "--all"],
                 ["review", "attachment", "fake/sub.log"])


def interface_lists_read_only_review_forms():
    p, work = team()
    agent_save(p, work, "draft", {"notes.txt": "d\n", "a.log": "a\n"}, attach=["a.log"])
    info = json.loads(subprocess.run([BIN, "--json", "interface"], capture_output=True,
                                     text=True).stdout)["data"]
    listed = info["request_flags"]["read_only_exclusions"]
    for form, args in (("review", ["review"]), ("review NAME", ["review", "task"]),
                       ("review show", ["review", "show", "task"]),
                       ("review attachment", ["review", "attachment", "a.log", "--work", "task"]),
                       ("review accept --preview", ["review", "accept", "task", "--preview"]),
                       ("review send-back --preview",
                        ["review", "send-back", "task", "--note", "n", "--preview"]),
                       ("review discard --preview", ["review", "discard", "task", "--preview"])):
        assert form in listed, form
        reply = ntv(p, "--request-id", "3f2a1b4c-5d6e-4f70-8a9b-0c1d2e3f4a5b", *args, code=2)[0]
        assert reply["error"]["code"] == "INVALID_ARGUMENTS", (form, reply)
