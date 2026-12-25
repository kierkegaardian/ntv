#!/usr/bin/env python3
"""Retained disposable Git-inventory qualification; no live project inputs."""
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
    binary, base = args.ntv.resolve(strict=True), args.evidence.absolute()
    assert not base.exists() and all(not (p / ".ntv").exists() for p in base.parents)
    os.umask(0o077)
    base.mkdir(parents=True, mode=0o700)
    caller, target = base / "caller", base / "target"
    caller.mkdir()
    target.mkdir()
    env = {**os.environ, "NTV_DATA_DIR": str(base / "data")}
    env.pop("NTV_TEST_FAILPOINT", None)
    git_env = {"PATH": "/usr/bin:/bin", "GIT_CONFIG_NOSYSTEM": "1",
               "GIT_CONFIG_GLOBAL": "/dev/null", "GIT_AUTHOR_NAME": "Fixture",
               "GIT_AUTHOR_EMAIL": "fixture@invalid.local", "GIT_COMMITTER_NAME": "Fixture",
               "GIT_COMMITTER_EMAIL": "fixture@invalid.local"}

    def git(*command: str, data: bytes = b"") -> bytes:
        result = subprocess.run(["/usr/bin/git", "-c", "core.hooksPath=/dev/null",
                                 "-c", "core.fsmonitor=false", "-c", "maintenance.auto=false",
                                 "-c", "gc.auto=0", *command], cwd=target,
                                env=git_env, input=data, capture_output=True, timeout=45)
        assert result.returncode == 0, (command, result.stderr)
        return result.stdout

    git("init", "--quiet", "--template=")
    (target / ".git/info").mkdir(exist_ok=True)
    (target / ".git/info/exclude").write_text("local-excluded\n")
    for name in ["clean", "edit", "gone", "staged", "mode"]:
        (target / name).write_text("saved\n")
    (target / ".gitignore").write_text("*.ignored\ncache/\n")
    git("add", "--all")
    git("commit", "--quiet", "-m", "fixture")
    (target / "edit").write_text("changed\n")
    (target / "gone").unlink()
    (target / "staged").write_text("staged\n")
    git("add", "staged")
    (target / "staged").write_text("saved\n")
    (target / "mode").chmod(0o700)
    (target / "intent").write_text("intent\n")
    git("add", "-N", "intent")
    canary = "FAKE-NTV-GIT-INVENTORY-" + str(uuid.uuid4())
    (target / "secret.ignored").write_text(canary)
    (target / "untracked").write_text("local\n")
    (target / "local-excluded").write_text("local ignore fixture\n")
    (target / "cache").mkdir()
    (target / "cache/file").write_text("ignored directory member\n")
    callback = base / "callback-ran"
    git("config", "core.fsmonitor", f"touch {callback}")
    git("config", "filter.unsafe.process", f"touch {callback}")
    (target / ".gitattributes").write_text("edit filter=unsafe text\n")
    records: list[dict] = []

    def run(*command: str | Path, code: int = 0, human: bool = False):
        before = fingerprint(base)
        process = subprocess.Popen([str(binary), *([] if human else ["--json"]),
                                    *map(str, command)], cwd=caller, env=env,
                                   stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        stdout, stderr = process.communicate(timeout=60)
        assert process.returncode == code, (command, stdout, stderr)
        assert before == fingerprint(base), command
        assert not callback.exists() and canary not in stdout + stderr
        assert not list(Path("/var/tmp").glob(f"ntv-adopt-inspect-{process.pid}-*"))
        records.append({"args": list(map(str, command)), "exit": code,
                        "stdout": stdout, "stderr": stderr, "unchanged_tree": True})
        return stdout if human else json.loads(stdout)

    options = ["adopt", "--preview", target]
    first = run(*options)
    assert first == run(*options)
    report = first["data"]
    assert report["preview_version"] == 2 and report["git"]["has_saved_state"]
    files = {v["path"]: v for v in report["git"]["files"]}
    assert files["clean"]["raw_working_state"] == "unchanged"
    assert files["edit"]["raw_working_state"] == "modified"
    assert files["mode"]["raw_working_state"] == "modified"
    assert files["gone"]["raw_working_state"] == "missing"
    assert files["staged"]["raw_working_state"] == "unchanged"
    assert files["staged"]["index_differs_from_saved"]
    assert files["intent"]["intent_to_add"]
    assert files["secret.ignored"]["ignore_status"] == "ignored"
    assert files["cache/file"]["ignore_status"] == "ignored"
    assert files["local-excluded"]["ignore_status"] == "ignored"
    assert files["untracked"]["ignore_status"] == "not_ignored"
    assert "Git inventory" in run(*options, human=True)
    unknown = run(*options, "--exclude", ".gitignore")["data"]["git"]
    assert next(v for v in unknown["files"] if v["path"] == "secret.ignored")["ignore_status"] == "unknown"
    git("add", "mode")
    assert run(*options)["data"]["plan"] != report["plan"]
    # Required saved-object corruption, malformed index, dangling HEAD and external storage.
    oid = git("rev-parse", "HEAD:clean").decode().strip()
    blob = target / ".git/objects" / oid[:2] / oid[2:]
    original = blob.read_bytes()
    blob.chmod(0o600)
    blob.write_bytes(b"corrupt fixture object")
    run(*options, code=1)
    blob.write_bytes(original)
    index = target / ".git/index"
    original = index.read_bytes()
    index.write_bytes(b"bad fixture index")
    run(*options, code=1)
    index.write_bytes(original)
    head = target / ".git/HEAD"
    original = head.read_bytes()
    head.write_text("1" * 40 + "\n")
    run(*options, code=1)
    head.write_bytes(original)
    alternate = target / ".git/objects/info/alternates"
    alternate.write_text("/unavailable-fixture-objects\n")
    run(*options, code=1)
    alternate.unlink()
    info = target / ".git/info/exclude"
    original = info.read_bytes()
    info.unlink()
    info.symlink_to(base / "absent")
    run(*options, code=1)
    info.unlink()
    info.write_bytes(original)
    # An oversized compressed saved blob must be refused from its declared size
    # even when its working file is smaller (and content hashing could be skipped).
    large = git("hash-object", "-w", "--stdin", data=b"x" * (128 * 1024 * 1024 + 1)).decode().strip()
    tree = git("mktree", data=f"100644 blob {large}\tclean\n".encode()).decode().strip()
    saved = git("commit-tree", tree, data=b"large fake fixture\n").decode().strip()
    head.write_text(saved + "\n")
    run(*options, code=1)
    # Preserve final damaged/oversized fixture as evidence; no restoration is needed.
    assert not (target / ".ntv").exists() and not (base / "data").exists()
    summary = {"result": "PASS", "commands": len(records),
               "read_only_tree_comparisons": len(records),
               "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
               "git_version": subprocess.check_output(["/usr/bin/git", "--version"], text=True).strip(),
               "records": records}
    (base / "report.json").write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps({k: v for k, v in summary.items() if k != "records"}, indent=2))


if __name__ == "__main__":
    main()
