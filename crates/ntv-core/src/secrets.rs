//! Files that hold somebody's passwords or keys, as far as a name and the
//! beginning of the file tell. New ones are not saved unless their owner says
//! so; what is typed into ordinary source is not looked for.
use crate::policy::covered;
use crate::same_file::FileId;
use crate::{Result, model::Policy, path};
use std::collections::BTreeSet;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use walkdir::DirEntryExt;

/// How much of a file is looked at.
const BEGINNING: u64 = 64 * 1024;

const KEY: &[&str] = &["PRIVATE KEY-----", "PRIVATE KEY BLOCK-----"];
const TOKENS: &[&str] = &["\"private_key\"", "\"client_secret\"", "\"refresh_token\""];

enum Looks {
    Ordinary,
    Private,
    /// Private if it has one of these.
    IfItHas(&'static [&'static str]),
    /// Private if a password or key is written out in it.
    IfItSets,
}

/// `.env` and its kind, apart from the examples made to be shared and the
/// encrypted ones.
fn environment(name: &str) -> bool {
    let shared = |part: &str| {
        matches!(
            part,
            "example" | "sample" | "template" | "dist" | "defaults" | "schema" | "test" | "vault"
        )
    };
    let parts: Vec<_> = name.split('.').collect();
    let local = parts.last() == Some(&"local");
    parts.contains(&"env")
        && (local || name.starts_with(".env") || name.ends_with(".env"))
        && (parts.contains(&"local") || !parts.iter().any(|part| shared(part)))
}

/// Folders that are private with all that is in them.
fn private_folder(name: &str) -> bool {
    let name = name.to_lowercase();
    environment(&name) || matches!(name.as_str(), ".ssh" | ".gnupg" | ".aws")
}

fn looks(name: &str) -> Looks {
    let name = name.to_lowercase();
    // What editors leave beside a file.
    let name = name
        .trim_start_matches(".#")
        .trim_matches('#')
        .trim_end_matches('~');
    let ends = |endings: &[&str]| endings.iter().any(|end| name.ends_with(end));
    let has = |words: &[&str]| words.iter().any(|word| name.contains(word));
    match name {
        "id_rsa" | "id_dsa" | "id_ecdsa" | "id_ed25519" | "id_ecdsa_sk" | "id_ed25519_sk"
        | ".netrc" | "_netrc" | ".pgpass" | ".git-credentials" | ".htpasswd" | ".vault-token"
        | ".vault_pass" | "master.key" | "secrets.toml" => Looks::Private,
        // The one every Android project has, with a password everybody knows.
        "debug.keystore" => Looks::Ordinary,
        ".npmrc" | ".yarnrc.yml" => Looks::IfItHas(&["_authToken", "_password", "npmAuthToken"]),
        ".pypirc" => Looks::IfItHas(&["password"]),
        ".dockercfg" => Looks::IfItHas(&["\"auth\""]),
        "kubeconfig" => Looks::IfItHas(&["client-key-data:", "token:", "password:"]),
        "wp-config.php" => Looks::IfItHas(&["DB_PASSWORD"]),
        "key.properties" | "keystore.properties" | "signing.properties" => {
            Looks::IfItHas(&["storePassword", "keyPassword"])
        }
        ".envrc" | ".flaskenv" | ".my.cnf" | ".s3cfg" | ".boto" | "credentials"
        | "credentials.json" | "local.properties" | "local_settings.py" | "settings_local.py"
        | "secret.json" | "secret.yaml" | "secret.yml" | "secrets.ini" | "secrets.json"
        | "secrets.properties" | "secrets.py" | "secrets.yaml" | "secrets.yml" => Looks::IfItSets,
        _ if environment(name) => Looks::Private,
        _ if ends(&[".p12", ".pfx", ".jks", ".keystore", ".kdbx", ".ppk"]) => Looks::Private,
        _ if ends(&[".tfstate", ".tfstate.backup"]) => Looks::Private,
        _ if ends(&[".pem", ".key", ".p8", ".asc"]) => Looks::IfItHas(KEY),
        _ if ends(&[".tfvars", ".tfvars.json"]) => Looks::IfItSets,
        _ if ends(&[".json"]) && has(&["credential", "secret", "service"]) => {
            Looks::IfItHas(TOKENS)
        }
        _ => Looks::Ordinary,
    }
}

