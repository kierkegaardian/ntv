"""0.6.9 review over MCP (part of test_review_069.py): `review` and
`review_show` are read-only and equal to `ntv --json review`; `save` takes
`attach`/`check` and records the client's stated name; accept, send-back,
discard and attachment reads are not tools; a sandboxed run's broker serves
its own work only."""
import json
from qualification_support import immutable_hashes
from mcp_support import META, Client, cli, errors
from review_support import CANARY, agent_save, data, item, team
from work_run_support import run
from stat_cache_support import fault_hooks

REFUSED_TOOLS = ["review_accept", "review_send_back", "review_discard", "review_attachment",
                 "accept", "discard", "send-back", "send_back", "review accept", "Review"]


def owner_tools():
    p, work = team()
    agent_save(p, work, "agent", {"notes.txt": "agent\n", "a.log": "ok\n"}, attach=["a.log"],
               check="passed")
    client = Client(p.root, p.env)
    tools = client.tools()
    assert {"review", "review_show"} <= set(tools)
    data_of = lambda t: tools[t]["outputSchema"]["else"]["properties"]["data"]["properties"]
    assert "attachments" in data_of("save") and "review" in data_of("work_show")
    assert {"review", "work_waiting"} <= set(data_of("status"))
    assert "review_state" in data_of("status")["work_waiting"]["items"]["properties"]
    assert "attachments" in data_of("history")["history"]["items"]["properties"]
    item_schema = data_of("review")["review"]["items"]["properties"]
    assert {"sent_back", "attachments"} <= set(item_schema)
    assert "entry" in item_schema["attachments"]["items"]["properties"]
    for name, arguments, argv in (("review", {}, ["review"]),
                                  ("review", {"all": True}, ["review", "--all"]),
                                  ("review_show", {"name": "task"}, ["review", "task"])):
        result = client.tool(name, arguments)
        _, line, parsed = cli(p, *argv)
        assert result["content"][0]["text"] == line, (name, line)
        assert not errors(tools[name]["outputSchema"], parsed), errors(tools[name]["outputSchema"], parsed)
        assert tools[name]["annotations"]["readOnlyHint"] is True
    hashes = immutable_hashes(p.store)
    for name in REFUSED_TOOLS:
        reply = client.call(name, {"name": "task"})
        assert reply.get("error", {}).get("code") == -32602, (name, reply)
    bad = [{"intent": "x", "attach": ["../outside.txt"]}, {"intent": "x", "attach": ["/etc/hostname"]},
           {"intent": "x", "attach": [".ntv"]}, {"intent": "x", "attach": ["a.log", "a.log"]},
           {"intent": "x", "attach": []}, {"intent": "x", "attach": "a.log"},
           {"intent": "x", "attach": [f"f{i}" for i in range(17)]},
           {"intent": "x", "check": "passed"}, {"intent": "x", "attach": ["a"], "check": "maybe"}]
    for arguments in bad:
        result = client.tool("save", arguments)["structuredContent"]
        assert result["error"]["code"] == "INVALID_ARGUMENTS", (arguments, result)
        if arguments.get("attach") != [".ntv"]:  # reserved names: refused by the command
            assert errors(tools["save"]["inputSchema"], arguments), arguments  # and the schema
    assert immutable_hashes(p.store) == hashes
    p.write("run.log", "owner run\n")
    saved = client.tool("save", {"intent": "with evidence", "attach": ["run.log"],
                                 "check": "failed"})["structuredContent"]
    assert saved["data"]["attachments"] == ["run.log"], saved
    assert client.close() == 0
    # The modern revision states its client in each request.
    modern = Client(p.root, p.env, initialize=False)
    p.write("run2.log", "again\n")
    meta = {**META, "io.modelcontextprotocol/clientInfo": {"name": "modern-client", "version": "9"}}
    reply = modern.request("tools/call", {"name": "save", "arguments": {
        "intent": "modern evidence", "attach": ["run2.log"]}, "_meta": meta})
    assert reply["result"]["structuredContent"]["outcome"] == "completed", reply
    assert modern.close() == 0
    return p, work


