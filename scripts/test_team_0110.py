#!/usr/bin/env python3
"""0.11.0 as people and scripts use it: the project's check, agents whose work
does not fit, the conversation, people on their own computers, and private
files. Every secret here is a made-up canary. Requires NTV_BIN; with
NTV_OLD_BIN (0.10.0) also a teammate who has not updated yet."""
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import time

from mcp_support import Client
from qualification_support import BIN
from ux_support import plain

SHOP = "def price(cents):\n    return cents\n\n\ndef total(items):\n    return sum(price(i) for i in items)\n"
TEST = "from shop import total\nassert total([1, 2]) == 3\n"
CHECK = [sys.executable, "test.py"]


class Person:
    """Somebody with a computer: a user name, NTV data and a project folder."""

    def __init__(self, base, name, binary=BIN):
        self.name, self.root = name, base / name / "shop"
        self.binary = binary
        self.env = {**os.environ, "USER": name, "NTV_DATA_DIR": str(base / name / "data"),
                    "XDG_CACHE_HOME": str(base / name / "cache")}
        self.root.parent.mkdir()

    def write(self, name, text):
        (self.root / name).parent.mkdir(parents=True, exist_ok=True)
        (self.root / name).write_text(text)

    def read(self, name):
        return (self.root / name).read_text()

    def run(self, *args, code=0, cwd=None):
        done = subprocess.run([self.binary, *map(str, args)], cwd=cwd or self.root, env=self.env,
                              stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=120)
        assert done.returncode == code, (args, done.returncode, done.stdout, done.stderr)
        return done

    def say(self, *args, **options):
        """What a person reads."""
        done = self.run(*args, **options)
        return plain(done.stdout + done.stderr, args)

    def json(self, *args, **options):
        done = self.run("--json", *args, **options)
        assert done.stderr == "", (args, done.stderr)
        return json.loads(done.stdout)

    def data(self, *args, **options):
        return self.json(*args, **options)["data"]


def has(text, *parts):
    for part in parts:
        assert part in text, (part, text)


def project(base, name="ann"):
    person = Person(base, name)
    person.root.mkdir()
    person.write("shop.py", SHOP)
    person.write("test.py", TEST)
    person.run("start")
    return person


def pair(base):
    """Ann and Ben share the shop and its check."""
    ann = project(base)
    ann.run("check", "--", *CHECK)
    ann.run("sync", "--to", base / "server/shop")
    ben = Person(base, "ben")
    ben.run("sync", "get", base / "server/shop", "shop", cwd=ben.root.parent)
    ben.run("check")
    return ann, ben


def holding(base, canary):
    found = (p for p in base.rglob("*") if p.is_file() and canary.encode() in p.read_bytes())
    return sorted(str(p.relative_to(base)) for p in found)


def check_after_each_save(base):
    ann = project(base)
    text = ann.say("check", code=1)
    has(text, "say how to tell that this project works: ntv check -- ")
    has(ann.say("check", "--", *CHECK), "works", "Checking: ")
    ann.write("shop.py", SHOP.replace("sum(", "max("))
    text = ann.say("save", "Take the highest price")
    has(text, "Saved #2", "is broken", "AssertionError", "This save broke it", "ntv undo")
    has(ann.say("status"), "Check: broken since #2", "#1")
    reply = ann.json("check", code=1)
    assert reply["outcome"] == "completed" and reply["data"]["works"] is False, reply
    assert reply["data"]["worked_at"]["number"] == 1 and reply["data"]["next_action"], reply
    data = ann.data("undo")
    assert data["check"]["works"] is True, data
    ann.write("shop.py", SHOP + "\n")
    has(ann.say("check"), "Not tried: 1 unsaved")
    assert "check" not in ann.data("save", "quietly", "--no-check")
    has(ann.say("check", "--off"), "no longer checks")
    assert "check" not in ann.data("status")
    # A run that is stopped or killed leaves the project alone, holds up
    # nothing, and gives back the private files it was lent.
    ann.write(".env", "TOKEN=CANARY-KILLED")
    cache = base / "ann/cache"

    def stopped(how, *args):
        (cache / "ntv/running").unlink(missing_ok=True)
        slow = subprocess.Popen([BIN, *args], cwd=ann.root, env=ann.env, text=True,
                                stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                stderr=subprocess.STDOUT, start_new_session=True)
        for _ in range(200):
            if (cache / "ntv/running").exists():
                break
            time.sleep(0.05)
        assert len(holding(cache, "CANARY-KILLED")) == 1
        how(slow.pid)
        return slow, plain(slow.communicate(timeout=20)[0], args)

    wait = ["sh", "-c", "echo >../running; exec sleep 60"]
    ended, text = stopped(lambda pid: os.killpg(pid, signal.SIGINT), "check", "--", *wait)
    assert ended.returncode == 1 and holding(cache, "CANARY-KILLED") == [], text
    has(text, "could not be tried", "stopped by signal 2")
    ann.write("later", "x\n")
    for how in (lambda pid: os.killpg(pid, signal.SIGINT), lambda pid: os.kill(pid, signal.SIGTERM)):
        ann.write("later", ann.read("later") + "x\n")
        ended, text = stopped(how, "save", "The save stands")
        assert ended.returncode == 0 and holding(cache, "CANARY-KILLED") == [], text
        has(text, 'Saved #', "The check did not run", "To try again: ntv check")
        assert ann.data("status")["check"]["works"] is None
    stopped(lambda pid: os.killpg(pid, signal.SIGKILL), "check")
    assert len(holding(cache, "CANARY-KILLED")) == 1
    ann.run("status")
    assert holding(cache, "CANARY-KILLED") == []
    has(ann.say("check", "--", "sh", "-c", "test -e .env"), "works")
    assert holding(cache, "CANARY-KILLED") == []


