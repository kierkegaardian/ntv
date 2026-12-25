#!/usr/bin/env python3
"""Cross-process stat cache: edits are never hidden, the sidecar is disposable.

Each command is a separate process, so these checks exercise the persisted
digest sidecar (`<data dir>/stat-cache/`). Fake content only. Optional
`NTV_ROLLBACK_BIN` checks that an older client ignores the sidecar.
"""
import os
import subprocess
from qualification_support import BIN, Project
from stat_cache_support import SETTLE, changes, sidecars, stored_object, warm
import stat_cache_placement
import time


def same_size_edit_with_restored_times():
    p = Project()
    p.write("a.txt", "alpha-1\n")
    p.call("save", "first")
    warm(p)
    assert sidecars(p), "a settled scan keeps a sidecar"
    target = p.root / "a.txt"
    before = target.stat()
    target.write_text("ALPHA-2\n")  # same size
    os.utime(target, ns=(before.st_atime_ns, before.st_mtime_ns))
    assert target.stat().st_mtime_ns == before.st_mtime_ns
    assert changes(p) == {("a.txt", "changed")}
    p.call("save", "same-size edit")
    assert changes(p) == set()
    p.call("undo")
    assert target.read_text() == "alpha-1\n"
    p.call("redo")
    assert target.read_text() == "ALPHA-2\n"
    p.call("verify")


def replacement_by_rename_keeps_size_and_times():
    p = Project()
    p.write("b.txt", "bravo-1\n")
    p.call("save", "first")
    warm(p)
    target = p.root / "b.txt"
    old = target.stat()
    staged = p.base / "staged"
    staged.write_text("BRAVO-2\n")
    os.utime(staged, ns=(old.st_atime_ns, old.st_mtime_ns))
    os.replace(staged, target)
    assert changes(p) == {("b.txt", "changed")}
    p.call("save", "replaced")
    p.call("undo")
    assert target.read_text() == "bravo-1\n"


def mode_change_is_seen():
    p = Project()
    warm(p)
    (p.root / "edit").chmod(0o700)
    assert changes(p) == {("edit", "changed")}


def verify_still_reads_everything():
    p = Project()
    p.write("d.txt", "delta\n")
    p.call("save", "first")
    warm(p)
    p.write("d.txt", "DELTA\n")
    p.call("save", "second")  # stored objects are now cached as verified
    time.sleep(SETTLE)
    p.call("save", "unchanged receipt")
    objects = [o for o in (p.store / "objects").rglob("*") if o.is_file()]
    victim = next(o for o in objects if o.read_bytes() == b"delta\n")
    victim.chmod(0o600)
    victim.write_bytes(b"DeLtA\n")  # same size, different bytes
    result = subprocess.run([BIN, "--json", "verify"], cwd=p.root, env=p.env,
                            capture_output=True, text=True, timeout=30)
    assert result.returncode != 0 and '"failed"' in result.stdout, result.stdout


def no_capture_copies_are_left():
    p = Project()
    for index in range(40):
        p.write(f"many/{index:02}.txt", f"file {index}\n")
    p.call("save", "many")
    warm(p)
    p.write("many/00.txt", "changed\n")
    p.call("save", "one")
    p.call("undo")
    p.call("redo")
    assert not list((p.base / "data" / "capture-spool").glob("*")), "staging was retained"


def missing_parent_content_is_reinstalled():
    """An object the saved state needs, lost from the store, is restored by the
    next save from the unchanged working file (review 0.6.4 round 1, P1)."""
    p = Project()
    p.write("f.txt", "foxtrot\n")
    p.write("g.txt", "golf\n")
    p.call("save", "first")
    warm(p)
    stored_object(p, b"foxtrot\n").unlink()
    p.write("g.txt", "GOLF\n")
    p.call("save", "unrelated edit")
    assert stored_object(p, b"foxtrot\n")
    p.call("verify")


