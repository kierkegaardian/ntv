"""0.6.8 MCP call checks (part of test_mcp.py): retries with request_id and
expected_version, the rate limit, and (debug builds) a contained panic."""
import time
import uuid
from qualification_support import Project
from mcp_support import Client, cli, project_with_work
from stat_cache_support import fault_hooks


def retries_and_preconditions():
    """request_id replays across connections; expected_version refuses stale."""
    p, _ = project_with_work()
    p.write("edit", "first\n")
    p.call("save", "first")
    rid = str(uuid.uuid4())
    first = Client(p.root, p.env)
    undone = first.tool("undo", {"apply": True, "request_id": rid})["structuredContent"]
    assert first.close() == 0
    again = Client(p.root, p.env)  # as after a lost response: a new connection
    assert again.tool("undo", {"apply": True, "request_id": rid})["structuredContent"] == undone
    navigations = [h for h in cli(p, "history", "--limit", "1000")[2]["data"]["history"] if h["action"] == "undo"]
    assert len(navigations) == 1, navigations
    version = cli(p, "status")[2]["data"]["version"]
    p.write("edit", "second\n")
    saved = again.tool("save", {"intent": "checked", "expected_version": version})
    assert saved["structuredContent"]["outcome"] == "completed", saved
    p.write("edit", "third\n")
    stale = again.tool("save", {"intent": "stale", "expected_version": version})
    assert stale["isError"] and stale["structuredContent"]["error"]["code"] == "STALE_STATE", stale
    rid = str(uuid.uuid4())
    one = again.tool("save", {"intent": "once", "request_id": rid})["structuredContent"]
    p.write("edit", "later edits\n")
    assert again.tool("save", {"intent": "once", "request_id": rid})["structuredContent"] == one
    assert (p.root / "edit").read_text() == "later edits\n"  # the replay captured nothing new
    assert again.close() == 0


def panic_is_contained():
    """Debug builds: a panic in one call is a FAILED result; the server goes on."""
    if not fault_hooks():
        print("test_mcp: panic hook not in this build (release); skipped")
        return
    p, _ = project_with_work()
    client = Client(p.root, {**p.env, "NTV_TEST_MCP_PANIC": "history"})
    failed = client.tool("history")
    assert failed["isError"] and failed["structuredContent"]["error"]["code"] == "FAILED", failed
    assert client.tool("status")["structuredContent"] == cli(p, "status")[2]
    assert client.close() == 0  # every stdout line was a JSON-RPC reply


def rate_limited():
    """At most 100 calls at once, then 50 a second; refused calls run nothing."""
    p, _ = project_with_work()
    client = Client(p.root, p.env)
    for i in range(150):  # invalid arguments: cheap, and still counted
        client.send({"jsonrpc": "2.0", "id": 1000 + i, "method": "tools/call",
                     "params": {"name": "status", "arguments": {"x": i}}})
    codes = [client.read()["result"]["structuredContent"]["error"]["code"] for _ in range(150)]
    assert codes.count("RATE_LIMITED") >= 40 and codes[0] == "INVALID_ARGUMENTS", codes
    time.sleep(0.2)
    assert client.tool("status")["structuredContent"]["outcome"] == "completed"
    assert client.close() == 0


def unknown_tools_are_rate_limited_too():
    """Malformed calls (unknown tool names) also use up the limit."""
    p = Project()
    client = Client(p.root, p.env)
    for i in range(150):
        client.send({"jsonrpc": "2.0", "id": 2000 + i, "method": "tools/call",
                     "params": {"name": f"no-such-tool-{i}"}})
    codes = [client.read()["error"]["code"] for _ in range(150)]
    assert codes[0] == -32602 and codes.count(-32000) >= 40, codes
    time.sleep(0.2)
    assert client.tool("status")["structuredContent"]["outcome"] == "completed"
    assert client.close() == 0
