"""0.6.8 `ntv work run --mcp` broker checks (part of test_mcp.py): tools for
that one work only, reached from inside the sandbox through `ntv mcp
--connect`; no other work, no owner view, no administration; connections
from outside the run (an unconfined process, another work's sandboxed run)
refused; a changed link refused; nothing served after the run; 0.6.7
protections kept."""
import json
from pathlib import Path
import shutil
import socket
import subprocess
import time
from qualification_support import BIN, immutable_hashes
from stat_cache_support import fault_hooks
from mcp_support import Client, cli
from work_run_support import run, setup

INSIDE = Path(__file__).with_name("mcp_inside.py")


def observations(stderr):
    seen = {}
    for line in stderr.splitlines():
        if line.startswith("MCPRESULT "):
            _, name, value = line.split(" ", 2)
            seen.setdefault(name, []).append(json.loads(value))
    return {k: v[0] if len(v) == 1 else v for k, v in seen.items()}


def failure_code(result):
    return (result.get("error") or {}).get("code")


def outside_connect(path):
    """An unconfined process (this test) connecting to the run's socket."""
    c = socket.socket(socket.AF_UNIX)
    c.settimeout(10)
    c.connect(path)
    try:
        c.sendall(b'{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}\n')
        return c.recv(65536) or "closed"
    except (ConnectionResetError, BrokenPipeError):
        # Closed with our request unread, or before we could send it (the
        # broker refuses a peer that is not of its run as soon as it accepts).
        return "closed"


def serves_only_its_work():
    p, task, sibling = setup()
    client_dir = p.base / "client"  # holds no NTV data: grantable with --read
    client_dir.mkdir()
    shutil.copy(INSIDE, client_dir / "mcp_inside.py")
    shutil.copy(p.root / ".ntv", client_dir / "owner-link")  # worst case: a copy of the owner's link
    store_file = p.store / "project.json"
    before_status = cli(p, "status", root=task)[2]
    owner_before = {x.name: x.read_bytes() for x in p.root.iterdir() if x.is_file()}
    sibling_before = {x.name: x.read_bytes() for x in sibling.iterdir() if x.is_file()}
    go = task / "mcp-go"
    process = subprocess.Popen([BIN, "--json", "work", "run", "task", "--mcp", "--save", "final save",
                                "--read", client_dir, "--", "python3", client_dir / "mcp_inside.py",
                                "main", client_dir / "owner-link", store_file, go],
                               cwd=p.root, env=p.env, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                               text=True)
    lines = []
    while not any(line.startswith("MCPRESULT socket ") for line in lines):
        line = process.stderr.readline()
        assert line, (lines, process.communicate())
        lines.append(line)
    sock = json.loads(lines[-1].split(" ", 2)[2])
    # Not a process of the run: closed without an answer.
    assert outside_connect(sock) == "closed"
    # Another work's sandboxed run, even granted the run's TMPDIR, is refused.
    other, other_err = run(p, "other", "--write", str(Path(sock).parent.parent), "--read", client_dir,
                           "--", "python3", client_dir / "mcp_inside.py", "connect", sock)
    assert observations(other_err)["other_run"] == "closed", other_err
    go.write_text("go")
    out, rest = process.communicate(timeout=120)
    assert process.returncode == 0, (out, rest)
    reply, stderr = json.loads(out), "".join(lines) + rest
    seen = observations(stderr)
    assert seen["status"] == before_status, (seen["status"], before_status)  # the work's own view
    works = seen["work_list"]["data"]["works"]
    assert [w["name"] for w in works] == ["task"], works
    for key in ("other_show", "other_diff"):
        assert failure_code(seen[key]) == "INVALID_ARGUMENTS" and "only the work `task`" in seen[key]["error"]["message"]
    assert set(seen["unknown"].values()) == {-32602}, seen["unknown"]
    assert seen["save"]["outcome"] == "completed" and seen["save"]["data"]["changed"] == 1
    assert seen["diff"]["outcome"] == "completed" and seen["history"]["outcome"] == "completed"
    assert seen["second_status"]["outcome"] == "completed"
    assert seen["third_status"]["outcome"] == "completed"  # refused outsiders left it serving
    assert failure_code(seen["owner_link"]) == "INVALID_BINDING", seen["owner_link"]
    assert failure_code(seen["no_link"]) == "INVALID_BINDING", seen["no_link"]
    assert seen["restored"]["outcome"] == "completed"
    assert seen["relay_exit"] == [0, 0, 0]
    assert seen["store_read"] == 13 and seen["plain_ntv"] != 0  # 0.6.7: store unreachable
    assert reply["outcome"] == "completed" and reply["data"]["exit_code"] == 0, reply
    # 8 calls reach the broker in order (refusals before the gate do not
    # count); the leftover saver adds a timing-dependent number more.
    assert reply["data"]["mcp"]["connections"] >= 4 and reply["data"]["mcp"]["calls"] >= 8, reply
    history = cli(p, "history", "--limit", "1000", root=task)[2]["data"]["history"]
    inside = [h for h in history if h["intent"] == "saved inside through MCP"]
    assert inside and inside[0]["actor"] == "bot", inside  # as the work's agent, never the owner
    assert not any(h["intent"] == "must not save" for h in history)
    # Nothing is served after the run: the leftover saver was stopped with it.
    time.sleep(1.0)
    later = cli(p, "history", "--limit", "1000", root=task)[2]["data"]["history"]
    assert later == history, "a save happened after the run ended"
    owner_history = cli(p, "history", "--limit", "1000")[2]["data"]["history"]
    agent_saves = [h for h in owner_history if "inside" in h["intent"] or "late save" in h["intent"]]
    assert agent_saves and all(h["actor"] == "bot" for h in agent_saves), agent_saves
    assert {x.name: x.read_bytes() for x in p.root.iterdir() if x.is_file()} == owner_before
    assert {x.name: x.read_bytes() for x in sibling.iterdir() if x.is_file()} == sibling_before
    return p, task


