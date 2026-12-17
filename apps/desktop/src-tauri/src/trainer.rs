//! Validated local trainer manifests. Import never executes a trainer or script.
use crate::{lock, Store};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, fs};
use tauri::State;

const MAX_MANIFEST_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrainerManifest {
    schema_version: u8,
    game_id: String,
    name: String,
    author: String,
    version: String,
    supported_executable: String,
    adjustments: Vec<Adjustment>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Adjustment {
    id: String,
    name: String,
    description: String,
    value_type: ValueType,
    expected: i32,
    replacement: i32,
    minimum: i32,
    maximum: i32,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum ValueType {
    I32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrainerEntry {
    id: i64,
    manifest: TrainerManifest,
    sha256: String,
    imported_at: i64,
    trust: &'static str,
}

fn bounded(text: &str, max: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= max && !text.chars().any(char::is_control)
}

fn validate(manifest: &TrainerManifest) -> Result<(), String> {
    if manifest.schema_version != 1 {
        return Err("Unsupported trainer schema version".into());
    }
    if !bounded(&manifest.game_id, 100)
        || !bounded(&manifest.name, 100)
        || !bounded(&manifest.author, 100)
        || !bounded(&manifest.version, 30)
        || !bounded(&manifest.supported_executable, 150)
        || manifest.supported_executable.contains(['/', '\\', ':'])
        || !manifest
            .supported_executable
            .to_ascii_lowercase()
            .ends_with(".exe")
    {
        return Err("Invalid trainer identity or executable".into());
    }
    if manifest.adjustments.is_empty() || manifest.adjustments.len() > 64 {
        return Err("A trainer needs 1–64 adjustments".into());
    }
    let mut ids = HashSet::new();
    for item in &manifest.adjustments {
        if !bounded(&item.id, 50)
            || !item.id.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || byte == b'_'
            })
            || !ids.insert(&item.id)
            || !bounded(&item.name, 80)
            || item.description.chars().count() > 500
            || item.description.chars().any(char::is_control)
            || item.minimum > item.maximum
            || !(item.minimum..=item.maximum).contains(&item.expected)
            || !(item.minimum..=item.maximum).contains(&item.replacement)
        {
            return Err("Invalid or duplicate trainer adjustment".into());
        }
    }
    Ok(())
}

fn read_manifest(path: &str) -> Result<(TrainerManifest, String), String> {
    let path = fs::canonicalize(path).map_err(|_| "Trainer file not found")?;
    if !path.is_file()
        || path
            .extension()
            .is_none_or(|ext| !ext.eq_ignore_ascii_case("bendtrainer"))
    {
        return Err("Select a .bendtrainer file".into());
    }
    if fs::metadata(&path).map_err(|e| e.to_string())?.len() > MAX_MANIFEST_BYTES {
        return Err("Trainer file is too large".into());
    }
    let bytes = fs::read(&path).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return Err("Trainer file is too large".into());
    }
    let manifest: TrainerManifest = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    validate(&manifest)?;
    let digest = Sha256::digest(&bytes);
    let sha256 = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok((manifest, sha256))
}

#[tauri::command]
pub fn import_trainer(store: State<'_, Store>, path: String) -> Result<i64, String> {
    let (manifest, sha256) = read_manifest(&path)?;
    let db = lock(&store)?;
    insert_manifest(&db, &manifest, &sha256)
}

fn insert_manifest(
    db: &Connection,
    manifest: &TrainerManifest,
    sha256: &str,
) -> Result<i64, String> {
    let json = serde_json::to_string(manifest).map_err(|e| e.to_string())?;
    db.execute("INSERT INTO trainer_manifests(name, game_id, manifest_json, sha256) VALUES (?1, ?2, ?3, ?4)",
        params![manifest.name, manifest.game_id, json, sha256])
        .map_err(|e| if e.to_string().contains("UNIQUE") { "That trainer file is already imported".into() } else { e.to_string() })?;
    Ok(db.last_insert_rowid())
}

#[tauri::command]
pub fn install_example_trainer(store: State<'_, Store>) -> Result<i64, String> {
    let bytes = include_bytes!("../../../../trainers/examples/sandbox-probe.bendtrainer");
    let manifest: TrainerManifest = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    validate(&manifest)?;
    let digest = Sha256::digest(bytes);
    let sha256: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    let db = lock(&store)?;
    insert_manifest(&db, &manifest, &sha256)
}

#[tauri::command]
pub fn list_trainers(store: State<'_, Store>) -> Result<Vec<TrainerEntry>, String> {
    let db = lock(&store)?;
    let mut statement = db.prepare("SELECT id, manifest_json, sha256, imported_at FROM trainer_manifests ORDER BY imported_at DESC, id DESC").map_err(|e| e.to_string())?;
    let rows = statement
        .query_map([], |row| {
            let json: String = row.get(1)?;
            let manifest = serde_json::from_str(&json).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    1,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?;
            Ok(TrainerEntry {
                id: row.get(0)?,
                manifest,
                sha256: row.get(2)?,
                imported_at: row.get(3)?,
                trust: "unverified_import",
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn remove_trainer(store: State<'_, Store>, id: i64) -> Result<(), String> {
    let db = lock(&store)?;
    if db
        .execute("DELETE FROM trainer_manifests WHERE id = ?1", [id])
        .map_err(|e| e.to_string())?
        == 0
    {
        return Err("Trainer not found".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> TrainerManifest {
        serde_json::from_str(include_str!(
            "../../../../trainers/examples/sandbox-probe.bendtrainer"
        ))
        .unwrap()
    }

    #[test]
    fn validates_example_and_rejects_duplicate_adjustments() {
        let mut trainer = example();
        validate(&trainer).unwrap();
        trainer.adjustments.push(trainer.adjustments[0].clone());
        assert!(validate(&trainer).is_err());
    }

    #[test]
    fn imported_manifest_is_not_executable_code() {
        let mut trainer = example();
        let mut value = serde_json::to_value(&trainer).unwrap();
        value["script"] = serde_json::json!("os.execute('anything')");
        assert!(serde_json::from_value::<TrainerManifest>(value).is_err());
        trainer.schema_version = 2;
        assert!(validate(&trainer).is_err());
    }

    #[test]
    fn reads_bounded_manifest_file() {
        let path =
            std::env::temp_dir().join(format!("bend-trainer-{}.bendtrainer", std::process::id()));
        fs::write(&path, serde_json::to_vec(&example()).unwrap()).unwrap();
        let result = read_manifest(path.to_str().unwrap()).unwrap();
        assert_eq!(result.0.game_id, "bend-sandbox-game");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn stores_validated_manifest_once() {
        let db = Connection::open_in_memory().unwrap();
        crate::database(&db).unwrap();
        let trainer = example();
        let id = insert_manifest(&db, &trainer, "example-hash").unwrap();
        assert!(id > 0);
        assert!(insert_manifest(&db, &trainer, "example-hash").is_err());
        let count: i64 = db
            .query_row("SELECT count(*) FROM trainer_manifests", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 1);
    }
}
