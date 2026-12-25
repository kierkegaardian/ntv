"""Fail before any writes or CLI discovery if a proof directory is not isolated."""
import os
from pathlib import Path


def new_external_directory(source: Path, destination: Path) -> Path:
    source = source.resolve(strict=True)
    # Resolve the existing parent first so symlink aliases cannot hide nesting.
    parent = destination.absolute().parent.resolve(strict=True)
    root = parent / destination.name
    if root == source or source in root.parents or root in source.parents:
        raise ValueError('proof destination must be outside source')
    if any(os.path.lexists(p / '.ntv') for p in (parent, *parent.parents)):
        raise ValueError('proof destination must have no protected ancestor')
    if os.path.lexists(root):
        raise ValueError('proof destination must be new')
    root.mkdir(mode=0o700)
    return root
