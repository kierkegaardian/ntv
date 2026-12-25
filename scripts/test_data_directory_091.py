#!/usr/bin/env python3
"""0.9.1: a project used with another NTV data directory. `status`, `doctor`,
`usage`, `sync` and agent work agree about it, and none of them
says the project is broken or not synced. Requires NTV_BIN. Disposable
projects only; fake data only.
"""
import json
import os
from pathlib import Path
import subprocess
from qualification_support import BIN, Project

SAYS = "is not the one this project belongs to"


def ntv(p, env, *args, code=0, cwd=None):
    r = subprocess.run([BIN, *map(str, args)], cwd=cwd or p.root, env=env,
                       stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=120)
    assert r.returncode == code, (args, r.returncode, r.stdout, r.stderr)
    return r.stdout + r.stderr


def refused(p, env, *args):
    reply = json.loads(ntv(p, env, "--json", *args, code=1))
    assert reply["error"]["code"] == "INVALID_BINDING", (args, reply)
    assert SAYS in reply["error"]["message"], (args, reply)
    text = ntv(p, env, *args, code=1)
    assert "set NTV_DATA_DIR" in text and "Do not edit .ntv" in text, text


def other_environments(p):
    """NTV_DATA_DIR naming another folder, and not set at all."""
    named = {**p.env, "NTV_DATA_DIR": str(p.base / "elsewhere")}
    home = p.base / "home"
    home.mkdir()
    unset = {k: v for k, v in p.env.items() if k not in ("NTV_DATA_DIR", "XDG_DATA_HOME")}
    unset["HOME"] = str(home)
    return [(named, p.base / "elsewhere"), (unset, home / ".local/share/ntv")]


def every_command_tells_the_same():
    p = Project()
    place = p.base / "place"
    p.write("app", "two\n")
    p.call("save", "two")
    p.call("sync", "--to", place)
    p.call("work", "share", "app", "--with", "bot", "--read", "--write", "--kind", "agent")
    p.call("work", "new", "task", "--with", "bot", "--name", "task")
    assert "data_directory" not in p.call("status")["data"]
    for env, data in other_environments(p):
        text = ntv(p, env, "status")
        assert "Last save: #" in text and str(data) in text and SAYS in text, text
        assert "Synced" not in text and "NTV_DATA_DIR" in text, text
        told = json.loads(ntv(p, env, "--json", "status"))["data"]
        assert told["data_directory"] == {"in_use": str(data), "matches_project": False}, told
        assert "sync" not in told, told
        session = p.call("work", "show", "task")["data"]["work"]["session_id"]
        for args in (["doctor"], ["usage"], ["sync"], ["sync", "--to", place],
                     ["work", "new", "second", "--with", "bot", "--name", "second"],
                     ["work", "run", "task", "--", "true"],
                     ["work", "access", "replace", session]):
            refused(p, env, *args)
        assert not (data / "sync").exists() and not (data / "views").exists()
        # Saving goes on; the right data directory sees it.
        p.write("app", f"saved with {data.name}\n")
        ntv(p, env, "save", f"with {data.name}")
        assert p.call("status")["data"]["sync"]["unsent"] >= 1
    assert p.call("doctor")["outcome"] == "completed"
    assert [w["name"] for w in p.call("work", "list")["data"]["works"]] == ["task"]
    assert len(p.call("sync")["data"]["sent"]) == 2


def another_copy_there_is_not_this_one():
    """The same project in another data directory, synced with another folder."""
    p = Project()
    first = p.base / "first-disk"
    p.call("sync", "--to", first)
    p.write("app", "not sent\n")
    p.call("save", "not sent", "--no-sync")
    own = p.call("status")["data"]["sync"]
    assert own["unsent"] == 1, own
    p.call("backup", "--output", p.base / "copy.ntvb")
    there = {**p.env, "NTV_DATA_DIR": str(p.base / "there")}
    project = json.loads(ntv(p, there, "--json", "admin", "backup", "restore", p.base / "copy.ntvb",
                             "--store", p.base / "store-there", cwd=p.base))["data"]["project_id"]
    ntv(p, there, "admin", "recover", project, "--to", p.base / "copy", cwd=p.base)
    ntv(p, there, "sync", "--to", p.base / "second-disk", cwd=p.base / "copy")
    told = json.loads(ntv(p, there, "--json", "status"))["data"]
    assert "sync" not in told and told["data_directory"]["matches_project"] is False, told
    text = ntv(p, there, "status")
    assert "second-disk" not in text and "Synced" not in text and SAYS in text, text
    assert p.call("status")["data"]["sync"] == own


