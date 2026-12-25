use super::*;

fn object(bytes: &[u8]) -> PackFile {
    let digest = blake3::hash(bytes).to_hex().to_string();
    PackFile {
        path: format!("objects/{}/{}", &digest[..2], &digest[2..]),
        size: bytes.len() as u64,
    }
}

fn save(parent: Option<Uuid>) -> PackSave {
    PackSave {
        id: Uuid::new_v4(),
        parent,
        manifest: "0".repeat(64),
        actor: "owner".into(),
        action: "save".into(),
        intent: "x".into(),
        created_at: "2026-12-22T00:00:00.000Z".into(),
        evidence: None,
    }
}

fn header(files: Vec<PackFile>) -> PackHeader {
    let first = save(None);
    let second = save(Some(first.id));
    PackHeader {
        project: PackProject {
            id: Uuid::new_v4(),
            owner: "owner".into(),
            created_at: "2026-12-22T00:00:00.000Z".into(),
        },
        store_format: 5,
        number: 1,
        previous: None,
        saves: vec![first, second],
        ignores: vec!["target".into()],
        files,
    }
}

fn written(header: &PackHeader, content: &[&[u8]]) -> Result<Vec<u8>> {
    let mut file = tempfile::tempfile().unwrap();
    Pack::write(&mut file, header, |f| {
        let found = content.iter().find(|c| object(c).path == f.path);
        Ok(Box::new(std::io::Cursor::new(found.unwrap().to_vec())))
    })?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).unwrap();
    Ok(bytes)
}

fn reopened(bytes: &[u8]) -> Result<Pack> {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(bytes).unwrap();
    Pack::open(&Rc::new(file), 0)
}

#[test]
fn files_read_one_after_the_other_share_a_single_open_file() {
    let shared = Rc::new(tempfile::tempfile().unwrap());
    let contents: [&[u8]; 3] = [b"first\n", b"", b"the third\n"];
    let mut packs = Vec::new();
    for content in contents {
        let bytes = written(&header(vec![object(content)]), &[content]).unwrap();
        let mut file: &File = &shared;
        let begin = file.seek(SeekFrom::End(0)).unwrap();
        file.write_all(&bytes).unwrap();
        packs.push(Pack::open(&shared, begin).unwrap());
    }
    for (pack, content) in packs.iter().zip(contents).rev() {
        assert_eq!(pack.read(0).unwrap(), content);
    }
    // One that is cut short is not completed by what came before it.
    let mut file: &File = &shared;
    let begin = file.seek(SeekFrom::End(0)).unwrap();
    file.write_all(b"ntv-sync 1\n").unwrap();
    assert!(Pack::open(&shared, begin).is_err());
}

#[test]
fn a_file_reads_back_and_any_changed_byte_is_noticed() {
    let content: [&[u8]; 3] = [b"alpha\n", b"", b"beta\n"];
    let header = header(content.iter().map(|c| object(c)).collect());
    let bytes = written(&header, &content).unwrap();
    let pack = reopened(&bytes).unwrap();
    assert_eq!(pack.header.saves.len(), 2);
    assert_eq!(bytes[bytes.len() - 64..], *pack.digest.as_bytes());
    // Out of order, as an importer may read them.
    for index in [2, 0, 1] {
        assert_eq!(pack.read(index).unwrap(), content[index]);
    }
    for at in 0..bytes.len() {
        let mut changed = bytes.clone();
        changed[at] ^= 1;
        assert!(reopened(&changed).is_err(), "byte {at}");
    }
    for end in [0, 10, 100, bytes.len() - 1] {
        assert!(reopened(&bytes[..end]).is_err(), "cut at {end}");
    }
}

#[test]
fn headers_that_name_anything_else_are_refused() {
    let ok = header(vec![object(b"a")]);
    assert!(ok.check().is_ok());
    let refused = |change: &dyn Fn(&mut PackHeader)| {
        let mut h = ok.clone();
        change(&mut h);
        assert!(h.check().is_err());
    };
    for path in [
        "objects/../../x",
        "state.json",
        "views/a.json",
        "manifests/x.json",
        "objects/ABC",
        "/etc/passwd",
    ] {
        refused(&|h| h.files[0].path = path.into());
    }
    refused(&|h| h.files.push(h.files[0].clone()));
    refused(&|h| {
        h.files[0].path = format!("manifests/{}.json", "a".repeat(64));
        h.files[0].size = MAX_DOCUMENT_BYTES + 1;
    });
    refused(&|h| h.saves[1].parent = None);
    refused(&|h| h.saves[1].id = h.saves[0].id);
    refused(&|h| h.saves[0].action = "../x".into());
    refused(&|h| h.saves[0].actor = "a b".into());
    refused(&|h| h.saves[0].created_at = "today".into());
    refused(&|h| h.ignores.push("../up".into()));
    refused(&|h| h.number = 2);
    refused(&|h| h.store_format = 6);
    refused(&|h| h.project.owner = String::new());
}
