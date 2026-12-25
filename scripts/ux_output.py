"""0.6.5 ordinary-output checks for test_ux_065.py: history numbers only
saves this directory can refer to, and everyday output uses plain words."""
import re
from ux_support import human, project


def history_numbers_name_saves_only():
    p = project(("first", "1\n"))
    p.call("ignore", "build")
    work = p.work("admin-check")
    access = p.call("work", "access", "list", "admin-check")["data"]["sessions"][0]["id"]
    out = human(p, "work", "access", "inspect", access)  # echoes no ID
    assert "Access for work admin-check." in out, out
    human(p, "work", "access", "revoke", access)
    p.write("a.txt", "2\n")
    p.call("save", "second")
    # 0.8.0: saves only, newest first; --details adds the other records.
    out = human(p, "history")
    numbers = re.findall(r"^#(\d+)  ", out, re.M)
    assert numbers == sorted(numbers, key=int, reverse=True), out
    assert len(numbers) == 3 and "Operation" not in out and "access revoke" not in out, out
    for n in numbers:
        p.call("diff", "--from", f"#{n}", "--to", "current")
    out = human(p, "history", "--details")
    assert re.findall(r"^#(\d+)  ", out, re.M) == numbers, out
    assert "Operation  " in out and "access revoke" in out, out
    lines = out.splitlines()
    for i, line in enumerate(lines):
        if line.startswith("Operation  "):
            assert not lines[i + 1].endswith("· save"), lines[i:i + 2]
    # An exact match on a metadata entry (ignore's own description) must not
    # hide the one save whose description contains it.
    p.write("a.txt", "3\n")
    p.call("save", "update generated-output exclusions after setup")
    p.call("ignore", "dist")
    got = p.call("read", "a.txt", "--at", "update generated-output exclusions")
    assert __import__("base64").b64decode(got["data"]["bytes_base64"]) == b"3\n", got
    out = human(p, "work", "handoff", "inspect", "admin-check", code=1)
    assert "no access replacement is waiting for admin-check" in out, out
    odd = "01234567-89ab-cdef-0123-456789abcdef"  # a work name shaped like an ID
    p.call("work", "new", "odd name", "--with", "bot", "--name", odd)
    reply = p.call("work", "handoff", "inspect", odd, code=1)
    assert "no access replacement is waiting for" in reply["error"]["message"], reply
    human(p, "work", "show", "admin-check", cwd=p.root)
    assert work.exists()


def ordinary_output():
    p = project(("first", "1\n"))
    for args in (("history",), ("diff",), ("list",), ("search", "1"), ("doctor",),
                 ("ignore", "build"), ("ignore", "--list"), ("read", "a.txt"),
                 ("backup", "--output", p.base / "b.ntvb"),
                 ("export-git", p.base / "git"), ("admin", "projects"), ("projects",),
                 ("read", "missing.txt")):
        human(p, *args, code=1 if args[-1] == "missing.txt" else 0)
    assert "What to do:" in human(p, "read", "missing.txt", code=1)