def work_view_tools():
    p, work = owner_tools()
    p.call("work", "new", "other job", "--with", "bot2", "--name", "other")
    client = Client(work, p.env)
    listed = client.tool("review")["structuredContent"]["data"]["review"]
    assert [w["name"] for w in listed] == ["task"], listed
    other = client.tool("review_show", {"name": "other"})["structuredContent"]
    missing = client.tool("review_show", {"name": "nope"})["structuredContent"]
    assert other["error"] == missing["error"], (other, missing)
    shown = json.dumps(client.tool("review_show", {"name": "task"})["structuredContent"])
    assert CANARY not in shown and "secret" not in shown and "run.log" not in shown, shown
    (work / "b.log").write_text("agent evidence\n")
    saved = client.tool("save", {"intent": "agent via mcp", "attach": ["b.log"],
                                 "check": "passed"})["structuredContent"]
    assert saved["outcome"] == "completed", saved
    assert client.close() == 0
    i = item(p)
    assert i["author"]["client"] == "test 1" and i["test"]["status"] == "passed", i
    assert "b.log" in [a["name"] for a in i["attachments"]]


def broker_serves_its_own_work():
    p, work = team()
    p.call("work", "new", "other job", "--with", "bot", "--name", "other")
    p.call("work", "refresh", "task")
    calls = [{"name": "save", "arguments": {"intent": "broker save", "attach": ["c.log"]}},
             {"name": "review_show", "arguments": {"name": "task"}},
             {"name": "review_show", "arguments": {"name": "other"}},
             {"name": "review_discard", "arguments": {"name": "task"}}]
    lines = [{"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-11-25", "capabilities": {},
        "clientInfo": {"name": "inside-client", "version": "2"}}}]
    lines += [{"jsonrpc": "2.0", "id": i + 2, "method": "tools/call", "params": c}
              for i, c in enumerate(calls)]
    script = "echo ok > c.log; printf '%s\\n' " + " ".join(
        "'" + json.dumps(m) + "'" for m in lines) + " | ntv mcp --connect"
    reply, stderr = run(p, "task", "--mcp", "--", "sh", "-c", script)
    assert "only the work" in stderr and "Unknown tool: review_discard" in stderr, stderr
    i = item(p)
    assert i["author"]["client"] == "inside-client 2", i["author"]
    assert [a["name"] for a in i["attachments"]] == ["c.log"], i
    assert i["state"] == "ready"


def broker_refuses_huge_attachments():
    p, work = team()
    hashes = immutable_hashes(p.store)
    calls = [{"name": "save", "arguments": {"intent": "huge", "attach": ["huge.log"]}},
             {"name": "review_show", "arguments": {"name": "task"}}]
    lines = [{"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-11-25", "capabilities": {},
        "clientInfo": {"name": "inside", "version": "1"}}}]
    lines += [{"jsonrpc": "2.0", "id": i + 2, "method": "tools/call", "params": c}
              for i, c in enumerate(calls)]
    script = "truncate -s 64G huge.log; printf '%s\\n' " + " ".join(
        "'" + json.dumps(m) + "'" for m in lines) + " | ntv mcp --connect; rm -f huge.log"
    reply, stderr = run(p, "task", "--mcp", "--", "sh", "-c", script)
    assert "MiB" in stderr and '"command":"review"' in stderr, stderr  # refused, still serving
    assert reply["data"]["mcp"]["calls"] == 2, reply
    assert immutable_hashes(p.store) == hashes
    # A file growing while the broker reads it: refused, still serving.
    if not fault_hooks():  # debug-build test hook; release builds skip
        return
    script = script.replace("truncate -s 64G huge.log", "echo small > huge.log")
    env = {**p.env, "NTV_TEST_ATTACH_GROW": "1"}
    reply, stderr = run(p, "task", "--mcp", "--", "sh", "-c", script, env=env)
    assert '"STALE_STATE"' in stderr and '"command":"review"' in stderr, stderr
    assert immutable_hashes(p.store) == hashes


def mcp_checks():
    broker_refuses_huge_attachments()
    work_view_tools()
    broker_serves_its_own_work()
