#!/usr/bin/env python3
"""0.6.5 everyday UX (NTV-003/004/005): help and output vocabulary, the status
dashboard, preview-then-ask for undo/redo/restore, and human save references.

Every human output passes through ux_support.plain(): no retired internal
terms and no request IDs. Disposable projects and fake content only.
"""
from datetime import datetime, timedelta
import json
import re
from pathlib import Path
import subprocess
from qualification_support import BIN, Project
from stat_cache_support import fault_hooks
from ux_support import help_pages, human, on_terminal, plain, project, tree
from ux_interruptions import (interrupted_access_replacement_is_finished_by_running_it_again,
                              interrupted_undo_is_finished_by_running_it_again,
                              pending_recovery_is_not_finished_by_a_question, damaged_pending_records_fail_closed,
              resume_asks_for_a_repeat_only_for_this_directory,
                              damaged_pending_records_fail_closed,
                              resume_asks_for_a_repeat_only_for_this_directory)
from ux_output import history_numbers_name_saves_only, ordinary_output


def help_pages_have_help_and_plain_words():
    pages = help_pages()
    assert ["work", "access", "issue"] in pages and ["admin", "backup", "check"] in pages
    for page in pages:
        out = subprocess.run([BIN, *page, "--help"], capture_output=True, text=True,
                             check=True).stdout
        plain(out, page)
        assert out.splitlines()[0].strip(), page  # one-line help first
    top = subprocess.run([BIN, "--help"], capture_output=True, text=True).stdout
    for name in ("Everyday:", "  save ", "  undo ", "More:", "  work ", "  admin "):
        assert name in top, name
    for hidden in ("  works ", "  archive-run ", "  sessions ", "  forget "):
        assert hidden not in top, hidden
    info = json.loads(subprocess.run([BIN, "--json", "interface"], capture_output=True,
                                     text=True, check=True).stdout)["data"]

    def visible(node):
        for child in node["commands"]:
            if not child["hidden"]:
                assert child["description"], child["name"]
                visible(child)
    visible(info["syntax"])
    names = {c["name"]: c for c in info["syntax"]["commands"]}
    assert names["works"]["hidden"] and names["session"]["hidden"]
    assert "command-tiers" in info["features"] and "save-references" in info["features"]
    for allocated in ("in-place restore", "undo", "redo", "access issue/replace"):
        assert allocated in info["request_flags"]["request_id"], allocated


def earlier_names_still_work():
    p = Project()
    p.write("edit", "x\n")
    p.call("save", "edit")
    p.work("task")
    assert p.call("works")["data"] == p.call("work", "list")["data"]
    assert p.call("work", "list")["command"] == "works"
    assert p.call("work", "show", "task")["command"] == "inspect"
    assert p.call("admin", "verify")["command"] == "verify"
    # 0.6.4 creation syntax with an intent named like a new subcommand.
    for intent in ("list", "show", "new", "share"):
        made = p.call("work", intent, "--with", "bot", "--name", f"legacy-{intent}")
        assert made["command"] == "work" and made["data"]["work"]["name"] == f"legacy-{intent}"
        assert p.call("work", "show", f"legacy-{intent}")["data"]["work"]["intent"] == intent
    assert len(p.call("work", "access", "list", "task")["data"]["sessions"]) == 1
    assert p.call("sessions", "task")["data"] == p.call("work", "session", "list", "task")["data"]


def dashboard_sections():
    p = project(("first save", "1\n"))
    out = human(p, "status")
    assert out.startswith('Last save: #2 "first save" ('), out
    assert "No unsaved changes." in out
    p.write("b.txt", "new\n")
    out = human(p, "status")
    assert "Unsaved changes: 1" in out and "added: b.txt" in out and "ntv save" in out, out
    data = p.call("status")["data"]
    assert data["last_save"]["number"] == 2 and data["last_save"]["intent"] == "first save"
    assert data["work_waiting"] == []
    p.call("save", "b")
    review = p.work("review-me")
    p.write("edit", "agent edit\n", root=review)
    human(p, "save", "agent change", cwd=review)
    left, right = (Path(p.call("work", "new", n, "--with", "bot")["data"]["work"]["directory"])
                   for n in ("left", "right"))
    p.write("edit", "left\n", root=left)
    p.write("edit", "right\n", root=right)
    human(p, "save", "left", cwd=left)
    human(p, "save", "right", cwd=right)
    p.call("work", "combine", "left")
    p.call("work", "combine", "right", code=3)
    out = human(p, "status")
    assert "Agent work to review: 1" in out and "review-me: review-me" in out, out
    assert "ntv review review-me, then ntv review accept review-me" in out, out
    assert "Waiting for your decision: 1" in out and "ntv work show right" in out, out
    waiting = {w["name"]: w["status"] for w in p.call("status")["data"]["work_waiting"]}
    assert waiting == {"review-me": "review", "right": "conflicts"}, waiting
    work_status = human(p, "status", cwd=review)
    assert "Last save: #" in work_status and "No unsaved changes." in work_status
    if fault_hooks():
        p.write("c.txt", "interrupted\n")
        failed = subprocess.run([BIN, "--json", "save", "cut short"], cwd=p.root, text=True,
                                env={**p.env, "NTV_TEST_FAILPOINT": "journal_prepared"},
                                capture_output=True)
        assert failed.returncode != 0, failed
        out = human(p, "status", code=5)
        assert "ntv admin resume" in out, out
        assert "ntv admin resume" in human(p, "doctor", code=5)
        error = p.call("status", code=5)["error"]
        assert error["code"] == "RECOVERY_PENDING" and "ntv admin resume" in error["next_action"]
        human(p, "admin", "resume")
        assert "Last save: #" in human(p, "status")


