#!/usr/bin/env python3
"""Package already-built Linux releases after a mandatory locked license check."""
from __future__ import annotations
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent


def run(argv: list[str], **kwargs: object) -> str:
    return subprocess.run(argv, check=True, text=True, capture_output=True, **kwargs).stdout


def source_identity() -> str:
    files = [ROOT / 'Cargo.toml', ROOT / 'Cargo.lock']
    files += [p for p in (ROOT / 'crates').rglob('*') if p.is_file()
              and (p.suffix == '.rs' or p.name == 'Cargo.toml')]
    digest = hashlib.sha256()
    for path in sorted(files):
        if path.is_symlink():
            raise ValueError('symlink source input')
        name = str(path.relative_to(ROOT)).encode()
        raw = path.read_bytes()
        digest.update(len(name).to_bytes(8, 'little')); digest.update(name)
        digest.update(len(raw).to_bytes(8, 'little')); digest.update(raw)
    return digest.hexdigest()


def native_requirements(binary: Path) -> dict[str, object]:
    dynamic = run(['readelf', '-d', str(binary)])
    needed = sorted(re.findall(r'Shared library: \[(.*?)\]', dynamic))
    allowed = {'libc.so.6', 'libgcc_s.so.1', 'libm.so.6'}
    if not set(needed) <= allowed or any(tag in dynamic for tag in ('(RPATH)', '(RUNPATH)')):
        raise ValueError(f'unreviewed native linkage: {needed}')
    versions = re.findall(r'GLIBC_(\d+\.\d+)', run(['readelf', '--version-info', str(binary)]))
    if not versions:
        raise ValueError('expected a dynamically linked GNU/Linux binary')
    return {'needed': needed, 'minimum_glibc': max(versions, key=lambda s: tuple(map(int, s.split('.'))))}


def inventory(metadata: dict, stage: Path) -> None:
    components = []
    notices = ['NTV third-party notices. OR expressions permit a license choice; retain all supplied notices.\n']
    for package in sorted(metadata['packages'], key=lambda p: (p['name'], p['version'])):
        source = Path(package['manifest_path']).parent
        license_files = sorted(p for p in source.rglob('*') if p.is_file()
                               and p.name.upper().startswith(('LICENSE', 'COPYING', 'NOTICE', 'COPYRIGHT')))
        if package['source'] is not None and not license_files:
            raise ValueError('missing license texts: ' + package['name'])
        record = {key: package.get(key) for key in ('name', 'version', 'license', 'source')}
        record['license_files'] = []
        for path in license_files:
            raw = path.read_bytes()
            record['license_files'].append({'path': str(path.relative_to(source)),
                                           'sha256': hashlib.sha256(raw).hexdigest()})
            notices.append(f"\n--- {package['name']} {package['version']}: {path.relative_to(source)} ---\n")
            notices.append(raw.decode('utf-8'))
        components.append(record)
    (stage / 'components.json').write_text(json.dumps({'schema_version': 1,
        'scope': 'Linux locked Cargo graph including build/test dependencies', 'components': components}, indent=2) + '\n')
    (stage / 'THIRD_PARTY_NOTICES.txt').write_text(''.join(notices))


def runtime_notices(version: str, sysroot: Path) -> str:
    """Copyright notices of the compiler's standard library, with the crates
    in it. A distribution's copy can lack those (Arch, since Rust 1.100): the
    file of the official release of that version is then kept in docs/licenses."""
    for path in (sysroot / 'share/doc/rust/COPYRIGHT-library.html',
                 ROOT / f'docs/licenses/rust-{version}-COPYRIGHT-library.html'):
        if path.is_file():
            text = path.read_text()
            if 'hashbrown-' in text:
                return text
    raise ValueError(f'missing complete Rust {version} standard-library copyright notices')


def supported_glibc(symbol_floor: str, build: str, tested: str | None) -> str:
    """Only a runtime the package is tested on, never an untested symbol floor:
    the one here, or the older one (`tested`) of the computer it is for."""
    def number(text: str) -> tuple[int, ...]:
        return tuple(map(int, text.split('.')))
    minimum = build if tested is None else tested
    if not re.fullmatch(r'[0-9]{1,4}\.[0-9]{1,4}', minimum):
        raise ValueError(f'not a glibc version: {minimum!r}')
    if number(minimum) < number(symbol_floor):
        raise ValueError(f'the binaries need glibc {symbol_floor}, newer than {minimum}')
    if number(minimum) > number(build):
        raise ValueError(f'glibc {minimum} is newer than the one here ({build})')
    return minimum