def damaged_parent_content_fails_closed():
    p = Project()
    p.write("h.txt", "hotel\n")
    p.write("i.txt", "india\n")
    p.call("save", "first")
    warm(p)
    p.call("save", "receipt")  # objects verified and cached
    victim = stored_object(p, b"hotel\n")
    victim.chmod(0o600)
    victim.write_bytes(b"HoTeL\n")
    p.write("i.txt", "INDIA\n")
    result = subprocess.run([BIN, "--json", "save", "must fail"], cwd=p.root, env=p.env,
                            capture_output=True, text=True, timeout=30)
    assert result.returncode != 0 and '"INTEGRITY"' in result.stdout, result.stdout
    assert changes(p) == {("i.txt", "changed")}


def work_save_with_lost_private_content_fails_closed():
    """A work view's save merges entries it cannot see; their objects are
    checked too (review 0.6.4 round 2, P1)."""
    p = Project()
    p.write("secret.txt", "private-canary-0064\n")  # fake canary, never shared
    p.call("save", "private file")
    work = p.work()
    stored_object(p, b"private-canary-0064\n").unlink()
    p.write("edit", "worker change\n", root=work)
    result = subprocess.run([BIN, "--json", "save", "worker"], cwd=work, env=p.env,
                            capture_output=True, text=True, timeout=30)
    assert result.returncode != 0 and '"INTEGRITY"' in result.stdout, result.stdout


def undo_needing_lost_content_fails_closed():
    p = Project()
    p.write("j.txt", "juliett\n")
    p.call("save", "add")
    (p.root / "j.txt").unlink()
    p.call("save", "remove")
    stored_object(p, b"juliett\n").unlink()
    result = subprocess.run([BIN, "--json", "undo"], cwd=p.root, env=p.env,
                            capture_output=True, text=True, timeout=30)
    assert result.returncode != 0 and '"INTEGRITY"' in result.stdout, result.stdout
    assert not (p.root / "j.txt").exists()
    assert changes(p) == set()


def symlinked_store_shard_is_refused():
    """A cached object reached through a symlinked shard directory is not
    accepted by the cache check (review 0.6.4 round 3, P1)."""
    p = Project()
    p.write("k.txt", "kilo\n")
    p.write("l.txt", "lima\n")
    p.call("save", "first")
    warm(p)
    p.call("save", "receipt")  # objects verified and cached
    shard = stored_object(p, b"kilo\n").parent
    moved = p.base / "moved-shard"
    shard.rename(moved)
    shard.symlink_to(moved)
    p.write("l.txt", "LIMA\n")
    result = subprocess.run([BIN, "--json", "save", "must fail"], cwd=p.root, env=p.env,
                            capture_output=True, text=True, timeout=30)
    assert result.returncode != 0 and '"failed"' in result.stdout, result.stdout
    assert not (p.store / "transaction.json").exists()


def unchanged_work_save_checks_hidden_content():
    p = Project()
    p.write("secret.txt", "private-canary-0064b\n")  # fake canary, never shared
    p.call("save", "private file")
    work = p.work()
    stored_object(p, b"private-canary-0064b\n").unlink()
    result = subprocess.run([BIN, "--json", "save", "nothing visible changed"], cwd=work,
                            env=p.env, capture_output=True, text=True, timeout=30)
    assert result.returncode != 0 and '"INTEGRITY"' in result.stdout, result.stdout


for check in (same_size_edit_with_restored_times, replacement_by_rename_keeps_size_and_times,
              mode_change_is_seen, verify_still_reads_everything,
              no_capture_copies_are_left, missing_parent_content_is_reinstalled,
              damaged_parent_content_fails_closed, work_save_with_lost_private_content_fails_closed,
              undo_needing_lost_content_fails_closed, symlinked_store_shard_is_refused,
              unchanged_work_save_checks_hidden_content,
              *stat_cache_placement.CHECKS):
    check()
    print(f"ok {check.__name__}")
print("stat cache checks passed")
