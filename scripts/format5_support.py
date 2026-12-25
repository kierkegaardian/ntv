"""Shared helpers for the format 5 (NTV 0.7.0) qualification suite."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time

from qualification_support import BIN, Project, RECORDS, manifest_entries

OLD = os.environ.get("NTV_ROLLBACK_BIN", "")
TRACKED = 0o755
CANARY = "NTV_FAKE_FORMAT5_CANARY_5c1e0b77"


def call(binary, root, env, *args, code=0, umask=None):
    """One JSON command with `binary`; `code` is the expected exit."""
    result = subprocess.run([str(binary), "--json", *map(str, args)], cwd=root, env=env,
                            capture_output=True, text=True, timeout=300,
                            preexec_fn=(lambda: os.umask(umask)) if umask is not None else None)
    try:
        reply = json.loads(result.stdout)
    except ValueError as error:
        raise AssertionError((binary, args, result.returncode, result.stdout,
                              result.stderr)) from error
    assert result.returncode == code, (binary, args, result.returncode, reply, result.stderr)
    RECORDS.append({"binary": Path(binary).parent.name[:12] or str(binary),
                    "command": str(args[0]), "exit": result.returncode})
    return reply


def new(p, *args, root=None, **kw):
    return call(BIN, root or p.root, p.env, *args, **kw)


def old(p, *args, root=None, **kw):
    return call(OLD, root or p.root, p.env, *args, **kw)


def legacy_project():
    """A store created by the retained release, so it is format 4."""
    assert OLD and Path(OLD).is_file(), "set NTV_ROLLBACK_BIN to retained NTV 0.6.9"
    p = Project(start_with=OLD)
    assert store_format(p.store) == 4
    return p


def store_format(store):
    return json.loads((Path(store) / "project.json").read_text())["format"]


def store_files(store):
    """SHA-256 of every store file except the lock, a journal and temporaries."""
    store = Path(store)
    return {p.relative_to(store).as_posix(): hashlib.sha256(p.read_bytes()).hexdigest()
            for p in sorted(store.rglob("*")) if p.is_file() and p.name not in {"lock", "transaction.json"}
            and ".ntv-tmp-" not in p.name}


def immutable(files):
    return {k: v for k, v in files.items()
            if k.split("/")[0] in {"objects", "manifests", "trees", "snapshots", "operations"}}


def carries_mode(value):
    if isinstance(value, dict):
        return ("blob" in value and "mode" in value) or any(map(carries_mode, value.values()))
    if isinstance(value, list):
        return any(map(carries_mode, value))
    return False


def assert_format4_clean(store):
    """Nothing a retained client would re-serialize carries a mode."""
    store = Path(store)
    assert not (store / "trees").exists() or not any((store / "trees").iterdir())
    for path in store.rglob("*.json"):
        try:
            value = json.loads(path.read_bytes())
        except ValueError:
            continue
        assert not carries_mode(value), path


def tree_files(root):
    """Path -> (sha256, mode) for every file below `root` except `.ntv`."""
    root = Path(root)
    return {p.relative_to(root).as_posix(): (hashlib.sha256(p.read_bytes()).hexdigest(),
                                             p.stat().st_mode & 0o7777)
            for p in sorted(root.rglob("*"))
            if p.is_file() and not p.is_symlink() and p.relative_to(root).as_posix() != ".ntv"}


def mode(path):
    return Path(path).stat().st_mode & 0o7777


def head_manifest(store):
    store = Path(store)
    head = json.loads((store / "state.json").read_text())["head"]
    digest = json.loads((store / "snapshots" / f"{head}.json").read_text())["manifest"]
    return digest, manifest_entries(store, digest)


def history_bytes(store):
    store = Path(store)
    return sum(p.stat().st_size for d in ("manifests", "trees", "snapshots")
               for p in (store / d).rglob("*") if p.is_file())


def pause(p, args, point, act, root=None, occurrence=1):
    """Runs the new binary until fault point `point`, calls `act()`, lets it
    continue and returns its exit code and reply."""
    ready, resume = p.base / "ready", p.base / "resume"
    for f in (ready, resume):
        f.unlink(missing_ok=True)
    env = {**p.env, "NTV_TEST_PAUSE_AT": point, "NTV_TEST_READY_FILE": str(ready),
           "NTV_TEST_RESUME_FILE": str(resume), "NTV_TEST_PAUSE_OCCURRENCE": str(occurrence)}
    process = subprocess.Popen([BIN, "--json", *map(str, args)], cwd=root or p.root, env=env,
                               stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    deadline = time.monotonic() + 60
    while not ready.exists():
        assert process.poll() is None, (point, process.communicate())
        assert time.monotonic() < deadline, point
        time.sleep(.01)
    act()
    resume.write_text("go")
    out, err = process.communicate(timeout=120)
    return process.returncode, json.loads(out) if out.strip() else {"stderr": err}