def agents_that_do_not_fit(base):
    ann = project(base)
    ann.run("check", "--", *CHECK)
    folders = {}
    for name in ("kim", "lee"):
        ann.run("work", "share", ".", "--with", name, "--read", "--write")
        work = ann.data("work", "new", f"task of {name}", "--with", name, "--name", name)["work"]
        folders[name] = Path(work["directory"])
    (folders["kim"] / "shop.py").write_text(SHOP.replace("price(", "price_of("))
    ann.run("save", "Call it price_of", cwd=folders["kim"])
    (folders["lee"] / "half.py").write_text(
        "from shop import price\n\n\ndef half(cents):\n    return price(cents) // 2\n")
    (folders["lee"] / "test.py").write_text(TEST + "from half import half\nassert half(4) == 2\n")
    ann.run("save", "Add half", cwd=folders["lee"])
    has(ann.say("work", "combine", "kim"), "`kim` together with the project", "works", "Combined")
    before = ann.read("test.py")
    text = ann.say("work", "combine", "lee", code=3)
    has(text, "did not go in", "cannot import name 'price'", "went back to its agent",
        "task of kim", "--no-check")
    assert ann.read("test.py") == before and not (ann.root / "half.py").exists()
    has(ann.say("status", cwd=folders["lee"]), "Sent back by ann", "price", "ntv say")
    assert "price_of" in (folders["lee"] / "shop.py").read_text()
    # They talk, here through MCP.
    client = Client(folders["lee"], ann.env)
    assert client.tool("say", {"text": "Why price_of?"})["structuredContent"]["data"]["reached"] is None
    has(ann.say("status"), "New messages: 1", "lee", "Why price_of?")
    ann.run("say", "It clashed with the price list.")
    heard = client.tool("messages", {})["structuredContent"]["data"]
    assert [m["by"] for m in heard["messages"]] == ["lee", "ann"] and heard["new"] == 1, heard
    client.close()
    (folders["lee"] / "half.py").write_text(
        "from shop import price_of\n\n\ndef half(cents):\n    return price_of(cents) // 2\n")
    reply = ann.json("work", "combine", "lee", code=3)
    assert reply["error"]["code"] == "CHECK_FAILED" and reply["data"]["work"] == "lee", reply
    ann.run("save", "Use price_of", cwd=folders["lee"])
    ann.run("review", "accept", "lee", "--yes")
    assert (ann.root / "half.py").exists()
    assert ann.data("status")["check"]["works"] is True


