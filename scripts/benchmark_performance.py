#!/usr/bin/env python3
"""Fixed-fixture timing for status, save, undo and redo; optional release gate.

Fixtures: 10k small files, 100k small files, and one 1 GiB file beside a small
file. `start` is timed once; after it, files are left to settle, then `status`
and a one-file `save`/`undo`/`redo` cycle are timed as whole processes (wall
clock, median of runs). `--gate` fails when a median exceeds its limit (release
qualification). `--adopt` also times adoption (preview, then execution with a
preserved copy) of a fresh copy of each fixture; adoption allows at most 100000
entries and 128 MiB per file, so use `--fixtures 10k,99k` with `--adopt`. Set
`NTV_HASH_WORKERS=1` to time sequential hashing (0.6.6+).
The binary is `--ntv`, else `$NTV_PACKAGE/ntv`, else `ntv` on PATH. Fixtures,
stores and the data directory live under `--work`, which must be on disk.
One local machine only; the filesystem cache is warm and nothing here is a
cross-machine promise.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import statistics
import subprocess
import sys
import time
import uuid

from cargo_disk import StorageError, disk_directory

FIXTURES = {
    # name: (small file count, files per directory, one large file bytes)
    "10k": (10_000, 100, 0),
    "100k": (100_000, 500, 0),
    "1g": (1, 1, 1 << 30),
    "99k": (99_000, 500, 0),  # largest adoptable size; not gated
}
# Median wall-clock limits in milliseconds. 10k status/save and every 1 GiB
# limit are ticket NTV-001's targets; the 10k undo/redo limit is NTV-010's
# 300 ms target (format 5, 0.7.0; 0.6.9 measured about 530 ms). The 100k
# limits are regression limits with about 2x headroom (0.7.0 undo/redo about
# 2.4 s at 100k, 0.6.9 about 4.8 s).
LIMITS = {
    "10k": {"status": 100, "save": 300, "undo": 300, "redo": 300},
    "100k": {"status": 2000, "save": 5000, "undo": 5000, "redo": 5000},
    "1g": {"status": 100, "save": 300, "undo": 300, "redo": 300},
    "99k": {},
}
SETTLE_SECONDS = 2.5  # files must be older than NTV's 2 s settle window to be cached


def build(project: Path, name: str, marker: bool = True) -> None:
    count, per_dir, large = FIXTURES[name]
    if marker:
        project.parent.mkdir()
        (project.parent / MARKER).write_text(MARKER_TEXT)
    project.mkdir()
    for index in range(count):
        folder = project / f"d{index // per_dir:04}"
        if index % per_dir == 0:
            folder.mkdir()
        (folder / f"f{index:06}.txt").write_bytes(f"fixture {name} file {index}\n".encode() * 8)
    if large:
        chunk = bytes(range(256)) * 4096  # 1 MiB, fixed content
        with (project / "large.bin").open("wb") as out:
            for _ in range(large // len(chunk)):
                out.write(chunk)


def run(ntv: str, env: dict, project: Path, *args: str) -> float:
    started = time.perf_counter()
    result = subprocess.run([ntv, *args], cwd=project, env=env, capture_output=True, text=True)
    elapsed = (time.perf_counter() - started) * 1000
    if result.returncode != 0:
        sys.exit(f"ntv {' '.join(args)} failed ({result.returncode}): {result.stderr.strip()}")
    return elapsed


MARKER = ".ntv-benchmark-fixture"
MARKER_TEXT = "disposable NTV benchmark fixture\n"


def fixture_directory(work: Path, name: str) -> Path:
    """A fixture's own directory: a real (non-link) direct child of the work
    directory that is absent or carries this benchmark's marker."""
    if name not in FIXTURES:
        sys.exit(f"unknown fixture {name!r}; choose from {', '.join(FIXTURES)}")
    base = work / name
    marker = base / MARKER
    owned = (not marker.is_symlink() and marker.is_file()
             and marker.read_text() == MARKER_TEXT)
    if base.is_symlink() or (base.exists() and not owned):
        sys.exit(f"refusing {base}: not a fixture directory created by this benchmark")
    if base.exists() and base.resolve() != base:
        sys.exit(f"refusing {base}: resolves elsewhere")
    return base


def adopt(ntv: str, base: Path, name: str) -> dict:
    """Adopts a fresh copy of the fixture: preview, then execution."""
    source, copy, caller = base / "adopt-source", base / "adopt-copy", base / "adopt-caller"
    build(source, name, marker=False)
    shutil.copytree(source, copy)
    copy.chmod(0o700)
    caller.mkdir()
    env = dict(os.environ, NTV_DATA_DIR=str(base / "adopt-data"))
    started = time.perf_counter()
    preview = subprocess.run([ntv, "--json", "adopt", "--preview", str(source)], cwd=caller,
                             env=env, capture_output=True, text=True)
    preview_ms = (time.perf_counter() - started) * 1000
    if preview.returncode != 0:
        sys.exit(f"ntv adopt --preview failed ({preview.returncode}): {preview.stderr.strip()}")
    plan = json.loads(preview.stdout)["data"]["plan"]
    execute_ms = run(ntv, env, caller, "--request-id", str(uuid.uuid4()), "adopt", str(source),
                     "--plan", plan, "--preserved-copy", str(copy),
                     "--store", str(base / "adopt-store"))
    return {"adopt_preview_ms": round(preview_ms, 1), "adopt_ms": round(execute_ms, 1)}


