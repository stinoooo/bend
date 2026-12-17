use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_SAVE_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SandboxSave {
    format: String,
    version: u8,
    health: i32,
    stamina: i32,
    currency: i32,
    experience: i32,
    movement_speed: f32,
    resource_consumption: f32,
    inventory: Vec<String>,
    turn: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavePreview {
    save: SandboxSave,
    hash: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    path: String,
    modified_seconds: u64,
}

fn validate(save: &SandboxSave) -> Result<(), String> {
    if save.format != "bend-sandbox-save" || save.version != 1 {
        return Err("Unsupported save format".into());
    }
    if !(0..=100).contains(&save.health)
        || !(0..=100).contains(&save.stamina)
        || save.currency < 0
        || save.experience < 0
    {
        return Err("Save values are out of range".into());
    }
    if !save.movement_speed.is_finite()
        || !(0.1..=5.0).contains(&save.movement_speed)
        || !save.resource_consumption.is_finite()
        || !(0.1..=5.0).contains(&save.resource_consumption)
    {
        return Err("Movement speed or resource consumption is out of range".into());
    }
    if save.inventory.len() > 100 || save.inventory.iter().any(|item| item.len() > 50) {
        return Err("Inventory is too large".into());
    }
    Ok(())
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn resolve(path: &str) -> Result<PathBuf, String> {
    let path = fs::canonicalize(path).map_err(|_| "Save file not found".to_string())?;
    if !path.is_file()
        || path
            .extension()
            .is_none_or(|extension| !extension.eq_ignore_ascii_case("bendsave"))
    {
        return Err("Select a .bendsave file".into());
    }
    Ok(path)
}

fn read(path: &Path) -> Result<SavePreview, String> {
    if fs::metadata(path).map_err(|e| e.to_string())?.len() > MAX_SAVE_BYTES {
        return Err("Save file is too large".into());
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_SAVE_BYTES {
        return Err("Save file is too large".into());
    }
    let save: SandboxSave = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    validate(&save)?;
    Ok(SavePreview {
        save,
        hash: hash(&bytes),
    })
}

fn backup_path(path: &Path) -> Result<PathBuf, String> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let name = path
        .file_name()
        .ok_or("Invalid save filename")?
        .to_string_lossy();
    Ok(path.with_file_name(format!("{name}.{stamp}.bak")))
}

fn replace_with_backup(path: &Path, contents: &[u8]) -> Result<String, String> {
    let backup = backup_path(path)?;
    let mut backup_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&backup)
        .map_err(|e| e.to_string())?;
    let current = fs::read(path).map_err(|e| e.to_string())?;
    backup_file.write_all(&current).map_err(|e| e.to_string())?;
    backup_file.sync_all().map_err(|e| e.to_string())?;
    let temp = backup.with_extension("tmp");
    let mut temp_file = File::create_new(&temp).map_err(|e| e.to_string())?;
    temp_file.write_all(contents).map_err(|e| e.to_string())?;
    temp_file.sync_all().map_err(|e| e.to_string())?;
    drop(temp_file);
    fs::rename(&temp, path).map_err(|e| {
        format!(
            "Could not replace save. Backup kept at {}: {e}",
            backup.display()
        )
    })?;
    Ok(backup.to_string_lossy().to_string())
}

#[tauri::command]
pub fn preview_sandbox_save(path: String) -> Result<SavePreview, String> {
    read(&resolve(&path)?)
}

#[tauri::command]
pub fn list_sandbox_backups(path: String) -> Result<Vec<BackupInfo>, String> {
    let path = resolve(&path)?;
    let parent = path.parent().ok_or("Invalid save directory")?;
    let prefix = format!(
        "{}.",
        path.file_name()
            .ok_or("Invalid save filename")?
            .to_string_lossy()
    );
    let mut backups = Vec::new();
    for entry in fs::read_dir(parent).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with(&prefix) || !name.ends_with(".bak") {
            continue;
        }
        let candidate = entry.path();
        if !candidate.is_file() || read_backup(&candidate).is_err() {
            continue;
        }
        let modified_seconds = entry
            .metadata()
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs())
            .unwrap_or(0);
        backups.push(BackupInfo {
            path: candidate.to_string_lossy().to_string(),
            modified_seconds,
        });
    }
    backups.sort_by(|left, right| {
        right
            .modified_seconds
            .cmp(&left.modified_seconds)
            .then(right.path.cmp(&left.path))
    });
    backups.truncate(100);
    Ok(backups)
}

