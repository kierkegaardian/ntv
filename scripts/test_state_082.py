#!/usr/bin/env python3
"""0.8.2 "which state is this" regressions: read and search say when they
answer from the last save, redo says when unsaved edits come back, restore
previews show permission-only changes, human history day filters use the
local day shown, and commands run below the top folder say which path they
used. Requires NTV_BIN. Disposable projects only (own NTV_DATA_DIR under
TMPDIR); fake data only.
"""
import os
from pathlib import Path
import subprocess
from qualification_support import BIN, Project
from test_human_080 import bare, typed

TIMEOUT = 120


def split(p, *args, cwd=None, code=0):
    """Run without --json and no terminal; return (stdout, stderr)."""
    r = subprocess.run([BIN, *map(str, args)], cwd=cwd or p.root, env=p.env,
                       stdin=subprocess.DEVNULL, capture_output=True, text=True,
                       timeout=TIMEOUT)
    assert r.returncode == code, (args, r.returncode, r.stdout, r.stderr)
    return r.stdout, r.stderr


def read_and_search_say_last_save():
    p = Project()
    p.write("app", "two canary-082-a\n")
    p.call("save", "two")
    out, err = split(p, "read", "app")
    assert out == "two canary-082-a\n" and "Note" not in err, (out, err)
    out, err = split(p, "search", "canary-082-a")
    assert "app:1:" in out and "Note" not in err, (out, err)
    p.write("app", "three canary-082-b\n")
    out, err = split(p, "read", "app")
    assert out == "two canary-082-a\n", out  # still the saved bytes
    assert "as of the last save" in err and "unsaved changes" in err, err
    # An earlier save is what was asked for: no note.
    assert "Note" not in split(p, "read", "app", "--at", "2")[1]
    out, err = split(p, "search", "canary-082-b")
    assert out.strip() == "" and "from the last save" in err, (out, err)
    # Scripts: unchanged JSON, no note.
    r = subprocess.run([BIN, "--json", "read", "app"], cwd=p.root, env=p.env,
                       capture_output=True, text=True, timeout=TIMEOUT, check=True)
    assert r.stderr == "" and '"bytes_base64"' in r.stdout, r
    r = subprocess.run([BIN, "--json", "search", "canary-082-a"], cwd=p.root, env=p.env,
                       capture_output=True, text=True, timeout=TIMEOUT, check=True)
    assert r.stderr == "" and '"matches"' in r.stdout, r
    # A file removed here is also an unsaved change.
    (p.root / "app").unlink()
    assert "unsaved changes" in split(p, "read", "app")[1]


def read_note_never_follows_a_link_outside():
    """Review round 1 (P1): the note comes from the caller's own status, not
    from opening the typed path, so a linked folder cannot make it depend on
    bytes outside the project."""
    notes = []
    for outside_text in ("saved canary-082-c\n", "different canary-082-d\n"):
        p = Project()
        p.write("d/f", "saved canary-082-c\n")
        p.call("save", "with a folder")
        outside = Path(p.root).parent / ("outside-" + os.urandom(4).hex())
        outside.mkdir()
        (outside / "f").write_text(outside_text)
        (Path(p.root) / "d" / "f").unlink()
        (Path(p.root) / "d").rmdir()
        (Path(p.root) / "d").symlink_to(outside)
        out, err = split(p, "read", "d/f")
        assert out == "saved canary-082-c\n", out
        notes.append(err)
        (outside / "f").unlink()
        outside.rmdir()
    assert notes[0] == notes[1] and "Note" in notes[0], notes


def redo_says_edits_are_back():
    p = Project()
    p.write("app", "two\n")
    p.call("save", "two")
    p.write("app", "three\n")
    p.call("undo")
    assert (p.root / "app").read_text() == "two\n"
    code, out = typed(p.root, p.env, b"n\n", "redo")
    assert code == 0 and "come back unsaved" in out, out
    out = bare(p.root, p.env, "redo", "--yes")
    assert "unsaved edits are back" in out and "ntv save" in out, out
    assert (p.root / "app").read_text() == "three\n"
    assert p.call("status")["data"]["changes"] == [{"path": "app", "kind": "changed"}]
    # Redo of a saved change keeps the ordinary wording.
    p.call("save", "three")
    p.call("undo")
    out = bare(p.root, p.env, "redo", "--yes")
    assert "Redid the change" in out and "unsaved edits are back" not in out, out


