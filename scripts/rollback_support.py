"""Filesystem helpers for rollback_format5.py: inventory, chunked hashing,
durable private folders and files, no-replace renames, test checkpoints."""
import ctypes
import hashlib
import os
from pathlib import Path
import stat


def inventory(root: Path) -> dict:
    """Every entry below `root` except the top-level `.ntv` locator."""
    found = {".": ["folder", oct(root.stat().st_mode & 0o7777)]}
    for base, dirs, names in os.walk(root, followlinks=False):
        for name in dirs + names:
            path = Path(base) / name
            relative = path.relative_to(root).as_posix()
            if relative == ".ntv":
                continue
            meta = path.lstat()
            if stat.S_ISLNK(meta.st_mode):
                found[relative] = ["link", os.readlink(path)]
            elif stat.S_ISDIR(meta.st_mode):
                found[relative] = ["folder", oct(meta.st_mode & 0o7777)]
            elif stat.S_ISREG(meta.st_mode):
                found[relative] = ["file", sha256(path), oct(meta.st_mode & 0o7777)]
            else:
                raise ValueError(f"{path} is not a file, folder or link; move it out first")
    return found


_LIBC = ctypes.CDLL(None, use_errno=True)
_AT_FDCWD, _RENAME_NOREPLACE = -100, 1


def rename_no_replace(source: Path, target: Path) -> None:
    """`renameat2(RENAME_NOREPLACE)`: never replaces whatever (a file, link or
    empty folder) appeared at `target`. There is no fallback to `rename`."""
    renameat2 = getattr(_LIBC, "renameat2", None)
    if renameat2 is None:
        raise OSError("renameat2 is unavailable; refusing a replacing rename")
    if renameat2(_AT_FDCWD, os.fsencode(source), _AT_FDCWD, os.fsencode(target),
                 _RENAME_NOREPLACE) != 0:
        error = ctypes.get_errno()
        raise OSError(error, os.strerror(error), str(target))


def checkpoint(name: str) -> None:
    """Tests only: stop here (NTV_ROLLBACK_KILL_AT=name) so a test can kill."""
    if os.environ.get("NTV_ROLLBACK_KILL_AT") == name:
        os.kill(os.getpid(), 9)


def sha256(path: Path) -> str:
    """Hashes in 1 MiB pieces: a large ignored or unsaved file never has to
    fit in memory (review round 7)."""
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for piece in iter(lambda: handle.read(1 << 20), b""):
            digest.update(piece)
    return digest.hexdigest()


def fsync_dir(folder: Path) -> None:
    handle = os.open(folder, os.O_RDONLY)
    try:
        os.fsync(handle)
    finally:
        os.close(handle)


def make_dirs(folder: Path) -> None:
    """Creates each missing component private (exactly 0700, whatever the
    umask) and fsyncs its parent, so the name is durable before anything
    depends on it."""
    missing = []
    while not folder.exists():
        missing.append(folder)
        folder = folder.parent
    for created in reversed(missing):
        created.mkdir(mode=0o700)
        os.chmod(created, 0o700)
        if created.lstat().st_mode & 0o7777 != 0o700 or created.is_symlink():
            raise OSError(f"{created} is not a private folder")
        fsync_dir(created.parent)


def write_private(path: Path, data: bytes) -> None:
    """A new file, exactly 0600 whatever the umask, written and fsynced."""
    handle = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    try:
        os.fchmod(handle, 0o600)
        view = memoryview(data)
        while view:
            view = view[os.write(handle, view):]
        os.fsync(handle)
    finally:
        os.close(handle)


def inside(a: Path, b: Path) -> bool:
    """`a` and `b` are the same or one contains the other."""
    return a == b or b in a.parents or a in b.parents


def within(a: Path, b: Path) -> bool:
    """`a` is `b` or lies below it."""
    return a == b or b in a.parents
