"""Format 5 file modes: round-trips under several umasks, special and
group/other write bits never restored, and a chmod during an undo."""
from pathlib import Path
import subprocess

from format5_support import BIN, TRACKED, head_manifest, mode, new, pause, store_files
from qualification_support import Project

MODES = {"a.txt": 0o644, "b.sh": 0o755, "c.key": 0o600, "d.txt": 0o640, "e.txt": 0o444,
         "f.txt": 0o664, "g.sh": 0o750, "h.sh": 0o711, "sub/i.txt": 0o604}


def write_all(p, text):
    for path, bits in MODES.items():
        target = p.root / path
        if target.exists():
            target.chmod(0o600)
        p.write(path, f"{text} {path}\n")
        target.chmod(bits)


def check(root, text, label):
    for path, bits in MODES.items():
        assert (root / path).read_text() == f"{text} {path}\n", (label, path)
        assert mode(root / path) == bits & TRACKED, (label, path, oct(mode(root / path)))


def round_trips():
    for umask in (0o022, 0o077, 0o177, 0o002):
        p = Project()
        write_all(p, "first")
        new(p, "save", "first", umask=umask)
        recorded = {e["path"]: e.get("mode") for e in head_manifest(p.store)[1]}
        assert all(recorded[k] == v for k, v in MODES.items()), recorded
        write_all(p, "second")
        new(p, "save", "second", umask=umask)
        new(p, "undo", "--yes", umask=umask)
        check(p.root, "first", f"undo {umask:o}")
        assert new(p, "status")["data"]["changes"] == [], umask
        new(p, "redo", "--yes", umask=umask)
        check(p.root, "second", f"redo {umask:o}")
        for path in MODES:
            (p.root / path).unlink()
        new(p, "save", "deleted", umask=umask)
        new(p, "undo", "--yes", umask=umask)
        check(p.root, "second", f"recreated {umask:o}")
        out = p.base / f"restored-{umask:o}"
        new(p, "restore", "2", "--to", out, umask=umask)
        check(out, "first", f"restore --to {umask:o}")
        new(p, "artifact", "--to", p.base / f"artifact-{umask:o}", umask=umask)
        check(p.base / f"artifact-{umask:o}", "second", "artifact")
        export = p.base / f"export-{umask:o}"
        new(p, "export-git", export, umask=umask)
        check(export, "second", "export")
        listed = subprocess.run(["git", "-C", export, "ls-files", "-s"], capture_output=True,
                                text=True, check=True).stdout.split("\n")
        git = {line.split("\t")[1]: line.split()[0] for line in listed if line}
        assert git["b.sh"] == "100755" and git["a.txt"] == "100644", git
        new(p, "share", ".", "--with", "bot", "--read", "--write")
        work = Path(new(p, "work", "w", "--with", "bot", umask=umask)["data"]["work"]["directory"])
        check(work, "second", f"work {umask:o}")
        assert new(p, "status", root=work)["data"]["changes"] == []
        new(p, "verify")


def special_bits_never_restored():
    p = Project()
    wanted = {"suid": 0o4755, "sgid": 0o2755, "both": 0o6750, "open": 0o777, "shared": 0o666}
    for path, bits in wanted.items():
        p.write(path, f"{path}\n")
        (p.root / path).chmod(bits)
    actual = {path: mode(p.root / path) for path in wanted}
    new(p, "save", "special")
    recorded = {e["path"]: e.get("mode") for e in head_manifest(p.store)[1]}
    assert all(recorded[k] == actual[k] for k in wanted), (recorded, actual)
    for path in wanted:
        (p.root / path).unlink()
    new(p, "save", "gone")
    new(p, "undo", "--yes")
    for path in wanted:
        assert mode(p.root / path) == actual[path] & TRACKED, (path, oct(mode(p.root / path)))
        assert mode(p.root / path) & 0o7022 == 0, path
    # Bits NTV does not restore are not reported as changes either.
    assert new(p, "status")["data"]["changes"] == []
    new(p, "verify")


