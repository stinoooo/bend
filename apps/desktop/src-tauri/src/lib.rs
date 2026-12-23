use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
};
use sysinfo::System;
use tauri::{Manager, State};

mod game_saves;
mod lab;
mod save;
mod steam;
mod trainer;

pub(crate) struct Store(Mutex<Connection>);

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Game {
    id: i64,
    name: String,
    executable_path: String,
    favorite: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RunningGame {
    game_id: i64,
    name: String,
    pid: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Profile {
    id: i64,
    name: String,
    game_id: Option<i64>,
    values: BTreeMap<String, f64>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ProfileFile {
    format: String,
    version: u8,
    name: String,
    game_name: Option<String>,
    values: BTreeMap<String, f64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProfileImportResult {
    id: i64,
    game_matched: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    reduced_motion: bool,
    text_scale: u8,
}

fn database(connection: &Connection) -> Result<(), String> {
    connection.execute_batch(
        "PRAGMA foreign_keys = ON;
         CREATE TABLE IF NOT EXISTS schema_version (version INTEGER NOT NULL);
         INSERT INTO schema_version(version) SELECT 1 WHERE NOT EXISTS (SELECT 1 FROM schema_version);
         CREATE TABLE IF NOT EXISTS games (
           id INTEGER PRIMARY KEY,
           name TEXT NOT NULL,
           executable_path TEXT NOT NULL UNIQUE,
           favorite INTEGER NOT NULL DEFAULT 0
         );
         CREATE TABLE IF NOT EXISTS profiles (
           id INTEGER PRIMARY KEY,
           name TEXT NOT NULL,
           game_id INTEGER REFERENCES games(id) ON DELETE SET NULL,
           values_json TEXT NOT NULL DEFAULT '{}'
         );
         CREATE TABLE IF NOT EXISTS preferences (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS trainer_manifests (
           id INTEGER PRIMARY KEY,
           name TEXT NOT NULL,
           game_id TEXT NOT NULL,
           manifest_json TEXT NOT NULL,
           sha256 TEXT NOT NULL UNIQUE,
           imported_at INTEGER NOT NULL DEFAULT (unixepoch())
         );
         CREATE TABLE IF NOT EXISTS lab_address_notes (
           id INTEGER PRIMARY KEY,
           game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
           pid INTEGER NOT NULL,
           start_time INTEGER NOT NULL,
           address TEXT NOT NULL,
           value_type TEXT NOT NULL,
           scan_value TEXT NOT NULL,
           description TEXT NOT NULL,
           group_name TEXT NOT NULL,
           created_at INTEGER NOT NULL DEFAULT (unixepoch()),
           UNIQUE(game_id, pid, start_time, address, value_type)
         );
         UPDATE schema_version SET version = 2 WHERE version < 2;",
    ).map_err(|error| error.to_string())?;
    let has_origin = connection
        .prepare("PRAGMA table_info(trainer_manifests)")
        .map_err(|error| error.to_string())?
        .query_map([], |row| row.get::<_, String>(1))
        .map_err(|error| error.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())?
        .iter()
        .any(|column| column == "origin");
    if !has_origin {
        connection
            .execute_batch("ALTER TABLE trainer_manifests ADD COLUMN origin TEXT NOT NULL DEFAULT 'unverified_import';")
            .map_err(|error| error.to_string())?;
    }
    connection
        .execute(
            "UPDATE schema_version SET version = 3 WHERE version < 3",
            [],
        )
        .map_err(|error| error.to_string())?;
    connection
        .execute(
            "UPDATE schema_version SET version = 4 WHERE version < 4",
            [],
        )
        .map_err(|error| error.to_string())?;
    Ok(())
}

pub(crate) fn lock<'a>(
    store: &'a State<'_, Store>,
) -> Result<std::sync::MutexGuard<'a, Connection>, String> {
    store
        .0
        .lock()
        .map_err(|_| "Local storage is unavailable".to_string())
}

#[tauri::command]
fn list_games(store: State<'_, Store>) -> Result<Vec<Game>, String> {
    let db = lock(&store)?;
    let mut statement = db.prepare("SELECT id, name, executable_path, favorite FROM games ORDER BY favorite DESC, name COLLATE NOCASE").map_err(|e| e.to_string())?;
    let rows = statement
        .query_map([], |row| {
            Ok(Game {
                id: row.get(0)?,
                name: row.get(1)?,
                executable_path: row.get(2)?,
                favorite: row.get(3)?,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_running_games(store: State<'_, Store>) -> Result<Vec<RunningGame>, String> {
    let games = list_games(store)?;
    detect_running_games(&games)
}

fn detect_running_games(games: &[Game]) -> Result<Vec<RunningGame>, String> {
    let system = System::new_all().map_err(|error| error.to_string())?;
    let mut running = Vec::new();
    for (pid, process) in system.processes() {
        let Some(executable) = process.exe() else {
            continue;
        };
        let canonical = fs::canonicalize(executable).unwrap_or_else(|_| executable.to_path_buf());
        let path = canonical.to_string_lossy();
        for game in games {
            if path.eq_ignore_ascii_case(&game.executable_path) {
                running.push(RunningGame {
                    game_id: game.id,
                    name: game.name.clone(),
                    pid: pid.as_u32(),
                });
            }
        }
    }
    running.sort_by(|left, right| left.name.cmp(&right.name).then(left.pid.cmp(&right.pid)));
    Ok(running)
}

#[tauri::command]
fn add_game(
    store: State<'_, Store>,
    name: String,
    executable_path: String,
) -> Result<Game, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err("Game name must contain 1–100 characters".into());
    }
    let canonical = fs::canonicalize(PathBuf::from(executable_path.trim()))
        .map_err(|_| "Select an existing executable file".to_string())?;
    if !canonical.is_file()
        || canonical
            .extension()
            .is_none_or(|ext| !ext.eq_ignore_ascii_case("exe"))
    {
        return Err("Select a Windows .exe file".into());
    }
    let path = canonical.to_string_lossy().to_string();
    let db = lock(&store)?;
    db.execute(
        "INSERT INTO games(name, executable_path) VALUES (?1, ?2)",
        params![name, path],
    )
    .map_err(|e| {
        if e.to_string().contains("UNIQUE") {
            "That executable is already in your library".to_string()
        } else {
            e.to_string()
        }
    })?;
    Ok(Game {
        id: db.last_insert_rowid(),
        name: name.into(),
        executable_path: path,
        favorite: false,
    })
}

#[tauri::command]
fn remove_game(store: State<'_, Store>, id: i64) -> Result<(), String> {
    let db = lock(&store)?;
    db.execute("DELETE FROM games WHERE id = ?1", [id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn set_favorite(store: State<'_, Store>, id: i64, favorite: bool) -> Result<(), String> {
    let db = lock(&store)?;
    db.execute(
        "UPDATE games SET favorite = ?1 WHERE id = ?2",
        params![favorite, id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn launch_executable(stored_path: &str) -> Result<u32, String> {
    let path = fs::canonicalize(stored_path).map_err(|_| "Game executable is unavailable")?;
    if !path.to_string_lossy().eq_ignore_ascii_case(stored_path)
        || !path.is_file()
        || path
            .extension()
            .is_none_or(|ext| !ext.eq_ignore_ascii_case("exe"))
    {
        return Err("The game executable changed. Remove and add it again".into());
    }
    let directory = path.parent().unwrap_or(Path::new("."));
    // CREATE_NEW_CONSOLE lets command-line games such as Bend Sandbox receive input.
    Command::new(&path)
        .current_dir(directory)
        .creation_flags(0x0000_0010)
        .spawn()
        .map(|child| child.id())
        .map_err(|error| format!("Could not launch game: {error}"))
}

#[tauri::command]
fn launch_game(store: State<'_, Store>, id: i64) -> Result<u32, String> {
    let path: String = {
        let db = lock(&store)?;
        db.query_row(
            "SELECT executable_path FROM games WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .map_err(|_| "Game not found in your library".to_string())?
    };
    launch_executable(&path)
}

#[tauri::command]
fn list_profiles(store: State<'_, Store>) -> Result<Vec<Profile>, String> {
    let db = lock(&store)?;
    let mut statement = db
        .prepare("SELECT id, name, game_id, values_json FROM profiles ORDER BY name COLLATE NOCASE")
        .map_err(|e| e.to_string())?;
    let rows = statement
        .query_map([], |row| {
            let json: String = row.get(3)?;
            let values = serde_json::from_str(&json).unwrap_or_default();
            Ok(Profile {
                id: row.get(0)?,
                name: row.get(1)?,
                game_id: row.get(2)?,
                values,
            })
        })
        .map_err(|e| e.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn save_profile(
    store: State<'_, Store>,
    id: Option<i64>,
    name: String,
    game_id: Option<i64>,
    values: BTreeMap<String, f64>,
) -> Result<i64, String> {
    let name = name.trim();
    if !valid_profile(name, &values) {
        return Err("Invalid profile name or values".into());
    }
    let json = serde_json::to_string(&values).map_err(|e| e.to_string())?;
    let db = lock(&store)?;
    if let Some(id) = id {
        let count = db
            .execute(
                "UPDATE profiles SET name = ?1, game_id = ?2, values_json = ?3 WHERE id = ?4",
                params![name, game_id, json, id],
            )
            .map_err(|e| e.to_string())?;
        if count == 0 {
            return Err("Profile not found".into());
        }
        Ok(id)
    } else {
        db.execute(
            "INSERT INTO profiles(name, game_id, values_json) VALUES (?1, ?2, ?3)",
            params![name, game_id, json],
        )
        .map_err(|e| e.to_string())?;
        Ok(db.last_insert_rowid())
    }
}

fn valid_profile(name: &str, values: &BTreeMap<String, f64>) -> bool {
    !name.is_empty()
        && name.chars().count() <= 100
        && values.len() <= 128
        && values.iter().all(|(key, value)| {
            !key.trim().is_empty()
                && key == key.trim()
                && key.chars().count() <= 100
                && value.is_finite()
        })
}

fn profile_file_path(path: &str, must_exist: bool) -> Result<PathBuf, String> {
    let path = PathBuf::from(path);
    if path
        .extension()
        .is_none_or(|extension| !extension.eq_ignore_ascii_case("bendprofile"))
    {
        return Err("Choose a .bendprofile file".into());
    }
    if must_exist {
        let path = fs::canonicalize(path).map_err(|_| "Profile file not found".to_string())?;
        if !path.is_file() {
            return Err("Profile file not found".into());
        }
        Ok(path)
    } else {
        let parent = path.parent().ok_or("Choose an export directory")?;
        let parent = fs::canonicalize(parent).map_err(|_| "Export directory not found")?;
        if !parent.is_dir() {
            return Err("Export directory not found".into());
        }
        Ok(parent.join(path.file_name().ok_or("Choose an export filename")?))
    }
}

#[tauri::command]
fn export_profile(store: State<'_, Store>, id: i64, destination: String) -> Result<(), String> {
    let db = lock(&store)?;
    let profile = db
        .query_row(
            "SELECT name, game_id, values_json FROM profiles WHERE id = ?1",
            [id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<i64>>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .map_err(|_| "Profile not found".to_string())?;
    let values: BTreeMap<String, f64> =
        serde_json::from_str(&profile.2).map_err(|error| error.to_string())?;
    if !valid_profile(&profile.0, &values) {
        return Err("Stored profile is invalid".into());
    }
    let game_name = profile.1.and_then(|game_id| {
        db.query_row("SELECT name FROM games WHERE id = ?1", [game_id], |row| {
            row.get::<_, String>(0)
        })
        .ok()
    });
    let file = ProfileFile {
        format: "bend-profile".into(),
        version: 1,
        name: profile.0,
        game_name,
        values,
    };
    let bytes = serde_json::to_vec_pretty(&file).map_err(|error| error.to_string())?;
    let path = profile_file_path(&destination, false)?;
    let mut output = fs::File::create_new(&path).map_err(|error| error.to_string())?;
    if let Err(error) = output.write_all(&bytes).and_then(|_| output.sync_all()) {
        drop(output);
        let _ = fs::remove_file(path);
        return Err(error.to_string());
    }
    Ok(())
}

#[tauri::command]
fn import_profile(store: State<'_, Store>, path: String) -> Result<ProfileImportResult, String> {
    let path = profile_file_path(&path, true)?;
    let metadata = fs::metadata(&path).map_err(|error| error.to_string())?;
    if metadata.len() > 64 * 1024 {
        return Err("Profile file exceeds the 64 KB limit".into());
    }
    let mut bytes = Vec::new();
    fs::File::open(&path)
        .map_err(|error| error.to_string())?
        .take(64 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > 64 * 1024 {
        return Err("Profile file exceeds the 64 KB limit".into());
    }
    let file: ProfileFile = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    if file.format != "bend-profile"
        || file.version != 1
        || !valid_profile(file.name.trim(), &file.values)
    {
        return Err("Unsupported or invalid profile file".into());
    }
    let game_id = if let Some(game_name) = &file.game_name {
        let db = lock(&store)?;
        let mut statement = db
            .prepare("SELECT id FROM games WHERE name = ?1 COLLATE NOCASE")
            .map_err(|error| error.to_string())?;
        let matches = statement
            .query_map([game_name], |row| row.get::<_, i64>(0))
            .map_err(|error| error.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        (matches.len() == 1).then(|| matches[0])
    } else {
        None
    };
    let game_matched = file.game_name.is_none() || game_id.is_some();
    let id = save_profile(store, None, file.name, game_id, file.values)?;
    Ok(ProfileImportResult { id, game_matched })
}

#[tauri::command]
fn delete_profile(store: State<'_, Store>, id: i64) -> Result<(), String> {
    let db = lock(&store)?;
    db.execute("DELETE FROM profiles WHERE id = ?1", [id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn get_settings(store: State<'_, Store>) -> Result<Settings, String> {
    let db = lock(&store)?;
    let value: Option<String> = db
        .query_row(
            "SELECT value FROM preferences WHERE key = 'settings'",
            [],
            |row| row.get(0),
        )
        .ok();
    Ok(value
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or(Settings {
            reduced_motion: false,
            text_scale: 100,
        }))
}

#[tauri::command]
fn save_settings(store: State<'_, Store>, settings: Settings) -> Result<(), String> {
    if !(80..=150).contains(&settings.text_scale) {
        return Err("Text scale must be between 80% and 150%".into());
    }
    let db = lock(&store)?;
    db.execute("INSERT INTO preferences(key, value) VALUES ('settings', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value", [serde_json::to_string(&settings).map_err(|e| e.to_string())?]).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let directory = app.path().app_data_dir()?;
            fs::create_dir_all(&directory)?;
            let connection = Connection::open(directory.join("bend.sqlite3"))?;
            database(&connection).map_err(std::io::Error::other)?;
            app.manage(Store(Mutex::new(connection)));
            app.manage(lab::ScanControl::default());
            app.manage(lab::NumericScanState::default());
            app.manage(lab::UnknownScanState::default());
            app.manage(lab::AdjustmentState::default());
            app.manage(lab::LibraryAdjustmentState::default());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_games,
            list_running_games,
            lab::list_sandbox_processes,
            lab::list_library_processes,
            lab::list_library_memory_regions,
            lab::scan_sandbox_exact,
            lab::scan_library_exact,
            lab::scan_library_float,
            lab::scan_library_typed,
            lab::scan_library_unknown,
            lab::refine_library_unknown,
            lab::refine_library_unknown_exact,
            lab::cancel_sandbox_scan,
            lab::cancel_lab_scan,
            lab::current_sandbox_adjustment,
            lab::apply_sandbox_value,
            lab::restore_sandbox_value,
            lab::discard_sandbox_adjustment,
            lab::refine_sandbox_exact,
            lab::refine_library_exact,
            lab::refine_library_float,
            lab::refine_library_typed,
            lab::refine_library_relative,
            lab::read_library_scan_value,
            lab::inspect_library_pointer_chain,
            lab::search_library_pointers,
            lab::current_library_adjustment,
            lab::apply_library_value,
            lab::restore_library_value,
            lab::discard_library_adjustment,
            lab::restore_all_adjustments,
            lab::list_library_address_notes,
            lab::save_library_address_note,
            lab::remove_library_address_note,
            steam::discover_steam_candidates,
            steam::inspect_game_build,
            add_game,
            remove_game,
            set_favorite,
            launch_game,
            list_profiles,
            save_profile,
            export_profile,
            import_profile,
            delete_profile,
            get_settings,
            save_settings,
            save::preview_sandbox_save,
            save::list_sandbox_backups,
            save::snapshot_sandbox_save,
            save::export_sandbox_save,
            save::write_sandbox_save,
            save::restore_sandbox_backup,
            game_saves::list_game_saves,
            game_saves::list_game_snapshots,
            game_saves::snapshot_game_save,
            game_saves::restore_game_snapshot,
            trainer::list_trainers,
            trainer::import_trainer,
            trainer::create_personal_trainer,
            trainer::export_trainer,
            trainer::apply_sandbox_trainer_adjustment,
            trainer::apply_library_trainer_adjustment,
            trainer::install_example_trainer,
            trainer::remove_trainer
        ])
        .run(tauri::generate_context!())
        .expect("Bend failed to start");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_file_validates_schema_and_values() {
        let file = ProfileFile {
            format: "bend-profile".into(),
            version: 1,
            name: "Exploration".into(),
            game_name: Some("Norland".into()),
            values: BTreeMap::from([("currency".into(), 250.0)]),
        };
        let encoded = serde_json::to_vec(&file).unwrap();
        let decoded: ProfileFile = serde_json::from_slice(&encoded).unwrap();
        assert!(valid_profile(&decoded.name, &decoded.values));
        assert_eq!(decoded.game_name.as_deref(), Some("Norland"));
        assert!(serde_json::from_str::<ProfileFile>(
            r#"{"format":"bend-profile","version":1,"name":"x","gameName":null,"values":{},"extra":true}"#
        )
        .is_err());
        assert!(!valid_profile("x", &BTreeMap::from([(" ".into(), 1.0)])));
    }

    #[test]
    fn migrations_create_required_tables() {
        let db = Connection::open_in_memory().unwrap();
        database(&db).unwrap();
        let count: i64 = db.query_row("SELECT count(*) FROM sqlite_master WHERE name IN ('games', 'profiles', 'preferences', 'trainer_manifests', 'lab_address_notes')", [], |row| row.get(0)).unwrap();
        assert_eq!(count, 5);
        database(&db).unwrap();
        let origin: String = db
            .query_row(
                "SELECT name FROM pragma_table_info('trainer_manifests') WHERE name = 'origin'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(origin, "origin");
    }

    #[test]
    fn migrates_existing_trainer_imports_as_unverified() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE schema_version (version INTEGER NOT NULL); INSERT INTO schema_version VALUES (2); CREATE TABLE trainer_manifests (id INTEGER PRIMARY KEY, name TEXT NOT NULL, game_id TEXT NOT NULL, manifest_json TEXT NOT NULL, sha256 TEXT NOT NULL UNIQUE, imported_at INTEGER NOT NULL DEFAULT (unixepoch())); INSERT INTO trainer_manifests (name, game_id, manifest_json, sha256) VALUES ('old', 'sandbox', '{}', 'old-hash');").unwrap();
        database(&db).unwrap();
        let origin: String = db
            .query_row(
                "SELECT origin FROM trainer_manifests WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(origin, "unverified_import");
        let version: i64 = db
            .query_row("SELECT version FROM schema_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 4);
    }

    #[test]
    fn detects_registered_running_executable() {
        let executable = std::env::current_exe().unwrap();
        let game = Game {
            id: 1,
            name: "Test process".into(),
            executable_path: fs::canonicalize(executable)
                .unwrap()
                .to_string_lossy()
                .to_string(),
            favorite: false,
        };
        let running = detect_running_games(&[game]).unwrap();
        assert!(running.iter().any(|entry| entry.pid == std::process::id()));
    }

    #[test]
    fn refuses_missing_game_executable() {
        assert!(launch_executable("C:\\not-a-real-game\\missing.exe").is_err());
    }

    #[test]
    fn launches_existing_executable() {
        let windows = std::env::var("WINDIR").unwrap();
        let program = fs::canonicalize(PathBuf::from(windows).join("System32/whoami.exe")).unwrap();
        let pid = launch_executable(&program.to_string_lossy()).unwrap();
        assert!(pid > 0);
    }
}
