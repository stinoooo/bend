import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { RefreshCw, Search, Square } from "lucide-react";
import { toast } from "sonner";

type LibraryProcess = {
  gameId: number;
  name: string;
  pid: number;
  startTime: number;
  executablePath: string;
};
type ScanResult = {
  addresses: string[];
  bytesScanned: number;
  limited: boolean;
  cancelled: boolean;
};

export default function LibraryLab() {
  const [processes, setProcesses] = useState<LibraryProcess[]>([]);
  const [selected, setSelected] = useState("");
  const [value, setValue] = useState("");
  const [acknowledged, setAcknowledged] = useState(false);
  const [result, setResult] = useState<ScanResult | null>(null);
  const [busy, setBusy] = useState(false);
  const [scanning, setScanning] = useState(false);
  const process = processes.find(
    (item) => `${item.gameId}:${item.pid}:${item.startTime}` === selected,
  );

  useEffect(() => {
    if (!isTauri()) return;
    void invoke<LibraryProcess[]>("list_library_processes")
      .then(setProcesses)
      .catch((error) => toast.error(String(error)));
  }, []);

  async function refresh() {
    if (!isTauri()) {
      toast.error("Process scanning is available in the Windows desktop app");
      return;
    }
    setBusy(true);
    try {
      const found = await invoke<LibraryProcess[]>("list_library_processes");
      setProcesses(found);
      if (
        !found.some(
          (item) => `${item.gameId}:${item.pid}:${item.startTime}` === selected,
        )
      ) {
        setSelected("");
        setResult(null);
        setAcknowledged(false);
      }
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function scan(refine: boolean) {
    if (!process || !acknowledged) return;
    const number = Number(value);
    if (
      !value.trim() ||
      !Number.isInteger(number) ||
      number < -2147483648 ||
      number > 2147483647
    ) {
      toast.error("Enter a signed 32-bit integer");
      return;
    }
    setBusy(true);
    setScanning(!refine);
    try {
      const next = await invoke<ScanResult>(
        refine ? "refine_library_exact" : "scan_library_exact",
        {
          gameId: process.gameId,
          pid: process.pid,
          startTime: process.startTime,
          value: number,
          ...(refine ? { addresses: result?.addresses ?? [] } : {}),
        },
      );
      setResult(next);
    } catch (error) {
      setResult(null);
      toast.error(String(error));
    } finally {
      setBusy(false);
      setScanning(false);
    }
  }

  async function cancel() {
    try {
      await invoke<boolean>("cancel_lab_scan");
    } catch (error) {
      toast.error(String(error));
    }
  }

  return (
    <div className="settings-panel">
      <h2>Library process scan · read only</h2>
      <p>
        Inspect a running game already in your local library. Bend cannot
        reliably detect every game&apos;s online mode. Use this only in an
        eligible single-player session. This tool cannot change game memory.
      </p>
      <div className="lab-controls">
        <label>
          Running library game
          <select
            value={selected}
            disabled={busy}
            onChange={(event) => {
              setSelected(event.target.value);
              setResult(null);
              setAcknowledged(false);
            }}
          >
            <option value="">Select a running game</option>
            {processes.map((item) => (
              <option
                key={`${item.gameId}:${item.pid}:${item.startTime}`}
                value={`${item.gameId}:${item.pid}:${item.startTime}`}
              >
                {item.name} · PID {item.pid}
              </option>
            ))}
          </select>
        </label>
        <button className="button secondary" disabled={busy} onClick={refresh}>
          <RefreshCw size={16} /> Refresh
        </button>
      </div>
      {process && (
        <p className="lab-process-path" title={process.executablePath}>
          {process.executablePath}
        </p>
      )}
      <label className="lab-acknowledgement">
        <input
          type="checkbox"
          checked={acknowledged}
          disabled={!process || busy}
          onChange={(event) => setAcknowledged(event.target.checked)}
        />
        I am inspecting an eligible single-player session.
      </label>
      <div className="lab-controls">
        <label>
          Exact 32-bit integer
          <input
            type="number"
            step="1"
            min="-2147483648"
            max="2147483647"
            value={value}
            disabled={busy}
            onChange={(event) => setValue(event.target.value)}
          />
        </label>
        <button
          className="button primary"
          disabled={!process || !acknowledged || busy}
          onClick={() => scan(false)}
        >
          <Search size={16} /> New scan
        </button>
        <button
          className="button secondary"
          disabled={
            !process || !acknowledged || !result?.addresses.length || busy
          }
          onClick={() => scan(true)}
        >
          Refine results
        </button>
        {scanning && (
          <button className="button secondary" onClick={cancel}>
            <Square size={15} /> Stop scan
          </button>
        )}
      </div>
      {result && (
        <div>
          <h3>{result.addresses.length} matching addresses</h3>
          <p>
            {result.bytesScanned.toLocaleString()} bytes read.
            {result.cancelled && " Scan stopped by user."}
            {result.limited &&
              " The resource limit was reached; more matches may exist."}{" "}
            Addresses are temporary and can change after a restart or load.
          </p>
          <div className="lab-results">
            {result.addresses.slice(0, 100).map((address) => (
              <span className="lab-address" key={address}>
                0x{address}
              </span>
            ))}
          </div>
          {result.addresses.length > 100 && (
            <p>Showing the first 100 addresses.</p>
          )}
        </div>
      )}
    </div>
  );
}
