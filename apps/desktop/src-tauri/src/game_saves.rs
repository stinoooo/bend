use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use sysinfo::System;
use tauri::{AppHandle, Manager};

const MAX_SAVE_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Clone, Copy)]
enum GameSaveKind {
    BloodOfRome,
    Defilade,
    Norland,
}

impl GameSaveKind {
    fn parse(value: &str) -> Result<Self, String> {
        match value {
            "blood-of-rome" => Ok(Self::BloodOfRome),
            "defilade" => Ok(Self::Defilade),
            "norland" => Ok(Self::Norland),
            _ => Err("Save vault is available for Blood of Rome, Defilade, and Norland".into()),
        }
    }

    fn key(self) -> &'static str {
        match self {
            Self::BloodOfRome => "blood-of-rome",
            Self::Defilade => "defilade",
            Self::Norland => "norland",
        }
    }

    fn directory(self) -> Result<PathBuf, String> {
        let (root, relative) = match self {
            Self::BloodOfRome => ("LOCALAPPDATA", Path::new("BloodofRome/Saved/SaveGames")),
            Self::Defilade => (
                "APPDATA",
                Path::new("Godot/app_userdata/Defilade/campaigns"),
            ),
            Self::Norland => ("LOCALAPPDATA", Path::new("Strategy/saves")),
        };
        let root = std::env::var_os(root).ok_or("AppData was not found")?;
        let path = PathBuf::from(root).join(relative);
        fs::canonicalize(path).map_err(|_| "No local saves were found for this game".into())
    }

    fn extension(self) -> &'static str {
        match self {
            Self::BloodOfRome => "sav",
            Self::Defilade => "json",
            Self::Norland => "norland",
        }
    }

    fn process_name(self) -> &'static str {
        match self {
            Self::BloodOfRome => "BloodOfRome-Win64-Shipping.exe",
            Self::Defilade => "Defilade.exe",
            Self::Norland => "Norland.exe",
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameSaveInfo {
    name: String,
    size_bytes: u64,
    modified_seconds: u64,
    sha256: String,
    format: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameSnapshotInfo {
    name: String,
    size_bytes: u64,
    modified_seconds: u64,
    sha256: String,
}

fn safe_name<'a>(name: &'a str, extension: &str) -> Result<&'a str, String> {
    if name.is_empty()
        || name.len() > 200
        || name == "."
        || name == ".."
        || name
            .chars()
            .any(|c| c == '/' || c == '\\' || c == ':' || c.is_control())
        || Path::new(name)
            .extension()
            .is_none_or(|value| !value.eq_ignore_ascii_case(extension))
    {
        return Err("Invalid save filename".into());
    }
    Ok(name)
}

fn source(kind: GameSaveKind, name: &str) -> Result<PathBuf, String> {
    let name = safe_name(name, kind.extension())?;
    if !allowed_source_name(kind, name) {
        return Err("Only observed Defilade campaign saves are supported".into());
    }
    let root = kind.directory()?;
    let path = fs::canonicalize(root.join(name)).map_err(|_| "Save was not found".to_string())?;
    if path.parent() != Some(root.as_path()) || !path.is_file() {
        return Err("Save is outside the expected game directory".into());
    }
    Ok(path)
}

fn allowed_source_name(kind: GameSaveKind, name: &str) -> bool {
    !matches!(kind, GameSaveKind::Defilade) || matches!(name, "front.json" | "defend.json")
}

fn modified_seconds(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |duration| duration.as_secs())
}

fn read_bounded(path: &Path, kind: GameSaveKind) -> Result<Vec<u8>, String> {
    let limit = if matches!(kind, GameSaveKind::Defilade) {
        8 * 1024 * 1024
    } else {
        MAX_SAVE_BYTES
    };
    let file = File::open(path).map_err(|error| error.to_string())?;
    let size = file.metadata().map_err(|error| error.to_string())?.len();
    if size == 0 || size > limit {
        return Err("Save is empty or exceeds the supported size limit".into());
    }
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > limit {
        return Err("Save exceeds the supported size limit".into());
    }
    if matches!(kind, GameSaveKind::BloodOfRome) && !bytes.starts_with(b"GVAS") {
        return Err("This is not a recognized Blood of Rome GVAS save".into());
    }
    if matches!(kind, GameSaveKind::Norland) {
        let version = bytes
            .iter()
            .take(32)
            .position(|byte| *byte == 0)
            .and_then(|end| std::str::from_utf8(&bytes[..end]).ok());
        if !version.is_some_and(|version| {
            version.len() >= 3
                && version.contains('.')
                && version
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || byte == b'.')
        }) {
            return Err("This is not a recognized Norland save".into());
        }
    }
    if matches!(kind, GameSaveKind::Defilade) {
        let document: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|_| "This is not a recognized Defilade campaign save")?;
        if document.get("version").and_then(serde_json::Value::as_u64) != Some(2)
            || !document
                .get("war")
                .is_some_and(serde_json::Value::is_object)
            || !document
                .get("settings")
                .is_some_and(serde_json::Value::is_object)
            || !document
                .get("battle")
                .is_some_and(serde_json::Value::is_number)
        {
            return Err("This is not an observed version 2 Defilade campaign save".into());
        }
    }
    Ok(bytes)
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn snapshot_directory(app: &AppHandle, kind: GameSaveKind, name: &str) -> Result<PathBuf, String> {
    let base = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?;
    Ok(base.join("save-vault").join(kind.key()).join(name))
}

