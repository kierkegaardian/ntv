#!/usr/bin/env python3
"""Execute adoption only in new disposable projects; retain all qualification evidence."""
from __future__ import annotations
import argparse
import json
from pathlib import Path
import uuid
from adoption_execution_support import Case, Suite, fingerprint
from test_adoption_execution_edges import edges


def interruptions(suite):
    points = ["adopt_before_input_recheck", "adopt_receipt_written", "start_store_published",
        "start_registry_updated", "adopt_locator_temporary_written", "start_locator_updated",
        "adopt_completion_written"]
    for index, point in enumerate(points):
        c = Case(suite, f"kill-{index}")
        preserved = fingerprint(c.copy)
        git = fingerprint(c.root / ".git")
        c.kill(point)
        if index == 0:
            assert not c.store.exists() and not (c.root / ".ntv").exists()
            (c.root / "file").write_text("different before receipt\n")
            c.execute(code=4)
            (c.root / "file").write_bytes(c.expected["file"])
        else:
            _, record = c.receipt()
            snapshot = record["adoption"]["snapshot_id"]
            (c.root / "file").write_text("later unsaved during retry\n")
            for binary in [suite.binary, suite.legacy]:
                c.run("start", "--store", c.store, "--exclude", "runtime", "--request-id", c.id,
                      cwd=c.root, code=1, binary=binary, unchanged=True)
            c.run(*c.args, "--request-id", str(uuid.uuid4()), code=1 if index == 6 else 5, unchanged=True)
        first = c.execute()
        assert first == c.run(*c.args, "--request-id", c.id, unchanged=True)
        assert first == c.execute(cwd=c.root, unchanged=True)
        assert preserved == fingerprint(c.copy) and git == fingerprint(c.root / ".git")
        assert not list(c.root.glob(".ntv-tmp-*"))
        assert len(list((c.store / "operations").glob("*.json"))) == 1
        if index:
            assert json.loads((c.store / "state.json").read_bytes())["head"] == snapshot
            assert (c.root / "file").read_text() == "later unsaved during retry\n"
        c.restore()
        c.run("verify", cwd=c.root)
        backup = c.base / "native-backup.json"
        c.run("backup", "--output", backup, cwd=c.root)
        c.run("check-backup", backup, cwd=c.root, unchanged=True)


def replay(suite):
    c = Case(suite, "lost-response")
    first = c.execute()
    assert first == c.execute(unchanged=True)
    c.run("share", "file", "--with", "agent", "--read", "--write", cwd=c.root)
    worker = Path(c.run("work", "restricted", "--with", "agent", cwd=c.root)["data"]["work"]["directory"])
    denied = c.execute(cwd=worker, code=1, unchanged=True)
    args = list(c.args)
    args[1] = c.base / "absent"
    assert denied == c.run("--request-id", c.id, *args, cwd=worker, code=1, unchanged=True)
    (c.root / "file").write_text("later saved\n")
    c.run("save", "later change", cwd=c.root)
    (c.root / "file").write_text("later unsaved\n")
    assert first == c.execute(cwd=c.root, unchanged=True)
    c.restore("1")
    c.run("verify", cwd=c.root)


def reciprocal(suite):
    a = Case(suite, "reciprocal-a", suite.base / "shared-data")
    b = Case(suite, "reciprocal-b", suite.base / "shared-data")
    a.execute(); b.execute()
    # Each holds its caller's store before requesting the other's replay lock.
    pa, ra = a.pause("adopt_owner_checked", cwd=b.root)
    pb, rb = b.pause("adopt_owner_checked", cwd=a.root)
    ra.write_text("resume"); rb.write_text("resume")
    for c, process in [(a, pa), (b, pb)]:
        out, err = process.communicate(timeout=15)
        value = json.loads(out)
        assert process.returncode in (0, 5), (out, err)
        if process.returncode == 5:
            assert value["error"]["code"] == "BUSY"
        suite.records.append({"case": c.base.name, "cross_store_retry": True,
                              "exit": process.returncode, "reply": value})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--ntv", type=Path, required=True)
    parser.add_argument("--legacy", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args()
    suite = Suite(args.ntv, args.evidence, args.legacy)
    interruptions(suite)
    replay(suite)
    reciprocal(suite)
    edges(suite)
    suite.report()


if __name__ == "__main__":
    main()
