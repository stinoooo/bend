//! Bounded Windows memory investigation and verified manual adjustments.
use crate::{lock, Store};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::{
    ffi::c_void,
    fs,
    mem::size_of,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use tauri::State;
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE},
    System::{
        Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory},
        Memory::{
            VirtualQueryEx, MEMORY_BASIC_INFORMATION, MEM_COMMIT, MEM_FREE, MEM_IMAGE, MEM_MAPPED,
            MEM_PRIVATE, MEM_RESERVE, PAGE_GUARD, PAGE_NOACCESS, PAGE_READWRITE,
        },
        Threading::{
            OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ,
            PROCESS_VM_WRITE,
        },
    },
};

const MAX_SANDBOX_SCAN_BYTES: usize = 64 * 1024 * 1024;
const MAX_LIBRARY_SCAN_BYTES: usize = 512 * 1024 * 1024;
const MAX_UNKNOWN_SCAN_BYTES: usize = 4 * 1024 * 1024;
const MAX_POINTER_SCAN_BYTES: usize = 64 * 1024 * 1024;
const MAX_RESULTS: usize = 1000;
const MAX_REGION_PAGE: usize = 100;
const MAX_REGIONS: usize = 20_000;
const CHUNK_BYTES: usize = 64 * 1024;
const MAX_DURATION: Duration = Duration::from_secs(12);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxProcess {
    pub(crate) pid: u32,
    pub(crate) start_time: u64,
    executable_path: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryProcess {
    game_id: i64,
    name: String,
    pid: u32,
    start_time: u64,
    executable_path: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanResult {
    pub(crate) addresses: Vec<String>,
    bytes_scanned: usize,
    limited: bool,
    cancelled: bool,
    next_address: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryRegion {
    base: String,
    size_bytes: String,
    state: String,
    kind: String,
    protection: String,
    scannable: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryRegionPage {
    regions: Vec<MemoryRegion>,
    next_address: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PointerStep {
    read_address: String,
    pointer: String,
    offset: String,
    next_address: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PointerInspection {
    steps: Vec<PointerStep>,
    final_address: String,
    value: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PointerCandidate {
    address: String,
    offset: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PointerSearchResult {
    candidates: Vec<PointerCandidate>,
    bytes_scanned: usize,
    limited: bool,
    cancelled: bool,
    next_address: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryAddressNote {
    id: i64,
    game_id: i64,
    pid: u32,
    start_time: u64,
    address: String,
    value_type: String,
    scan_value: String,
    description: String,
    group_name: String,
}

#[derive(Default)]
pub struct ScanControl(Mutex<Option<Arc<AtomicBool>>>);

#[derive(Clone, PartialEq, Eq)]
struct NumericScanSnapshot {
    game_id: i64,
    pid: u32,
    start_time: u64,
    executable_path: String,
    value_type: String,
    scan_bytes: Vec<u8>,
    entries: Vec<SnapshotEntry>,
}

#[derive(Clone, PartialEq, Eq)]
struct SnapshotEntry {
    address: String,
    bytes: Vec<u8>,
}

#[derive(Default)]
pub struct NumericScanState(Mutex<Option<NumericScanSnapshot>>);

#[derive(Clone, PartialEq, Eq)]
struct UnknownSegment {
    base: usize,
    bytes: Vec<u8>,
    candidates: Vec<bool>,
}

#[derive(Clone, PartialEq, Eq)]
struct UnknownSnapshot {
    game_id: i64,
    pid: u32,
    start_time: u64,
    executable_path: String,
    value_type: String,
    segments: Vec<UnknownSegment>,
}

#[derive(Default)]
pub struct UnknownScanState(Mutex<Option<UnknownSnapshot>>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnknownScanResult {
    addresses: Vec<String>,
    candidate_count: usize,
    bytes_scanned: usize,
    limited: bool,
    cancelled: bool,
    next_address: Option<String>,
}

impl NumericScanSnapshot {
    fn same_scan(&self, other: &Self) -> bool {
        self.game_id == other.game_id
            && self.pid == other.pid
            && self.start_time == other.start_time
            && self.executable_path == other.executable_path
            && self.value_type == other.value_type
            && self.scan_bytes == other.scan_bytes
    }

    fn extend_exact_results(&mut self, addresses: &[String]) {
        for address in addresses {
            if self.entries.len() >= MAX_RESULTS {
                break;
            }
            if !self.entries.iter().any(|entry| entry.address == *address) {
                self.entries.push(SnapshotEntry {
                    address: address.clone(),
                    bytes: self.scan_bytes.clone(),
                });
            }
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedAdjustment {
    pid: u32,
    start_time: u64,
    address: String,
    original: i32,
    replacement: i32,
}

#[derive(Default)]
pub struct AdjustmentState(Mutex<Option<AppliedAdjustment>>);

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedLibraryAdjustment {
    game_id: i64,
    pid: u32,
    start_time: u64,
    address: String,
    original: i32,
    replacement: i32,
}

#[derive(Default)]
pub struct LibraryAdjustmentState(Mutex<Option<AppliedLibraryAdjustment>>);

fn process_identity_system(pid: u32) -> Result<System, String> {
    let mut system = System::new().map_err(|error| error.to_string())?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[Pid::from_u32(pid)]),
        false,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::Always),
    );
    Ok(system)
}

fn sandbox_process(pid: u32, start_time: u64) -> Result<SandboxProcess, String> {
    let system = process_identity_system(pid)?;
    let process = system
        .process(Pid::from_u32(pid))
        .ok_or("Sandbox process is no longer running")?;
    let path = process.exe().ok_or("Cannot identify sandbox executable")?;
    if process.start_time() != start_time
        || !path
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("bend-sandbox-game.exe"))
    {
        return Err("The selected sandbox process changed. Refresh the process list".into());
    }
    Ok(SandboxProcess {
        pid,
        start_time,
        executable_path: path.to_string_lossy().to_string(),
    })
}

fn eligible_game_executable(path: &Path) -> bool {
    let filename = path
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if matches!(
        filename.as_str(),
        "lsass.exe"
            | "csrss.exe"
            | "services.exe"
            | "winlogon.exe"
            | "msmpeng.exe"
            | "securityhealthservice.exe"
            | "beservice.exe"
            | "easyanticheat.exe"
            | "easyanticheat_eos.exe"
            | "vgc.exe"
            | "vgtray.exe"
            | "steam.exe"
            | "steamwebhelper.exe"
            | "epicgameslauncher.exe"
            | "explorer.exe"
            | "cmd.exe"
            | "powershell.exe"
            | "pwsh.exe"
            | "regedit.exe"
            | "taskmgr.exe"
            | "msedgewebview2.exe"
            | "bend-desktop.exe"
    ) {
        return false;
    }
    let lower = path
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase();
    if lower.contains("\\microsoft\\windows defender\\") {
        return false;
    }
    if let Ok(windows) = std::env::var("WINDIR") {
        if let Ok(windows) = fs::canonicalize(windows) {
            let prefix = format!("{}\\", windows.to_string_lossy().to_ascii_lowercase());
            if lower.starts_with(&prefix) {
                return false;
            }
        }
    }
    filename.ends_with(".exe")
}

fn registered_process(pid: u32, start_time: u64, stored_path: &str) -> Result<String, String> {
    let canonical =
        fs::canonicalize(stored_path).map_err(|_| "The registered executable is unavailable")?;
    if !canonical
        .to_string_lossy()
        .eq_ignore_ascii_case(stored_path)
        || !eligible_game_executable(&canonical)
    {
        return Err("This executable is not eligible for memory inspection".into());
    }
    let system = process_identity_system(pid)?;
    let process = system
        .process(Pid::from_u32(pid))
        .ok_or("The selected game process is no longer running")?;
    let executable = process.exe().ok_or("Cannot identify game executable")?;
    let actual = fs::canonicalize(executable).map_err(|_| "Cannot resolve game executable")?;
    if process.start_time() != start_time
        || !actual.to_string_lossy().eq_ignore_ascii_case(stored_path)
    {
        return Err("The selected game process changed. Refresh the process list".into());
    }
    Ok(actual.to_string_lossy().to_string())
}

fn game_executable(db: &Connection, game_id: i64) -> Result<String, String> {
    db.query_row(
        "SELECT executable_path FROM games WHERE id = ?1",
        [game_id],
        |row| row.get(0),
    )
    .map_err(|_| "Game not found in your library".into())
}

#[tauri::command]
pub fn list_library_processes(store: State<'_, Store>) -> Result<Vec<LibraryProcess>, String> {
    let games = crate::list_games(store)?;
    let system = System::new_all().map_err(|error| error.to_string())?;
    let mut found = Vec::new();
    for (pid, process) in system.processes() {
        let Some(executable) = process.exe() else {
            continue;
        };
        let Ok(path) = fs::canonicalize(executable) else {
            continue;
        };
        if !eligible_game_executable(&path) {
            continue;
        }
        for game in &games {
            if path
                .to_string_lossy()
                .eq_ignore_ascii_case(&game.executable_path)
            {
                found.push(LibraryProcess {
                    game_id: game.id,
                    name: game.name.clone(),
                    pid: pid.as_u32(),
                    start_time: process.start_time(),
                    executable_path: game.executable_path.clone(),
                });
            }
        }
    }
    found.sort_by(|left, right| left.name.cmp(&right.name).then(left.pid.cmp(&right.pid)));
    Ok(found)
}

fn memory_region_page_target(
    pid: u32,
    start_time: u64,
    stored_path: &str,
    start_address: usize,
) -> Result<MemoryRegionPage, String> {
    verify_identity(pid, start_time, Some(stored_path))?;
    let handle = ProcessHandle::open_for_query(pid)?;
    let started = Instant::now();
    let mut address = start_address;
    let mut regions = Vec::new();
    let mut reached_end = false;
    while regions.len() < MAX_REGION_PAGE && started.elapsed() < Duration::from_secs(2) {
        let mut info = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: info points to writable memory and handle is owned. Querying an invalid address returns zero.
        let size = unsafe {
            VirtualQueryEx(
                handle.0,
                address as *const c_void,
                &mut info,
                size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        if size == 0 {
            reached_end = true;
            break;
        }
        let base = info.BaseAddress as usize;
        let next = base.saturating_add(info.RegionSize);
        if next <= address {
            reached_end = true;
            break;
        }
        let scannable = info.State == MEM_COMMIT
            && info.Type == MEM_PRIVATE
            && info.Protect & (PAGE_GUARD | PAGE_NOACCESS) == 0
            && info.Protect & PAGE_READWRITE != 0;
        regions.push(MemoryRegion {
            base: format!("{base:X}"),
            size_bytes: info.RegionSize.to_string(),
            state: match info.State {
                MEM_COMMIT => "Committed".into(),
                MEM_RESERVE => "Reserved".into(),
                MEM_FREE => "Free".into(),
                other => format!("0x{other:X}"),
            },
            kind: match info.Type {
                MEM_PRIVATE => "Private".into(),
                MEM_MAPPED => "Mapped".into(),
                MEM_IMAGE => "Image".into(),
                other => format!("0x{other:X}"),
            },
            protection: format!("0x{:X}", info.Protect),
            scannable,
        });
        address = next;
    }
    verify_identity(pid, start_time, Some(stored_path))?;
    let next_address = (!reached_end && !regions.is_empty()).then(|| format!("{address:X}"));
    Ok(MemoryRegionPage {
        regions,
        next_address,
    })
}

#[tauri::command]
pub fn list_library_memory_regions(
    store: State<'_, Store>,
    game_id: i64,
    pid: u32,
    start_time: u64,
    start_address: Option<String>,
) -> Result<MemoryRegionPage, String> {
    let address = start_address
        .as_deref()
        .map(parse_address)
        .transpose()?
        .unwrap_or(0);
    let stored_path = {
        let db = lock(&store)?;
        game_executable(&db, game_id)?
    };
    memory_region_page_target(pid, start_time, &stored_path, address)
}

#[tauri::command]
pub fn list_sandbox_processes() -> Result<Vec<SandboxProcess>, String> {
    let system = System::new_all().map_err(|error| error.to_string())?;
    Ok(system
        .processes()
        .iter()
        .filter_map(|(pid, process)| {
            let path = process.exe()?;
            path.file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("bend-sandbox-game.exe"))
                .then(|| SandboxProcess {
                    pid: pid.as_u32(),
                    start_time: process.start_time(),
                    executable_path: path.to_string_lossy().to_string(),
                })
        })
        .collect())
}

struct ProcessHandle(HANDLE);
impl ProcessHandle {
    fn open_for_query(pid: u32) -> Result<Self, String> {
        Self::open_with_access(pid, PROCESS_QUERY_INFORMATION)
    }

    fn open(pid: u32) -> Result<Self, String> {
        Self::open_with_access(pid, PROCESS_QUERY_INFORMATION | PROCESS_VM_READ)
    }

    fn open_for_write(pid: u32) -> Result<Self, String> {
        Self::open_with_access(
            pid,
            PROCESS_QUERY_INFORMATION | PROCESS_VM_READ | PROCESS_VM_WRITE | PROCESS_VM_OPERATION,
        )
    }

    fn open_with_access(pid: u32, access: u32) -> Result<Self, String> {
        // SAFETY: OpenProcess receives a validated PID and caller-selected minimal rights. The handle is closed by Drop.
        let handle = unsafe { OpenProcess(access, 0, pid) };
        if handle.is_null() {
            return Err(format!(
                "Cannot access sandbox process: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(Self(handle))
    }

    fn read(&self, address: usize, buffer: &mut [u8]) -> usize {
        let mut count = 0;
        // SAFETY: buffer is writable for its length; the OS validates the remote address and handle.
        unsafe {
            ReadProcessMemory(
                self.0,
                address as *const c_void,
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                &mut count,
            )
        };
        count.min(buffer.len())
    }

    fn write_i32(&self, address: usize, value: i32) -> Result<(), String> {
        let bytes = value.to_le_bytes();
        let mut written = 0;
        // SAFETY: bytes is a valid four-byte source; the OS validates the remote writable address.
        let success = unsafe {
            WriteProcessMemory(
                self.0,
                address as *const c_void,
                bytes.as_ptr().cast(),
                bytes.len(),
                &mut written,
            )
        };
        if success == 0 || written != bytes.len() {
            return Err(format!(
                "Memory write failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(())
    }

    fn read_i32(&self, address: usize) -> Result<i32, String> {
        let mut bytes = [0u8; 4];
        if self.read(address, &mut bytes) != 4 {
            return Err("The selected address is no longer readable".into());
        }
        Ok(i32::from_le_bytes(bytes))
    }
}
impl Drop for ProcessHandle {
    fn drop(&mut self) {
        // SAFETY: this is an owned, non-null handle returned by OpenProcess.
        unsafe { CloseHandle(self.0) };
    }
}

struct ScanPattern {
    bytes: Vec<u8>,
    required: Vec<bool>,
    alignment: usize,
    is_exact: bool,
    threshold: Option<NumericThreshold>,
}

struct NumericThreshold {
    value_type: String,
    mode: ThresholdMode,
    lower: Vec<u8>,
    upper: Option<Vec<u8>>,
}

impl ScanPattern {
    fn exact(bytes: &[u8], alignment: usize) -> Self {
        Self {
            bytes: bytes.to_vec(),
            required: vec![true; bytes.len()],
            alignment,
            is_exact: true,
            threshold: None,
        }
    }

    fn matches(&self, candidate: &[u8]) -> bool {
        if let Some(threshold) = &self.threshold {
            return threshold.matches(candidate);
        }
        if self.is_exact {
            return candidate == self.bytes;
        }
        self.bytes
            .iter()
            .zip(&self.required)
            .zip(candidate)
            .all(|((&expected, &required), &actual)| !required || expected == actual)
    }
}

fn matching_addresses(base: usize, bytes: &[u8], pattern: &ScanPattern, out: &mut Vec<String>) {
    for (offset, window) in bytes.windows(pattern.bytes.len()).enumerate() {
        if (base + offset).is_multiple_of(pattern.alignment) && pattern.matches(window) {
            out.push(format!("{:X}", base + offset));
            if out.len() >= MAX_RESULTS {
                break;
            }
        }
    }
}

fn match_chunk(
    base: usize,
    bytes: &[u8],
    prior: &[u8],
    pattern: &ScanPattern,
    out: &mut Vec<String>,
) -> Vec<u8> {
    let mut chunk = Vec::with_capacity(prior.len() + bytes.len());
    chunk.extend_from_slice(prior);
    chunk.extend_from_slice(bytes);
    if chunk.len() >= pattern.bytes.len() {
        matching_addresses(base - prior.len(), &chunk, pattern, out);
    }
    chunk[chunk.len().saturating_sub(pattern.bytes.len() - 1)..].to_vec()
}

pub(crate) fn scan(
    pid: u32,
    start_time: u64,
    value: i32,
    cancel: &AtomicBool,
) -> Result<ScanResult, String> {
    scan_target(pid, start_time, value, cancel, None)
}

fn verify_identity(pid: u32, start_time: u64, stored_path: Option<&str>) -> Result<String, String> {
    match stored_path {
        Some(path) => registered_process(pid, start_time, path),
        None => sandbox_process(pid, start_time).map(|process| process.executable_path),
    }
}

fn scan_target(
    pid: u32,
    start_time: u64,
    value: i32,
    cancel: &AtomicBool,
    stored_path: Option<&str>,
) -> Result<ScanResult, String> {
    scan_pattern_target(pid, start_time, &value.to_le_bytes(), cancel, stored_path)
}

fn scan_pattern_target(
    pid: u32,
    start_time: u64,
    needle: &[u8],
    cancel: &AtomicBool,
    stored_path: Option<&str>,
) -> Result<ScanResult, String> {
    let pattern = ScanPattern::exact(needle, needle.len());
    scan_pattern_target_from(pid, start_time, &pattern, cancel, stored_path, 0)
}

fn scan_pattern_target_from(
    pid: u32,
    start_time: u64,
    pattern: &ScanPattern,
    cancel: &AtomicBool,
    stored_path: Option<&str>,
    start_address: usize,
) -> Result<ScanResult, String> {
    if pattern.bytes.is_empty()
        || pattern.bytes.len() > 64
        || pattern.required.len() != pattern.bytes.len()
        || !pattern.required.contains(&true)
        || pattern.alignment == 0
    {
        return Err("Unsupported scan value size".into());
    }
    let identity = verify_identity(pid, start_time, stored_path)?;
    let max_scan_bytes = if stored_path.is_some() {
        MAX_LIBRARY_SCAN_BYTES
    } else {
        MAX_SANDBOX_SCAN_BYTES
    };
    let handle = ProcessHandle::open(pid)?;
    let started = Instant::now();
    let mut address = start_address;
    let mut bytes_scanned = 0usize;
    let mut addresses = Vec::new();
    let mut regions = 0;
    let mut limited = false;
    let mut resume_address = None;
    while regions < MAX_REGIONS {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if bytes_scanned >= max_scan_bytes
            || addresses.len() >= MAX_RESULTS
            || started.elapsed() > MAX_DURATION
        {
            limited = true;
            resume_address = Some(address);
            break;
        }
        let mut info = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: info points to writable memory and handle is owned. Querying an invalid address returns zero.
        let size = unsafe {
            VirtualQueryEx(
                handle.0,
                address as *const c_void,
                &mut info,
                size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        if size == 0 {
            break;
        }
        regions += 1;
        let base = info.BaseAddress as usize;
        let next = base.saturating_add(info.RegionSize);
        if next <= address {
            break;
        }
        let region_start = address;
        address = next;
        if info.State != MEM_COMMIT
            || info.Type != MEM_PRIVATE
            || info.Protect & (PAGE_GUARD | PAGE_NOACCESS) != 0
            || info.Protect & PAGE_READWRITE == 0
        {
            continue;
        }
        let mut offset = region_start.saturating_sub(base);
        let mut overlap = Vec::new();
        while offset < info.RegionSize
            && bytes_scanned < max_scan_bytes
            && addresses.len() < MAX_RESULTS
            && started.elapsed() <= MAX_DURATION
            && !cancel.load(Ordering::Relaxed)
        {
            let count = CHUNK_BYTES
                .min(info.RegionSize - offset)
                .min(max_scan_bytes - bytes_scanned);
            let mut buffer = vec![0u8; count];
            let actual = handle.read(base + offset, &mut buffer);
            if actual > 0 {
                let next_overlap = match_chunk(
                    base + offset,
                    &buffer[..actual],
                    &overlap,
                    pattern,
                    &mut addresses,
                );
                overlap = if actual == count {
                    next_overlap
                } else {
                    Vec::new()
                };
                bytes_scanned += actual;
            } else {
                overlap = Vec::new();
            }
            offset += count;
        }
        if offset < info.RegionSize && !cancel.load(Ordering::Relaxed) {
            limited = true;
            resume_address = Some(base + offset.saturating_sub(pattern.bytes.len() - 1));
            break;
        }
    }
    // PID reuse or a process restart must invalidate addresses before the UI receives them.
    if verify_identity(pid, start_time, stored_path)? != identity {
        return Err("The selected process changed during scanning".into());
    }
    let limited = limited || regions >= MAX_REGIONS;
    Ok(ScanResult {
        addresses,
        bytes_scanned,
        limited,
        cancelled: cancel.load(Ordering::Relaxed),
        next_address: if limited && !cancel.load(Ordering::Relaxed) {
            Some(format!("{:X}", resume_address.unwrap_or(address)))
        } else {
            None
        },
    })
}

#[tauri::command]
pub async fn scan_library_exact(
    store: State<'_, Store>,
    control: State<'_, ScanControl>,
    game_id: i64,
    pid: u32,
    start_time: u64,
    value: i32,
) -> Result<ScanResult, String> {
    let stored_path = {
        let db = lock(&store)?;
        game_executable(&db, game_id)?
    };
    registered_process(pid, start_time, &stored_path)?;
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut active = control
            .0
            .lock()
            .map_err(|_| "Scan control is unavailable")?;
        if active.is_some() {
            return Err("A scan is already running".into());
        }
        *active = Some(Arc::clone(&cancel));
    }
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        scan_target(pid, start_time, value, &cancel, Some(&stored_path))
    })
    .await
    .map_err(|error| error.to_string());
    *control
        .0
        .lock()
        .map_err(|_| "Scan control is unavailable")? = None;
    outcome?
}

fn float_bytes(value: f32) -> Result<[u8; 4], String> {
    if !value.is_finite() {
        return Err("Enter a finite 32-bit floating-point value".into());
    }
    Ok(value.to_le_bytes())
}

fn typed_value_bytes(value_type: &str, value: &str) -> Result<Vec<u8>, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err("Enter a value to scan".into());
    }
    let invalid = || format!("Invalid {value_type} scan value");
    match value_type {
        "u8" => Ok(vec![value.parse::<u8>().map_err(|_| invalid())?]),
        "i16" => Ok(value
            .parse::<i16>()
            .map_err(|_| invalid())?
            .to_le_bytes()
            .to_vec()),
        "i32" => Ok(value
            .parse::<i32>()
            .map_err(|_| invalid())?
            .to_le_bytes()
            .to_vec()),
        "i64" => Ok(value
            .parse::<i64>()
            .map_err(|_| invalid())?
            .to_le_bytes()
            .to_vec()),
        "f32" => {
            let parsed = value.parse::<f32>().map_err(|_| invalid())?;
            Ok(float_bytes(parsed)?.to_vec())
        }
        "f64" => {
            let parsed = value.parse::<f64>().map_err(|_| invalid())?;
            if !parsed.is_finite() {
                return Err(invalid());
            }
            Ok(parsed.to_le_bytes().to_vec())
        }
        "utf8" => {
            let bytes = value.as_bytes();
            if bytes.len() > 64 {
                return Err("UTF-8 scan text exceeds 64 bytes".into());
            }
            Ok(bytes.to_vec())
        }
        "hex" => {
            let compact: String = value
                .chars()
                .filter(|ch| !ch.is_ascii_whitespace())
                .collect();
            if compact.is_empty()
                || compact.len() > 128
                || !compact.len().is_multiple_of(2)
                || !compact.bytes().all(|byte| byte.is_ascii_hexdigit())
            {
                return Err("Enter 1 to 64 complete hexadecimal bytes".into());
            }
            (0..compact.len())
                .step_by(2)
                .map(|index| {
                    u8::from_str_radix(&compact[index..index + 2], 16).map_err(|_| invalid())
                })
                .collect()
        }
        _ => Err("Unsupported scan value type".into()),
    }
}

fn typed_alignment(value_type: &str, width: usize) -> usize {
    if matches!(value_type, "utf8" | "hex") {
        1
    } else {
        width
    }
}

fn typed_scan_pattern(value_type: &str, value: &str) -> Result<ScanPattern, String> {
    if value_type == "aob" {
        let tokens: Vec<&str> = value.split_ascii_whitespace().collect();
        if tokens.is_empty() || tokens.len() > 64 {
            return Err("Enter 1 to 64 space-separated pattern bytes".into());
        }
        let mut bytes = Vec::with_capacity(tokens.len());
        let mut required = Vec::with_capacity(tokens.len());
        for token in tokens {
            if token == "??" {
                bytes.push(0);
                required.push(false);
            } else if token.len() == 2 && token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                bytes.push(u8::from_str_radix(token, 16).map_err(|_| "Invalid pattern byte")?);
                required.push(true);
            } else {
                return Err("Use two hexadecimal digits or ?? for each pattern byte".into());
            }
        }
        if !required.contains(&true) {
            return Err("A pattern needs at least one concrete byte".into());
        }
        return Ok(ScanPattern {
            bytes,
            is_exact: !required.contains(&false),
            required,
            alignment: 1,
            threshold: None,
        });
    }
    let bytes = typed_value_bytes(value_type, value)?;
    Ok(ScanPattern::exact(
        &bytes,
        typed_alignment(value_type, bytes.len()),
    ))
}

fn typed_threshold_pattern(
    value_type: &str,
    mode: ThresholdMode,
    value: &str,
    upper: Option<&str>,
) -> Result<ScanPattern, String> {
    let width = numeric_width(value_type).ok_or("Threshold scans require a numeric value type")?;
    let lower = typed_value_bytes(value_type, value)?;
    let upper = match mode {
        ThresholdMode::Between => {
            let upper = upper.ok_or("Enter the upper bound")?;
            let bytes = typed_value_bytes(value_type, upper)?;
            if numeric_order(value_type, &lower, &bytes) == Some(std::cmp::Ordering::Greater) {
                return Err("The lower bound must not exceed the upper bound".into());
            }
            Some(bytes)
        }
        _ => {
            if upper.is_some_and(|value| !value.trim().is_empty()) {
                return Err("An upper bound is only valid for a between scan".into());
            }
            None
        }
    };
    Ok(ScanPattern {
        bytes: vec![0; width],
        required: vec![true; width],
        alignment: width,
        is_exact: false,
        threshold: Some(NumericThreshold {
            value_type: value_type.into(),
            mode,
            lower,
            upper,
        }),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TypedScanRequest {
    game_id: i64,
    pid: u32,
    start_time: u64,
    value_type: String,
    value: String,
    start_address: Option<String>,
    mode: Option<ThresholdMode>,
    upper: Option<String>,
}

fn is_numeric_scan_type(value_type: &str) -> bool {
    matches!(value_type, "u8" | "i16" | "i32" | "i64" | "f32" | "f64")
}

#[tauri::command]
pub async fn scan_library_typed(
    store: State<'_, Store>,
    control: State<'_, ScanControl>,
    scan_state: State<'_, NumericScanState>,
    request: TypedScanRequest,
) -> Result<ScanResult, String> {
    let pattern = if let Some(mode) = request.mode {
        typed_threshold_pattern(
            &request.value_type,
            mode,
            &request.value,
            request.upper.as_deref(),
        )?
    } else {
        typed_scan_pattern(&request.value_type, &request.value)?
    };
    let numeric = request.mode.is_none() && is_numeric_scan_type(&request.value_type);
    let continuing = request.start_address.is_some();
    let start_address = request
        .start_address
        .as_deref()
        .map(parse_address)
        .transpose()?
        .unwrap_or(0);
    let stored_path = {
        let db = lock(&store)?;
        game_executable(&db, request.game_id)?
    };
    registered_process(request.pid, request.start_time, &stored_path)?;
    let mut snapshot = NumericScanSnapshot {
        game_id: request.game_id,
        pid: request.pid,
        start_time: request.start_time,
        executable_path: stored_path.clone(),
        value_type: request.value_type.clone(),
        scan_bytes: pattern.bytes.clone(),
        entries: Vec::new(),
    };
    {
        let mut active = scan_state
            .0
            .lock()
            .map_err(|_| "Scan history is unavailable")?;
        if continuing && numeric {
            let previous = active
                .as_ref()
                .ok_or("Start a new numeric scan before continuing")?;
            if !previous.same_scan(&snapshot) {
                return Err("The numeric scan changed. Start a new scan".into());
            }
        } else if !continuing {
            *active = None;
        }
    }
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut active = control
            .0
            .lock()
            .map_err(|_| "Scan control is unavailable")?;
        if active.is_some() {
            return Err("A scan is already running".into());
        }
        *active = Some(Arc::clone(&cancel));
    }
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        scan_pattern_target_from(
            request.pid,
            request.start_time,
            &pattern,
            &cancel,
            Some(&stored_path),
            start_address,
        )
    })
    .await
    .map_err(|error| error.to_string());
    *control
        .0
        .lock()
        .map_err(|_| "Scan control is unavailable")? = None;
    let result = outcome??;
    if numeric {
        let mut active = scan_state
            .0
            .lock()
            .map_err(|_| "Scan history is unavailable")?;
        if continuing {
            let previous = active
                .as_mut()
                .ok_or("The numeric scan changed during continuation")?;
            if !previous.same_scan(&snapshot) {
                return Err("The numeric scan changed during continuation".into());
            }
            snapshot.entries = std::mem::take(&mut previous.entries);
        } else if active.is_some() {
            return Err("The scan changed while the new range was running".into());
        }
        snapshot.extend_exact_results(&result.addresses);
        *active = Some(snapshot);
    }
    Ok(result)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri command arguments match the existing flat invoke payload.
pub fn refine_library_typed(
    store: State<'_, Store>,
    scan_state: State<'_, NumericScanState>,
    game_id: i64,
    pid: u32,
    start_time: u64,
    value_type: String,
    value: String,
    addresses: Vec<String>,
) -> Result<ScanResult, String> {
    let pattern = typed_scan_pattern(&value_type, &value)?;
    let stored_path = {
        let db = lock(&store)?;
        game_executable(&db, game_id)?
    };
    let result =
        refine_scan_pattern_target(pid, start_time, &pattern, addresses, Some(&stored_path))?;
    let mut active = scan_state
        .0
        .lock()
        .map_err(|_| "Scan history is unavailable")?;
    if is_numeric_scan_type(&value_type) {
        let mut snapshot = NumericScanSnapshot {
            game_id,
            pid,
            start_time,
            executable_path: stored_path,
            value_type,
            scan_bytes: pattern.bytes,
            entries: Vec::new(),
        };
        snapshot.extend_exact_results(&result.addresses);
        *active = Some(snapshot);
    } else {
        *active = None;
    }
    Ok(result)
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RelativeScanMode {
    Changed,
    Unchanged,
    Increased,
    Decreased,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThresholdMode {
    GreaterThan,
    LessThan,
    Between,
}

fn numeric_width(value_type: &str) -> Option<usize> {
    match value_type {
        "u8" => Some(1),
        "i16" => Some(2),
        "i32" | "f32" => Some(4),
        "i64" | "f64" => Some(8),
        _ => None,
    }
}

fn numeric_order(value_type: &str, left: &[u8], right: &[u8]) -> Option<std::cmp::Ordering> {
    let width = numeric_width(value_type)?;
    if left.len() != width || right.len() != width {
        return None;
    }
    macro_rules! order_as {
        ($kind:ty) => {{
            let left = <$kind>::from_le_bytes(left.try_into().ok()?);
            let right = <$kind>::from_le_bytes(right.try_into().ok()?);
            left.partial_cmp(&right)
        }};
    }
    match value_type {
        "u8" => order_as!(u8),
        "i16" => order_as!(i16),
        "i32" => order_as!(i32),
        "i64" => order_as!(i64),
        "f32" => order_as!(f32),
        "f64" => order_as!(f64),
        _ => None,
    }
}

impl NumericThreshold {
    fn matches(&self, candidate: &[u8]) -> bool {
        let lower = numeric_order(&self.value_type, candidate, &self.lower);
        match self.mode {
            ThresholdMode::GreaterThan => lower == Some(std::cmp::Ordering::Greater),
            ThresholdMode::LessThan => lower == Some(std::cmp::Ordering::Less),
            ThresholdMode::Between => {
                matches!(
                    lower,
                    Some(std::cmp::Ordering::Equal | std::cmp::Ordering::Greater)
                ) && self.upper.as_ref().is_some_and(|upper| {
                    matches!(
                        numeric_order(&self.value_type, candidate, upper),
                        Some(std::cmp::Ordering::Equal | std::cmp::Ordering::Less)
                    )
                })
            }
        }
    }
}

fn relative_match(
    value_type: &str,
    mode: RelativeScanMode,
    previous: &[u8],
    current: &[u8],
) -> Result<bool, String> {
    let width = numeric_width(value_type).ok_or("Relative scans require a numeric value type")?;
    if previous.len() != width || current.len() != width {
        return Err("Invalid scan history width".into());
    }
    match mode {
        RelativeScanMode::Changed => return Ok(current != previous),
        RelativeScanMode::Unchanged => return Ok(current == previous),
        _ => {}
    }
    let order = numeric_order(value_type, current, previous);
    Ok(match mode {
        RelativeScanMode::Increased => order == Some(std::cmp::Ordering::Greater),
        RelativeScanMode::Decreased => order == Some(std::cmp::Ordering::Less),
        _ => unreachable!(),
    })
}

fn capture_unknown_target(
    game_id: i64,
    pid: u32,
    start_time: u64,
    stored_path: String,
    value_type: String,
    start_address: usize,
    cancel: &AtomicBool,
) -> Result<(UnknownSnapshot, UnknownScanResult), String> {
    let width = numeric_width(&value_type).ok_or("Unknown scans require a numeric value type")?;
    let identity = verify_identity(pid, start_time, Some(&stored_path))?;
    let handle = ProcessHandle::open(pid)?;
    let started = Instant::now();
    let mut address = start_address;
    let mut bytes_scanned = 0usize;
    let mut candidate_count = 0usize;
    let mut regions = 0usize;
    let mut segments = Vec::new();
    let mut next_address = None;
    while regions < MAX_REGIONS
        && bytes_scanned < MAX_UNKNOWN_SCAN_BYTES
        && started.elapsed() <= MAX_DURATION
        && !cancel.load(Ordering::Relaxed)
    {
        let mut info = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: info points to writable memory and handle is owned. Querying an invalid address returns zero.
        let size = unsafe {
            VirtualQueryEx(
                handle.0,
                address as *const c_void,
                &mut info,
                size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        if size == 0 {
            break;
        }
        regions += 1;
        let base = info.BaseAddress as usize;
        let next = base.saturating_add(info.RegionSize);
        if next <= address {
            break;
        }
        let region_start = address;
        address = next;
        if info.State != MEM_COMMIT
            || info.Type != MEM_PRIVATE
            || info.Protect & (PAGE_GUARD | PAGE_NOACCESS) != 0
            || info.Protect & PAGE_READWRITE == 0
        {
            continue;
        }
        let mut offset = region_start.saturating_sub(base);
        let misalignment = (base + offset) % width;
        if misalignment != 0 {
            offset = offset.saturating_add(width - misalignment);
        }
        while offset < info.RegionSize
            && bytes_scanned < MAX_UNKNOWN_SCAN_BYTES
            && started.elapsed() <= MAX_DURATION
            && !cancel.load(Ordering::Relaxed)
        {
            let count = CHUNK_BYTES
                .min(info.RegionSize - offset)
                .min(MAX_UNKNOWN_SCAN_BYTES - bytes_scanned);
            let mut buffer = vec![0u8; count];
            let actual = handle.read(base + offset, &mut buffer);
            if actual > 0 {
                buffer.truncate(actual);
                let mut candidates = vec![false; actual];
                for (index, candidate) in candidates
                    .iter_mut()
                    .enumerate()
                    .take(actual.saturating_sub(width - 1))
                {
                    if (base + offset + index).is_multiple_of(width) {
                        *candidate = true;
                        candidate_count += 1;
                    }
                }
                segments.push(UnknownSegment {
                    base: base + offset,
                    bytes: buffer,
                    candidates,
                });
                bytes_scanned += actual;
            }
            offset += count;
        }
        if offset < info.RegionSize {
            next_address = Some(format!("{:X}", base + offset));
            break;
        }
    }
    if verify_identity(pid, start_time, Some(&stored_path))? != identity {
        return Err("The selected process changed during scanning".into());
    }
    let limited = next_address.is_some()
        || regions >= MAX_REGIONS
        || bytes_scanned >= MAX_UNKNOWN_SCAN_BYTES
        || started.elapsed() > MAX_DURATION;
    if limited && next_address.is_none() && !cancel.load(Ordering::Relaxed) {
        next_address = Some(format!("{address:X}"));
    }
    let snapshot = UnknownSnapshot {
        game_id,
        pid,
        start_time,
        executable_path: stored_path,
        value_type,
        segments,
    };
    let result = UnknownScanResult {
        addresses: Vec::new(),
        candidate_count,
        bytes_scanned,
        limited,
        cancelled: cancel.load(Ordering::Relaxed),
        next_address,
    };
    Ok((snapshot, result))
}

fn refine_unknown_target(
    mut snapshot: UnknownSnapshot,
    mode: Option<RelativeScanMode>,
    exact: Option<&[u8]>,
    cancel: &AtomicBool,
) -> Result<(UnknownSnapshot, UnknownScanResult), String> {
    let identity = verify_identity(
        snapshot.pid,
        snapshot.start_time,
        Some(&snapshot.executable_path),
    )?;
    let handle = ProcessHandle::open(snapshot.pid)?;
    let width =
        numeric_width(&snapshot.value_type).ok_or("Unknown scans require a numeric value type")?;
    if mode.is_some() == exact.is_some() || exact.is_some_and(|bytes| bytes.len() != width) {
        return Err("Choose one valid unknown-scan refinement".into());
    }
    let started = Instant::now();
    let mut addresses = Vec::new();
    let mut candidate_count = 0usize;
    let mut bytes_scanned = 0usize;
    for segment in &mut snapshot.segments {
        if cancel.load(Ordering::Relaxed) || started.elapsed() > MAX_DURATION {
            break;
        }
        let mut current = vec![0u8; segment.bytes.len()];
        let actual = handle.read(segment.base, &mut current);
        bytes_scanned += actual;
        for index in 0..segment.candidates.len() {
            if !segment.candidates[index] {
                continue;
            }
            let end = index + width;
            let matches = if end > actual {
                false
            } else if let Some(exact) = exact {
                &current[index..end] == exact
            } else {
                relative_match(
                    &snapshot.value_type,
                    mode.ok_or("Missing comparison mode")?,
                    &segment.bytes[index..end],
                    &current[index..end],
                )?
            };
            if !matches {
                segment.candidates[index] = false;
                continue;
            }
            segment.bytes[index..end].copy_from_slice(&current[index..end]);
            candidate_count += 1;
            if addresses.len() < MAX_RESULTS {
                addresses.push(format!("{:X}", segment.base + index));
            }
        }
    }
    if verify_identity(
        snapshot.pid,
        snapshot.start_time,
        Some(&snapshot.executable_path),
    )? != identity
    {
        return Err("The selected process changed during refinement".into());
    }
    if cancel.load(Ordering::Relaxed) || started.elapsed() > MAX_DURATION {
        return Err("Comparison stopped; the previous baseline was kept".into());
    }
    let result = UnknownScanResult {
        addresses,
        candidate_count,
        bytes_scanned,
        limited: candidate_count > MAX_RESULTS,
        cancelled: false,
        next_address: None,
    };
    Ok((snapshot, result))
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri command arguments match the flat invoke payload.
pub async fn scan_library_unknown(
    store: State<'_, Store>,
    control: State<'_, ScanControl>,
    state: State<'_, UnknownScanState>,
    game_id: i64,
    pid: u32,
    start_time: u64,
    value_type: String,
    start_address: Option<String>,
) -> Result<UnknownScanResult, String> {
    numeric_width(&value_type).ok_or("Unknown scans require a numeric value type")?;
    let start_address = start_address
        .as_deref()
        .map(parse_address)
        .transpose()?
        .unwrap_or(0);
    let stored_path = {
        let db = lock(&store)?;
        game_executable(&db, game_id)?
    };
    registered_process(pid, start_time, &stored_path)?;
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut active = control
            .0
            .lock()
            .map_err(|_| "Scan control is unavailable")?;
        if active.is_some() {
            return Err("A scan is already running".into());
        }
        *active = Some(Arc::clone(&cancel));
    }
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        capture_unknown_target(
            game_id,
            pid,
            start_time,
            stored_path,
            value_type,
            start_address,
            &cancel,
        )
    })
    .await
    .map_err(|error| error.to_string());
    *control
        .0
        .lock()
        .map_err(|_| "Scan control is unavailable")? = None;
    let (snapshot, result) = outcome??;
    if !result.cancelled {
        *state
            .0
            .lock()
            .map_err(|_| "Unknown scan history is unavailable")? = Some(snapshot);
    }
    Ok(result)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // Tauri command arguments match the flat invoke payload.
pub async fn refine_library_unknown(
    store: State<'_, Store>,
    control: State<'_, ScanControl>,
    state: State<'_, UnknownScanState>,
    game_id: i64,
    pid: u32,
    start_time: u64,
    value_type: String,
    mode: RelativeScanMode,
) -> Result<UnknownScanResult, String> {
    let stored_path = {
        let db = lock(&store)?;
        game_executable(&db, game_id)?
    };
    registered_process(pid, start_time, &stored_path)?;
    let snapshot = state
        .0
        .lock()
        .map_err(|_| "Unknown scan history is unavailable")?
        .clone()
        .ok_or("Start an unknown-initial scan first")?;
    if snapshot.game_id != game_id
        || snapshot.pid != pid
        || snapshot.start_time != start_time
        || snapshot.executable_path != stored_path
        || snapshot.value_type != value_type
    {
        return Err("The unknown scan belongs to a different process or value type".into());
    }
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut active = control
            .0
            .lock()
            .map_err(|_| "Scan control is unavailable")?;
        if active.is_some() {
            return Err("A scan is already running".into());
        }
        *active = Some(Arc::clone(&cancel));
    }
    let original = snapshot.clone();
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        refine_unknown_target(snapshot, Some(mode), None, &cancel)
    })
    .await
    .map_err(|error| error.to_string());
    *control
        .0
        .lock()
        .map_err(|_| "Scan control is unavailable")? = None;
    let (updated, result) = outcome??;
    let mut active = state
        .0
        .lock()
        .map_err(|_| "Unknown scan history is unavailable")?;
    if active.as_ref() != Some(&original) {
        return Err("The unknown scan changed during refinement".into());
    }
    *active = Some(updated);
    Ok(result)
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn refine_library_unknown_exact(
    store: State<'_, Store>,
    control: State<'_, ScanControl>,
    state: State<'_, UnknownScanState>,
    numeric_state: State<'_, NumericScanState>,
    game_id: i64,
    pid: u32,
    start_time: u64,
    value_type: String,
    value: String,
) -> Result<UnknownScanResult, String> {
    let bytes = typed_value_bytes(&value_type, &value)?;
    if numeric_width(&value_type) != Some(bytes.len()) {
        return Err("Exact unknown-scan refinement requires a numeric value".into());
    }
    let stored_path = {
        let db = lock(&store)?;
        game_executable(&db, game_id)?
    };
    registered_process(pid, start_time, &stored_path)?;
    let snapshot = state
        .0
        .lock()
        .map_err(|_| "Unknown scan history is unavailable")?
        .clone()
        .ok_or("Start an unknown-initial scan first")?;
    if snapshot.game_id != game_id
        || snapshot.pid != pid
        || snapshot.start_time != start_time
        || snapshot.executable_path != stored_path
        || snapshot.value_type != value_type
    {
        return Err("The unknown scan belongs to a different process or value type".into());
    }
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut active = control
            .0
            .lock()
            .map_err(|_| "Scan control is unavailable")?;
        if active.is_some() {
            return Err("A scan is already running".into());
        }
        *active = Some(Arc::clone(&cancel));
    }
    let original = snapshot.clone();
    let expected = bytes.clone();
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        refine_unknown_target(snapshot, None, Some(&expected), &cancel)
    })
    .await
    .map_err(|error| error.to_string());
    *control
        .0
        .lock()
        .map_err(|_| "Scan control is unavailable")? = None;
    let (updated, result) = outcome??;
    let mut active = state
        .0
        .lock()
        .map_err(|_| "Unknown scan history is unavailable")?;
    if active.as_ref() != Some(&original) {
        return Err("The unknown scan changed during refinement".into());
    }
    *active = Some(updated);
    let mut numeric = NumericScanSnapshot {
        game_id,
        pid,
        start_time,
        executable_path: stored_path,
        value_type,
        scan_bytes: bytes,
        entries: Vec::new(),
    };
    numeric.extend_exact_results(&result.addresses);
    *numeric_state
        .0
        .lock()
        .map_err(|_| "Scan history is unavailable")? = Some(numeric);
    Ok(result)
}

fn refine_relative_target(
    snapshot: &NumericScanSnapshot,
    mode: RelativeScanMode,
) -> Result<(ScanResult, Vec<SnapshotEntry>), String> {
    verify_identity(
        snapshot.pid,
        snapshot.start_time,
        Some(&snapshot.executable_path),
    )?;
    let handle = ProcessHandle::open(snapshot.pid)?;
    let mut entries = Vec::new();
    let mut bytes_scanned = 0;
    for entry in &snapshot.entries {
        let address = parse_address(&entry.address)?;
        let mut current = vec![0; entry.bytes.len()];
        let actual = handle.read(address, &mut current);
        bytes_scanned += actual;
        if actual == current.len()
            && relative_match(&snapshot.value_type, mode, &entry.bytes, &current)?
        {
            entries.push(SnapshotEntry {
                address: entry.address.clone(),
                bytes: current,
            });
        }
    }
    verify_identity(
        snapshot.pid,
        snapshot.start_time,
        Some(&snapshot.executable_path),
    )?;
    let result = ScanResult {
        addresses: entries.iter().map(|entry| entry.address.clone()).collect(),
        bytes_scanned,
        limited: false,
        cancelled: false,
        next_address: None,
    };
    Ok((result, entries))
}

#[tauri::command]
pub fn refine_library_relative(
    store: State<'_, Store>,
    scan_state: State<'_, NumericScanState>,
    game_id: i64,
    pid: u32,
    start_time: u64,
    mode: RelativeScanMode,
) -> Result<ScanResult, String> {
    let executable_path = {
        let db = lock(&store)?;
        game_executable(&db, game_id)?
    };
    let snapshot = scan_state
        .0
        .lock()
        .map_err(|_| "Scan history is unavailable")?
        .clone()
        .ok_or("Start an exact numeric scan first")?;
    if snapshot.game_id != game_id
        || snapshot.pid != pid
        || snapshot.start_time != start_time
        || snapshot.executable_path != executable_path
    {
        return Err("The selected process changed. Start a new scan".into());
    }
    let (result, entries) = refine_relative_target(&snapshot, mode)?;
    let mut active = scan_state
        .0
        .lock()
        .map_err(|_| "Scan history is unavailable")?;
    if active.as_ref() != Some(&snapshot) {
        return Err("The scan changed during refinement".into());
    }
    let mut updated = snapshot;
    updated.entries = entries;
    updated.scan_bytes.clear(); // A range continuation cannot mix old exact matches with newer observations.
    *active = Some(updated);
    Ok(result)
}

#[tauri::command]
pub fn read_library_scan_value(
    store: State<'_, Store>,
    game_id: i64,
    pid: u32,
    start_time: u64,
    value_type: String,
    scan_value: String,
    address: String,
) -> Result<String, String> {
    let pattern = typed_scan_pattern(&value_type, &scan_value)?;
    let stored_path = {
        let db = lock(&store)?;
        game_executable(&db, game_id)?
    };
    read_scan_value_target(
        pid,
        start_time,
        &stored_path,
        &value_type,
        &pattern,
        &address,
    )
}

fn pointer_offsets(raw: &[String]) -> Result<Vec<usize>, String> {
    if raw.is_empty() || raw.len() > 4 {
        return Err("Enter one to four pointer offsets".into());
    }
    raw.iter()
        .map(|offset| {
            let value = parse_address(offset)?;
            if value > 0x100000 {
                return Err("Pointer offsets must be at most 0x100000".into());
            }
            Ok(value)
        })
        .collect()
}

fn resolve_pointer_chain<F>(
    base: usize,
    offsets: &[usize],
    mut read_pointer: F,
) -> Result<(usize, Vec<PointerStep>), String>
where
    F: FnMut(usize) -> Result<usize, String>,
{
    let mut address = base;
    let mut steps = Vec::with_capacity(offsets.len());
    for &offset in offsets {
        let pointer = read_pointer(address)?;
        if pointer == 0 {
            return Err("The pointer chain contains a null pointer".into());
        }
        let next = pointer
            .checked_add(offset)
            .ok_or("The pointer offset exceeds the address space")?;
        steps.push(PointerStep {
            read_address: format!("{address:X}"),
            pointer: format!("{pointer:X}"),
            offset: format!("{offset:X}"),
            next_address: format!("{next:X}"),
        });
        address = next;
    }
    Ok((address, steps))
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn inspect_library_pointer_chain(
    store: State<'_, Store>,
    game_id: i64,
    pid: u32,
    start_time: u64,
    base_address: String,
    offsets: Vec<String>,
    value_type: String,
    acknowledged: bool,
) -> Result<PointerInspection, String> {
    if !acknowledged {
        return Err("Confirm this is an eligible single-player session".into());
    }
    let base = parse_address(&base_address)?;
    let offsets = pointer_offsets(&offsets)?;
    let width = match value_type.as_str() {
        "u8" => 1,
        "i16" => 2,
        "i32" | "f32" => 4,
        "i64" | "f64" => 8,
        _ => return Err("Choose a numeric value type for pointer inspection".into()),
    };
    let stored_path = {
        let db = lock(&store)?;
        game_executable(&db, game_id)?
    };
    registered_process(pid, start_time, &stored_path)?;
    verify_identity(pid, start_time, Some(&stored_path))?;
    let handle = ProcessHandle::open(pid)?;
    let (address, steps) = resolve_pointer_chain(base, &offsets, |at| {
        let mut bytes = [0u8; 8];
        if handle.read(at, &mut bytes) != bytes.len() {
            return Err(format!("Pointer at 0x{at:X} is no longer readable"));
        }
        Ok(usize::from_le_bytes(bytes))
    })?;
    let mut bytes = vec![0u8; width];
    if handle.read(address, &mut bytes) != width {
        return Err("The final pointer address is no longer readable".into());
    }
    verify_identity(pid, start_time, Some(&stored_path))?;
    Ok(PointerInspection {
        steps,
        final_address: format!("{address:X}"),
        value: display_observed_value(&value_type, &bytes)?,
    })
}

fn collect_pointer_candidates(
    base: usize,
    bytes: &[u8],
    target: usize,
    max_offset: usize,
    candidates: &mut Vec<PointerCandidate>,
) -> usize {
    for (index, chunk) in bytes.as_chunks::<8>().0.iter().enumerate() {
        if candidates.len() >= MAX_RESULTS {
            return index * 8;
        }
        let pointer = usize::from_le_bytes(*chunk);
        if pointer == 0 {
            continue;
        }
        if let Some(offset) = target.checked_sub(pointer) {
            if offset <= max_offset {
                candidates.push(PointerCandidate {
                    address: format!("{:X}", base + index * 8),
                    offset: format!("{offset:X}"),
                });
                if candidates.len() >= MAX_RESULTS {
                    return (index + 1) * 8;
                }
            }
        }
    }
    bytes.len() / 8 * 8
}

fn search_pointer_target(
    pid: u32,
    start_time: u64,
    stored_path: &str,
    target: usize,
    max_offset: usize,
    start_address: usize,
    cancel: &AtomicBool,
) -> Result<PointerSearchResult, String> {
    let identity = verify_identity(pid, start_time, Some(stored_path))?;
    let handle = ProcessHandle::open(pid)?;
    let started = Instant::now();
    let mut address = start_address;
    let mut regions = 0;
    let mut bytes_scanned = 0;
    let mut candidates = Vec::new();
    let mut limited = false;
    let mut next_address = None;
    while regions < MAX_REGIONS && !cancel.load(Ordering::Relaxed) {
        if bytes_scanned >= MAX_POINTER_SCAN_BYTES
            || candidates.len() >= MAX_RESULTS
            || started.elapsed() > MAX_DURATION
        {
            limited = true;
            next_address = Some(format!("{address:X}"));
            break;
        }
        let mut info = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: info is writable and the owned handle is valid; invalid addresses return zero.
        let size = unsafe {
            VirtualQueryEx(
                handle.0,
                address as *const c_void,
                &mut info,
                size_of::<MEMORY_BASIC_INFORMATION>(),
            )
        };
        if size == 0 {
            break;
        }
        regions += 1;
        let base = info.BaseAddress as usize;
        let next = base.saturating_add(info.RegionSize);
        if next <= address {
            break;
        }
        let region_start = address;
        address = next;
        if info.State != MEM_COMMIT
            || info.Type != MEM_PRIVATE
            || info.Protect & (PAGE_GUARD | PAGE_NOACCESS) != 0
            || info.Protect & PAGE_READWRITE == 0
        {
            continue;
        }
        let mut offset = region_start.saturating_sub(base);
        offset = offset.saturating_add((8 - (base + offset) % 8) % 8);
        while offset
            .checked_add(8)
            .is_some_and(|end| end <= info.RegionSize)
            && bytes_scanned < MAX_POINTER_SCAN_BYTES
            && candidates.len() < MAX_RESULTS
            && started.elapsed() <= MAX_DURATION
            && !cancel.load(Ordering::Relaxed)
        {
            let count = CHUNK_BYTES
                .min(info.RegionSize - offset)
                .min(MAX_POINTER_SCAN_BYTES - bytes_scanned);
            if count < 8 {
                break;
            }
            let mut buffer = vec![0u8; count];
            let actual = handle.read(base + offset, &mut buffer);
            let consumed = if actual >= 8 {
                let consumed = collect_pointer_candidates(
                    base + offset,
                    &buffer[..actual],
                    target,
                    max_offset,
                    &mut candidates,
                );
                bytes_scanned += actual;
                consumed
            } else {
                count
            };
            offset += if candidates.len() >= MAX_RESULTS {
                consumed
            } else {
                count
            };
        }
        if offset
            .checked_add(8)
            .is_some_and(|end| end <= info.RegionSize)
            && !cancel.load(Ordering::Relaxed)
        {
            limited = true;
            next_address = Some(format!("{:X}", base + offset));
            break;
        }
    }
    if verify_identity(pid, start_time, Some(stored_path))? != identity {
        return Err("The selected process changed during pointer search".into());
    }
    if regions >= MAX_REGIONS {
        limited = true;
        next_address.get_or_insert_with(|| format!("{address:X}"));
    }
    Ok(PointerSearchResult {
        candidates,
        bytes_scanned,
        limited,
        cancelled: cancel.load(Ordering::Relaxed),
        next_address: if cancel.load(Ordering::Relaxed) {
            None
        } else {
            next_address
        },
    })
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn search_library_pointers(
    store: State<'_, Store>,
    control: State<'_, ScanControl>,
    game_id: i64,
    pid: u32,
    start_time: u64,
    target_address: String,
    max_offset: u32,
    start_address: Option<String>,
    acknowledged: bool,
) -> Result<PointerSearchResult, String> {
    if !acknowledged {
        return Err("Confirm this is an eligible single-player session".into());
    }
    if max_offset > 4096 {
        return Err("Maximum pointer offset must be at most 4096 bytes".into());
    }
    let target = parse_address(&target_address)?;
    let start = start_address
        .as_deref()
        .map(parse_address)
        .transpose()?
        .unwrap_or(0);
    let stored_path = {
        let db = lock(&store)?;
        game_executable(&db, game_id)?
    };
    registered_process(pid, start_time, &stored_path)?;
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut active = control
            .0
            .lock()
            .map_err(|_| "Scan control is unavailable")?;
        if active.is_some() {
            return Err("A scan is already running".into());
        }
        *active = Some(Arc::clone(&cancel));
    }
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        search_pointer_target(
            pid,
            start_time,
            &stored_path,
            target,
            max_offset as usize,
            start,
            &cancel,
        )
    })
    .await
    .map_err(|error| error.to_string());
    *control
        .0
        .lock()
        .map_err(|_| "Scan control is unavailable")? = None;
    outcome?
}

fn valid_note_text(value: &str, max_chars: usize) -> bool {
    !value.is_empty()
        && value == value.trim()
        && value.chars().count() <= max_chars
        && !value.chars().any(char::is_control)
}

#[tauri::command]
pub fn list_library_address_notes(
    store: State<'_, Store>,
    game_id: i64,
) -> Result<Vec<LibraryAddressNote>, String> {
    let db = lock(&store)?;
    game_executable(&db, game_id)?;
    let mut statement = db.prepare("SELECT id, game_id, pid, start_time, address, value_type, scan_value, description, group_name FROM lab_address_notes WHERE game_id = ?1 ORDER BY group_name COLLATE NOCASE, description COLLATE NOCASE, id LIMIT 250").map_err(|error| error.to_string())?;
    let rows = statement
        .query_map([game_id], |row| {
            let stored_start_time: i64 = row.get(3)?;
            Ok(LibraryAddressNote {
                id: row.get(0)?,
                game_id: row.get(1)?,
                pid: row.get(2)?,
                start_time: u64::try_from(stored_start_time)
                    .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(3, stored_start_time))?,
                address: row.get(4)?,
                value_type: row.get(5)?,
                scan_value: row.get(6)?,
                description: row.get(7)?,
                group_name: row.get(8)?,
            })
        })
        .map_err(|error| error.to_string())?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn save_library_address_note(
    store: State<'_, Store>,
    game_id: i64,
    pid: u32,
    start_time: u64,
    address: String,
    value_type: String,
    scan_value: String,
    description: String,
    group_name: String,
    acknowledged: bool,
) -> Result<i64, String> {
    if !acknowledged {
        return Err("Confirm this is an eligible single-player session".into());
    }
    if !valid_note_text(&description, 100)
        || (!group_name.is_empty() && !valid_note_text(&group_name, 40))
    {
        return Err(
            "Use a description of 1–100 characters and an optional group of up to 40 characters"
                .into(),
        );
    }
    let address = format!("{:X}", parse_address(&address)?);
    typed_scan_pattern(&value_type, &scan_value)?;
    let start_time = i64::try_from(start_time).map_err(|_| "Invalid process start time")?;
    let db = lock(&store)?;
    let stored_path = game_executable(&db, game_id)?;
    registered_process(pid, start_time as u64, &stored_path)?;
    let count: i64 = db
        .query_row(
            "SELECT count(*) FROM lab_address_notes WHERE game_id = ?1",
            [game_id],
            |row| row.get(0),
        )
        .map_err(|error| error.to_string())?;
    if count >= 250 {
        return Err("This game already has 250 saved address notes".into());
    }
    db.execute("INSERT INTO lab_address_notes(game_id, pid, start_time, address, value_type, scan_value, description, group_name) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)", params![game_id, pid, start_time, address, value_type, scan_value, description, group_name]).map_err(|error| {
        if error.to_string().contains("UNIQUE") { "That address and value type are already saved for this process session".to_string() } else { error.to_string() }
    })?;
    Ok(db.last_insert_rowid())
}

#[tauri::command]
pub fn remove_library_address_note(store: State<'_, Store>, id: i64) -> Result<(), String> {
    let db = lock(&store)?;
    if db
        .execute("DELETE FROM lab_address_notes WHERE id = ?1", [id])
        .map_err(|error| error.to_string())?
        == 0
    {
        return Err("Saved address note not found".into());
    }
    Ok(())
}

fn read_scan_value_target(
    pid: u32,
    start_time: u64,
    stored_path: &str,
    value_type: &str,
    pattern: &ScanPattern,
    address: &str,
) -> Result<String, String> {
    let address = parse_address(address)?;
    if !address.is_multiple_of(pattern.alignment) {
        return Err("The address is not aligned for this value type".into());
    }
    verify_identity(pid, start_time, Some(stored_path))?;
    let handle = ProcessHandle::open(pid)?;
    let mut bytes = vec![0; pattern.bytes.len()];
    if handle.read(address, &mut bytes) != bytes.len() {
        return Err("The selected address is no longer readable".into());
    }
    verify_identity(pid, start_time, Some(stored_path))?;
    display_observed_value(value_type, &bytes)
}

fn display_observed_value(value_type: &str, bytes: &[u8]) -> Result<String, String> {
    let invalid = || "Invalid observed value width".to_string();
    match value_type {
        "u8" if bytes.len() == 1 => Ok(bytes[0].to_string()),
        "u8" => Err(invalid()),
        "i16" => Ok(i16::from_le_bytes(bytes.try_into().map_err(|_| invalid())?).to_string()),
        "i32" => Ok(i32::from_le_bytes(bytes.try_into().map_err(|_| invalid())?).to_string()),
        "i64" => Ok(i64::from_le_bytes(bytes.try_into().map_err(|_| invalid())?).to_string()),
        "f32" => Ok(f32::from_le_bytes(bytes.try_into().map_err(|_| invalid())?).to_string()),
        "f64" => Ok(f64::from_le_bytes(bytes.try_into().map_err(|_| invalid())?).to_string()),
        "utf8" => Ok(String::from_utf8_lossy(bytes).into_owned()),
        "hex" | "aob" => Ok(bytes
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<Vec<_>>()
            .join(" ")),
        _ => Err("Unsupported scan value type".into()),
    }
}

#[tauri::command]
pub async fn scan_library_float(
    store: State<'_, Store>,
    control: State<'_, ScanControl>,
    game_id: i64,
    pid: u32,
    start_time: u64,
    value: f32,
) -> Result<ScanResult, String> {
    let needle = float_bytes(value)?;
    let stored_path = {
        let db = lock(&store)?;
        game_executable(&db, game_id)?
    };
    registered_process(pid, start_time, &stored_path)?;
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut active = control
            .0
            .lock()
            .map_err(|_| "Scan control is unavailable")?;
        if active.is_some() {
            return Err("A scan is already running".into());
        }
        *active = Some(Arc::clone(&cancel));
    }
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        scan_pattern_target(pid, start_time, &needle, &cancel, Some(&stored_path))
    })
    .await
    .map_err(|error| error.to_string());
    *control
        .0
        .lock()
        .map_err(|_| "Scan control is unavailable")? = None;
    outcome?
}

#[tauri::command]
pub async fn scan_sandbox_exact(
    control: State<'_, ScanControl>,
    pid: u32,
    start_time: u64,
    value: i32,
) -> Result<ScanResult, String> {
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut active = control
            .0
            .lock()
            .map_err(|_| "Scan control is unavailable")?;
        if active.is_some() {
            return Err("A scan is already running".into());
        }
        *active = Some(Arc::clone(&cancel));
    }
    let outcome =
        tauri::async_runtime::spawn_blocking(move || scan(pid, start_time, value, &cancel))
            .await
            .map_err(|e| e.to_string());
    *control
        .0
        .lock()
        .map_err(|_| "Scan control is unavailable")? = None;
    outcome?
}

#[tauri::command]
pub fn cancel_sandbox_scan(control: State<'_, ScanControl>) -> Result<bool, String> {
    let active = control
        .0
        .lock()
        .map_err(|_| "Scan control is unavailable")?;
    if let Some(cancel) = active.as_ref() {
        cancel.store(true, Ordering::Relaxed);
        Ok(true)
    } else {
        Ok(false)
    }
}

#[tauri::command]
pub fn cancel_lab_scan(control: State<'_, ScanControl>) -> Result<bool, String> {
    cancel_sandbox_scan(control)
}

#[tauri::command]
pub fn refine_sandbox_exact(
    pid: u32,
    start_time: u64,
    value: i32,
    addresses: Vec<String>,
) -> Result<ScanResult, String> {
    refine_target(pid, start_time, value, addresses, None)
}

#[tauri::command]
pub fn refine_library_exact(
    store: State<'_, Store>,
    game_id: i64,
    pid: u32,
    start_time: u64,
    value: i32,
    addresses: Vec<String>,
) -> Result<ScanResult, String> {
    let stored_path = {
        let db = lock(&store)?;
        game_executable(&db, game_id)?
    };
    refine_target(pid, start_time, value, addresses, Some(&stored_path))
}

#[tauri::command]
pub fn refine_library_float(
    store: State<'_, Store>,
    game_id: i64,
    pid: u32,
    start_time: u64,
    value: f32,
    addresses: Vec<String>,
) -> Result<ScanResult, String> {
    let needle = float_bytes(value)?;
    let stored_path = {
        let db = lock(&store)?;
        game_executable(&db, game_id)?
    };
    refine_pattern_target(pid, start_time, &needle, addresses, Some(&stored_path))
}

fn refine_target(
    pid: u32,
    start_time: u64,
    value: i32,
    addresses: Vec<String>,
    stored_path: Option<&str>,
) -> Result<ScanResult, String> {
    refine_pattern_target(
        pid,
        start_time,
        &value.to_le_bytes(),
        addresses,
        stored_path,
    )
}

fn refine_pattern_target(
    pid: u32,
    start_time: u64,
    needle: &[u8],
    addresses: Vec<String>,
    stored_path: Option<&str>,
) -> Result<ScanResult, String> {
    let pattern = ScanPattern::exact(needle, needle.len());
    refine_scan_pattern_target(pid, start_time, &pattern, addresses, stored_path)
}

fn refine_scan_pattern_target(
    pid: u32,
    start_time: u64,
    pattern: &ScanPattern,
    addresses: Vec<String>,
    stored_path: Option<&str>,
) -> Result<ScanResult, String> {
    if pattern.bytes.is_empty()
        || pattern.bytes.len() > 64
        || pattern.required.len() != pattern.bytes.len()
        || !pattern.required.contains(&true)
        || pattern.alignment == 0
    {
        return Err("Unsupported scan value size".into());
    }
    if addresses.len() > MAX_RESULTS {
        return Err("Too many addresses to refine".into());
    }
    verify_identity(pid, start_time, stored_path)?;
    let handle = ProcessHandle::open(pid)?;
    let mut result = Vec::new();
    let mut bytes_scanned = 0;
    for text in addresses {
        let address = usize::from_str_radix(&text, 16).map_err(|_| "Invalid scan address")?;
        let mut bytes = [0u8; 64];
        let actual = if address.is_multiple_of(pattern.alignment) {
            handle.read(address, &mut bytes[..pattern.bytes.len()])
        } else {
            0
        };
        bytes_scanned += actual;
        if actual == pattern.bytes.len() && pattern.matches(&bytes[..actual]) {
            result.push(text);
        }
    }
    verify_identity(pid, start_time, stored_path)?;
    Ok(ScanResult {
        bytes_scanned,
        addresses: result,
        limited: false,
        cancelled: false,
        next_address: None,
    })
}

fn writable_i32_region(handle: &ProcessHandle, address: usize) -> bool {
    if !address.is_multiple_of(4) {
        return false;
    }
    let mut info = MEMORY_BASIC_INFORMATION::default();
    // SAFETY: info is writable and the owned handle is valid for querying the remote address.
    let size = unsafe {
        VirtualQueryEx(
            handle.0,
            address as *const c_void,
            &mut info,
            size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    size != 0
        && info.State == MEM_COMMIT
        && info.Type == MEM_PRIVATE
        && info.Protect == PAGE_READWRITE
        && address
            .checked_add(4)
            .is_some_and(|end| end <= (info.BaseAddress as usize).saturating_add(info.RegionSize))
}

fn parse_address(address: &str) -> Result<usize, String> {
    if address.is_empty()
        || address.len() > 16
        || !address.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err("Invalid scan address".into());
    }
    usize::from_str_radix(address, 16).map_err(|_| "Invalid scan address".into())
}

#[tauri::command]
pub fn current_sandbox_adjustment(
    state: State<'_, AdjustmentState>,
) -> Result<Option<AppliedAdjustment>, String> {
    let current = state
        .0
        .lock()
        .map_err(|_| "Adjustment state is unavailable")?;
    Ok(current.clone())
}

#[tauri::command]
pub fn apply_sandbox_value(
    state: State<'_, AdjustmentState>,
    pid: u32,
    start_time: u64,
    address: String,
    expected: i32,
    replacement: i32,
) -> Result<AppliedAdjustment, String> {
    apply_sandbox_value_inner(&state, pid, start_time, address, expected, replacement)
}

pub(crate) fn apply_sandbox_value_inner(
    state: &AdjustmentState,
    pid: u32,
    start_time: u64,
    address: String,
    expected: i32,
    replacement: i32,
) -> Result<AppliedAdjustment, String> {
    let mut active = state
        .0
        .lock()
        .map_err(|_| "Adjustment state is unavailable")?;
    if active.is_some() {
        return Err("Restore the active sandbox adjustment before applying another".into());
    }
    sandbox_process(pid, start_time)?;
    let address_value = parse_address(&address)?;
    let handle = ProcessHandle::open_for_write(pid)?;
    if !writable_i32_region(&handle, address_value) {
        return Err("The selected address is not a writable sandbox value".into());
    }
    if handle.read_i32(address_value)? != expected {
        return Err("The value changed since the scan. Scan again before applying".into());
    }
    if expected == replacement {
        return Err("Choose a different value".into());
    }
    handle.write_i32(address_value, replacement)?;
    if handle.read_i32(address_value)? != replacement {
        return Err("Could not verify the new value".into());
    }
    sandbox_process(pid, start_time)?;
    let adjustment = AppliedAdjustment {
        pid,
        start_time,
        address,
        original: expected,
        replacement,
    };
    *active = Some(adjustment.clone());
    Ok(adjustment)
}

#[tauri::command]
pub fn restore_sandbox_value(state: State<'_, AdjustmentState>) -> Result<(), String> {
    restore_sandbox_value_inner(&state)
}

pub(crate) fn restore_sandbox_value_inner(state: &AdjustmentState) -> Result<(), String> {
    let mut active = state
        .0
        .lock()
        .map_err(|_| "Adjustment state is unavailable")?;
    let adjustment = active.as_ref().ok_or("No active sandbox adjustment")?;
    sandbox_process(adjustment.pid, adjustment.start_time)?;
    let address = parse_address(&adjustment.address)?;
    let handle = ProcessHandle::open_for_write(adjustment.pid)?;
    if !writable_i32_region(&handle, address) || handle.read_i32(address)? != adjustment.replacement
    {
        return Err("The sandbox value changed. Automatic restoration is no longer safe".into());
    }
    handle.write_i32(address, adjustment.original)?;
    if handle.read_i32(address)? != adjustment.original {
        return Err("Could not verify restoration".into());
    }
    *active = None;
    Ok(())
}

#[tauri::command]
pub fn discard_sandbox_adjustment(state: State<'_, AdjustmentState>) -> Result<(), String> {
    *state
        .0
        .lock()
        .map_err(|_| "Adjustment state is unavailable")? = None;
    Ok(())
}

#[tauri::command]
pub fn current_library_adjustment(
    state: State<'_, LibraryAdjustmentState>,
) -> Result<Option<AppliedLibraryAdjustment>, String> {
    current_library_adjustment_inner(&state)
}

fn current_library_adjustment_inner(
    state: &LibraryAdjustmentState,
) -> Result<Option<AppliedLibraryAdjustment>, String> {
    let mut active = state
        .0
        .lock()
        .map_err(|_| "Adjustment state is unavailable")?;
    if let Some(adjustment) = active.as_ref() {
        if !same_process_instance(adjustment.pid, adjustment.start_time)? {
            *active = None;
        }
    }
    Ok(active.clone())
}

fn same_process_instance(pid: u32, start_time: u64) -> Result<bool, String> {
    let mut system = System::new().map_err(|error| error.to_string())?;
    let pid = Pid::from_u32(pid);
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        false,
        ProcessRefreshKind::nothing(),
    );
    Ok(system
        .process(pid)
        .is_some_and(|process| process.start_time() == start_time))
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn apply_library_value(
    store: State<'_, Store>,
    state: State<'_, LibraryAdjustmentState>,
    game_id: i64,
    pid: u32,
    start_time: u64,
    address: String,
    expected: i32,
    replacement: i32,
    acknowledged: bool,
) -> Result<AppliedLibraryAdjustment, String> {
    let db = lock(&store)?;
    apply_library_value_inner(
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

#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_library_value_inner(
    db: &Connection,
    state: &LibraryAdjustmentState,
    game_id: i64,
    pid: u32,
    start_time: u64,
    address: String,
    expected: i32,
    replacement: i32,
    acknowledged: bool,
) -> Result<AppliedLibraryAdjustment, String> {
    if !acknowledged {
        return Err("Confirm this is an eligible single-player session".into());
    }
    let mut active = state
        .0
        .lock()
        .map_err(|_| "Adjustment state is unavailable")?;
    if active.is_some() {
        return Err("Restore or forget the active library adjustment first".into());
    }
    let stored_path = game_executable(db, game_id)?;
    registered_process(pid, start_time, &stored_path)?;
    let address_value = parse_address(&address)?;
    let handle = ProcessHandle::open_for_write(pid)?;
    if !writable_i32_region(&handle, address_value) {
        return Err("The selected address is not a writable game value".into());
    }
    if handle.read_i32(address_value)? != expected {
        return Err("The value changed since the scan. Scan again before applying".into());
    }
    if expected == replacement {
        return Err("Choose a different value".into());
    }
    registered_process(pid, start_time, &stored_path)?;
    handle.write_i32(address_value, replacement)?;
    if handle.read_i32(address_value)? != replacement {
        return Err("Could not verify the new value".into());
    }
    registered_process(pid, start_time, &stored_path)?;
    let adjustment = AppliedLibraryAdjustment {
        game_id,
        pid,
        start_time,
        address,
        original: expected,
        replacement,
    };
    *active = Some(adjustment.clone());
    Ok(adjustment)
}

#[tauri::command]
pub fn restore_library_value(
    store: State<'_, Store>,
    state: State<'_, LibraryAdjustmentState>,
) -> Result<(), String> {
    let db = lock(&store)?;
    restore_library_value_inner(&db, &state)
}

fn restore_library_value_inner(
    db: &Connection,
    state: &LibraryAdjustmentState,
) -> Result<(), String> {
    let mut active = state
        .0
        .lock()
        .map_err(|_| "Adjustment state is unavailable")?;
    let adjustment = active.as_ref().ok_or("No active library adjustment")?;
    let stored_path = game_executable(db, adjustment.game_id)?;
    registered_process(adjustment.pid, adjustment.start_time, &stored_path)?;
    let address = parse_address(&adjustment.address)?;
    let handle = ProcessHandle::open_for_write(adjustment.pid)?;
    if !writable_i32_region(&handle, address) || handle.read_i32(address)? != adjustment.replacement
    {
        return Err("The game value changed. Automatic restoration is no longer safe".into());
    }
    handle.write_i32(address, adjustment.original)?;
    if handle.read_i32(address)? != adjustment.original {
        return Err("Could not verify restoration".into());
    }
    *active = None;
    Ok(())
}

#[tauri::command]
pub fn discard_library_adjustment(state: State<'_, LibraryAdjustmentState>) -> Result<(), String> {
    *state
        .0
        .lock()
        .map_err(|_| "Adjustment state is unavailable")? = None;
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreOutcome {
    status: &'static str,
    error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreAllReport {
    sandbox: RestoreOutcome,
    library: RestoreOutcome,
}

fn restore_outcome(
    active: Result<bool, String>,
    restore: impl FnOnce() -> Result<(), String>,
) -> RestoreOutcome {
    match active {
        Ok(false) => RestoreOutcome {
            status: "not_active",
            error: None,
        },
        Ok(true) => match restore() {
            Ok(()) => RestoreOutcome {
                status: "restored",
                error: None,
            },
            Err(error) => RestoreOutcome {
                status: "failed",
                error: Some(error),
            },
        },
        Err(error) => RestoreOutcome {
            status: "failed",
            error: Some(error),
        },
    }
}

#[tauri::command]
pub fn restore_all_adjustments(
    store: State<'_, Store>,
    sandbox_state: State<'_, AdjustmentState>,
    library_state: State<'_, LibraryAdjustmentState>,
) -> RestoreAllReport {
    let sandbox_active = sandbox_state
        .0
        .lock()
        .map(|active| active.is_some())
        .map_err(|_| "Sandbox adjustment state is unavailable".to_string());
    let sandbox = restore_outcome(sandbox_active, || {
        restore_sandbox_value_inner(&sandbox_state)
    });
    let library_active =
        current_library_adjustment_inner(&library_state).map(|active| active.is_some());
    let library = restore_outcome(library_active, || {
        let db = lock(&store)?;
        restore_library_value_inner(&db, &library_state)
    });
    RestoreAllReport { sandbox, library }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_chain_follows_each_read_before_adding_offset() {
        let (address, steps) = super::resolve_pointer_chain(0x1000, &[0x20, 0x8], |at| match at {
            0x1000 => Ok(0x2000),
            0x2020 => Ok(0x3000),
            _ => Err("Unexpected pointer read".into()),
        })
        .unwrap();
        assert_eq!(address, 0x3008);
        assert_eq!(steps[0].next_address, "2020");
        assert_eq!(steps[1].read_address, "2020");
        assert!(super::resolve_pointer_chain(0, &[1], |_| Ok(usize::MAX)).is_err());
        assert!(super::pointer_offsets(&["100001".into()]).is_err());
    }

    #[test]
    fn pointer_chain_reads_live_process_memory_without_writing() {
        let value = Box::new(439_041_101i32);
        let value_address = (&*value as *const i32) as usize;
        let pointer = Box::new(value_address);
        let pointer_address = (&*pointer as *const usize) as usize;
        let handle = super::ProcessHandle::open(std::process::id()).unwrap();
        let (resolved, _) = super::resolve_pointer_chain(pointer_address, &[0], |at| {
            let mut bytes = [0u8; 8];
            if handle.read(at, &mut bytes) != bytes.len() {
                return Err("Pointer read failed".into());
            }
            Ok(usize::from_le_bytes(bytes))
        })
        .unwrap();
        assert_eq!(resolved, value_address);
        assert_eq!(handle.read_i32(resolved).unwrap(), *value);
    }

    #[test]
    fn pointer_search_finds_aligned_pointer_with_bounded_offset() {
        let mut bytes = vec![0u8; 32];
        bytes[8..16].copy_from_slice(&0x1FF0usize.to_le_bytes());
        bytes[16..24].copy_from_slice(&0x2001usize.to_le_bytes());
        let mut candidates = Vec::new();
        let consumed = collect_pointer_candidates(0x1000, &bytes, 0x2000, 0x20, &mut candidates);
        assert_eq!(consumed, 32);
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].address, "1008");
        assert_eq!(candidates[0].offset, "10");
    }

    #[test]
    fn pointer_search_finds_live_pointer_without_modifying_target() {
        let value = Box::new(439_041_101i32);
        let target = (&*value as *const i32) as usize;
        let pointer = Box::new(target);
        let source = (&*pointer as *const usize) as usize;
        let system = process_identity_system(std::process::id()).unwrap();
        let process = system.process(Pid::from_u32(std::process::id())).unwrap();
        let path = fs::canonicalize(process.exe().unwrap())
            .unwrap()
            .to_string_lossy()
            .to_string();
        let result = search_pointer_target(
            std::process::id(),
            process.start_time(),
            &path,
            target,
            0,
            source,
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(result
            .candidates
            .iter()
            .any(|item| item.address == format!("{source:X}") && item.offset == "0"));
        assert_eq!(*value, 439_041_101);
    }
    #[test]
    fn address_note_text_rejects_control_characters_and_long_labels() {
        assert!(valid_note_text("Gold candidate", 100));
        assert!(!valid_note_text(" Gold", 100));
        assert!(!valid_note_text("A\nB", 100));
        assert!(!valid_note_text(&"x".repeat(101), 100));
    }

    #[test]
    fn global_restore_reports_each_outcome_without_stopping_at_failure() {
        let inactive = restore_outcome(Ok(false), || panic!("inactive restore must not run"));
        assert_eq!(inactive.status, "not_active");
        let failed = restore_outcome(Ok(true), || Err("value changed".into()));
        assert_eq!(failed.status, "failed");
        assert_eq!(failed.error.as_deref(), Some("value changed"));
        let restored = restore_outcome(Ok(true), || Ok(()));
        assert_eq!(restored.status, "restored");
    }

    #[test]
    fn exact_match_uses_aligned_i32_values() {
        let mut found = Vec::new();
        matching_addresses(
            0x1000,
            &[7, 0, 0, 0, 0, 7, 0, 0, 7, 0, 0, 0],
            &ScanPattern::exact(&7i32.to_le_bytes(), 4),
            &mut found,
        );
        assert_eq!(found, ["1000", "1008"]);
    }

    #[test]
    fn exact_float_matches_only_aligned_bytes() {
        let needle = float_bytes(1.5).unwrap();
        let mut bytes = vec![0u8; 16];
        bytes[4..8].copy_from_slice(&needle);
        bytes[9..13].copy_from_slice(&needle);
        let mut found = Vec::new();
        matching_addresses(0x1000, &bytes, &ScanPattern::exact(&needle, 4), &mut found);
        assert_eq!(found, ["1004"]);
        assert!(float_bytes(f32::NAN).is_err());
    }

    #[test]
    fn typed_values_validate_ranges_and_preserve_i64_precision() {
        assert_eq!(typed_value_bytes("u8", "255").unwrap(), [255]);
        assert!(typed_value_bytes("u8", "256").is_err());
        assert_eq!(
            typed_value_bytes("i16", "-12").unwrap(),
            (-12i16).to_le_bytes()
        );
        assert_eq!(
            typed_value_bytes("i64", "9007199254740993").unwrap(),
            9_007_199_254_740_993_i64.to_le_bytes()
        );
        assert!(typed_value_bytes("i64", "9223372036854775808").is_err());
        assert_eq!(
            typed_value_bytes("f64", "1.25").unwrap(),
            1.25f64.to_le_bytes()
        );
        assert!(typed_value_bytes("f64", "NaN").is_err());
        assert!(typed_value_bytes("f32", "Infinity").is_err());
        assert_eq!(typed_value_bytes("hex", "01").unwrap(), [1]);
    }

    #[test]
    fn observed_values_preserve_numeric_precision_and_pattern_bytes() {
        let precise = 9_007_199_254_740_993_i64;
        assert_eq!(
            display_observed_value("i64", &precise.to_le_bytes()).unwrap(),
            precise.to_string()
        );
        assert_eq!(
            display_observed_value("f64", &1.25f64.to_le_bytes()).unwrap(),
            "1.25"
        );
        assert_eq!(
            display_observed_value("aob", &[0x48, 0x8B, 0x17, 0x90]).unwrap(),
            "48 8B 17 90"
        );
        assert!(display_observed_value("i32", &[1, 2]).is_err());
    }

    #[test]
    fn relative_modes_compare_typed_values_and_raw_changes() {
        assert!(relative_match(
            "i64",
            RelativeScanMode::Increased,
            &9_007_199_254_740_993_i64.to_le_bytes(),
            &9_007_199_254_740_994_i64.to_le_bytes(),
        )
        .unwrap());
        assert!(relative_match(
            "i16",
            RelativeScanMode::Decreased,
            &(-1i16).to_le_bytes(),
            &(-2i16).to_le_bytes(),
        )
        .unwrap());
        assert!(relative_match(
            "f32",
            RelativeScanMode::Changed,
            &0.0f32.to_le_bytes(),
            &(-0.0f32).to_le_bytes(),
        )
        .unwrap());
        assert!(!relative_match(
            "f32",
            RelativeScanMode::Increased,
            &1.0f32.to_le_bytes(),
            &f32::NAN.to_le_bytes(),
        )
        .unwrap());
        assert!(relative_match("hex", RelativeScanMode::Changed, &[1], &[2]).is_err());
    }

    #[test]
    fn threshold_scans_compare_aligned_numeric_values() {
        let pattern =
            typed_threshold_pattern("i32", ThresholdMode::GreaterThan, "10", None).unwrap();
        let mut bytes = vec![0; 12];
        bytes[0..4].copy_from_slice(&9i32.to_le_bytes());
        bytes[4..8].copy_from_slice(&10i32.to_le_bytes());
        bytes[8..12].copy_from_slice(&11i32.to_le_bytes());
        let mut found = Vec::new();
        matching_addresses(0x1000, &bytes, &pattern, &mut found);
        assert_eq!(found, ["1008"]);

        let between =
            typed_threshold_pattern("i16", ThresholdMode::Between, "-2", Some("2")).unwrap();
        assert!(between.matches(&(-2i16).to_le_bytes()));
        assert!(between.matches(&2i16.to_le_bytes()));
        assert!(!between.matches(&3i16.to_le_bytes()));
        assert!(typed_threshold_pattern("i16", ThresholdMode::Between, "3", Some("2")).is_err());
        assert!(typed_threshold_pattern("utf8", ThresholdMode::LessThan, "2", None).is_err());
        assert!(typed_threshold_pattern("f32", ThresholdMode::LessThan, "NaN", None).is_err());
        assert!(typed_threshold_pattern("i64", ThresholdMode::Between, "1", None).is_err());
        let precise =
            typed_threshold_pattern("i64", ThresholdMode::GreaterThan, "9007199254740993", None)
                .unwrap();
        assert!(!precise.matches(&9_007_199_254_740_993_i64.to_le_bytes()));
        assert!(precise.matches(&9_007_199_254_740_994_i64.to_le_bytes()));
        let float = typed_threshold_pattern("f32", ThresholdMode::LessThan, "1", None).unwrap();
        assert!(!float.matches(&f32::NAN.to_le_bytes()));
    }

    #[test]
    fn relative_refinement_updates_the_observed_baseline() {
        let mut value = Box::new(100i32);
        let address = format!("{:X}", (&*value as *const i32) as usize);
        let system = System::new_all().unwrap();
        let process = system.process(Pid::from_u32(std::process::id())).unwrap();
        let path = fs::canonicalize(process.exe().unwrap()).unwrap();
        let snapshot = NumericScanSnapshot {
            game_id: 1,
            pid: std::process::id(),
            start_time: process.start_time(),
            executable_path: path.to_string_lossy().to_string(),
            value_type: "i32".into(),
            scan_bytes: 100i32.to_le_bytes().to_vec(),
            entries: vec![SnapshotEntry {
                address: address.clone(),
                bytes: 100i32.to_le_bytes().to_vec(),
            }],
        };
        let (unchanged, _) =
            refine_relative_target(&snapshot, RelativeScanMode::Unchanged).unwrap();
        assert_eq!(
            unchanged.addresses.as_slice(),
            std::slice::from_ref(&address)
        );
        *value = 125;
        let (increased, entries) =
            refine_relative_target(&snapshot, RelativeScanMode::Increased).unwrap();
        assert_eq!(
            increased.addresses.as_slice(),
            std::slice::from_ref(&address)
        );
        let mut updated = snapshot;
        updated.entries = entries;
        *value = 110;
        let (decreased, _) = refine_relative_target(&updated, RelativeScanMode::Decreased).unwrap();
        assert_eq!(decreased.addresses, [address]);
    }

    #[test]
    fn typed_matches_respect_value_width() {
        let needle = typed_value_bytes("i64", "9007199254740993").unwrap();
        let mut bytes = vec![0u8; 24];
        bytes[8..16].copy_from_slice(&needle);
        bytes[17..24].copy_from_slice(&needle[..7]);
        let mut found = Vec::new();
        matching_addresses(0x1000, &bytes, &ScanPattern::exact(&needle, 8), &mut found);
        assert_eq!(found, ["1008"]);
    }

    #[test]
    fn text_and_hex_scans_match_unaligned_byte_sequences() {
        assert_eq!(typed_value_bytes("utf8", "é").unwrap(), [0xC3, 0xA9]);
        assert_eq!(
            typed_value_bytes("hex", "DE AD be EF").unwrap(),
            [0xDE, 0xAD, 0xBE, 0xEF]
        );
        assert!(typed_value_bytes("hex", "A").is_err());
        assert!(typed_value_bytes("hex", "GG").is_err());
        assert!(typed_value_bytes("hex", "éé").is_err());
        assert!(typed_value_bytes("utf8", &"a".repeat(65)).is_err());
        let needle = typed_value_bytes("hex", "DE AD BE EF").unwrap();
        let mut bytes = vec![0u8; 10];
        bytes[3..7].copy_from_slice(&needle);
        let mut found = Vec::new();
        let pattern = ScanPattern::exact(&needle, 1);
        matching_addresses(0x1000, &bytes, &pattern, &mut found);
        assert_eq!(found, ["1003"]);
        found.clear();
        let prior = match_chunk(0x1003, &needle[..2], &[], &pattern, &mut found);
        let _ = match_chunk(0x1005, &needle[2..], &prior, &pattern, &mut found);
        assert_eq!(found, ["1003"]);
    }

    #[test]
    fn wildcard_patterns_validate_and_match_across_chunks() {
        let pattern = typed_scan_pattern("aob", "48 8b ?? 90").unwrap();
        assert_eq!(pattern.alignment, 1);
        assert_eq!(pattern.required, [true, true, false, true]);
        assert!(pattern.matches(&[0x48, 0x8B, 0x12, 0x90]));
        assert!(!pattern.matches(&[0x48, 0x8A, 0x12, 0x90]));
        assert!(typed_scan_pattern("aob", "?? ??").is_err());
        assert!(typed_scan_pattern("aob", "48 8").is_err());
        assert!(typed_scan_pattern("aob", &"48 ".repeat(65)).is_err());
        let mut found = Vec::new();
        let prior = match_chunk(0x1003, &[0x48, 0x8B], &[], &pattern, &mut found);
        let _ = match_chunk(0x1005, &[0x7F, 0x90], &prior, &pattern, &mut found);
        assert_eq!(found, ["1003"]);
    }

    #[test]
    fn wildcard_refinement_reads_current_process_memory() {
        let value = Box::new([0x48u8, 0x8B, 0x7F, 0x90]);
        let address = format!("{:X}", (&*value as *const [u8; 4]) as usize);
        let system = System::new_all().unwrap();
        let process = system.process(Pid::from_u32(std::process::id())).unwrap();
        let path = fs::canonicalize(process.exe().unwrap()).unwrap();
        let path = path.to_string_lossy().to_string();
        let pattern = typed_scan_pattern("aob", "48 8B ?? 90").unwrap();
        let result = refine_scan_pattern_target(
            std::process::id(),
            process.start_time(),
            &pattern,
            vec![address.clone()],
            Some(&path),
        )
        .unwrap();
        assert_eq!(result.addresses.as_slice(), std::slice::from_ref(&address));
        assert_eq!(
            read_scan_value_target(
                std::process::id(),
                process.start_time(),
                &path,
                "aob",
                &pattern,
                &address,
            )
            .unwrap(),
            "48 8B 7F 90"
        );
        assert!(read_scan_value_target(
            std::process::id(),
            process.start_time() + 1,
            &path,
            "aob",
            &pattern,
            &address,
        )
        .is_err());
    }

    #[test]
    fn scan_matches_value_split_across_chunks_once() {
        let needle = 1.5f32.to_le_bytes();
        let pattern = ScanPattern::exact(&needle, 4);
        let mut found = Vec::new();
        let prior = match_chunk(0x1000, &needle[..2], &[], &pattern, &mut found);
        assert!(found.is_empty());
        let _ = match_chunk(0x1002, &needle[2..], &prior, &pattern, &mut found);
        assert_eq!(found, ["1000"]);
    }

    #[test]
    fn reads_current_process_memory() {
        let value = Box::new(0x1234_5678_i32);
        let handle = ProcessHandle::open(std::process::id()).unwrap();
        let mut bytes = [0u8; 4];
        assert_eq!(handle.read((&*value as *const i32) as usize, &mut bytes), 4);
        assert_eq!(i32::from_le_bytes(bytes), *value);
    }

    #[test]
    fn unknown_scan_refines_a_live_numeric_candidate() {
        let mut value = Box::new(439_041_101_i32);
        let address = (&*value as *const i32) as usize;
        let system = System::new_all().unwrap();
        let process = system.process(Pid::from_u32(std::process::id())).unwrap();
        let path = fs::canonicalize(process.exe().unwrap())
            .unwrap()
            .to_string_lossy()
            .to_string();
        let snapshot = UnknownSnapshot {
            game_id: 1,
            pid: std::process::id(),
            start_time: process.start_time(),
            executable_path: path,
            value_type: "i32".into(),
            segments: vec![UnknownSegment {
                base: address,
                bytes: value.to_le_bytes().to_vec(),
                candidates: vec![true, false, false, false],
            }],
        };
        let cancel = AtomicBool::new(false);
        let (snapshot, unchanged) =
            refine_unknown_target(snapshot, Some(RelativeScanMode::Unchanged), None, &cancel)
                .unwrap();
        assert_eq!(unchanged.candidate_count, 1);
        assert_eq!(unchanged.addresses, [format!("{address:X}")]);
        *value += 1;
        let (snapshot, increased) =
            refine_unknown_target(snapshot, Some(RelativeScanMode::Increased), None, &cancel)
                .unwrap();
        assert_eq!(increased.candidate_count, 1);
        let (_, exact) = refine_unknown_target(
            snapshot,
            None,
            Some(&439_041_102_i32.to_le_bytes()),
            &cancel,
        )
        .unwrap();
        assert_eq!(exact.candidate_count, 1);
    }

    #[test]
    fn writes_and_restores_current_process_value() {
        let value = Box::new(0x1234_5678_i32);
        let address = (&*value as *const i32) as usize;
        let handle = ProcessHandle::open_for_write(std::process::id()).unwrap();
        assert!(writable_i32_region(&handle, address));
        assert_eq!(handle.read_i32(address).unwrap(), 0x1234_5678);
        handle.write_i32(address, 42).unwrap();
        assert_eq!(handle.read_i32(address).unwrap(), 42);
        handle.write_i32(address, 0x1234_5678).unwrap();
        assert_eq!(handle.read_i32(address).unwrap(), 0x1234_5678);
    }

    #[test]
    fn clears_adjustment_after_target_process_exits() {
        let state = LibraryAdjustmentState(Mutex::new(Some(AppliedLibraryAdjustment {
            game_id: 1,
            pid: u32::MAX,
            start_time: 1,
            address: "1000".into(),
            original: 10,
            replacement: 20,
        })));
        assert!(current_library_adjustment_inner(&state).unwrap().is_none());
    }

    #[test]
    fn keeps_only_the_same_process_instance() {
        let pid = std::process::id();
        let mut system = System::new().unwrap();
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[Pid::from_u32(pid)]),
            false,
            ProcessRefreshKind::nothing(),
        );
        let start_time = system.process(Pid::from_u32(pid)).unwrap().start_time();
        assert!(same_process_instance(pid, start_time).unwrap());
        assert!(!same_process_instance(pid, start_time + 1).unwrap());
    }

    #[test]
    fn targeted_process_refresh_includes_executable_identity() {
        let pid = std::process::id();
        let system = process_identity_system(pid).unwrap();
        let process = system.process(Pid::from_u32(pid)).unwrap();
        assert!(process.start_time() > 0);
        assert_eq!(
            fs::canonicalize(process.exe().unwrap()).unwrap(),
            fs::canonicalize(std::env::current_exe().unwrap()).unwrap()
        );
        assert!(process_identity_system(u32::MAX)
            .unwrap()
            .process(Pid::from_u32(u32::MAX))
            .is_none());
    }

    #[test]
    fn memory_region_page_is_bounded_and_checks_process_identity() {
        let pid = std::process::id();
        let system = process_identity_system(pid).unwrap();
        let process = system.process(Pid::from_u32(pid)).unwrap();
        let path = fs::canonicalize(process.exe().unwrap()).unwrap();
        let path = path.to_string_lossy();
        let page = memory_region_page_target(pid, process.start_time(), &path, 0).unwrap();
        assert!(!page.regions.is_empty());
        assert!(page.regions.len() <= MAX_REGION_PAGE);
        assert!(page.regions.iter().all(|region| {
            usize::from_str_radix(&region.base, 16).is_ok()
                && region
                    .size_bytes
                    .parse::<usize>()
                    .is_ok_and(|size| size > 0)
        }));
        assert!(memory_region_page_target(pid, process.start_time() + 1, &path, 0).is_err());
    }

    #[test]
    fn scans_running_sandbox_when_requested() {
        let Ok(pid) = std::env::var("BEND_SANDBOX_TEST_PID") else {
            return;
        };
        let pid: u32 = pid.parse().unwrap();
        let target = list_sandbox_processes()
            .unwrap()
            .into_iter()
            .find(|process| process.pid == pid)
            .expect("sandbox process must be running");
        let cancel = AtomicBool::new(false);
        let result = scan(pid, target.start_time, 100, &cancel).unwrap();
        assert!(
            !result.addresses.is_empty(),
            "expected a visible sandbox value"
        );
        let refined = refine_sandbox_exact(pid, target.start_time, 100, result.addresses).unwrap();
        assert!(!refined.addresses.is_empty());
        let float_result = scan_pattern_target(
            pid,
            target.start_time,
            &1.0f32.to_le_bytes(),
            &AtomicBool::new(false),
            None,
        )
        .unwrap();
        assert!(!float_result.addresses.is_empty());
        let float_refined = refine_pattern_target(
            pid,
            target.start_time,
            &1.0f32.to_le_bytes(),
            float_result.addresses,
            None,
        )
        .unwrap();
        assert!(!float_refined.addresses.is_empty());
        let registered_path = fs::canonicalize(&target.executable_path)
            .unwrap()
            .to_string_lossy()
            .to_string();
        let library_result = scan_target(
            pid,
            target.start_time,
            100,
            &AtomicBool::new(false),
            Some(&registered_path),
        )
        .unwrap();
        assert!(!library_result.addresses.is_empty());
        let library_refined = refine_target(
            pid,
            target.start_time,
            100,
            library_result.addresses,
            Some(&registered_path),
        )
        .unwrap();
        assert!(!library_refined.addresses.is_empty());
        assert!(registered_process(pid, target.start_time + 1, &registered_path).is_err());
        cancel.store(true, Ordering::Relaxed);
        let stopped = scan(pid, target.start_time, 100, &cancel).unwrap();
        assert!(stopped.cancelled);
        assert_eq!(stopped.bytes_scanned, 0);

        let probe = 0x1A2B_3C4D_i32;
        let candidate = scan(pid, target.start_time, probe, &AtomicBool::new(false)).unwrap();
        let handle = ProcessHandle::open_for_write(pid).unwrap();
        let address = candidate
            .addresses
            .iter()
            .filter_map(|text| parse_address(text).ok())
            .find(|address| {
                writable_i32_region(&handle, *address)
                    && handle.read_i32(*address).ok() == Some(probe)
            })
            .expect("sandbox lab probe must be found");
        handle.write_i32(address, probe + 1).unwrap();
        assert_eq!(handle.read_i32(address).unwrap(), probe + 1);
        handle.write_i32(address, probe).unwrap();
        assert_eq!(handle.read_i32(address).unwrap(), probe);

        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE games (id INTEGER PRIMARY KEY, executable_path TEXT NOT NULL);",
        )
        .unwrap();
        db.execute(
            "INSERT INTO games (id, executable_path) VALUES (1, ?1)",
            [&registered_path],
        )
        .unwrap();
        let state = LibraryAdjustmentState::default();
        let address_text = format!("{address:X}");
        assert!(apply_library_value_inner(
            &db,
            &state,
            1,
            pid,
            target.start_time,
            address_text.clone(),
            probe,
            probe + 1,
            false,
        )
        .is_err());
        apply_library_value_inner(
            &db,
            &state,
            1,
            pid,
            target.start_time,
            address_text,
            probe,
            probe + 1,
            true,
        )
        .unwrap();
        assert_eq!(handle.read_i32(address).unwrap(), probe + 1);
        handle.write_i32(address, probe + 2).unwrap();
        assert!(restore_library_value_inner(&db, &state).is_err());
        assert_eq!(handle.read_i32(address).unwrap(), probe + 2);
        handle.write_i32(address, probe + 1).unwrap();
        restore_library_value_inner(&db, &state).unwrap();
        assert_eq!(handle.read_i32(address).unwrap(), probe);
    }

    #[test]
    fn refuses_system_and_security_processes() {
        assert!(!eligible_game_executable(Path::new(
            "C:\\Windows\\System32\\lsass.exe"
        )));
        assert!(!eligible_game_executable(Path::new(
            "C:\\Games\\EasyAntiCheat.exe"
        )));
        assert!(!eligible_game_executable(Path::new("C:\\Games\\steam.exe")));
        assert!(eligible_game_executable(Path::new(
            "C:\\Games\\example-game.exe"
        )));
    }
}
