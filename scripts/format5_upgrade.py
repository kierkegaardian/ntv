"""Format 4 -> 5 upgrade, interrupted upgrades, and retained 0.6.9 on both formats."""
import json
from pathlib import Path
import subprocess

from format5_support import (BIN, OLD, assert_format4_clean, call, head_manifest, immutable,
                             legacy_project, mode, new, old, store_files, store_format)
from qualification_support import request


def old_restores(p, bundle, name):
    """The retained release recovers and verifies the restored `bundle`. It
    cannot read the file itself (0.10.0) and leaves nothing behind."""
    env = {**p.env, "NTV_DATA_DIR": str(p.base / f"{name}-data")}
    project = json.loads((p.root / ".ntv").read_text())["project_id"]
    call(OLD, p.base, env, "restore-backup", bundle, "--store", p.base / f"{name}-store", code=1)
    assert not (p.base / f"{name}-store").exists()
    call(BIN, p.base, env, "restore-backup", bundle, "--store", p.base / f"{name}-store")
    assert store_format(p.base / f"{name}-store") == 4
    call(OLD, p.base, env, "recover", project, "--to", p.base / f"{name}-view")
    call(OLD, p.base / f"{name}-view", env, "verify")


def populated_legacy():
    """A format 4 project with saves by both releases, modes and active work."""
    p = legacy_project()
    p.write("run.sh", "#!/bin/sh\necho hi\n")
    (p.root / "run.sh").chmod(0o755)
    p.write("notes.txt", "notes\n")
    (p.root / "notes.txt").chmod(0o644)
    old(p, "save", "by 0.6.9")
    p.write("edit", "one\ntwo\nthree\nfour\nFIVE\n")
    new(p, "save", "by 0.7.0 on format 4")
    work = p.work("task")
    p.write("edit", "agent\n", root=work)
    new(p, "save", "agent edit", root=work)
    p.write("notes.txt", "notes 2\n")
    new(p, "save", "second note")
    new(p, "undo", "--yes")
    new(p, "redo", "--yes")
    assert_format4_clean(p.store)
    # The retained release still reads, verifies and backs up what 0.7.0 wrote.
    for args in (["status"], ["verify"], ["history"]):
        old(p, *args)
    old(p, "backup", "--output", p.base / "by-old.ntvb")
    return p, work


def upgrade_keeps_history_and_work():
    p, work = populated_legacy()
    before = store_files(p.store)
    first = new(p, "upgrade")
    backup = Path(first["data"]["backup"])
    assert backup.is_file() and first["data"]["format"] == 5, first
    assert store_format(p.store) == 5
    after = store_files(p.store)
    assert all(after[k] == v for k, v in immutable(before).items()), "history changed"
    assert new(p, "status")["data"]["changes"] == [], "upgrade made files look changed"
    new(p, "verify")
    # The pre-upgrade backup is the format 4 store as it was.
    old_restores(p, backup, "pre-upgrade")
    # Work keeps its access and saves on format 5.
    p.write("edit", "agent after upgrade\n", root=work)
    new(p, "save", "agent after upgrade", root=work)
    # Undo across the upgrade returns to the last format 4 save, redo comes back.
    p.write("notes.txt", "notes 3\n")
    (p.root / "notes.txt").chmod(0o640)
    new(p, "save", "first format 5 save")
    digest, entries = head_manifest(p.store)
    root_doc = json.loads((p.store / "manifests" / f"{digest}.json").read_text())
    assert set(root_doc) == {"format", "tree"} and root_doc["format"] == 3, root_doc
    assert {e["path"]: e.get("mode") for e in entries}["run.sh"] == 0o755
    new(p, "undo", "--yes")
    assert (p.root / "notes.txt").read_text() == "notes 2\n"
    assert mode(p.root / "notes.txt") == 0o600, "format 4 history restores as before"
    new(p, "redo", "--yes")
    assert (p.root / "notes.txt").read_text() == "notes 3\n" and mode(p.root / "notes.txt") == 0o640
    new(p, "verify")
    assert new(p, "upgrade")["data"]["backup"] is None
    retained_refuses_format5(p)


