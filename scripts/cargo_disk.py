#!/usr/bin/env python3
"""Run NTV development Cargo commands with disk-backed output and scratch space."""
from __future__ import annotations

import json
import os
from pathlib import Path
import subprocess
import sys


class StorageError(ValueError):
    """A build destination could not be verified as disk-backed."""


def disk_directory(path: Path) -> Path:
    """Resolve aliases and check the containing filesystem before creating a path."""
    resolved = path.expanduser().resolve()
    ancestor = resolved
    while not ancestor.exists():
        ancestor = ancestor.parent
    result = subprocess.run(
        ["findmnt", "--noheadings", "--output", "FSTYPE", "--target", str(ancestor)],
        check=True, capture_output=True, text=True,
    )
    filesystem = result.stdout.strip()
    if not filesystem or filesystem in {"tmpfs", "ramfs"}:
        raise StorageError(f"build storage must be disk-backed: {resolved} ({filesystem})")
    resolved.mkdir(parents=True, exist_ok=True)
    return resolved


def cargo_command(args: list[str]) -> tuple[list[str], dict[str, str]]:
    # Cargo options can supersede both environment variables and config files.
    # Keep storage overrides in one checked interface rather than parsing aliases.
    if not args or args[0] not in {
        "build", "check", "test", "clippy", "fmt", "metadata", "run", "doc",
    }:
        raise StorageError("use build, check, test, clippy, fmt, metadata, run or doc")
    for arg in args:
        if any(arg == flag or arg.startswith(flag + "=") for flag in (
            "--target-dir", "--build-dir", "--config",
        )):
            raise StorageError("set CARGO_TARGET_DIR for a checked storage override; do not pass " + arg.split("=", 1)[0])
    cache = Path.home() / ".cache" / "ntv-build"
    target = disk_directory(Path(os.environ.get("CARGO_TARGET_DIR", str(cache / "development"))))
    scratch = disk_directory(cache / "tmp")
    env = {**os.environ, "CARGO_TARGET_DIR": str(target),
           "CARGO_BUILD_TARGET_DIR": str(target), "CARGO_BUILD_BUILD_DIR": str(target),
           "TMPDIR": str(scratch), "TMP": str(scratch), "TEMP": str(scratch)}
    # Explicit config also neutralizes inherited build.build-dir settings.
    command = ["cargo", "--config", "build.target-dir=" + json.dumps(str(target)),
               "--config", "build.build-dir=" + json.dumps(str(target)), *args]
    return command, env


def main() -> int:
    try:
        command, env = cargo_command(sys.argv[1:])
        # Replace the wrapper so callers' timeout/termination reaches Cargo.
        os.execvpe(command[0], command, env)
    except (StorageError, OSError, subprocess.CalledProcessError) as error:
        print(f"NTV build storage: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
