#!/usr/bin/env python3
"""0.6.8 `ntv mcp` (NTV-008): typed MCP tools over the --json surface.

Real processes: protocol over stdio (handshake and stateless revisions),
tool schemas validated and checked against every result, results equal to
`ntv --json` in the same directory (owner and work), refused unknown and
administration tools and smuggled arguments with nothing changed, help
placement, then the `ntv work run --mcp` broker (mcp_broker_checks.py).
Disposable projects, fake content.
"""
import json
import subprocess
from qualification_support import BIN, Project, immutable_hashes
from mcp_support import MODERN, META, Client, cli, errors, project_with_work
from mcp_broker_checks import broker_checks
from mcp_call_checks import (panic_is_contained, rate_limited, retries_and_preconditions,
                             unknown_tools_are_rate_limited_too)

ADMIN = ["archive", "archive-delete", "archive_delete", "share", "upgrade", "forget",
         "restore-backup", "restore_backup", "recover", "resume", "export-git", "export",
         "backup", "admin", "verify", "interface", "start", "combine", "work_combine", "close",
         "work_close", "work_new", "work_run", "work-run", "mcp", "capabilities", "scope",
         "sessions", "access", "handoff", "ignore", "restore", "read", "artifact", "", "Status",
         "status ", "../status", "status\u0000", "tools/call"]


def schemas_are_well_formed(tools):
    assert list(tools) == ["status", "save", "diff", "history", "undo", "redo", "work_list",
                           "work_show", "work_refresh", "work_conflicts", "work_resolve",
                           "review", "review_show", "messages", "say"], list(tools)
    for name, tool in tools.items():
        for key in ("inputSchema", "outputSchema"):
            assert tool[key]["type"] == "object", (name, key)
        assert tool["inputSchema"]["additionalProperties"] is False
        assert tool["outputSchema"]["properties"]["schema_version"] == {"const": 1}
        assert tool["annotations"]["openWorldHint"] is False


def same_as_cli(client, tools, p, name, arguments, cli_args, root=None):
    """The tool's result equals `ntv --json CLI_ARGS` here, byte for byte."""
    result = client.tool(name, arguments)
    code, line, parsed = cli(p, *cli_args, root=root)
    assert result["structuredContent"] == parsed, (name, result, parsed)
    assert result["content"][0]["text"] == line, (name, result["content"][0]["text"], line)
    assert not errors(tools[name]["outputSchema"], parsed), errors(tools[name]["outputSchema"], parsed)
    return parsed