# NTV's adoption preview limits: entries (files plus directories), bytes per
# file and captured bytes in total.
ADOPTION_ENTRY_LIMIT = 100_000
ADOPTION_FILE_LIMIT = 128 << 20
ADOPTION_TOTAL_LIMIT = 256 << 20
SMALL_FILE_BYTES = 8 * 32  # an upper bound for the generated small files


def adoptable(name: str) -> bool:
    count, per_dir, large = FIXTURES[name]
    entries = count + -(-count // per_dir) + (1 if large else 0)
    return (entries <= ADOPTION_ENTRY_LIMIT and large <= ADOPTION_FILE_LIMIT
            and count * SMALL_FILE_BYTES + large <= ADOPTION_TOTAL_LIMIT)


def measure(ntv: str, work: Path, name: str, runs: int, adoption: bool) -> dict:
    base = fixture_directory(work, name)
    if base.exists():
        shutil.rmtree(base)
    try:
        return measure_in(ntv, base, name, runs, adoption)
    finally:
        if base.exists():
            shutil.rmtree(base)


def measure_in(ntv: str, base: Path, name: str, runs: int, adoption: bool) -> dict:
    project = base / "project"
    build(project, name)
    env = dict(os.environ, NTV_DATA_DIR=str(base / "data"))
    start_ms = run(ntv, env, project, "start")
    time.sleep(SETTLE_SECONDS)
    first_status_ms = run(ntv, env, project, "status")
    samples = {"status": [], "save": [], "undo": [], "redo": []}
    # 0.6.5+ asks before undo/redo without a terminal unless given --yes.
    helptext = subprocess.run([ntv, "undo", "--help"], env=env, capture_output=True, text=True).stdout
    confirm = ["--yes"] if "--yes" in helptext else []
    for _ in range(runs):
        samples["status"].append(run(ntv, env, project, "status"))
    target = project / "d0000" / "f000000.txt"
    for index in range(runs):
        target.write_text(f"benchmark change {index}\n")
        samples["save"].append(run(ntv, env, project, "save", f"benchmark change {index}"))
        samples["undo"].append(run(ntv, env, project, "undo", *confirm))
        samples["redo"].append(run(ntv, env, project, "redo", *confirm))
    medians = {k: round(statistics.median(v), 1) for k, v in samples.items()}
    adopted = adopt(ntv, base, name) if adoption else {}
    return {
        "fixture": name,
        "start_ms": round(start_ms, 1),
        **adopted,
        "first_status_ms": round(first_status_ms, 1),
        "median_ms": medians,
        "limits_ms": LIMITS[name],
        "runs": runs,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    package = os.environ.get("NTV_PACKAGE")
    default = str(Path(package) / "ntv") if package else shutil.which("ntv") or "ntv"
    parser.add_argument("--ntv", default=default)
    parser.add_argument("--work", type=Path, required=True, help="disk-backed scratch directory")
    parser.add_argument("--fixtures", default="10k,100k,1g")
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--gate", action="store_true", help="fail when a median exceeds its limit")
    parser.add_argument("--adopt", action="store_true", help="also time adoption of each fixture")
    args = parser.parse_args()
    try:
        work = disk_directory(args.work)
    except StorageError as error:
        sys.exit(str(error))
    if work == Path("/") or work == Path.home():
        sys.exit("use a dedicated --work directory")
    load_before = list(os.getloadavg())
    version = subprocess.run([args.ntv, "--version"], capture_output=True, text=True, check=True)
    names = args.fixtures.split(",")
    for name in names:
        fixture_directory(work, name)  # validate every name before deleting anything
        if args.adopt and not adoptable(name):
            sys.exit(f"fixture {name} exceeds adoption's limits ({ADOPTION_ENTRY_LIMIT} entries, "
                     "128 MiB per file, 256 MiB in total); with --adopt use --fixtures 10k,99k")
    records = [measure(args.ntv, work, name, args.runs, args.adopt) for name in names]
    failures = [
        f"{r['fixture']} {command}: {r['median_ms'][command]} ms > {limit} ms"
        for r in records
        for command, limit in r["limits_ms"].items()
        if r["median_ms"][command] > limit
    ]
    print(json.dumps({
        "version": version.stdout.strip(),
        "records": records,
        "gate": "enforced" if args.gate else "reported",
        "failures": failures,
        "hash_workers": os.environ.get("NTV_HASH_WORKERS", "default"),
        "load_average_before": load_before,
        "load_average": list(os.getloadavg()),
        "scope": "one local machine; warm filesystem cache; whole-process wall clock; "
                 "intended for an otherwise idle machine; see the load averages",
    }, indent=2))
    return 1 if args.gate and failures else 0


if __name__ == "__main__":
    sys.exit(main())