def undo_and_redo_preview_then_ask():
    p = project(("v1", "1\n"), ("v2", "2\n"))
    a = p.root / "a.txt"
    before = tree(p)
    out = human(p, "undo", "--preview")
    assert "Undo will change 1 file(s):" in out and "changed: a.txt" in out, out
    assert "ntv undo --yes" in human(p, "undo", code=2)
    code, out = on_terminal(p, "n", "undo")
    assert code == 0 and "This command changed nothing." in out, out
    assert 'Last change: #3 "v2"' in out, out  # shows what already happened
    assert tree(p) == before and a.read_text() == "2\n"
    code, out = on_terminal(p, "y", "undo")
    assert code == 0 and "Undid the change" in out and a.read_text() == "1\n", out
    code, out = on_terminal(p, "n", "undo")  # a repeated undo says one already happened
    assert "1 earlier undo(s) here can still be redone" in out, out
    assert "Redo will change 1 file(s):" in human(p, "redo", "--preview")
    human(p, "redo", "--yes")
    assert a.read_text() == "2\n"
    preview = p.call("undo", "--preview")
    assert preview["data"]["changes"] == [{"path": "a.txt", "kind": "changed"}]
    p.call("undo")  # scripts: --json never asks
    assert a.read_text() == "1\n"
    p.call("redo")
    # --verbose shows the ID before running; repeating with it never runs twice.
    out = subprocess.run([BIN, "--verbose", "undo", "--yes"], cwd=p.root, env=p.env,
                         capture_output=True, text=True, stdin=subprocess.DEVNULL)
    assert out.returncode == 0, out
    rid = re.search(r"Request ID: ([0-9a-f-]{36})", out.stderr)[1]
    assert a.read_text() == "1\n"
    replay = p.call("--request-id", rid, "undo")
    assert replay["data"]["request_id"] == rid and a.read_text() == "1\n", replay
    p.call("redo")
    p.write("a.txt", "unsaved\n")
    out = human(p, "undo", "--preview")
    assert "saved in history first" in out and "  a.txt" in out, out
    human(p, "undo", "--yes")
    assert a.read_text() == "2\n"
    human(p, "redo", "--yes")
    assert a.read_text() == "unsaved\n"


def undo_permission_without_inspect_still_asks():
    p = project(("v1", "1\n"))
    work = p.work("undo-only", operations=["save", "undo"])
    p.write("edit", "agent\n", root=work)
    human(p, "save", "agent edit", cwd=work)
    code, out = on_terminal(p, "y", "undo", cwd=work)
    assert code == 0 and "Undid the change" in out and "Last change" not in out, out
    assert (work / "edit").read_text() != "agent\n"
    code, out = on_terminal(p, "y", "redo", cwd=work)
    assert code == 0 and (work / "edit").read_text() == "agent\n", out


def restore_preview_then_ask():
    p = project(("first", "1\n"), ("second", "2\n"))
    a = p.root / "a.txt"
    before = tree(p)
    out = human(p, "restore", "#2", "--path", "a.txt", code=2)
    assert "Restore will change 1 file(s):" in out and "ntv restore '#2' --path a.txt --yes" in out
    code, out = on_terminal(p, "no", "restore", "#2", "--path", "a.txt")
    assert code == 0 and tree(p) == before, out
    code, out = on_terminal(p, "yes", "restore", "#2", "--path", "a.txt")
    assert code == 0 and a.read_text() == "1\n", out
    assert "--yes" in p.call("restore", "#3", "--path", "a.txt", code=2)["error"]["message"]
    p.call("restore", "#3", "--path", "a.txt", "--yes")
    assert a.read_text() == "2\n"
    out = human(p, "restore", "#3", "--path", "a.txt", "--yes")  # already matches
    assert "no files were changed (the request is recorded)" in out, out
    assert "--path" in human(p, "restore", "#2", code=2)
    human(p, "restore", "#2", "--to", p.base / "copy")
    assert (p.base / "copy" / "a.txt").read_text() == "1\n"