fn ensure_closed(kind: GameSaveKind) -> Result<(), String> {
    let system = System::new_all().map_err(|error| error.to_string())?;
    if system.processes().values().any(|process| {
        process
            .exe()
            .and_then(|path| path.file_name())
            .is_some_and(|name| name.eq_ignore_ascii_case(kind.process_name()))
    }) {
        return Err("Close the game before restoring its save".into());
    }
    Ok(())
}

fn make_snapshot(directory: &Path, bytes: &[u8], label: &str) -> Result<String, String> {
    let label = label.trim();
    if label.is_empty()
        || label.len() > 40
        || !label
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == ' ' || c == '-' || c == '_')
    {
        return Err("Snapshot label must use 1–40 letters, numbers, spaces or hyphens".into());
    }
    fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_nanos();
    let name = format!("{stamp}-{}.snapshot", label.replace(' ', "-"));
    let path = directory.join(&name);
    let mut file = File::create_new(path).map_err(|error| error.to_string())?;
    file.write_all(bytes).map_err(|error| error.to_string())?;
    file.sync_all().map_err(|error| error.to_string())?;
    Ok(name)
}

#[tauri::command]
pub fn list_game_saves(game: String) -> Result<Vec<GameSaveInfo>, String> {
    let kind = GameSaveKind::parse(&game)?;
    let root = kind.directory()?;
    let mut saves = Vec::new();
    for entry in fs::read_dir(root)
        .map_err(|error| error.to_string())?
        .take(1000)
    {
        let entry = entry.map_err(|error| error.to_string())?;
        let name = entry.file_name().to_string_lossy().to_string();
        if safe_name(&name, kind.extension()).is_err() {
            continue;
        }
        let Ok(path) = source(kind, &name) else {
            continue;
        };
        let Ok(bytes) = read_bounded(&path, kind) else {
            continue;
        };
        saves.push(GameSaveInfo {
            name,
            size_bytes: bytes.len() as u64,
            modified_seconds: modified_seconds(&path),
            sha256: digest(&bytes),
            format: match kind {
                GameSaveKind::BloodOfRome => "Unreal GVAS (binary)",
                GameSaveKind::Defilade => "Defilade campaign v2 (JSON)",
                GameSaveKind::Norland => "Norland (binary)",
            },
        });
    }
    saves.sort_by(|a, b| {
        b.modified_seconds
            .cmp(&a.modified_seconds)
            .then(a.name.cmp(&b.name))
    });
    Ok(saves)
}

#[tauri::command]
pub fn list_game_snapshots(
    app: AppHandle,
    game: String,
    save_name: String,
) -> Result<Vec<GameSnapshotInfo>, String> {
    let kind = GameSaveKind::parse(&game)?;
    source(kind, &save_name)?;
    let directory = snapshot_directory(&app, kind, &save_name)?;
    if !directory.exists() {
        return Ok(Vec::new());
    }
    let mut snapshots = Vec::new();
    for entry in fs::read_dir(directory)
        .map_err(|error| error.to_string())?
        .take(1000)
    {
        let entry = entry.map_err(|error| error.to_string())?;
        let name = entry.file_name().to_string_lossy().to_string();
        if safe_name(&name, "snapshot").is_err() || !entry.path().is_file() {
            continue;
        }
        let Ok(bytes) = read_bounded(&entry.path(), kind) else {
            continue;
        };
        snapshots.push(GameSnapshotInfo {
            name,
            size_bytes: bytes.len() as u64,
            modified_seconds: modified_seconds(&entry.path()),
            sha256: digest(&bytes),
        });
    }
    snapshots.sort_by(|a, b| {
        b.modified_seconds
            .cmp(&a.modified_seconds)
            .then(b.name.cmp(&a.name))
    });
    Ok(snapshots)
}

