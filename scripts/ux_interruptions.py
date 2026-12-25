"""0.6.5 interruption checks for test_ux_065.py (need development fault hooks):
running the same command again finishes an interrupted request, without IDs."""
import json
from pathlib import Path
import re
import subprocess
from qualification_support import BIN, Project
from stat_cache_support import fault_hooks
from ux_support import human, plain, project, tree


def interrupted_undo_is_finished_by_running_it_again():
    if not fault_hooks():
        return
    def safety(p):
        return sum(e["intent"] == "automatic safety save before undo"
                   for e in p.call("history")["data"]["history"])
    for moved_on in (False, True):
        p = project(("v1", "1\n"), ("v2", "2\n"))
        p.write("a.txt", "unsaved\n")
        cut = subprocess.run([BIN, "undo", "--yes"], cwd=p.root, capture_output=True, text=True,
                             env={**p.env, "NTV_TEST_FAILPOINT": "navigation_captured"})
        assert cut.returncode == 5, cut
        plain(cut.stdout + cut.stderr, ("undo", "interrupted"))
        assert safety(p) == 1
        if moved_on:  # the interrupted request can no longer continue
            p.write("b.txt", "later\n")
            p.call("save", "later work")
        out = human(p, "undo", "--yes")
        assert ("Finishing the interrupted undo first." in out) != moved_on, out
        assert safety(p) == 1, safety(p)  # never a second safety save
        p.call("verify")
    # "restore" matches one description now; the interrupted run's own safety
    # save ("... before restore") would make it ambiguous if resolved again.
    p = project(("restore config", "1\n"), ("second", "2\n"))
    p.write("a.txt", "unsaved\n")
    restore = ("restore", "restore", "--path", "a.txt", "--yes")
    cut = subprocess.run([BIN, *restore], cwd=p.root, capture_output=True, text=True,
                         env={**p.env, "NTV_TEST_FAILPOINT": "selected_safety_saved"})
    assert cut.returncode == 5, cut
    out = human(p, *restore)
    assert "Finishing the interrupted restore first." in out, out
    assert (p.root / "a.txt").read_text() == "1\n"
    assert sum(e["intent"] == "automatic safety save before restore"
               for e in p.call("history")["data"]["history"]) == 1
    p.call("verify")


def interrupted_access_replacement_is_finished_by_running_it_again():
    if not fault_hooks():
        return
    for phase in ("session_revoked", "handoff_captured", "handoff_destination"):
        p = Project()
        a = p.work()
        p.write("edit", "saved proposal", root=a)
        human(p, "save", "proposal", cwd=a)
        p.write("edit", "unsaved experiment", root=a)
        sid = p.call("work", "access", "list", "task")["data"]["sessions"][0]["id"]
        p.kill(p.root, ["work", "access", "replace", sid], phase)  # no --request-id
        pending = p.call("work", "show", "task")["data"]["work"]["pending_handoff"]
        if pending:  # named by work; the legacy ID form shows the name too
            for ref in ("task", pending):
                out = human(p, "work", "handoff", "inspect", ref)
                assert "Replacing the access for task" in out, out
        out = human(p, "work", "access", "replace", sid)
        assert "Finishing the interrupted access replace first." in out, (phase, out)
        sessions = p.call("work", "access", "list", "task")["data"]["sessions"]
        assert len(sessions) == 2 and sum(x["status"] == "active" for x in sessions) == 1
        ops = [json.loads(f.read_bytes()) for f in (p.store / "operations").glob("*.json")]
        assert sum(o["action"] == "session_replace" for o in ops) == 1, phase
        # In the replacement directory every listed #N is reachable from there.
        b = next(Path(x["directory"]) for x in sessions if x["status"] == "active")
        for n in re.findall(r"^#(\d+)  ", human(p, "history", cwd=b), re.M):
            reply = subprocess.run([BIN, "--json", "diff", "--from", f"#{n}", "--to", "current"],
                                   cwd=b, env=p.env, capture_output=True, text=True)
            assert reply.returncode == 0, (phase, n, reply.stdout)
        if pending:
            out = human(p, "work", "handoff", "inspect", pending)
            assert "The access replacement for task is complete." in out, out
            done = p.call("work", "handoff", "inspect", pending)["data"]
            assert done["completed"] and "nothing to do" in done["next_action"], done
        p.call("verify")
    p = Project()
    a = p.work()
    p.write("edit", "unsaved", root=a)
    sid = p.call("work", "access", "list", "task")["data"]["sessions"][0]["id"]
    p.kill(p.root, ["work", "access", "replace", sid], "session_revoked")
    pending = p.call("work", "show", "task")["data"]["work"]["pending_handoff"]
    out = human(p, "work", "handoff", "cancel", "task")
    assert "Cancelled the access replacement for task" in out, out
    out = human(p, "work", "handoff", "inspect", pending)
    assert "The access replacement for task was cancelled." in out, out
    record = next((p.store / "handoffs").rglob(f"{pending}.json"))
    record.write_text("{}")  # damaged record: integrity, not "unavailable"
    assert p.call("work", "handoff", "inspect", pending, code=1)["error"]["code"] == "INTEGRITY"


