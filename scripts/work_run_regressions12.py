"""Regressions for Codex round 12 on `ntv work run` (0.6.7)."""
import json
import os
import subprocess
from qualification_support import BIN
from work_run_support import run, setup


def refused(p, *args, cwd=None):
    marker = p.base / "ran"
    reply, _ = run(p, "task", *args, "--", "touch", marker, code=2, cwd=cwd)
    assert reply["error"]["code"] == "SANDBOX_PATH_REFUSED" and not marker.exists(), (args, reply)


def round12_regressions():
    p, task, _ = setup()
    # A recorded output inside the work, launched by the work's own agent.
    p.call("--request-id", "6c1b7f1e-4e3d-4c2b-8a9f-8e7d6c5b4a32", "backup", "--output",
           task / "copy.ntvb")
    refused(p, cwd=task)
    # Each further case uses a fresh project: the record above stays.
    p, task, _ = setup()
    run(p, "task", "--", "true")  # clean baseline: runs
    # A location named only by a data-directory record (an adoption's
    # preservation copy) or by another store's pending journal.
    kept = p.base / "preserved-copy"
    kept.mkdir()
    boot = p.base / "data" / "bootstrap"
    boot.mkdir(exist_ok=True)
    (boot / "fixture.json").write_text(json.dumps({"adoption": {"preservation": {"directory": str(kept)}}}))
    refused(p, "--read", kept)
    (boot / "fixture.json").unlink()
    p, task, _ = setup()
    run(p, "task", "--", "true")
    other = p.base / "project-o"
    other.mkdir()
    (other / "o.txt").write_text("o\n")
    subprocess.run([BIN, "--json", "start", "--store", p.base / "store-o"], cwd=other, env=p.env,
                   check=True, capture_output=True)
    staging = p.base / "pending-output"
    staging.mkdir()
    (p.base / "store-o" / "transaction.json").write_text(json.dumps({"publication": {"staging": str(staging)}}))
    refused(p, "--write", staging)
    (p.base / "store-o" / "transaction.json").unlink()
    run(p, "task", "--", "true")  # baseline again before the archive case
    # An archive of another project in the same registry.
    for value in ("o2\n", "o3\n"):
        (other / "o.txt").write_text(value)
        subprocess.run([BIN, "--json", "save", value.strip()], cwd=other, env=p.env, check=True,
                       capture_output=True)
    vault = p.base / "vault-o"
    vault.mkdir()
    archive = vault / "o.ntva"
    def other_call(*args):
        r = subprocess.run([BIN, "--json", *map(str, args)], cwd=other, env=p.env,
                           capture_output=True, text=True, check=True)
        return json.loads(r.stdout)
    plan = other_call("admin", "archive", "preview", "--keep-from", "current", "--all",
                      "--output", archive)["data"]["plan"]
    other_call("admin", "archive", "run", "--keep-from", "current", "--all", "--output", archive,
               "--plan", plan, "--request-id", "7d2c8a2f-5f4e-4d3c-9b0a-9f8e7d6c5b43")
    assert archive.exists()
    refused(p, "--read", archive)
    refused(p, "--write", vault)
    assert os.path.exists(archive)


