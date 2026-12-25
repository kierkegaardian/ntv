//! Retained readers must pin explicit bytes, not entire referenced old manifests.
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use uuid::Uuid;
pub fn serialize<S: Serializer>(id: &Uuid, s: S) -> Result<S::Ok, S::Error> {
    id.as_bytes().serialize(s)
}
pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Uuid, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Id {
        Bytes([u8; 16]),
        Legacy(Uuid),
    }
    Ok(match Id::deserialize(d)? {
        Id::Bytes(b) => Uuid::from_bytes(b),
        Id::Legacy(id) => id,
    })
}