/// Whether the file `name` is private; `open` gets its content if the name
/// does not tell.
fn private<R: Read>(name: &str, open: impl FnOnce() -> Option<R>) -> bool {
    let tells: &dyn Fn(&str) -> bool = match looks(name) {
        Looks::Ordinary => return false,
        Looks::Private => return true,
        Looks::IfItHas(marks) => &move |text| marks.iter().any(|mark| text.contains(mark)),
        Looks::IfItSets => &sets_a_secret,
    };
    let mut text = Vec::new();
    let read = open().map(|file| file.take(BEGINNING).read_to_end(&mut text));
    // What cannot be read cannot be saved either.
    matches!(read, Some(Ok(_))) && tells(&String::from_utf8_lossy(&text))
}

/// The same for a path: it can also be in a private folder.
pub(crate) fn private_path<R: Read>(path: &str, open: impl FnOnce() -> Option<R>) -> bool {
    let (folders, name) = path.rsplit_once('/').unwrap_or(("", path));
    folders.split('/').any(private_folder) || private(name, open)
}

/// Whether the name alone could make a file or folder private.
pub(crate) fn by_name(path: &str) -> bool {
    let (folders, name) = path.rsplit_once('/').unwrap_or(("", path));
    folders.split('/').any(private_folder)
        || private_folder(name)
        || !matches!(looks(name), Looks::Ordinary)
}

/// Files and folders below `root` that no rule covers yet and that are
/// private: by their name, or because they are one of the files `known`
/// under another name. Sorted. `saved` tells whether the project has
/// something at a path.
pub(crate) fn found(
    root: &Path,
    policy: &Policy,
    known: &BTreeSet<FileId>,
    saved: &mut dyn FnMut(&str) -> Result<bool>,
) -> Result<Vec<String>> {
    let rules = policy.left_out();
    let inodes: BTreeSet<u64> = known.iter().map(|id| id.inode).collect();
    let mut found = Vec::new();
    let mut linked = BTreeSet::new();
    let mut walk = walkdir::WalkDir::new(root).follow_links(false).into_iter();
    // A folder that cannot be read is reported by the scan that follows.
    while let Some(entry) = walk.next() {
        let Ok(entry) = entry else { continue };
        let folder = entry.file_type().is_dir();
        let path = path::below(root, entry.path()).and_then(Path::to_str);
        let (Some(name), Some(path)) = (entry.file_name().to_str(), path) else {
            continue;
        };
        if entry.depth() == 0 {
            continue;
        }
        if path::is_exact_metadata_component(name) || covered(&rules, path) {
            if folder {
                walk.skip_current_dir();
            }
            continue;
        }
        let about = || std::fs::symlink_metadata(entry.path()).ok();
        let id = || FileId::of(&about()?);
        let is = match folder {
            true => private_folder(name),
            false => {
                private(name, || std::fs::File::open(entry.path()).ok())
                    || inodes.contains(&entry.ino()) && id().is_some_and(|id| known.contains(&id))
            }
        };
        if !is || covered(&policy.not_private, path) || saved(path)? {
            continue;
        }
        found.push(path.to_owned());
        if folder {
            walk.skip_current_dir();
        } else if about().is_some_and(|about| about.nlink() > 1) {
            linked.extend(id());
        }
    }
    if !linked.is_subset(known) {
        // The same files may be here by another name too.
        return self::found(root, policy, &(known | &linked), saved);
    }
    found.sort();
    Ok(found)
}

/// Name and value of a setting, as most kinds of files write them.
fn setting(line: &str) -> Option<(&str, &str)> {
    let name = |text: &str| {
        let text = text.strip_prefix("export ").unwrap_or(text);
        let text = text.trim_matches(around_values);
        !text.is_empty()
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_.-/:".contains(c))
    };
    let split = |sign: char| {
        let parts = line.split_once(sign);
        parts.filter(|(left, right)| name(left) && !right.trim_matches('=').is_empty())
    };
    split('=').or_else(|| split(':'))
}

fn around_values(c: char) -> bool {
    c.is_whitespace() || "\"',;".contains(c)
}

/// Whether a password or key is written out in `text`, not only its name or
/// where it comes from. Encrypted ones are meant to be shared.
fn sets_a_secret(text: &str) -> bool {
    let secret = |part: &str| {
        let part = part.trim();
        if part.starts_with('#') || part.starts_with("//") {
            return false;
        }
        setting(part).is_some_and(|(name, value)| {
            let value = value.trim();
            let quoted = value.starts_with(['"', '\'']);
            let value = value.trim_matches(around_values);
            let from_elsewhere = value.starts_with(['$', '<', '%'])
                || value.starts_with("ENC[")
                || !quoted && value.contains(['(', '[', '$', '<']);
            telling(name) && value.len() >= 6 && !from_elsewhere
        })
    };
    !text.contains("SealedSecret") && text.split(['\n', '{', '}', ',']).any(secret)
}

