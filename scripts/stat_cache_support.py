"""Shared helpers for the stat cache CLI regressions (test_stat_cache.py)."""
import subprocess
import time
from qualification_support import BIN

SETTLE = 2.3  # NTV caches a file only once it is older than 2 seconds


def changes(p):
    return {(c["path"], c["kind"]) for c in p.call("status")["data"]["changes"]}


def sidecars(p):
    return sorted((p.base / "data" / "stat-cache").glob("*.v1"))


def warm(p):
    time.sleep(SETTLE)
    assert changes(p) == set()
    assert changes(p) == set()


def stored_object(p, content):
    return next(o for o in (p.store / "objects").rglob("*")
                if o.is_file() and o.read_bytes() == content)


def fault_hooks():
    info = subprocess.run([BIN, "--json", "interface"], capture_output=True, text=True,
                          check=True).stdout
    return '"development_fault_hooks":true' in info
