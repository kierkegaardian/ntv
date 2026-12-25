#!/usr/bin/env python3
"""`ntv sync` as people and scripts use it: two data directories stand for
two computers, one folder for the server. Requires NTV_BIN.

NTV_SYNC_PLACE=HOST:FOLDER (with NTV_SYNC_SSH=PROGRAM) runs the round trip
against a real server instead; the folder must not exist yet and is left."""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import uuid

BIN = Path(os.environ["NTV_BIN"]).resolve()


def call(root, env, *args, code=0, as_json=False):
    command = [BIN, *(["--json"] if as_json else []), *map(str, args)]
    result = subprocess.run(command, cwd=root, env=env, stdin=subprocess.DEVNULL,
                            capture_output=True, text=True, timeout=300)
    assert result.returncode == code, (args, result.returncode, result.stdout, result.stderr)
    if as_json:
        reply = json.loads(result.stdout)
        assert result.stderr == "", result.stderr
        return reply
    return result.stdout + result.stderr


def edit(root, env, name, text):
    """A save that waits for `ntv sync`; test_team_0110.py has the usual ones."""
    (root / name).write_text(text)
    call(root, env, "save", "--no-sync", f"changed {name}: {text.strip(chr(0)).strip()}")


def picture(root, env, text):
    """Not text: there is no file with both versions of it."""
    edit(root, env, "picture", f"\0{text}")


def round_trip(a, b, place, extra):
    root, env = a
    other, other_env = b
    before = call(root, env, "sync", code=1)
    assert "ntv sync --to HOST:FOLDER" in before, before
    assert "sync" not in call(root, env, "status", as_json=True)["data"]
    sent = call(root, env, "sync", "--to", place, *extra)
    assert "Sent: 2 save(s)" in sent and "is now the same here and at" in sent, sent
    assert "Synced: the project as last saved is at" in call(root, env, "status")

    help_text = call(root, env, "sync", "get", "--help")
    assert "HOST:FOLDER" in help_text and "NEW_DIR" in help_text, help_text
    got = call(other.parent, other_env, "sync", "get", place, other.name, *extra)
    assert "2 save(s), 2 file(s)" in got and "ntv work share" in got, got
    assert (other / "notes.txt").read_text() == (root / "notes.txt").read_text()
    assert (other / "tool.sh").stat().st_mode & 0o777 == 0o755

    edit(other, other_env, "notes.txt", "from the second computer\n")
    status = call(other, other_env, "status")
    assert "yet: 1 save(s)" in status and "Send them: ntv sync" in status, status
    assert call(other, other_env, "status", as_json=True)["data"]["sync"]["unsent"] == 1
    reply = call(other, other_env, "sync", as_json=True)
    assert reply["command"] == "sync" and reply["outcome"] == "completed", reply
    assert [s["changed"] for s in reply["data"]["sent"]] == [1], reply
    text = call(root, env, "sync")
    assert "Brought in: 1 save(s)" in text and "from the second computer" in text, text
    assert (root / "notes.txt").read_text() == "from the second computer\n"
    assert call(root, env, "sync").startswith("Nothing new."), "a repeated sync"


def combined(a, b):
    """Both have new saves: one sync here and one there, and they agree."""
    root, env = a
    other, other_env = b
    lines = [f"line {n}\n" for n in range(9)]
    edit(root, env, "long.txt", "".join(lines))
    call(root, env, "sync")
    call(other, other_env, "sync")
    edit(root, env, "long.txt", "".join(["first here\n", *lines[1:]]))
    call(root, env, "sync")
    edit(other, other_env, "long.txt", "".join([*lines[:-1], "last there\n"]))
    edit(other, other_env, "own.txt", "only there\n")
    text = call(other, other_env, "sync")
    for part in ("Brought in: 1 save(s)", "Combined with the changes made here, as: 1 save(s)",
                 "merged: long.txt", "Sent: 1 save(s)", "is now the same here and at"):
        assert part in text, text
    assert "went on without" not in call(other, other_env, "status")
    call(root, env, "sync")
    both = "".join(["first here\n", *lines[1:-1], "last there\n"])
    for folder in (root, other):
        assert (folder / "long.txt").read_text() == both
        assert (folder / "own.txt").read_text() == "only there\n"
    assert call(root, env, "sync").startswith("Nothing new.")


