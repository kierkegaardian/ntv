mod common;
use common::Fixture;
use serial_test::serial;
use std::{fs, os::unix::fs::PermissionsExt, process::Command};

#[test]
#[serial]
fn attributes_cannot_change_exported_objects_or_executable_modes() {
    let f = Fixture::new(&[
        (".gitattributes", "*.txt text eol=lf\n*.bin filter=fake\n"),
        ("accent é\tname.txt", "a\r\nb\r\n"),
        ("empty", ""),
    ]);
    fs::write(f.root.join("binary.bin"), [0, 255, 13, 10]).unwrap();
    fs::set_permissions(f.root.join("empty"), fs::Permissions::from_mode(0o700)).unwrap();
    Fixture::save(&f.root, "binary and modes");
    let dest = f.temp.path().join("git-export");
    f.owner().publish("export-git", None, &dest).unwrap();
    for path in [
        ".gitattributes",
        "accent é\tname.txt",
        "binary.bin",
        "empty",
    ] {
        let raw = Command::new("/usr/bin/git")
            .arg("-C")
            .arg(&dest)
            .args(["cat-file", "blob"])
            .arg(format!("HEAD:{path}"))
            .output()
            .unwrap();
        assert!(raw.status.success());
        assert_eq!(raw.stdout, fs::read(f.root.join(path)).unwrap());
        assert_eq!(fs::read(dest.join(path)).unwrap(), raw.stdout);
    }
    let index = Command::new("/usr/bin/git")
        .arg("-C")
        .arg(&dest)
        .args(["ls-files", "--stage"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8(index.stdout)
            .unwrap()
            .lines()
            .any(|s| s.starts_with("100755") && s.ends_with("empty"))
    );
    f.owner().verify().unwrap();
}
