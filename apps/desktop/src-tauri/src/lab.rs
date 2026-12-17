//! Read-only, bounded investigation of Bend's original sandbox process.
use serde::Serialize;
use std::{
    ffi::c_void,
    mem::size_of,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use sysinfo::{Pid, System};
use tauri::State;
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE},
    System::{
        Diagnostics::Debug::ReadProcessMemory,
        Memory::{
            VirtualQueryEx, MEMORY_BASIC_INFORMATION, MEM_COMMIT, MEM_PRIVATE, PAGE_GUARD,
            PAGE_NOACCESS, PAGE_READWRITE,
        },
        Threading::{OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ},
    },
};

const MAX_SCAN_BYTES: usize = 64 * 1024 * 1024;
const MAX_RESULTS: usize = 1000;
const MAX_REGIONS: usize = 20_000;
const CHUNK_BYTES: usize = 64 * 1024;
const MAX_DURATION: Duration = Duration::from_secs(8);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxProcess {
    pid: u32,
    start_time: u64,
    executable_path: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanResult {
    addresses: Vec<String>,
    bytes_scanned: usize,
    limited: bool,
    cancelled: bool,
}

#[derive(Default)]
pub struct ScanControl(Mutex<Option<Arc<AtomicBool>>>);

fn sandbox_process(pid: u32, start_time: u64) -> Result<SandboxProcess, String> {
    let system = System::new_all().map_err(|error| error.to_string())?;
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
    fn open(pid: u32) -> Result<Self, String> {
        // SAFETY: OpenProcess receives a validated PID and only query/read rights. The handle is closed by Drop.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid) };
        if handle.is_null() {
            return Err(format!(
                "Cannot read sandbox process: {}",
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
}
impl Drop for ProcessHandle {
    fn drop(&mut self) {
        // SAFETY: this is an owned, non-null handle returned by OpenProcess.
        unsafe { CloseHandle(self.0) };
    }
}

fn matching_addresses(base: usize, bytes: &[u8], value: i32, out: &mut Vec<String>) {
    let needle = value.to_le_bytes();
    for (offset, window) in bytes.windows(4).enumerate() {
        if (base + offset).is_multiple_of(4) && window == needle {
            out.push(format!("{:X}", base + offset));
            if out.len() >= MAX_RESULTS {
                break;
            }
        }
    }
}

fn scan(pid: u32, start_time: u64, value: i32, cancel: &AtomicBool) -> Result<ScanResult, String> {
    let identity = sandbox_process(pid, start_time)?;
    let handle = ProcessHandle::open(pid)?;
    let started = Instant::now();
    let mut address = 0usize;
    let mut bytes_scanned = 0usize;
    let mut addresses = Vec::new();
    let mut regions = 0;
    let mut limited = false;
    while regions < MAX_REGIONS {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if bytes_scanned >= MAX_SCAN_BYTES
            || addresses.len() >= MAX_RESULTS
            || started.elapsed() > MAX_DURATION
        {
            limited = true;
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
        address = next;
        if info.State != MEM_COMMIT
            || info.Type != MEM_PRIVATE
            || info.Protect & (PAGE_GUARD | PAGE_NOACCESS) != 0
            || info.Protect & PAGE_READWRITE == 0
        {
            continue;
        }
        let mut offset = 0;
        while offset < info.RegionSize
            && bytes_scanned < MAX_SCAN_BYTES
            && addresses.len() < MAX_RESULTS
            && started.elapsed() <= MAX_DURATION
            && !cancel.load(Ordering::Relaxed)
        {
            let count = CHUNK_BYTES
                .min(info.RegionSize - offset)
                .min(MAX_SCAN_BYTES - bytes_scanned);
            let mut buffer = vec![0u8; count];
            let actual = handle.read(base + offset, &mut buffer);
            if actual >= 4 {
                matching_addresses(base + offset, &buffer[..actual], value, &mut addresses);
                bytes_scanned += actual;
            }
            offset += count;
        }
    }
    // PID reuse or a process restart must invalidate addresses before the UI receives them.
    if sandbox_process(pid, start_time)?.executable_path != identity.executable_path {
        return Err("The sandbox process changed during scanning".into());
    }
    Ok(ScanResult {
        addresses,
        bytes_scanned,
        limited: limited || regions >= MAX_REGIONS,
        cancelled: cancel.load(Ordering::Relaxed),
    })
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
pub fn refine_sandbox_exact(
    pid: u32,
    start_time: u64,
    value: i32,
    addresses: Vec<String>,
) -> Result<ScanResult, String> {
    if addresses.len() > MAX_RESULTS {
        return Err("Too many addresses to refine".into());
    }
    sandbox_process(pid, start_time)?;
    let handle = ProcessHandle::open(pid)?;
    let mut result = Vec::new();
    let mut bytes_scanned = 0;
    for text in addresses {
        let address = usize::from_str_radix(&text, 16).map_err(|_| "Invalid scan address")?;
        let mut bytes = [0u8; 4];
        let actual = if address.is_multiple_of(4) {
            handle.read(address, &mut bytes)
        } else {
            0
        };
        bytes_scanned += actual;
        if actual == 4 && i32::from_le_bytes(bytes) == value {
            result.push(text);
        }
    }
    sandbox_process(pid, start_time)?;
    Ok(ScanResult {
        bytes_scanned,
        addresses: result,
        limited: false,
        cancelled: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_match_uses_aligned_i32_values() {
        let mut found = Vec::new();
        matching_addresses(0x1000, &[7, 0, 0, 0, 0, 7, 0, 0, 7, 0, 0, 0], 7, &mut found);
        assert_eq!(found, ["1000", "1008"]);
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
        cancel.store(true, Ordering::Relaxed);
        let stopped = scan(pid, target.start_time, 100, &cancel).unwrap();
        assert!(stopped.cancelled);
        assert_eq!(stopped.bytes_scanned, 0);
    }
}
