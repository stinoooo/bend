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
                Path::new("Godot/app_userdata/Defilade/saved_games/game"),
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
            Self::Defilade => "dsav",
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
    display_title: Option<String>,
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
        return Err("Invalid Defilade save name".into());
    }
    let root = kind.directory()?;
    let path = if matches!(kind, GameSaveKind::Defilade) {
        let (slot, file) = name.split_once('_').ok_or("Invalid Defilade save name")?;
        root.join(slot).join(file)
    } else {
        root.join(name)
    };
    let path = fs::canonicalize(path).map_err(|_| "Save was not found".to_string())?;
    let expected_parent = if matches!(kind, GameSaveKind::Defilade) {
        let (slot, _) = name.split_once('_').ok_or("Invalid Defilade save name")?;
        root.join(slot)
    } else {
        root
    };
    if path.parent() != Some(expected_parent.as_path()) || !path.is_file() {
        return Err("Save is outside the expected game directory".into());
    }
    Ok(path)
}

fn allowed_source_name(kind: GameSaveKind, name: &str) -> bool {
    if !matches!(kind, GameSaveKind::Defilade) {
        return true;
    }
    let Some((slot, file)) = name.split_once('_') else {
        return false;
    };
    slot.len() == 16
        && slot.bytes().all(|byte| byte.is_ascii_hexdigit())
        && file.starts_with('g')
        && file.ends_with(".dsav")
        && file[1..file.len() - 5].len() <= 3
        && !file[1..file.len() - 5].is_empty()
        && file[1..file.len() - 5]
            .bytes()
            .all(|byte| byte.is_ascii_digit())
}

fn modified_seconds(path: &Path) -> u64 {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |duration| duration.as_secs())
}

fn read_bounded(path: &Path, kind: GameSaveKind) -> Result<Vec<u8>, String> {
    let limit = MAX_SAVE_BYTES;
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
    if matches!(kind, GameSaveKind::Defilade)
        && (!bytes.starts_with(b"DFLSAVE1") || bytes.get(8..12) != Some(&[1, 0, 0, 0]))
    {
        return Err("This is not an observed version 1 Defilade save".into());
    }
    Ok(bytes)
}

fn defilade_title(bytes: &[u8]) -> Option<String> {
    if !bytes.starts_with(b"DFLSAVE1\x01\0\0\0") {
        return None;
    }
    // The observed v1 header stores a Godot string named "title" before the
    // large battle payload. Treat it as optional display metadata only.
    const KEY: &[u8] = b"title\0\0\0\x04\0\0\0";
    let prefix = bytes.get(..bytes.len().min(512))?;
    let offset = prefix.windows(KEY.len()).position(|window| window == KEY)? + KEY.len();
    let length = u32::from_le_bytes(prefix.get(offset..offset + 4)?.try_into().ok()?) as usize;
    if !(1..=100).contains(&length) {
        return None;
    }
    let title = std::str::from_utf8(prefix.get(offset + 4..offset + 4 + length)?).ok()?;
    let title = title.trim();
    if title.is_empty() || title.chars().any(char::is_control) {
        return None;
    }
    Some(title.to_string())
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

fn candidate_names(kind: GameSaveKind, root: &Path) -> Result<Vec<String>, String> {
    let mut names = Vec::new();
    for entry in fs::read_dir(root)
        .map_err(|error| error.to_string())?
        .take(1000)
    {
        let entry = entry.map_err(|error| error.to_string())?;
        let outer = entry.file_name().to_string_lossy().to_string();
        if matches!(kind, GameSaveKind::Defilade) {
            if outer.len() != 16 || !outer.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                continue;
            }
            let Ok(files) = fs::read_dir(entry.path()) else {
                continue;
            };
            for file in files.take(1000) {
                let file = file.map_err(|error| error.to_string())?;
                let name = format!("{outer}_{}", file.file_name().to_string_lossy());
                if allowed_source_name(kind, &name) {
                    names.push(name);
                }
                if names.len() >= 1000 {
                    return Ok(names);
                }
            }
        } else if safe_name(&outer, kind.extension()).is_ok() {
            names.push(outer);
        }
    }
    Ok(names)
}

#[tauri::command]
pub fn list_game_saves(game: String) -> Result<Vec<GameSaveInfo>, String> {
    let kind = GameSaveKind::parse(&game)?;
    let root = kind.directory()?;
    let mut saves = Vec::new();
    for name in candidate_names(kind, &root)? {
        let Ok(path) = source(kind, &name) else {
            continue;
        };
        let Ok(bytes) = read_bounded(&path, kind) else {
            continue;
        };
        saves.push(GameSaveInfo {
            name,
            display_title: if matches!(kind, GameSaveKind::Defilade) {
                defilade_title(&bytes)
            } else {
                None
            },
            size_bytes: bytes.len() as u64,
            modified_seconds: modified_seconds(&path),
            sha256: digest(&bytes),
            format: match kind {
                GameSaveKind::BloodOfRome => "Unreal GVAS (binary)",
                GameSaveKind::Defilade => "Defilade save v1 (binary)",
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
        assert!(allowed_source_name(
            GameSaveKind::Defilade,
            "4ed4be858b64efa2_g1.dsav"
        ));
        assert!(!allowed_source_name(
            GameSaveKind::Defilade,
            "4ed4be858b64efa2_..dsav"
        ));
    }

    #[test]
    fn defilade_save_requires_observed_binary_header() {
        let path = std::env::temp_dir().join(format!("bend-defilade-{}.dsav", std::process::id()));
        fs::write(&path, b"DFLSAVE1\x01\0\0\0payload").unwrap();
        assert!(read_bounded(&path, GameSaveKind::Defilade).is_ok());
        fs::write(&path, b"DFLSAVE1\x02\0\0\0payload").unwrap();
        assert!(read_bounded(&path, GameSaveKind::Defilade).is_err());
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn defilade_title_is_bounded_optional_metadata() {
        let mut bytes =
            b"DFLSAVE1\x01\0\0\0title\0\0\0\x04\0\0\0\x10\0\0\0Bend format test".to_vec();
        assert_eq!(
            super::defilade_title(&bytes).as_deref(),
            Some("Bend format test")
        );
        bytes[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(super::defilade_title(&bytes).is_none());
    }

    #[test]
    fn defilade_save_discovery_uses_slot_and_file_name() {
        let root = std::env::temp_dir().join(format!("bend-defilade-list-{}", std::process::id()));
        let slot = root.join("4ed4be858b64efa2");
        fs::create_dir_all(&slot).unwrap();
        fs::write(slot.join("g1.dsav"), b"DFLSAVE1\x01\0\0\0payload").unwrap();
        fs::write(slot.join("other.json"), b"{}").unwrap();
        let names = candidate_names(GameSaveKind::Defilade, &root).unwrap();
        assert_eq!(names, ["4ed4be858b64efa2_g1.dsav"]);
        fs::remove_dir_all(root).unwrap();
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
