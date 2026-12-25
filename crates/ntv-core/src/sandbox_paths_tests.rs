//! The allowlist validator: protected locations, their ancestors and
//! descendants are refused however they are spelled.
use super::*;
use crate::sandbox_system::resolve_program;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::symlink;

struct Layout {
    _temp: tempfile::TempDir,
    base: PathBuf,
    store: PathBuf,
    data: PathBuf,
    work: PathBuf,
    sibling: PathBuf,
    owner: PathBuf,
}

fn layout() -> Layout {
    let temp = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(temp.path()).unwrap();
    let store = base.join("store");
    let data = base.join("data");
    let work = data.join("views/p/task-1");
    let sibling = data.join("views/p/other-2");
    let owner = base.join("project");
    for dir in [
        &store.join("objects"),
        &work,
        &sibling,
        &owner,
        &base.join("free/sub"),
    ] {
        fs::create_dir_all(dir).unwrap();
    }
    fs::write(store.join("objects/obj"), b"fake object").unwrap();
    fs::write(owner.join("edit"), b"owner").unwrap();
    fs::write(base.join("free/file"), b"free").unwrap();
    Layout {
        _temp: temp,
        base,
        store,
        data,
        work,
        sibling,
        owner,
    }
}

fn protected(l: &Layout) -> Protected {
    let mut p = Protected::default();
    p.data(&l.data);
    p.fixed(&l.store);
    p.fixed(&l.owner);
    p.fixed(&l.sibling);
    p.fixed(&l.data.join("views/p/deleted-3")); // a removed old directory
    p
}

fn refused(list: &mut Allowlist, path: &Path) -> bool {
    matches!(
        list.allow(path, landlock::READ, "x"),
        Err(Error::SandboxPath(_))
    )
}

#[test]
fn protected_locations_their_parents_and_contents_are_refused() {
    let l = layout();
    let mut list = Allowlist::new(protected(&l), &l.work).unwrap();
    for path in [
        l.store.clone(),
        l.store.join("objects"),
        l.store.join("objects/obj"),
        l.data.clone(),
        l.data.join("views"),
        l.sibling.clone(),
        l.owner.clone(),
        l.owner.join("edit"),
        l.base.clone(),
        PathBuf::from("/"),
        l.base.parent().unwrap().to_path_buf(),
    ] {
        assert!(refused(&mut list, &path), "{}", path.display());
    }
}

#[test]
fn other_spellings_are_resolved_before_the_check() {
    let l = layout();
    let mut list = Allowlist::new(protected(&l), &l.work).unwrap();
    let link = l.base.join("free/to-store");
    symlink(&l.store, &link).unwrap();
    let file_link = l.base.join("free/to-object");
    symlink(l.store.join("objects/obj"), &file_link).unwrap();
    let parent_link = l.base.join("free/to-base");
    symlink(&l.base, &parent_link).unwrap();
    for path in [
        link,
        file_link,
        parent_link,
        l.owner.join("../store"),
        l.base.join("free/../data/./views/p/other-2"),
        l.work.join("../other-2"),
        l.work.join(".."),
        PathBuf::from(format!("/proc/self/root{}", l.store.display())),
    ] {
        assert!(refused(&mut list, &path), "{}", path.display());
    }
}

#[test]
fn a_removed_protected_directory_still_guards_its_parent() {
    let l = layout();
    let mut p = Protected::default();
    p.data(&l.data);
    p.fixed(&l.base.join("free/sub/gone"));
    let mut list = Allowlist::new(p, &l.work).unwrap();
    assert!(refused(&mut list, &l.base.join("free/sub")));
    assert!(refused(&mut list, &l.base.join("free")));
}

#[test]
fn unrelated_paths_are_allowed_and_files_get_file_rights_only() {
    let l = layout();
    let mut list = Allowlist::new(protected(&l), &l.work).unwrap();
    list.allow(&l.base.join("free/sub"), landlock::ALL_FS, "x")
        .unwrap();
    list.allow(&l.base.join("free/file"), landlock::ALL_FS, "x")
        .unwrap();
    let before = list.grants.len();
    fs::create_dir(l.work.join("inner")).unwrap();
    list.allow(&l.work.join("inner"), landlock::READ, "x")
        .unwrap();
    assert_eq!(
        list.grants.len(),
        before,
        "inside the work directory: already covered"
    );
    let grants = list.into_parts();
    assert_eq!(grants[0].access, landlock::ALL_FS);
    let file = grants
        .iter()
        .find(|g| g.path.ends_with("free/file"))
        .unwrap();
    assert_eq!(file.access, landlock::FILE_RIGHTS);
}

#[test]
fn the_work_directory_must_not_hold_or_sit_in_other_project_data() {
    let l = layout();
    for bad in [
        &l.owner,
        &l.store,
        &l.data,
        &l.data.join("views"),
        &l.base.join("free"),
    ] {
        assert!(
            matches!(
                Allowlist::new(protected(&l), bad),
                Err(Error::SandboxPath(_))
            ),
            "{}",
            bad.display()
        );
    }
    // Work nested in another project's directory is refused too.
    let nested = l.owner.join("nested-work");
    fs::create_dir(&nested).unwrap();
    assert!(Allowlist::new(protected(&l), &nested).is_err());
}

#[test]
fn missing_or_non_executable_commands_are_refused() {
    let l = layout();
    assert!(resolve_program(OsStr::new("./free/file"), &l.base).is_err());
    assert!(resolve_program(OsStr::new("no-such-command-ntv"), &l.base).is_err());
    assert!(resolve_program(OsStr::new("sh"), &l.base).is_ok());
}

#[test]
fn a_protected_entry_matching_the_work_directory_refuses_it() {
    // Only the target's own records are left out by the caller; any other
    // record naming the same directory means it is someone else's.
    let l = layout();
    let mut p = protected(&l);
    p.fixed(&l.work);
    assert!(matches!(
        Allowlist::new(p, &l.work),
        Err(Error::SandboxPath(_))
    ));
}

#[test]
fn paths_inside_any_ntv_managed_directory_are_refused() {
    let l = layout();
    let foreign = l.base.join("free/other-project");
    fs::create_dir_all(foreign.join("src")).unwrap();
    fs::write(foreign.join(".ntv"), b"{}").unwrap();
    let mut list = Allowlist::new(protected(&l), &l.work).unwrap();
    assert!(refused(&mut list, &foreign));
    assert!(refused(&mut list, &foreign.join("src")));
}
