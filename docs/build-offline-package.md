# Build the trusted offline package

Development requires Rust/Cargo, Python 3, binutils/readelf, getconf and the approved
cargo-deny 0.20.2 executable. These are not end-user prerequisites. Use a new output
directory and a disk-backed target. From the NTV source root:

```sh
export CARGO_TARGET_DIR="$HOME/.cache/ntv-build/local-release"
python3 scripts/cargo_disk.py build --release --locked --offline
python3 scripts/package_setup.py \
  --binary-dir "$CARGO_TARGET_DIR/release" \
  --output /absolute/new-package-directory \
  --cargo-deny /absolute/path/to/cargo-deny
```

The packager checks the locked Linux graph with `deny.toml`, compares both binaries'
source SHA-256/BLAKE3, compiler, target, profile and actual fault-hook flag, rejects
unreviewed native linkage/search paths, and writes package.json, components.json,
LICENSE, THIRD_PARTY_NOTICES.txt, README.txt and both executables. The gate refuses
unknown/unapproved license terms and missing third-party license texts. Source
changes require a rebuild. Runtime notices come from that exact installed compiler.
Arch's Rust leaves the crates inside the standard library out of them since
1.100; the packager then needs `docs/licenses/rust-VERSION-COPYRIGHT-library.html`,
taken from the official `rustc-VERSION-x86_64-unknown-linux-gnu` archive after
checking it against the SHA-256 in `channel-rust-VERSION.toml`. A new compiler
version needs a new file.

The package's supported minimum glibc is the build/qualification runtime reported
by getconf, conservatively above any lower ELF symbol floor. Qualify each produced
package on that runtime before delivery. The initial local qualification is glibc
2.44. For a computer with an older glibc, package the same binaries once more with
`--tested-glibc VERSION` (not below the ELF symbol floor) and run the setup
qualification below on that computer before delivery. The scripts need Python 3;
two of them compile a small C helper. 0.9.0 is qualified this way for glibc 2.43
(Steam Deck, SteamOS 3.9.5). Other versions and architectures have no runtime proof.

Use native `ntv-setup` directly. The optional developer
`python3 scripts/install_local.py --package /absolute/package` wrapper delegates
installation-only to the same executable. Old `--binary` installation is retired.
Existing verified Python-format release receipts remain usable for explicit rollback.

Run setup qualification with `NTV_PACKAGE=/absolute/package`:
`test_setup.py`, `test_setup_edges.py`, `test_setup_interrupt.py`,
`test_setup_isolated.py`, `test_local_install.py` and `benchmark_setup.py` in scripts/.
Since 0.6.4, also run the performance gate on an otherwise idle machine:
`python3 scripts/benchmark_performance.py --gate --work /absolute/disk/dir`
(10k, 100k and 1 GiB fixtures; it fails when a median exceeds its limit; limits
and the measured baseline are in TECHNICAL.md; the 100k fixture's `start` takes
several minutes).
`test_setup_gates.py` additionally requires `NTV_CARGO_DENY=/absolute/cargo-deny`.
The isolated suite needs Bubblewrap and a C compiler only on the qualification host;
it mounts four system runtime libraries, exposes no Git/Python/Rust/shell and
unshares networking. Its diagnostic ptrace helper logs all exec attempts and is
not shipped. Native regression commands must use scripts/cargo_disk.py.

Preserve packages/evidence. Do not publish, add remotes, install over a live command
or mutate the source store as part of this build. The dependency allowlist and
separate runtime/toolchain scope are documented in setup-platform-licenses.md.