def other_registry_archive_is_protected():
    """Round 13: a store registered in another known data location (the
    per-user default, under an isolated HOME) is inventoried too."""
    import tempfile
    from pathlib import Path
    base = Path(tempfile.mkdtemp(prefix="ntv-qualification-r13-"))
    home = base / "home"
    home.mkdir()
    clean = {k: v for k, v in os.environ.items() if k not in ("NTV_DATA_DIR", "XDG_DATA_HOME")}
    env_b = {**clean, "HOME": str(home)}  # default data location under the fake HOME
    env_a = {**env_b, "NTV_DATA_DIR": str(base / "data-a")}

    def call(cwd, env, *args):
        r = subprocess.run([BIN, "--json", *map(str, args)], cwd=cwd, env=env,
                           capture_output=True, text=True)
        assert r.returncode == 0, (args, r.stdout, r.stderr)
        return json.loads(r.stdout)
    b = base / "b"
    b.mkdir()
    (b / "b.txt").write_text("b1\n")
    call(b, env_b, "start", "--store", base / "store-b")
    for value in ("b2\n", "b3\n"):
        (b / "b.txt").write_text(value)
        call(b, env_b, "save", value.strip())
    vault = base / "vault"
    vault.mkdir()
    archive = vault / "b.ntva"
    plan = call(b, env_b, "admin", "archive", "preview", "--keep-from", "current", "--all",
                "--output", archive)["data"]["plan"]
    call(b, env_b, "admin", "archive", "run", "--keep-from", "current", "--all", "--output",
         archive, "--plan", plan, "--request-id", "8e3d9b3a-6a5f-4e4d-8c1b-0a9f8e7d6c54")
    a = base / "a"
    a.mkdir()
    (a / "edit").write_text("a\n")
    call(a, env_a, "start", "--store", base / "store-a")
    call(a, env_a, "share", "edit", "--with", "bot", "--read", "--write")
    call(a, env_a, "work", "new", "t", "--with", "bot", "--name", "task")
    ok = subprocess.run([BIN, "--json", "work", "run", "task", "--", "true"], cwd=a, env=env_a,
                        capture_output=True, text=True)
    assert ok.returncode == 0, ok.stdout
    for target in (archive, vault):
        r = subprocess.run([BIN, "--json", "work", "run", "task", "--write", str(target), "--",
                            "true"], cwd=a, env=env_a, capture_output=True, text=True)
        assert r.returncode == 2 and "SANDBOX_PATH_REFUSED" in r.stdout, (target, r.stdout)
    assert archive.exists()


def broken_records_refuse():
    """Rounds 14-15: in another known registry or registered store, a registry
    or pending journal that is not a regular file, an unsupported registry or
    store format, or a missing project file refuses before anything runs.
    The marker is inside the work, where a started command could create it."""
    cases = ("registry-link", "registry-format", "journal-link", "journal-dir",
             "store-format", "store-no-project", "store-malformed")
    for case in cases:
        p, task, _ = setup()
        home = p.base / "home"
        default = home / ".local" / "share" / "ntv"
        default.mkdir(parents=True)
        env = {**p.env, "HOME": str(home)}
        env.pop("XDG_DATA_HOME", None)
        ok = subprocess.run([BIN, "--json", "work", "run", "task", "--", "true"], cwd=task, env=env,
                            capture_output=True, text=True)
        assert ok.returncode == 0, (case, "baseline", ok.stdout)
        other = p.base / "project-o"
        other.mkdir()
        (other / "o.txt").write_text("o\n")
        subprocess.run([BIN, "--json", "start", "--store", p.base / "store-o"], cwd=other,
                       env=p.env, check=True, capture_output=True)
        registry = default / "registry.json"
        store_o = p.base / "store-o"
        if case.startswith("registry"):
            body = {"format": 99 if case == "registry-format" else 1, "projects": {}}
            if case == "registry-link":
                (p.base / "elsewhere.json").write_text(json.dumps(body))
                registry.symlink_to(p.base / "elsewhere.json")
            else:
                registry.write_text(json.dumps(body))
        elif case == "journal-link":
            (store_o / "transaction.json").symlink_to(p.base / "elsewhere.json")
        elif case == "journal-dir":
            (store_o / "transaction.json").mkdir()
        elif case == "store-format":
            project = json.loads((store_o / "project.json").read_text())
            project["format"] = 99
            (store_o / "project.json").write_text(json.dumps(project))
        elif case == "store-malformed":
            (store_o / "project.json").write_text("{not json")
        else:
            (store_o / "project.json").unlink()
        r = subprocess.run([BIN, "--json", "work", "run", "task", "--", "touch", "ran-here"],
                           cwd=task, env=env, capture_output=True, text=True)
        reply = json.loads(r.stdout)
        assert r.returncode == 1 and reply["outcome"] == "failed", (case, r.stdout)
        expected = ("FAILED", "INTEGRITY") if case.startswith("journal") else ("INTEGRITY",)
        assert reply["error"]["code"] in expected, (case, reply)
        assert not (task / "ran-here").exists(), case
