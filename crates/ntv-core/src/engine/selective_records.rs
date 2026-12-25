use super::selective_plan::{SelectedPlan, paths, selected};
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub(super) struct Pending {
    pub checksum: String,
    pub plan: SelectedPlan,
}

#[derive(Serialize, Deserialize)]
pub(super) struct SelectiveResult {
    pub result: Uuid,
    pub inverse: Uuid,
    pub paths: Vec<String>,
    pub checksum: String,
}

impl SelectiveResult {
    pub fn new(result: Uuid, inverse: Uuid, paths: Vec<String>) -> Result<Self> {
        let mut value = Self {
            result,
            inverse,
            paths,
            checksum: String::new(),
        };
        value.checksum = value.digest()?;
        Ok(value)
    }
    fn digest(&self) -> Result<String> {
        Ok(blake3::hash(&serde_json::to_vec(&(
            self.result,
            self.inverse,
            &self.paths,
        ))?)
        .to_hex()
        .to_string())
    }
    pub fn validate(&self, store: &Store, id: Uuid) -> Result<()> {
        let snapshot = store.snapshot(id)?;
        let op: Operation =
            store.read_json(format!("operations/{:020}.json", snapshot.sequence))?;
        if self.result != id
            || !matches!(
                snapshot.recovery_record,
                Some(crate::model::RecoveryRecordKind::SelectedResult)
            )
            || self.checksum != self.digest()?
            || paths(&self.paths)? != self.paths
            || snapshot.parent != Some(self.inverse)
            || op.resulting_state != Some(id)
            || op.base_state != Some(self.inverse)
            || !matches!(op.action.as_str(), "restore" | "undo")
        {
            return Err(Error::Integrity("invalid selective recovery record".into()));
        }
        let changed = changed_paths(
            &store.snapshot_manifest(self.inverse)?,
            &store.snapshot_manifest(id)?,
        );
        if changed != op.affected_paths || changed.iter().any(|p| !selected(p, &self.paths)) {
            return Err(Error::Integrity(
                "selective recovery selection mismatch".into(),
            ));
        }
        Ok(())
    }
}

impl Pending {
    pub fn new(plan: SelectedPlan) -> Result<Self> {
        Ok(Self {
            checksum: plan.token()?,
            plan,
        })
    }
    pub fn validate(&self, store: &Store, id: Uuid) -> Result<()> {
        let p = &self.plan;
        if self.checksum != p.token()?
            || !matches!(
                store.snapshot(id)?.recovery_record,
                Some(crate::model::RecoveryRecordKind::SelectedPreparation)
            )
            || paths(&p.paths)? != p.paths
            || store.snapshot(id)?.parent != Some(p.base)
            || store.snapshot_manifest(id)? != p.safety
            || store.snapshot_manifest(p.base)? != p.before
        {
            return Err(Error::Integrity(
                "invalid selective recovery preparation".into(),
            ));
        }
        for manifest in [&p.before, &p.safety, &p.saved, &p.expected, &p.desired] {
            crate::path::validate_manifest(manifest)?;
        }
        Ok(())
    }
}

impl Store {
    pub(crate) fn require_selective_record(&self, id: Uuid) -> Result<()> {
        let prefix = match self.snapshot(id)?.recovery_record {
            Some(crate::model::RecoveryRecordKind::SelectedPreparation) => "selected-plan",
            Some(crate::model::RecoveryRecordKind::SelectedResult) => "selected-result",
            None => return Ok(()),
        };
        if !self.has_path(format!("recovery/{prefix}-{id}.json"))? {
            return Err(Error::Integrity(
                "required selective recovery record is missing".into(),
            ));
        }
        Ok(())
    }

    pub(crate) fn verify_selective_records(&self) -> Result<()> {
        for path in self.json_files(&self.root.join("recovery"))? {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or(Error::Unavailable)?;
            for prefix in ["selected-plan-", "selected-result-"] {
                if let Some(id) = name
                    .strip_prefix(prefix)
                    .and_then(|s| s.strip_suffix(".json"))
                {
                    let id = Uuid::parse_str(id)
                        .map_err(|_| Error::Integrity("invalid recovery identity".into()))?;
                    if prefix == "selected-plan-" {
                        self.read_json::<Pending>(&path)?.validate(self, id)?;
                    } else {
                        self.read_json::<SelectiveResult>(&path)?
                            .validate(self, id)?;
                    }
                }
            }
        }
        Ok(())
    }
}
