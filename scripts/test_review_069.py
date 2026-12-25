#!/usr/bin/env python3
"""0.6.9 review queue and evidence attached to saves (NTV-009).

Real processes on disposable projects with fake content: `ntv save
--attach`, the queue and its labels, the three decisions (accept is combine,
send-back keeps everything, discard keeps history with a restore path), the
preview/--yes rules, policy and leakage (review_policy_checks.py), MCP
(review_mcp_checks.py) and, with NTV_ROLLBACK_BIN, retained 0.6.8 reading,
verifying, backing up and restoring 0.6.9 stores (review_compat_checks.py).
"""
import json
import os
from pathlib import Path
import subprocess
from qualification_support import BIN, immutable_hashes
from review_support import agent_save, code_of, data, item, ntv, store_kept, team
from review_policy_checks import policy_checks
from review_mcp_checks import mcp_checks
from review_compat_checks import compat_checks
from review_regressions import regressions
from ux_support import on_terminal, plain, tree


def attachments_on_saves():
    p, _ = team()
    p.write("logs/test.log", "ok 12 tests\n")
    outside = p.base / "ci-output.txt"
    outside.write_text("pipeline passed\n")
    saved = data(p, "save", "tests pass", "--attach", "logs/test.log", "--attach", outside,
                 "--check", "passed")
    assert saved["attachments"] == ["logs/test.log", "ci-output.txt"], saved
    last = data(p, "history")["history"][-1]
    assert last["attachments"] == ["logs/test.log", "ci-output.txt"], last
    text = plain(ntv(p, "history", json_mode=False).stdout)
    assert "attached: ci-output.txt" in text, text
    # Content is kept as it was at save time, independent of the file.
    outside.write_text("changed later\n")
    assert ntv(p, "review", "attachment", "ci-output.txt", json_mode=False).stdout == "pipeline passed\n"
    assert ntv(p, "review", "attachment", "logs/test.log", "--save", "tests pass",
               json_mode=False).stdout == "ok 12 tests\n"
    # Nothing changed but evidence: an unchanged save still records it.
    p.write("run2.log", "second run\n")
    p.call("ignore", "run2.log")
    again = data(p, "save", "re-run", "--attach", "run2.log")
    assert again["unchanged"] is True and again["attachments"] == ["run2.log"], again
    assert ntv(p, "review", "attachment", "run2.log", json_mode=False).stdout == "second run\n"
    # Refusals change nothing.
    before = tree(p)
    (p.root / "link.log").symlink_to(outside)
    for args in (["--attach", "link.log"], ["--attach", ".ntv"], ["--attach", "logs"],
                 ["--attach", "logs/test.log", "--attach", "./logs/test.log"],
                 ["--attach", "missing.log"], ["--attach", p.store / "project.json"]):
        assert ntv(p, "save", "refused", *args, code=1)[0]["outcome"] == "failed", args
    (p.root / "link.log").unlink()
    assert tree(p) == before
    reply = subprocess.run([BIN, "save", "x", "--check", "passed"], cwd=p.root, env=p.env,
                           capture_output=True, text=True)
    assert reply.returncode == 2 and "--attach" in reply.stderr, reply
    many = []
    for i in range(17):
        p.write(f"many/{i}.log", "x\n")
        many += ["--attach", f"many/{i}.log"]
    assert ntv(p, "save", "too many", *many, code=1)[0]["outcome"] == "failed"
    assert data(p, "verify")["objects"] > 0


def queue_and_labels():
    p, work = team()
    assert data(p, "review")["review"][0]["state"] == "awaiting_save"
    agent_save(p, work, "notes fixed", {"notes.txt": "fixed\n", "out.log": "3 passed\n"},
               attach=["out.log"], check="passed")
    i = item(p)
    assert i["state"] == "ready" and i["intent"] == "fix the notes", i
    assert i["author"] == {"name": "bot", "kind": "agent", "model": "model-x",
                           "provider": "provider-y", "executor": None, "client": None,
                           "program": None, "verified": False}, i["author"]
    assert {f["path"] for f in i["files"]} == {"notes.txt", "out.log"}, i["files"]
    assert i["test"]["status"] == "passed" and i["test"]["save"] == i["last_save_number"], i
    assert [a["name"] for a in i["attachments"]] == ["out.log"] and i["conflicts"] == []
    for args in (["review", "task"], ["status"], ["work", "show", "task"], ["history"]):
        plain(ntv(p, *args, json_mode=False).stdout, args)
        plain(ntv(p, *args, root=work, json_mode=False).stdout, args)
    text = plain(ntv(p, "review", json_mode=False).stdout)
    assert "Work to review: 1" in text and "not verified identity" in text, text
    assert "model model-x" in text and "check: passed" in text, text
    status = data(p, "status")["work_waiting"][0]
    assert status["status"] == "review" and status["review_state"] == "ready", status
    # A later save without a check keeps the last reported one; none is inferred.
    agent_save(p, work, "more", {"notes.txt": "fixed again\n"})
    assert item(p)["test"]["status"] == "passed"
    p2, work2 = team()
    agent_save(p2, work2, "no check", {"notes.txt": "x\n"}, attach=[])
    assert item(p2)["test"] == {"status": "not_recorded", "save": None}
    assert "Check: not recorded" in ntv(p2, "review", "task", json_mode=False).stdout
    # The agent sees only its own work; another work is unavailable.
    p.call("work", "new", "other job", "--with", "bot2", "--name", "other")
    mine = data(p, "review", root=work)["review"]
    assert [w["name"] for w in mine] == ["task"], mine
    assert code_of(p, "review", "other", root=work, code=1) == code_of(
        p, "review", "no-such-work", root=work, code=1)


