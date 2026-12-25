use super::*;
use std::collections::BTreeMap;

#[test]
fn rejects_unsafe_aliases_and_reserved_names() {
    for value in ["../x", "/x", "a\\b", ".NTV/x", "x/.GiT/y", "a//b"] {
        assert!(
            normalize_relative(Path::new(value), false).is_err(),
            "{value}"
        );
    }
    assert_eq!(
        normalize_relative(Path::new("safe/a.txt"), false).unwrap(),
        "safe/a.txt"
    );
    assert_eq!(normalize_relative(Path::new("."), true).unwrap(), "");
}

#[test]
fn detects_portable_case_collision() {
    assert!(validate_portable_collisions(["A.txt", "a.txt"]).is_err());
}

/// The 0.6.3 component check, kept to prove the fast path equivalent.
fn component_reference(component: &str) -> bool {
    if component.is_empty() || component == "." || component == ".." {
        return false;
    }
    if component.contains('\\') || component.contains('\0') {
        return false;
    }
    let nfc: String = component.nfc().collect();
    if nfc != component {
        return false;
    }
    let folded = component.to_lowercase();
    !RESERVED.iter().any(|reserved| folded == *reserved)
}

/// The 0.6.3 manifest check, kept to prove the linear version equivalent.
fn manifest_reference(manifest: &crate::model::Manifest) -> std::result::Result<(), String> {
    let mut seen = std::collections::BTreeSet::new();
    let mut components = BTreeMap::new();
    for entry in &manifest.entries {
        if normalize_relative(Path::new(&entry.path), false)
            .map_err(|_| "noncanonical".to_string())?
            != entry.path
            || !seen.insert(entry.path.clone())
        {
            return Err("noncanonical".into());
        }
        let mut prefix = String::new();
        for part in entry.path.split('/') {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(part);
            if let Some(existing) = components.insert(prefix.to_lowercase(), prefix.clone())
                && existing != prefix
            {
                return Err(format!("collision {existing} and {prefix}"));
            }
        }
    }
    for path in &seen {
        let mut parent = Path::new(path).parent();
        while let Some(p) = parent {
            if p.to_str().is_some_and(|s| seen.contains(s)) {
                return Err(format!("collision {path}"));
            }
            parent = p.parent();
        }
    }
    Ok(())
}

fn outcome(manifest: &crate::model::Manifest) -> std::result::Result<(), String> {
    validate_manifest(manifest).map_err(|e| match e {
        Error::PathCollision(m) => format!("collision {m}"),
        Error::Integrity(_) | Error::UnsafePath(_) => "noncanonical".into(),
        other => other.to_string(),
    })
}

#[test]
fn component_fast_path_matches_the_reference() {
    let samples = [
        "a",
        "A",
        ".ntv",
        ".NTV",
        ".Ntv-Store",
        ".ntv-tmp",
        "x.git",
        ".git",
        ".GIT",
        "",
        ".",
        "..",
        "a\\b",
        "nul\0",
        "caf\u{e9}",
        "cafe\u{301}",
        "\u{130}",
        "\u{212a}elvin",
        ".\u{130}tv",
        "\u{2126}",
        "\u{1e9e}",
        "MiXeD.TXT",
        "\u{fb01}le",
    ];
    for sample in samples {
        assert_eq!(
            validate_component(sample).is_ok(),
            component_reference(sample),
            "{sample:?}"
        );
    }
}

#[test]
fn linear_manifest_check_matches_the_reference() {
    let cases: &[&[&str]] = &[
        &["a", "b/c", "b/d"],
        &["A/x", "a/y"],
        &["a/x", "A/y", "b"],
        &["d/e", "D"],
        &["a", "a/b"],
        &["a/b/c", "a/b"],
        &["z/q", "a", "a/b/c"],
        &["x", "x"],
        &["a/b", "a/B/c"],
        &["caf\u{e9}/a", "CAF\u{c9}/b"],
        &["\u{212a}/a", "k/b"],
        &["a.b", "a/x", "a"],
        &["m/n", "m/n/o", "m"],
        &["./a"],
        &["a//b"],
        &["dir/.git/x"],
        &[],
    ];
    for case in cases {
        for order in [case.to_vec(), case.iter().rev().copied().collect()] {
            let manifest = crate::model::Manifest {
                format: crate::model::MANIFEST_FORMAT_VERSION,
                entries: order
                    .iter()
                    .map(|p| crate::model::ManifestEntry {
                        path: (*p).into(),
                        blob: "a".repeat(64),
                        size: 0,
                        executable: Some(false),
                        mode: None,
                    })
                    .collect(),
            };
            assert_eq!(
                outcome(&manifest),
                manifest_reference(&manifest),
                "{order:?}"
            );
        }
    }
}

#[test]
fn below_matches_strip_prefix_for_walked_paths() {
    for (root, path, expected) in [
        ("/r", "/r/a/b", Some("a/b")),
        ("/r/", "/r/a", Some("a")),
        ("/r", "/r", Some("")),
        ("/r", "/rx/a", None),
        ("/", "/a/b", Some("a/b")),
        ("r", "r/a", Some("a")),
    ] {
        assert_eq!(
            below(Path::new(root), Path::new(path)),
            expected.map(Path::new),
            "{root} {path}"
        );
    }
}