def relay_needs_a_broker():
    p, task, _ = setup()
    outside = subprocess.run([BIN, "mcp", "--connect"], cwd=p.root, env=p.env, input="",
                             capture_output=True, text=True, timeout=30)
    assert outside.returncode == 1 and "ntv work run --mcp" in outside.stderr, outside
    # In a run without --mcp there is no relay copy and no broker.
    # A copy outside NTV's data locations (an installed binary may lie in one).
    copy = p.base / "relay-bin"
    copy.mkdir()
    binary = copy / "ntv"
    shutil.copy(BIN, binary)
    reply, stderr = run(p, "task", "--read", copy, "--", "sh", "-c",
                        f"'{binary}' mcp --connect </dev/null; echo relay=$?")
    assert "relay=1" in stderr and "mcp" not in reply["data"], (reply, stderr)
    # With --mcp a client that closes inherited descriptors still connects.
    init = json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                       "params": {"protocolVersion": "2025-11-25", "capabilities": {},
                                  "clientInfo": {"name": "py", "version": "1"}}})
    script = ("import subprocess;r=subprocess.run(['ntv','mcp','--connect'],capture_output=True,"
              f"input={init + chr(10)!r},text=True,close_fds=True);"
              "print('relay=%d %s' % (r.returncode, r.stdout.strip()))")
    reply, stderr = run(p, "task", "--mcp", "--", "python3", "-c", script)
    assert "relay=0" in stderr and '"protocolVersion":"2025-11-25"' in stderr, stderr
    assert reply["data"]["mcp"] == {"connections": 1, "calls": 0}, reply