/// Whether a setting of this name holds something secret.
fn telling(name: &str) -> bool {
    let name = name.to_lowercase();
    let told = ["pass", "pwd", "secret", "token", "key", "auth", "cred"];
    told.iter().any(|word| name.contains(word))
}

/// Passwords and keys that are only in the environment, written as a private
/// file would have them. Short values are words such as `true`.
pub(crate) fn in_environment(
    variables: impl Iterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
) -> String {
    let texts = variables.filter_map(|(name, value)| {
        let (name, value) = (name.into_string().ok()?, value.into_string().ok()?);
        (telling(&name) && value.len() >= 8 && !value.starts_with('/')).then(|| {
            value
                .lines()
                .map(|v| format!("{name}={v}\n"))
                .collect::<String>()
        })
    });
    texts.collect()
}

/// Stands for something secret in a command's output.
const HIDDEN: &str = "***";

/// What is secret in one line of a private file. The names of settings are
/// not, nor are values that read like `localhost`.
fn secret_parts(line: &str) -> Vec<&str> {
    let line = line.trim();
    if line.starts_with('#') || line.starts_with("-----") {
        return Vec::new();
    }
    let line = line.trim_matches(around_values);
    let Some((left, value)) = setting(line) else {
        // One line of a key.
        return Vec::from_iter((line.len() >= 8).then_some(line));
    };
    let value = value.trim_matches(around_values);
    let mut parts = Vec::new();
    if telling(left) && value.len() >= 4 {
        parts.push(value);
    }
    // The password in an address, and the lines of a key written as one.
    let pieces = value
        .split("\\n")
        .flat_map(|line| line.split(|c: char| around_values(c) || ":/@?&=\\{}[]".contains(c)));
    parts.extend(pieces.filter(|piece| {
        piece.len() >= 12 || piece.len() >= 6 && piece.contains(|c: char| c.is_ascii_digit())
    }));
    parts
}

