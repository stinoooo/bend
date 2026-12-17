use crate::{lock, Store};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};
use tauri::State;
use winreg::{enums::HKEY_CURRENT_USER, RegKey};

const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
const MAX_EXECUTABLE_BYTES: u64 = 4 * 1024 * 1024 * 1024;

struct Target {
    app_id: u32,
    name: &'static str,
    executable: &'static str,
}

const TARGETS: [Target; 3] = [
    Target {
        app_id: 2659460,
        name: "Blood of Rome",
        executable: "BloodOfRome/Binaries/Win64/BloodOfRome-Win64-Shipping.exe",
    },
    Target {
        app_id: 5246700,
        name: "Defilade",
        executable: "Defilade.exe",
    },
    Target {
        app_id: 1857090,
        name: "Norland",
        executable: "Norland.exe",
    },
];

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SteamCandidate {
    app_id: u32,
    name: String,
    executable_path: String,
    observed_build_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildFingerprint {
    game_id: i64,
    executable_path: String,
    size_bytes: u64,
    pub(crate) sha256: String,
}

pub(crate) fn fingerprint(path: &str, game_id: i64) -> Result<BuildFingerprint, String> {
    let canonical = fs::canonicalize(path).map_err(|_| "Game executable is unavailable")?;
    if !canonical.to_string_lossy().eq_ignore_ascii_case(path)
        || !canonical.is_file()
        || canonical
            .extension()
            .is_none_or(|ext| !ext.eq_ignore_ascii_case("exe"))
    {
        return Err("The stored game executable is no longer valid".into());
    }
    let mut file = File::open(&canonical).map_err(|error| error.to_string())?;
    let before = file.metadata().map_err(|error| error.to_string())?;
    let size_bytes = before.len();
    if size_bytes == 0 || size_bytes > MAX_EXECUTABLE_BYTES {
        return Err("Executable size is outside the supported range".into());
    }
    let mut digest = Sha256::new();
    let mut buffer = [0u8; 128 * 1024];
    loop {
        let count = file.read(&mut buffer).map_err(|error| error.to_string())?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    let after = fs::metadata(&canonical).map_err(|error| error.to_string())?;
    if after.len() != size_bytes || after.modified().ok() != before.modified().ok() {
        return Err("The game executable changed during inspection".into());
    }
    let sha256 = digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(BuildFingerprint {
        game_id,
        executable_path: path.into(),
        size_bytes,
        sha256,
    })
}

#[tauri::command]
pub async fn inspect_game_build(
    store: State<'_, Store>,
    game_id: i64,
) -> Result<BuildFingerprint, String> {
    let path: String = {
        let db = lock(&store)?;
        db.query_row(
            "SELECT executable_path FROM games WHERE id = ?1",
            [game_id],
            |row| row.get(0),
        )
        .map_err(|_| "Game not found in your library")?
    };
    tauri::async_runtime::spawn_blocking(move || fingerprint(&path, game_id))
        .await
        .map_err(|error| error.to_string())?
}

fn value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let mut fields = line.split('"');
    fields.next()?;
    if fields.next()? != key {
        return None;
    }
    fields.next()?;
    fields.next()
}

fn safe_folder(folder: &str) -> bool {
    !folder.is_empty()
        && folder.len() <= 150
        && folder != "."
        && folder != ".."
        && !folder.contains(['/', '\\', ':', '\0'])
}

fn steam_libraries() -> Vec<PathBuf> {
    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\Valve\\Steam") else {
        return vec![];
    };
    let Ok(root) = key.get_value::<String, _>("SteamPath") else {
        return vec![];
    };
    let mut paths = vec![PathBuf::from(&root)];
    let manifest = Path::new(&root).join("steamapps/libraryfolders.vdf");
    if let Ok(bytes) = fs::read(&manifest) {
        if bytes.len() <= MAX_MANIFEST_BYTES as usize {
            let contents = String::from_utf8_lossy(&bytes);
            for line in contents.lines() {
                if let Some(path) = value(line.trim(), "path") {
                    paths.push(PathBuf::from(path.replace("\\\\", "\\")));
                }
            }
        }
    }
    paths.sort();
    paths.dedup();
    paths.truncate(20);
    paths
}

