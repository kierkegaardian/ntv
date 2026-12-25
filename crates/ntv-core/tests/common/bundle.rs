#![allow(dead_code)]
//! Backup files taken apart and put together again without NTV's own code:
//! the tar file of 0.10.0 (`write`) and the JSON file before it (`write_json`).
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, os::unix::fs::MetadataExt, path::Path};

#[derive(Clone, Serialize, Deserialize)]
pub struct File {
    pub path: String,
    pub mode: u32,
    pub bytes_base64: String,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Payload {
    pub format: u32,
    pub project_id: uuid::Uuid,
    pub files: Vec<File>,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Bundle {
    pub checksum: String,
    pub payload: Payload,
}

fn base64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn header(name: &[u8], size: usize, kind: u8) -> Vec<u8> {
    let mut b = vec![0; 512];
    let n = name.len().min(100);
    b[..n].copy_from_slice(&name[..n]);
    let mut put = |at: usize, text: &str| b[at..at + text.len()].copy_from_slice(text.as_bytes());
    put(100, "0000600\0");
    put(108, "0000000\0");
    put(116, "0000000\0");
    put(124, &format!("{size:011o}\0"));
    put(136, "00000000000\0");
    put(148, "        ");
    put(257, "ustar\0");
    put(263, "00");
    b[156] = kind;
    let sum: usize = b.iter().map(|v| usize::from(*v)).sum();
    b[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    b
}

fn padded(bytes: &[u8]) -> Vec<u8> {
    let mut b = bytes.to_vec();
    b.resize(bytes.len().div_ceil(512) * 512, 0);
    b
}

/// The header blocks and the content blocks of one entry.
fn entry(path: &str, bytes: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut head = Vec::new();
    if path.len() > 100 {
        let length = path.len() + 7 + 3; // "NNN path=…\n"
        assert!((100..1000).contains(&length));
        let line = format!("{length} path={path}\n");
        assert_eq!(line.len(), length);
        head.extend(header(b"ntv-long-entry", length, b'x'));
        head.extend(padded(line.as_bytes()));
    }
    head.extend(header(path.as_bytes(), bytes.len(), b'0'));
    (head, padded(bytes))
}

fn number(field: &[u8]) -> usize {
    let text = std::str::from_utf8(field).unwrap();
    usize::from_str_radix(text.trim_end_matches('\0'), 8).unwrap()
}

impl Bundle {
    pub fn load(path: &Path) -> Self {
        let bytes = fs::read(path).unwrap();
        if bytes.starts_with(b"{") {
            return serde_json::from_slice(&bytes).unwrap();
        }
        let (mut at, mut long, mut all) = (0, None, Vec::new());
        while bytes[at] != 0 {
            let head = &bytes[at..at + 512];
            let size = number(&head[124..136]);
            let content = &bytes[at + 512..at + 512 + size];
            at += 512 + size.div_ceil(512) * 512;
            if head[156] == b'x' {
                let line = std::str::from_utf8(content).unwrap();
                long = Some(line.split_once("path=").unwrap().1.trim_end().to_owned());
                continue;
            }
            let name = head[..100].split(|b| *b == 0).next().unwrap();
            let name = String::from_utf8(name.to_vec()).unwrap();
            all.push((long.take().unwrap_or(name), content.to_vec()));
        }
        assert_eq!(at + 1024, bytes.len());
        let first: serde_json::Value = serde_json::from_slice(&all[0].1).unwrap();
        let last: serde_json::Value = serde_json::from_slice(&all.last().unwrap().1).unwrap();
        let files = all[1..all.len() - 1].iter().map(|(path, content)| File {
            path: path.clone(),
            mode: 0o600,
            bytes_base64: base64(content),
        });
        Self {
            checksum: last["checksum"].as_str().unwrap().into(),
            payload: Payload {
                format: 1,
                project_id: first["project_id"].as_str().unwrap().parse().unwrap(),
                files: files.collect(),
            },
        }
    }

    /// As NTV 0.10.0 writes it, with a checksum that fits.
    pub fn write(&self, path: &Path) {
        let project = self.payload.project_id;
        let first = format!(
            r#"{{"format":2,"project_id":"{project}","needs":"NTV 0.10.0 or newer; tar can unpack it"}}"#
        );
        let mut files = vec![("ntv-backup.json".to_owned(), first.into_bytes())];
        let mut bytes = 0;
        let mut sorted = self.payload.files.clone();
        sorted.sort_by(|a, b| a.path.cmp(&b.path));
        for file in sorted {
            let content = base64::engine::general_purpose::STANDARD
                .decode(&file.bytes_base64)
                .unwrap();
            bytes += content.len();
            files.push((file.path, content));
        }
        let mut out = Vec::new();
        let mut checksum = blake3::Hasher::new();
        for (path, content) in &files {
            let (head, body) = entry(path, content);
            checksum.update(&head);
            checksum.update(blake3::hash(content).as_bytes());
            out.extend(head);
            out.extend(body);
        }
        let last = format!(
            r#"{{"files":{},"bytes":{bytes},"checksum":"{}"}}"#,
            files.len() - 1,
            checksum.finalize().to_hex()
        );
        let (head, body) = entry("ntv-backup-end.json", last.as_bytes());
        out.extend(head);
        out.extend(body);
        out.extend([0; 1024]);
        fs::write(path, out).unwrap();
    }

    /// As NTV wrote it before 0.10.0.
    pub fn write_json(&self, path: &Path) {
        let mut copy = self.clone();
        copy.checksum = blake3::hash(&serde_json::to_vec(&copy.payload).unwrap())
            .to_hex()
            .to_string();
        fs::write(path, serde_json::to_vec(&copy).unwrap()).unwrap();
    }

    pub fn edit(&mut self, path: &str, edit: impl FnOnce(&mut serde_json::Value)) {
        let file = self
            .payload
            .files
            .iter_mut()
            .find(|f| f.path == path)
            .unwrap();
        let mut value = serde_json::from_slice(
            &base64::engine::general_purpose::STANDARD
                .decode(&file.bytes_base64)
                .unwrap(),
        )
        .unwrap();
        edit(&mut value);
        file.bytes_base64 =
            base64::engine::general_purpose::STANDARD.encode(serde_json::to_vec(&value).unwrap());
    }
}

/// Include directory names, identities, permissions, content, mtime and ctime;
/// intentionally exclude filesystem access times, which ordinary reads may update.
pub fn fingerprint(root: &Path) -> BTreeMap<String, String> {
    walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .map(|e| {
            let e = e.unwrap();
            let m = fs::symlink_metadata(e.path()).unwrap();
            let content = if m.is_file() {
                blake3::hash(&fs::read(e.path()).unwrap())
                    .to_hex()
                    .to_string()
            } else if m.file_type().is_symlink() {
                fs::read_link(e.path()).unwrap().display().to_string()
            } else {
                String::new()
            };
            (
                e.path().strip_prefix(root).unwrap().display().to_string(),
                format!(
                    "{}:{}:{}:{}:{}:{}:{}:{}",
                    m.ino(),
                    m.mode(),
                    m.len(),
                    m.mtime(),
                    m.mtime_nsec(),
                    m.ctime(),
                    m.ctime_nsec(),
                    content
                ),
            )
        })
        .collect()
}
