use crate::{args::Inputs, preflight};
use ntv_core::{Error, Result, setup_paths::SafeDir};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Serialize, Deserialize)]
pub struct Receipt {
    pub schema_version: u32,
    pub initialize: bool,
    pub request_id: Uuid,
    pub inputs: Inputs,
    pub phase: String,
    pub installation: Option<Value>,
    pub binding: Option<Value>,
}

pub fn identity(inputs: &Inputs) -> Result<Uuid> {
    let digest = blake3::hash(&serde_json::to_vec(inputs)?);
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest.as_bytes()[..16]);
    Ok(Uuid::from_bytes(bytes))
}

pub fn load(dir: &SafeDir, inputs: Inputs, id: Uuid) -> Result<Receipt> {
    let path = format!("{id}.json");
    match dir.read(&path) {
        Ok(bytes) => {
            let record: Receipt = serde_json::from_slice(&bytes)?;
            if record.schema_version != 1 || record.request_id != id || record.inputs != inputs {
                return Err(Error::RequestMismatch);
            }
            if let (Some(root), Some(binding)) = (&inputs.project, &record.binding)
                && &preflight::binding(root)? != binding
            {
                return Err(Error::InvalidLocator);
            }
            Ok(record)
        }
        Err(Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            for entry in std::fs::read_dir(dir.anchored())? {
                let name = entry?.file_name();
                if name.to_str().is_some_and(|n| n.ends_with(".json")) {
                    let record: Receipt = serde_json::from_slice(
                        &dir.read(name.to_str().ok_or(Error::InvalidLocator)?)?,
                    )?;
                    if record.phase != "complete"
                        && inputs.project.is_some()
                        && record.inputs.project == inputs.project
                    {
                        return Err(Error::RecoveryPending);
                    }
                }
            }
            let binding = inputs
                .project
                .as_ref()
                .filter(|p| p.join(".ntv").exists())
                .map(|p| preflight::binding(p))
                .transpose()?;
            let record = Receipt {
                schema_version: 1,
                initialize: inputs.project.is_some() && binding.is_none(),
                request_id: id,
                inputs,
                phase: "preflight".into(),
                installation: None,
                binding,
            };
            save(dir, &record)?;
            Ok(record)
        }
        Err(e) => Err(e),
    }
}

pub fn save(dir: &SafeDir, record: &Receipt) -> Result<()> {
    dir.revalidate()?;
    let name = format!("{}.json", record.request_id);
    let temp = format!(".request-{}", Uuid::new_v4());
    dir.write_new(&temp, &serde_json::to_vec_pretty(record)?, false)?;
    dir.publish(&temp, &name, true)
}