def upgrade_with_external_archive():
    """Review round 6 (P2): a format 4 store whose old history is archived to
    an external pack upgrades; its backup (with the embedded pack) restores
    with 0.6.9, and archived history stays reachable after the upgrade."""
    p = legacy_project()
    p.write("edit", "first\n")
    old(p, "save", "first")
    first = str(json.loads((p.store / "snapshots" / (json.loads(
        (p.store / "state.json").read_text())["head"] + ".json")).read_text())["sequence"])
    p.write("edit", "second\n")
    old(p, "save", "second")
    pack = p.base / "history.ntva"
    args = ["archive", "--keep-from", "current", "--path", "edit", "--output", pack]
    plan = old(p, *args, "--preview")["data"]["plan"]
    old(p, *args, "--plan", plan, "--request-id", request())
    assert pack.is_file()
    backup = new(p, "upgrade")["data"]["backup"]
    assert store_format(p.store) == 5
    new(p, "verify")
    old_restores(p, backup, "archived")
    new(p, "unarchive", pack)
    new(p, "restore", first, "--to", p.base / "first")
    assert (p.base / "first" / "edit").read_text() == "first\n"


def retained_refuses_format5(p):
    """0.6.9 cannot read format 5: it says so and changes nothing."""
    bundle = p.base / "format5.ntvb"
    new(p, "backup", "--output", bundle)
    before = store_files(p.store)
    for args in (["status"], ["verify"], ["history"], ["doctor"], ["read", "edit"]):
        result = subprocess.run([OLD, "--json", *args], cwd=p.root, env=p.env,
                                capture_output=True, text=True, timeout=120)
        assert result.returncode != 0, (args, result.stdout)
        reply = json.loads(result.stdout)
        message = json.dumps(reply.get("error") or reply.get("data"))
        assert "format" in message or "integrity" in message.lower(), (args, message)
    assert subprocess.run([OLD, "--json", "restore-backup", bundle, "--store", p.base / "s"],
                          cwd=p.base, env=p.env, capture_output=True).returncode != 0
    assert not (p.base / "s").exists()
    assert store_files(p.store) == before, "the retained release changed a format 5 store"


def interrupted_upgrades():
    for phase in ("upgrade_backup_verified", "upgrade_verified", "journal_prepared",
                  "metadata_updated", "state_published"):
        p = legacy_project()
        p.write("run.sh", "#!/bin/sh\n")
        (p.root / "run.sh").chmod(0o750)
        old(p, "save", "before upgrade")
        history = immutable(store_files(p.store))
        args = ["upgrade", "--request-id", request()]
        p.kill(p.root, args, phase)
        if phase.startswith("upgrade_"):
            # Killed before the journal: still format 4, still the old release's.
            assert store_format(p.store) == 4
            old(p, "status")
        first = new(p, *args)
        assert first == new(p, *args), phase
        assert store_format(p.store) == 5
        after = store_files(p.store)
        assert all(after[k] == v for k, v in history.items()), phase
        new(p, "verify")
        assert new(p, "status")["data"]["changes"] == [], phase
        old_restores(p, first["data"]["backup"], phase)


def retained_resumes_format4_journal():
    """A format 4 journal written by 0.7.0 and interrupted mid-undo is
    finished by the retained release (no record it re-serializes changed)."""
    p = legacy_project()
    for i in range(5):
        p.write(f"f{i}.txt", f"{i}\n")
    old(p, "save", "five files")
    for i in range(5):
        p.write(f"f{i}.txt", f"{i} changed\n")
    new(p, "save", "changed")
    p.kill(p.root, ["undo", "--yes"], "materialize_written")
    assert (p.store / "transaction.json").exists()
    assert_format4_clean(p.store)
    old(p, "resume")
    assert [(p.root / f"f{i}.txt").read_text() for i in range(5)] == [f"{i}\n" for i in range(5)]
    old(p, "verify")
    new(p, "redo", "--yes")
    old(p, "verify")
    assert_format4_clean(p.store)


def main(hooks=True):
    assert Path(BIN).is_file()
    upgrade_keeps_history_and_work()
    print("ok upgrade_keeps_history_and_work")
    upgrade_with_external_archive()
    print("ok upgrade_with_external_archive")
    if hooks:
        interrupted_upgrades()
        print("ok interrupted_upgrades")
        retained_resumes_format4_journal()
        print("ok retained_resumes_format4_journal")
