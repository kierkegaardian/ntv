#!/usr/bin/env python3
"""0.7.1 NTV-018: a work view's denied command reads the same (exit status,
JSON error code and message) whether the owner store is settled, has a
prepared operation pending, or has a damaged journal; over the command line,
`ntv mcp`, the pinned `work run --mcp` broker and `work run --save`, which
must not run its command. The owner then finishes the operation as before.
"""
import json
import os
import tempfile
import subprocess
import time
from pathlib import Path
from qualification_support import BIN, Project
from mcp_support import Client

INIT = {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
    "protocolVersion": "2025-06-18", "capabilities": {},
    "clientInfo": {"name": "test", "version": "1"}}}


def cli(p, work, *args):
    r = subprocess.run([BIN, "--json", *args], cwd=work, env=p.env,
                       capture_output=True, text=True, timeout=60)
    error = json.loads(r.stdout)["error"]
    return r.returncode, error["code"], error["message"]


def mcp(p, work):
    client = Client(work, p.env)
    got = client.tool("save", {"intent": "denied"})["structuredContent"]["error"]
    assert client.close() == 0
    return got["code"], got["message"]


def pinned(p, work, change):
    """The broker starts on a settled store (`work run` is an Inspect command
    the work may run); `change` then sets the owner state the call meets."""
    lines = [INIT, {"jsonrpc": "2.0", "method": "notifications/initialized"},
             {"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
                 "name": "save", "arguments": {"intent": "denied"}}}]
    script = "until [ -f go ]; do sleep 0.1; done; printf '%s\\n' " + " ".join(
        "'" + json.dumps(m) + "'" for m in lines) + " | ntv mcp --connect"
    env = {**p.env, "PATH": f"{Path(BIN).parent}:{p.env['PATH']}"}
    process = subprocess.Popen([BIN, "work", "run", "task", "--mcp", "--", "sh", "-c", script],
                               cwd=work, env=env, stdout=subprocess.PIPE,
                               stderr=subprocess.PIPE, text=True)
    time.sleep(3)
    assert process.poll() is None, process.communicate()
    change()
    (work / "go").write_text("")
    out, err = process.communicate(timeout=120)
    (work / "go").unlink()
    for line in (out + err).splitlines():
        if line.startswith("{") and '"id":2' in line.replace(" ", ""):
            error = json.loads(line)["result"]["structuredContent"]["error"]
            return error["code"], error["message"]
    raise AssertionError(err)


def run_save(p, work, name="task"):
    marker = work / "ran"
    code = cli(p, work, "work", "run", name, "--save", "after", "--",
               "sh", "-c", "touch ran")
    assert not marker.exists(), "the command ran although its save is not permitted"
    return code


def observe(p, work, saver):
    return {"saver_run": run_save(p, saver, "saver"),"undo": cli(p, work, "undo", "--yes"), "save": cli(p, work, "save", "denied"),
            "mcp": mcp(p, work), "run": run_save(p, work)}


def legacy():
    """A format-1 store written by retained 0.1.0 (`NTV_V0_BIN`, required):
    its work view has no command capabilities, yet owner-only and write
    commands are refused alike with or without a journal (round 3). Any
    journal file makes the store pending, so a malformed one stands for both."""
    old = os.environ["NTV_V0_BIN"]
    p = Project.__new__(Project)
    p.temp = tempfile.TemporaryDirectory(prefix="ntv071-legacy-")
    p.base = Path(p.temp.name)
    p.root, p.store = p.base / "p", p.base / "store"
    p.root.mkdir()
    p.env = {**os.environ, "NTV_DATA_DIR": str(p.base / "data")}
    (p.root / "a.txt").write_text("a\n")
    for args in (["start", "--store", p.store], ["share", "a.txt", "--with", "bot", "--read",
                 "--write"], ["work", "one", "--with", "bot"]):
        subprocess.run([old, *map(str, args)], cwd=p.root, env=p.env, check=True,
                       capture_output=True, timeout=120)
    assert json.loads((p.store / "project.json").read_text())["format"] == 1
    work = next((p.base / "data" / "views").glob("*/*"))
    (work / "a.txt").write_text("changed\n")

    def seen():
        marker = work / "ran"
        got = [cli(p, work, "admin", "upgrade", "--store", str(p.store)),
               cli(p, work, "save", "legacy"), cli(p, work, "undo", "--yes"),
               cli(p, work, "work", "run", "one", "--save", "s", "--", "touch", "ran"),
               cli(p, work, "work", "run", "one", "--", "touch", "ran"),
               cli(p, work, "review"),
               cli(p, work, "artifact", "--to", str(p.base / "artifact")),
               cli(p, work, "export-git", str(p.base / "git")),
               cli(p, work, "restore", "--to", str(p.base / "restored"))]
        assert not marker.exists()
        assert not any((p.base / d).exists() for d in ("artifact", "git", "restored"))
        return got
    settled = seen()
    assert [c for _, c, _ in settled] == ["UNAVAILABLE"] + ["UPGRADE_REQUIRED"] * 8, settled
    # Reads still work on a legacy store (and, authorized, may see a journal).
    assert subprocess.run([BIN, "--json", "status"], cwd=work, env=p.env,
                          capture_output=True, timeout=60).returncode == 0
    journal = p.store / "transaction.json"
    journal.write_bytes(b"{not a journal")
    assert seen() == settled
    assert journal.read_bytes() == b"{not a journal"
    journal.unlink()


