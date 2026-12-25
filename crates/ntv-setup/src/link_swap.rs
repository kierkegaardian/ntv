use ntv_core::{Error, Result, setup_paths::SafeDir};
use std::{ffi::CString, fs, path::Path};

pub fn exchange(dir: &SafeDir, temporary: &str, name: &str, expected: &Path) -> Result<()> {
    let a = CString::new(
        dir.anchored()
            .join(temporary)
            .as_os_str()
            .as_encoded_bytes(),
    )
    .map_err(|_| Error::InvalidLocator)?;
    let b = CString::new(dir.anchored().join(name).as_os_str().as_encoded_bytes())
        .map_err(|_| Error::InvalidLocator)?;
    let rc = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            a.as_ptr(),
            libc::AT_FDCWD,
            b.as_ptr(),
            libc::RENAME_EXCHANGE,
        )
    };
    if rc < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    dir.sync()?;
    if fs::read_link(dir.anchored().join(temporary))
        .ok()
        .as_deref()
        != Some(expected)
    {
        return Err(Error::Message(format!(
            "activation encountered a concurrent change; displaced entry retained at {}",
            dir.path.join(temporary).display()
        )));
    }
    // Retain displaced managed links as activation evidence, including on success.
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    #[test]
    fn changed_link_is_retained_and_refused() {
        let path = std::env::temp_dir().join(format!("ntv-link-test-{}", uuid::Uuid::new_v4()));
        let dir = SafeDir::open(&path, true).unwrap();
        symlink("/new", path.join("prepared")).unwrap();
        symlink("/unrelated", path.join("ntv")).unwrap();
        assert!(exchange(&dir, "prepared", "ntv", Path::new("/expected")).is_err());
        assert_eq!(
            fs::read_link(path.join("prepared")).unwrap(),
            Path::new("/unrelated")
        );
        assert_eq!(fs::read_link(path.join("ntv")).unwrap(), Path::new("/new"));
        fs::remove_dir_all(path).unwrap();
    }
}
