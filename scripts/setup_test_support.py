"""Shared disposable setup qualification helpers (no live install/store access)."""
from __future__ import annotations
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess

PACKAGE = Path(os.environ['NTV_PACKAGE']).resolve()
CALLS: list[dict] = []


def snapshot(root: Path) -> dict:
    result = {}
    if root.exists():
        for path in sorted(root.rglob('*')):
            stat = path.lstat()
            result[str(path.relative_to(root))] = {
                'mode': stat.st_mode, 'inode': stat.st_ino,
                'content': str(path.readlink()) if path.is_symlink() else
                hashlib.sha256(path.read_bytes()).hexdigest() if path.is_file() else None}
    return result


def call(root: Path, *args: str, code: int = 0, package: Path = PACKAGE, env: dict | None = None) -> dict:
    argv = [str(package / 'ntv-setup'), '--json', '--prefix', str(root / 'prefix'),
            '--data-dir', str(root / 'data'), *map(str, args)]
    result = subprocess.run(argv, cwd=root, env=env, capture_output=True, text=True, timeout=40)
    CALLS.append({'arguments': list(map(str, args)), 'exit': result.returncode})
    assert result.returncode == code, (argv, result.stdout, result.stderr)
    value = json.loads(result.stdout)
    assert value['schema_version'] == 1
    assert value['outcome'] == ('completed' if code == 0 else 'failed')
    return value


def native(root: Path, project: Path, *args: str) -> dict:
    result = subprocess.run([str(root / 'prefix/bin/ntv'), '--json', *map(str, args)],
                            cwd=project, env={**os.environ, 'NTV_DATA_DIR': str(root / 'data')},
                            capture_output=True, text=True, check=True, timeout=40)
    return json.loads(result.stdout)


def copy_package(root: Path, name: str) -> Path:
    return Path(shutil.copytree(PACKAGE, root / name))


def update_manifest(package: Path) -> None:
    path = package / 'package.json'
    value = json.loads(path.read_text())
    for name in value['files']:
        raw = (package / name).read_bytes()
        value['files'][name] = {'size': len(raw), 'sha256': hashlib.sha256(raw).hexdigest()}
    path.write_text(json.dumps(value))
