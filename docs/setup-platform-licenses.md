# Offline Linux platform and build licensing

Application and installer crates are checked with `deny.toml`; the package
includes the exact Cargo component inventory and upstream license/notice texts.
The application is MIT licensed. No proprietary service or SDK is required.

The GNU/Linux target dynamically uses system glibc (LGPL-2.1-or-later) and may
use libgcc_s (GPL-3.0-or-later WITH GCC-exception-3.1) and libm (part of glibc).
These system libraries are not copied into the distributed package. Package
creation rejects other DT_NEEDED libraries and RPATH/RUNPATH; the qualification
receipt records actual linkage and the measured minimum symbol-version floor.
Operating-system distributors supply these libraries and their corresponding
license/source arrangements. This is the explicitly reviewed system-runtime
scope, not permission to introduce copyleft application dependencies.

The Rust standard library/toolchain is primarily MIT OR Apache-2.0; LLVM uses
Apache-2.0 WITH LLVM-exception with additional third-party notices. Release
qualification must retain the compiler's actual distributed copyright notices
for statically included runtime code, as well as the crate notices. Rust/Cargo
and the C compiler/binutils are build inputs, not user installation prerequisites.
GCC/binutils use GPL licenses, with runtime exceptions where applicable. Linux is
GPL-2.0-only with its syscall exception. Python uses PSF-2.0 with bundled notices.
Bubblewrap is LGPL-2.0-or-later; it is only the local qualification sandbox tool.
The approved cargo-deny 0.20.2 tool is MIT OR Apache-2.0 and is development-only;
its dependencies are separate from the application graph. RustCrypto sha2 0.11.0
is MIT OR Apache-2.0 and is included in the application's checked graph.

Primary sources: https://www.gnu.org/software/libc/manual/html_node/Copying.html,
https://www.gnu.org/licenses/gcc-exception-3.1.html,
https://github.com/rust-lang/rust/blob/master/COPYRIGHT,
https://github.com/EmbarkStudios/cargo-deny,
https://github.com/RustCrypto/hashes/tree/master/sha2.

A green automated license check identifies known declared/scanned terms. It does
not certify authorship or resolve undisclosed upstream licensing defects. Public
publication and signing trust are separate milestones.
