#!/usr/bin/env python3
"""Archive qualification in disposable stores; uses only unique fake canaries."""
import json
import os
import shutil
from pathlib import Path
from qualification_support import Project, RECORDS, request, run


def options(p, *paths, boundary="current", name="history.ntva"):
    return ["--keep-from", boundary, *(sum((["--path", s] for s in paths), []) if paths else ["--all"]), "--output", p.base / name]


def archive(p, *paths, boundary="current", name="history.ntva"):
    args = options(p, *paths, boundary=boundary, name=name)
    preview = p.call("archive", *args, "--preview")["data"]
    receipt = p.call("archive", *args, "--plan", preview["plan"], "--request-id", request())
    return p.base / name, preview, receipt


def objects(p):
    return {str(f.relative_to(p.store)): f.read_bytes() for f in (p.store/"objects").rglob("*") if f.is_file()}


def preservation():
    p = Project()
    p.write("docs/note", "old documentation")
    p.write("owner-only.txt", "NTV_FAKE_ARCHIVE_SECRET_6d247ab7")
    p.write("stable", "unchanged across boundary")
    p.call("save", "baseline")
    old = json.loads((p.store/"state.json").read_text())["head"]
    old_sequence = str(json.loads((p.store/"snapshots"/f"{old}.json").read_text())["sequence"])
    p.write("edit", "new code")
    p.write("docs/note", "new documentation")
    p.call("save", "new baseline")
    p.write("unsaved", "keep this unsaved")
    before = objects(p)
    archive_file, preview, _ = archive(p, "edit")
    assert preview["reclaimable_bytes"] > 0
    assert sum(map(len, before.values())) - sum(map(len, objects(p).values())) == preview["reclaimable_bytes"]
    pack = json.loads(archive_file.read_text())
    assert {e["path"] for s in pack["plan"]["entries"] for e in s["entries"]} == {"edit"}
    assert b"NTV_FAKE_ARCHIVE_SECRET_6d247ab7" not in archive_file.read_bytes()
    assert (p.root/"owner-only.txt").read_text() == "NTV_FAKE_ARCHIVE_SECRET_6d247ab7"
    assert (p.root/"unsaved").read_text() == "keep this unsaved"
    p.call("verify")
    p.call("restore", old_sequence, "--to", p.base/"blocked", code=1)
    p.call("restore", old_sequence, "--path", "docs", "--to", p.base/"old-docs")
    assert (p.base/"old-docs/docs/note").read_text() == "old documentation"
    assert not (p.base/"old-docs/edit").exists()
    p.write("edit", "post archive work")
    p.call("save", "continue")
    p.call("unarchive", archive_file)
    assert (p.root/"edit").read_text() == "post archive work"
    assert before.items() <= objects(p).items()
    p.call("restore", old_sequence, "--to", p.base/"restored-old")
    p.call("verify")


def independent_assignments():
    p = Project()
    work = p.work(operations=["inspect", "save", "undo"])
    p.write("edit", "work A", root=work)
    run(work, "save", "A", env=p.env)
    p.write("edit", "work B", root=work)
    run(work, "save", "B", env=p.env)
    p.write("other", "owner cutoff")
    p.call("save", "cutoff")
    archive(p)
    run(work, "undo", env=p.env)
    assert (work/"edit").read_text() == "work A"
    p.call("combine", "task", code=4)
    p.call("refresh", "task")
    p.call("combine", "task")
    assert (p.root/"edit").read_text() == "work A"
    p.call("verify")
    fresh = p.work("fresh")
    p.write("edit", "fresh change", root=fresh)
    run(fresh, "save", "fresh", env=p.env)
    p.call("combine", "fresh")