def save_after_tools_and_store_unchanged_by_refusals():
    p, task, _ = setup()
    hashes = immutable_hashes(p.store)
    script = ("printf '%s\\n' "
              "'{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{},\"clientInfo\":{\"name\":\"sh\",\"version\":\"1\"}}}' "
              "'{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"upgrade\"}}' "
              "'{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"name\":\"work_refresh\",\"arguments\":{\"name\":\"other\"}}}' "
              "| ntv mcp --connect")
    reply, stderr = run(p, "task", "--mcp", "--", "sh", "-c", script)
    assert '"code":-32602' in stderr and "only the work" in stderr, stderr
    assert immutable_hashes(p.store) == hashes  # refusals wrote nothing
    # The link NTV itself moved by a save through MCP still allows --save.
    script = ("echo more >> edit; printf '%s\\n' "
              "'{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{},\"clientInfo\":{\"name\":\"sh\",\"version\":\"1\"}}}' "
              "'{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{\"name\":\"save\",\"arguments\":{\"intent\":\"mid-run\"}}}' "
              "| ntv mcp --connect >/dev/null; echo again >> edit")
    reply, _ = run(p, "task", "--mcp", "--save", "end of run", "--", "sh", "-c", script)
    assert reply["data"]["saved"] is True and reply["data"]["changed"] == 1, reply
    intents = [h["intent"] for h in cli(p, "history", root=task)[2]["data"]["history"]]
    assert intents[-2:] == ["mid-run", "end of run"], intents
    # Plain `ntv mcp` in the work directory gives the same work view.
    client = Client(task, p.env)
    assert client.tool("status")["structuredContent"] == cli(p, "status", root=task)[2]
    assert client.close() == 0


INIT = ("'{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":"
        "\"2025-11-25\",\"capabilities\":{},\"clientInfo\":{\"name\":\"sh\",\"version\":\"1\"}}}'")


def tool_line(i, name, arguments):
    return "'" + json.dumps({"jsonrpc": "2.0", "id": i, "method": "tools/call",
                             "params": {"name": name, "arguments": arguments}}) + "'"


def ends_with_a_call_in_progress():
    """Debug builds: the run ends while a slow call holds the broker; NTV
    waits for it, then closes the broker before its own save."""
    p, task, _ = setup()
    env = {**p.env, "NTV_TEST_MCP_DELAY_MS": "1500"}
    script = (f"echo slow >> edit; (printf '%s\\n' {INIT} {tool_line(2, 'save', {'intent': 'slow save'})}"
              " | ntv mcp --connect >/dev/null &) ; sleep 0.5; exit 0")
    reply, _ = run(p, "task", "--mcp", "--save", "after the slow call", "--", "sh", "-c", script, env=env)
    assert reply["outcome"] == "completed" and reply["data"]["mcp"]["calls"] == 1, reply
    intents = [h["intent"] for h in cli(p, "history", root=task)[2]["data"]["history"]]
    assert intents[-1] == "slow save", intents  # finished before the end-of-run save (nothing left)


def link_changed_during_a_call():
    """Debug builds: a link rewritten while a call runs is never adopted; the
    end-of-run save refuses it."""
    p, task, _ = setup()
    env = {**p.env, "NTV_TEST_MCP_DELAY_MS": "1500"}
    forged = json.loads((task / ".ntv").read_text())
    forged.pop("view_version")
    script = (f"echo edit >> edit; (printf '%s\\n' {INIT} {tool_line(2, 'status', {})}"
              " | ntv mcp --connect >/dev/null &) ; sleep 0.5; printf '%s' '" + json.dumps(forged) +
              "' > .ntv; sleep 2; exit 0")
    reply, _ = run(p, "task", "--mcp", "--save", "must not save", "--", "sh", "-c", script,
                   env=env, code=1)
    assert reply["error"]["code"] == "RUN_NOT_SAVED" and ".ntv" in reply["error"]["message"], reply


def queued_call_refused_at_the_end():
    """Debug builds: a call already waiting while a slow call holds the
    broker when the run ends is refused, never run after the run."""
    p, task, _ = setup()
    client_dir = p.base / "client"
    client_dir.mkdir()
    shutil.copy(INSIDE, client_dir / "mcp_inside.py")
    # NTV waits 2.5 s after setting the flag: the waiting call gets its turn
    # when the running one ends (1.5 s) and must be refused by the flag.
    env = {**p.env, "NTV_TEST_MCP_DELAY_MS": "1500", "NTV_TEST_MCP_FINISH_DELAY_MS": "2500"}
    (task / "edit").write_text("changed before the run\n")
    reply, _ = run(p, "task", "--mcp", "--read", client_dir, "--", "python3",
                   client_dir / "mcp_inside.py", "queued", env=env)
    assert reply["data"]["mcp"] == {"connections": 2, "calls": 1}, reply


