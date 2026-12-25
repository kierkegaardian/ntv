#!/usr/bin/env python3
"""Refresh must never capture or change a rebound/invalid work directory."""
import hashlib
import json
from pathlib import Path
from qualification_support import Project, RECORDS, immutable_hashes, request, run


def rebound():
    p = Project()
    a = p.work()
    (a / ".ntv").rename(p.base / "original-locator")
    foreign = p.base / "foreign-store"
    run(a, "start", "--store", foreign, env=p.env)
    p.write("foreign-only", "foreign preserved bytes", root=a)
    run(a, "save", "foreign data", env=p.env)
    before = {name: (a / name).read_bytes() for name in (".ntv", "edit", "foreign-only")}
    original_history = immutable_hashes(p.store)
    foreign_history = immutable_hashes(foreign)
    p.call("refresh", "task", code=5)
    assert all((a / name).read_bytes() == data for name, data in before.items())
    assert original_history == immutable_hashes(p.store)
    assert foreign_history == immutable_hashes(foreign)
    run(a, "verify", env=p.env)


def interrupted_binding():
    p = Project()
    a = p.work()
    original_locator = (a / ".ntv").read_bytes()
    old_bytes = (a / "edit").read_bytes()
    p.write("edit", "new owner state")
    p.call("save", "advance")
    args = ["refresh", "task", "--request-id", request()]
    p.kill(p.root, args, "journal_prepared")
    changed = json.loads(original_locator)
    changed["project_id"] = request()
    (a / ".ntv").write_text(json.dumps(changed))
    p.call(*args, code=5)
    # In particular, no files may be applied before rejecting the locator.
    assert (a / "edit").read_bytes() == old_bytes
    (a / ".ntv").write_bytes(original_locator)
    result = p.call(*args)
    assert result == p.call(*args)
    assert (a / "edit").read_bytes() == b"new owner state"
    p.call("verify")


def invalid_modes():
    for mode in ("missing", "symlink", "wrong-version"):
        p = Project()
        a = p.work()
        original = (a / ".ntv").read_bytes()
        saved = p.base / "retained-locator"
        saved.write_bytes(original)
        (a / ".ntv").unlink()
        if mode == "symlink":
            (a / ".ntv").symlink_to(saved)
        elif mode == "wrong-version":
            locator = json.loads(original)
            locator["view_version"] += 1
            (a / ".ntv").write_text(json.dumps(locator))
        history = immutable_hashes(p.store)
        p.call("refresh", "task", code=5)
        assert history == immutable_hashes(p.store)
        assert saved.read_bytes() == original


if __name__ == "__main__":
    rebound()
    interrupted_binding()
    invalid_modes()
    print(json.dumps({"suite": "session_bindings", "passed": True, "checks": RECORDS}, indent=2))
