// SPDX-License-Identifier: GPL-3.0-or-later
//! Model files in the Downloaded library, kept in browser storage under one
//! reserved document key so they are there on the next visit.

use ferroschem_engine::base64;
use ferroschem_ui_egui::SavedModelImport;
use serde::{Deserialize, Serialize};

/// The reserved document id the kept models are stored under.
pub(crate) const MODELS_DOC_ID: &str = "__downloaded_models__";

const SCHEMA_VERSION: u32 = 1;
/// More kept files than this is a damaged record, not a library.
const MAX_KEPT: usize = 200;

#[derive(Debug, Serialize, Deserialize)]
struct Record {
    schema_version: u32,
    models: Vec<Kept>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Kept {
    library: String,
    file_name: String,
    bytes_base64: String,
    options: String,
}

/// The record for `models`.
pub(crate) fn encode(models: &[SavedModelImport]) -> Option<String> {
    let record = Record {
        schema_version: SCHEMA_VERSION,
        models: models
            .iter()
            .map(|m| Kept {
                library: m.library.clone(),
                file_name: m.file_name.clone(),
                bytes_base64: base64::encode(&m.bytes),
                options: m.options.clone(),
            })
            .collect(),
    };
    serde_json::to_string(&record).ok()
}

/// The models in a record, skipping any that are damaged.
pub(crate) fn decode(raw: &str) -> Result<Vec<SavedModelImport>, String> {
    let record: Record = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    if record.schema_version != SCHEMA_VERSION {
        return Err(format!("unknown version {}", record.schema_version));
    }
    Ok(record
        .models
        .into_iter()
        .take(MAX_KEPT)
        .filter_map(|k| {
            Some(SavedModelImport {
                bytes: base64::decode(&k.bytes_base64).ok()?,
                library: k.library,
                file_name: k.file_name,
                options: k.options,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_survive_the_round_trip() -> Result<(), String> {
        let model = SavedModelImport {
            library: "amp".into(),
            file_name: "amp.zip".into(),
            bytes: vec![0x50, 0x4b, 3, 4, 0, 255],
            options: r#"{"library":"amp"}"#.into(),
        };
        let raw = encode(std::slice::from_ref(&model)).ok_or("encode")?;
        assert_eq!(decode(&raw)?, vec![model]);
        assert!(decode("{\"schema_version\":9,\"models\":[]}").is_err());
        Ok(())
    }
}