def link_forged_between_discovery_reads():
    """Debug builds: a link rewritten between pinned discovery's two reads
    (same view, another project) makes the save fail with nothing written."""
    p, task, _ = setup()
    sync = p.base / "sync"
    sync.mkdir()
    env = {**p.env, "NTV_TEST_PAUSE_AT": "pinned_discovery_reread",
           "NTV_TEST_READY_FILE": str(sync / "ready"), "NTV_TEST_RESUME_FILE": str(sync / "resume")}
    original = (task / ".ntv").read_text()
    forged = json.loads(original)
    forged["project_id"] = "00000000-0000-4000-8000-000000000000"
    hashes = immutable_hashes(p.store)
    script = (f"echo forged >> edit; cp .ntv {sync}/original; "
              f"(printf '%s\\n' {INIT} {tool_line(2, 'save', {'intent': 'must not save'})} "
              f"| ntv mcp --connect > {sync}/reply &); "
              f"while [ ! -e {sync}/ready ]; do sleep 0.05; done; "
              f"printf '%s' '{json.dumps(forged)}' > .ntv; touch {sync}/resume; "
              f"while ! grep -q '\"id\":2' {sync}/reply; do sleep 0.05; done; "
              f"cp .ntv {sync}/after; cp {sync}/original .ntv; exit 0")
    reply, _ = run(p, "task", "--mcp", "--write", sync, "--", "sh", "-c", script, env=env)
    answer = json.loads((sync / "reply").read_text().splitlines()[-1])
    receipt = answer["result"]["structuredContent"]
    assert receipt["error"]["code"] == "INVALID_BINDING", receipt
    assert json.loads((sync / "after").read_text()) == forged  # NTV wrote no link
    assert immutable_hashes(p.store) == hashes  # and no history
    assert reply["outcome"] == "completed" and reply["data"]["mcp"]["calls"] == 1, reply


def unconfirmed_link_poisons_the_run():
    """Debug builds: if the link cannot be derived after a call, later calls
    are refused and the run cannot save, even if the old link is put back."""
    p, task, _ = setup()
    env = {**p.env, "NTV_TEST_MCP_LINK_FAIL": "1"}
    calls = f"printf '%s\\n' {INIT} {tool_line(2, 'save', {'intent': 'saved, then unconfirmed'})} " \
            f"{tool_line(3, 'status', {})}"
    script = (f"cp .ntv \"$TMPDIR/original\"; echo x >> edit; "
              f"{calls} | ntv mcp --connect; cp \"$TMPDIR/original\" .ntv; exit 0")
    reply, stderr = run(p, "task", "--mcp", "--save", "must not save", "--", "sh", "-c", script,
                        env=env, code=1)
    assert reply["error"]["code"] == "RUN_NOT_SAVED" and "could not be confirmed" in reply["error"]["message"], reply
    assert '"code":"INVALID_BINDING"' in stderr, stderr  # the call after it was refused
    intents = [h["intent"] for h in cli(p, "history", root=task)[2]["data"]["history"]]
    assert "saved, then unconfirmed" in intents and "must not save" not in intents, intents


def broker_checks():
    serves_only_its_work()
    relay_needs_a_broker()
    save_after_tools_and_store_unchanged_by_refusals()
    if fault_hooks():
        ends_with_a_call_in_progress()
        link_changed_during_a_call()
        queued_call_refused_at_the_end()
        link_forged_between_discovery_reads()
        unconfirmed_link_poisons_the_run()
    else:
        print("test_mcp: broker delay hook not in this build (release); skipped")
