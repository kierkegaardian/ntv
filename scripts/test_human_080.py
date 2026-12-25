#!/usr/bin/env python3
"""0.8.0 simpler-for-people regressions (NTV-019): save without a
description, plain diff, start questions about generated folders and
symbolic links, Git-habit guidance, per-command help, newest-first history,
path hints and restore polish. Requires NTV_BIN. Disposable projects only.
"""
import json
import os
from pathlib import Path
import subprocess
import tempfile
import uuid
from qualification_support import BIN, Project
from ux_support import human, plain

PROMPT_TIMEOUT = 120


def bare(root, env, *args, code=0, stdin=subprocess.DEVNULL):
    r = subprocess.run([BIN, *map(str, args)], cwd=root, env=env, stdin=stdin,
                       capture_output=True, text=True, timeout=PROMPT_TIMEOUT)
    assert r.returncode == code, (args, r.returncode, r.stdout, r.stderr)
    return plain(r.stdout + r.stderr, args)


def typed(root, env, keys, *args):
    """Run with a pseudo-terminal as standard input and type `keys` (bytes)."""
    leader, follower = os.openpty()
    try:
        process = subprocess.Popen([BIN, *map(str, args)], cwd=root, env=env, stdin=follower,
                                   stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        os.write(leader, keys)
        try:
            out, err = process.communicate(timeout=PROMPT_TIMEOUT)
        except subprocess.TimeoutExpired:
            process.kill()
            process.communicate()
            raise
    finally:
        os.close(leader)
        os.close(follower)
    return process.returncode, plain(out + err, args)


def fresh():
    temp = tempfile.TemporaryDirectory(prefix="ntv-human-")
    root = Path(temp.name) / "project"
    root.mkdir()
    env = {**os.environ, "NTV_DATA_DIR": str(Path(temp.name) / "data")}
    return temp, root, env


def listed(root, env):
    r = subprocess.run([BIN, "--json", "list"], cwd=root, env=env, capture_output=True,
                       text=True, timeout=60, check=True)
    return json.loads(r.stdout)["data"]["paths"]


def save_without_a_description():
    p = Project()
    p.write("a.txt", "1\n")
    out = human(p, "save")
    assert "Saved #2: added a.txt" in out and "ntv undo" in out, out
    assert "Nothing to save" in human(p, "save")
    p.write("a.txt", "2\n")
    p.write("b.txt", "2\n")
    code, out = typed(p.root, p.env, b"login works\n", "save")
    assert code == 0 and "What works now?" in out and ": login works" in out and "Saved #" in out, out
    p.write("a.txt", "3\n")
    code, out = typed(p.root, p.env, b"\n", "save")
    assert code == 0 and ": changed a.txt" in out and "Saved #" in out, out
    # Scripts state their intent; a named request never gets a made-up one.
    p.write("a.txt", "4\n")
    reply = p.call("save", code=2)
    assert reply["error"]["code"] == "INVALID_ARGUMENTS", reply
    rid = str(uuid.uuid4())
    out = human(p, "--request-id", rid, "save", code=2)
    assert "describe the save" in out, out
    first = p.call("--request-id", rid, "save", "four")
    p.write("a.txt", "5\n")
    assert p.call("--request-id", rid, "save", "four")["data"] == first["data"]
    assert p.call("status")["data"]["changes"] == [{"path": "a.txt", "kind": "changed"}]
    # Quotes print as typed; control characters never raw.
    out = human(p, "save", "don't \"break\" \x1b[31m")
    assert "don't \"break\" \\u{1b}[31m" in out, out


def plain_diff_shows_unsaved_work():
    p = Project()
    p.write("a.txt", "first\n")
    p.call("save", "first draft")
    before = p.call("diff")["data"]
    out = human(p, "diff")
    assert out.startswith('No unsaved changes. The last change, #2 "first draft":'), out
    assert "+first" in out, out
    p.write("a.txt", "se\"co\tnd\\\n")
    out = human(p, "diff")
    assert out.startswith('Unsaved changes since #2 "first draft":'), out
    assert "-first" in out and "+se\"co\tnd\\" in out, out
    assert human(p, "diff", "--unsaved").splitlines()[1:] == out.splitlines()[1:]
    # Scripts keep the earlier meaning of a plain diff.
    assert p.call("diff")["data"] == before


def habits_get_the_ntv_command():
    p = Project()
    for word, instead in (("commit", "ntv save"), ("log", "ntv history"),
                          ("checkout", "ntv undo"), ("push", "ntv export-git"),
                          ("init", "ntv start"), ("add", "ntv save")):
        out = human(p, word, code=2)
        assert f"there is no `ntv {word}` command" in out and instead in out, out
    assert "similar subcommand" in human(p, "sav", "x", code=2)
    reply = subprocess.run([BIN, "--json", "commit"], cwd=p.root, env=p.env,
                           capture_output=True, text=True)
    assert json.loads(reply.stdout)["error"]["code"] == "INVALID_ARGUMENTS", reply.stdout
    assert p.call("history")["data"]["history"][-1]["action"] == "start"  # nothing ran


def help_is_for_people_and_options_still_work():
    p = Project()
    top = human(p, "--help")
    assert top.count("--request-id <ID>") == 1 and "Mostly for scripts and agents" in top, top
    for command in (["save"], ["undo"], ["history"], ["work", "list"], ["admin", "verify"]):
        out = human(p, *command, "--help")
        assert "--request-id <ID>" not in out and "Scripts and agents: --json" in out, out
    before = p.call("history")["data"]
    human(p, "save", "--help")
    human(p, "save", "-h")
    assert p.call("history")["data"] == before  # help never runs the command
    p.write("a.txt", "1\n")
    rid = str(uuid.uuid4())
    done = p.call("save", "after options", "--request-id", rid, "--verbose")
    again = p.call("save", "after options", "--request-id", rid, "--verbose")
    assert again["data"] == done["data"] and done["data"]["changed"] == 1, (done, again)


def start_asks_about_generated_folders():
    def make():
        temp, root, env = fresh()
        (root / "node_modules/x").mkdir(parents=True)
        (root / "node_modules/x/i.js").write_text("junk\n")
        (root / "dist").mkdir()
        (root / "dist/o.js").write_text("o\n")
        (root / "src").mkdir()
        (root / "src/a.js").write_text("code\n")
        (root / "a.log").write_text("l\n")
        (root / ".gitignore").write_text("node_modules\n*.log\n/dist/\nsrc/gen\n")
        return temp, root, env
    temp, root, env = make()
    code, out = typed(root, env, b"\n", "start")
    assert code == 0 and "  node_modules" in out and "  dist" in out, out
    assert "Left out of saves: node_modules, dist" in out and "*.log" in out, out
    assert listed(root, env) == [".gitignore", "a.log", "src/a.js"]
    assert (root / "node_modules/x/i.js").read_text() == "junk\n"
    temp, root, env = make()
    code, out = typed(root, env, b"maybe\nn\n", "start")
    assert code == 0 and "Please answer y or n." in out and "Left out" not in out, out
    assert len(listed(root, env)) == 5
    # End of input is not a yes: nothing is started.
    temp, root, env = make()
    code, out = typed(root, env, b"\x04", "start")
    assert code == 1 and "nothing was changed" in out and not (root / ".ntv").exists(), out
    # No terminal, --json and explicit --exclude do exactly what was asked.
    temp, root, env = make()
    out = bare(root, env, "start")
    assert "Saved everything here, including what looks generated: node_modules, dist" in out, out
    assert len(listed(root, env)) == 5
    out = bare(root, env, "ignore", "node_modules")
    assert "1 file(s) of it were saved before; they stay on this computer" in out, out
    assert (root / "node_modules/x/i.js").exists() and len(listed(root, env)) == 4
    assert "already protected" in bare(root, env, "start", "--exclude", "dist", code=1)
    temp, root, env = make()
    code, out = typed(root, env, b"", "start", "--exclude", "dist")
    assert code == 0 and "look generated" not in out and "Left out of saves: dist" in out, out
    assert "node_modules/x/i.js" in listed(root, env)
    temp, root, env = make()
    code, out = typed(root, env, b"", "--request-id", str(uuid.uuid4()), "start")
    assert code == 0 and "look generated" not in out, out
    assert len(listed(root, env)) == 5


def start_with_symbolic_links():
    def make(count=2):
        temp, root, env = fresh()
        outside = Path(temp.name) / "outside"
        outside.write_text("FAKE-CANARY-OUTSIDE-080\n")
        (root / "src").mkdir()
        (root / "src/a.js").write_text("code\n")
        for i in range(count):
            os.symlink(outside, root / f"link{i:02}")
        os.symlink(Path(temp.name), root / "src/up")
        return temp, root, env, outside
    temp, root, env, outside = make(10)
    code, out = typed(root, env, b"\n", "start")
    assert code == 0 and "Found 11:" in out, out
    for i in range(10):  # every link left out was shown
        assert f"\n  link{i:02}\n" in out, out
    assert "\n  src/up\n" in out and listed(root, env) == ["src/a.js"], out
    assert os.readlink(root / "link00") == str(outside)
    search = subprocess.run([BIN, "--json", "search", "FAKE-CANARY"], cwd=root, env=env,
                            capture_output=True, text=True, check=True)
    assert json.loads(search.stdout)["data"]["matches"] == []
    temp, root, env, _ = make()
    code, out = typed(root, env, b"n\n", "start")
    assert code == 1 and "nothing was changed" in out and not (root / ".ntv").exists(), out
    # Scripts: a link not named stops the start; named links are left out.
    out = bare(root, env, "start", code=1)
    assert "symbolic links" in out and "ntv start --exclude PATH" in out, out
    assert not (root / ".ntv").exists()
    code, out = typed(root, env, b"", "start", "--exclude", "link00")
    assert code == 1 and "Found" not in out and not (root / ".ntv").exists(), out
    bare(root, env, "start", "--exclude", "link00", "--exclude", "link01", "--exclude", "src/up")
    assert listed(root, env) == ["src/a.js"]
    bare(root, env, "start", "--exclude", "src/up/project", code=1)


def history_is_newest_first():
    p = Project()
    for n in range(1, 4):
        p.write("a.txt", f"{n}\n")
        p.call("save", f"Draft {n}")
    p.call("save", "nothing new")
    out = human(p, "history")
    order = [line for line in out.splitlines() if line.startswith("#")]
    assert [o.split()[0] for o in order] == ["#4", "#3", "#2", "#1"], out
    assert "Operation" not in out
    out = human(p, "history", "--limit", "2")
    assert "#4  Draft 3" in out and "#2" not in out and "--offset 2" in out, out
    out = human(p, "history", "--limit", "2", "--offset", "2")
    assert "#2  Draft 1" in out and "#1  " in out and "#3" not in out, out
    assert "#3  Draft 2" in human(p, "history", "--text", "draft 2")
    assert "Operation  " in human(p, "history", "--details")
    # A big save lists its first files and counts the rest; --details all.
    for n in range(8):
        p.write(f"many/f{n}.txt", "x\n")
    p.call("save", "eight files")
    out = human(p, "history", "--limit", "1")
    assert "many/f4.txt" in out and "many/f5.txt" not in out, out
    assert "and 3 more file(s)" in out, out
    out = human(p, "history", "--path", "many/f7.txt")
    assert "many/f7.txt" in out and "and 3 more file(s)" in out, out  # the file asked about is shown
    out = human(p, "history", "--limit", "2", "--details")
    assert "many/f7.txt" in out and "more file(s)" not in out, out
    assert len(p.call("history")["data"]["history"][-1]["paths"]) == 8
    chronological = [h["state"] for h in p.call("history")["data"]["history"]]
    assert chronological == sorted(chronological)
    assert p.call("history", "--text", "draft 2")["data"]["history"] == []


def paths_and_restore():
    p = Project()
    p.write("src/a.txt", "1\n")
    p.call("save", "one")
    p.write("src/a.txt", "2\n")
    p.call("save", "two")
    out = bare(p.root / "src", p.env, "read", "a.txt", "--at", "2", code=1)
    assert "you are in src/ below it" in out and "use: src/a.txt" in out, out
    # The same words for a path that does not exist: no existence signal.
    other = bare(p.root / "src", p.env, "read", "zz.txt", "--at", "2", code=1)
    assert other.replace("zz.txt", "a.txt") == out, (out, other)
    assert "below it" not in bare(p.root, p.env, "read", "nope.txt", code=1)
    out = human(p, "restore", "2", "--path", "src/a.txt", "--preview")
    assert "Some(" not in out and "Plan:" not in out and "-2" in out and "+1" in out, out
    plan = p.call("restore", "2", "--path", "src/a.txt", "--preview")["data"]["plan"]
    assert len(plan) == 64
    out = human(p, "restore", "current", "--path", "src/a.txt")
    assert "already match that save" in out, out
    code, out = typed(p.root, p.env, b"n\n", "restore", "2", "--path", "src/a.txt")
    assert code == 0 and "This command changed nothing." in out, out
    assert (p.root / "src/a.txt").read_text() == "2\n"
    assert "Nothing is left out of saves" in human(p, "ignore", "--list")
    assert "folder already belongs to an NTV project" in bare(p.root / "src", p.env, "start", code=1)
    with tempfile.TemporaryDirectory(prefix="ntv-human-") as outside:
        out = bare(outside, p.env, "status", code=1)
        assert out.count("ntv start") == 1, out


if __name__ == "__main__":
    for check in (save_without_a_description, plain_diff_shows_unsaved_work,
                  habits_get_the_ntv_command, help_is_for_people_and_options_still_work,
                  start_asks_about_generated_folders, start_with_symbolic_links,
                  history_is_newest_first, paths_and_restore):
        check()
        print(f"ok {check.__name__}")
    print("PASS test_human_080")
