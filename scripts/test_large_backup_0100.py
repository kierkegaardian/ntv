#!/usr/bin/env python3
"""0.10.0: backups and sync of large projects. A project with files over the
former limits (128 MiB a file, 512 MiB in all) is backed up, checked,
compared, rehearsed, restored, recovered and synced, each in a small, fixed
amount of memory; plain `tar` and Python open the backup file; stopping a
backup leaves nothing behind; a backup of the older kind is still read, and an
older NTV refuses the new kind without writing anything. Requires NTV_BIN;
NTV_ROLLBACK_BIN (0.6.9; any before 0.10.0) adds the last two. Uses about 6 GB of disk for a while.
"""
import hashlib
import json
import os
import signal
import subprocess
import tarfile
import time
from pathlib import Path
from qualification_support import BIN, Project

OLD = os.environ.get("NTV_ROLLBACK_BIN")
MEMORY = 96  # MiB, for any command below; the project is over 700 MiB
SIZES = {"video.bin": 300, "model.bin": 260, "sound/loop.bin": 140}


def run(cwd, env, *args, binary=BIN, ok=True, limit=MEMORY):
    """One command: its result, its peak memory held to `limit` MiB."""
    p = subprocess.Popen([binary, "--json", *map(str, args)], cwd=cwd, env=env,
                         stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    out = p.stdout.read()
    err = p.stderr.read()
    _, status, used = os.wait4(p.pid, 0)
    p.returncode = os.waitstatus_to_exitcode(status)
    result = json.loads(out)
    assert (result["outcome"] == "completed") == ok, (args, result, err)
    peak = used.ru_maxrss // 1024
    assert limit is None or peak <= limit, (args, f"{peak} MiB")
    return result["data"] if ok else result["error"]


def fill(path, size, seed):
    """`size` MiB unlike anything else, without holding them."""
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("wb") as out:
        for n in range(size):
            block = hashlib.blake2b(f"{seed}-{n}".encode()).digest()
            out.write(block * (1 << 14))


def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def files(root):
    return {str(p.relative_to(root)): digest(p) for p in sorted(root.rglob("*"))
            if p.is_file() and p.name != ".ntv"}


def main():
    p = Project()
    base = p.root.parent
    for name, size in SIZES.items():
        fill(p.root / name, size, name)
    p.write("notes.txt", "one\n")
    run(p.root, p.env, "save", "large files")
    for n in range(12):
        p.write("notes.txt", f"{n}\n")
        run(p.root, p.env, "save", f"note {n}")
    fill(p.root / "sound/loop.bin", 140, "second")
    run(p.root, p.env, "diff", "--unsaved")
    run(p.root, p.env, "save", "a large file changed")
    run(p.root, p.env, "diff")
    run(p.root, p.env, "undo")
    run(p.root, p.env, "redo")
    want = files(p.root)

    # Every save shares the large files; each is read once, not once a save.
    started = time.monotonic()
    run(p.root, p.env, "verify")
    print(f"verify: {time.monotonic() - started:.1f} s")
    folder = base / "backups"
    folder.mkdir()
    quiet, recorded = folder / "quiet.ntvb", folder / "recorded.ntvb"
    run(p.root, p.env, "backup", "--pre-upgrade", "--output", quiet)
    run(p.root, p.env, "backup", "--output", recorded)
    assert sorted(os.listdir(folder)) == ["quiet.ntvb", "recorded.ntvb"]
    for backup in (quiet, recorded):
        assert backup.stat().st_mode & 0o777 == 0o600
        check = run(p.root, p.env, "check-backup", backup)
        assert check["valid"] and check["decoded_bytes"] > sum(SIZES.values()) << 20, check
        # Little more than what it holds.
        assert check["bundle_bytes"] < check["decoded_bytes"] + 2048 * (check["files"] + 8)
        assert run(p.root, p.env, "backup-coverage", backup)["current_saved_covered"]
    taken = run(p.root, p.env, "backup", "--pre-upgrade", "--output", quiet, ok=False)
    assert "new empty" in taken["message"], taken

    # Without NTV: every file is there, saved files under their own checksum.
    listed = subprocess.run(["tar", "-tf", quiet], check=True, capture_output=True, text=True)
    assert listed.stderr == "", listed.stderr
    with tarfile.open(quiet) as archive:
        assert archive.getnames() == listed.stdout.splitlines()
        assert max(map(len, archive.getnames())) > 100, "no long name was tried"
        first = json.load(archive.extractfile("ntv-backup.json"))
        project = json.load(archive.extractfile("project.json"))
        assert first["format"] == 2 and first["project_id"] == project["id"]
        held = {hashlib.file_digest(archive.extractfile(m), "sha256").hexdigest()
                for m in archive if m.name.startswith("objects/")}
    assert set(want.values()) <= held

    # Into a fresh data directory, as after losing the computer.
    env = {**p.env, "NTV_DATA_DIR": str(base / "fresh-data")}
    run(base, env, "restore-backup", quiet, "--store", base / "fresh-store")
    run(base, env, "recover", project["id"], "--to", base / "again")
    assert files(base / "again") == want
    run(base / "again", env, "verify")
    rehearsal = ("--request-id", "5b0c1f4e-6a55-4b0e-9d0b-0a9b3c5d7e10")
    run(p.root, p.env, *rehearsal, "rehearse-backup", quiet, "--to", base / "rehearsal")
    assert files(base / "rehearsal/files") == want

    # The same project on a second computer.
    run(p.root, p.env, "sync", "--to", base / "synced")
    second = {**p.env, "NTV_DATA_DIR": str(base / "second-data")}
    run(base, second, "sync", "get", base / "synced", base / "second")
    assert files(base / "second") == want
    fill(base / "second/video.bin", 200, "from the second computer")
    run(base / "second", second, "save", "changed there")
    run(base / "second", second, "sync")
    run(p.root, p.env, "sync")
    assert files(p.root) == files(base / "second") != want

    # Stopped at any moment, nothing incomplete is left or taken for a backup.
    stopped = 0
    for tenth in range(1, 9):
        target = folder / f"stopped-{tenth}.ntvb"
        c = subprocess.Popen([BIN, "backup", "--pre-upgrade", "--output", target], cwd=p.root,
                             env=p.env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(tenth / 10)
        c.send_signal(signal.SIGKILL)
        if c.wait() == -signal.SIGKILL and not target.exists():
            stopped += 1
        else:
            assert run(p.root, p.env, "check-backup", target)["valid"]
            target.unlink()
    assert stopped, "every backup finished before it was stopped"
    assert sorted(os.listdir(folder)) == ["quiet.ntvb", "recorded.ntvb"]
    # Damage anywhere is noticed.
    size = quiet.stat().st_size
    for at in (600, size // 3, size // 2, size - 1500):
        with quiet.open("r+b") as f:
            f.seek(at)
            old = f.read(1)
            f.seek(at)
            f.write(bytes([old[0] ^ 1]))
        assert run(p.root, p.env, "check-backup", quiet, ok=False)["code"] == "INTEGRITY", at
        with quiet.open("r+b") as f:
            f.seek(at)
            f.write(old)
    assert run(p.root, p.env, "check-backup", quiet)["valid"]
    if OLD:
        older(p, base, quiet)
    print("large backups: PASS")


def older(p, base, new):
    small = Project(start_with=OLD)
    small.write("a.txt", "one\n")
    run(small.root, small.env, "save", "small", binary=OLD, limit=None)
    backup = small.root.parent / "older.ntvb"
    run(small.root, small.env, "backup", "--output", backup, binary=OLD, limit=None)
    assert backup.read_bytes()[:1] == b"{"
    assert run(small.root, small.env, "check-backup", backup)["valid"]
    env = {**small.env, "NTV_DATA_DIR": str(small.root.parent / "fresh")}
    store = small.root.parent / "older-store"
    project = run(base, env, "restore-backup", backup, "--store", store)["project_id"]
    run(base, env, "recover", project, "--to", small.root.parent / "back")
    assert files(small.root.parent / "back") == files(small.root)
    refused = base / "must-not-exist"
    run(base, {**p.env, "NTV_DATA_DIR": str(base / "old-data")}, "restore-backup", new,
        "--store", refused, binary=OLD, ok=False, limit=None)
    assert not refused.exists()
    print("backups of the older kind: read; new ones refused by the older NTV")


if __name__ == "__main__":
    main()
