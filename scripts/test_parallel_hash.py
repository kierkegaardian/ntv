#!/usr/bin/env python3
"""Parallel hashing (0.6.6) changes nothing but speed, across processes.

`start` runs on identical fake trees with `NTV_HASH_WORKERS=1` (sequential),
the default worker count and, when `NTV_ROLLBACK_BIN` names it, the retained
older client (sequential by construction). Stored objects, manifests, output,
history and errors must match exactly. Fixtures live under TMPDIR (use disk).
"""
import json
import os
import resource
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from qualification_support import BIN, manifest_entries

ROLLBACK = os.environ.get("NTV_ROLLBACK_BIN")
EXCLUDED = "target"


def build(root: Path, edit=None):
    for d in range(5):
        for i in range(500):
            write(root, f"d{d}/f{i:03}.txt", f"file {d} {i}\n".encode())
    write(root, "empty/a", b"")
    write(root, "empty/b", b"")
    write(root, "dup/one", b"same bytes\n")
    write(root, "dup/two", b"same bytes\n")
    write(root, "large.bin", bytes(i % 251 for i in range(6 << 20)))
    write(root, "ünïcödé/日本語.txt", "テキスト\n".encode())
    write(root, "run.sh", b"#!/bin/sh\n")
    (root / "run.sh").chmod(0o755)
    write(root, f"{EXCLUDED}/ignored.bin", b"never captured\n")
    if edit:
        edit(root)


def write(root: Path, path: str, data: bytes):
    file = root / path
    file.parent.mkdir(parents=True, exist_ok=True)
    file.write_bytes(data)


def modes():
    found = [("sequential", BIN, "1"), ("parallel", BIN, None)]
    if ROLLBACK:
        found.append(("retained", ROLLBACK, None))
    else:
        print("retained-client comparison skipped: NTV_ROLLBACK_BIN is not set")
    return found


def tree(directory: Path):
    return {str(p.relative_to(directory)): p.read_bytes()
            for p in sorted(directory.rglob("*")) if p.is_file()}


def start(base: Path, binary: str, workers, edit=None, limit=None):
    root, store = base / "project", base / "store"
    build(root, edit)
    env = {**os.environ, "NTV_DATA_DIR": str(base / "data")}
    env.pop("NTV_HASH_WORKERS", None)
    if workers:
        env["NTV_HASH_WORKERS"] = workers
    began = time.monotonic()
    def descriptors():
        resource.setrlimit(resource.RLIMIT_NOFILE, (limit, limit))
    result = subprocess.run([binary, "start", "--store", store, "--exclude", EXCLUDED],
                            cwd=root, env=env, capture_output=True, text=True, timeout=600,
                            preexec_fn=descriptors if limit else None)
    elapsed = time.monotonic() - began
    shown = (result.returncode, result.stdout.replace(str(base), "<base>"),
             result.stderr.replace(str(base), "<base>"))
    return root, store, env, shown, elapsed


def call(binary, root, env, *args):
    result = subprocess.run([binary, "--json", *args], cwd=root, env=env,
                            capture_output=True, text=True, timeout=120, check=True)
    return json.loads(result.stdout)["data"]


def saved_lists(store):
    return sorted(
        sorted((e["path"], e["blob"], e["size"], bool(e.get("executable")))
               for e in manifest_entries(store, m.stem))
        for m in (store / "manifests").glob("*.json"))


def same_results():
    seen = {}
    for name, binary, workers in modes():
        with tempfile.TemporaryDirectory(prefix="ntv-parallel-") as temp:
            root, store, env, shown, elapsed = start(Path(temp), binary, workers)
            assert shown[0] == 0, (name, shown)
            history = call(BIN, root, env, "history")["history"]
            seen[name] = {
                "output": shown,
                "objects": tree(store / "objects"),
                # Saved file lists by content: the retained release writes
                # flat format 4 lists, this release format 5 trees.
                "manifests": saved_lists(store),
                "history": [(h["intent"], h.get("changed")) for h in history],
                "changes": call(BIN, root, env, "status")["changes"],
            }
            call(BIN, root, env, "verify")
            spool = Path(env["NTV_DATA_DIR"]) / "capture-spool"
            assert not spool.exists() or not any(spool.iterdir()), name
            print(f"{name}: start {elapsed:.2f} s, {len(seen[name]['objects'])} objects")
    first = seen["sequential"]
    assert not any(b == b"never captured\n" for b in first["objects"].values())
    assert first["changes"] == []
    for name, record in seen.items():
        # The retained release words its start message differently (0.8.0
        # changed the text); its exit status and everything stored must match.
        expected = first
        if name == "retained":
            assert record["output"][0] == first["output"][0], name
            expected = {**first, "output": record["output"]}
        assert record == expected, f"{name} differs from sequential"


