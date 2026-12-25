"""Helpers for the 0.6.8 MCP checks (test_mcp.py): a stdio MCP client and
a small JSON Schema (2020-12 subset) validator for the tool schemas."""
import json
import re
import queue
import subprocess
import threading
from qualification_support import BIN, Project

LEGACY = "2025-11-25"
MODERN = "2026-07-28"
META = {"io.modelcontextprotocol/protocolVersion": MODERN,
        "io.modelcontextprotocol/clientCapabilities": {}}


class Client:
    """One `ntv mcp` (or relay) process; every stdout line must be JSON-RPC."""

    def __init__(self, cwd, env, argv=None, initialize=True):
        self.process = subprocess.Popen(argv or [BIN, "mcp"], cwd=cwd, env=env, text=True,
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=subprocess.PIPE, bufsize=1)
        self.next_id = 1
        self.lines = []
        self.replies = queue.Queue()
        threading.Thread(target=self._pump, daemon=True).start()
        if initialize:
            reply = self.request("initialize", {"protocolVersion": LEGACY, "capabilities": {},
                                                "clientInfo": {"name": "test", "version": "1"}})
            assert reply["result"]["protocolVersion"] == LEGACY, reply
            self.notify("notifications/initialized")

    def send(self, message):
        self.process.stdin.write((message if isinstance(message, str) else json.dumps(message)) + "\n")
        self.process.stdin.flush()

    def _pump(self):
        for line in self.process.stdout:
            self.replies.put(line)
        self.replies.put(None)

    def read(self, timeout=60):
        try:
            line = self.replies.get(timeout=timeout)
        except queue.Empty:
            raise AssertionError("no reply from the MCP server") from None
        assert line, ("server ended", self.process.stderr.read())
        self.lines.append(line)
        reply = json.loads(line)
        assert reply["jsonrpc"] == "2.0" and ("result" in reply) != ("error" in reply), reply
        return reply

    def request(self, method, params=None, raw_id=None):
        message = {"jsonrpc": "2.0", "id": raw_id if raw_id is not None else self.next_id,
                   "method": method}
        if params is not None:
            message["params"] = params
        self.next_id += 1
        self.send(message)
        reply = self.read()
        assert reply["id"] == message["id"], (reply, message)
        return reply

    def notify(self, method, params=None):
        self.send({"jsonrpc": "2.0", "method": method, **({"params": params} if params else {})})

    def call(self, name, arguments=None, modern=False):
        params = {"name": name}
        if arguments is not None:
            params["arguments"] = arguments
        if modern:
            params["_meta"] = META
        return self.request("tools/call", params)

    def tool(self, name, arguments=None):
        """A tools/call that must be answered with a tool result."""
        reply = self.call(name, arguments)
        assert "result" in reply, reply
        result = reply["result"]
        assert result["content"][0]["type"] == "text"
        assert json.loads(result["content"][0]["text"]) == result["structuredContent"]
        assert result["isError"] == (result["structuredContent"]["outcome"] == "failed")
        return result

    def tools(self):
        return {t["name"]: t for t in self.request("tools/list")["result"]["tools"]}

    def close(self, timeout=30):
        self.process.stdin.close()
        code = self.process.wait(timeout=timeout)
        rest = []
        while (line := self.replies.get(timeout=timeout)) is not None:
            rest.append(line)
        assert rest == [], rest  # nothing but replies on standard output
        return code


def _type_ok(kind, value):
    return {"object": isinstance(value, dict), "array": isinstance(value, list),
            "string": isinstance(value, str), "boolean": isinstance(value, bool),
            "null": value is None,
            "integer": (isinstance(value, int) and not isinstance(value, bool))
            or (isinstance(value, float) and value.is_integer()),
            "number": isinstance(value, (int, float)) and not isinstance(value, bool)}[kind]


def _pattern(pattern):
    # ECMA-262 `$` matches only at the very end; Python's also before a
    # final newline, so anchor with \Z.
    return re.compile(pattern.replace("$", r"\Z"))


def errors(schema, value, at="$"):
    """Violations of `schema` by `value` (the keywords the tool schemas use)."""
    found = []
    if "type" in schema:
        kinds = schema["type"] if isinstance(schema["type"], list) else [schema["type"]]
        if not any(_type_ok(k, value) for k in kinds):
            return [f"{at}: not {kinds}"]
    if "const" in schema and value != schema["const"]:
        found.append(f"{at}: not {schema['const']!r}")
    if "enum" in schema and value not in schema["enum"]:
        found.append(f"{at}: not in {schema['enum']}")
    if isinstance(value, str):
        if len(value) < schema.get("minLength", 0) or ("maxLength" in schema and len(value) > schema["maxLength"]):
            found.append(f"{at}: length")
        if "pattern" in schema and not _pattern(schema["pattern"]).search(value):
            found.append(f"{at}: pattern")
    if isinstance(value, (int, float)) and not isinstance(value, bool):
        if ("minimum" in schema and value < schema["minimum"]) or \
                ("maximum" in schema and value > schema["maximum"]):
            found.append(f"{at}: range")
    if isinstance(value, dict):
        properties = schema.get("properties", {})
        found += [f"{at}: missing {k}" for k in schema.get("required", []) if k not in value]
        for key, item in value.items():
            if key in properties:
                found += errors(properties[key], item, f"{at}.{key}")
            elif schema.get("additionalProperties") is False:
                found.append(f"{at}: extra {key}")
        for key, needs in schema.get("dependentRequired", {}).items():
            if key in value:
                found += [f"{at}: {key} needs {n}" for n in needs if n not in value]
        for key, sub in schema.get("dependentSchemas", {}).items():
            if key in value:
                found += errors(sub, value, at)
    if isinstance(value, list):
        if len(value) < schema.get("minItems", 0) or len(value) > schema.get("maxItems", len(value)):
            found.append(f"{at}: item count")
        if schema.get("uniqueItems") and len({json.dumps(v, sort_keys=True) for v in value}) != len(value):
            found.append(f"{at}: repeated items")
    if isinstance(value, list) and "items" in schema:
        for i, item in enumerate(value):
            found += errors(schema["items"], item, f"{at}[{i}]")
    if "anyOf" in schema and not any(not errors(s, value, at) for s in schema["anyOf"]):
        found.append(f"{at}: anyOf")
    if "oneOf" in schema and sum(not errors(s, value, at) for s in schema["oneOf"]) != 1:
        found.append(f"{at}: oneOf")
    if "not" in schema and not errors(schema["not"], value, at):
        found.append(f"{at}: not")
    if "if" in schema:
        branch = "then" if not errors(schema["if"], value, at) else "else"
        if branch in schema:
            found += errors(schema[branch], value, at)
    return found


def cli(p, *args, root=None, code=None):
    """`ntv --json ARGS` in `root`: (exit code, exact stdout line, parsed)."""
    result = subprocess.run([BIN, "--json", *map(str, args)], cwd=root or p.root, env=p.env,
                            capture_output=True, text=True, timeout=60)
    assert code is None or result.returncode == code, (args, result)
    line = result.stdout.rstrip("\n")
    assert "\n" not in line, result.stdout
    return result.returncode, line, json.loads(line)


def project_with_work():
    p = Project()
    p.write("private", "fake-owner-only-NTV068\n")
    p.call("save", "private file")
    work = p.work("task")
    p.write("edit", "owner side\n")
    p.call("save", "owner edit")
    p.write("edit", "work side\n", root=work)
    cli(p, "save", "work edit", root=work, code=0)
    return p, work