def two_people(base):
    ann, ben = pair(base)
    has(ben.say("status"), "Synced", "Check: the last save works")
    # A save is all it takes, and both have it.
    ann.write("readme", "about\n")
    has(ann.say("save", "Say what it is about"), "Saved", "Sent to ")
    ben.write("extra.py", "from shop import price\n")
    text = ben.say("save", "Something extra")
    has(text, "Brought in: 1 save(s)", "ann", "Combined with the changes made here")
    assert ben.read("readme") == "about\n"
    # Fits as text, breaks the build: Ben's stays with Ben, who has both.
    ann.run("sync")
    ann.write("shop.py", ann.read("shop.py").replace("price(", "price_of("))
    ann.write("extra.py", "from shop import price_of\n")
    ann.run("save", "Call it price_of")
    ben.write("half.py", "from shop import price\n\n\ndef half(c):\n    return price(c) // 2\n")
    ben.write("test.py", TEST + "from half import half\nassert half(4) == 2\n")
    data = ben.data("save", "Add half")
    assert data["sync"]["held"] is True and data["check"]["works"] is False, data
    assert not data["sync"]["sent"] and data["sync"]["unsent"] >= 1, data
    assert "price_of" in ben.read("shop.py")
    has(ben.say("say", "ann: why price_of?"), "It went to the others")
    ann.run("sync")
    assert not (ann.root / "half.py").exists()
    has(ann.say("say"), "ben", "why price_of?")
    text = ben.say("sync", code=3)
    has(text, "Not sent: what the others have works", "fix it and save again")
    ben.write("half.py", ben.read("half.py").replace("price", "price_of"))
    has(ben.say("save", "Use price_of in half"), "works", "Sent")
    ann.run("sync")
    assert ann.read("half.py") == ben.read("half.py")
    # The same line: both versions, and nothing goes out until it is one.
    ann.write("readme", "about shops\n")
    ann.run("save", "Shops")
    ben.write("readme", "about prices\n")
    has(ben.say("save", "Prices"), "changed the same part of: readme", "<<<<<<<", "take the")
    has(ben.read("readme"), "<<<<<<< ben: Prices\nabout prices\n=======\nabout shops\n>>>>>>> ann")
    reply = ben.json("sync", code=3)
    assert reply["error"]["code"] == "SYNC_BOTH_VERSIONS", reply
    assert reply["data"]["both_versions"] == ["readme"], reply
    has(ben.say("status"), "readme has two versions")
    ben.write("readme", "about shops and prices\n")
    has(ben.say("save", "Both"), "Sent")
    ann.run("sync")
    assert ann.read("readme") == "about shops and prices\n"
    # An undo that brings both versions back waits like the first time.
    data = ann.data("undo")
    assert data["sync"]["both_versions"] == ["readme"] and data["sync"]["held"], data
    assert len(ann.data("redo")["sync"]["sent"]) == 2
    # Any other goes to the others like a save; --no-sync waits.
    ann.write("readme", "about shops\n")
    ann.run("save", "Only shops")
    data = ann.data("undo")
    assert len(data["sync"]["sent"]) == 1, data
    ann.write("later", "x\n")
    assert "sync" not in ann.data("save", "Not yet", "--no-sync")
    assert ann.data("status")["sync"]["unsent"] == 1
    # Nobody there: the save stands, and goes with the next one.
    server = base / "server"
    server.rename(base / "gone")
    (base / "server").write_text("no folder\n")
    ann.write("later", "y\n")
    data = ann.data("save", "While the server is away")
    assert data["changed"] == 1 and data["sync"]["problem"]["next_action"], data
    server.unlink()
    (base / "gone").rename(server)
    has(ann.say("sync"), "Sent: 2 save(s)")
    for person in (ann, ben):
        person.run("sync")
        person.run("admin", "verify")
        assert person.data("status")["changes"] == []


