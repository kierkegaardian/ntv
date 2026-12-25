"""Rollback crash windows, memory bounds and argument resolution
(scripts/rollback_format5.py), run from format5_rollback.main."""
import json
import os
from pathlib import Path
import shutil
import subprocess

from format5_rollback import SCRIPT, rollback_run, upgraded
from rollback_format5 import SAVE_INTENT
from format5_support import (BIN, OLD, call, immutable, legacy_project, new, old, store_files,
                             store_format)


def kills_around_renames_leave_clear_records():
    """Review round 5: killed at each step of each rename, the receipt and
    the folders always say unambiguously where the store and project are."""
    for number in (0, 1):
        for step in ("before-intent", "before-rename", "after-rename", "after-done"):
            p, backup = upgraded()
            history = immutable(store_files(p.store))
            evidence = p.base / f"rollback-{step}-{number}"
            result = rollback_run(p, backup, evidence, NTV_ROLLBACK_KILL_AT=f"{step}-{number}",
                                  NTV_ROLLBACK_STAMP="K")
            assert result.returncode == -9, (step, number, result.stderr)
            record = json.loads((evidence / "rollback.json").read_text())
            for entry in record.get("renamed", []):
                there = [Path(entry[k]).exists() for k in ("from", "to")]
                if entry["state"] == "done":
                    assert there == [False, True], (step, number, entry)
                else:
                    assert sum(there) == 1, (step, number, entry)
            recorded = {e["from"] for e in record.get("renamed", [])}
            for original in (p.store, p.root):
                if str(original) not in recorded:
                    assert original.exists(), (step, number, original)
            store = next(s for s in (p.store, p.store.with_name("store.format5-K")) if s.exists())
            assert immutable(store_files(store)) == history, (step, number)


def kills_during_reconciliation_leave_clear_records():
    """Review round 6 (P3): a file only the restored save has is moved aside
    through the recorded write-ahead rename; killed around it, the record
    says where it is."""
    for step in ("before-rename", "after-rename", "after-done"):
        p = legacy_project()
        p.write("old.txt", "only before the upgrade\n")
        old(p, "save", "before upgrade")
        backup = new(p, "upgrade")["data"]["backup"]
        (p.root / "old.txt").unlink()
        new(p, "save", "removed old.txt")
        evidence = p.base / f"rollback-reconcile-{step}"
        result = rollback_run(p, backup, evidence, NTV_ROLLBACK_KILL_AT=f"{step}-2")
        assert result.returncode == -9, (step, result.stderr)
        record = json.loads((evidence / "rollback.json").read_text())
        assert record["reconcile"]["displace"] == ["old.txt"], record
        assert (evidence / "displaced").stat().st_mode & 0o777 == 0o700
        entry = record["renamed"][2]
        there = [Path(entry[k]).exists() for k in ("from", "to")]
        assert there == ([False, True] if entry["state"] == "done" else there) and sum(there) == 1


def large_ignored_file_under_a_memory_limit():
    """Review round 7 (P2): a current file larger than the address-space limit
    (an ignored 1.2 GiB file under a 1 GiB limit) is hashed in pieces and
    copied back exactly."""
    import resource
    p = legacy_project()
    new(p, "ignore", "big")
    old(p, "save", "before upgrade")
    backup = new(p, "upgrade")["data"]["backup"]
    (p.root / "big").mkdir()
    with open(p.root / "big" / "data.bin", "wb") as handle:
        handle.truncate(1200 << 20)
        handle.seek(600 << 20)
        handle.write(b"middle")
    limit = 1 << 30
    result = subprocess.run(
        ["python3", SCRIPT, "--new", BIN, "--old", OLD, "--project", p.root, "--data-dir",
         p.env["NTV_DATA_DIR"], "--backup", backup, "--evidence", p.base / "rollback-big"],
        capture_output=True, text=True, timeout=1800,
        preexec_fn=lambda: resource.setrlimit(resource.RLIMIT_AS, (limit, limit)))
    assert result.returncode == 0, result.stderr[-2000:]
    data = p.root / "big" / "data.bin"
    assert data.stat().st_size == 1200 << 20
    with open(data, "rb") as handle:
        handle.seek(600 << 20)
        assert handle.read(6) == b"middle"
    shutil.rmtree(p.base)


