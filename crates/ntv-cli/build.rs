use sha2::{Digest, Sha256};
use std::{env, fs, path::Path, process::Command};

fn collect(root: &Path, directory: &Path, files: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(directory).expect("read build inputs") {
        let entry = entry.expect("build input");
        let path = entry.path();
        assert!(
            !entry.file_type().unwrap().is_symlink(),
            "symlink build input"
        );
        if path.is_dir() {
            collect(root, &path, files);
        } else if path.extension().is_some_and(|e| e == "rs")
            || path.file_name().is_some_and(|n| n == "Cargo.toml")
        {
            files.push(path.strip_prefix(root).unwrap().to_path_buf());
        }
    }
}

fn main() {
    let manifest = env::var("CARGO_MANIFEST_DIR").unwrap();
    let root = Path::new(&manifest).parent().unwrap().parent().unwrap();
    let mut files = vec!["Cargo.toml".into(), "Cargo.lock".into()];
    collect(root, &root.join("crates"), &mut files);
    files.sort();
    let mut hash = blake3::Hasher::new();
    let mut sha = Sha256::new();
    // Directory tracking also detects added/deleted Rust modules.
    println!("cargo:rerun-if-changed={}", root.join("crates").display());
    for relative in files {
        let path = root.join(&relative);
        println!("cargo:rerun-if-changed={}", path.display());
        let name = relative.to_str().expect("UTF-8 build path").as_bytes();
        let bytes = fs::read(path).expect("read build input");
        hash.update(&(name.len() as u64).to_le_bytes());
        hash.update(name);
        hash.update(&(bytes.len() as u64).to_le_bytes());
        hash.update(&bytes);
        sha.update((name.len() as u64).to_le_bytes());
        sha.update(name);
        sha.update((bytes.len() as u64).to_le_bytes());
        sha.update(&bytes);
    }
    let source = hash.finalize().to_hex().to_string();
    let source_sha: String = sha.finalize().iter().map(|b| format!("{b:02x}")).collect();
    println!("cargo:rustc-env=NTV_SOURCE_SHA256={source_sha}");
    let compiler = Command::new(env::var_os("RUSTC").unwrap())
        .arg("--version")
        .output()
        .expect("rustc identity");
    assert!(compiler.status.success());
    let compiler = String::from_utf8(compiler.stdout).unwrap();
    let target = env::var("TARGET").unwrap();
    let profile = env::var("PROFILE").unwrap();
    println!("cargo:rustc-env=NTV_SOURCE_DIGEST={source}");
    println!("cargo:rustc-env=NTV_BUILD_TARGET={target}");
    println!("cargo:rustc-env=NTV_BUILD_PROFILE={profile}");
    println!("cargo:rustc-env=NTV_COMPILER={}", compiler.trim());
    println!(
        "cargo:rustc-env=NTV_DISPLAY_VERSION={}+{}.{}.{}",
        env::var("CARGO_PKG_VERSION").unwrap(),
        &source[..16],
        target,
        profile
    );
}
