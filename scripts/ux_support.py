"""Helpers for the 0.6.5 everyday-vocabulary regressions (test_ux_065.py)."""
import hashlib
import os
from pathlib import Path
import re
import subprocess
from qualification_support import BIN, Project

# Internal terms that ordinary output and help must not use (JSON keeps them).
RETIRED = re.compile(
    r"\b(state|snapshot|view|principal|assignment|session|projection|custody)s?\b", re.I)
UUID = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")
SEEN = []  # every human output checked by plain()


def human(p, *args, cwd=None, code=0, stdin=subprocess.DEVNULL):
    """Run without --json (no terminal); return stdout + stderr."""
    result = subprocess.run([BIN, *map(str, args)], cwd=cwd or p.root, env=p.env,
                            stdin=stdin, capture_output=True, text=True, timeout=60)
    assert result.returncode == code, (args, result.returncode, result.stdout, result.stderr)
    return plain(result.stdout + result.stderr, args)


def plain(text, args=()):
    """Ordinary output uses the everyday vocabulary and hides IDs.

    Absolute paths are data, not wording: work directories live under
    `<data dir>/views/<id>/`, so they are left out of the check."""
    text = re.sub(r"(?<![\w.])/\S+", "PATH", text)
    wording = text
    if args and args[0] == "export-git":
        wording = wording.replace("snapshot of the current saved files", "copy")
        wording = wording.replace("snapshot of the saved files you may see", "copy")
    found = RETIRED.search(wording)
    assert not found, (args, found.group(0), text)
    assert not UUID.search(text), (args, text)
    SEEN.append(args)
    return text


def on_terminal(p, answer, *args, cwd=None):
    """Run with a pseudo-terminal as stdin and type `answer` at the prompt."""
    leader, follower = os.openpty()
    try:
        process = subprocess.Popen([BIN, *map(str, args)], cwd=cwd or p.root, env=p.env,
                                   stdin=follower, stdout=subprocess.PIPE,
                                   stderr=subprocess.PIPE, text=True)
        os.write(leader, answer.encode() + b"\n")
        out, err = process.communicate(timeout=60)
    finally:
        os.close(leader)
        os.close(follower)
    return process.returncode, plain(out + err, args)


def fingerprint(*roots):
    """Content, mode and name digest of whole trees (store, project, data)."""
    digest = hashlib.sha256()
    for root in roots:
        for path in sorted(Path(root).rglob("*")):
            if "stat-cache" in path.parts:
                continue  # rebuildable speed-up, rewritten by reads
            digest.update(str(path.relative_to(root)).encode())
            info = path.lstat()
            digest.update(oct(info.st_mode).encode())
            if path.is_file() and not path.is_symlink():
                digest.update(path.read_bytes())
    return digest.hexdigest()


def tree(p):
    return fingerprint(p.root, p.store, p.base / "data")


def help_pages():
    """`--help` for the top level and every visible command, recursively."""
    import json
    info = json.loads(subprocess.run([BIN, "--json", "interface"], capture_output=True,
                                     text=True, check=True).stdout)["data"]["syntax"]
    pages = [[]]

    def walk(node, path):
        for child in node["commands"]:
            if not child["hidden"] and child["name"] != "help":
                pages.append(path + [child["name"]])
                walk(child, path + [child["name"]])
    walk(info, [])
    return pages


def project(*saves):
    """A disposable project with these (description, a.txt contents) saves."""
    p = Project()
    for name, text in saves:
        p.write("a.txt", text)
        p.call("save", name)
    return p