def send_back_keeps_everything():
    p, work = team()
    agent_save(p, work, "draft", {"notes.txt": "draft\n"})
    files = {x.name: x.read_bytes() for x in work.iterdir() if x.is_file()}
    hashes = immutable_hashes(p.store)
    before = tree(p)
    # Without a terminal nothing is applied; --json needs --preview or --yes.
    assert ntv(p, "review", "send-back", "task", "--note", "add tests", json_mode=False,
               code=2).returncode == 2
    assert ntv(p, "review", "send-back", "task", "--note", "add tests", code=2)[0]["error"]["code"] == "INVALID_ARGUMENTS"
    assert data(p, "review", "send-back", "task", "--note", "add tests", "--preview")["preview"]["state"] == "ready"
    assert tree(p) == before
    assert code_of(p, "review", "send-back", "task", "--note", " ", "--yes", code=1)
    data(p, "review", "send-back", "task", "--note", "add tests for the notes", "--yes")
    store_kept(p, hashes)
    assert {x.name: x.read_bytes() for x in work.iterdir() if x.is_file()} == files
    i = item(p)
    assert i["state"] == "sent_back" and i["notes"][-1]["note"] == "add tests for the notes", i
    assert data(p, "work", "show", "task")["work"]["status"] == "active"
    # The agent sees the note: status, work show and review.
    status = data(p, "status", root=work)
    assert status["review"]["note"] == "add tests for the notes", status
    assert "Sent back by" in plain(ntv(p, "status", root=work, json_mode=False).stdout)
    assert data(p, "work", "show", "task", root=work)["review"]["state"] == "sent_back"
    assert item(p, root=work)["notes"][-1]["decision"] == "sent_back"
    assert "Sent back, waiting for the agent: 1" in ntv(p, "status", json_mode=False).stdout
    # A new save puts it back in the queue; the note stays in the record.
    agent_save(p, work, "tests added", {"notes.txt": "with tests\n"})
    assert item(p)["state"] == "ready" and len(item(p)["notes"]) == 1
    assert data(p, "status", root=work)["review"] is None
    # Agents cannot decide: refused, nothing written.
    hashes = immutable_hashes(p.store)
    for args in (["send-back", "task", "--note", "x"], ["discard", "task"], ["accept", "task"]):
        reply, _ = ntv(p, "review", *args, "--yes", root=work, code=1)
        assert reply["outcome"] == "failed", reply
    assert immutable_hashes(p.store) == hashes


def accept_is_combine():
    p, work = team()
    p.write("notes.txt", "owner side\n")
    p.call("save", "owner edit")
    agent_save(p, work, "agent edit", {"notes.txt": "agent side\n"}, attach=["notes.txt"])
    hashes = immutable_hashes(p.store)
    assert data(p, "review", "accept", "task", "--preview")["preview"]["state"] == "ready"
    request = "6f1d2c1e-6b0e-4a8f-9a59-2d6e0f9a7c11"
    reply, _ = ntv(p, "--request-id", request, "review", "accept", "task", "--yes", code=3)
    assert reply["outcome"] == "conflicts" and reply["data"]["conflicts"] == ["notes.txt"], reply
    store_kept(p, hashes)
    # Both sides are kept as a structured conflict.
    conflict = data(p, "conflicts", "task")["conflicts"][0]
    assert conflict["project"] and conflict["work"] and not conflict["resolved"], conflict
    assert item(p)["state"] == "conflicts"
    # The same request through `work combine` is the same request.
    again, _ = ntv(p, "--request-id", request, "work", "combine", "task", code=3)
    assert again["outcome"] == "conflicts", again
    p.call("work", "resolve", "task", "notes.txt", "--choose", "work")
    combined = data(p, "review", "accept", "task", "--yes")
    assert (p.root / "notes.txt").read_text() == "agent side\n", combined
    assert item(p)["state"] == "accepted" and data(p, "review")["review"] == []
    assert code_of(p, "review", "discard", "task", "--yes", code=1)


