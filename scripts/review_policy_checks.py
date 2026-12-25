"""0.6.9 attachments obey policy like source (part of test_review_069.py):
a work view never sees attachments, names, notes or existence signals for
paths it may not read; backup carries attachments, Git export carries none;
a fake canary in an attachment never reaches a restricted work."""
import json
import subprocess
from qualification_support import BIN
from review_support import (CANARY, OUTSIDE_CANARY, agent_save, code_of, data, fresh_data_env,
                            item, ntv, run_env, team, texts_of_view)


def restricted_work_sees_nothing(p, work):
    every = texts_of_view(p, work)
    for leaked in (CANARY, OUTSIDE_CANARY, "secret", "key.txt", "owner-ci.log"):
        assert leaked not in every, leaked
    # Asking for a denied, an owner-only and a missing attachment: the same answer.
    answers = {code_of(p, "review", "attachment", name, root=work, code=1)
               for name in ("secret/key.txt", "owner-ci.log", "missing.txt")}
    assert answers == {"UNAVAILABLE"}, answers
    lines = {ntv(p, "review", "attachment", name, root=work, code=1)[1]
             for name in ("secret/key.txt", "owner-ci.log", "missing.txt")}
    assert len(lines) == 1, lines
    own = [a["entry"] for a in item(p, root=work)["attachments"]][0]
    for extra in (["--save", "#1"], ["--save", f"#{own}"], ["--save", "#99999"],
                  ["--work", "task"], ["--work", "task", "--save", f"#{own}"]):
        lines = {ntv(p, "review", "attachment", name, *extra, root=work, code=1)[1]
                 for name in ("secret/key.txt", "owner-ci.log", "missing.txt")}
        assert len(lines) == 1 and "UNAVAILABLE" in lines.pop(), extra


def owner_evidence_is_owner_side():
    p, work = team()
    outside = p.base / "owner-ci.log"
    outside.write_text(OUTSIDE_CANARY + "\n")
    p.write("secret/key.txt", CANARY + " v2\n")
    data(p, "save", "rotate fake key", "--attach", "secret/key.txt", "--attach", outside,
         "--check", "passed")
    data(p, "save", "evidence only", "--attach", outside)
    p.call("work", "refresh", "task")
    agent_save(p, work, "agent", {"notes.txt": "agent\n", "a.log": "ok\n"}, attach=["a.log"])
    data(p, "review", "send-back", "task", "--note", "please also update notes", "--yes")
    restricted_work_sees_nothing(p, work)
    # The agent's own evidence is visible to it; the owner sees everything.
    assert [a["name"] for a in item(p, root=work)["attachments"]] == ["a.log"]
    owner = data(p, "history")["history"]
    assert any("secret/key.txt" in e.get("attachments", []) for e in owner)
    return p, work


def evidence_follows_later_policy():
    p, work = team()
    agent_save(p, work, "logs", {"logs/run.log": "agent run\n"}, attach=["logs/run.log"])
    assert [a["name"] for a in item(p, root=work)["attachments"]] == ["logs/run.log"]
    p.call("share", "logs", "--with", "bot", "--deny", "--read", "--write")
    p.call("work", "refresh", "task")
    assert item(p, root=work)["attachments"] == []
    assert "logs/run.log" not in ntv(p, "history", root=work)[1]
    assert code_of(p, "review", "attachment", "logs/run.log", root=work, code=1) == "UNAVAILABLE"
    assert [a["name"] for a in item(p)["attachments"]] == ["logs/run.log"]  # owner


def agent_cannot_attach_denied_or_outside():
    p, work = team()
    before = data(p, "history")["history"]
    (work / "secret").mkdir(exist_ok=True)
    (work / "secret" / "mine.txt").write_text("x\n")
    denied = code_of(p, "save", "x", "--attach", "secret/mine.txt", root=work, code=1)
    (work / "secret" / "mine.txt").unlink()
    (work / "secret").rmdir()
    outside = p.base / "elsewhere.txt"
    outside.write_text("outside\n")
    assert code_of(p, "save", "x", "--attach", outside, root=work, code=1)
    assert code_of(p, "save", "x", "--attach", "../elsewhere.txt", root=work, code=1)
    (work / "link.txt").symlink_to(p.root / "secret" / "key.txt")
    assert code_of(p, "save", "x", "--attach", "link.txt", root=work, code=1)
    (work / "link.txt").unlink()
    assert data(p, "history")["history"] == before and denied == "UNAVAILABLE"


def backup_and_export_like_source():
    p, work = owner_evidence_is_owner_side()
    backup = p.base / "evidence.ntvb"
    data(p, "backup", "--output", backup)
    env = fresh_data_env(p, "restore-data")
    store = p.base / "restored-store"
    run_env(env, "admin", "backup", "restore", backup, "--store", store, cwd=p.base)
    project = json.loads((p.root / ".ntv").read_text())["project_id"]
    copy = p.base / "recovered"
    run_env(env, "admin", "recover", project, "--to", copy, cwd=p.base)
    got = subprocess.run([BIN, "review", "attachment", "secret/key.txt"], cwd=copy, env=env,
                         capture_output=True, text=True)
    assert got.stdout == CANARY + " v2\n", got  # the owner's backup carries it
    assert run_env(env, "verify", cwd=copy)["outcome"] == "completed"
    # Git export: the source tree only, never attachment-only content.
    export = p.base / "export"
    data(p, "export-git", export)
    exported = "".join(x.read_text(errors="replace") for x in export.rglob("*")
                       if x.is_file() and ".git" not in x.parts)
    assert OUTSIDE_CANARY not in exported and "owner-ci.log" not in exported
    exporter = p.work("exporter", ["inspect", "save", "export-git"])
    agent_export = p.base / "agent-export"
    data(p, "export-git", agent_export, root=exporter)
    for x in agent_export.rglob("*"):
        if x.is_file():
            body = x.read_bytes()
            assert CANARY.encode() not in body and OUTSIDE_CANARY.encode() not in body, x


def policy_checks():
    for check in (owner_evidence_is_owner_side, evidence_follows_later_policy,
                  agent_cannot_attach_denied_or_outside, backup_and_export_like_source):
        check()