def relative_arguments_from_another_folder():
    """Review round 9 (P2): relative arguments, run from an unrelated folder,
    mean the same files in every step."""
    p = legacy_project()
    old(p, "save", "before upgrade")
    backup = Path(new(p, "upgrade")["data"]["backup"])
    elsewhere = p.base / "elsewhere"
    elsewhere.mkdir()
    rel = lambda target: os.path.relpath(target, elsewhere)  # noqa: E731
    result = subprocess.run(
        ["python3", SCRIPT, "--new", rel(BIN), "--old", rel(OLD), "--project", rel(p.root),
         "--data-dir", rel(p.env["NTV_DATA_DIR"]), "--backup", rel(backup), "--evidence",
         "rollback-relative"], cwd=elsewhere, capture_output=True, text=True, timeout=900)
    assert result.returncode == 0, result.stderr[-2000:]
    record = json.loads((elsewhere / "rollback-relative" / "rollback.json").read_text())
    assert record["result"] == "complete" and store_format(p.store) == 4
    assert all(Path(s["binary"]).is_absolute() for s in record["steps"])


def default_store_layout():
    """Review round 11 (P2): the store under the data folder
    (`<data>/stores/<id>`, the default `start` layout, as the Launcher uses)."""
    import tempfile
    base = Path(tempfile.mkdtemp(prefix="ntv-format5-default-",
                                 dir=os.environ.get("TMPDIR")))
    root, data = base / "project", base / "data"
    root.mkdir()
    (root / "a.txt").write_text("a\n")
    env = {**os.environ, "NTV_DATA_DIR": str(data)}
    call(OLD, root, env, "start")
    project = json.loads((root / ".ntv").read_text())
    assert Path(project["store_path"]).parent == data / "stores", project
    backup = call(BIN, root, env, "upgrade")["data"]["backup"]
    (root / "a.txt").write_text("after\n")
    call(BIN, root, env, "save", "after upgrade")
    result = subprocess.run(
        ["python3", SCRIPT, "--new", BIN, "--old", OLD, "--project", root, "--data-dir", data,
         "--backup", backup, "--evidence", base / "rollback"], capture_output=True, text=True,
        timeout=900)
    assert result.returncode == 0, result.stderr[-2000:]
    assert (root / "a.txt").read_text() == "after\n"
    call(OLD, root, env, "verify")
    shutil.rmtree(base)


def unsavable_entries_stop_before_any_change():
    """Review round 11 (P2): an unignored link (which neither release can
    save) stops the rollback with a clear message before anything moves."""
    p, backup = upgraded()
    (p.root / "link").symlink_to("edit")
    before = store_files(p.store)
    result = rollback_run(p, backup, p.base / "rollback-link")
    assert result.returncode != 0 and "cannot save" in result.stderr, result.stderr
    assert store_files(p.store) == before and (p.root / "link").is_symlink()
    assert (p.root / ".ntv").exists()


def second_rollback_of_the_same_project():
    """Live-copy rehearsal finding: upgrade, roll back, upgrade again and roll
    back again; the second recovery is a new request, not a retry of the first."""
    p, backup = upgraded()
    for n in (1, 2):
        result = rollback_run(p, backup, p.base / f"rollback-again-{n}",
                              NTV_ROLLBACK_STAMP=f"again{n}")
        assert result.returncode == 0, (n, result.stderr[-2000:])
        assert store_format(p.store) == 4
        record = json.loads((p.base / f"rollback-again-{n}" / "rollback.json").read_text())
        shutil.rmtree(record["paths"]["kept_project"])
        if n == 1:
            p.write("edit", "after the first rollback\n")
            backup = new(p, "upgrade")["data"]["backup"]
            new(p, "save", "second format 5 save")
    assert (p.root / "edit").read_text() == "after the first rollback\n"
    old(p, "verify")
    ids = [json.loads((p.base / f"rollback-again-{n}" / "rollback.json").read_text())
           ["request_ids"]["recover"] for n in (1, 2)]
    assert ids[0] != ids[1]
    assert store_format(p.store.with_name("store.format5-again1")) == 5


