use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MutableUpdate {
    pub relative_path: String,
    pub bytes_base64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalPayload {
    pub format: u32,
    pub base_transaction_version: u64,
    pub resulting_state: State,
    pub required_files: Vec<String>,
    pub updates: Vec<MutableUpdate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub materialization: Option<Materialization>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locator_updates: Vec<LocatorUpdate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publication: Option<Publication>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Journal {
    pub checksum: String,
    pub payload: JournalPayload,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundleFile {
    pub path: String,
    pub mode: u32,
    pub bytes_base64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundlePayload {
    pub format: u32,
    pub project_id: Uuid,
    pub files: Vec<BundleFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NativeBundle {
    pub checksum: String,
    pub payload: BundlePayload,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Materialization {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub namespace_protocol: Option<u32>,
    pub id: Uuid,
    pub root: PathBuf,
    pub expected: Manifest,
    pub desired: Manifest,
    pub ignores: Vec<String>,
    pub locator: Locator,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocatorUpdate {
    pub root: PathBuf,
    pub expected: Option<Locator>,
    pub desired: Locator,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Publication {
    pub staging: PathBuf,
    pub destination: PathBuf,
    pub digest: String,
}