def chmod_during_undo_is_kept():
    """The file's mode changes between NTV's last check and the exchange: the
    exchange is undone, the user's file stays as they set it, nothing is lost
    and nothing becomes more permissive."""
    p = Project()
    p.write("x.txt", "one\n")
    (p.root / "x.txt").chmod(0o644)
    new(p, "save", "one")
    p.write("x.txt", "two\n")
    new(p, "save", "two")
    code, reply = pause(p, ["undo", "--yes"], "temp_mode_set",
                        lambda: (p.root / "x.txt").chmod(0o600))
    assert code == 5, (code, reply)
    assert (p.root / "x.txt").read_text() == "two\n" and mode(p.root / "x.txt") == 0o600
    before = store_files(p.store)
    code = subprocess.run([BIN, "--json", "resume"], cwd=p.root, env=p.env,
                          capture_output=True).returncode
    assert code == 5, code
    assert (p.root / "x.txt").read_text() == "two\n" and mode(p.root / "x.txt") == 0o600
    assert store_files(p.store) == before
    new(p, "resume", "--keep-edits")
    assert (p.root / "x.txt").read_text() == "two\n" and mode(p.root / "x.txt") == 0o600
    changes = new(p, "status")["data"]["changes"]
    assert changes == [{"path": "x.txt", "kind": "changed"}], changes
    new(p, "verify")


def replaced_before_removal_is_kept():
    """Review round 4 (P1): a file an undo deletes, replaced by an editor
    after NTV's last check, is put back and stops the undo; nothing is lost."""
    p = Project()
    new(p, "save", "without x")
    p.write("x.txt", "one\n")
    new(p, "save", "with x")

    def replace():
        staged = p.root / "x.tmp-editor"
        staged.write_text("editor's newer bytes\n")
        staged.chmod(0o640)
        staged.replace(p.root / "x.txt")

    code, reply = pause(p, ["undo", "--yes"], "removal_checked", replace)
    assert code == 5, (code, reply)
    assert (p.root / "x.txt").read_text() == "editor's newer bytes\n"
    assert mode(p.root / "x.txt") == 0o640
    assert not [f for f in p.root.iterdir() if f.name.startswith(".ntv-tmp-")]
    new(p, "resume", "--keep-edits")
    assert (p.root / "x.txt").read_text() == "editor's newer bytes\n"
    new(p, "verify")


def chmod_before_removal_is_kept():
    """Review round 5 (P2): any permission change after NTV's last check stops
    a deletion (the exact mode is the fence). A tracked change (0600) is then
    a kept edit; an untracked one (g+w) is not an edit, so replay completes
    the deletion (the bytes are the saved image, in history)."""
    for bits, kept in ((0o600, True), (0o664, False)):
        p = Project()
        new(p, "save", "without y")
        p.write("y.txt", "y\n")
        (p.root / "y.txt").chmod(0o644)
        new(p, "save", "with y")
        code, reply = pause(p, ["undo", "--yes"], "removal_checked",
                            lambda: (p.root / "y.txt").chmod(bits))
        assert code == 5, (code, reply)
        assert (p.root / "y.txt").read_text() == "y\n" and mode(p.root / "y.txt") == bits
        new(p, "resume", "--keep-edits")
        assert (p.root / "y.txt").exists() == kept, bits
        new(p, "verify")


def folder_swapped_for_link_is_not_followed():
    """Review round 6 (P1): undo turns folder `d` back into a file; after its
    files are removed, `d` is swapped for a link to an outside folder holding
    empty folders. Nothing outside the project is removed."""
    p = Project()
    p.write("d", "a file\n")
    new(p, "save", "d is a file")
    (p.root / "d").unlink()
    p.write("d/x", "inside\n")
    new(p, "save", "d is a folder")
    outside = p.base / "outside"
    (outside / "keep" / "deeper").mkdir(parents=True)

    def swap():
        (p.root / "d").rmdir()
        (p.root / "d").symlink_to(outside)

    code, reply = pause(p, ["undo", "--yes"], "before_prune", swap)
    assert code == 5, (code, reply)
    assert (outside / "keep" / "deeper").is_dir() and (p.root / "d").is_symlink()


def main(hooks=True):
    round_trips()
    print("ok round_trips")
    special_bits_never_restored()
    print("ok special_bits_never_restored")
    if hooks:
        chmod_during_undo_is_kept()
        print("ok chmod_during_undo_is_kept")
        replaced_before_removal_is_kept()
        print("ok replaced_before_removal_is_kept")
        chmod_before_removal_is_kept()
        print("ok chmod_before_removal_is_kept")
        folder_swapped_for_link_is_not_followed()
        print("ok folder_swapped_for_link_is_not_followed")