def damaged_pending_records_fail_closed():
    if not fault_hooks():
        return
    for damage in ("duplicate", "bad name", "linkage", "fingerprint", "version",
                   "uppercase", "truncated", "missing operation"):
        p = project(("v1", "1\n"), ("v2", "2\n"))
        p.write("a.txt", "unsaved\n")
        cut = subprocess.run([BIN, "undo", "--yes"], cwd=p.root, capture_output=True,
                             text=True, env={**p.env, "NTV_TEST_FAILPOINT": "navigation_captured"})
        assert cut.returncode == 5, cut
        record = next((p.store / "requests").rglob("*.pending.json"))
        if damage == "truncated":
            record.write_bytes(record.read_bytes()[:20])
        elif damage in ("linkage", "fingerprint", "version", "uppercase", "missing operation"):
            data = json.loads(record.read_text())
            if damage == "linkage":
                data["operation"]["intent"] = "altered"
            elif damage == "fingerprint":
                data["fingerprint"] = "not-a-fingerprint"
            elif damage == "uppercase":  # same digest, not the generated form
                data["fingerprint"] = data["fingerprint"].upper()
            elif damage == "missing operation":
                data["operation"]["sequence"] = 999999
            else:
                data["accepted_version"] = "v-damaged"
            record.write_text(json.dumps(data))
        else:
            name = "11111111-2222-4333-8444-555555555555" if damage == "duplicate" else "not-an-id"
            record.with_name(f"{name}.pending.json").write_bytes(record.read_bytes())
        before = tree(p)
        reply = p.call("undo", code=1)
        expected = "FAILED" if damage == "duplicate" else "INTEGRITY"  # never a guess
        assert reply["error"]["code"] == expected and tree(p) == before, (damage, reply)
        if damage != "duplicate":  # resume never promises a repeat it cannot keep
            assert p.call("admin", "resume", code=1)["error"]["code"] == "INTEGRITY"


def pending_recovery_is_not_finished_by_a_question():
    """With an earlier operation unfinished, a declined or ambiguous human
    command applies nothing of its own (discovery may finish the earlier one,
    as in 0.6.4), and a work view sees the same answer as with a settled store."""
    if not fault_hooks():
        return
    p = project(("fix one", "1\n"), ("fix two", "2\n"))
    work = p.work("reader")
    settled = human(p, "restore", "current", "--path", "edit", "--yes", cwd=work, code=1)
    p.write("b.txt", "pending\n")
    cut = subprocess.run([BIN, "--json", "save", "cut short"], cwd=p.root, text=True,
                         env={**p.env, "NTV_TEST_FAILPOINT": "journal_prepared"},
                         capture_output=True)
    assert cut.returncode != 0, cut
    pending = subprocess.run([BIN, "restore", "current", "--path", "edit", "--yes"], cwd=work,
                             env=p.env, capture_output=True, text=True)
    assert plain(pending.stdout + pending.stderr) == settled, (pending, settled)
    out = human(p, "restore", "fix", "--path", "a.txt", "--yes", code=1)
    assert "This command changed nothing." in out and (p.root / "a.txt").read_text() == "2\n"
    p.call("verify")


def resume_asks_for_a_repeat_only_for_this_directory():
    if not fault_hooks():
        return
    p = project(("v1", "1\n"))
    work = p.work("w", operations=["inspect", "save", "undo"])
    p.write("edit", "agent 1\n", root=work)
    human(p, "save", "agent", cwd=work)
    p.write("edit", "agent unsaved\n", root=work)
    cut = subprocess.run([BIN, "--json", "undo"], cwd=work, capture_output=True, text=True,
                         env={**p.env, "NTV_TEST_FAILPOINT": "navigation_captured"})
    assert cut.returncode == 5, cut
    assert p.call("admin", "resume")["data"]["requires_request_retry"] is False
    # A replacement waiting for decisions is shown by status, not as a repeat.
    sid = p.call("work", "access", "list", "w")["data"]["sessions"][0]["id"]
    p.kill(p.root, ["work", "access", "replace", sid], "journal_prepared")  # inside preparation
    resumed = p.call("admin", "resume")["data"]
    assert resumed["requires_request_retry"] is False, resumed
    assert resumed["pending_access_replacements"] == ["w"], resumed
    assert "ntv work handoff inspect w" in human(p, "admin", "resume")
    human(p, "work", "access", "replace", sid)  # continues the replacement
    assert p.call("admin", "resume")["data"]["pending_access_replacements"] == []
    p.write("a.txt", "owner unsaved\n")
    cut = subprocess.run([BIN, "--json", "undo"], cwd=p.root, capture_output=True, text=True,
                         env={**p.env, "NTV_TEST_FAILPOINT": "navigation_captured"})
    assert cut.returncode == 5, cut
    assert p.call("admin", "resume")["data"]["requires_request_retry"] is True
