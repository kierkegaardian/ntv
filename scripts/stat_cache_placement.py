"""Where the digest sidecar may live, and that it stays disposable.

Run through test_stat_cache.py (one qualification entrypoint). Fake content only.
"""
import os
import shutil
import subprocess
import time
from qualification_support import BIN, Project
from stat_cache_support import SETTLE, changes, fault_hooks, sidecars, warm


def damaged_or_deleted_sidecar_is_rebuilt():
    p = Project()
    p.write("c.txt", "charlie\n")
    p.call("save", "first")
    warm(p)
    for sidecar in sidecars(p):
        data = bytearray(sidecar.read_bytes())
        data[len(data) // 2] ^= 0xFF
        sidecar.write_bytes(bytes(data))
    assert changes(p) == set()
    p.write("c.txt", "CHARLIE\n")
    assert changes(p) == {("c.txt", "changed")}
    p.call("save", "after damage")
    shutil.rmtree(p.base / "data" / "stat-cache")
    assert changes(p) == set()
    p.write("c.txt", "charlie again\n")
    assert changes(p) == {("c.txt", "changed")}
    p.call("save", "after deletion")
    time.sleep(SETTLE)
    assert changes(p) == set()
    assert sidecars(p), "the sidecar is written again"


def sidecar_never_enters_a_store():
    p = Project()
    data = p.store / "cache-data"
    data.mkdir(mode=0o700)  # exists, so the containment check itself runs
    inside = {**p.env, "NTV_DATA_DIR": str(data)}
    time.sleep(SETTLE)
    for argv in (["status"], ["save", "inside"]):
        result = subprocess.run([BIN, "--json", *argv], cwd=p.root, env=inside,
                                capture_output=True, text=True, timeout=30)
        assert result.returncode == 0, (argv, result.stdout, result.stderr)
    assert not list(p.store.rglob("stat-cache")), "sidecar written inside the store"


def sidecar_never_enters_another_project():
    """A data directory inside an unrelated project (one this command never
    opens) gets no sidecar (review 0.6.4 round 4, P2)."""
    a, b = Project(), Project()
    for target in (b.root, b.store):
        data = target / "cache-data"
        data.mkdir(mode=0o700)
        env = {**a.env, "NTV_DATA_DIR": str(data)}
        time.sleep(SETTLE)
        result = subprocess.run([BIN, "--json", "status"], cwd=a.root, env=env,
                                capture_output=True, text=True, timeout=30)
        assert result.returncode == 0, (target, result.stdout, result.stderr)
        assert not list(data.rglob("stat-cache")), target
        shutil.rmtree(data)
    assert changes(b) == set()


def failed_sidecar_write_leaves_nothing():
    p = Project()
    warm(p)
    cache = p.base / "data" / "stat-cache"
    for sidecar in sidecars(p):
        sidecar.unlink()
        sidecar.mkdir()  # the destination is now a directory: refused before writing
    p.write("edit", "changed and settled\n")
    time.sleep(SETTLE)
    result = subprocess.run([BIN, "--json", "status"], cwd=p.root, env=p.env,
                            capture_output=True, text=True, timeout=30)
    assert result.returncode == 0, result.stderr
    assert "speed cache not kept" in result.stderr, result.stderr
    assert not list(cache.glob(".ntv-write-*"))
    if not fault_hooks():
        print("write-failure cleanup check skipped: release build without fault hooks")
        return
    for sidecar in sidecars(p):
        sidecar.rmdir()
    p.write("edit", "changed again\n")
    time.sleep(SETTLE)
    failing = {**p.env, "NTV_TEST_DISK_FULL_AT": "stat_cache_written"}
    result = subprocess.run([BIN, "--json", "status"], cwd=p.root, env=failing,
                            capture_output=True, text=True, timeout=30)
    assert result.returncode == 0, result.stderr
    assert "speed cache not kept" in result.stderr, result.stderr
    assert not list(cache.glob(".ntv-write-*")), "temporary left after a failed write"
    assert not sidecars(p)


def older_client_ignores_the_sidecar():
    rollback = os.environ.get("NTV_ROLLBACK_BIN")
    if not rollback:
        print("older-client check skipped: NTV_ROLLBACK_BIN is not set")
        return
    # A format 4 store (the retained client's own), used by this release first.
    p = Project(start_with=rollback)
    p.write("e.txt", "echo\n")
    p.call("save", "first")
    warm(p)
    assert sidecars(p)
    old = subprocess.run([rollback, "--json", "status"], cwd=p.root, env=p.env,
                         capture_output=True, text=True, timeout=60)
    assert old.returncode == 0, old.stderr
    p.write("e.txt", "ECHO\n")
    old = subprocess.run([rollback, "--json", "save", "older client"], cwd=p.root,
                         env=p.env, capture_output=True, text=True, timeout=60)
    assert old.returncode == 0, old.stderr
    assert changes(p) == set()
    p.call("verify")


def cache_directory_that_is_a_project_gets_nothing():
    """The cache directory itself being another project's view or store is
    refused, not only its parents (review 0.6.4 round 6, P2)."""
    a = Project()
    for kind in ("view", "store"):
        data = a.base / f"data-{kind}"
        own = {**a.env, "NTV_DATA_DIR": str(a.base / f"own-{kind}")}
        if kind == "view":
            tree = data / "stat-cache"  # a project whose root is the cache directory
            tree.mkdir(parents=True)
            (tree / "x.txt").write_text("x\n")
            subprocess.run([BIN, "--json", "start", "--store", str(a.base / "store-v")],
                           cwd=tree, env=own, capture_output=True, check=True, timeout=60)
        else:
            tree = data / "stat-cache"  # a store at the cache directory's path
            root = a.base / "project-s"
            root.mkdir()
            (root / "y.txt").write_text("y\n")
            subprocess.run([BIN, "--json", "start", "--store", str(tree)], cwd=root,
                           env=own, capture_output=True, check=True, timeout=60)
        before = sorted(p.name for p in tree.iterdir())
        time.sleep(SETTLE)
        env = {**a.env, "NTV_DATA_DIR": str(data)}
        result = subprocess.run([BIN, "--json", "status"], cwd=a.root, env=env,
                                capture_output=True, text=True, timeout=30)
        assert result.returncode == 0, (kind, result.stdout, result.stderr)
        assert sorted(p.name for p in tree.iterdir()) == before, kind
        assert not list(tree.glob("*.v1")), kind


def sidecar_never_enters_an_output():
    """A data directory equal to a fresh export, restore or artifact
    destination gets no sidecar (review 0.6.4 round 5, P2)."""
    p = Project()
    p.write("m.txt", "mike\n")
    p.call("save", "first")
    time.sleep(SETTLE)
    for name, argv in (("export", ["export-git"]), ("restore", ["restore", "--to"]),
                       ("artifact", ["artifact", "--to"])):
        destination = p.base / f"{name}-out"
        env = {**p.env, "NTV_DATA_DIR": str(destination)}
        result = subprocess.run([BIN, "--json", *argv, str(destination)], cwd=p.root,
                                env=env, capture_output=True, text=True, timeout=120)
        assert result.returncode == 0, (name, result.stdout, result.stderr)
        assert not list(destination.rglob("stat-cache")), name


CHECKS = (damaged_or_deleted_sidecar_is_rebuilt, sidecar_never_enters_a_store,
          sidecar_never_enters_another_project, cache_directory_that_is_a_project_gets_nothing,
          sidecar_never_enters_an_output,
          failed_sidecar_write_leaves_nothing, older_client_ignores_the_sidecar)
