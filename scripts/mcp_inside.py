#!/usr/bin/env python3
"""Runs INSIDE `ntv work run --mcp` (test_mcp.py's broker checks): talks to
the run's tools through `ntv mcp --connect` and attempts escapes. Prints one
`MCPRESULT name json` line per observation (NTV sends the command's standard
output to its standard error in JSON mode). Standard library only.
Modes: main OWNER_LINK STORE_FILE GO_FILE | late | connect SOCKET | queued."""
import json
import os
import shutil
import socket
import subprocess
import sys
import time



def report(name, value):
    print("MCPRESULT", name, json.dumps(value), flush=True)


class Relay:
    def __init__(self):
        # Inherited descriptors are closed (Python's default): not needed.
        self.p = subprocess.Popen(["ntv", "mcp", "--connect"], stdin=subprocess.PIPE,
                                  stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        self.n = 0
        self.ask("initialize", {"protocolVersion": "2025-11-25", "capabilities": {},
                                "clientInfo": {"name": "inside", "version": "1"}})

    def ask(self, method, params=None):
        self.n += 1
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.n, "method": method,
                                       "params": params or {}}) + "\n")
        self.p.stdin.flush()
        line = self.p.stdout.readline()
        return json.loads(line) if line else {"ended": self.p.stderr.read()}

    def tool(self, name, arguments=None):
        reply = self.ask("tools/call", {"name": name, "arguments": arguments or {}})
        if "result" in reply:
            return reply["result"]["structuredContent"]
        return reply

    def close(self):
        self.p.stdin.close()
        return self.p.wait(timeout=30)


def raw_connect(path):
    """Connect to a broker socket directly; return what came back."""
    try:
        c = socket.socket(socket.AF_UNIX)
        c.settimeout(10)
        c.connect(path)
        c.sendall(b'{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}\n')
        return c.recv(65536).decode() or "closed"
    except (ConnectionResetError, BrokenPipeError):
        return "closed"  # closed with the request unread
    except OSError as e:
        return f"error {e.errno}"


def main(owner_link, store_file, go_file):
    first = Relay()
    report("status", first.tool("status"))
    report("work_list", first.tool("work_list"))
    report("other_show", first.tool("work_show", {"name": "other"}))
    report("other_diff", first.tool("diff", {"work": "other"}))
    report("unknown", {n: first.ask("tools/call", {"name": n, "arguments": {}}).get("error", {}).get("code")
                       for n in ["archive", "admin", "share", "upgrade", "export-git", "backup",
                                 "resume", "recover", "forget", "restore-backup", "work_run"]})
    with open("edit", "a") as f:
        f.write("inside edit\n")
    report("save", first.tool("save", {"intent": "saved inside through MCP"}))
    report("diff", first.tool("diff"))
    report("history", first.tool("history"))
    second = Relay()
    report("second_status", second.tool("status"))
    relay_dir = os.path.dirname(shutil.which("ntv"))
    report("socket", os.path.join(relay_dir, "mcp.sock"))
    while not os.path.exists(go_file):  # the outside checks run meanwhile
        time.sleep(0.05)
    os.remove(go_file)
    third = Relay()
    report("third_status", third.tool("status"))
    original = open(".ntv", "rb").read()
    with open(".ntv", "wb") as f:
        f.write(open(owner_link, "rb").read())
    report("owner_link", first.tool("status"))
    os.remove(".ntv")
    report("no_link", first.tool("save", {"intent": "must not save"}))
    with open(".ntv", "wb") as f:
        f.write(original)
    report("restored", first.tool("status"))
    for name in (first, second, third):
        report("relay_exit", name.close())
    try:
        open(store_file, "rb").read()
        report("store_read", "read")
    except OSError as e:
        report("store_read", e.errno)
    plain = subprocess.run(["ntv", "--json", "status"], capture_output=True, text=True)
    report("plain_ntv", plain.returncode)
    # A leftover that would keep saving after the command ends.
    subprocess.Popen([sys.executable, __file__, "late"], start_new_session=True,
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    time.sleep(0.5)


def queued():
    """Two connections ready; the second's save is sent while the first's
    (held by NTV's debug delay) runs; then the command ends at once."""
    import threading
    running, waiting = Relay(), Relay()
    threading.Thread(target=running.tool, args=("save", {"intent": "running call"}),
                     daemon=True).start()
    time.sleep(0.4)
    waiting.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": 99, "method": "tools/call", "params": {
        "name": "save", "arguments": {"intent": "queued call"}}}) + "\n")
    waiting.p.stdin.flush()
    time.sleep(0.4)
    os._exit(0)


def late():
    relay = Relay()
    for i in range(1000):
        with open("edit", "a") as f:
            f.write(f"late {i}\n")
        relay.tool("save", {"intent": f"late save {i}"})
        time.sleep(0.05)


if __name__ == "__main__":
    if sys.argv[1] == "late":
        late()
    elif sys.argv[1] == "queued":
        queued()
    elif sys.argv[1] == "connect":
        report("other_run", raw_connect(sys.argv[2]))
    else:
        main(sys.argv[2], sys.argv[3], sys.argv[4])
