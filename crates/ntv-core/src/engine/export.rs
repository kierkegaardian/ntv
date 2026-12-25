use super::*;
use crate::git_process::{Output, git};
use std::io::Cursor;

fn bytes(output: Output) -> Result<Vec<u8>> {
    match output {
        Output::Bytes(v) => Ok(v),
        _ => Err(Error::Unavailable),
    }
}

impl Context {
    pub fn export_git(&self, destination: &Path) -> Result<()> {
        self.authorize_command("export-git")?;
        let manifest = self.current_projected_manifest()?;
        let destination = empty_destination(destination)?;
        materialize_new(&self.store, &manifest, &destination, false)?;
        git(
            &destination,
            &[
                "-c",
                "init.templateDir=",
                "init",
                "--quiet",
                "--object-format=sha1",
            ],
            None,
            false,
        )?;
        let mut index = Vec::new();
        let mut expected = Vec::new();
        for entry in &manifest.entries {
            let (input, _) = self.store.verified_reader(&entry.blob)?;
            let id = bytes(git(
                &destination,
                &["hash-object", "-w", "--no-filters", "--stdin"],
                Some(input),
                false,
            )?)?;
            let id = std::str::from_utf8(&id)
                .map_err(|_| Error::Git("invalid Git object identity".into()))?
                .trim();
            if id.len() != 40 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(Error::Git("invalid Git object identity".into()));
            }
            let Output::Digest(hash, size) =
                git(&destination, &["cat-file", "blob", id], None, true)?
            else {
                return Err(Error::Unavailable);
            };
            if hash != entry.blob || size != entry.size {
                return Err(Error::Integrity("Git export changed saved content".into()));
            }
            let mode = if entry.executable.unwrap_or(false) {
                "100755"
            } else {
                "100644"
            };
            index.extend_from_slice(format!("{mode} {id}\t{}\0", entry.path).as_bytes());
            expected.extend_from_slice(format!("{mode} {id} 0\t{}\0", entry.path).as_bytes());
        }
        git(
            &destination,
            &["update-index", "-z", "--index-info"],
            Some(Box::new(Cursor::new(index))),
            false,
        )?;
        if bytes(git(
            &destination,
            &["ls-files", "--stage", "-z"],
            None,
            false,
        )?)? != expected
        {
            return Err(Error::Integrity(
                "Git export index differs from saved paths/modes".into(),
            ));
        }
        git(
            &destination,
            &[
                "commit",
                "--quiet",
                "--allow-empty",
                "-m",
                "NTV authorized view export",
            ],
            None,
            false,
        )?;
        Ok(())
    }
}