def package(binary_dir: Path, output: Path, deny: Path, tested_glibc: str | None = None) -> dict:
    if output.exists():
        raise ValueError('output must be a new package directory')
    source_sha = source_identity()
    # No advisory network access: this gate checks license terms against deny.toml.
    licenses = subprocess.run([str(deny), '--offline', '--locked', 'check', 'licenses'],
                              cwd=ROOT, capture_output=True, text=True, check=True)
    metadata = json.loads(run(['python3', str(ROOT / 'scripts/cargo_disk.py'), 'metadata',
                              '--locked', '--offline', '--format-version', '1',
                              '--filter-platform', 'x86_64-unknown-linux-gnu'], cwd=ROOT))
    info = json.loads(run([str(binary_dir / 'ntv'), '--json', 'interface'], cwd='/'))['data']
    if info['build']['profile'] != 'release' or info['build']['development_fault_hooks']:
        raise ValueError('package requires a release binary')
    if info['build'].get('source_sha256') != source_sha:
        raise ValueError('supplied binary does not match current source and locked license graph; rebuild')
    setup_info = json.loads(run([str(binary_dir / 'ntv-setup'), '--build-info']))
    expected_setup = {**info['build'], 'release_version': info['release_version']}
    if setup_info != expected_setup:
        raise ValueError('setup and NTV must have identical source, compiler, target and release safety metadata')
    native = {name: native_requirements(binary_dir / name) for name in ('ntv', 'ntv-setup')}
    symbol_floor = max((v['minimum_glibc'] for v in native.values()), key=lambda s: tuple(map(int, s.split('.'))))
    minimum = supported_glibc(symbol_floor, run(['getconf', 'GNU_LIBC_VERSION']).strip().split()[1],
                              tested_glibc)
    output.parent.mkdir(parents=True, exist_ok=True)
    stage = Path(tempfile.mkdtemp(prefix='.ntv-package-', dir=output.parent))
    for name in ('ntv', 'ntv-setup'):
        shutil.copyfile(binary_dir / name, stage / name)
        (stage / name).chmod(0o700)
    shutil.copyfile(ROOT / 'LICENSE', stage / 'LICENSE')
    inventory(metadata, stage)
    if run(['rustc', '--version']).strip() != info['build']['compiler']:
        raise ValueError('compiler identity differs from supplied release runtime')
    sysroot = Path(run(['rustc', '--print', 'sysroot']).strip())
    runtime_text = runtime_notices(info['build']['compiler'].split()[1], sysroot)
    platform = (ROOT / 'docs/setup-platform-licenses.md').read_text()
    platform += '\nRust standard library notices for ' + info['build']['compiler'] + '\n' + runtime_text
    with (stage / 'THIRD_PARTY_NOTICES.txt').open('a') as stream:
        stream.write('\n--- Platform and build inputs ---\n' + platform)
    (stage / 'README.txt').write_text(
        'NTV trusted offline Linux x86_64 package\n'
        f'Requires glibc {minimum} or newer and a supported local filesystem.\n'
        './ntv-setup --project /absolute/project --exclude target\n'
        './ntv-setup --install-only\n'
        'Use --check for read-only preflight, --help for all options.\n'
        'Preserve custom NTV_DATA_DIR shown in setup output for later commands.\n'
        'No .gitignore or secret detection. Captured .env files become owner-only history; '
        'direct shell access is outside this trusted-host policy.\n'
        'The supplied package is trusted input. Checksums do not authenticate its publisher.\n'
        'System glibc/GCC runtimes are separately reviewed open-source components. '
        'See THIRD_PARTY_NOTICES.txt and components.json.\n')
    files = {p.name: {'sha256': hashlib.sha256(p.read_bytes()).hexdigest(), 'size': p.stat().st_size}
             for p in sorted(stage.iterdir())}
    manifest = {'schema_version': 1, 'release_version': info['release_version'],
                'target': info['build']['target'], 'minimum_glibc': minimum,
                'source_blake3': info['build']['source_blake3'], 'source_sha256': source_sha, 'files': files}
    (stage / 'package.json').write_text(json.dumps(manifest, indent=2) + '\n')
    for path in stage.iterdir():
        with path.open('rb') as stream:
            os.fsync(stream.fileno())
    descriptor = os.open(stage, os.O_RDONLY | os.O_DIRECTORY)
    try:
        os.fsync(descriptor)
    finally:
        os.close(descriptor)
    if source_identity() != source_sha:
        raise ValueError('source changed during packaging')
    stage.rename(output)
    return {'package': str(output), 'manifest': manifest, 'native_linkage': native,
            'license_gate': licenses.stdout + licenses.stderr, 'license_tool': run([str(deny), '--version']).strip()}


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--binary-dir', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--cargo-deny', type=Path, required=True)
    parser.add_argument('--tested-glibc', metavar='VERSION',
                        help='an older glibc to allow; run the setup gates on a computer that has it before delivery')
    args = parser.parse_args()
    print(json.dumps(package(args.binary_dir.resolve(), args.output.absolute(), args.cargo_deny.resolve(),
                             args.tested_glibc), indent=2))
