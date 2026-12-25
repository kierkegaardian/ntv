#!/usr/bin/env python3
"""Denied namespace boundaries must not disclose hidden canonical names."""
import json
from qualification_support import Project, RECORDS, run
from pathlib import Path


def attempt(present, case):
    p = Project()
    hidden = "container/PRIVATE_CANARY_filename" if case != "implicit" else "PRIVATE_CANARY_filename"
    if present:
        p.write(hidden, "unique fake namespace payload")
        p.call("save", "private fixture")
    if case == "implicit":
        path = hidden.lower()
        p.call("share", path, "--with", "bot", "--read", "--write")
    else:
        p.call("share", "container", "--with", "bot", "--read", "--write")
        p.call("share", hidden, "--with", "bot", "--deny", "--read", "--write")
        path = "container" if case == "ancestor" else hidden.lower()
    a = Path(p.call("work", "task", "--with", "bot")["data"]["work"]["directory"])
    p.write(path, "worker proposal", root=a)
    result = run(a, "save", "namespace probe", code=1, env=p.env)
    assert result["error"]["code"] == "UNAVAILABLE"
    assert hidden not in json.dumps(result) and "unique fake namespace payload" not in json.dumps(result)
    p.call("verify")
    return result


def permitted_edits():
    p = Project()
    p.write("container/old", "old")
    p.call("save", "fixture")
    p.call("share", "container", "--with", "bot", "--read", "--write")
    a = Path(p.call("work", "subtree", "--with", "bot")["data"]["work"]["directory"])
    p.write("container/new/nested", "new child", root=a)
    run(a, "save", "permitted new subtree", env=p.env)
    p.call("share", "container/old", "--with", "exact", "--read", "--write")
    b = Path(p.call("work", "exact-file", "--with", "exact")["data"]["work"]["directory"])
    p.write("container/old", "exact edit", root=b)
    run(b, "save", "permitted exact-file edit", env=p.env)
    p.call("verify")


if __name__ == "__main__":
    for case in ("ancestor", "explicit-alias", "implicit"):
        assert attempt(True, case) == attempt(False, case)
    permitted_edits()
    print(json.dumps({"suite": "namespace_authorization", "passed": True, "checks": RECORDS}, indent=2))
