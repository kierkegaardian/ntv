#!/usr/bin/env python3
"""0.8.2 backup, recovery and Git handoff regressions. Requires NTV_BIN."""
import json
import os
from pathlib import Path
import shlex
import shutil
import subprocess
import tempfile
import uuid

BIN = Path(os.environ["NTV_BIN"]).resolve()


def call(root, env, *args, code=0, as_json=False):
    command = [BIN, *(["--json"] if as_json else []), *map(str, args)]
    result = subprocess.run(command, cwd=root, env=env, stdin=subprocess.DEVNULL,
                            capture_output=True, text=True, timeout=120)
    assert result.returncode == code, (args, result.returncode, result.stdout, result.stderr)
    if as_json:
        return json.loads(result.stdout)
    return result.stdout + result.stderr


def backup_round_trip(base, root, env, saved):
    bundle = base / "history.ntvb"
    call(root, env, "backup", "--output", bundle)

    rehearsal = ("admin", "backup", "rehearse")
    help_text = call(root, env, *rehearsal, "--help")
    assert "ntv --request-id UUID admin backup rehearse FILE --to NEW_DIR" in help_text
    target = base / "rehearsal"
    output = call(root, env, *rehearsal, bundle, "--to", target, code=2)
    assert "requires --request-id UUID" in output and not target.exists(), output
    args = ("--request-id", uuid.uuid4(), *rehearsal, bundle, "--to", target)
    first = call(root, env, *args, as_json=True)["data"]
    assert first["files"] == 1 and (target / "REPORT.md").is_file(), first
    assert call(root, env, *args, as_json=True)["data"] == first

    restore = ("admin", "backup", "restore")
    recovered_env = {**env, "NTV_DATA_DIR": str(base / "fresh-data")}
    output = call(base, recovered_env, *restore, bundle, "--store", base / "restored-store")
    line = next(line.strip() for line in output.splitlines()
                if line.strip().startswith("ntv admin recover "))
    _, *recover = shlex.split(line)
    project_id = str(uuid.UUID(recover[2]))
    json_env = {**env, "NTV_DATA_DIR": str(base / "fresh-json-data")}
    args = ("--request-id", uuid.uuid4(), *restore, bundle, "--store", base / "json-store")
    restored = call(base, json_env, *args, as_json=True)["data"]
    assert restored["restored"] is True and restored["project_id"] == project_id, restored
    assert call(base, json_env, *args, as_json=True)["data"] == restored
    assert f"Project ID: {project_id}" in output
    projects = call(base, recovered_env, "admin", "projects")
    assert project_id not in projects, projects

    recovered = base / "recovered"
    assert recover[-2:] == ["--to", "NEW_DIR"], recover
    call(base, recovered_env, *recover[:-1], recovered)
    assert (recovered / "file.txt").read_text() == saved
    history = call(recovered, recovered_env, "history")
    assert "keep the second version" in history, history
    call(recovered, recovered_env, "status")

    # Review round 1 (P1): beside the original store the project ID still
    # leads to that store, so no recover command may be offered for the copy.
    beside = call(root, env, *restore, bundle, "--store", base / "beside-store")
    assert f"Project ID: {project_id}" in beside, beside
    assert "ntv admin recover " + project_id not in beside, beside
    assert "new, empty directory" in beside, beside
    args = ("--request-id", uuid.uuid4(), *restore, bundle, "--store", base / "beside-json")
    assert call(root, env, *args, as_json=True)["data"]["recoverable_by_id"] is False
    assert restored["recoverable_by_id"] is True, restored


def git_snapshot(base, root, env, saved):
    help_text = call(root, env, "export-git", "--help")
    assert "snapshot" in help_text and "native backup for history" in help_text, help_text
    destination = base / "git-snapshot"
    output = call(root, env, "export-git", destination)
    assert "one commit" in output and "ntv backup --output FILE" in output, output
    assert (destination / "file.txt").read_text() == saved
    result = subprocess.run(["git", "-C", destination, "rev-list", "--count", "HEAD"],
                            env=env, capture_output=True, text=True, check=True, timeout=30)
    assert result.stdout.strip() == "1", result.stdout


def moved_and_copied_folders(base, root, env):
    copied = base / "copied"
    shutil.copytree(root, copied)
    moved = base / "moved"

    def refused(folder):
        output = call(folder, env, "status", code=1)
        assert "does not match its history" in output and "registered location" in output, output
        assert "No such file or directory" not in output and str(root) not in output, output
        return call(folder, env, "status", code=1, as_json=True)["error"]

    copied_error = refused(copied)
    root.rename(moved)
    moved_error = refused(moved)
    assert moved_error == copied_error and moved_error["code"] == "INVALID_BINDING"
    moved.rename(root)
    call(root, env, "status")


def large_entry(base, env):
    root = base / "large-project"
    root.mkdir()
    filename = "large-" + uuid.uuid4().hex
    size = 128 * 1024 * 1024 + 1
    with (root / filename).open("wb") as file:
        file.truncate(size)
    (root / "shared.txt").write_text(f"FAKE-SHARED-{uuid.uuid4()}\n")
    call(root, env, "start")
    # 0.8.2 refused such a file and named the limit; 0.10.0 has none.
    output = base / "large.ntvb"
    call(root, env, "backup", "--output", output)
    call(root, env, "check-backup", output)
    output.unlink()

    call(root, env, "share", "shared.txt", "--with", "worker", "--read",
         "--principal-type", "agent")
    work = call(root, env, "work", "inspect shared file", "--with", "worker",
                as_json=True)["data"]["work"]
    denied = call(Path(work["directory"]), env, "backup", "--output", output, code=1,
                  as_json=True)
    assert denied["error"]["code"] in ("OPERATION_DENIED", "UNAVAILABLE"), denied
    assert filename not in json.dumps(denied) and str(size) not in json.dumps(denied)
    assert not output.exists()


def main():
    with tempfile.TemporaryDirectory(prefix="ntv-escape-082-") as temp:
        base = Path(temp)
        root = base / "project"
        root.mkdir()
        env = {**os.environ, "NTV_DATA_DIR": str(base / "data")}
        file = root / "file.txt"
        file.write_text(f"FAKE-INITIAL-{uuid.uuid4()}\n")
        call(root, env, "start")
        saved = f"FAKE-SAVED-{uuid.uuid4()}\n"
        file.write_text(saved)
        call(root, env, "save", "keep the second version")
        file.write_text(f"FAKE-UNSAVED-{uuid.uuid4()}\n")
        for check in (backup_round_trip, git_snapshot):
            check(base, root, env, saved)
            print(f"ok {check.__name__}")
        moved_and_copied_folders(base, root, env)
        print("ok moved_and_copied_folders")
        large_entry(base, env)
        print("ok large_entry")
    print("PASS test_escape_082")


if __name__ == "__main__":
    main()