def same_errors():
    def deny(root, *paths):
        for path in paths:
            (root / path).chmod(0)

    def link(root, path):
        (root / path).symlink_to("/nowhere-fake")

    cases = {
        "unreadable files": lambda r: deny(r, "d0/f400.txt", "d1/f100.txt", "d4/f499.txt"),
        "unreadable before link": lambda r: (deny(r, "d0/f010.txt"), link(r, "d0/f020-link")),
        "link before unreadable": lambda r: (link(r, "d0/f000-link"), deny(r, "d0/f100.txt")),
    }
    for case, edit in cases.items():
        outcomes = set()
        for name, binary, workers in modes():
            for _ in range(2 if name == "parallel" else 1):
                with tempfile.TemporaryDirectory(prefix="ntv-parallel-") as temp:
                    root, _, _, shown, _ = start(Path(temp), binary, workers, edit)
                    assert shown[0] != 0 and not (root / ".ntv").exists(), (case, name, shown)
                    # 0.8.0 reworded the symbolic-link message and its
                    # advice; the retained release must still fail on the
                    # same first entry with the same exit status.
                    first = shown[2].splitlines()[0]
                    if name == "retained":
                        first = first.replace("NTV v0 does not follow symbolic links",
                                              "NTV does not save or follow symbolic links")
                    shown = (shown[0], shown[1], first)
                    outcomes.add(shown)
        assert len(outcomes) == 1, (case, outcomes)
        print(f"{case}: {next(iter(outcomes))[2]}")


def low_descriptor_limit():
    """Fresh (unsettled) files are captured to the private spool and held
    until installation; the captures share one spool descriptor."""
    with tempfile.TemporaryDirectory(prefix="ntv-parallel-") as temp:
        root, store, env, shown, _ = start(Path(temp), BIN, None, limit=256)
        assert shown[0] == 0, shown
        assert len(tree(store / "objects")) == 2505
    if ROLLBACK:
        with tempfile.TemporaryDirectory(prefix="ntv-parallel-") as temp:
            shown = start(Path(temp), ROLLBACK, None, limit=256)[3]
            print(f"retained client at 256 descriptors: exit {shown[0]} {shown[2].strip()[:80]}")


def benchmark_guards():
    """`--adopt` refuses a fixture above adoption's entry limit before building
    anything, and a failed run leaves no fixture behind."""
    benchmark = Path(__file__).with_name("benchmark_performance.py")
    with tempfile.TemporaryDirectory(prefix="ntv-parallel-") as temp:
        work = Path(temp) / "work"
        for fixtures in ("100k", "1g", "10k,1g"):
            refused = subprocess.run([sys.executable, benchmark, "--ntv", BIN, "--work", work,
                                      "--adopt", "--fixtures", fixtures],
                                     capture_output=True, text=True)
            assert refused.returncode != 0 and "adoption" in refused.stderr, refused
            assert not any(work.glob("*")) if work.exists() else True, fixtures
        fake = Path(temp) / "fake-ntv"
        fake.write_text('#!/bin/sh\n[ "$1" = --version ] && echo fake && exit 0\nexit 3\n')
        fake.chmod(0o700)
        failed = subprocess.run([sys.executable, benchmark, "--ntv", fake, "--work", work,
                                 "--fixtures", "10k"], capture_output=True, text=True)
        assert failed.returncode != 0 and "start failed" in failed.stderr, failed
        assert not (work / "10k").exists(), "fixture left behind"


def invalid_worker_count():
    with tempfile.TemporaryDirectory(prefix="ntv-parallel-") as temp:
        root, _, _, shown, _ = start(Path(temp), BIN, "17")
        assert shown[0] != 0 and "NTV_HASH_WORKERS" in shown[2], shown
        assert not (root / ".ntv").exists()


if __name__ == "__main__":
    same_results()
    same_errors()
    low_descriptor_limit()
    benchmark_guards()
    invalid_worker_count()
    print("parallel hashing checks passed")
