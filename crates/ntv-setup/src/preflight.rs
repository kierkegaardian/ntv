use crate::args::{Args, Inputs};
use ntv_core::{
    Error, Result, StartCheck,
    setup_paths::{SafeDir, absolute},
};
use std::{
    fs,
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
};

pub fn inputs(args: &Args, release: String, package: String) -> Result<Inputs> {
    let prefix = absolute(
        &args
            .prefix
            .clone()
            .unwrap_or(ntv_core::data_location::home_directory()?.join(".local")),
    )?;
    let data_dir = absolute(
        &args
            .data_dir
            .clone()
            .unwrap_or(ntv_core::data_location::default_data_root()?),
    )?;
    let project = args.project.as_deref().map(absolute).transpose()?;
    let project_identity = project
        .as_ref()
        .map(|p| SafeDir::open(p, false)?.identity())
        .transpose()?;
    let store = args.store.as_deref().map(absolute).transpose()?;
    let mut exclusions = args.exclusions.clone();
    exclusions.sort();
    exclusions.dedup();
    Ok(Inputs {
        project,
        project_identity,
        prefix,
        store,
        data_dir,
        exclusions,
        release,
        package,
    })
}

pub fn nearest(path: &Path) -> Result<SafeDir> {
    let mut at = path;
    loop {
        match SafeDir::open(at, false) {
            Ok(dir) => return Ok(dir),
            Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                at = at.parent().ok_or(Error::InvalidLocator)?
            }
            Err(e) => return Err(e),
        }
    }
}

pub fn space(path: &Path, bytes: u64) -> Result<()> {
    let dir = nearest(path)?;
    let file = fs::File::open(dir.anchored())?;
    let mut stat = std::mem::MaybeUninit::<libc::statfs>::uninit();
    if unsafe { libc::fstatfs(file.as_raw_fd(), stat.as_mut_ptr()) } < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    let stat = unsafe { stat.assume_init() };
    // Qualification covers local ext4, Btrfs, XFS and tmpfs fixtures, not network/FUSE filesystems.
    if ![0xef53, 0x9123683e, 0x58465342, 0x01021994].contains(&stat.f_type) {
        return Err(Error::Message("unsupported setup filesystem".into()));
    }
    let available = stat.f_bavail.saturating_mul(stat.f_bsize as u64);
    if available < bytes.saturating_mul(3).saturating_add(16 * 1024 * 1024) {
        return Err(Error::Message(
            "insufficient free space for a recoverable installation".into(),
        ));
    }
    Ok(())
}
fn overlaps(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

pub fn check(input: &Inputs, package_bytes: u64) -> Result<Option<StartCheck>> {
    let releases = input.prefix.join("share/ntv/releases");
    let requests = input.prefix.join("share/ntv/setup");
    let bin = input.prefix.join("bin");
    for target in [&input.prefix, &input.data_dir, &releases, &requests, &bin] {
        nearest(target)?.require_owned()?;
    }
    // Prefix and data containers may overlap; managed payload/control namespaces may not.
    for target in [&releases, &requests, &bin] {
        if input.data_dir.starts_with(target) {
            return Err(Error::StoreInsideView);
        }
    }
    if let Some(store) = &input.store {
        if overlaps(store, &releases)
            || overlaps(store, &requests)
            || overlaps(store, &bin)
            || input.data_dir.starts_with(store)
            || (store.starts_with(&input.data_dir)
                && !store.starts_with(input.data_dir.join("stores")))
            || store == &input.data_dir.join("stores")
        {
            return Err(Error::StoreInsideView);
        }
        nearest(store)?.require_owned()?;
    }
    space(&input.prefix, package_bytes)?;
    if let Some(project) = &input.project {
        for ancestor in project.ancestors() {
            let git = ancestor.join(".git");
            let marker = fs::symlink_metadata(&git).ok();
            if marker
                .is_some_and(|m| ancestor == project || !m.is_dir() || git.join("HEAD").exists())
            {
                return Err(Error::Message(
                    "existing Git adoption requires a separate explicit workflow; use install-only"
                        .into(),
                ));
            }
        }
        let dir = SafeDir::open(project, false)?;
        dir.require_owned()?;
        if Some(dir.identity()?) != input.project_identity {
            return Err(Error::StaleView);
        }
        for target in [&input.data_dir, &releases, &requests, &bin] {
            if overlaps(project, target) {
                return Err(Error::StoreInsideView);
            }
        }
        if input.store.as_ref().is_some_and(|s| overlaps(project, s)) {
            return Err(Error::StoreInsideView);
        }
        let checked =
            ntv_core::start_check(project, input.store.as_deref(), Some(&input.exclusions))?;
        if let Some(store) = &checked.store
            && (overlaps(store, &releases) || overlaps(store, &requests) || overlaps(store, &bin))
        {
            return Err(Error::StoreInsideView);
        }
        space(
            input.store.as_deref().unwrap_or(&input.data_dir),
            checked.capture_bytes,
        )?;
        return Ok(Some(checked));
    }
    Ok(None)
}

pub fn binding(root: &Path) -> Result<serde_json::Value> {
    let dir = SafeDir::open(root, false)?;
    let locator: serde_json::Value = serde_json::from_slice(&dir.read(".ntv")?)?;
    let store = PathBuf::from(locator["store_path"].as_str().ok_or(Error::OwnerOnly)?);
    let store_dir = SafeDir::open(&store, false)?;
    let metadata = fs::metadata(store_dir.anchored())?;
    Ok(
        serde_json::json!({"project_id":locator["project_id"],"view_id":locator["view_id"],"store":store,"store_identity":[metadata.dev(),metadata.ino()]}),
    )
}

pub fn installation(prefix: &Path) -> Result<()> {
    let bin = prefix.join("bin");
    let releases = prefix.join("share/ntv/releases");
    let dir = match SafeDir::open(&bin, false) {
        Ok(d) => d,
        Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    match fs::read_link(dir.anchored().join("ntv")) {
        Ok(target) => {
            let target = if target.is_absolute() {
                target
            } else {
                bin.join(target)
            };
            if target.parent().and_then(Path::parent) != Some(releases.as_path())
                || target.file_name().and_then(|v| v.to_str()) != Some("ntv")
                || !target
                    .parent()
                    .and_then(Path::file_name)
                    .and_then(|v| v.to_str())
                    .is_some_and(crate::package::hex)
            {
                return Err(Error::Message(
                    "existing ntv link is not managed by this installer".into(),
                ));
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(_) => {
            return Err(Error::Message(
                "existing ntv is not a managed link; choose another prefix".into(),
            ));
        }
    }
    Ok(())
}