def protocol_and_equivalence():
    p, work = project_with_work()
    client = Client(p.root, p.env)
    tools = client.tools()
    schemas_are_well_formed(tools)
    reads = [("status", {}, ["status"]),
             ("diff", {}, ["diff"]),
             ("diff", {"unsaved": True}, ["diff", "--unsaved"]),
             ("diff", {"work": "task"}, ["diff", "--work", "task"]),
             ("diff", {"from": "#1", "to": "current", "summary": True},
              ["diff", "--summary", "--from", "#1", "--to", "current"]),
             ("diff", {"from": "private file", "to": "current", "path": "edit"},
              ["diff", "--from", "private file", "--to", "current", "--path", "edit"]),
             ("history", {}, ["history"]),
             ("history", {"limit": 2, "offset": 1, "text": "edit"},
              ["history", "--limit", "2", "--offset", "1", "--text", "edit"]),
             ("history", {"path": "edit", "since": "2000-01-01"},
              ["history", "--path", "edit", "--since", "2000-01-01"]),
             ("undo", {}, ["undo", "--preview"]),
             ("redo", {"apply": False}, ["redo", "--preview"]),
             ("work_list", {}, ["work", "list"]),
             ("work_show", {"name": "task"}, ["work", "show", "task"]),
             ("work_conflicts", {"name": "task"}, ["conflicts", "task"]),
             ("work_show", {"name": "absent"}, ["work", "show", "absent"]),
             ("diff", {"from": "#999", "to": "current"}, ["diff", "--from", "#999", "--to", "current"])]
    for name, arguments, cli_args in reads:
        same_as_cli(client, tools, p, name, arguments, cli_args)
    # The work's agent through MCP in its own directory: the work's results.
    agent = Client(work, p.env)
    for name, arguments, cli_args in [("status", {}, ["status"]), ("diff", {}, ["diff"]),
                                      ("history", {}, ["history"]), ("work_list", {}, ["work", "list"]),
                                      ("work_show", {"name": "task"}, ["work", "show", "task"]),
                                      ("undo", {}, ["undo", "--preview"])]:
        parsed = same_as_cli(agent, tools, p, name, arguments, cli_args, root=work)
        assert "fake-owner-only-NTV068" not in json.dumps(parsed) and "private" not in json.dumps(parsed)
    assert len(agent.tool("work_list")["structuredContent"]["data"]["works"]) == 1
    # Mutations: same results and effects as the command line.
    p.write("edit", "unsaved owner edit\n")
    saved = client.tool("save", {"intent": "--yes"})["structuredContent"]
    assert saved["outcome"] == "completed" and saved["data"]["changed"] == 1
    history = cli(p, "history")[2]["data"]["history"]
    assert history[-1]["intent"] == "--yes" and history[-1]["actor"] == "user"
    undone = client.tool("undo", {"apply": True})["structuredContent"]
    assert undone["command"] == "undo" and undone["data"]["changed"] == 1 and "request_id" in undone["data"]
    assert (p.root / "edit").read_text() == "owner side\n"
    redone = client.tool("redo", {"apply": True})["structuredContent"]
    assert redone["data"]["changed"] == 1 and (p.root / "edit").read_text() == "unsaved owner edit\n"
    for result in (saved, undone, redone):
        assert not errors(tools[result["command"]]["outputSchema"], result)
    refreshed = client.tool("work_refresh", {"name": "task"})["structuredContent"]
    assert refreshed["outcome"] == "conflicts" and refreshed["data"]["conflicts"] == ["edit"]
    assert not errors(tools["work_refresh"]["outputSchema"], refreshed)
    same_as_cli(client, tools, p, "work_conflicts", {"name": "task"}, ["conflicts", "task"])
    resolved = client.tool("work_resolve", {"name": "task", "path": "edit", "choose": "work"})
    assert resolved["structuredContent"]["outcome"] == "completed", resolved
    assert not errors(tools["work_resolve"]["outputSchema"], resolved["structuredContent"])
    assert cli(p, "conflicts", "task")[2]["data"]["conflicts"][0]["resolved"] is True
    # A failure is the same failure: nothing to undo in a fresh project.
    fresh = Project()
    fresh_client = Client(fresh.root, fresh.env)
    failed = fresh_client.tool("undo", {"apply": True})
    line = cli(fresh, "undo", "--yes")[2]
    for result in (failed["structuredContent"], line):
        result["data"].pop("request_id")
    assert failed["isError"] and failed["structuredContent"] == line, (failed, line)
    assert not errors(tools["undo"]["outputSchema"], line)
    for c in (client, agent, fresh_client):
        assert c.close() == 0
    # Outside any project: NOT_STARTED, as the command line says.
    outside = Client(p.base, p.env)
    result = outside.tool("status")
    assert result["isError"] and result["structuredContent"] == cli(p, "status", root=p.base)[2]
    assert outside.close() == 0
    return p


def refusals():
    p, work = project_with_work()
    client = Client(p.root, p.env)
    tools = client.tools()
    before = (immutable_hashes(p.store), sorted(x.name for x in p.root.iterdir()))
    for name in ADMIN:
        reply = client.call(name, {"output": str(p.base / "x"), "store": str(p.base / "s")})
        assert reply["error"]["code"] == -32602 and "Unknown tool" in reply["error"]["message"], (name, reply)
    for params in [{}, {"name": 7}, {"name": "status", "arguments": [1]},
                   {"name": "status", "arguments": "--json"}]:
        assert client.request("tools/call", params)["error"]["code"] == -32602
    smuggled = [("status", {"command": "archive"}), ("save", {"intent": "x", "request_id": "y"}),
                ("save", {"intent": "x", "expected_version": "-v"}), ("save", {"description": "x"}),
                ("undo", {"request_id": "5f0c1c43-7d0e-4a8e-9b2f-0d6f4d1a9c11"}),
                ("history", {"path": "./edit"}), ("history", {"path": "edit/"}),
                ("undo", {"yes": True}), ("undo", {"apply": "yes"}),
                ("diff", {"path": "../outside", "from": "#1", "to": "current"}),
                ("diff", {"path": "/etc/passwd", "from": "#1", "to": "current"}),
                ("diff", {"path": str(p.store / "project.json"), "from": "#1", "to": "current"}),
                ("diff", {"path": "--from-file=/etc/passwd", "from": "#1", "to": "current"}),
                ("diff", {"from": "--yes", "to": "current"}), ("diff", {"work": "--json"}),
                ("history", {"path": "a/../../b"}), ("history", {"limit": "5"}),
                ("work_show", {"name": "../task"}), ("work_show", {"name": "-x"}),
                ("work_refresh", {"name": "task", "force": True}),
                ("work_resolve", {"name": "task", "path": "edit", "from_file": "/etc/passwd"}),
                ("work_resolve", {"name": "task", "path": "/etc/passwd", "choose": "work"}),
                ("work_resolve", {"name": "task", "path": "edit", "choose": "work", "delete": True})]
    for name, arguments in smuggled:
        result = client.tool(name, arguments)
        error = result["structuredContent"]["error"]
        assert result["isError"] and error["code"] == "INVALID_ARGUMENTS", (name, arguments, result)
        assert errors(tools[name]["inputSchema"], arguments), (name, arguments)  # schema agrees
    assert (immutable_hashes(p.store), sorted(x.name for x in p.root.iterdir())) == before
    assert client.close() == 0