def private_files(base):
    ann = Person(base, "ann")
    ann.root.mkdir()
    ann.write("test.py", "text = open('.env').read()\nassert 'CANARY' in text, text\n")
    ann.write(".env", "TOKEN=CANARY-ANN-1234\n")
    ann.write(".env.example", "TOKEN=\n")
    ann.write("local.cfg", "pw=CANARY-LOCAL\n")
    ann.write("known.pem", "-----BEGIN PRIVATE KEY-----\nCANARY-PEM\n")
    data = ann.data("start")
    assert data["private"] == [".env", "known.pem"], data
    has(ann.say("private"), ".env", "known.pem", "--remove")
    ann.run("private", "known.pem", "--remove")
    ann.run("save", "A key made for tests")
    assert ann.data("private")["paths"] == [{"path": ".env", "here": True, "by": None}]
    has(ann.say("status"), "Private, on this computer only: .env")
    ann.run("check", "--", *CHECK)
    ann.run("sync", "--to", base / "server/shop")
    ben = Person(base, "ben")
    text = ben.say("sync", "get", base / "server/shop", "shop", cwd=ben.root.parent)
    has(text, "ann has a private file that is not here: .env")
    text = ben.say("check", code=1)
    has(text, "Private files that others have and this computer does not: .env")
    ben.write(".env", "TOKEN=CANARY-BEN-1234\n")
    has(ben.say("check"), "works")
    # A command that prints one does not tell it to whoever reads that.
    ben.write(".env", "TOKEN=wrong-value-99\n")
    text = ben.say("check", code=1)
    has(text, "AssertionError: TOKEN=***")
    assert "wrong-value" not in text + json.dumps(ben.json("status"))
    ben.write(".env", "TOKEN=CANARY-BEN-1234\n")
    # Already saved: it leaves the project, and nobody's file is deleted.
    text = ann.say("private", "local.cfg")
    has(text, "Private: local.cfg", "Earlier saves still have it", "replace that with a new one",
        "Sent to ")
    assert ann.read("local.cfg") == "pw=CANARY-LOCAL\n"
    data = ben.data("sync")
    assert data["now_private"] == ["local.cfg"], data
    assert ben.read("local.cfg") == "pw=CANARY-LOCAL\n"
    # Told to the others at once, also without a save.
    ann.write("deploy.txt", "CANARY-DEPLOY")
    data = ann.data("private", "deploy.txt")
    assert data["reached"] is True and data["stopped_saving"] == 0, data
    data = ben.data("sync")
    assert data["private_too"] == [{"path": "deploy.txt", "by": "ann", "here": False}], data
    # Agents have none of it, and theirs are not saved either.
    ann.run("work", "share", ".", "--with", "kim", "--read", "--write")
    work = Path(ann.data("work", "new", "task", "--with", "kim", "--name", "kim")["work"]["directory"])
    assert sorted(p.name for p in work.iterdir()) == [".env.example", ".ntv", "known.pem", "test.py"]
    (work / "kim.env").write_text("TOKEN=CANARY-KIM\n")
    (work / "new.txt").write_text("new\n")
    has(ann.say("save", "new", cwd=work), "Not saved, because it looks private: kim.env",
        "its owner allows that: ntv private kim.env --remove")
    ann.run("private", code=1, cwd=work)
    for path in ("local.cfg", ".env"):
        text = ann.say("read", path, "--at", "#1", cwd=work, code=1)
        assert "private" not in text and "CANARY" not in text, text
    ann.run("work", "combine", "kim")
    assert not (ann.root / "kim.env").exists()
    # Where the bytes are: with whoever wrote them, and what was saved once.
    assert holding(base, "CANARY-ANN") == ["ann/shop/.env"]
    assert holding(base, "CANARY-BEN") == ["ben/shop/.env"]
    assert holding(base, "CANARY-DEPLOY") == ["ann/shop/deploy.txt"]
    assert [p.split("/")[-1] for p in holding(base, "CANARY-KIM")] == ["kim.env"]
    for person in (ann, ben):
        person.run("admin", "verify")
        assert person.data("status")["changes"] == []


def private_and_shared_from_the_start(base):
    """Sharing says what looks private and has been saved all along."""
    ann = project(base)
    ann.write("prod.env", "TOKEN=CANARY-PROD")
    ann.run("private", "prod.env", "--remove")
    ann.run("save", "With it")
    # Decided once; it is not brought up again.
    assert ann.data("sync", "--to", base / "server/shop")["looks_private"] == []
    text = ann.say("ignore", "test.py")
    has(text, "1 file(s) of it were saved before; they stay on this computer")
    assert (ann.root / "test.py").exists()
    has(ann.say("ignore", "test.py", "--remove"), "No longer ignored: test.py")
    assert [c["path"] for c in ann.data("status")["changes"]] == ["test.py"]


def a_teammate_with_0100(base):
    old = os.environ.get("NTV_OLD_BIN")
    if not old or b"0.10." not in subprocess.run([old, "--version"], capture_output=True).stdout:
        print("   (no NTV_OLD_BIN 0.10.0: skipped)")
        return
    ann, _ = pair(base)
    ann.run("say", "Hello.")
    cat = Person(base, "cat", old)
    cat.run("sync", "get", base / "server/shop", "shop", cwd=cat.root.parent)
    cat.write("cat.txt", "from an older NTV\n")
    cat.run("save", "cat")
    cat.run("sync")
    ann.write("ann.txt", "from this one\n")
    ann.run("save", "ann")
    cat.run("sync")
    assert ann.read("cat.txt") == cat.read("cat.txt") and cat.read("ann.txt") == ann.read("ann.txt")
    cat.run("admin", "verify")
    ann.run("admin", "verify")


def main():
    for part in (check_after_each_save, agents_that_do_not_fit, two_people, private_files,
                 private_and_shared_from_the_start, a_teammate_with_0100):
        with tempfile.TemporaryDirectory(prefix="ntv-team-") as temp:
            part(Path(temp).resolve())
        print("ok", part.__name__)
    print("PASS test_team_0110")


if __name__ == "__main__":
    main()
