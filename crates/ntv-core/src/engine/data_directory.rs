//! Whether the data directory in use is the one this project belongs to.
//! An owner directory's link names its history, so saving works without it;
//! its registry, sync settings and work directories are kept there.
use super::*;
use crate::data_location::real_path;

impl Context {
    /// Before anything is kept in, or looked up through, the data directory:
    /// it is this project's own, by a path NTV can write through. An agent's
    /// directory was found through it, and is told nothing about it.
    pub fn require_its_data_directory(&self) -> Result<()> {
        if !self.is_owner() {
            return Ok(());
        }
        check(self.project.id, &self.store.root)
    }
}

fn check(project: Uuid, store: &Path) -> Result<()> {
    let data = data_root()?;
    real_path(&data)?;
    match registry_selects(project, store)? {
        true => Ok(()),
        false => Err(Error::OtherDataDirectory(data)),
    }
}

/// Why the link in `root` was refused. Only an owner directory whose link and
/// history agree is told what is wrong with the data directory; any other
/// caller gets `refused`, whatever its link names.
pub(super) fn explain(root: &Path, refused: Error) -> Error {
    let Ok(Some((project, store))) = own_link(root) else {
        return refused;
    };
    match check(project, &store) {
        Err(why @ (Error::OtherDataDirectory(_) | Error::DataDirectoryPath(..))) => why,
        _ => refused,
    }
}

/// The project and store named by an owner directory's current link, if the
/// store's own records agree with it in every point.
fn own_link(root: &Path) -> Result<Option<(Uuid, PathBuf)>> {
    let bytes = crate::fsutil::read_regular_no_follow(root, Path::new(".ntv"))?;
    let locator: Locator = serde_json::from_slice(&bytes)?;
    let Some(path) = locator.store_path else {
        return Ok(None);
    };
    let store = Store::new(path);
    store.verify_permissions()?;
    let project = store.project()?;
    let view = store.view(locator.view_id)?;
    let agrees = locator.format == FORMAT_VERSION
        && project.id == locator.project_id
        && view.project_id == project.id
        && view.kind == ViewKind::Owner
        && view.principal == project.owner
        && view.version == locator.view_version
        && fs::canonicalize(&view.root)? == fs::canonicalize(root)?;
    Ok(agrees.then_some((project.id, store.root)))
}
