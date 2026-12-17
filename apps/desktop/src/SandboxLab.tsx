import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { FlaskConical, RefreshCw, Search, Square } from "lucide-react";
import { toast } from "sonner";
import "./SandboxLab.css";

type Process = { pid: number; startTime: number; executablePath: string };
type ScanResult = {
  addresses: string[];
  bytesScanned: number;
  limited: boolean;
  cancelled: boolean;
};

export default function SandboxLab() {
  const [processes, setProcesses] = useState<Process[]>([]);
  const [selected, setSelected] = useState("");
  const [value, setValue] = useState("100");
  const [result, setResult] = useState<ScanResult | null>(null);
  const [busy, setBusy] = useState(false);
  const [scanning, setScanning] = useState(false);
  const process = processes.find(
    (item) => `${item.pid}:${item.startTime}` === selected,
  );

  async function refresh() {
    if (!isTauri()) {
      toast.error(
        "Process investigation is available in the Windows desktop app",
      );
      return;
    }
    setBusy(true);
    try {
      const found = await invoke<Process[]>("list_sandbox_processes");
      setProcesses(found);
      if (!found.some((item) => `${item.pid}:${item.startTime}` === selected)) {
        setSelected("");
        setResult(null);
      }
    } catch (error) {
      toast.error(String(error));
    } finally {
      setBusy(false);
    }
  }

  async function cancel() {
    try {
      await invoke<boolean>("cancel_sandbox_scan");
    } catch (error) {
      toast.error(String(error));
    }
  }

  useEffect(() => {
    if (!isTauri()) return;
    void invoke<Process[]>("list_sandbox_processes")
      .then(setProcesses)
      .catch((error) => toast.error(String(error)));
  }, []);

  async function scan(refine: boolean) {
    if (!process) return;
    const number = Number(value);
    if (
      !Number.isInteger(number) ||
      number < -2147483648 ||
      number > 2147483647
    ) {
      toast.error("Enter a 32-bit integer value");
      return;
    }
    setBusy(true);
    setScanning(!refine);
    try {
      const next = await invoke<ScanResult>(
        refine ? "refine_sandbox_exact" : "scan_sandbox_exact",
        {
          pid: process.pid,
          startTime: process.startTime,
          value: number,
          ...(refine ? { addresses: result?.addresses ?? [] } : {}),
        },
      );
      setResult(next);
    } catch (error) {
      toast.error(String(error));
      setResult(null);
    } finally {
      setBusy(false);
      setScanning(false);
    }
  }

  return (
    <>
      <div className="heading">
        <div>
          <span className="eyebrow">ADVANCED WORKSPACE</span>
          <h1>Bend Lab</h1>
          <p>Investigate values in Bend&apos;s original sandbox game.</p>
        </div>
      </div>
      <div className="lab-intro">
        <FlaskConical size={28} />
        <div>
          <h2>Sandbox memory scan</h2>
          <p>
            Read-only exact 32-bit integer scanning. Start the sandbox game,
            choose its process, and search for a value shown by its status
            command. Scans stop after 64 MiB, 1,000 matches, or eight seconds.
            No memory changes are available.
          </p>
        </div>
      </div>
      <div className="settings-panel">
        <div className="lab-controls">
          <label>
            Sandbox process
            <select
              value={selected}
              onChange={(event) => {
                setSelected(event.target.value);
                setResult(null);
              }}
              disabled={busy}
            >
              <option value="">Select a running sandbox</option>
              {processes.map((item) => (
                <option
                  key={`${item.pid}:${item.startTime}`}
                  value={`${item.pid}:${item.startTime}`}
                >
                  PID {item.pid} · {item.executablePath}
                </option>
              ))}
            </select>
          </label>
          <button
            className="button secondary"
            onClick={refresh}
            disabled={busy}
          >
            <RefreshCw size={16} /> Refresh
          </button>
        </div>
        <div className="lab-controls">
          <label>
            Exact 32-bit integer
            <input
              type="number"
              step="1"
              min="-2147483648"
              max="2147483647"
              value={value}
              onChange={(event) => setValue(event.target.value)}
              disabled={busy}
            />
          </label>
          <button
            className="button primary"
            disabled={!process || busy}
            onClick={() => scan(false)}
          >
            <Search size={16} /> {busy ? "Scanning…" : "New scan"}
          </button>
          <button
            className="button secondary"
            disabled={!process || !result?.addresses.length || busy}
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
      </div>
      {result && (
        <div className="settings-panel">
          <h2>{result.addresses.length} matching addresses</h2>
          <p>
            {result.bytesScanned.toLocaleString()} bytes read.
            {result.cancelled && " Scan stopped by user."}
            {result.limited &&
              " The scan reached its resource limit; more matches may exist."}{" "}
            Addresses can change when the game restarts or loads a save.
          </p>
          <div className="lab-results">
            {result.addresses.slice(0, 100).map((address) => (
              <code key={address}>0x{address}</code>
            ))}
          </div>
          {result.addresses.length > 100 && (
            <p>Showing the first 100 addresses.</p>
          )}
        </div>
      )}
    </>
  );
}