def restore_preview_shows_permissions():
    p = Project()
    p.write("app", "same\n")
    os.chmod(p.root / "app", 0o600)
    p.call("save", "private")
    os.chmod(p.root / "app", 0o644)
    p.call("save", "readable")
    out = bare(p.root, p.env, "restore", "2", "--path", "app", "--preview")
    assert "changed: app (permissions 0644 → 0600)" in out, out
    assert "(same content)" in out and "--- " not in out, out
    assert "for --plan" in out, out
    code, out = typed(p.root, p.env, b"n\n", "restore", "2", "--path", "app")
    assert code == 0 and "app (permissions 0644 → 0600)" in out, out
    help_text = bare(p.root, p.env, "restore", "--help")
    assert "--json it also gives the plan for --plan" in help_text, help_text
    assert "plain copy, not a project" in help_text, help_text
    for command, words in (("read", "last saved"), ("search", "last save")):
        assert words in bare(p.root, p.env, command, "--help")


def history_days_match_what_is_shown():
    import json
    from datetime import datetime, timezone
    p = Project()
    p.write("app", "x\n")
    p.call("save", "dated canary-082-c")
    entry = p.call("history")["data"]["history"][-1]
    utc_day = datetime.fromisoformat(entry["time"].replace("Z", "+00:00")) \
        .astimezone(timezone.utc).date().isoformat()
    crossed = 0
    # UTC+14 and UTC-12: at any time of day one of them is on another day.
    for zone in ("Etc/GMT-14", "Etc/GMT+12"):
        env = {**p.env, "TZ": zone}
        shown = subprocess.run([BIN, "history", "--limit", "1"], cwd=p.root, env=env,
                               capture_output=True, text=True, timeout=TIMEOUT,
                               check=True).stdout
        day = shown.splitlines()[1].split()[0]
        crossed += day != utc_day
        out = subprocess.run([BIN, "history", "--since", day, "--until", day], cwd=p.root,
                             env=env, capture_output=True, text=True, timeout=TIMEOUT,
                             check=True).stdout
        assert "dated canary-082-c" in out, (zone, day, out)
        # Scripts keep UTC days.
        r = subprocess.run([BIN, "--json", "history", "--since", utc_day, "--until", utc_day],
                           cwd=p.root, env=env, capture_output=True, text=True,
                           timeout=TIMEOUT, check=True)
        assert json.loads(r.stdout)["data"]["history"], r.stdout
    assert crossed >= 1, utc_day
    assert "local day" in bare(p.root, p.env, "history", "--help")


def paths_below_the_top_folder_are_named():
    p = Project()
    p.write("app", "top\n")
    p.write("src/app", "below\n")
    p.call("save", "two apps")
    out, err = split(p, "read", "app", cwd=p.root / "src")
    assert out == "top\n", out
    assert "this uses app (you are in src/; for the one here, give src/app)" in err, err
    assert err.count("Note:") == 1, err
    # From the top folder: no note.
    assert "Note" not in split(p, "read", "app")[1]
    # A change names its target before it is confirmed.
    p.write("app", "edited\n")
    code, out = typed(p.root / "src", p.env, b"n\n", "restore", "current", "--path", "app")
    assert code == 0 and out.index("this uses app") < out.index("Apply this restore?"), out
    assert (p.root / "app").read_text() == "edited\n"
    # Failure: the existing hint, once, with the same words for any name.
    _, err = split(p, "read", "zz-missing", cwd=p.root / "src", code=1)
    assert err.count("src/zz-missing") == 1 and "Note:" not in err, err
    # Scripts get nothing on standard error.
    r = subprocess.run([BIN, "--json", "read", "app"], cwd=p.root / "src", env=p.env,
                       capture_output=True, text=True, timeout=TIMEOUT, check=True)
    assert r.stderr == "", r.stderr


def denied_paths_get_the_same_words():
    """A restricted worker below its top folder: a granted path and an
    ungranted one get notes and failures that differ only by the name."""
    p = Project()
    p.write("secret-082", "canary-082-denied\n")
    p.write("sub/edit", "x\n")
    p.call("save", "files")
    work = p.work()
    (work / "sub").mkdir(exist_ok=True)
    one = split(p, "read", "nope-a", cwd=work / "sub", code=1)[1]
    two = split(p, "read", "secret-082", cwd=work / "sub", code=1)[1]
    assert "canary-082-denied" not in one + two
    assert one.replace("nope-a", "X") == two.replace("secret-082", "X"), (one, two)
    # The granted file read from below gets the note; the words come from
    # what was typed, so they cannot depend on what exists.
    _, err = split(p, "read", "edit", cwd=work / "sub")
    assert "this uses edit (you are in sub/; for the one here, give sub/edit)" in err, err


if __name__ == "__main__":
    assert Path(BIN).exists(), BIN
    for check in (read_and_search_say_last_save, read_note_never_follows_a_link_outside,
                  redo_says_edits_are_back,
                  restore_preview_shows_permissions, history_days_match_what_is_shown,
                  paths_below_the_top_folder_are_named, denied_paths_get_the_same_words):
        check()
        print(f"ok {check.__name__}")
    print("PASS test_state_082")
