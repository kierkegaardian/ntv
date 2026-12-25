use super::*;
use std::io::{Seek, Write};

#[test]
fn places_are_hosts_or_folders_and_never_options() {
    let at = |t: &str| SyncPlace::parse(t, None, Path::new("/here"));
    assert_eq!(at("server:ntv/p/").unwrap().label(), "server:ntv/p");
    assert_eq!(at("me@10.0.0.2:~/x").unwrap().label(), "me@10.0.0.2:x");
    assert_eq!(at("/mnt/disk/p").unwrap().label(), "/mnt/disk/p");
    assert_eq!(at("disk/a:b").unwrap().label(), "/here/disk/a:b");
    for bad in [
        "",
        "server:",
        "-oProxy:x",
        "a b:x",
        ":x",
        "server:~",
        "a\nb",
    ] {
        assert!(at(bad).is_err(), "{bad:?}");
    }
    assert!(SyncPlace::parse("/mnt/p", Some("wrapper"), Path::new("/")).is_err());
    for bad in ["", "-x", "ssh -p 1"] {
        assert!(SyncPlace::parse("s:p", Some(bad), Path::new("/")).is_err());
    }
    assert!(SyncPlace::parse("s:p", Some("wrapper"), Path::new("/")).is_ok());
}

#[test]
fn a_number_is_added_once_and_odd_folder_names_are_literal() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("it's $(touch pwned) \"x\"");
    let place = SyncPlace::parse(folder.to_str().unwrap(), None, Path::new("/")).unwrap();
    assert_eq!(place.latest(None).unwrap(), None);
    let digest = "a".repeat(64);
    let mut file = tempfile::tempfile().unwrap();
    write!(file, "body{digest}").unwrap();
    file.rewind().unwrap();
    assert!(matches!(
        place.add(1, None, &file, 5),
        Err(Error::SyncPlace(_, why)) if why.contains("incomplete")
    ));
    file.rewind().unwrap();
    assert!(place.add(1, None, &file, 68).unwrap());
    file.rewind().unwrap();
    assert!(!place.add(1, None, &file, 68).unwrap());
    assert_eq!(
        place.latest(None).unwrap(),
        Some(Latest { number: 1, digest })
    );
    let mut names: Vec<_> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["00000001.ntvsync"]);
    assert!(!Path::new("pwned").exists());
}

