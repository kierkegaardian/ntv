#!/usr/bin/env python3
"""Additional archive authority, upgrade, cutoff and recovery regressions."""
import json
import os
from pathlib import Path
from qualification_support import Project, RECORDS, request, run
from test_history_archive import archive, options


def cutoff_and_delete_recovery():
    p = Project()
    p.write("stable", "same at boundary")
    p.write("gone", "before deletion")
    p.call("save", "baseline")
    head = json.loads((p.store/"state.json").read_text())["head"]
    boundary = str(json.loads((p.store/"snapshots"/f"{head}.json").read_text())["sequence"])
    (p.root/"gone").unlink()
    p.write("edit", "later")
    p.call("save", "later state")
    file, _, _ = archive(p, boundary=boundary)
    p.call("restore", boundary, "--to", p.base/"boundary")
    assert (p.base/"boundary/stable").read_text() == "same at boundary"
    assert (p.base/"boundary/gone").read_text() == "before deletion"
    assert not (p.root/"gone").exists()
    preview = p.call("archive-delete", file, "--preview")["data"]
    rid = request()
    args = ["archive-delete", file, "--checksum", preview["checksum"], "--request-id", rid]
    p.kill(p.root, args, "archive_deleted")
    p.call(*args)
    p.call("verify")
    assert not file.exists()


def revoked_and_stale_grants():
    for change in ["revoke-grant", "revoke-session", "project-change"]:
        p = Project()
        worker = p.work()
        p.write("edit", "cutoff")
        p.call("save", "cutoff")
        args = options(p)
        plan = p.call("archive", *args, "--preview")["data"]["plan"]
        session = p.call("sessions", "task")["data"]["sessions"][0]["id"]
        grant = p.call("archive-authorize", *args, "--plan", plan, "--session", session)["data"]["grant"]
        if change == "revoke-grant":
            p.call("archive-revoke", grant)
        elif change == "revoke-session":
            p.call("session", "revoke", session)
        else:
            p.write("edit", "changed after approval")
            p.call("save", "new work")
        run(worker, "archive-run", grant, code=4 if change=="project-change" else 1, env=p.env)
        assert not (p.base/"history.ntva").exists()
        p.call("verify")


def conflict_refresh():
    p = Project()
    work = p.work()
    p.write("edit", "worker choice", root=work)
    run(work, "save", "worker", env=p.env)
    p.write("edit", "owner choice")
    p.call("save", "owner")
    archive(p)
    p.call("combine", "task", code=4)
    p.call("refresh", "task", code=3)
    p.call("combine", "task", code=3)
    p.call("resolve", "task", "edit", "--choose", "work")
    p.call("combine", "task")
    assert (p.root/"edit").read_text() == "worker choice"
    p.call("verify")


def damage_and_limits():
    p = Project()
    p.write("edit", "cutoff")
    p.call("save", "cutoff")
    file, _, _ = archive(p)
    backup = p.base/"valid-copy"
    backup.write_bytes(file.read_bytes())
    file.write_bytes(b"damaged archive")
    p.call("status")
    p.call("verify")  # Local verification is not archive-file verification.
    p.call("backup", "--output", p.base/"bad-backup", code=1)
    p.call("unarchive", backup)
    p.call("verify")
    p = Project()
    p.write("large", b"z" * (65*1024*1024))
    p.call("save", "large old content")
    p.write("large", "small current content")
    p.call("save", "cutoff")
    args = options(p)
    preview = p.call("archive", *args, "--preview")["data"]
    before = (p.store/"state.json").read_bytes()
    reply = p.call("archive", *args, "--plan", preview["plan"], code=1)
    assert reply["error"]["code"] == "BUNDLE_TOO_LARGE"
    assert (p.store/"state.json").read_bytes() == before
    assert not (p.base/"history.ntva").exists()
    p.call("verify")


def format3_upgrade():
    old = os.environ.get("NTV_V3_BIN")
    if not old:
        return
    import tempfile
    with tempfile.TemporaryDirectory(prefix="ntv-archive-upgrade-") as directory:
        base = Path(directory)
        root = base/"project"; root.mkdir()
        (root/"edit").write_text("baseline")
        env = {**os.environ, "NTV_DATA_DIR": str(base/"data")}
        import subprocess
        def old_run(*args):
            r = subprocess.run([old, "--json", *map(str,args)], cwd=root, env=env, capture_output=True, text=True, check=True)
            return json.loads(r.stdout)
        old_run("start", "--store", base/"store")
        old_run("share", "edit", "--with", "agent", "--read", "--write")
        work = Path(old_run("work", "task", "--with", "agent")["data"]["work"]["directory"])
        project_before = json.loads((base/"store/project.json").read_text())
        assert project_before["format"] == 3
        run(root, "upgrade", env=env)
        after = json.loads((base/"store/project.json").read_text())
        assert after["format"] == 4 and after["instance_id"] == project_before["instance_id"]
        (work/"edit").write_text("active after upgrade")
        run(work, "save", "still authorized", env=env)
        run(root, "combine", "task", env=env)
        run(root, "verify", env=env)