fn candidate(library: &Path, target: &Target) -> Option<SteamCandidate> {
    let manifest = library.join(format!("steamapps/appmanifest_{}.acf", target.app_id));
    if fs::metadata(&manifest).ok()?.len() > MAX_MANIFEST_BYTES {
        return None;
    }
    let contents = fs::read_to_string(manifest).ok()?;
    let mut app_id = None;
    let mut folder = None;
    let mut build_id = None;
    for line in contents.lines() {
        let line = line.trim();
        if let Some(parsed) = value(line, "appid") {
            app_id = parsed.parse::<u32>().ok();
        }
        if let Some(parsed) = value(line, "installdir") {
            folder = Some(parsed);
        }
        if let Some(parsed) = value(line, "buildid") {
            if parsed.chars().all(|c| c.is_ascii_digit()) {
                build_id = Some(parsed.to_string());
            }
        }
    }
    if app_id != Some(target.app_id) {
        return None;
    }
    let folder = folder.filter(|name| safe_folder(name))?;
    let common = fs::canonicalize(library.join("steamapps/common")).ok()?;
    let executable = fs::canonicalize(common.join(folder).join(target.executable)).ok()?;
    if !executable.starts_with(&common) || !executable.is_file() {
        return None;
    }
    Some(SteamCandidate {
        app_id: target.app_id,
        name: target.name.into(),
        executable_path: executable.to_string_lossy().to_string(),
        observed_build_id: build_id,
    })
}

#[tauri::command]
pub fn discover_steam_candidates() -> Vec<SteamCandidate> {
    let libraries = steam_libraries();
    TARGETS
        .iter()
        .filter_map(|target| {
            libraries
                .iter()
                .find_map(|library| candidate(library, target))
        })
        .collect()
}

pub(crate) fn targeted_identity(path: &str) -> Result<Option<(u32, String)>, String> {
    let normalized = path.replace('/', "\\").to_ascii_lowercase();
    if !normalized.contains("\\steamapps\\common\\") {
        return Ok(None);
    }
    let Some(target) = TARGETS.iter().find(|target| {
        normalized.ends_with(&target.executable.replace('/', "\\").to_ascii_lowercase())
    }) else {
        return Ok(None);
    };
    let candidate = discover_steam_candidates()
        .into_iter()
        .find(|candidate| {
            candidate.app_id == target.app_id
                && candidate.executable_path.eq_ignore_ascii_case(path)
        })
        .ok_or("Cannot verify the installed Steam game and build")?;
    let build_id = candidate
        .observed_build_id
        .ok_or("Steam build ID is unavailable")?;
    Ok(Some((target.app_id, build_id)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_requested_keys() {
        assert_eq!(
            value("\"installdir\"  \"Norland\"", "installdir"),
            Some("Norland")
        );
        assert_eq!(value("\"name\" \"Norland\"", "installdir"), None);
    }

    #[test]
    fn refuses_unsafe_install_folders() {
        assert!(safe_folder("BloodofRome"));
        assert!(!safe_folder("../Windows"));
        assert!(!safe_folder("C:\\Windows"));
        assert!(!safe_folder(".."));
    }

    #[test]
    fn discovered_entries_have_matching_executables() {
        for entry in discover_steam_candidates() {
            println!(
                "{} | app {} | {}",
                entry.name, entry.app_id, entry.executable_path
            );
            assert!(TARGETS.iter().any(|target| target.app_id == entry.app_id));
            assert!(Path::new(&entry.executable_path).is_file());
            let build = fingerprint(&entry.executable_path, 1).unwrap();
            assert_eq!(build.sha256.len(), 64);
            assert!(build.size_bytes > 0);
            println!("{} | sha256 {}", entry.name, build.sha256);
            let identity = targeted_identity(&entry.executable_path).unwrap();
            assert_eq!(identity.as_ref().map(|value| value.0), Some(entry.app_id));
            assert_eq!(
                identity.as_ref().map(|value| value.1.as_str()),
                entry.observed_build_id.as_deref()
            );
        }
    }
}
