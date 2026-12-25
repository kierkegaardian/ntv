#!/usr/bin/env python3
"""Real v1/v2 restore, migration and explicit session issuance qualification."""
import base64
import json
import os
from pathlib import Path
import subprocess
from qualification_support import Project, RECORDS, immutable_hashes, request, run


def old(binary, p, root, *args):
    result = subprocess.run([str(binary), *map(str, args)], cwd=root, env=p.env,
                            capture_output=True, text=True, timeout=30)
    assert result.returncode == 0, (args, result.stdout, result.stderr)


def compatibility(binary, expected_format):
    p = Project()
    p.temp._finalizer.detach()
    print(f"Retained compatibility fixture: {p.base}", file=__import__("sys").stderr)
    root = p.base / "legacy"
    root.mkdir()
    p.write("code", "base", root=root)
    store = p.base / "legacy-store"
    old(binary, p, root, "start", "--store", store)
    old(binary, p, root, "share", "code", "--with", "worker", "--read", "--write")
    old(binary, p, root, "work", "legacy", "--with", "worker")
    for name in ("close-present", "close-missing"):
        old(binary, p, root, "work", name, "--with", "worker")
    close_root = Path(json.loads((store / "sessions/close-present.json").read_bytes())["root"])
    missing_root = Path(json.loads((store / "sessions/close-missing.json").read_bytes())["root"])
    close_locator = (close_root / ".ntv").read_bytes()
    task = json.loads((store / "sessions/legacy.json").read_bytes())
    a = Path(task["root"])
    p.write("code", "saved proposal", root=a)
    old(binary, p, a, "save", "proposal")
    p.write("code", "unsaved original", root=a)
    original = immutable_hashes(store)
    bundle = p.base / "legacy-bundle"
    old(binary, p, root, "backup", "--output", bundle)
    assert json.loads((store / "project.json").read_bytes())["format"] == expected_format
    restored = p.base / "restored"
    env = {**p.env, "NTV_DATA_DIR": str(p.base / "restore-data")}
    run(p.base, "restore-backup", bundle, "--store", restored, env=env)
    assert json.loads((restored / "project.json").read_bytes())["historical_work_roots"]
    run(p.base, "upgrade", "--store", restored, env=env)
    after = immutable_hashes(restored)
    assert all(after.get(k) == v for k, v in original.items())
    project_id = json.loads((restored / "project.json").read_bytes())["id"]
    recovered = p.base / "recovered"
    run(p.base, "recover", project_id, "--to", recovered, env=env)
    run(recovered, "close", "close-present", env=env)
    assert (close_root / ".ntv").read_bytes() == close_locator
    missing_root.rename(p.base / "retained-missing-root")
    run(recovered, "close", "close-missing", env=env)
    assert not missing_root.exists()
    # This root still belongs to the original instance. A scan would reject the
    # symlink, or accidentally transport its later bytes. Neither is permitted.
    (a / "forbidden-link").symlink_to(a / "code")
    wrong = request()
    run(recovered, "session", "issue", "legacy", "--request-id", wrong, code=5, env=env)
    cancel = ["handoff", "cancel", wrong, "--request-id", request()]
    first = run(recovered, *cancel, env=env)
    assert first == run(recovered, *cancel, env=env)
    args = ["session", "issue", "legacy", "--saved-only", "--request-id", request()]
    result = run(recovered, *args, env=env)
    assert result == run(recovered, *args, env=env)
    b = Path(result["data"]["directory"])
    assert b != a and (b / "code").read_bytes() == b"saved proposal"
    assert (a / "code").read_bytes() == b"unsaved original"
    assert (a / "forbidden-link").is_symlink()
    assert run(b, "status", env=env)["data"]["changes"] == []
    assert base64.b64decode(run(b, "read", "code", env=env)["data"]["bytes_base64"]) == b"saved proposal"
    run(recovered, "verify", env=env)
    # In-place upgrade instead preserves a genuinely bound legacy dirty root.
    (a / "forbidden-link").unlink()
    run(root, "upgrade", env=p.env)
    result = run(root, "session", "issue", "legacy", env=p.env)
    live_b = Path(result["data"]["directory"])
    assert (live_b / "code").read_bytes() == b"unsaved original"
    assert base64.b64decode(run(live_b, "read", "code", env=p.env)["data"]["bytes_base64"]) == b"saved proposal"
    run(root, "verify", env=p.env)


def current_close():
    p = Project()
    a = p.work("present")
    missing = p.work("missing")
    locator = (a / ".ntv").read_bytes()
    bundle = p.base / "bundle"
    p.call("backup", "--output", bundle)
    env = {**p.env, "NTV_DATA_DIR": str(p.base / "restored-data")}
    restored = p.base / "restored"
    run(p.base, "restore-backup", bundle, "--store", restored, env=env)
    p.call("refresh", "present")
    p.write("edit", "original advanced after backup", root=a)
    run(a, "save", "original advance", env=p.env)
    locator = (a / ".ntv").read_bytes()
    project_id = json.loads((restored / "project.json").read_bytes())["id"]
    root = p.base / "recovered"
    run(p.base, "recover", project_id, "--to", root, env=env)
    run(root, "close", "present", env=env)
    assert (a / ".ntv").read_bytes() == locator
    run(a, "status", env=p.env)
    missing.rename(p.base / "retained-missing")
    run(root, "close", "missing", env=env)
    assert not missing.exists()
    run(root, "verify", env=env)


if __name__ == "__main__":
    current_close()
    compatibility(Path(os.environ["NTV_V0_BIN"]), 1)
    compatibility(Path(os.environ["NTV_V2_BIN"]), 2)
    print(json.dumps({"suite": "session_compatibility", "passed": True, "checks": RECORDS}, indent=2))
