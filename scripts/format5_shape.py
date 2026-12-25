"""Format 5 storage shape (saves grow with the change) and policy and leakage
on format 5."""
import json
import os
from pathlib import Path
import tempfile

from format5_support import BIN, CANARY, OLD, call, history_bytes, new
from qualification_support import Project


def sized(binary, folders, files):
    """History bytes added by a one-file save and by its undo."""
    temp = tempfile.TemporaryDirectory(prefix="ntv-format5-size-")
    base = Path(temp.name)
    root, env = base / "project", {**os.environ, "NTV_DATA_DIR": str(base / "d")}
    for d in range(folders):
        (root / f"d{d:03}").mkdir(parents=True)
        for f in range(files):
            (root / f"d{d:03}" / f"f{f:04}.txt").write_text(f"file {d} {f}\n" * 4)
    call(binary, root, env, "start", "--store", base / "store")
    (root / "d007" / "f0003.txt").write_text("changed\n")
    first = history_bytes(base / "store")
    call(binary, root, env, "save", "one file")
    saved = history_bytes(base / "store")
    call(binary, root, env, "undo", "--yes")
    undone = history_bytes(base / "store")
    temp.cleanup()
    return first, saved - first, undone - saved


def saves_grow_with_the_change():
    report = {}
    for label, binary in (("format4", OLD), ("format5", BIN)):
        report[label] = {}
        for folders, files in ((10, 100), (40, 100)):
            total, save, undo = sized(binary, folders, files)
            report[label][folders * files] = {"history_bytes": total, "save_bytes": save,
                                              "undo_bytes": undo}
    f4, f5 = report["format4"][4000], report["format5"][4000]
    assert f5["save_bytes"] * 10 < f4["save_bytes"], report
    # Format 5's one-file save costs about the same at 1000 and 4000 files;
    # format 4's grows with the tree.
    assert report["format5"][4000]["save_bytes"] < 2 * report["format5"][1000]["save_bytes"]
    assert report["format4"][4000]["save_bytes"] > 3 * report["format4"][1000]["save_bytes"]
    print(json.dumps({"snapshot_sizes": report}))


def policy_and_leakage():
    p = Project()
    p.write("public/a.txt", "public\n")
    p.write("secret/key.txt", CANARY + "\n")
    (p.root / "secret" / "key.txt").chmod(0o600)
    new(p, "save", "with secret")
    new(p, "share", "public", "--with", "bot", "--read", "--write")
    new(p, "capabilities", "bot", "--set", "inspect,save,restore")
    scope = p.base / "scope.json"
    scope.write_text(json.dumps({"format": 1, "operations": ["inspect", "save", "restore"],
                                 "rules": [{"path": "public", "effect": "allow", "read": True,
                                            "write": True}]}))
    work = Path(new(p, "work", "task", "--with", "bot", "--scope-file", scope)
                ["data"]["work"]["directory"])
    assert not (work / "secret").exists()
    (work / "public" / "a.txt").chmod(0o640)
    p.write("public/a.txt", "public 2\n", root=work)
    new(p, "save", "agent", root=work)
    outputs = [new(p, *args, root=work) for args in (
        ["status"], ["history"], ["list"], ["diff"], ["search", "e"])]
    restored = p.base / "agent-restore"
    new(p, "restore", "1", "--to", restored, root=work)
    text = json.dumps(outputs)
    assert "secret" not in text and CANARY not in text and "key.txt" not in text, text
    assert not (restored / "secret").exists()
    diff = new(p, "diff", "--work", "task")["data"]
    assert "0640" in json.dumps(diff), diff
    assert (p.store.stat().st_mode & 0o077) == 0
    assert all(f.stat().st_mode & 0o077 == 0 for f in (p.store / "trees").iterdir())
    assert not any(CANARY.encode() in f.read_bytes() for f in (p.store / "trees").iterdir())


def main():
    saves_grow_with_the_change()
    print("ok saves_grow_with_the_change")
    policy_and_leakage()
    print("ok policy_and_leakage")