def schema_agrees_with_server():
    """For each argument set: the input schema accepts it exactly when the
    server does not refuse it as INVALID_ARGUMENTS (read-only tools)."""
    p, work = project_with_work()
    client = Client(p.root, p.env)
    tools = client.tools()
    corpus = {"diff": [{}, {"summary": True}, {"unsaved": True, "work": "task"},
                       {"unsaved": False, "work": "task"}, {"from": "#1"}, {"to": "#1"},
                       {"from": "#1", "to": "#2", "path": "edit"}, {"path": "edit"},
                       {"from": "#1", "to": "#2", "path": "a/..b"}, {"from": "#1", "to": "#2", "path": "./edit"},
                       {"from": "#1", "to": "#2", "path": "a//b"}, {"from": "#1", "to": "#2", "path": "a\\b"},
                       {"from": "#1", "to": "#2", "path": ".."}, {"work": "a/b"}, {"work": ""},
                       {"from": "#1\n", "to": "#2"}, {"from": "x" * 257, "to": "#2"}],
              "history": [{"limit": 1}, {"limit": 1000}, {"limit": 1001}, {"offset": 0},
                          {"offset": 1000000000}, {"offset": 1000000001}, {"path": "edit/"},
                          {"limit": 1.0}, {"offset": 1e0}, {"limit": 1.5}, {"offset": -1.0},
                          {"offset": -1}, {"since": "2026-1-01"}, {"until": "2026-01-01"},
                          {"text": ""}, {"text": "a\u0000"}, {"limit": True}, {"extra": 1}],
              "work_show": [{"name": "task"}, {"name": "ta/sk"}, {"name": "a\u007f"}, {},
                            {"name": "x" * 256}, {"name": "x" * 257}],
              "undo": [{}, {"apply": False}, {"apply": 1}],
              "status": [{}, {"x": 1}]}
    for name, cases in corpus.items():
        for arguments in cases:
            result = client.tool(name, arguments)
            refused = result["structuredContent"]["error"] is not None and \
                result["structuredContent"]["error"]["code"] == "INVALID_ARGUMENTS"
            assert refused == bool(errors(tools[name]["inputSchema"], arguments)), (name, arguments, result)
    assert client.close() == 0


def stateless_revision_and_transport():
    p, _ = project_with_work()
    client = Client(p.root, p.env, initialize=False)
    discover = client.request("server/discover", {"_meta": META})["result"]
    assert discover["supportedVersions"] == [MODERN] and discover["resultType"] == "complete"
    assert discover["_meta"]["io.modelcontextprotocol/serverInfo"]["name"] == "ntv"
    listed = client.request("tools/list", {"_meta": META})["result"]
    assert listed["resultType"] == "complete" and len(listed["tools"]) == 15
    result = client.call("status", {}, modern=True)["result"]
    assert result["structuredContent"] == cli(p, "status")[2] and result["resultType"] == "complete"
    old = client.request("tools/list", {"_meta": {**META, "io.modelcontextprotocol/protocolVersion": "2024-11-05"}})
    assert old["error"]["code"] == -32022 and old["error"]["data"]["supported"] == [MODERN]
    assert client.request("tools/list")["error"]["code"] == -32602  # neither era
    client.send("{not json")
    assert client.read()["error"]["code"] == -32700
    client.notify("notifications/cancelled", {"requestId": 1})
    assert client.request("ping", raw_id="s-1")["error"]["code"] == -32601  # no handshake
    assert client.close() == 0


def help_and_interface():
    top = subprocess.run([BIN, "--help"], capture_output=True, text=True, check=True).stdout
    everyday = top.split("Everyday:")[1].split("More:")[0]
    agents = top.split("Agent work and owner tools:")[1].split("Options:")[0]
    assert "mcp" not in everyday and "  mcp " in agents, top
    for args in (["mcp", "--help"], ["work", "run", "--help"]):
        text = subprocess.run([BIN, *args], capture_output=True, text=True, check=True).stdout
        assert "--connect" in text or "--mcp" in text, text
    features = json.loads(subprocess.run([BIN, "--json", "admin", "interface"], capture_output=True,
                                         text=True, check=True).stdout)["data"]["features"]
    assert "mcp-server" in features
    refused = subprocess.run([BIN, "--request-id", "8b0f8a59-4e33-4b39-9d39-7a4d2c6b6f10", "mcp"],
                             capture_output=True, text=True, stdin=subprocess.DEVNULL)
    assert refused.returncode == 2, refused


if __name__ == "__main__":
    protocol_and_equivalence()
    refusals()
    retries_and_preconditions()
    rate_limited()
    unknown_tools_are_rate_limited_too()
    panic_is_contained()
    schema_agrees_with_server()
    stateless_revision_and_transport()
    help_and_interface()
    broker_checks()
    print("test_mcp: all checks passed")
