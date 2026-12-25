//! `ntv sync` with a folder that is damaged, incomplete, changed meanwhile,
//! or somewhere it must not be.
mod common;
#[path = "common/two_computers.rs"]
mod two_computers;
use ntv_core::{Error, SyncOptions, SyncPlace, sync_get};
use serial_test::serial;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use two_computers::*;

#[test]
#[serial]
fn damaged_missing_or_foreign_files_change_nothing() {
    let w = World::both();
    for text in ["one more\n", "and more\n"] {
        w.a.edit("readme", text);
        w.a.sync().unwrap();
    }
    let second = w.server.join("00000002.ntvsync");
    let good = fs::read(&second).unwrap();
    let before = (w.b.files(), w.b.line());
    let refused = || {
        let error = w.b.sync().unwrap_err();
        assert!(matches!(error, Error::SyncDamaged(_)), "{error:?}");
        assert_eq!((w.b.files(), w.b.line()), before);
        w.b.sound();
    };
    for at in [5, 40, good.len() / 2, good.len() - 1] {
        let mut bad = good.clone();
        bad[at] ^= 1;
        fs::write(&second, bad).unwrap();
        refused();
    }
    fs::write(&second, &good[..good.len() / 2]).unwrap();
    refused();
    fs::remove_file(&second).unwrap();
    refused();
    // A valid file at the wrong number.
    fs::copy(w.server.join("00000003.ntvsync"), &second).unwrap();
    refused();
    fs::write(&second, &good).unwrap();
    assert_eq!(w.b.sync().unwrap().received.len(), 2);
    w.same();

    // Another project's folder is refused, and the place is not remembered.
    let other = World::new();
    assert!(matches!(
        other.a.sync_with(w.to()),
        Err(Error::Message(m)) if m.contains("different project")
    ));
    assert!(matches!(other.a.sync(), Err(Error::SyncNotSet)));
}

#[test]
#[serial]
fn a_valid_file_with_impossible_contents_changes_nothing() {
    let w = World::both();
    for text in ["one more\n", "and more\n"] {
        w.a.edit("readme", text);
        w.a.sync().unwrap();
    }
    let third = w.server.join("00000003.ntvsync");
    let good = fs::read(&third).unwrap();
    let before = (w.b.files(), w.b.line());
    let refused = |what: &str| {
        let elsewhere = w.computer("elsewhere");
        for error in [
            w.b.sync().unwrap_err(),
            elsewhere
                .on(|| sync_get(&w.place(), &elsewhere.root))
                .unwrap_err(),
        ] {
            assert!(
                matches!(error, Error::SyncDamaged(_) | Error::Message(_)),
                "{what}: {error:?}"
            );
        }
        assert_eq!((w.b.files(), w.b.line()), before, "{what}");
        w.b.sound();
        assert!(
            elsewhere.root.read_dir().map_or(0, |d| d.count()) == 0,
            "{what}"
        );
    };
    // The same save again, as its own parent.
    forge(&third, |header, _| {
        header["saves"][0]["id"] = header["saves"][0]["parent"].clone()
    });
    refused("a save that comes twice");
    // An older save again: B, which remembers a later one, does not take it
    // for a folder that is behind and add to it.
    let c = w.computer("c");
    fs::write(&third, &good).unwrap();
    c.on(|| sync_get(&w.place(), &c.root)).unwrap();
    let fourth = w.server.join("00000004.ntvsync");
    fs::write(&fourth, &good).unwrap();
    forge(&fourth, |header, _| {
        let newest = header["saves"][0]["id"].clone();
        header["saves"][0]["id"] = header["saves"][0]["parent"].clone();
        header["saves"][0]["parent"] = newest;
        header["number"] = 4.into();
        let end = String::from_utf8(good[good.len() - 64..].to_vec()).unwrap();
        header["previous"] = end.into();
    });
    let error = c.sync().unwrap_err();
    assert!(matches!(error, Error::SyncDamaged(_)), "{error:?}");
    assert_eq!(w.numbers().len(), 4);
    refused("an older save again");
    fs::remove_file(&fourth).unwrap();
    // A save the other computer has, with other files.
    fs::write(&third, &good).unwrap();
    let first = w.server.join("00000001.ntvsync");
    let original = fs::read(&first).unwrap();
    forge(&first, |header, _| {
        header["saves"][1]["manifest"] = header["saves"][0]["manifest"].clone()
    });
    for later in [&w.server.join("00000002.ntvsync"), &third] {
        fs::rename(later, later.with_extension("away")).unwrap();
    }
    let line = c.line();
    for computer in [&w.a, &c] {
        let error = computer.sync().unwrap_err();
        assert!(matches!(error, Error::SyncDamaged(_)), "{error:?}");
    }
    assert_eq!((c.line(), w.numbers().len()), (line, 3));
    for later in [&w.server.join("00000002.ntvsync"), &third] {
        fs::rename(later.with_extension("away"), later).unwrap();
    }
    fs::write(&first, original).unwrap();
    // Names no save here could have had.
    for name in [
        "z".repeat(256),
        ".ntv-tmp-x".into(),
        ".NtV".into(),
        "..".into(),
    ] {
        fs::write(&third, &good).unwrap();
        forge(&third, |header, contents| {
            let digest = |bytes: &[u8]| blake3::hash(bytes).to_hex().to_string();
            let mut renamed: Vec<(String, String)> = Vec::new();
            // Folders are listed parent first: rewrite the last ones first.
            for index in (0..contents.len()).rev() {
                let file = &mut header["files"][index];
                if file["path"].as_str().unwrap().starts_with("objects/") {
                    continue;
                }
                let old = digest(&contents[index]);
                let mut text = String::from_utf8(contents[index].clone()).unwrap();
                text = text.replace("\"run.sh\"", &format!("\"{name}\""));
                for (from, to) in &renamed {
                    text = text.replace(from, to);
                }
                let new = digest(text.as_bytes());
                file["path"] = file["path"].as_str().unwrap().replace(&old, &new).into();
                file["size"] = text.len().into();
                contents[index] = text.into_bytes();
                renamed.push((old, new));
            }
            let list = header["saves"][0]["manifest"].as_str().unwrap().to_owned();
            let (_, new) = renamed.iter().find(|(old, _)| *old == list).unwrap();
            header["saves"][0]["manifest"] = new.clone().into();
        });
        refused(&name);
    }
    fs::write(&third, &good).unwrap();
    assert_eq!(w.b.sync().unwrap().received.len(), 2);
    w.same();
}

