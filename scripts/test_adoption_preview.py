#!/usr/bin/env python3
"""Disposable, retained adoption-preview CLI qualification; never touches live projects."""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import uuid

from test_operational_visibility import fingerprint


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ntv", required=True, type=Path)
    parser.add_argument("--evidence", required=True, type=Path)
    args = parser.parse_args()
    binary = args.ntv.resolve(strict=True)
    base = args.evidence.absolute()
    assert not base.exists(), "use a new evidence directory"
    assert all(not (p / ".ntv").exists() for p in base.parents)
    os.umask(0o077)
    base.mkdir(parents=True, mode=0o700)
    caller, target = base / "caller", base / "target"
    caller.mkdir()
    target.mkdir()
    env = {**os.environ, "NTV_DATA_DIR": str(base / "data")}
    env.pop("NTV_TEST_FAILPOINT", None)
    canary = "FAKE-NTV-ADOPTION-" + str(uuid.uuid4())
    (target / "ignored.fixture").write_text(canary)
    (target / ".gitignore").write_text("ignored.fixture\nruntime/\n")
    (target / "edit").write_text("local unsaved source\n")
    git_env = {"PATH": "/usr/bin:/bin", "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": "/dev/null"}
    subprocess.run(["/usr/bin/git", "init", "--quiet", "--template=", str(target)], env=git_env, check=True)
    with (target / ".git/config").open("a") as config:
        config.write("[core]\nfsmonitor = ./must-not-run\n")
    (target / "runtime").mkdir()
    (target / "runtime/link").symlink_to(base / "missing")
    records: list[dict] = []

    def run(*command: str | Path, cwd: Path = caller, code: int = 0,
            readonly: bool = True, human: bool = False, extra: dict | None = None):
        before = fingerprint(base) if readonly else None
        result = subprocess.run([str(binary), *([] if human else ["--json"]),
                                 *map(str, command)], cwd=cwd, env={**env, **(extra or {})},
                                capture_output=True, text=True, timeout=45)
        assert result.returncode == code, (command, result.returncode, result.stdout, result.stderr)
        assert canary not in result.stdout + result.stderr
        if readonly:
            assert before == fingerprint(base), command
        records.append({"args": list(map(str, command)), "cwd": str(cwd), "exit": code,
                        "stdout": result.stdout, "stderr": result.stderr, "unchanged_tree": readonly})
        return result.stdout if human else json.loads(result.stdout)

    run("adopt", target, code=2)
    blocked = run("adopt", "--preview", target, code=1)
    assert blocked["error"]["code"] == "ADOPTION_BLOCKED"
    options = ["adopt", "--preview", target, "--exclude", "runtime"]
    first = run(*options)
    assert first == run(*options)
    assert first["data"]["capture_files"] == 3
    assert not (base / "data").exists() and not (target / ".ntv").exists()
    assert "Would capture 3 files" in run(*options, human=True)
    for flag, value in [("--request-id", str(uuid.uuid4())), ("--expected-version", "v-unused")]:
        run(*options, flag, value, code=2)
    for path in ["a/../b", "a//b", "a/./b", "a/", "a\\b", "//tmp", "./", ".//", "./.", "././"]:
        run("adopt", "--preview", path, code=1)
    alias = base / "alias"
    alias.symlink_to(target, target_is_directory=True)
    run("adopt", "--preview", alias, code=1)
    for value in ["../bad", "/bad", ".NTV", ".git", "runtime/link/child"]:
        run(*options, "--exclude", value, code=1)
    excluded_link = run(*options, "--exclude", "runtime/link")
    assert excluded_link["data"]["capture_ready"]
    assert excluded_link["data"]["capture_files"] == first["data"]["capture_files"]
    (target / "odd\nname").write_text("text")
    human = run(*options, human=True)
    assert "odd\\nname" in human and "odd\nname" not in human
    changed = run(*options)
    assert changed["data"]["plan"] != first["data"]["plan"]
    # Bootstrap rehearsal is explicitly limited to this fake disposable target.
    source = {e["path"]: (target / e["path"]).read_bytes()
              for e in changed["data"]["entries"] if e["disposition"] == "capture"}
    run("start", "--store", base / "store", "--exclude", "runtime", cwd=target, readonly=False)
    run("verify", cwd=target)
    run("restore", "current", "--to", base / "restored", cwd=target, readonly=False)
    restored = {str(p.relative_to(base / "restored")): p.read_bytes()
                for p in (base / "restored").rglob("*") if p.is_file()}
    assert source == restored
    run("adopt", "--preview", target, code=1)
    candidate = base / "candidate"
    candidate.mkdir()
    (candidate / "file").write_text("candidate")
    run("adopt", "--preview", candidate, cwd=target)
    run("share", "edit", "--with", "agent", "--read", "--write", cwd=target, readonly=False)
    work = Path(run("work", "adoption access", "--with", "agent", cwd=target,
                    readonly=False)["data"]["work"]["directory"])
    denied = run("adopt", "--preview", candidate, cwd=work, code=1)
    assert denied == run("adopt", "--preview", base / "absent", cwd=work, code=1)
    assert denied["error"]["code"] == "UNAVAILABLE"
    (target / "edit").write_text("pending save\n")
    run("save", "interrupt", cwd=target, code=5, readonly=False,
        extra={"NTV_TEST_FAILPOINT": "journal_prepared"})
    run("adopt", "--preview", candidate, cwd=target, code=5)
    run("status", cwd=target, code=5)
    run("resume", cwd=target, readonly=False)
    run("verify", cwd=target)
    interface = run("interface")
    assert "adoption-preview" in interface["data"]["features"]
    report = {"result": "PASS", "commands": len(records),
              "read_only_tree_comparisons": sum(r["unchanged_tree"] for r in records),
              "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
              "restored_files": len(restored), "records": records}
    (base / "report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps({k: v for k, v in report.items() if k != "records"}, indent=2))


if __name__ == "__main__":
    main()