def fault_hooks():
    out = subprocess.run([BIN, "--json", "interface"], capture_output=True, text=True,
                         timeout=60, check=True).stdout
    return json.loads(out)["data"]["build"]["development_fault_hooks"]


def main():
    legacy()
    # A release build has no fault hooks to stop an operation mid-way: any
    # journal file makes the store pending, so a malformed one stands in and
    # the owner removes it instead of resuming (development gates cover both).
    hooks = fault_hooks()
    p = Project()
    work = p.work("task", operations=["inspect"])
    # A second work of the same agent that may save but not inspect: `work
    # run --save` needs both (round 2).
    p.call("capabilities", "bot", "--set", "inspect,save")
    scope = p.base / "saver-scope.json"
    scope.write_text(json.dumps({"format": 1, "operations": ["save"], "rules": [
        {"path": "edit", "effect": "allow", "read": True, "write": True}]}))
    saver = Path(p.call("work", "saver", "--with", "bot", "--scope-file", scope)
                 ["data"]["work"]["directory"])
    p.call("work", "refresh", "task")
    p.write("edit", "changed\n")
    p.call("save", "owner change")
    journal = p.store / "transaction.json"

    def pending():
        if not hooks:
            journal.write_bytes(b"{prepared stand-in")
            return
        pending.count = getattr(pending, "count", 0) + 1
        p.write("edit", f"owner change {pending.count}\n")
        p.call("save", f"owner change {pending.count}")
        p.kill(p.root, ["undo", "--yes"], "journal_prepared")
        assert journal.exists()

    def damage():
        journal.write_bytes(b"{not a journal")

    def settle(prepared):
        if not hooks:
            p.call("status", code=5)
            journal.unlink()
            return
        journal.write_bytes(prepared)
        p.call("status", code=5)
        p.call("resume")
        assert not journal.exists()

    settled = observe(p, work, saver)
    settled_pinned = pinned(p, work, lambda: None)
    assert settled["undo"][1] == settled["saver_run"][1] == "OPERATION_DENIED", settled
    assert settled["mcp"][0] == settled_pinned[0] == "OPERATION_DENIED", settled

    assert pinned(p, work, pending) == settled_pinned
    prepared = journal.read_bytes()
    assert observe(p, work, saver) == settled
    assert journal.read_bytes() == prepared
    damage()
    assert observe(p, work, saver) == settled
    assert journal.read_bytes() == b"{not a journal"
    # An authorized work command still learns of it, as before.
    assert cli(p, work, "status")[1] == "RECOVERY_PENDING"
    # The owner's own commands still finish the interrupted operation.
    settle(prepared)

    second = []
    assert pinned(p, work, lambda: (pending(), second.append(journal.read_bytes()),
                                    damage())) == settled_pinned
    assert journal.read_bytes() == b"{not a journal"
    settle(second[0])
    assert observe(p, work, saver) == settled
    print("authorization order: settled, pending and damaged states indistinguishable")


if __name__ == "__main__":
    main()