def delegation():
    p = Project()
    p.write("owner-only.txt", "NTV_FAKE_DELEGATED_SECRET_c135fa23")
    p.call("save", "secret baseline")
    work = p.work()
    p.write("edit", "new")
    p.call("save", "cutoff")
    args = options(p)
    preview = p.call("archive", *args, "--preview")["data"]
    session = p.call("sessions", "task")["data"]["sessions"][0]["id"]
    run(work, "archive", *args, "--preview", code=1, env=p.env)
    grant = p.call("archive-authorize", *args, "--plan", preview["plan"], "--session", session)["data"]["grant"]
    rid = request()
    reply = run(work, "archive-run", grant, "--request-id", rid, env=p.env)
    assert reply == run(work, "archive-run", grant, "--request-id", rid, env=p.env)
    assert "owner-only.txt" not in json.dumps(reply) and "objects" not in json.dumps(reply)
    run(work, "read", "owner-only.txt", code=1, env=p.env)
    run(work, "archives", code=1, env=p.env)
    # A different valid grant must not let the session replay a revoked one.
    p.write("edit", "another cutoff"); p.call("save", "another cutoff")
    other = options(p, name="another.ntva")
    other_plan = p.call("archive", *other, "--preview")["data"]["plan"]
    p.call("archive-authorize", *other, "--plan", other_plan, "--session", session)
    p.call("archive-revoke", grant)
    run(work, "archive-run", grant, "--request-id", rid, code=1, env=p.env)
    p.call("verify")


def archive_backup_and_delete():
    p = Project()
    p.write("edit", "new")
    p.call("save", "cutoff")
    file, _, _ = archive(p)
    backup = p.base/"backup.ntvb"
    p.call("backup", "--output", backup)
    moved = p.base/"moved.ntva"
    file.rename(moved)
    p.call("verify")
    p.call("status")
    env = {**p.env, "NTV_DATA_DIR":str(p.base/"restored-data")}
    run(p.root, "restore-backup", backup, "--store", p.base/"restored-store", env=env)
    pid = json.loads((p.root/".ntv").read_text())["project_id"]
    run(p.root, "recover", pid, "--to", p.base/"restored-root", env=env)
    run(p.base/"restored-root", "verify", env=env)
    embedded = next((p.base/"restored-store/retention/packs").glob("*.ntva"))
    run(p.base/"restored-root", "unarchive", embedded, env=env)
    assert moved.exists()
    preview = p.call("archive-delete", moved, "--preview")["data"]
    p.call("archive-delete", moved, "--checksum", "bad", code=4)
    rid = request()
    result = p.call("archive-delete", moved, "--checksum", preview["checksum"], "--request-id", rid)
    assert not moved.exists()
    assert result == p.call("archive-delete", moved, "--checksum", preview["checksum"], "--request-id", rid)
    p.call("verify")
    p.call("backup", "--output", p.base/"after-delete.ntvb")


def interrupted():
    for phase in ["archive_verified", "journal_prepared", "metadata_updated", "state_published", "archive_catalog_committed", "archive_object_removed"]:
        p = Project()
        p.write("edit", "new")
        p.call("save", "cutoff")
        args = options(p)
        preview = p.call("archive", *args, "--preview")["data"]
        rid = request()
        p.kill(p.root, ["archive", *args, "--plan", preview["plan"], "--request-id", rid], phase)
        p.call("archive", *args, "--plan", preview["plan"], "--request-id", rid)
        p.call("verify")
        assert (p.root/"edit").read_text() == "new"
        p.call("unarchive", p.base/"history.ntva")
        p.call("verify")
    p = Project()
    p.write("edit", "new")
    p.call("save", "cutoff")
    args = options(p)
    preview = p.call("archive", *args, "--preview")["data"]
    p.kill(p.root, ["archive", *args, "--plan", preview["plan"]], "archive_catalog_committed")
    moved = p.base/"relocated.ntva"
    (p.base/"history.ntva").rename(moved)
    p.call("status",code=5)
    p.call("unarchive", moved)
    p.call("verify")


def refusals():
    p = Project()
    p.write("edit", "new")
    p.call("save", "cutoff")
    args = options(p)
    plan = p.call("archive", *args, "--preview")["data"]["plan"]
    p.call("share", "edit", "--with", "someone", "--read")
    p.call("archive", *args, "--plan", plan, code=4)
    for path in ["../escape", "/absolute", ".NtV"]:
        p.call("archive", *options(p, path), "--preview", code=1)
    p.call("archive", "--keep-from", "current", "--output", p.base/"x", "--preview", code=2)
    file, _, _ = archive(p)
    duplicate = p.base/"corrupt.ntva"
    duplicate.write_bytes(file.read_bytes()+b"corrupt")
    p.call("unarchive", duplicate, code=1)
    p.call("archive", *options(p, name="overlap.ntva"), "--preview", code=1)
    p.call("verify")


if __name__ == "__main__":
    preservation(); independent_assignments(); delegation(); archive_backup_and_delete(); interrupted(); refusals()
    print(json.dumps({"suite":"history_archive", "passed":True, "checks":RECORDS}, indent=2))