def repeat_retention():
    p = Project()
    p.write("edit", "second"); p.call("save", "second")
    first, _, _ = archive(p)
    checksum = p.call("archive-delete", first, "--preview")["data"]["checksum"]
    p.call("archive-delete", first, "--checksum", checksum)
    p.write("edit", "third"); p.call("save", "third")
    second, plan, _ = archive(p, name="second.ntva")
    assert plan["reclaimable_bytes"] > 0
    p.call("verify")
    p.call("unarchive", second)
    p.call("restore", "1", "--to", p.base/"still-deleted", code=1)
    p.call("verify")


def offline_deletion():
    for phase in ["journal_prepared", "archive_deleted"]:
        p = Project()
        remote = p.base/"remote"; remote.mkdir()
        p.write("edit", "new"); p.call("save", "cutoff")
        file, _, _ = archive(p, name="remote/history.ntva")
        checksum = p.call("archive-delete", file, "--preview")["data"]["checksum"]
        rid = request()
        args = ["archive-delete", file, "--checksum", checksum, "--request-id", rid]
        p.kill(p.root, args, phase)
        offline = p.base/"offline"; remote.rename(offline)
        p.call("status",code=5)
        p.call("archives",code=5)
        p.call(*args, code=5)
        p.call("archive-delete-cancel")
        assert not p.call("archives")["data"]["deletion_pending"]
        p.call(*args, code=1)
        assert (offline/"history.ntva").exists() == (phase == "journal_prepared")
        p.call("verify")


def reconnect_then_cancel():
    p = Project()
    remote = p.base/"remote"; remote.mkdir()
    p.write("edit", "new"); p.call("save", "cutoff")
    file, _, _ = archive(p, name="remote/history.ntva")
    original = file.read_bytes()
    checksum = p.call("archive-delete", file, "--preview")["data"]["checksum"]
    rid = request()
    args = ["archive-delete", file, "--checksum", checksum, "--request-id", rid]
    p.kill(p.root, args, "journal_prepared")
    offline = p.base/"offline"; remote.rename(offline)
    p.call("status",code=5)
    offline.rename(remote)
    p.call("archive-delete-cancel")
    assert file.read_bytes() == original
    p.call(*args, code=1)
    assert file.read_bytes() == original
    assert p.call("archives")["data"]["archives"][0]["disposition"] == "archived"
    p.call("backup", "--output", p.base/"after-cancel.ntvb")


def independently_restored_segments():
    p = Project()
    p.write("edit", "second"); p.call("save", "second")
    first, _, _ = archive(p)
    p.write("edit", "third"); p.call("save", "third")
    second, _, _ = archive(p, name="second.ntva")
    p.call("unarchive", first)
    p.call("restore", "1", "--to", p.base/"first-restored")
    assert (p.base/"first-restored/edit").read_text().startswith("one\n")
    p.call("restore", "2", "--to", p.base/"second-blocked", code=1)
    p.call("unarchive", second)
    p.call("restore", "2", "--to", p.base/"second-restored")
    assert (p.base/"second-restored/edit").read_text() == "second"
    p.call("verify")


def read_only_deletion_destination():
    p = Project()
    remote = p.base/"remote"; remote.mkdir()
    p.write("edit", "new"); p.call("save", "cutoff")
    file, _, _ = archive(p, name="remote/history.ntva")
    checksum = p.call("archive-delete", file, "--preview")["data"]["checksum"]
    p.kill(p.root, ["archive-delete", file, "--checksum", checksum], "state_published")
    remote.chmod(0o500)
    try:
        p.call("status",code=5)
        p.call("archives",code=5)
        p.call("archive-delete-cancel")
        assert file.exists()
    finally:
        remote.chmod(0o700)


if __name__ == "__main__":
    cutoff_and_delete_recovery(); revoked_and_stale_grants(); conflict_refresh(); damage_and_limits(); format3_upgrade(); repeat_retention(); offline_deletion(); reconnect_then_cancel(); independently_restored_segments(); read_only_deletion_destination()
    print(json.dumps({"suite":"archive_edges", "passed":True, "checks":RECORDS}, indent=2))
