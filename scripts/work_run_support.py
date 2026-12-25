"""Helpers for the 0.6.7 `ntv work run` checks (test_work_run.py)."""
import json
import subprocess
from qualification_support import BIN, Project

CANARY = "NTV067-FAKE-CANARY-not-a-secret"


def run(p, *args, cwd=None, code=0, env=None, json_mode=True, **kwargs):
    cmd = [BIN, *(["--json"] if json_mode else []), "work", "run", *map(str, args)]
    result = subprocess.run(cmd, cwd=cwd or p.root, env=env or p.env, capture_output=True,
                            text=True, timeout=120, **kwargs)
    shown = [a if len(a) < 200 else a[:60] + "…" for a in map(str, args)]
    assert result.returncode == code, (shown, result.returncode, result.stdout, result.stderr)
    if not json_mode:
        return result
    reply = json.loads(result.stdout)  # stdout is exactly one JSON object
    assert reply["schema_version"] == 1, reply
    return reply, result.stderr


def setup():
    p = Project()
    task = p.work("task")
    sibling = p.work("other")
    p.call("work", "refresh", "task")  # the second share moved the agent's permissions
    p.write("edit", "sibling's private edit\n", root=sibling)
    (p.base / "canary.txt").write_text(CANARY)
    return p, task, sibling