/// `output` without what is secret in `files`, the texts of private files. A
/// command that prints its settings does not tell them to whoever reads what
/// it printed; one that means to can still do so in another form.
pub(crate) fn hide(output: String, files: &[String]) -> String {
    let lines = files.iter().flat_map(|text| text.lines());
    let mut parts: Vec<_> = lines.flat_map(secret_parts).collect();
    // The longest first: one can be part of another.
    parts.sort_by(|a, b| b.len().cmp(&a.len()).then(a.cmp(b)));
    parts.dedup();
    let found = parts.into_iter().filter(|part| output.contains(part));
    let found: Vec<_> = found.map(str::to_owned).collect();
    found
        .iter()
        .fold(output, |text, part| text.replace(part, HIDDEN))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_does_not_tell_what_private_files_hold() {
        let env = "# FAKE\nexport API_TOKEN='canary-1234'\nDB=postgres://shop:canary77@localhost:5432/shop\nPIN_KEY=abcd\nMODE=development\n";
        let key = "-----BEGIN FAKE PRIVATE KEY-----\nQ0FOQVJZ\nRkFLRQ==\n-----END\n";
        let json = "{\n  \"private_key\": \"-----BEGIN\\nQ0FOQVJZLUpTT04=\\n-----END\",\n  \"port\": 8080\n}\n";
        let files = [env, key, json].map(str::to_owned);
        let hidden = |text: &str| hide(text.to_owned(), &files);
        assert_eq!(
            hidden("KeyError: 'API_TOKEN'; got canary-1234 and abcd"),
            "KeyError: 'API_TOKEN'; got *** and ***"
        );
        assert_eq!(
            hidden("no answer from postgres://shop:canary77@localhost:5432/shop in development"),
            "no answer from postgres://shop:***@localhost:5432/shop in development"
        );
        assert_eq!(hidden("Q0FOQVJZ\nRkFLRQ=="), "***\n***");
        assert_eq!(hidden("Q0FOQVJZLUpTT04 at port 8080"), "*** at port 8080");
        assert_eq!(
            hidden("-----BEGIN FAKE PRIVATE KEY-----"),
            "-----BEGIN FAKE PRIVATE KEY-----"
        );
    }

    #[test]
    fn output_does_not_tell_what_the_environment_holds() {
        let variables = [
            ("DEPLOY_TOKEN", "canary-5678"),
            (
                "SIGNING_KEY",
                "-----BEGIN FAKE-----\nQ0FOQVJZ\n-----END-----",
            ),
            ("AUTH_MODE", "none"),
            ("SSH_AUTH_SOCK", "/run/user/1000/agent"),
            ("EDITOR", "an-ordinary-editor"),
        ];
        let text = in_environment(variables.iter().map(|(n, v)| (n.into(), v.into())));
        assert_eq!(
            hide(
                "canary-5678 Q0FOQVJZ none /run/user/1000/agent an-ordinary-editor".into(),
                &[text]
            ),
            "*** *** none /run/user/1000/agent an-ordinary-editor"
        );
    }

    fn is(name: &str, text: &str) -> bool {
        private(name, || Some(text.as_bytes()))
    }

    #[test]
    fn names_that_hold_secrets_by_convention() {
        for name in [
            ".env",
            ".env.local",
            ".env.production",
            ".env.test.local",
            "db.env",
            ".ENV",
            "env.local",
            "app.env.local",
            ".env~",
            ".#.env",
            ".env.swp",
            ".htpasswd",
            "master.key",
            "terraform.tfstate",
            "id_ed25519",
            ".netrc",
            "release.jks",
            "cert.pfx",
            "secrets.toml",
        ] {
            assert!(is(name, ""), "{name}");
        }
        for name in [
            ".env.example",
            ".env.sample",
            "example.env",
            ".env.test",
            ".env.vault",
            ".envrc",
            "env.local.ts",
            "env",
            "env.py",
            "environment.ts",
            "id_rsa.pub",
            "debug.keystore",
            "keys.rs",
            "secret.rs",
        ] {
            assert!(!is(name, "PRIVATE KEY-----"), "{name}");
        }
    }

    #[test]
    fn a_folder_can_be_private_as_a_whole() {
        let path = |path: &str| private_path(path, || Some(&b"text"[..]));
        assert!(path(".env/token") && path("home/.ssh/config") && path(".aws/cli/x"));
        assert!(!path("env/token") && !path("environment/x") && !path("src/x"));
        assert!(by_name(".env/token") && by_name("a/.env") && !by_name("a/b"));
    }

    #[test]
    fn others_are_told_by_what_is_in_them() {
        let key = "-----BEGIN FAKE PRIVATE KEY-----\n";
        assert!(is("server.key", key) && is("tls.PEM", key));
        assert!(!is("server.pem", "-----BEGIN CERTIFICATE-----\n"));
        assert!(!is("en.key", "a translation"));
        assert!(is(
            "gcp-service-account.json",
            "{\"private_key\": \"FAKE\"}"
        ));
        assert!(!is("services.json", "[]"));
        assert!(is(".npmrc", "//registry/:_authToken=FAKE"));
        assert!(!is(".npmrc", "save-exact=true"));
        assert!(!private("server.key", || None::<&[u8]>));
        // One written out, not where it comes from or an encrypted one.
        for (name, text) in [
            (".envrc", "use nix\nexport API_TOKEN=canary-1\n"),
            (
                "credentials",
                "[default]\naws_secret_access_key = canary/1\n",
            ),
            (
                "credentials.json",
                "{\"Id\":\"a\",\"SecretAccessKey\":\"canary-1\"}",
            ),
            ("secrets.yml", "production:\n  db_password: canary-1\n"),
            ("local_settings.py", "SECRET_KEY = 'canary(1)'\n"),
            ("prod.auto.tfvars", "db_password = \"canary-1\"\n"),
        ] {
            assert!(is(name, text), "{name}");
            assert!(!is("other.txt", text), "{name}");
        }
        for (name, text) in [
            (".envrc", "use nix\nexport API_TOKEN=$(pass show api)\n"),
            ("secrets.yml", "db_password: ENC[AES256_GCM,data:abc]\n"),
            (
                "secrets.yaml",
                "db_password: ${DB_PASSWORD}\n# token: canary-1\n",
            ),
            (
                "secret.yaml",
                "kind: SealedSecret\npassword: AgBy3i4OJSWK\n",
            ),
            (
                "local_settings.py",
                "SECRET_KEY = os.environ[\"SECRET_KEY\"]\nDEBUG = True\n",
            ),
            ("prod.tfvars", "region = \"eu-central-1\"\n"),
        ] {
            assert!(!is(name, text), "{name}: {text}");
        }
        // Only the beginning is looked at.
        let late = " ".repeat(BEGINNING as usize) + key;
        assert!(!is("server.key", &late));
    }
}