#[tauri::command]
pub fn snapshot_game_save(
    app: AppHandle,
    game: String,
    save_name: String,
    label: String,
    expected_hash: String,
) -> Result<String, String> {
    let kind = GameSaveKind::parse(&game)?;
    let path = source(kind, &save_name)?;
    let bytes = read_bounded(&path, kind)?;
    if digest(&bytes) != expected_hash {
        return Err("Save changed since it was listed; refresh before snapshotting".into());
    }
    make_snapshot(&snapshot_directory(&app, kind, &save_name)?, &bytes, &label)
}

#[tauri::command]
pub fn restore_game_snapshot(
    app: AppHandle,
    game: String,
    save_name: String,
    snapshot_name: String,
    expected_hash: String,
) -> Result<String, String> {
    let kind = GameSaveKind::parse(&game)?;
    ensure_closed(kind)?;
    let path = source(kind, &save_name)?;
    let current = read_bounded(&path, kind)?;
    if digest(&current) != expected_hash {
        return Err("Save changed since it was listed; refresh before restoring".into());
    }
    let snapshot_name = safe_name(&snapshot_name, "snapshot")?;
    let directory = snapshot_directory(&app, kind, &save_name)?;
    let backup = fs::canonicalize(directory.join(snapshot_name))
        .map_err(|_| "Snapshot was not found".to_string())?;
    let canonical_directory = fs::canonicalize(&directory).map_err(|error| error.to_string())?;
    if backup.parent() != Some(canonical_directory.as_path()) || !backup.is_file() {
        return Err("Snapshot is outside this save's vault".into());
    }
    let previous = read_bounded(&backup, kind)?;
    let automatic = make_snapshot(&directory, &current, "Before-restore")?;
    let temp = path.with_extension(format!("{}.bend-tmp", kind.extension()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(|error| error.to_string())?;
    if let Err(error) = file.write_all(&previous).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&temp);
        return Err(error.to_string());
    }
    drop(file);
    if let Err(error) = fs::rename(&temp, &path) {
        let _ = fs::remove_file(&temp);
        return Err(format!(
            "Restore failed; current save preserved and snapshot {automatic} kept: {error}"
        ));
    }
    Ok(automatic)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_reject_traversal_and_other_extensions() {
        assert!(safe_name("slot.sav", "sav").is_ok());
        assert!(safe_name("../slot.sav", "sav").is_err());
        assert!(safe_name("C:slot.sav", "sav").is_err());
        assert!(safe_name("slot.exe", "sav").is_err());
        assert!(allowed_source_name(GameSaveKind::Defilade, "front.json"));
        assert!(!allowed_source_name(
            GameSaveKind::Defilade,
            "settings.json"
        ));
    }

    #[test]
    fn defilade_campaign_format_requires_observed_schema() {
        let path = std::env::temp_dir().join(format!("bend-defilade-{}.json", std::process::id()));
        fs::write(
            &path,
            br#"{"version":2,"war":{},"settings":{},"battle":60}"#,
        )
        .unwrap();
        assert!(read_bounded(&path, GameSaveKind::Defilade).is_ok());
        fs::write(
            &path,
            br#"{"version":3,"war":{},"settings":{},"battle":60}"#,
        )
        .unwrap();
        assert!(read_bounded(&path, GameSaveKind::Defilade).is_err());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn snapshot_preserves_bytes_and_rejects_bad_label() {
        let root = std::env::temp_dir().join(format!("bend-vault-test-{}", std::process::id()));
        let bytes = b"GVAS fixture";
        let name = make_snapshot(&root, bytes, "Before quest").unwrap();
        assert_eq!(fs::read(root.join(name)).unwrap(), bytes);
        assert!(make_snapshot(&root, bytes, "../escape").is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn windows_rename_replaces_existing_save() {
        let root = std::env::temp_dir().join(format!("bend-restore-test-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("slot.sav");
        let temp = root.join("slot.sav.bend-tmp");
        fs::write(&source, b"GVAS current").unwrap();
        fs::write(&temp, b"GVAS snapshot").unwrap();
        fs::rename(&temp, &source).unwrap();
        assert_eq!(fs::read(&source).unwrap(), b"GVAS snapshot");
        assert!(!temp.exists());
        fs::remove_dir_all(root).unwrap();
    }
}