def chosen(a, b):
    """The same line changed on both: a choice for each file, once."""
    root, env = a
    other, other_env = b
    for answer, want in (("--mine", "b\n"), ("--theirs", "a\n")):
        edit(root, env, "notes.txt", f"a {answer}\n")
        call(root, env, "sync")
        edit(other, other_env, "notes.txt", f"b {answer}\n")
        edit(other, other_env, "own.txt", f"with {answer}\n")
        text = call(other, other_env, "sync", answer, "own.txt", code=1)
        assert "own.txt needs no decision" in text, text
        data = call(other, other_env, "sync", answer, "notes.txt", as_json=True)["data"]
        assert len(data["combined"]) == 1 and data["left_out"] == [], data
        call(root, env, "sync")
        for folder in (root, other):
            assert (folder / "notes.txt").read_text() == want.replace("\n", f" {answer}\n")
            assert (folder / "own.txt").read_text() == f"with {answer}\n"


def asked(a, b):
    """On a terminal the same choice is a question."""
    root, env = a
    other, other_env = b
    picture(root, env, "from a\n")
    call(root, env, "sync")
    picture(other, other_env, "from b\n")

    def answer(text):
        leader, follower = os.openpty()
        try:
            process = subprocess.Popen([BIN, "sync"], cwd=other, env=other_env, stdin=follower,
                                       stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
            os.write(leader, text.encode())
            return process.communicate(timeout=60)[0], process.returncode
        finally:
            os.close(leader)
            os.close(follower)

    text, code = answer("\n")
    assert code == 3 and "Nothing was changed" in text, text
    assert (other / "picture").read_text() == "\0from b\n"
    text, code = answer("what\nm\n")
    assert code == 0 and "leaves no file with both versions" in text, text
    assert text.count("[m] the one here") == 2 and "Sent: 1 save(s)" in text, text
    call(root, env, "sync")
    assert (root / "picture").read_text() == "\0from b\n"


def both_changed(a, b):
    root, env = a
    other, other_env = b
    picture(root, env, "one way\n")
    call(root, env, "sync")
    picture(other, other_env, "the other way\n")
    text = call(other, other_env, "sync", code=3)
    for part in ("Nothing was changed", "Only on this computer:", "the other way",
                 "Only there:", "one way", "Choose a version of:", "picture",
                 "--mine", "--theirs"):
        assert part in text, text
    reply = call(other, other_env, "sync", code=3, as_json=True)
    assert reply["error"]["code"] == "SYNC_BOTH_CHANGED", reply
    assert len(reply["data"]["both"]["here"]) == len(reply["data"]["both"]["there"]) == 1
    assert [f["path"] for f in reply["data"]["both"]["files"]] == ["picture"], reply
    assert (other / "picture").read_text() == "\0the other way\n"
    report = call(other, other_env, "sync", "--take-theirs", as_json=True)["data"]
    assert (other / "picture").read_text() == "\0one way\n"
    copy = other.parent / "set-aside"
    number = report["set_aside"][0]["number"]
    call(other, other_env, "restore", f"#{number}", "--to", copy)
    assert (copy / "picture").read_text() == "\0the other way\n"
    # "The same" is said of the project, never of the save it left out.
    for args in (["sync"], ["status"]):
        text = call(other, other_env, *args)
        assert f"went on without them: 1 save(s) in this computer's history, #{number}" in text, text
    data = call(other, other_env, "status", as_json=True)["data"]["sync"]
    assert data["left_out"] == [number] and data["unsent"] == 0, data


def unsaved_edits(a, b):
    root, env = a
    other, other_env = b
    edit(root, env, "notes.txt", "newer\n")
    call(root, env, "sync")
    (other / "notes.txt").write_text("not saved\n")
    text = call(other, other_env, "sync", code=1)
    assert "notes.txt" in text and "Nothing was changed" in text, text
    reply = call(other, other_env, "sync", code=1, as_json=True)
    assert reply["error"]["code"] == "UNSAVED_CHANGES", reply
    assert reply["data"]["paths"] == ["notes.txt"], reply
    assert (other / "notes.txt").read_text() == "not saved\n"
    (other / "notes.txt").rename(other.parent / "kept")
    (other / "extra.txt").write_text("elsewhere\n")
    text = call(other, other_env, "sync")
    assert "unsaved changes to 1 file(s) were kept" in text, text
    assert (other / "notes.txt").read_text() == "newer\n"
    (other / "extra.txt").unlink()


def refusals(a, b, place):
    root, env = a
    other, other_env = b
    base = root.parent
    reply = call(root, env, "--request-id", uuid.uuid4(), "sync", code=2, as_json=True)
    assert reply["error"]["code"] == "INVALID_ARGUMENTS", reply
    call(root, env, "sync", "--ssh", "wrapper", code=2)
    for bad in ("-oProxyCommand=x:y", "host:", "a b:c"):
        call(root, env, "sync", f"--to={bad}", code=1)
    no_ssh = base / "no-ssh"
    no_ssh.write_text("#!/bin/sh\necho 'host is down' >&2\nexit 255\n")
    no_ssh.chmod(0o755)
    reply = call(root, env, "sync", "--to", "host:x", "--ssh", no_ssh, code=1, as_json=True)
    assert reply["error"]["code"] == "SYNC_UNREACHABLE" and reply["error"]["retryable"], reply
    assert "host is down" in reply["error"]["message"], reply
    # A place that failed is not remembered.
    assert call(root, env, "status", as_json=True)["data"]["sync"]["unsent"] == 0
    # Nor is one that has saves this computer set aside.
    second = base / "second-place"
    call(other, other_env, "sync")
    edit(other, other_env, "notes.txt", "to the second place\n")
    call(other, other_env, "sync", "--to", second)
    edit(root, env, "notes.txt", "to the first place\n")
    call(root, env, "sync")
    call(other, other_env, "sync", "--to", place, "--take-theirs")
    reply = call(other, other_env, "sync", "--to", second, code=3, as_json=True)
    assert reply["error"]["code"] == "SYNC_LEFT_OUT", reply
    assert len(reply["data"]["left_out"]["numbers"]) == 1, reply
    text = call(other, other_env, "sync", "--to", second, code=3)
    assert "went on without here: #" in text and "HOST:NEW_FOLDER" in text, text
    # The folder a shell is in is not replaced under it.
    here = base / "here"
    here.mkdir()
    fresh = {**env, "NTV_DATA_DIR": str(base / "here-data")}
    assert "you are in that folder" in call(here, fresh, "sync", "get", place, ".", code=1)
    # The same project is not fetched twice, nor into another project.
    call(base, env, "sync", "get", place, "again", code=1)
    call(root, env, "sync", "get", place, "inside", code=1)
    assert not (base / "again").exists() and not (root / "inside").exists()
    # Agents cannot sync, and nothing about it shows in their status.
    call(root, env, "share", "notes.txt", "--with", "worker", "--read",
         "--principal-type", "agent")
    work = call(root, env, "work", "read notes", "--with", "worker",
                as_json=True)["data"]["work"]
    agent = Path(work["directory"])
    for args in (["sync"], ["sync", "--to", place], ["sync", "get", place, base / "stolen"]):
        reply = call(agent, env, *args, code=1, as_json=True)
        assert reply["error"]["code"] == "UNAVAILABLE", reply
    assert not (base / "stolen").exists()
    assert "sync" not in call(agent, env, "status", as_json=True)["data"]
    assert "ntv sync" in call(root, env, "pull", code=2)


def computer(base, name):
    home = base / name
    home.mkdir()
    return home / "project", {**os.environ, "NTV_DATA_DIR": str(home / "data")}


def main():
    with tempfile.TemporaryDirectory(prefix="ntv-sync-") as temp:
        base = Path(temp)
        a, b = computer(base, "a"), computer(base, "b")
        root, env = a
        root.mkdir()
        (root / "notes.txt").write_text(f"FAKE-FIRST-{uuid.uuid4()}\n")
        (root / "tool.sh").write_text("#!/bin/sh\n")
        (root / "tool.sh").chmod(0o755)
        call(root, env, "start")
        edit(root, env, "notes.txt", f"FAKE-SECOND-{uuid.uuid4()}\n")
        place = os.environ.get("NTV_SYNC_PLACE", str(base / "server" / "project"))
        program = os.environ.get("NTV_SYNC_SSH")
        round_trip(a, b, place, ["--ssh", program] if program else [])
        print("ok round_trip")
        for part in (combined, chosen, asked, both_changed):
            part(a, b)
            print("ok", part.__name__)
        unsaved_edits(a, b)
        print("ok unsaved_edits")
        if "NTV_SYNC_PLACE" not in os.environ:
            refusals(a, b, place)
            print("ok refusals")
        for root, env in (a, b):
            call(root, env, "admin", "verify")
            assert call(root, env, "status", as_json=True)["data"]["changes"] == []
    print("PASS test_sync")


if __name__ == "__main__":
    main()