def save_references():
    p = project(("login form works", "L\n"), ("fix parser", "P\n"), ("fix login", "FL\n"))

    def at(ref, code=0):
        reply = p.call("read", "a.txt", "--at", ref, code=code)
        return reply if code else __import__("base64").b64decode(reply["data"]["bytes_base64"])
    assert at("#2") == b"L\n" and at("2") == b"L\n"
    assert at("2 saves ago") == b"L\n" and at("1 save ago") == b"P\n"
    assert at("login form works") == b"L\n" and at("LOGIN FORM") == b"L\n"
    soon = datetime.now() + timedelta(minutes=1)
    assert at(f"today {soon:%H:%M}") == b"FL\n" and at(f"{soon:%Y-%m-%d}") == b"FL\n"
    assert at("2000-01-01", code=1)["error"]["code"] == "UNKNOWN_SAVE"
    before = tree(p)
    reply = p.call("restore", "fix", "--path", "a.txt", "--yes", code=1)
    assert reply["error"]["code"] == "AMBIGUOUS_SAVE", reply
    assert [c["number"] for c in reply["data"]["candidates"]] == [4, 3]
    out = human(p, "restore", "fix", "--path", "a.txt", "--yes", code=1)
    assert "#4 |" in out and "#3 |" in out and "This command changed nothing." in out, out
    human(p, "restore", "fix", "--to", p.base / "never" / "deeper", code=1)
    assert tree(p) == before and not (p.base / "never").exists()
    for repeated_or_skipped in ("2026-11-01 01:30", "2026-03-08 02:30"):  # US clock changes
        reply = subprocess.run([BIN, "--json", "read", "a.txt", "--at", repeated_or_skipped],
                               cwd=p.root, env={**p.env, "TZ": "America/Chicago"},
                               capture_output=True, text=True)
        assert "clock change" in json.loads(reply.stdout)["error"]["message"], reply.stdout
    p.write("a.txt", "F\n")
    p.call("save", "fix")
    assert at("fix") == b"F\n"  # an exact description wins over partial matches
    diff = p.call("diff", "--from", "#2", "--to", "fix parser")["data"]["changes"]
    assert [c["path"] for c in diff] == ["a.txt"]
    p.write("edit", "shared\n")
    p.call("save", "private-intent-canary-0065")  # fake canary
    p.write("a.txt", "hidden 1\n")
    p.call("save", "hidden only 1")  # changes only a path the agent cannot see
    p.write("a.txt", "hidden 2\n")
    p.call("save", "hidden only 2")
    work = p.work("reader")

    def in_work(*args):
        reply = subprocess.run([BIN, "--json", *args], cwd=work, env=p.env,
                               capture_output=True, text=True)
        return json.loads(reply.stdout)
    reply = in_work("read", "edit", "--at", "private-intent-canary")
    assert reply["error"]["code"] == "UNKNOWN_SAVE", reply
    # Counting back uses only saves the agent can see: hidden saves are skipped.
    visible = len(in_work("history")["data"]["history"])
    one_back = in_work("read", "edit", "--at", "1 save ago")
    assert __import__("base64").b64decode(one_back["data"]["bytes_base64"]) != b"shared\n"
    assert in_work("read", "edit", "--at", f"{visible} saves ago")["error"]["code"] == "UNKNOWN_SAVE"
    assert in_work("status")["data"]["last_save"]["number"] == visible
    p.write("edit", "after the work started\n")
    p.call("save", "owner edit after work start")  # visible, but not in this work's line
    soon = datetime.now() + timedelta(minutes=1)
    later = in_work("read", "edit", "--at", f"today {soon:%H:%M}")
    assert __import__("base64").b64decode(later["data"]["bytes_base64"]) == b"shared\n", later
    # A save changing a visible and a hidden file is not listed for the agent,
    # yet changed what it sees: the newest listed save is then "1 save ago"
    # and no listed save describes the current files.
    p.write("edit", "mixed\n")
    p.write("a.txt", "hidden 3\n")
    p.call("save", "mixed visible and hidden")
    mixed = Path(p.call("work", "new", "mixed-reader", "--with", "bot")["data"]["work"]["directory"])
    work = mixed
    assert (mixed / "edit").read_text() == "mixed\n"
    assert len(in_work("history")["data"]["history"]) == visible + 1
    back = in_work("read", "edit", "--at", "1 save ago")
    assert __import__("base64").b64decode(back["data"]["bytes_base64"]) == b"after the work started\n", back
    assert in_work("status")["data"]["last_save"] is None


for check in (help_pages_have_help_and_plain_words, earlier_names_still_work,
              dashboard_sections, undo_and_redo_preview_then_ask,
              undo_permission_without_inspect_still_asks,
              interrupted_undo_is_finished_by_running_it_again,
              interrupted_access_replacement_is_finished_by_running_it_again,
              pending_recovery_is_not_finished_by_a_question, damaged_pending_records_fail_closed,
              resume_asks_for_a_repeat_only_for_this_directory,
              restore_preview_then_ask,
              save_references, history_numbers_name_saves_only, ordinary_output):
    check()
    print(f"ok {check.__name__}")
print("everyday UX checks passed")