#[test]
#[serial]
fn a_folder_that_changes_under_a_sync_is_not_added_to() {
    let w = World::both();
    let program = w.temp.path().join("fake-ssh");
    // `meanwhile` runs once, after the folder was read and before an add.
    let during = |meanwhile: &str| {
        let script = format!(
            "#!/bin/sh\ncd '{}/server' || exit 1\ncase \"$1\" in *.ntv-incoming-*) [ -e ran ] || {{ touch ran; {meanwhile}; }} ;; esac\nexec sh -c \"$1\"\n",
            w.temp.path().display()
        );
        fs::write(&program, script).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_file(w.temp.path().join("server/ran")).ok();
        let place = SyncPlace::parse("s:project", program.to_str(), Path::new("/")).unwrap();
        SyncOptions {
            to: Some(place),
            take_theirs: false,
            ..SyncOptions::default()
        }
    };
    // Emptied: everything is sent again, not only the newest save.
    w.a.edit("readme", "two more\n");
    let report = w.a.sync_with(during("rm project/*")).unwrap();
    assert_eq!(report.sent.len(), 3);
    assert_eq!(w.numbers(), ["00000001.ntvsync"]);
    w.b.sync().unwrap();
    w.same();
    // Something else has the next name.
    w.a.edit("readme", "three more\n");
    assert!(matches!(
        w.a.sync_with(during("mkdir project/00000002.ntvsync")),
        Err(Error::SyncPlace(_, why)) if why.contains("in the way")
    ));
    assert_eq!(
        fs::read_dir(w.server.join("00000002.ntvsync"))
            .unwrap()
            .count(),
        0
    );
    fs::remove_dir(w.server.join("00000002.ntvsync")).unwrap();
    // Files that are not NTV's stay.
    fs::write(w.server.join(".incoming-mine"), "mine").unwrap();
    w.a.sync().unwrap();
    assert!(w.server.join(".incoming-mine").exists());
    fs::remove_file(w.server.join(".incoming-mine")).unwrap();
    // A lost earlier file is told, before it is needed.
    fs::rename(w.server.join("00000001.ntvsync"), w.temp.path().join("1")).unwrap();
    assert!(matches!(
        w.a.sync(),
        Err(Error::SyncDamaged(why)) if why.contains("files are gone")
    ));
}

#[test]
#[serial]
fn a_program_can_stand_in_for_ssh() {
    let w = World::new();
    let home = w.temp.path().join("home");
    fs::create_dir(&home).unwrap();
    let program = w.temp.path().join("fake-ssh");
    fs::write(
        &program,
        format!(
            "#!/bin/sh\n[ $# -eq 1 ] || exit 9\necho 'Welcome to the server'\ncd '{}' && exec sh -c \"$1\"\n",
            home.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let place = SyncPlace::parse("server:~/ntv/it's", program.to_str(), Path::new("/")).unwrap();
    let to = |place: &SyncPlace| SyncOptions {
        to: Some(place.clone()),
        take_theirs: false,
        ..SyncOptions::default()
    };
    // A login message in front of a file is noticed, never saved.
    w.a.sync_with(to(&place)).unwrap();
    assert!(home.join("ntv/it's/00000001.ntvsync").exists());
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&home.join("ntv/it's")), 0o700);
    assert_eq!(mode(&home.join("ntv/it's/00000001.ntvsync")), 0o600);
    assert!(matches!(
        w.b.on(|| sync_get(&place, &w.b.root)),
        Err(Error::SyncDamaged(_))
    ));
    assert!(!w.b.root.exists());
    let quiet = fs::read_to_string(&program)
        .unwrap()
        .replace("echo 'Welcome to the server'\n", "");
    fs::write(&program, quiet).unwrap();
    w.b.on(|| sync_get(&place, &w.b.root)).unwrap();
    w.same();

    fs::write(
        &program,
        "#!/bin/sh\necho 'no route to host' >&2\nexit 255\n",
    )
    .unwrap();
    assert!(matches!(
        w.b.sync(),
        Err(Error::SyncPlace(label, why)) if label == "server:ntv/it's" && why == "no route to host"
    ));
    w.b.sound();
}
