//! Validated local trainer manifests. Import never executes a trainer or script.
use crate::{lab, lock, steam, Store};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::Write,
    path::PathBuf,
};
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    supported_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    supported_steam_app_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    supported_steam_build_id: Option<String>,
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
    trust: String,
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
    if manifest
        .supported_sha256
        .as_ref()
        .is_some_and(|hash| hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
    {
        return Err("Invalid executable SHA-256 fingerprint".into());
    }
    if manifest.supported_steam_app_id.is_some() != manifest.supported_steam_build_id.is_some()
        || manifest.supported_steam_app_id == Some(0)
        || manifest
            .supported_steam_build_id
            .as_ref()
            .is_some_and(|build| {
                build.is_empty()
                    || build.len() > 20
                    || !build.bytes().all(|byte| byte.is_ascii_digit())
            })
    {
        return Err("Invalid Steam build identity".into());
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
    insert_manifest(&db, &manifest, &sha256, "unverified_import")
}

#[tauri::command]
pub fn create_personal_trainer(
    store: State<'_, Store>,
    manifest: TrainerManifest,
) -> Result<i64, String> {
    validate(&manifest)?;
    let bytes = serde_json::to_vec(&manifest).map_err(|error| error.to_string())?;
    let sha256: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let db = lock(&store)?;
    insert_manifest(&db, &manifest, &sha256, "personal")
}

fn insert_manifest(
    db: &Connection,
    manifest: &TrainerManifest,
    sha256: &str,
    origin: &str,
) -> Result<i64, String> {
    let json = serde_json::to_string(manifest).map_err(|e| e.to_string())?;
    db.execute("INSERT INTO trainer_manifests(name, game_id, manifest_json, sha256, origin) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![manifest.name, manifest.game_id, json, sha256, origin])
        .map_err(|e| if e.to_string().contains("UNIQUE") { "That trainer definition is already stored".into() } else { e.to_string() })?;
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
    insert_manifest(&db, &manifest, &sha256, "unverified_import")
}

#[tauri::command]
pub fn list_trainers(store: State<'_, Store>) -> Result<Vec<TrainerEntry>, String> {
    let db = lock(&store)?;
    let mut statement = db.prepare("SELECT id, manifest_json, sha256, imported_at, origin FROM trainer_manifests ORDER BY imported_at DESC, id DESC").map_err(|e| e.to_string())?;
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
                trust: row.get(4)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn export_trainer(
    store: State<'_, Store>,
    id: i64,
    destination: String,
) -> Result<String, String> {
    let db = lock(&store)?;
    export_trainer_to_path(&db, id, destination)
}

fn sandbox_adjustment(db: &Connection, id: i64, adjustment_id: &str) -> Result<(i32, i32), String> {
    let json: String = db
        .query_row(
            "SELECT manifest_json FROM trainer_manifests WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .map_err(|_| "Trainer not found".to_string())?;
    let manifest: TrainerManifest =
        serde_json::from_str(&json).map_err(|error| error.to_string())?;
    validate(&manifest)?;
    if manifest.game_id != "bend-sandbox-game"
        || !manifest
            .supported_executable
            .eq_ignore_ascii_case("bend-sandbox-game.exe")
    {
        return Err("This definition is not for Bend Sandbox Game".into());
    }
    let adjustment = manifest
        .adjustments
        .iter()
        .find(|item| item.id == adjustment_id)
        .ok_or("Adjustment not found in trainer")?;
    Ok((adjustment.expected, adjustment.replacement))
}

#[tauri::command]
pub fn apply_sandbox_trainer_adjustment(
    store: State<'_, Store>,
    state: State<'_, lab::AdjustmentState>,
    id: i64,
    adjustment_id: String,
    pid: u32,
    start_time: u64,
    address: String,
) -> Result<lab::AppliedAdjustment, String> {
    let db = lock(&store)?;
    apply_sandbox_trainer_adjustment_inner(
        &db,
        &state,
        id,
        &adjustment_id,
        pid,
        start_time,
        address,
    )
}

fn apply_sandbox_trainer_adjustment_inner(
    db: &Connection,
    state: &lab::AdjustmentState,
    id: i64,
    adjustment_id: &str,
    pid: u32,
    start_time: u64,
    address: String,
) -> Result<lab::AppliedAdjustment, String> {
    let (expected, replacement) = sandbox_adjustment(db, id, adjustment_id)?;
    lab::apply_sandbox_value_inner(state, pid, start_time, address, expected, replacement)
}

fn library_adjustment(
    db: &Connection,
    trainer_id: i64,
    adjustment_id: &str,
    executable_path: &str,
    sha256: &str,
    steam_identity: Option<(u32, &str)>,
) -> Result<(i32, i32), String> {
    let json: String = db
        .query_row(
            "SELECT manifest_json FROM trainer_manifests WHERE id = ?1",
            [trainer_id],
            |row| row.get(0),
        )
        .map_err(|_| "Trainer not found".to_string())?;
    let manifest: TrainerManifest =
        serde_json::from_str(&json).map_err(|error| error.to_string())?;
    validate(&manifest)?;
    let executable = PathBuf::from(executable_path);
    if !executable.file_name().is_some_and(|name| {
        name.to_string_lossy()
            .eq_ignore_ascii_case(&manifest.supported_executable)
    }) || !manifest
        .supported_sha256
        .as_ref()
        .is_some_and(|expected| expected.eq_ignore_ascii_case(sha256))
    {
        return Err("Trainer executable or build fingerprint does not match".into());
    }
    match steam_identity {
        Some((app_id, build_id))
            if manifest.supported_steam_app_id == Some(app_id)
                && manifest.supported_steam_build_id.as_deref() == Some(build_id) => {}
        None if manifest.supported_steam_app_id.is_none()
            && manifest.supported_steam_build_id.is_none() => {}
        _ => return Err("Trainer Steam app or build ID does not match".into()),
    }
    let adjustment = manifest
        .adjustments
        .iter()
        .find(|item| item.id == adjustment_id)
        .ok_or("Adjustment not found in trainer")?;
    Ok((adjustment.expected, adjustment.replacement))
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn apply_library_trainer_adjustment(
    store: State<'_, Store>,
    state: State<'_, lab::LibraryAdjustmentState>,
    id: i64,
    adjustment_id: String,
    game_id: i64,
    pid: u32,
    start_time: u64,
    address: String,
    acknowledged: bool,
) -> Result<lab::AppliedLibraryAdjustment, String> {
    if !acknowledged {
        return Err("Confirm this is an eligible single-player session".into());
    }
    let path: String = {
        let db = lock(&store)?;
        db.query_row(
            "SELECT executable_path FROM games WHERE id = ?1",
            [game_id],
            |row| row.get(0),
        )
        .map_err(|_| "Game not found in your library")?
    };
    let path_for_hash = path.clone();
    let hash = tauri::async_runtime::spawn_blocking(move || {
        steam::fingerprint(&path_for_hash, game_id).map(|build| build.sha256)
    })
    .await
    .map_err(|error| error.to_string())??;
    let db = lock(&store)?;
    let current_path: String = db
        .query_row(
            "SELECT executable_path FROM games WHERE id = ?1",
            [game_id],
            |row| row.get(0),
        )
        .map_err(|_| "Game not found in your library")?;
    if current_path != path {
        return Err("The registered executable changed during verification".into());
    }
    let steam_identity = steam::targeted_identity(&path)?;
    let (expected, replacement) = library_adjustment(
        &db,
        id,
        &adjustment_id,
        &path,
        &hash,
        steam_identity
            .as_ref()
            .map(|(app_id, build_id)| (*app_id, build_id.as_str())),
    )?;
    lab::apply_library_value_inner(
        &db,
        &state,
        game_id,
        pid,
        start_time,
        address,
        expected,
        replacement,
        acknowledged,
    )
}

fn export_trainer_to_path(db: &Connection, id: i64, destination: String) -> Result<String, String> {
    let json: String = db
        .query_row(
            "SELECT manifest_json FROM trainer_manifests WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .map_err(|_| "Trainer not found".to_string())?;
    let manifest: TrainerManifest =
        serde_json::from_str(&json).map_err(|error| error.to_string())?;
    validate(&manifest)?;
    let destination = PathBuf::from(destination);
    if destination
        .extension()
        .is_none_or(|ext| !ext.eq_ignore_ascii_case("bendtrainer"))
    {
        return Err("Export to a .bendtrainer file".into());
    }
    let parent = fs::canonicalize(destination.parent().ok_or("Choose an export directory")?)
        .map_err(|_| "Export directory not found")?;
    if !parent.is_dir() {
        return Err("Export directory not found".into());
    }
    let destination = parent.join(destination.file_name().ok_or("Choose an export filename")?);
    let bytes = serde_json::to_vec_pretty(&manifest).map_err(|error| error.to_string())?;
    let mut file = File::create_new(&destination).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            "An export already exists at that path. Choose a new filename".to_string()
        } else {
            format!("Could not create export: {error}")
        }
    })?;
    if let Err(error) = file.write_all(&bytes).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&destination);
        return Err(format!("Could not complete export: {error}"));
    }
    Ok(destination.to_string_lossy().to_string())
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
        trainer.supported_sha256 = Some("not-a-hash".into());
        assert!(validate(&trainer).is_err());
        trainer.supported_sha256 = None;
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
        let id = insert_manifest(&db, &trainer, "example-hash", "personal").unwrap();
        assert!(id > 0);
        assert!(insert_manifest(&db, &trainer, "example-hash", "personal").is_err());
        let count: i64 = db
            .query_row("SELECT count(*) FROM trainer_manifests", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 1);
        let origin: String = db
            .query_row(
                "SELECT origin FROM trainer_manifests WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(origin, "personal");
        let path = std::env::temp_dir().join(format!(
            "bend-trainer-export-{}-{id}.bendtrainer",
            std::process::id()
        ));
        let path_text = path.to_string_lossy().to_string();
        export_trainer_to_path(&db, id, path_text.clone()).unwrap();
        assert_eq!(read_manifest(&path_text).unwrap().0.name, trainer.name);
        assert!(export_trainer_to_path(&db, id, path_text).is_err());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn only_sandbox_definitions_can_resolve_manual_adjustments() {
        let db = Connection::open_in_memory().unwrap();
        crate::database(&db).unwrap();
        let trainer = example();
        let id = insert_manifest(&db, &trainer, "sandbox-test", "personal").unwrap();
        assert_eq!(
            sandbox_adjustment(&db, id, "lab-probe").unwrap(),
            (439041101, 439041102)
        );
        assert!(sandbox_adjustment(&db, id, "missing").is_err());
        let mut other = trainer;
        other.game_id = "other-game".into();
        let other_id = insert_manifest(&db, &other, "other-test", "personal").unwrap();
        assert!(sandbox_adjustment(&db, other_id, "lab-probe").is_err());
    }

    #[test]
    fn library_definitions_require_exact_executable_hash() {
        let db = Connection::open_in_memory().unwrap();
        crate::database(&db).unwrap();
        let mut trainer = example();
        trainer.game_id = "personal-game".into();
        trainer.supported_executable = "example.exe".into();
        let hash = "a".repeat(64);
        trainer.supported_sha256 = Some(hash.clone());
        let id = insert_manifest(&db, &trainer, "library-test", "personal").unwrap();
        assert_eq!(
            library_adjustment(&db, id, "lab-probe", "C:\\Games\\example.exe", &hash, None)
                .unwrap(),
            (439041101, 439041102)
        );
        assert!(
            library_adjustment(&db, id, "lab-probe", "C:\\Games\\other.exe", &hash, None).is_err()
        );
        assert!(library_adjustment(
            &db,
            id,
            "lab-probe",
            "C:\\Games\\example.exe",
            &"b".repeat(64),
            None
        )
        .is_err());
        trainer.supported_sha256 = None;
        let unbound = insert_manifest(&db, &trainer, "unbound-test", "personal").unwrap();
        assert!(library_adjustment(
            &db,
            unbound,
            "lab-probe",
            "C:\\Games\\example.exe",
            &hash,
            None
        )
        .is_err());
        let mut steam_trainer = trainer;
        steam_trainer.supported_sha256 = Some(hash.clone());
        steam_trainer.supported_steam_app_id = Some(1857090);
        steam_trainer.supported_steam_build_id = Some("26268245".into());
        let steam_id = insert_manifest(&db, &steam_trainer, "steam-test", "personal").unwrap();
        assert!(library_adjustment(
            &db,
            steam_id,
            "lab-probe",
            "C:\\Games\\example.exe",
            &hash,
            Some((1857090, "26268245"))
        )
        .is_ok());
        assert!(library_adjustment(
            &db,
            steam_id,
            "lab-probe",
            "C:\\Games\\example.exe",
            &hash,
            Some((1857090, "newer-build"))
        )
        .is_err());
        assert!(library_adjustment(
            &db,
            steam_id,
            "lab-probe",
            "C:\\Games\\example.exe",
            &hash,
            None
        )
        .is_err());
    }

    #[test]
    fn applies_and_restores_definition_in_live_sandbox_when_configured() {
        let Ok(pid) = std::env::var("BEND_SANDBOX_TEST_PID") else {
            return;
        };
        let pid: u32 = pid.parse().unwrap();
        let process = lab::list_sandbox_processes()
            .unwrap()
            .into_iter()
            .find(|candidate| candidate.pid == pid)
            .expect("sandbox process must be running");
        let db = Connection::open_in_memory().unwrap();
        crate::database(&db).unwrap();
        let id = insert_manifest(&db, &example(), "live-sandbox-test", "personal").unwrap();
        let addresses = lab::scan(
            pid,
            process.start_time,
            439041101,
            &std::sync::atomic::AtomicBool::new(false),
        )
        .unwrap()
        .addresses;
        let state = lab::AdjustmentState::default();
        let applied = addresses.iter().find_map(|address| {
            apply_sandbox_trainer_adjustment_inner(
                &db,
                &state,
                id,
                "lab-probe",
                pid,
                process.start_time,
                address.clone(),
            )
            .ok()
        });
        assert!(
            applied.is_some(),
            "expected a writable sandbox probe address"
        );
        lab::restore_sandbox_value_inner(&state).unwrap();
    }
}
