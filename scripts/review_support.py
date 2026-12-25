"""Helpers for the 0.6.9 review queue and save evidence checks
(test_review_069.py). Disposable projects; fake content and canaries only."""
import json
import os
from pathlib import Path
import subprocess
from qualification_support import BIN, Project, immutable_hashes

# Fake, unique canaries; never real secrets.
CANARY = "FAKE-NTV069-CANARY-7f3d9a"
OUTSIDE_CANARY = "FAKE-NTV069-OUTSIDE-CANARY-41be"
ROLLBACK = os.environ.get("NTV_ROLLBACK_BIN")


def retained_version():
    """The retained release's version (`NTV_ROLLBACK_BIN`)."""
    reply = subprocess.run([ROLLBACK, "--json", "interface"], capture_output=True, text=True,
                           check=True).stdout
    return json.loads(reply)["data"]["release_version"]


def ntv(p, *args, root=None, code=0, binary=None, json_mode=True, stdin=subprocess.DEVNULL):
    """Run ntv; JSON mode returns (parsed, stdout line); text mode the result."""
    argv = [binary or BIN, *(["--json"] if json_mode else []), *map(str, args)]
    result = subprocess.run(argv, cwd=root or p.root, env=p.env, stdin=stdin,
                            capture_output=True, text=True, timeout=120)
    assert code is None or result.returncode == code, (args, result.returncode, result.stdout,
                                                        result.stderr)
    if not json_mode:
        return result
    line = result.stdout.rstrip("\n")
    return json.loads(line), line


def data(p, *args, **kwargs):
    return ntv(p, *args, **kwargs)[0]["data"]


def code_of(p, *args, **kwargs):
    reply, _ = ntv(p, *args, **kwargs)
    return (reply.get("error") or {}).get("code")


def team(legacy=False):
    """An owner project with `secret/` denied to agent `bot`, a fake canary
    in it, and work `task` for bot (model label `model-x`). `legacy`: the
    retained release creates the store (format 4), for checks that hand the
    store to it; 0.7.0 then keeps it format 4."""
    p = Project(start_with=ROLLBACK if legacy and ROLLBACK else None)
    p.write("secret/key.txt", CANARY + "\n")
    p.write("notes.txt", "shared notes\n")
    p.call("save", "owner files")
    p.call("share", ".", "--with", "bot", "--read", "--write", "--principal-type", "agent")
    p.call("share", "secret", "--with", "bot", "--deny", "--read", "--write")
    work = Path(data(p, "work", "new", "fix the notes", "--with", "bot", "--name", "task",
                     "--model", "model-x", "--provider", "provider-y")["work"]["directory"])
    return p, work


def agent_save(p, work, intent, files, attach=(), check=None):
    for name, text in files.items():
        p.write(name, text, root=work)
    args = ["save", intent]
    for a in attach:
        args += ["--attach", a]
    if check:
        args += ["--check", check]
    return data(p, *args, root=work)


def item(p, name="task", root=None):
    return data(p, "review", name, root=root)["work"]


def store_kept(p, before):
    """Every immutable record and object from `before` is still there, unchanged."""
    after = immutable_hashes(p.store)
    missing = {k: v for k, v in before.items() if after.get(k) != v}
    assert not missing, missing
    return after


def texts_of_view(p, root):
    """Everything a view can print about review and history: JSON and text."""
    out = []
    for args in (["status"], ["history"], ["review"], ["review", "--all"], ["work", "list"]):
        out.append(ntv(p, *args, root=root)[1])
        out.append(ntv(p, *args, root=root, json_mode=False).stdout)
    for name in work_names(p, root):
        for args in (["review", name], ["work", "show", name]):
            out.append(ntv(p, *args, root=root)[1])
            out.append(ntv(p, *args, root=root, json_mode=False).stdout)
    return "\n".join(out)


def work_names(p, root):
    return [w["name"] for w in data(p, "work", "list", root=root)["works"]]


def fresh_data_env(p, name):
    """A second NTV data directory (an empty registry) for restores."""
    env = {**p.env, "NTV_DATA_DIR": str(p.base / name)}
    return env


def run_env(env, *args, cwd, binary=None, code=0):
    result = subprocess.run([binary or BIN, "--json", *map(str, args)], cwd=cwd, env=env,
                            capture_output=True, text=True, timeout=120)
    assert result.returncode == code, (args, result.returncode, result.stdout, result.stderr)
    return json.loads(result.stdout)