def odd_names_and_links():
    p = Project()
    p.call("sync", "--to", p.base / "place")
    env = {os.fsencode(k): os.fsencode(v) for k, v in p.env.items()}
    env[b"NTV_DATA_DIR"] = os.fsencode(p.base) + b"/unusual-\xff"
    for args in (["status"], ["--json", "status"], ["doctor"], ["--json", "doctor"]):
        r = subprocess.run([BIN, *args], cwd=p.root, env=env, stdin=subprocess.DEVNULL,
                           capture_output=True, timeout=120)
        assert r.returncode == ("doctor" in args) and b"panicked" not in r.stderr, (args, r)
    # Reached through a link: the same project, by a path NTV does not write to.
    alias, real = p.base / "alias", p.env["NTV_DATA_DIR"]
    alias.symlink_to(real)
    linked = {**p.env, "NTV_DATA_DIR": str(alias)}
    told = json.loads(ntv(p, linked, "--json", "status"))["data"]
    assert told["data_directory"] == {"in_use": str(alias), "matches_project": None,
                                      "real_path": real}, told
    assert "sync" not in told, told
    p.write("app", "two\n")
    for args in (["status"], ["doctor"], ["sync"], ["save", "two"]):
        text = ntv(p, linked, *args, code=int(args != ["status"]))
        assert f"is really {real}" in text and "et NTV_DATA_DIR to" in text, (args, text)
        assert "Saving works" not in text, text


    # A link to some other data directory: the path comes first.
    other = p.base / "other"
    other.mkdir(mode=0o700)
    alias.unlink()
    alias.symlink_to(other)
    text = ntv(p, linked, "status")
    assert f"is really {other}" in text and "Saving works" not in text, text


def an_agent_is_told_nothing_about_it():
    p = Project()
    work = p.work()
    alias = p.base / "alias"
    alias.symlink_to(p.env["NTV_DATA_DIR"])
    linked = {**p.env, "NTV_DATA_DIR": str(alias)}
    reply = json.loads(ntv(p, linked, "--json", "work", "run", "missing", "--", "true",
                           code=1, cwd=work))
    assert reply["error"]["code"] == "UNAVAILABLE" and "data" not in reply["error"]["message"], reply
    assert "data_directory" not in json.loads(ntv(p, linked, "--json", "status", cwd=work))["data"]


def an_upgrade_keeps_its_backup_with_the_project():
    old = os.environ.get("NTV_ROLLBACK_BIN")
    if not old:
        print("not run: an_upgrade_keeps_its_backup_with_the_project (needs NTV_ROLLBACK_BIN)")
        return
    p = Project(start_with=old)
    there = {**p.env, "NTV_DATA_DIR": str(p.base / "there")}
    refused(p, there, "admin", "upgrade")
    assert not (p.base / "there").exists()
    # A store named by its path is upgraded wherever it is.
    done = json.loads(ntv(p, there, "--json", "admin", "upgrade", "--store", p.store, cwd=p.base))
    assert done["data"]["backup"].startswith(str(p.base / "there")), done


def an_unreadable_registry_does_not_hide_the_status():
    p = Project()
    data = Path(p.env["NTV_DATA_DIR"])
    (data / "registry.json").write_text("{")
    text = ntv(p, p.env, "status")
    assert "Last save: #" in text and "cannot read its list of projects" in text, text
    told = json.loads(ntv(p, p.env, "--json", "status"))["data"]["data_directory"]
    assert told == {"in_use": str(data), "matches_project": None}, told


if __name__ == "__main__":
    os.umask(0o077)
    every_command_tells_the_same()
    another_copy_there_is_not_this_one()
    odd_names_and_links()
    an_agent_is_told_nothing_about_it()
    an_upgrade_keeps_its_backup_with_the_project()
    an_unreadable_registry_does_not_hide_the_status()
    print("data directory checks passed")
