#!/usr/bin/env python3
"""0.11.0: `save --path`, `read --saves` and `find-break` as people and
scripts use them. Requires NTV_BIN."""
import json
import os
import subprocess
from qualification_support import BIN, Project, head_entries
from ux_support import human, on_terminal


def records(p):
    return len(p.call("history")["data"]["history"])


def saved(p, path):
    return next((e["blob"] for e in head_entries(p.store) if e["path"] == path), None)


def save_path():
    p = Project()
    p.write("a", "a\n")
    p.write("dir/b", "b\n")
    p.write("dir/c", "c\n")
    text = human(p, "save", "only a folder", "--path", "dir")
    assert "Still unsaved: 1 other file change(s) (ntv status)" in text, text
    assert saved(p, "dir/b") and saved(p, "dir/c") and not saved(p, "a")
    text = human(p, "status")
    assert "a" in text and "dir/b" not in text, text
    p.write("dir/b", "b2\n")
    p.write("dir/c", "c2\n")
    before = records(p)
    text = human(p, "save", "nothing there", "--path", "edit", code=1)
    assert "nothing has changed in edit" in text and records(p) == before, text
    data = p.call("save", "two of three", "--path", "a", "--path", "dir/c")["data"]
    assert data["left_unsaved"] == 1, data
    # From a folder below, as everywhere: from the top folder, and it is said.
    text = human(p, "save", "the rest", "--path", "dir/b", cwd=p.root / "dir")
    assert "Still unsaved" not in text, text
    assert p.call("status")["data"]["changes"] == []
    assert "left_unsaved" not in p.call("save", "nothing")["data"]


def read_saves():
    p = Project()
    p.write("edit", "one\ntwo\nTHREE\nfour\nfive\n")
    p.call("save", "shout three")
    p.write("edit", "one\ntwo\nTHREE\nfour\nfive\nsix\x1b[31m\n")
    p.call("save", "add a sixth line \x1b[31m and a description that is long")
    p.write("edit", "unsaved\n")
    before = records(p)
    text = human(p, "read", "edit", "--saves")
    lines = text.splitlines()
    assert "automatic starting point" in lines[0] and lines[0].endswith("1  one"), text
    assert lines[2].startswith("#2") and "shout three" in lines[2], text
    assert lines[2].endswith("3  THREE"), text
    assert lines[5].startswith("#3") and "…" in lines[5] and "\x1b" not in text, text
    assert "unsaved changes" in lines[6], text
    data = p.call("read", "edit", "--saves", "--at", "#1")["data"]
    assert [line["save"] for line in data["lines"]] == [1] * 5, data
    assert [s["intent"] for s in data["saves"]] == ["automatic starting point"], data
    assert "SHOUT" not in json.dumps(data) and records(p) == before
    p.write("picture", bytes([0, 159, 146]))
    p.call("save", "a picture", "--path", "picture")
    assert "only text files" in human(p, "read", "picture", "--saves", code=1)
    assert "ntv read FILE --saves" in human(p, "blame", "edit", code=2)
    # An agent reads the file, but not whose saves it came from.
    work = p.work()
    plain = subprocess.run([BIN, "read", "edit"], cwd=work, env=p.env, capture_output=True)
    assert plain.returncode == 0 and plain.stdout.startswith(b"one\n"), plain
    text = human(p, "read", "edit", "--saves", cwd=work, code=1)
    assert "shout" not in text and "THREE" not in text, text


def find_break():
    p = Project()
    p.env["XDG_CACHE_HOME"] = str(p.base / "cache")
    cache = p.base / "cache/ntv"
    for n in range(1, 21):
        p.write("value", f"{n}\n")
        if n == 13:
            p.write("bug", "FAKE-BUG\n")
        p.call("save", f"step {n}")
    p.write("value", "unsaved\n")
    check = ["sh", "-c", "echo looking; test ! -e bug"]
    before = (records(p), p.call("status")["data"]["version"])

    text = human(p, "find-break", "--", *check)
    assert 'It broke in #14 "step 13"' in text and 'save before, #13 "step 12", works' in text, text
    assert "What the command said last:\nlooking" in text, text
    assert "ntv diff --from 13 --to 14" in text, text
    assert "FAKE-BUG" in human(p, "diff", "--from", "13", "--to", "14")
    data = p.call("find-break", "--worked-at", "step 2", "--", *check)["data"]
    assert (data["broke_in"]["number"], data["worked_in"]["number"]) == (14, 13), data
    assert len(data["tried"]) <= 7 and data["output"] == "looking", data
    # A change by the command itself does not reach the next save tried.
    mess = "test ! -e bug; r=$?; touch bug; rm -f edit value; exit $r"
    assert p.call("find-break", "--", "sh", "-c", mess)["data"]["broke_in"]["number"] == 14

    text = human(p, "find-break", "--", "test", "-e", "edit")
    assert "The last save works" in text and "Unsaved changes are not tried" in text, text
    text = human(p, "find-break", "--", "test", "-e", "never")
    assert "Every save tried is broken" in text, text
    text = human(p, "find-break", "--worked-at", "step 15", "--", *check, code=1)
    assert "the command fails on" in text and "too" in text, text
    for bad in (["no-such-program"], ["./no-such-script"], ["sh", "-c", "no-such-program"]):
        text = human(p, "find-break", "--", *bad, code=1)
        assert "It broke" not in text and "no-such" in text, text
    human(p, "find-break", code=1)
    assert "ntv find-break" in human(p, "bisect", "start", code=2)
    assert before == (records(p), p.call("status")["data"]["version"])
    assert (p.root / "value").read_text() == "unsaved\n" and not list(cache.iterdir())

    # Other commands are free while one runs, and stopping leaves nothing.
    inside = ["sh", "-c", f"cd '{p.root}' && '{BIN}' save 'meanwhile' && exit 1"]
    human(p, "find-break", "--", *inside)
    assert p.call("history")["data"]["history"][-1]["intent"] == "meanwhile"
    slow = subprocess.Popen([BIN, "find-break", "--", "sh", "-c", "echo $$ >running; sleep 60"],
                            cwd=p.root, env=p.env, start_new_session=True,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    while not list(cache.glob("*/running")):
        assert slow.poll() is None, slow.communicate()
    os.killpg(slow.pid, 9)
    slow.communicate()
    assert list(cache.iterdir())
    human(p, "find-break", "--", "true")
    assert not list(cache.iterdir())
    work = p.work()
    text = human(p, "find-break", "--", "true", cwd=work, code=1)
    assert "step" not in text, text


def same_size():
    """Python's saved bytecode is told apart by size and second only."""
    p = Project()
    p.env["XDG_CACHE_HOME"] = str(p.base / "cache")
    p.env.pop("PYTHONDONTWRITEBYTECODE", None)
    for n in range(1, 9):
        p.write("part.py", f"value = {n}\n")
        p.call("save", f"value {n}")
    data = p.call("find-break", "--", "python3", "-c", "import part; assert part.value < 5")["data"]
    assert data["broke_in"]["intent"] == "value 5", data


def on_a_terminal():
    p = Project()
    p.write("a", "a\n")
    p.write("b", "b\n")
    code, text = on_terminal(p, "", "save", "--path", "a")
    assert code == 0 and "b" not in text.split("Still unsaved")[0].split("Saved")[-1], text
    assert saved(p, "a") and not saved(p, "b")


if __name__ == "__main__":
    for part in (save_path, read_saves, find_break, same_size, on_a_terminal):
        part()
        print("ok", part.__name__)
    print("PASS test_everyday_0110")