#[tauri::command]
pub fn write_sandbox_save(
    path: String,
    save: SandboxSave,
    expected_hash: String,
) -> Result<String, String> {
    validate(&save)?;
    let path = resolve(&path)?;
    if read(&path)?.hash != expected_hash {
        return Err("The save changed since it was opened. Reload it before editing".into());
    }
    let contents = serde_json::to_vec_pretty(&save).map_err(|e| e.to_string())?;
    replace_with_backup(&path, &contents)
}

#[tauri::command]
pub fn restore_sandbox_backup(
    path: String,
    backup_path: String,
    expected_hash: String,
) -> Result<String, String> {
    let path = resolve(&path)?;
    if read(&path)?.hash != expected_hash {
        return Err("The save changed since it was opened. Reload it before restoring".into());
    }
    let backup = fs::canonicalize(backup_path).map_err(|_| "Backup not found".to_string())?;
    let original_name = path
        .file_name()
        .ok_or("Invalid save filename")?
        .to_string_lossy();
    let backup_name = backup
        .file_name()
        .ok_or("Invalid backup filename")?
        .to_string_lossy();
    if backup.parent() != path.parent()
        || !backup_name.starts_with(&format!("{original_name}."))
        || !backup_name.ends_with(".bak")
    {
        return Err("Backup does not belong to this save".into());
    }
    let preview = read_backup(&backup)?;
    let contents = serde_json::to_vec_pretty(&preview.save).map_err(|e| e.to_string())?;
    replace_with_backup(&path, &contents)
}

fn read_backup(path: &Path) -> Result<SavePreview, String> {
    read(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_wrong_format_and_nonfinite_values() {
        let mut save = SandboxSave {
            format: "bend-sandbox-save".into(),
            version: 1,
            health: 100,
            stamina: 50,
            currency: 3,
            experience: 5,
            movement_speed: 1.0,
            resource_consumption: 1.0,
            inventory: vec![],
            turn: 1,
        };
        assert!(validate(&save).is_ok());
        save.movement_speed = f32::NAN;
        assert!(validate(&save).is_err());
        save.movement_speed = 1.0;
        save.version = 2;
        assert!(validate(&save).is_err());
    }

    #[test]
    fn write_and_restore_keep_recoverable_backups() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("bend-save-test-{stamp}.bendsave"));
        let original = SandboxSave {
            format: "bend-sandbox-save".into(),
            version: 1,
            health: 100,
            stamina: 50,
            currency: 3,
            experience: 5,
            movement_speed: 1.0,
            resource_consumption: 1.0,
            inventory: vec![],
            turn: 1,
        };
        fs::write(&path, serde_json::to_vec(&original).unwrap()).unwrap();
        let path_text = path.to_string_lossy().to_string();
        let preview = preview_sandbox_save(path_text.clone()).unwrap();
        let mut edited = original.clone();
        edited.health = 75;
        let backup = write_sandbox_save(path_text.clone(), edited, preview.hash).unwrap();
        assert!(list_sandbox_backups(path_text.clone())
            .unwrap()
            .iter()
            .any(|entry| entry.path == backup));
        assert_eq!(
            preview_sandbox_save(path_text.clone()).unwrap().save.health,
            75
        );
        assert_eq!(read_backup(Path::new(&backup)).unwrap().save.health, 100);
        let edited_hash = preview_sandbox_save(path_text.clone()).unwrap().hash;
        let second_backup =
            restore_sandbox_backup(path_text.clone(), backup.clone(), edited_hash).unwrap();
        assert_eq!(list_sandbox_backups(path_text.clone()).unwrap().len(), 2);
        assert_eq!(preview_sandbox_save(path_text).unwrap().save.health, 100);
        fs::remove_file(path).unwrap();
        fs::remove_file(backup).unwrap();
        fs::remove_file(second_backup).unwrap();
    }
}