PROXY = """#!/usr/bin/env python3
# Test stand-in for either program: before each request, the rollback receipt
# must already hold that request ID durably; LOSE=<key> runs the request and
# then dies without replying (a lost response after the change committed).
import json, os, subprocess, sys
args = sys.argv[1:]
if "--request-id" in args:
    rid = args[args.index("--request-id") + 1]
    ids = json.load(open(os.environ["ROLLBACK_RECEIPT"])).get("request_ids", {})
    key = [k for k, v in ids.items() if v == rid]
    with open(os.environ["PROXY_LOG"], "a") as log:
        log.write(json.dumps({"key": key, "ids": sorted(ids)}) + "\\n")
    if key and key[0] == os.environ.get("LOSE"):
        subprocess.run(["@REAL@", *args], capture_output=True)
        os.kill(os.getpid(), 9)
os.execv("@REAL@", ["@REAL@", *args])
"""


def request_ids_are_durable_before_each_request():
    """Review rounds 15 and 18 (P3): all five request IDs are
    in the fsynced receipt before the first one runs; a lost response after
    the change committed is replayed with the recorded ID and arguments
    without a second store, recovered folder or save."""
    for lose in (None, "trial_restore", "recover", "save"):
        p, backup = upgraded()
        proxies = {}
        for name, real in (("new", BIN), ("old", OLD)):
            proxies[name] = p.base / f"{name}-proxy"
            proxies[name].write_text(PROXY.replace("@REAL@", str(real)))
            proxies[name].chmod(0o700)
        evidence, log = p.base / "rollback-proxy", p.base / "proxy.log"
        env = {**os.environ, "ROLLBACK_RECEIPT": str(evidence / "rollback.json"),
               "PROXY_LOG": str(log), **({"LOSE": lose} if lose else {})}
        result = subprocess.run(
            ["python3", SCRIPT, "--new", proxies["new"], "--old", proxies["old"], "--project", p.root, "--data-dir",
             p.env["NTV_DATA_DIR"], "--backup", backup, "--evidence", evidence],
            env=env, capture_output=True, text=True, timeout=900)
        seen = [json.loads(line) for line in log.read_text().splitlines()]
        everything = ["recover", "restore", "save", "trial_recover", "trial_restore"]
        assert all(entry["ids"] == everything and entry["key"] for entry in seen), seen
        record = json.loads((evidence / "rollback.json").read_text())
        ids = record["request_ids"]
        if lose is None:
            assert result.returncode == 0, result.stderr[-2000:]
            assert [e["key"][0] for e in seen] == ["trial_restore", "trial_recover", "restore",
                                                    "recover", "save"], seen
            continue
        assert result.returncode != 0 and [e["key"][0] for e in seen][-1] == lose, seen
        trial = evidence / "backup-trial"
        if lose == "trial_restore":
            # Nothing moved; the replay answers from the committed restore.
            assert store_format(p.store) == 5 and (p.root / ".ntv").exists()
            before = store_files(trial / "store")
            env = {**p.env, "NTV_DATA_DIR": str(trial / "data")}
            replay = call(BIN, trial, env, "--request-id", ids["trial_restore"],
                          "restore-backup", backup, "--store", trial / "store")
            assert replay["outcome"] == "completed", replay
            assert store_files(trial / "store") == before
        elif lose == "save":
            history = old(p, "history")["data"]["history"]
            files = sorted((str(q.relative_to(p.root)), q.read_bytes()) for q in p.root.rglob("*")
                           if q.is_file())
            replay = old(p, "--request-id", ids["save"], "save", SAVE_INTENT)
            assert replay["outcome"] == "completed", replay
            assert old(p, "history")["data"]["history"] == history
            assert sorted((str(q.relative_to(p.root)), q.read_bytes()) for q in p.root.rglob("*")
                          if q.is_file()) == files
            assert (p.root / "edit").read_text() == "after upgrade\n"
        else:
            project_id = json.loads(Path(record["paths"]["kept_project"], ".ntv").read_text())
            before = sorted(str(q.relative_to(p.root)) for q in p.root.rglob("*"))
            replay = call(OLD, evidence, p.env, "--request-id", ids["recover"], "recover",
                          project_id["project_id"], "--to", p.root)
            assert replay["outcome"] == "completed", replay
            assert sorted(str(q.relative_to(p.root)) for q in p.root.rglob("*")) == before
            assert Path(record["paths"]["kept_store"]).exists()
            assert store_format(Path(record["paths"]["kept_store"])) == 5


CHECKS = (kills_around_renames_leave_clear_records, kills_during_reconciliation_leave_clear_records,
          large_ignored_file_under_a_memory_limit, relative_arguments_from_another_folder,
          default_store_layout, unsavable_entries_stop_before_any_change,
          second_rollback_of_the_same_project, request_ids_are_durable_before_each_request)
