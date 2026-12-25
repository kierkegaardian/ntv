#!/usr/bin/env python3
"""Sync copies of live projects between two scratch data directories through a
real place, before the projects themselves are switched on.

Each copy comes from `ntv backup --pre-upgrade`, which records nothing in the
live history. Every folder at PLACE/NAME must not exist yet; it is left there.

    rehearse_sync.py --binary NTV --work NEW_DIR --place HOST:FOLDER
        [--ssh PROGRAM] --project NAME=DIR[=NTV_DATA_DIR] ...
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import time


def call(binary, cwd, data, *args):
    env = {**os.environ, "NTV_DATA_DIR": str(data)}
    started = time.monotonic()
    result = subprocess.run([str(binary), "--json", *map(str, args)], cwd=cwd, env=env,
                            stdin=subprocess.DEVNULL, capture_output=True, text=True)
    if result.returncode != 0:
        raise SystemExit(f"{args} in {cwd}: {result.stdout}{result.stderr}")
    return json.loads(result.stdout)["data"], time.monotonic() - started


def tree(root, modes=0o777):
    return {str(p.relative_to(root)): (hashlib.sha256(p.read_bytes()).hexdigest(),
                                       p.stat().st_mode & modes)
            for p in root.rglob("*") if p.is_file() and p.name != ".ntv"}


def rehearse(binary, name, live, data, work, place, extra):
    base = work / name
    base.mkdir(parents=True)
    bundle = base / "history.ntvb"
    call("ntv", live, data, "backup", "--pre-upgrade", "--output", bundle)
    a, b = base / "a", base / "b"
    a.mkdir()
    b.mkdir()
    restored, _ = call(binary, a, a / "data", "admin", "backup", "restore", bundle,
                       "--store", a / "store")
    call(binary, a, a / "data", "admin", "recover", restored["project_id"], "--to", a / "p")
    here = (binary, a / "p", a / "data")
    there = (binary, b / "p", b / "data")
    records = len(call(*here, "history")[0]["history"])
    sent, send_time = call(*here, "sync", "--to", f"{place}/{name}", *extra)
    got, get_time = call(binary, b, b / "data", "sync", "get", f"{place}/{name}", b / "p", *extra)

    # Format 4 records only whether a file can be run.
    history_format = json.loads((a / "store" / "project.json").read_text())["format"]
    modes = 0o777 if history_format >= 5 else 0o100

    def same(step):
        if tree(a / "p", modes) != tree(b / "p", modes):
            raise SystemExit(f"{name}: files differ after {step}")
        for side in (here, there):
            if call(*side, "status")[0]["changes"]:
                raise SystemExit(f"{name}: unsaved changes after {step}")
            call(*side, "admin", "verify")

    same("get")
    first = next(path for path, (_, mode) in sorted(tree(b / "p").items()) if mode & 0o200)
    with (b / "p" / first).open("ab") as file:
        file.write(b"\nrehearsal\n")
    (b / "p" / "rehearsal").mkdir()
    (b / "p" / "rehearsal" / "new.txt").write_text("new\n")
    call(*there, "save", "rehearsal: changed on the second copy")
    call(*there, "sync")
    received, receive_time = call(*here, "sync")
    if [s["changed"] for s in received["received"]] != [2]:
        raise SystemExit(f"{name}: unexpected {received}")
    same("a save on the second copy")
    call(*here, "undo", "--yes")
    call(*here, "sync")
    call(*there, "sync")
    same("undo on the first copy")
    if (b / "p" / "rehearsal" / "new.txt").exists():
        raise SystemExit(f"{name}: undo did not travel")
    print(json.dumps({"project": name, "format": history_format, "history_records": records, "saves_sent": len(sent["sent"]),
                      "files": got["files"], "send_seconds": round(send_time, 2),
                      "get_seconds": round(get_time, 2),
                      "receive_seconds": round(receive_time, 2)}), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--work", type=Path, required=True)
    parser.add_argument("--place", required=True)
    parser.add_argument("--ssh")
    parser.add_argument("--project", action="append", required=True)
    args = parser.parse_args()
    extra = ["--ssh", args.ssh] if args.ssh else []
    default = Path.home() / ".local/share/ntv"
    for text in args.project:
        name, live, *data = text.split("=")
        rehearse(args.binary.resolve(), name, Path(live), Path(data[0]) if data else default,
                 args.work.resolve(), args.place, extra)
    print("PASS rehearse_sync")


if __name__ == "__main__":
    main()