def discard_keeps_history():
    p, work = team()
    agent_save(p, work, "unwanted", {"notes.txt": "unwanted change\n"},
               attach=["notes.txt"], check="failed")
    number = item(p)["last_save_number"]
    hashes = immutable_hashes(p.store)
    shown = ntv(p, "review", "discard", "task", "--preview", json_mode=False).stdout
    plain(shown)
    done = data(p, "--request-id", "0b8a7e52-3f0e-4c55-9a51-55f0d1b7c2aa", "review", "discard",
                "task", "--note", "not needed", "--yes")
    assert done["work"] == {"name": "task", "state": "discarded", "last_save": number}, done
    again = data(p, "--request-id", "0b8a7e52-3f0e-4c55-9a51-55f0d1b7c2aa", "review", "discard",
                 "task", "--note", "not needed", "--yes")
    assert again["work"] == done["work"], again  # replayed, not repeated
    store_kept(p, hashes)
    assert (work / "notes.txt").read_text() == "unwanted change\n"  # directory kept
    i = data(p, "review", "--all")["review"][0]
    assert i["state"] == "discarded" and i["notes"][-1]["note"] == "not needed", i
    assert i["test"]["status"] == "failed" and i["attachments"], i
    # Tested restore path: the discarded save's files come back.
    data(p, "restore", f"#{number}", "--path", "notes.txt", "--yes")
    assert (p.root / "notes.txt").read_text() == "unwanted change\n"
    assert ntv(p, "review", "attachment", "notes.txt", "--work", "task",
               json_mode=False).stdout == "unwanted change\n"
    copy = p.base / "copy"
    data(p, "restore", f"#{number}", "--to", copy)
    assert (copy / "notes.txt").read_text() == "unwanted change\n"
    assert data(p, "verify")["snapshots"] > 0


def asks_on_a_terminal():
    p, work = team()
    agent_save(p, work, "draft", {"notes.txt": "draft\n"})
    before = tree(p)
    code, out = on_terminal(p, "n", "review", "discard", "task")
    assert code == 0 and "Discard this work?" in out and tree(p) == before, out
    code, out = on_terminal(p, "y", "review", "send-back", "task", "--note", "tests please")
    assert code == 0 and "Sent `task` back" in out, out
    assert item(p)["state"] == "sent_back"


def work_run_records_program():
    p, work = team()
    reply = subprocess.run([BIN, "--json", "work", "run", "task", "--save", "ran", "--", "sh",
                            "-c", "echo ran > ran.txt"], cwd=p.root, env=p.env,
                           capture_output=True, text=True, timeout=120)
    assert reply.returncode == 0, reply
    assert item(p)["author"]["program"] == "sh"
    assert item(p)["test"]["status"] == "not_recorded"  # an exit status is not a check


def help_and_interface():
    top = subprocess.run([BIN, "--help"], capture_output=True, text=True).stdout
    more = top.split("More:")[1].split("Agent work")[0]
    assert "review" in more, top
    interface = json.loads(subprocess.run([BIN, "--json", "interface"], capture_output=True,
                                          text=True).stdout)["data"]
    assert {"review-queue", "save-evidence"} <= set(interface["features"])
    for page in (["review"], ["review", "accept"], ["review", "send-back"], ["save"]):
        text = subprocess.run([BIN, *page, "--help"], capture_output=True, text=True).stdout
        plain(text, page)


for check in (help_and_interface, attachments_on_saves, queue_and_labels,
              send_back_keeps_everything, asks_on_a_terminal, accept_is_combine, discard_keeps_history,
              regressions, work_run_records_program, policy_checks, mcp_checks, compat_checks):
    check()
    print("ok", check.__name__)
from stat_cache_support import fault_hooks
if not fault_hooks():
    print("debug-hook cases (growing, replaced, vanishing attachments; late edits) skipped:"
          " not in this build (release)")
print("review 0.6.9 checks passed" + ("" if os.environ.get("NTV_ROLLBACK_BIN")
                                       else " (no NTV_ROLLBACK_BIN: 0.6.8 checks skipped)"))
