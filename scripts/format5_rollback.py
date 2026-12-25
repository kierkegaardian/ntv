"""The documented rollback from format 5 to 0.6.9 (scripts/rollback_format5.py)
end to end, and its failure, race and crash behaviour."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import time

from format5_support import (BIN, OLD, call, immutable, legacy_project, new, old, store_files,
                             store_format, tree_files)

from rollback_format5 import inventory

SCRIPT = Path(__file__).resolve().parent / "rollback_format5.py"


def rollback_end_to_end():
    """Upgrade, use 0.7.0 (saves, undo, restore, attachment, work, unsaved
    edits), then roll back with the documented script: every current file is
    kept, history is the pre-upgrade backup plus one save."""
    p = legacy_project()
    p.write("run.sh", "#!/bin/sh\n")
    (p.root / "run.sh").chmod(0o755)
    p.write("ignored/cache.bin", b"\x00cache")
    p.write("node/old", "node was a folder\n")
    p.write("gone/x", "folder later removed\n")
    p.write("swap", "file later a folder\n")
    new(p, "ignore", "ignored")
    old(p, "save", "before upgrade")
    saves = lambda: [h for h in old(p, "history")["data"]["history"] if h["saved"]]  # noqa: E731
    before_history = len(saves())
    backup = new(p, "upgrade")["data"]["backup"]
    p.write("edit", "after upgrade\n")
    new(p, "save", "after 1")
    p.write("new.txt", "new\n")
    p.write("evidence.log", "passed\n")
    new(p, "save", "after 2", "--attach", "evidence.log", "--check", "passed")
    new(p, "undo", "--yes")
    new(p, "redo", "--yes")
    new(p, "restore", "before upgrade", "--in-place", "--path", "run.sh", "--yes")
    work = p.work("task")
    p.write("edit", "agent\n", root=work)
    new(p, "save", "agent", root=work)
    # Review round 1: file <-> folder transitions, removed and empty folders,
    # a link in an ignored folder.
    shutil.rmtree(p.root / "node")
    p.write("node", "now a file\n")
    shutil.rmtree(p.root / "gone")
    (p.root / "swap").unlink()
    p.write("swap/inner.txt", "now a folder\n")
    (p.root / "empty").mkdir()
    (p.root / "ignored" / "link").symlink_to("cache.bin")
    p.write("unsaved.txt", "never saved\n")
    p.write("edit", "unsaved edit\n")
    (p.root / "run.sh").chmod(0o700)
    expected = tree_files(p.root)
    namespace = inventory(p.root)
    evidence = p.base / "rollback"
    result = subprocess.run(["python3", SCRIPT, "--new", BIN, "--old", OLD, "--project", p.root,
                             "--data-dir", p.env["NTV_DATA_DIR"], "--backup", backup,
                             "--evidence", evidence], capture_output=True, text=True, timeout=600,
                            preexec_fn=lambda: os.umask(0))
    # Review round 8: under umask 000 everything the rollback makes is private.
    assert evidence.stat().st_mode & 0o777 == 0o700
    for name in ("rollback.json", "current-files.json"):
        assert (evidence / name).stat().st_mode & 0o777 == 0o600, name
    assert (evidence / "backup-trial").stat().st_mode & 0o777 == 0o700
    assert result.returncode == 0, (result.stdout, result.stderr)
    assert store_format(p.store) == 4
    assert tree_files(p.root) == expected, "a current file changed"
    assert inventory(p.root) == namespace, "a folder, link or mode changed"
    old(p, "verify")
    assert old(p, "status")["data"]["changes"] == []
    history = saves()
    assert len(history) == before_history + 1, history
    assert history[-1]["intent"].startswith("rollback to NTV 0.6.9"), history
    assert (p.root / "ignored" / "cache.bin").read_bytes() == b"\x00cache"
    record = json.loads((evidence / "rollback.json").read_text())
    kept = Path(record["paths"]["kept_store"])
    assert store_format(kept) == 5 and store_files(kept)
    # The final format 5 backup restores with 0.7.0 (post-upgrade history kept).
    env5 = {**p.env, "NTV_DATA_DIR": str(p.base / "f5-data")}
    project = json.loads((p.root / ".ntv").read_text())["project_id"]
    call(BIN, p.base, env5, "restore-backup", evidence / "format5-final.ntvb", "--store",
         p.base / "f5-store")
    call(BIN, p.base, env5, "recover", project, "--to", p.base / "f5-view")
    call(BIN, p.base / "f5-view", env5, "verify")
    assert any(h["intent"] == "agent" or h["intent"] == "after 2"
               for h in call(BIN, p.base / "f5-view", env5, "history")["data"]["history"])
    shutil.rmtree(record["paths"]["kept_project"])


def concurrent_writes_stop_the_rollback():
    """Review round 2: a write into the frozen folder while the rollback runs,
    and an NTV save after the freeze, never end in a rollback that drops it."""
    p = legacy_project()
    old(p, "save", "before upgrade")
    backup = new(p, "upgrade")["data"]["backup"]
    p.write("edit", "after upgrade\n")
    new(p, "save", "after")
    evidence = p.base / "rollback-race"
    process = subprocess.Popen(
        ["python3", SCRIPT, "--new", BIN, "--old", OLD, "--project", p.root, "--data-dir",
         p.env["NTV_DATA_DIR"], "--backup", backup, "--evidence", evidence],
        env={**os.environ, "NTV_ROLLBACK_PAUSE_AT": "restore"}, stdout=subprocess.PIPE,
        stderr=subprocess.PIPE, text=True)
    paused = evidence / "paused"
    deadline = time.monotonic() + 300
    while not paused.exists():
        assert process.poll() is None and time.monotonic() < deadline, process.communicate()
        time.sleep(0.05)
    record = json.loads((evidence / "rollback.json").read_text())
    kept = Path(record["paths"]["kept_project"])
    # The store is renamed aside: an NTV save in the frozen folder cannot run.
    assert subprocess.run([BIN, "--json", "save", "late"], cwd=kept, env=p.env,
                          capture_output=True).returncode != 0
    (kept / "late.txt").write_text("written during the rollback\n")
    paused.unlink()
    out, err = process.communicate(timeout=600)
    assert process.returncode != 0 and "frozen folder changed" in err, (out, err)
    record = json.loads((evidence / "rollback.json").read_text())
    assert record["result"] == "failed" and record["nothing_deleted"], record
    assert (kept / "late.txt").read_text() == "written during the rollback\n"
    assert (kept / "edit").read_text() == "after upgrade\n"
    assert store_format(Path(record["paths"]["kept_store"])) == 5
    assert [(Path(r["to"]).name, r["state"]) for r in record["renamed"]] == [
        (Path(record["paths"]["kept_store"]).name, "done"), (kept.name, "done")]


def evidence_inside_a_kept_name_is_refused():
    """Review round 3: evidence at (or below) a generated kept name stops
    before anything is created or renamed."""
    p = legacy_project()
    old(p, "save", "before upgrade")
    backup = new(p, "upgrade")["data"]["backup"]
    before = store_files(p.store)
    for evidence in (p.root.with_name("project.format5-T1"),
                     p.root.with_name("project.format5-T1") / "inner"):
        result = subprocess.run(
            ["python3", SCRIPT, "--new", BIN, "--old", OLD, "--project", p.root, "--data-dir",
             p.env["NTV_DATA_DIR"], "--backup", backup, "--evidence", evidence],
            env={**os.environ, "NTV_ROLLBACK_STAMP": "T1"}, capture_output=True, text=True)
        assert result.returncode != 0 and "kept names" in result.stderr, result.stderr
        assert not evidence.exists() and not p.root.with_name("project.format5-T1").exists()
    assert store_files(p.store) == before and (p.root / ".ntv").exists()


def rollback_run(p, backup, evidence, **env):
    return subprocess.run(
        ["python3", SCRIPT, "--new", BIN, "--old", OLD, "--project", p.root, "--data-dir",
         p.env["NTV_DATA_DIR"], "--backup", backup, "--evidence", evidence],
        env={**os.environ, **env}, capture_output=True, text=True, timeout=900)


def upgraded():
    p = legacy_project()
    old(p, "save", "before upgrade")
    backup = new(p, "upgrade")["data"]["backup"]
    p.write("edit", "after upgrade\n")
    new(p, "save", "after")
    return p, backup


def kept_names_appearing_later_are_never_replaced():
    """Review round 5 (P1): a link or empty folder created at a kept name
    after the checks is never replaced; the rollback stops."""
    for kind in ("link", "folder"):
        p, backup = upgraded()
        evidence = p.base / f"rollback-collision-{kind}"
        kept = p.root.with_name("project.format5-C") if kind == "folder" else \
            p.store.with_name("store.format5-C")
        process = subprocess.Popen(
            ["python3", SCRIPT, "--new", BIN, "--old", OLD, "--project", p.root, "--data-dir",
             p.env["NTV_DATA_DIR"], "--backup", backup, "--evidence", evidence],
            env={**os.environ, "NTV_ROLLBACK_PAUSE_AT": "freeze", "NTV_ROLLBACK_STAMP": "C"},
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        paused = evidence / "paused"
        deadline = time.monotonic() + 300
        while not paused.exists():
            assert process.poll() is None and time.monotonic() < deadline, process.communicate()
            time.sleep(0.05)
        if kind == "link":
            kept.symlink_to("/nonexistent-target")
        else:
            kept.mkdir()
        paused.unlink()
        out, err = process.communicate(timeout=600)
        assert process.returncode != 0, (out, err)
        assert kept.is_symlink() if kind == "link" else (kept.is_dir() and not any(kept.iterdir()))
        record = json.loads((evidence / "rollback.json").read_text())
        assert record["result"] == "failed" and record["nothing_deleted"], record


def rollback_with_no_tracked_change_still_saves():
    """Review round 5 (P3): nothing tracked differs, the 0.6.9 save still runs."""
    p = legacy_project()
    new(p, "ignore", "ignored")
    old(p, "save", "before upgrade")
    backup = new(p, "upgrade")["data"]["backup"]
    p.write("ignored/only.bin", b"\x00")
    evidence = p.base / "rollback-same"
    result = rollback_run(p, backup, evidence)
    assert result.returncode == 0, result.stderr
    record = json.loads((evidence / "rollback.json").read_text())
    assert any("save" in s["args"] and s["exit"] == 0 for s in record["steps"]), record
    assert (p.root / "ignored" / "only.bin").read_bytes() == b"\x00"




def main():
    import format5_rollback_faults
    for check in (rollback_end_to_end, concurrent_writes_stop_the_rollback,
                  evidence_inside_a_kept_name_is_refused,
                  kept_names_appearing_later_are_never_replaced,
                  rollback_with_no_tracked_change_still_saves,
                  *format5_rollback_faults.CHECKS):
        check()
        print(f"ok {check.__name__}")
