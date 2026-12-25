"""0.6.9 stores with evidence and review decisions stay readable by retained
0.6.8 (NTV_ROLLBACK_BIN; part of test_review_069.py): it reads, verifies,
navigates, saves, backs up and restores them; nothing it does loses the
evidence, and 0.6.9 finds every attachment again afterwards."""
import json
from pathlib import Path
import subprocess
import uuid
from qualification_support import BIN, immutable_hashes
from review_support import (CANARY, ROLLBACK, agent_save, data, fresh_data_env, item, ntv,
                            run_env, team)


def store_with_everything():
    p, work = team(legacy=True)
    outside = p.base / "owner.log"
    outside.write_text("owner evidence\n")
    data(p, "save", "owner evidence", "--attach", outside, "--attach", "secret/key.txt",
         "--check", "passed")
    agent_save(p, work, "agent", {"notes.txt": "agent\n", "a.log": "a\n"}, attach=["a.log"],
               check="failed")
    data(p, "review", "send-back", "task", "--note", "again", "--yes")
    agent_save(p, work, "agent again", {"notes.txt": "agent 2\n"})
    data(p, "review", "accept", "task", "--yes")
    data(p, "work", "new", "drop me", "--with", "bot", "--name", "drop")
    data(p, "review", "discard", "drop", "--note", "unused", "--yes")
    still = Path(data(p, "work", "new", "still open", "--with", "bot", "--name", "open")
                 ["work"]["directory"])
    agent_save(p, still, "open work", {"notes.txt": "open\n", "b.log": "b\n"}, attach=["b.log"])
    data(p, "review", "send-back", "open", "--note", "more", "--yes")
    return p, still


def old(p, *args, root=None, code=0):
    return ntv(p, *args, root=root, code=code, binary=ROLLBACK)[0]


def attachments_found(p, root=None, env=None):
    """0.6.9 still reads every attachment it wrote."""
    run = (lambda *a: subprocess.run([BIN, *a], cwd=root or p.root, env=env or p.env,
                                     capture_output=True, text=True).stdout)
    assert run("review", "attachment", "owner.log") == "owner evidence\n"
    assert run("review", "attachment", "secret/key.txt") == CANARY + "\n"
    assert run("review", "attachment", "a.log", "--work", "task") == "a\n"


def retained_068_reads_and_keeps():
    p, work = store_with_everything()
    status_json_is_unchanged(p)
    hashes = immutable_hashes(p.store)
    version = json.loads(subprocess.run([ROLLBACK, "--json", "interface"], capture_output=True,
                                        text=True).stdout)["data"]["release_version"]
    # 0.6.9 with 0.6.8; 0.7.0 with 0.6.9 on a format 4 store (team(legacy=True)).
    assert version in ("0.6.8", "0.6.9"), version
    for args in (["verify"], ["status"], ["history"], ["work", "list"], ["work", "show", "task"],
                 ["work", "show", "drop"], ["work", "show", "open"], ["doctor"], ["diff"], ["read", "notes.txt"],
                 ["undo", "--preview"]):
        assert old(p, *args)["outcome"] == "completed", args
    assert old(p, "status", root=work)["outcome"] == "completed"
    assert old(p, "history", root=work)["outcome"] == "completed"
    assert old(p, "work", "show", "open", root=work)["outcome"] == "completed"
    # 0.6.8 writes: a save, undo and redo on top of 0.6.9 records.
    p.write("notes.txt", "from 0.6.8\n")
    old(p, "save", "0.6.8 save")
    old(p, "undo", "--yes")
    old(p, "redo", "--yes")
    after = immutable_hashes(p.store)
    assert all(after.get(k) == v for k, v in hashes.items())  # nothing rewritten or lost
    assert data(p, "verify")["objects"] > 0
    attachments_found(p)
    assert item(p, "task")["state"] == "accepted"
    states = {w["name"]: w["state"] for w in data(p, "review", "--all")["review"]}
    assert states == {"drop": "discarded", "open": "sent_back", "task": "accepted"}, states
    # 0.6.8 backup -> 0.6.8 restore -> 0.6.9 reads everything.
    backup = p.base / "old.ntvb"
    old(p, "backup", "--output", backup)
    assert old(p, "admin", "backup", "check", backup)["outcome"] == "completed"
    env = fresh_data_env(p, "old-restore")
    store = p.base / "old-restored"
    run_env(env, "admin", "backup", "restore", backup, "--store", store, cwd=p.base,
            binary=ROLLBACK)
    project = json.loads((p.root / ".ntv").read_text())["project_id"]
    copy = p.base / "old-recovered"
    run_env(env, "admin", "recover", project, "--to", copy, cwd=p.base, binary=ROLLBACK)
    assert run_env(env, "verify", cwd=copy, binary=ROLLBACK)["outcome"] == "completed"
    assert run_env(env, "verify", cwd=copy)["outcome"] == "completed"
    attachments_found(p, root=copy, env=env)
    # The new program's backup: the old one cannot read the file (0.10.0) and
    # creates nothing, but can use what the new one restores from it.
    backup = p.base / "new.ntvb"
    data(p, "backup", "--output", backup)
    assert old(p, "admin", "backup", "check", backup, code=1)["outcome"] == "failed"
    env = fresh_data_env(p, "new-restore")
    run_env(env, "admin", "backup", "restore", backup, "--store", p.base / "new-restored",
            cwd=p.base, binary=ROLLBACK, code=1)
    assert not (p.base / "new-restored").exists()
    run_env(env, "admin", "backup", "restore", backup, "--store", p.base / "new-restored",
            cwd=p.base)
    copy = p.base / "new-recovered"
    run_env(env, "admin", "recover", project, "--to", copy, cwd=p.base, binary=ROLLBACK)
    assert run_env(env, "history", cwd=copy, binary=ROLLBACK)["outcome"] == "completed"
    attachments_found(p, root=copy, env=env)


def retained_068_archive_keeps_attachments():
    """0.6.8 archives and deletes old history; attachment bytes stay."""
    p, work = team(legacy=True)
    p.write("notes.txt", "shared bytes\n")
    data(p, "save", "evidence is the file", "--attach", "notes.txt")
    p.write("notes.txt", "newer\n")
    data(p, "save", "newer notes")
    archive = p.base / "old.ntva"
    args = ["admin", "archive", "preview", "--keep-from", "current", "--path", "notes.txt",
            "--output", archive]
    plan = old(p, *args)["data"]["plan"]
    old(p, "--request-id", str(uuid.uuid4()), "admin", "archive", "run", *args[3:], "--plan", plan)
    check = old(p, "admin", "archive", "delete", archive, "--preview")["data"]["checksum"]
    old(p, "--request-id", str(uuid.uuid4()), "admin", "archive", "delete", archive,
        "--checksum", check)
    assert data(p, "verify")["objects"] > 0
    got = subprocess.run([BIN, "review", "attachment", "notes.txt"], cwd=p.root, env=p.env,
                         capture_output=True, text=True).stdout
    assert got == "shared bytes\n", got


def status_json_is_unchanged(p):
    """Every 0.6.8 status field keeps its 0.6.8 value."""
    new = data(p, "status")
    before = old(p, "status")["data"]
    for key, value in before.items():
        if key == "work_waiting":
            assert len(value) == len(new[key]), key
            for a, b in zip(value, new[key]):
                assert {k: b[k] for k in a} == a, (a, b)
        elif key != "version":
            assert new[key] == value, key


def compat_checks():
    if not ROLLBACK:
        return
    retained_068_reads_and_keeps()
    retained_068_archive_keeps_attachments()