/// Every tool the scripts use, where one of them fails.
fn with_broken(dir: &Path, name: &str, tool: &str) -> SyncPlace {
    use std::os::unix::fs::PermissionsExt;
    let executable = |path: &Path, text: &str| {
        std::fs::write(path, text).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    let tools = dir.join(format!("tools-{name}"));
    std::fs::create_dir(&tools).unwrap();
    executable(&tools.join(name), tool);
    let program = dir.join(format!("run-{name}"));
    executable(
        &program,
        &format!(
            "#!/bin/sh\ncd '{}' && PATH='{}':\"$PATH\" exec sh -c \"$1\"\n",
            dir.display(),
            tools.display()
        ),
    );
    SyncPlace::parse("s:folder", program.to_str(), Path::new("/")).unwrap()
}

#[test]
fn a_step_that_fails_there_is_never_taken_for_success() {
    let dir = tempfile::tempdir().unwrap();
    let good = SyncPlace::parse(
        dir.path().join("folder").to_str().unwrap(),
        None,
        Path::new("/"),
    )
    .unwrap();
    let digest = "a".repeat(64);
    let mut file = tempfile::tempfile().unwrap();
    write!(file, "body{digest}").unwrap();
    let mut add = |place: &SyncPlace, number: u64, size: u64| {
        file.rewind().unwrap();
        place.add(number, (number > 1).then_some(digest.as_str()), &file, size)
    };
    let refused = |result: Result<bool>, part: &str| match result {
        Err(Error::SyncPlace(_, why)) => assert!(why.contains(part), "{why}"),
        other => panic!("{part}: {other:?}"),
    };
    // Not on disk: the number is not given.
    let help = "[ \"$1\" = --help ] && { echo 'Usage: sync [OPTION] [FILE]...'; exit 0; }";
    let sync = format!("#!/bin/sh\n{help}\necho 'I/O error' >&2; exit 1\n");
    let place = with_broken(dir.path(), "sync", &sync);
    refused(add(&place, 1, 68), "written to disk");
    assert_eq!(good.latest(None).unwrap(), None);
    // The size cannot be told, or is not the one expected.
    let place = with_broken(dir.path(), "wc", "#!/bin/sh\nexit 1\n");
    assert!(add(&place, 1, 68).is_err());
    assert!(add(&good, 1, 67).is_err());
    assert_eq!(good.latest(None).unwrap(), None);
    // Without a `sync` that takes files, everything is flushed.
    let plain = "#!/bin/sh\n[ $# -eq 0 ] || { echo 'Usage: sync'; exit 1; }\n";
    let place = with_broken(dir.path(), "sync-plain", plain);
    std::fs::rename(
        dir.path().join("tools-sync-plain/sync-plain"),
        dir.path().join("tools-sync-plain/sync"),
    )
    .unwrap();
    assert!(add(&place, 1, 68).unwrap());
    // Only the folder itself could not be flushed: told, and a repeat finds
    // the file there.
    let late = format!("#!/bin/sh\n{help}\n[ ! -d \"$1\" ]\n");
    std::fs::write(dir.path().join("tools-sync/sync"), late).unwrap();
    let place = SyncPlace::parse(
        "s:folder",
        dir.path().join("run-sync").to_str(),
        Path::new("/"),
    )
    .unwrap();
    refused(add(&place, 2, 68), "safely on disk");
    // As long as it cannot be, whoever looks is told so too.
    let known = Some("b".repeat(64));
    match place.latest(known.as_deref()) {
        Err(Error::SyncPlace(_, why)) => assert!(why.contains("safely on disk"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert!(place.latest(Some(&digest)).is_ok(), "accepted before");
    assert_eq!(good.latest(None).unwrap().unwrap().number, 2);
    // A folder that cannot be listed is not an empty one.
    for tool in ["ls", "sort", "tail", "grep", "wc-l"] {
        let name = tool.trim_end_matches("-l");
        if name != "wc" {
            with_broken(dir.path(), name, "#!/bin/sh\nexit 2\n");
        }
        let program = dir.path().join(format!("run-{name}"));
        let place = SyncPlace::parse("s:folder", program.to_str(), Path::new("/")).unwrap();
        assert!(place.latest(None).is_err(), "{tool}");
    }
    // Somebody's own file with a similar name stays, however old.
    let mine = dir.path().join("folder/.ntv-incoming-notes");
    std::fs::write(&mine, "mine").unwrap();
    let old = std::time::SystemTime::now() - std::time::Duration::from_secs(9 * 86400);
    std::fs::File::options()
        .write(true)
        .open(&mine)
        .unwrap()
        .set_modified(old)
        .unwrap();
    assert!(add(&good, 3, 68).unwrap());
    assert_eq!(std::fs::read_to_string(&mine).unwrap(), "mine");
}

#[test]
fn a_program_named_by_a_path_is_the_same_from_every_folder() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(base.join("project/sub")).unwrap();
    let parse =
        |program: &str, cwd: &str| SyncPlace::parse("s:x", Some(program), &base.join(cwd)).unwrap();
    let there = parse(base.join("project/wrap").to_str().unwrap(), "");
    assert_eq!(parse("./wrap", "project"), there);
    assert_eq!(parse("../wrap", "project/sub"), there);
    assert_eq!(parse("project/wrap", ""), there);
    // A bare name is looked up in PATH when it runs.
    assert_eq!(parse("wrap", "project"), parse("wrap", "project/sub"));
    assert_ne!(parse("wrap", "project"), there);
    for bad in ["./", "x/..", "", "-x"] {
        assert!(SyncPlace::parse("s:x", Some(bad), &base).is_err(), "{bad}");
    }
}
