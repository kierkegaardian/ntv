"""Disposable CLI qualification helpers; all command responses are JSON."""
import base64
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import time
import uuid

BIN = os.environ.get("NTV_BIN", "/tmp/ntv-implementation-20260904/build/debug/ntv")
RECORDS = []


def run(root, *args, code=0, env=None):
    started = time.monotonic()
    result = subprocess.run([BIN, "--json", *map(str, args)], cwd=root,
                            env=env, capture_output=True, text=True, timeout=30)
    try:
        reply = json.loads(result.stdout)
    except ValueError as error:
        raise AssertionError((args, result.returncode, result.stdout, result.stderr)) from error
    assert result.returncode == code, (args, result.returncode, reply, result.stderr)
    assert reply["schema_version"] == 1 and "data" in reply and "error" in reply
    RECORDS.append({"command": args[0], "exit": code,
                    "elapsed_seconds": time.monotonic() - started})
    return reply


class Project:
    def __init__(self, start_with=None):
        """`start_with`: another binary to create the store (for example a
        retained release, so the store keeps that release's format)."""
        self.temp = tempfile.TemporaryDirectory(prefix="ntv-qualification-")
        self.base = Path(self.temp.name)
        self.root = self.base / "project"
        self.root.mkdir()
        self.store = self.base / "store"
        self.env = {**os.environ, "NTV_DATA_DIR": str(self.base / "data")}
        self.write("edit", "one\ntwo\nthree\nfour\nfive\n")
        if start_with:
            subprocess.run([start_with, "--json", "start", "--store", self.store], cwd=self.root,
                           env=self.env, capture_output=True, text=True, timeout=60, check=True)
        else:
            self.call("start", "--store", self.store)

    def write(self, path, value, root=None):
        path = (root or self.root) / path
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(value.encode() if isinstance(value, str) else value)

    def call(self, *args, **kwargs):
        return run(self.root, *args, env=self.env, **kwargs)

    def work(self, name="task", operations=None):
        self.call("share", "edit", "--with", "bot", "--read", "--write")
        options = []
        if operations is not None:
            self.call("capabilities", "bot", "--set", ",".join(operations))
            scope = self.base / f"{name}-scope.json"
            scope.write_text(json.dumps({"format": 1, "operations": operations,
                "rules": [{"path":"edit","effect":"allow","read":True,"write":True}]}))
            options = ["--scope-file", scope]
        return Path(self.call("work", name, "--with", "bot", *options)["data"]["work"]["directory"])

    def kill(self, root, args, phase, occurrence=1):
        ready = self.base / "ready"
        ready.unlink(missing_ok=True)
        env = {**self.env, "NTV_TEST_PAUSE_AT": phase, "NTV_TEST_READY_FILE": str(ready),
               "NTV_TEST_PAUSE_OCCURRENCE": str(occurrence)}
        process = subprocess.Popen([BIN, "--json", *map(str,args)], cwd=root, env=env,
                                   stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        deadline = time.monotonic() + 15
        while not ready.exists():
            assert process.poll() is None, process.communicate()
            assert time.monotonic() < deadline, phase
            time.sleep(.01)
        process.kill()
        process.communicate(timeout=5)
        RECORDS.append({"phase": phase, "occurrence": occurrence, "signal": "SIGKILL"})


def request():
    return str(uuid.uuid4())


def immutable_hashes(store):
    return {str(p.relative_to(store)): hashlib.sha256(p.read_bytes()).hexdigest()
            for directory in ("objects", "manifests", "trees", "snapshots", "operations")
            for p in (store/directory).rglob("*") if p.is_file()}


def manifest_entries(store, digest):
    """The saved file list a manifest digest names: a flat list (format 1-4
    history) or a format 5 root document whose folder nodes are in `trees/`."""
    document = json.loads((Path(store) / "manifests" / f"{digest}.json").read_text())
    if "entries" in document:
        return document["entries"]
    found = []

    def walk(tree, prefix):
        node = json.loads((Path(store) / "trees" / f"{tree}.json").read_text())
        for entry in node["entries"]:
            path = f"{prefix}{entry['name']}"
            if "tree" in entry:
                walk(entry["tree"], path + "/")
            else:
                found.append({"path": path, **{k: v for k, v in entry.items() if k != "name"}})
    walk(document["tree"], "")
    return sorted(found, key=lambda e: e["path"])


def head_entries(store):
    """`manifest_entries` of the current owner save."""
    store = Path(store)
    head = json.loads((store / "state.json").read_text())["head"]
    digest = json.loads((store / "snapshots" / f"{head}.json").read_text())["manifest"]
    return manifest_entries(store, digest)
