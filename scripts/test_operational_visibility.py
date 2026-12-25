#!/usr/bin/env python3
"""Retained, disposable owner-visibility CLI and skill workflow qualification."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import stat
import subprocess
import uuid


def fingerprint(root: Path) -> dict[str, tuple]:
    result = {}
    for path in [root, *sorted(root.rglob("*"))]:
        m = path.lstat()
        content = (hashlib.sha256(path.read_bytes()).hexdigest() if stat.S_ISREG(m.st_mode)
                   else os.readlink(path) if path.is_symlink() else None)
        result[str(path.relative_to(root))] = (m.st_ino, m.st_mode, m.st_size,
                                              m.st_mtime_ns, m.st_ctime_ns, content)
    return result


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ntv", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args()
    binary = args.ntv.resolve(strict=True)
    base = args.evidence.absolute()
    assert not base.exists(), "use a new evidence directory"
    assert all(not (p / ".ntv").exists() for p in base.parents), "use external evidence"
    base.mkdir(parents=True, mode=0o700)
    root, store = base / "project", base / "store"
    root.mkdir(mode=0o700)
    env = {**os.environ, "NTV_DATA_DIR": str(base / "data")}
    env.pop("NTV_TEST_FAILPOINT", None)
    canary = "FAKE-NTV-OPERATIONAL-" + str(uuid.uuid4())
    (root / "private").write_text(canary)
    (root / "edit").write_text("first\n")
    records = []

    def run(*command: str | Path, cwd: Path = root, code: int = 0,
            human: bool = False, readonly: bool = False, extra: dict | None = None):
        before = fingerprint(base) if readonly else None
        result = subprocess.run([str(binary), *([] if human else ["--json"]),
                                 *map(str, command)], cwd=cwd, env={**env, **(extra or {})},
                                capture_output=True, text=True, timeout=45)
        assert result.returncode == code, (command, result.returncode, result.stdout, result.stderr)
        assert canary not in result.stdout + result.stderr
        if readonly:
            assert before == fingerprint(base), command
        data = result.stdout if human else json.loads(result.stdout)
        records.append({"args": list(map(str, command)), "cwd": str(cwd), "exit": code,
                        "stdout": result.stdout, "stderr": result.stderr,
                        "unchanged_tree": readonly})
        return data

    run("start", "--store", store)
    run("share", "edit", "--with", "agent", "--read", "--write")
    work = Path(run("work", "visibility trial", "--with", "agent")["data"]["work"]["directory"])
    backup = base / "good.ntvb"
    run("backup", "--output", backup)
    (root / "edit").write_text("unsaved\n")
    usage = run("usage", readonly=True)
    assert usage == run("usage", readonly=True)
    measured = [p for p in store.rglob("*") if p.is_file()]
    assert usage["data"]["local"] == {"files": len(measured), "bytes": sum(p.stat().st_size for p in measured)}
    check = run("check-backup", backup, readonly=True)
    assert check == run("check-backup", backup, readonly=True)
    assert check["data"]["valid"] and check["data"]["project_matches"]
    assert "Local store:" in run("usage", human=True, readonly=True)
    assert "The backup is complete" in run("check-backup", backup, human=True, readonly=True)
    for command in [("usage",), ("check-backup", backup)]:
        for flag, value in [("--request-id", str(uuid.uuid4())), ("--expected-version", "v-unused")]:
            run(flag, value, *command, code=2, readonly=True)
    for command in [("usage",), ("check-backup", backup), ("check-backup", base / "absent")]:
        result = run(*command, cwd=work, code=1, readonly=True)
        assert result["error"]["code"] == "UNAVAILABLE"
    missing = run("check-backup", base / "absent", cwd=work, code=1, readonly=True)
    assert missing == run("check-backup", backup, cwd=work, code=1, readonly=True)
    for command in [("usage",), ("check-backup", backup)]:
        run(*command, cwd=base, code=1, readonly=True)
    for name, content in [("truncated", backup.read_bytes()[:100]), ("corrupt", b"not JSON")]:
        file = base / name
        file.write_bytes(content)
        run("check-backup", file, code=1, readonly=True)
    linked = base / "linked"
    linked.symlink_to(backup)
    parent = base / "parent-alias"
    parent.symlink_to(base, target_is_directory=True)
    fifo = base / "fifo"
    os.mkfifo(fifo, 0o600)
    for file in [linked, parent / backup.name, fifo, base, "", "a/../b", "a//b", "a/./b", "a\\b"]:
        run("check-backup", file, code=2 if file == "" else 1, readonly=True)
    # Current project identity is required, even for a genuinely valid other bundle.
    other = base / "other"
    other.mkdir(mode=0o700)
    run("start", "--store", base / "other-store", cwd=other)
    other_backup = base / "other.ntvb"
    run("backup", "--output", other_backup, cwd=other)
    run("check-backup", other_backup, code=1, readonly=True)
    run("save", "archive boundary")
    archive = base / "history.ntva"
    options = ["--keep-from", "current", "--all", "--output", archive]
    plan = run("archive", *options, "--preview")["data"]["plan"]
    run("archive", *options, "--plan", plan)
    archived_backup = base / "archived.ntvb"
    run("backup", "--output", archived_backup)
    archive.rename(base / "offline.ntva")
    offline_usage = run("usage", readonly=True)
    assert offline_usage["data"]["archive_references"]["archived_records"] == 1
    run("check-backup", archived_backup, readonly=True)
    run("backup", "--output", base / "unavailable.ntvb", code=1)
    # Complete backup remains independently restorable with external archive offline.
    restored = base / "restored"
    run("restore-backup", archived_backup, "--store", restored, cwd=base)
    # Restore with original registry preserves its original store registration.
    # Use a fresh registry for an actual detached recovery drill.
    recovery_env = {"NTV_DATA_DIR": str(base / "detached-data")}
    detached = base / "detached-store"
    run("restore-backup", archived_backup, "--store", detached, cwd=base, extra=recovery_env)
    project_id = json.loads((detached / "project.json").read_text())["id"]
    recovered = base / "detached-project"
    run("recover", project_id, "--to", recovered, cwd=base, extra=recovery_env)
    run("verify", cwd=recovered, extra=recovery_env)
    run("usage", cwd=recovered, extra=recovery_env, readonly=True)
    run("check-backup", archived_backup, cwd=recovered, extra=recovery_env, readonly=True)
    # A real prepared save cannot be resumed by either inspection command.
    (root / "edit").write_text("pending\n")
    run("save", "interrupted", code=5, extra={"NTV_TEST_FAILPOINT": "journal_prepared"})
    run("usage", code=5, readonly=True)
    run("check-backup", backup, code=5, readonly=True)
    run("status", code=5, readonly=True)
    run("resume")
    run("verify")
    interface = run("interface", readonly=True)
    assert {"usage", "check-backup"} <= {c["name"] for c in interface["data"]["syntax"]["commands"]}
    report = {"result": "PASS", "commands": len(records),
              "read_only_tree_comparisons": sum(r["unchanged_tree"] for r in records),
              "binary": str(binary), "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
              "limits": "Disposable trusted-host proof; access times excluded; no live activation or adoption credit.",
              "records": records}
    (base / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps({k: v for k, v in report.items() if k != "records"}, indent=2))


if __name__ == "__main__":
    main()
