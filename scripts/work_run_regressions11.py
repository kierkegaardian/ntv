"""Regressions for Codex round 11 on `ntv work run` (0.6.7)."""
import json
from work_run_support import run, setup


def round11_regressions():
    p, task, _ = setup()
    # An external history archive recorded by the project is protected:
    # neither it nor its folder can be granted.
    for value in ("two\n", "three\n"):
        p.write("edit", value)
        p.call("save", "edit " + value.strip())
    vault = p.base / "archives"
    vault.mkdir()
    archive = vault / "old.ntva"
    plan = p.call("admin", "archive", "preview", "--keep-from", "current", "--all",
                  "--output", archive)["data"]["plan"]
    p.call("admin", "archive", "run", "--keep-from", "current", "--all", "--output", archive,
           "--plan", plan, "--request-id", "0e7c5d0e-8d0a-4f7e-9a51-1b2c3d4e5f60")
    assert archive.exists()
    p.call("work", "refresh", "task")
    marker = p.base / "ran"
    for flag in ("--read", "--write"):
        for path in (archive, vault):
            reply, _ = run(p, "task", flag, path, "--", "touch", marker, code=2)
            assert reply["error"]["code"] == "SANDBOX_PATH_REFUSED", (flag, path, reply)
    assert not marker.exists()
    assert json.dumps(p.call("verify")["data"])


OLD = os.environ.get("NTV_OLD_FIXTURE", os.path.expanduser("~/.local/share/ntv/fixtures/ntv-0.2.0/ntv"))  # test fixture; cannot open current stores


def legacy_work_cannot_run_another():
    """Codex round 11: in a legacy-format project one work of an agent cannot
    run another work of the same agent (nor any work before an upgrade)."""
    import os
    import subprocess
    import tempfile
    from pathlib import Path
    from qualification_support import BIN
    # A hard prerequisite: without a legacy writer this cannot be proven.
    assert os.path.exists(OLD), "the NTV 0.2.0 fixture is required for the legacy check"
    base = Path(tempfile.mkdtemp(prefix="ntv-qualification-r11-"))
    root = base / "project"
    root.mkdir()
    (root / "edit").write_text("legacy\n")
    env = {**os.environ, "NTV_DATA_DIR": str(base / "data")}

    def old(*args, cwd=root):
        r = subprocess.run([OLD, "--json", *map(str, args)], cwd=cwd, env=env,
                           capture_output=True, text=True, check=True)
        return json.loads(r.stdout)
    old("start", "--store", base / "store")
    old("share", "edit", "--with", "bot", "--read", "--write")
    alpha = Path(old("work", "alpha", "--with", "bot", "--name", "alpha")["data"]["work"]["directory"])
    beta = Path(old("work", "beta", "--with", "bot", "--name", "beta")["data"]["work"]["directory"])
    assert json.loads((base / "store" / "project.json").read_text())["format"] < 4
    before = (beta / "edit").read_bytes()
    marker = base / "ran"
    for cwd, name in ((alpha, "beta"), (root, "alpha")):
        r = subprocess.run([BIN, "--json", "work", "run", name, "--", "touch", marker], cwd=cwd,
                           env=env, capture_output=True, text=True)
        reply = json.loads(r.stdout)
        assert r.returncode != 0 and reply["error"]["code"] in ("UPGRADE_REQUIRED", "UNAVAILABLE"), reply
    assert not marker.exists() and (beta / "edit").read_bytes() == before


def recorded_outputs_are_protected():
    """Round 12 preparation: outputs NTV records in request results (a native
    backup here) are protected like the store."""
    p, task, _ = setup()
    folder = p.base / "backups"
    folder.mkdir()
    bundle = folder / "copy.ntvb"
    p.call("--request-id", "5b0a6f0e-3d2c-4b1a-9f8e-7d6c5b4a3921", "backup", "--output", bundle)
    marker = p.base / "ran"
    for flag in ("--read", "--write"):
        for path in (bundle, folder):
            reply, _ = run(p, "task", flag, path, "--", "touch", marker, code=2)
            assert reply["error"]["code"] == "SANDBOX_PATH_REFUSED", (flag, path, reply)
    assert not marker.exists()
