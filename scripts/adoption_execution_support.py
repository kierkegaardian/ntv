"""Retained disposable adoption qualification support; no live input defaults."""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import time
import uuid

from test_operational_visibility import fingerprint


class Suite:
    def __init__(self, binary: Path, base: Path, legacy: Path):
        self.binary, self.base, self.legacy = binary.resolve(strict=True), base.absolute(), legacy.resolve(strict=True)
        assert not self.base.exists()
        assert all(not (p / ".ntv").exists() for p in self.base.parents)
        os.umask(0o077)
        self.base.mkdir(parents=True, mode=0o700)
        self.records: list[dict] = []

    def run(self, case, *args, cwd=None, code=0, extra=None, binary=None, unchanged=False):
        before = fingerprint(case.base) if unchanged else None
        result = subprocess.run([str(binary or self.binary), "--json", *map(str, args)],
            cwd=cwd or case.caller, env={**case.env, **(extra or {})},
            capture_output=True, text=True, timeout=60)
        reply = json.loads(result.stdout)
        assert result.returncode == code, (args, result.returncode, reply, result.stderr)
        assert case.canary not in result.stdout + result.stderr
        if unchanged:
            assert before == fingerprint(case.base), args
        self.records.append({"case": case.base.name, "args": list(map(str, args)),
            "cwd": str(cwd or case.caller), "exit": code, "reply": reply,
            "unchanged_tree": unchanged})
        return reply

    def report(self):
        report = {"result": "PASS", "commands": len(self.records),
            "unchanged_tree_checks": sum(r.get("unchanged_tree", False) for r in self.records),
            "sigkill_points": sum(r.get("signal") == "SIGKILL" for r in self.records),
            "binary_sha256": hashlib.sha256(self.binary.read_bytes()).hexdigest(),
            "legacy_sha256": hashlib.sha256(self.legacy.read_bytes()).hexdigest(),
            "records": self.records}
        (self.base / "report.json").write_text(json.dumps(report, indent=2) + "\n")
        print(json.dumps({k: v for k, v in report.items() if k != "records"}, indent=2))


class Case:
    def __init__(self, suite: Suite, name: str, data: Path | None = None):
        self.suite, self.base = suite, suite.base / name
        self.base.mkdir()
        self.root, self.copy, self.store = [self.base / p for p in ("source", "preserved", "store")]
        self.caller = self.base / "caller"
        self.caller.mkdir()
        self.root.mkdir()
        self.env = {k: v for k, v in os.environ.items() if not k.startswith("NTV_TEST_")}
        self.env["NTV_DATA_DIR"] = str(data or self.base / "data")
        self.canary = "FAKE-ADOPTION-EXECUTION-" + str(uuid.uuid4())
        (self.root / "file").write_text("approved source\n")
        (self.root / ".gitignore").write_text("runtime/\nignored\n")
        self.git("init", "--quiet", "--template=", str(self.root))
        self.git("add", "file", ".gitignore")
        self.git("commit", "--quiet", "-m", "fake saved source")
        (self.root / "file").write_text("approved unsaved source\n")
        (self.root / "untracked").write_text("capture me\n")
        (self.root / "runtime").mkdir()
        (self.root / "runtime/secret.fixture").write_text(self.canary)
        (self.root / "runtime/link").symlink_to("/unavailable-fake-adoption")
        shutil.copytree(self.root, self.copy, symlinks=True)
        self.copy.chmod(0o700)
        self.id = str(uuid.uuid4())
        self.preview = self.run("adopt", "--preview", self.root, "--exclude", "runtime", unchanged=True)["data"]
        self.args = ["adopt", self.root, "--plan", self.preview["plan"],
                     "--preserved-copy", self.copy, "--store", self.store, "--exclude", "runtime"]
        self.expected = {e["path"]: (self.root / e["path"]).read_bytes()
            for e in self.preview["entries"] if e["disposition"] == "capture"}

    def git(self, *args):
        env = {"PATH": "/usr/bin:/bin", "HOME": str(self.caller),
            "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": "/dev/null"}
        subprocess.run(["/usr/bin/git", "-c", "maintenance.auto=false", "-c", "gc.auto=0",
            "-c", "core.hooksPath=/dev/null", "-c", "user.name=Fixture",
            "-c", "user.email=fixture@example.invalid", *args], cwd=self.root, env=env,
            check=True, capture_output=True)

    def run(self, *args, **kwargs):
        return self.suite.run(self, *args, **kwargs)

    def execute(self, **kwargs):
        return self.run("--request-id", self.id, *self.args, **kwargs)

    def receipt(self):
        paths = list(Path(self.env["NTV_DATA_DIR"]).glob(f"bootstrap/*/{self.id}.json"))
        assert len(paths) == 1
        return paths[0], json.loads(paths[0].read_bytes())

    def pause(self, point, cwd=None, suffix=""):
        ready, resume = self.base / ("ready" + suffix), self.base / ("resume" + suffix)
        assert not ready.exists() and not resume.exists()
        env = {**self.env, "NTV_TEST_PAUSE_AT": point,
               "NTV_TEST_READY_FILE": str(ready), "NTV_TEST_RESUME_FILE": str(resume)}
        process = subprocess.Popen([str(self.suite.binary), "--json", "--request-id", self.id,
            *map(str, self.args)], cwd=cwd or self.caller, env=env,
            stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        deadline = time.monotonic() + 30
        while not ready.exists():
            assert process.poll() is None, process.communicate()
            assert time.monotonic() < deadline, point
            time.sleep(.01)
        return process, resume

    def kill(self, point):
        process, _ = self.pause(point)
        process.kill()
        process.communicate(timeout=5)
        self.suite.records.append({"case": self.base.name, "point": point, "signal": "SIGKILL"})

    def restore(self, selector="current"):
        target = self.base / ("restore-" + str(uuid.uuid4()))
        self.run("restore", selector, "--to", target, cwd=self.root)
        assert {str(p.relative_to(target)): p.read_bytes() for p in target.rglob("*") if p.is_file()} == self.expected
